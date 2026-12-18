//! Local EN/RU decision. Adapted from Switch Please (MIT), © 2026 Oleksii
//! Ozerov. See THIRD-PARTY-NOTICES.txt. The detector never retains text.
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayoutList, MapVirtualKeyExW, ToUnicodeEx, HKL, MAPVK_VSC_TO_VK_EX, VK_SHIFT,
};
struct Profile {
    trigrams: &'static [u8],
    radix: usize,
    vowels: &'static str,
    expected: f64,
    common: [u64; 33],
    impossible: [u64; 33],
    frequent: &'static [&'static str],
    suffix: &'static [&'static str],
}
include!("correction/profiles.rs");

impl Profile {
    fn known(&self, s: &str) -> bool {
        self.frequent.binary_search(&s).is_ok()
    }

    // Presence bits from Tatoeba's CC0 exports. See tests/make-trigrams.mjs.
    // Zero marks the two word edges. A word of n letters has n triplets.
    // For a possible punctuation-key error we also check whether the typed
    // letters, ignoring those keys, look like ordinary English.
    fn coverage(&self, word: &str) -> f64 {
        let mut n = 0;
        let mut hits = 0;
        let mut k = 0;
        for c in word.chars().chain(std::iter::once('\0')) {
            let i = match (self.radix, c) {
                (27, 'a'..='z') => c as usize - 'a' as usize + 1,
                (34, 'а'..='я') => c as usize - 'а' as usize + 1,
                (34, 'ё') => 33,
                (_, '\0') => 0,
                _ => continue,
            };
            k = (k % (self.radix * self.radix)) * self.radix + i;
            if n > 0 {
                hits += (self.trigrams[k >> 3] >> (k & 7) & 1) as usize;
            }
            n += 1;
        }
        hits as f64 / (n - 1).max(1) as f64
    }
    fn score(&self, s: &str) -> f64 {
        if self.known(s) {
            return 1.;
        }
        let mut vowels = 0;
        let mut hits = 0;
        let mut bad = 0;
        let mut prev: Option<usize> = None;
        let mut n = 0;
        for c in s.chars() {
            let idx = match c {
                'a'..='z' => c as usize - 'a' as usize,
                'а'..='я' => c as usize - 'а' as usize,
                'ё' => 32,
                _ => return 0.,
            };
            if let Some(i) = prev {
                hits += ((self.common[i] >> idx) & 1) as u32;
                bad += ((self.impossible[i] >> idx) & 1) as u32;
            }
            prev = Some(idx);
            n += 1;
            vowels += u32::from(self.vowels.contains(c));
        }
        if n < 2 {
            return 0.;
        }
        let voice = (1. - (vowels as f64 / n as f64 - self.expected).abs() / self.expected).max(0.);
        let bonus = if self
            .suffix
            .iter()
            .any(|suf| s.len() > suf.len() && s.ends_with(suf))
        {
            0.1
        } else {
            0.
        };
        (0.30 * voice + 0.60 * hits as f64 / (n - 1) as f64 + 0.10 - 0.25 * bad as f64 + bonus)
            .clamp(0., 1.)
    }
}
const LATIN: &[u8] = b"\x60qwertyuiop[]asdfghjkl;'zxcvbnm,.";
const SHIFTED: &[u8] = b"~QWERTYUIOP{}ASDFGHJKL:\"ZXCVBNM<>";
const RUS: &str = "ёйцукенгшщзхъфывапролджэячсмитьбю";
const SCANS: [u32; 33] = [
    41, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40,
    44, 45, 46, 47, 48, 49, 50, 51, 52,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    ToRu,
    ToEn,
}

