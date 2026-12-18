//! LNG 8.1 detector preserved verbatim for baseline comparisons.
//! Adapted from Switch Please (MIT), (c) 2026 Oleksii Ozerov.
//! See THIRD-PARTY-NOTICES.txt.
#![allow(dead_code)]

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
include!("profiles_v81.rs");

impl Profile {
    fn known(&self, s: &str) -> bool {
        self.frequent.binary_search(&s).is_ok()
    }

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

pub const LATIN: &[u8] = b"\x60qwertyuiop[]asdfghjkl;'zxcvbnm,.";
pub const SHIFTED: &[u8] = b"~QWERTYUIOP{}ASDFGHJKL:\"ZXCVBNM<>";
pub const RUS: &str = "ёйцукенгшщзхъфывапролджэячсмитьбю";
pub const SCANS: [u32; 33] = [
    41, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40,
    44, 45, 46, 47, 48, 49, 50, 51, 52,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    ToRu,
    ToEn,
}

pub fn map(c: char, dir: Direction) -> Option<char> {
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

pub fn correction(token: &str, dir: Direction) -> Option<String> {
    if let Some(word) = token.strip_suffix([',', '.', '!', '?']) {
        if let Some(mut out) = decide(word, dir) {
            out.push_str(&token[word.len()..]);
            return Some(out);
        }
        if dir != Direction::ToRu || !token.ends_with([',', '.']) {
            return None;
        }
    }
    decide(token, dir)
}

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
