//! Local EN/RU correction wrapper for the Windows application.
//!
//! The v9 decision engine lives in the portable `lng-core` crate: hybrid
//! frequency lexicons, smoothed character trigram models, physical US/RU
//! layout mapping (including punctuation keys and trailing punctuation),
//! bounded preceding-context estimation, repeated-letter preservation, and
//! identifier/transliteration protection. This module re-exports the public
//! engine API (`correction`, `correction_context`, `Run`, `Session`,
//! `Direction`) so callers keep using `crate::correction::*`.
//!
//! Only Windows-specific layout pairing is added here: `pair` matches an
//! installed standard US layout with its Russian counterpart (and vice versa)
//! and `standard` verifies the physical key mappings through
//! `MapVirtualKeyExW`/`ToUnicodeEx`. KZ and all other layouts are left alone.
//! The wrapper never retains typed text or context.
#[allow(unused_imports)]
pub use lng_core::{correction, correction_context, Direction, Run, Session};

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayoutList, MapVirtualKeyExW, ToUnicodeEx, HKL, MAPVK_VSC_TO_VK_EX, VK_SHIFT,
};

const LATIN: &[u8] = b"\x60qwertyuiop[]asdfghjkl;'zxcvbnm,.";
const SHIFTED: &[u8] = b"~QWERTYUIOP{}ASDFGHJKL:\"ZXCVBNM<>";
const RUS: &str = "ёйцукенгшщзхъфывапролджэячсмитьбю";
const SCANS: [u32; 33] = [
    41, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40,
    44, 45, 46, 47, 48, 49, 50, 51, 52,
];

/// Verify the physical US/RU key mapping, including Shift. Bit 2 keeps
/// dead-key state untouched. This is an internal helper for `pair`; no keyboard
/// events or keyboard-state sampling are used.
fn standard(layout: HKL, english: bool) -> bool {
    let mut keys = [0u8; 256];
    for (i, scan) in SCANS.into_iter().enumerate() {
        let letter = if english {
            LATIN[i] as char
        } else {
            RUS.chars().nth(i).unwrap()
        };
        let vk = unsafe { MapVirtualKeyExW(scan, MAPVK_VSC_TO_VK_EX, Some(layout)) };
        if vk == 0 {
            return false;
        }
        for shift in [false, true] {
            keys[VK_SHIFT.0 as usize] = if shift { 128 } else { 0 };
            let mut out = [0u16; 4];
            let n = unsafe { ToUnicodeEx(vk, scan, &keys, &mut out, 4, Some(layout)) };
            let expected = if shift && english {
                SHIFTED[i] as char
            } else if shift {
                letter.to_uppercase().next().unwrap()
            } else {
                letter
            };
            if n != 1 || out[0] != expected as u16 {
                return false;
            }
        }
    }
    true
}
/// Pair an installed standard US (`0x409`) or Russian (`0x419`) layout with
/// its unique counterpart. KZ and other layouts return `None`.
pub fn pair(current: HKL) -> Option<(Direction, HKL)> {
    let lang = current.0 as usize as u16;
    let (other, dir) = match lang {
        0x409 => (0x419, Direction::ToRu),
        0x419 => (0x409, Direction::ToEn),
        _ => return None,
    };
    let mut layouts = [HKL::default(); 32];
    let n = unsafe { GetKeyboardLayoutList(Some(&mut layouts)) };
    if n <= 0 || n as usize >= layouts.len() {
        return None;
    }
    let list = &layouts[..n as usize];
    if !list.contains(&current) {
        return None;
    }
    let mut choices = list.iter().filter(|l| l.0 as usize as u16 == other);
    let target = *choices.next()?;
    if choices.next().is_some() {
        return None;
    }
    thread_local! {static CACHE:std::cell::Cell<Option<(usize,usize)>>=const{std::cell::Cell::new(None)};}
    let key = if lang == 0x409 {
        (current.0 as usize, target.0 as usize)
    } else {
        (target.0 as usize, current.0 as usize)
    };
    if CACHE.with(|c| c.get()) != Some(key) {
        if !standard(current, lang == 0x409) || !standard(target, other == 0x409) {
            return None;
        }
        CACHE.with(|c| c.set(Some(key)));
    }
    Some((dir, target))
}