fn map(c: char, dir: Direction) -> Option<char> {
    let idx = match dir {
        Direction::ToRu => LATIN.iter().position(|&key| char::from(key) == c)?,
        Direction::ToEn => RUS.chars().position(|key| key == c)?,
    };
    match dir {
        Direction::ToRu => RUS.chars().nth(idx),
        Direction::ToEn => Some(char::from(LATIN[idx])),
    }
}
pub fn decide(word: &str, dir: Direction) -> Option<String> {
    let n = word.chars().count();
    if !(4..=32).contains(&n) {
        return None;
    }
    let (source, target) = if dir == Direction::ToRu {
        (&EN, &RU)
    } else {
        (&RU, &EN)
    };
    let mut raw = String::with_capacity(2 * n);
    let mut alt = String::with_capacity(2 * n);
    let mut capital = false;
    let mut signs = false;
    for (i, c) in word.chars().enumerate() {
        let lower = match (dir, c) {
            (Direction::ToRu, c) if c.is_ascii() && i == 0 => {
                if let Some(key) = SHIFTED.iter().position(|&b| b == c as u8) {
                    capital = true;
                    LATIN[key] as char
                } else {
                    c
                }
            }
            (Direction::ToRu, c) if c.is_ascii() => c,
            (Direction::ToEn, 'А'..='Я' | 'Ё') if i == 0 => {
                capital = true;
                c.to_lowercase().next()?
            }
            (Direction::ToEn, 'а'..='я' | 'ё') => c,
            _ => return None,
        };
        signs |= !lower.is_alphabetic();
        let mapped = map(lower, dir)?;
        if !mapped.is_alphabetic() {
            return None;
        }
        raw.push(lower);
        alt.push(mapped);
    }
    if matches!(
        raw.as_str(),
        "http"
            | "https"
            | "localhost"
            | "json"
            | "yaml"
            | "html"
            | "rust"
            | "cargo"
            | "github"
            | "codex"
            | "nexora"
            | "windows"
            | "telegram"
            | "chrome"
            | "openai"
            | "javascript"
            | "python"
    ) || source.known(&raw)
        || alt.starts_with(['ь', 'ъ', 'ы'])
    {
        return None;
    }
    let known = target.known(&alt);
    if n == 4 && !known {
        return None;
    }
    let mut score = target.score(&alt);
    let mut current = source.score(&raw);
    if !known {
        let from = source.coverage(&raw);
        let to = target.coverage(&alt);
        if signs {
            // Punctuation is especially ambiguous. Braces, dotted names
            // and apostrophes do not get the statistical fallback.
            if !raw
                .chars()
                .all(|c| c.is_ascii_lowercase() || matches!(c, ',' | ';' | '['))
                || raw.ends_with([',', ';', '['])
                || from > 0.50
                || to < 1.0
                || score < 0.50
            {
                return None;
            }
        } else if from > 0.60 {
            return None;
        }
        score = (score + to) * 0.5;
        current = (current + from) * 0.5;
    }
    if score < 0.65 || score - current < 0.30 {
        return None;
    }
    if capital {
        let c = alt.chars().next()?;
        alt.replace_range(..c.len_utf8(), &c.to_uppercase().to_string());
    }
    Some(alt)
}

// Check the actual physical mapping, including Shift. Bit 2 keeps dead-key
// state untouched. No keyboard events or keyboard-state sampling.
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

// Track contiguous insertion positions only. Never store the typed token.
#[derive(Default)]
pub struct Run {
    start: usize,
    end: usize,
    layout: usize,
    count: usize,
}
impl Run {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn typed(&mut self, before: usize, after: usize, layout: usize, ch: char) -> Option<usize> {
        if self.end != before || self.layout != layout {
            self.reset()
        }
        if ch == ' ' {
            let start = (self.count >= 4 && self.count <= 33 && layout != 0).then_some(self.start);
            self.reset();
            return start;
        }
        if after <= before
            || !(ch.is_alphabetic()
                || matches!(ch, '!' | '?')
                || (ch.is_ascii()
                    && (LATIN.contains(&(ch as u8)) || SHIFTED.contains(&(ch as u8)))))
        {
            self.reset();
            return None;
        }
        if self.count == 0 {
            self.start = before;
            self.layout = layout
        }
        self.end = after;
        self.count = self.count.saturating_add(1);
        None
    }
}
pub fn correction(token: &str, dir: Direction) -> Option<String> {
    if let Some(word) = token.strip_suffix([',', '.', '!', '?']) {
        if let Some(mut out) = decide(word, dir) {
            out.push_str(&token[word.len()..]);
            return Some(out);
        }
        // A final US period or comma may mean ю or б (e.g. k.,k.).
        // This interpretation is restricted to known words by decide().
        if dir != Direction::ToRu || !token.ends_with([',', '.']) {
            return None;
        }
    }
    decide(token, dir)
}
#[cfg(test)]
mod tests {
    use super::*;
    use Direction::*;
    #[test]
    fn examples_and_guards() {
        for (word, dir, want) in [
            ("ghbdtn", ToRu, "привет"),
            ("Ghbdtn!", ToRu, "Привет!"),
            ("руддщ", ToEn, "hello"),
            ("Руддщ,", ToEn, "Hello,"),
        ] {
            assert_eq!(correction(word, dir).as_deref(), Some(want))
        }
        for word in [
            "ghbdtn42",
            "https",
            "JSON",
            "ghbdtn.com",
            "hello_world",
            "Nexora",
            "GHBDTN",
            "ghbDtn",
            "ghbдtn",
            "сәлем",
            "қазақ",
            "рахмет",
            "github",
            "ghbd",
            "zxcv",
            "привет",
            "hello",
            "Rust",
            "qwerty",
            "foo@bar.org",
            "GitHub",
            "OpenAI",
        ] {
            for d in [ToEn, ToRu] {
                assert_eq!(correction(word, d), None, "{word}")
            }
        }
        assert_eq!(map('ё', ToEn), Some('\u{60}'));
        assert_eq!(map(';', ToRu), Some('ж'));
    }
    #[test]
    fn physical_punctuation_and_chat_words() {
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
            ("hf,jnf.!", "работаю!"),
            ("nt,z", "тебя"),
            ("pfgecr", "запуск"),
            ("ntcn", "тест"),
        ] {
            let mut run = Run::default();
            for (pos, ch) in typed.chars().enumerate() {
                assert_eq!(run.typed(pos, pos + 1, 1, ch), None);
            }
            assert_eq!(run.typed(typed.len(), typed.len() + 1, 1, ' '), Some(0));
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
    fn protects_code_identifiers_and_dotted_hosts() {
        for token in [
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
            "ghbdtn...",
            "ghbdtn!!",
            "ghbdtn()",
            "ghbdtn]",
            "[ghbdtn]",
            "ghbdtn;",
            "ghbdtn/ghbdtn",
            "ghbdtn@ghbdtn",
            "ghbdtn:ghbdtn",
            "@ghbdtn",
            "#ghbdtn",
            "GHBDTN",
            "gHbDTn",
            "CgfCb,j",
            "cgfcb,j1",
            "don't",
            "isn't",
            "it's",
            "a.b.c",
            "руку",
            "тест",
            "привет.",
            "салем",
            "рахмет",
            "русский",
            "жизнь",
        ] {
            for dir in [ToRu, ToEn] {
                assert_eq!(correction(token, dir), None, "{token}");
            }
        }
    }
    #[test]
    fn static_tables_are_consistent() {
        for p in [EN, RU] {
            assert!(p.frequent.windows(2).all(|pair| pair[0] < pair[1]));
            assert_eq!(p.trigrams.len(), p.radix.pow(3).div_ceil(8));
        }
        assert_eq!(SHIFTED.len(), SCANS.len());
        assert_eq!(LATIN.len(), SCANS.len());
        for (i, c) in RUS.chars().enumerate() {
            assert_eq!(map(c, ToEn), Some(LATIN[i] as char));
            assert_eq!(map(LATIN[i] as char, ToRu), Some(c));
        }
        assert_eq!(EN.coverage("hello"), 1.0);
        assert_eq!(RU.coverage("привет"), 1.0);
        assert_eq!(EN.coverage("ghbdtn"), 0.5);
    }
    #[test]
    fn discontinuity_cancels() {
        let mut run = Run::default();
        for (i, ch) in "ghbdtn".chars().enumerate() {
            run.typed(i, i + 1, 1, ch);
        }
        assert_eq!(run.typed(6, 7, 1, ' '), Some(0));
        assert_eq!(run.typed(7, 8, 1, ' '), None);
        for (i, ch) in "ghbdtn".chars().enumerate() {
            run.typed(i, i + 1, 1, ch);
        }
        assert_eq!(run.typed(6, 7, 2, ' '), None);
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
    fn corpus() {
        let mut hits = 0;
        let mut total = 0;
        for (i, line) in include_str!("../tests/corpus.txt").lines().enumerate() {
            let (from, to) = if i < 2 { (ToRu, ToEn) } else { (ToEn, ToRu) };
            for word in line.split_whitespace() {
                assert!(decide(word, from).is_none(), "changed {word}");
                if i % 2 == 1 {
                    continue;
                }
                total += 1;
                let flipped: String = word.chars().map(|c| map(c, from).unwrap()).collect();
                if decide(&flipped, to).as_deref() == Some(word) {
                    hits += 1
                }
            }
        }
        println!("recovered {hits}/{total} incl. skipped");
        assert_eq!(total, 427);
        assert!(hits >= 330);
    }
}