#[cfg(test)]
mod tests {
    use super::*;
    use Direction::*;
    #[test]
    fn v9_words_and_case() {
        for (word, dir, want) in [
            ("ghbdtn", ToRu, "привет"),
            ("Ghbdtn!", ToRu, "Привет!"),
            ("GHBDTN", ToRu, "ПРИВЕТ"),
            ("GHBDTN!", ToRu, "ПРИВЕТ!"),
            ("руддщ", ToEn, "hello"),
            ("Руддщ,", ToEn, "Hello,"),
            ("Ghbdtttn", ToRu, "Привееет"),
        ] {
            assert_eq!(correction_context(word, dir, "", 0.0).as_deref(), Some(want), "{word}")
        }
    }
    #[test]
    fn context_aware_short_words() {
        let ru = "Я постараюсь не мешать тебе ";
        let en = "I just don't know what to ";
        assert_eq!(correction_context("z", ToRu, ru, 0.0).as_deref(), Some("я"));
        assert_eq!(correction_context("z", ToRu, "", 0.0), None);
        assert_eq!(correction_context("z", ToRu, en, 0.0), None);
        assert_eq!(correction_context("lf", ToRu, ru, 0.0).as_deref(), Some("да"));
        // Physical EN keys y-t spell "не"; y-t-n spells "нет".
        assert_eq!(correction_context("yt", ToRu, ru, 0.0).as_deref(), Some("не"));
        assert_eq!(correction_context("ytn", ToRu, ru, 0.0).as_deref(), Some("нет"));
        assert_eq!(correction_context("vs", ToRu, ru, 0.0).as_deref(), Some("мы"));
        assert_eq!(correction_context("vs", ToRu, en, 0.0), None);
    }
    #[test]
    fn session_prior_is_numeric_and_decays() {
        let mut s = Session::default();
        assert_eq!(s.prior(), 0.0);
        s.observe("Я постараюсь не мешать тебе ", "не");
        let p = s.prior();
        assert!(p > 0.3 && p <= 1.0, "prior={p}");
        // Only a numeric prior is retained, and it cannot by itself override
        // absent current-sentence context for an ambiguous short word.
        assert_eq!(correction_context("vs", ToRu, "", p), None);
    }
    #[test]
    fn protects_valid_words() {
        for word in [
            "hi", "ok", "yes", "no", "hello", "thanks", "привет", "да", "нет", "как", "что", "я",
            "мы", "ты",
        ] {
            for dir in [ToRu, ToEn] {
                assert_eq!(correction(word, dir), None, "{word} {dir:?}");
            }
        }
    }
    #[test]
    fn protects_code_urls_emails_kz_and_transliteration() {
        for token in [
            "ghbdtn42",
            "https",
            "JSON",
            "ghbdtn.com",
            "hello_world",
            "Nexora",
            "ghbDtn",
            "gHbDTn",
            "ghbдtn",
            "сәлем",
            "қазақ",
            "рахмет",
            "салем",
            "github",
            "qzcv",
            "zxcv",
            "привет",
            "hello",
            "Rust",
            "qwerty",
            "foo@bar.org",
            "GitHub",
            "OpenAI",
            "lgbtq",
            "msnbc",
            "html",
            "make",
            "localhost",
            "notepad",
            "password",
            "README.md",
            "nexora.dev",
            "foo,bar",
            "user.name",
            "github.com",
            "ghbdtn.ru",
            "ghbdtn()",
            "ghbdtn/ghbdtn",
            "ghbdtn@ghbdtn",
            "ghbdtn:ghbdtn",
            "@ghbdtn",
            "#ghbdtn",
            "CgfCb,j",
            "cgfcb,j1",
            "don't",
            "isn't",
            "it's",
            "a.b.c",
            "руку",
            "тест",
            "привет.",
            "русский",
            "жизнь",
            "http://x",
            "https://ghbdtn.ru",
            "privet",
            "kak",
            "dela",
            "spasibo",
            "horosho",
            "poka",
            "lyublyu",
            "net",
            "da",
        ] {
            for dir in [ToRu, ToEn] {
                assert_eq!(correction(token, dir), None, "{token} {dir:?}");
            }
        }
    }
    #[test]
    fn punctuation_keys_and_chat_words() {
        for (typed, fixed) in [
            ("cgfcb,j", "спасибо"),
            ("Cgfcb,j!", "Спасибо!"),
            ("[jhjij", "хорошо"),
            ("{jhjij.", "Хорошо."),
            ("<ele", "Буду"),
            ("ltkf?", "дела?"),
            ("dctv", "всем"),
            ("gj;fkeqcnf,", "пожалуйста,"),
            ("k.,k.", "люблю"),
            ("nt,z", "тебя"),
            ("pfgecr", "запуск"),
            ("ntcn", "тест"),
        ] {
            assert_eq!(correction(typed, ToRu).as_deref(), Some(fixed), "{typed}");
        }
        for (typed, fixed) in [
            ("рудз", "help"),
            ("цщкдв", "world"),
            ("лунищфкв", "keyboard"),
            ("Еуые!", "Test!"),
        ] {
            assert_eq!(correction(typed, ToEn).as_deref(), Some(fixed), "{typed}");
        }
    }
    #[test]
    fn trailing_punctuation_and_letter_keys() {
        for (token, ctx, want) in [
            ("ghbdtn,", "", "привет,"),
            ("ghbdtn!!", "", "привет!!"),
            ("ghbdtn!?", "", "привет!?"),
            ("gjybvf..", "Я не ", "понимаю."),
            ("levf.,", "Я ", "думаю,"),
            ("k.,k..", "Я тебя больше не ", "люблю."),
            ("vtyz.", "У тебя не хватает терпения на ", "меня."),
        ] {
            assert_eq!(
                correction_context(token, ToRu, ctx, 0.0).as_deref(),
                Some(want),
                "{token}"
            );
        }
        assert_eq!(
            correction_context("bye.", ToRu, "It is high time we said good-", 0.0),
            None
        );
    }
    #[test]
    fn repeated_letters_are_preserved() {
        assert_eq!(correction("ghbdtttn", ToRu).as_deref(), Some("привееет"));
        assert_eq!(correction("ghbdtttn,", ToRu).as_deref(), Some("привееет,"));
        for token in ["привееет", "cooool"] {
            for dir in [ToRu, ToEn] {
                assert_eq!(correction(token, dir), None, "{token} {dir:?}");
            }
        }
    }
    #[test]
    fn run_counts_short_words_and_resets() {
        let mut run = Run::default();
        assert_eq!(run.typed(0, 1, 1, 'z'), None);
        assert_eq!(run.typed(1, 2, 1, ' '), Some(0));
        assert_eq!(run.typed(2, 3, 1, ' '), None);
        for (i, ch) in "ghbdtn".chars().enumerate() {
            run.typed(i, i + 1, 1, ch);
        }
        assert_eq!(run.typed(6, 7, 1, ' '), Some(0));
        for (i, ch) in "ghbdtn".chars().enumerate() {
            run.typed(i, i + 1, 1, ch);
        }
        assert_eq!(run.typed(6, 7, 2, ' '), None);
        let mut run = Run::default();
        for (i, ch) in "a".repeat(33).chars().enumerate() {
            assert_eq!(run.typed(i, i + 1, 1, ch), None);
        }
        assert_eq!(run.typed(33, 34, 1, ' '), Some(0));
        let mut run = Run::default();
        for (i, ch) in "a".repeat(34).chars().enumerate() {
            assert_eq!(run.typed(i, i + 1, 1, ch), None);
        }
        assert_eq!(run.typed(34, 35, 1, ' '), None);
    }
    #[test]
    fn static_physical_tables_are_consistent() {
        assert_eq!(SHIFTED.len(), SCANS.len());
        assert_eq!(LATIN.len(), SCANS.len());
        assert_eq!(RUS.chars().count(), SCANS.len());
    }
    #[test]
    fn installed_map() {
        let mut list = [HKL::default(); 32];
        let n = unsafe { GetKeyboardLayoutList(Some(&mut list)) };
        for &layout in &list[..n.max(0) as usize] {
            let lang = layout.0 as usize as u16;
            if lang == 0x43f {
                assert!(pair(layout).is_none())
            }
            println!("Layout {lang:04x} verified pair: {:?}", pair(layout));
        }
    }
    #[test]
    fn corpus_words_are_protected_and_recovered() {
        use lng_core::layout::map_char;
        let mut hits = 0;
        let mut total = 0;
        for (i, line) in include_str!("../tests/corpus.txt").lines().enumerate() {
            let english = i < 2;
            let own_dir = if english { ToRu } else { ToEn };
            for word in line.split_whitespace() {
                assert_eq!(
                    correction_context(word, own_dir, "", 0.0),
                    None,
                    "changed {word}"
                );
            }
            if i % 2 == 1 {
                continue;
            }
            let (flip, corr) = if english { (ToRu, ToEn) } else { (ToEn, ToRu) };
            for word in line.split_whitespace() {
                total += 1;
                let flipped: String = word
                    .chars()
                    .map(|c| map_char(c, flip).unwrap())
                    .collect();
                if correction_context(&flipped, corr, "", 0.0).as_deref() == Some(word) {
                    hits += 1;
                }
            }
        }
        println!("recovered {hits}/{total}");
        assert_eq!(total, 427);
        assert!(hits >= 420, "recovered {hits}/{total}");
    }
}
