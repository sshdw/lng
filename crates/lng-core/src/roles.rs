//! Private sidecar. Public V2 scoring/context remain on the ordinary .lex view.
use super::{hash_word, lexicon, read_u64};
use crate::{guard, kazakh, score, Lang};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SourceEvidence {
    pub q: u8,
    pub empirical: bool,
    pub top: bool,
    // 0 = ordinary T, otherwise immutable rejection mask from the generator.
    pub denied: u8,
}
impl SourceEvidence {
    pub fn logp(self) -> f64 {
        super::LEX_LOGP_MIN + f64::from(self.q) * super::LEX_LOGP_SPAN / 255.0
    }
    fn collision_only(self) -> bool {
        self.empirical && self.denied & !6 == 0
    }
}
fn side(lang: Lang) -> &'static [u8] {
    match lang {
        Lang::En => include_bytes!("data/en.roles"),
        Lang::Ru => include_bytes!("data/ru.roles"),
    }
}
fn u32_at(data: &[u8], off: usize) -> usize {
    u32::from_le_bytes(data[off..off + 4].try_into().unwrap()) as usize
}
fn find(data: &[u8], off: usize, h: u64, mut lo: usize, mut hi: usize) -> Option<usize> {
    while lo < hi {
        let i = lo + (hi - lo) / 2;
        match read_u64(data, off + i * 8).cmp(&h) {
            std::cmp::Ordering::Less => lo = i + 1,
            std::cmp::Ordering::Greater => hi = i,
            std::cmp::Ordering::Equal => return Some(i),
        }
    }
    None
}
fn bit(data: &[u8], off: usize, i: usize) -> bool {
    data[off + i / 8] & (1 << (i % 8)) != 0
}
pub(crate) fn evidence(lang: Lang, word: &str) -> Option<SourceEvidence> {
    let h = hash_word(word);
    let lex = lexicon(lang);
    let d = side(lang);
    let n = lex.len();
    let k = u32_at(d, 8);
    let p = 16 + k * 10;
    let byte = (h >> 56) as usize;
    if let Some(i) = find(
        lex.data,
        8,
        h,
        lex.buckets[byte] as usize,
        lex.buckets[byte + 1] as usize,
    ) {
        return Some(SourceEvidence {
            q: lex.data[8 + n * 8 + i],
            empirical: bit(d, p, i),
            top: bit(d, p + n.div_ceil(8), i),
            denied: 0,
        });
    }
    let i = find(d, 16, h, 0, k)?;
    let b = p + 2 * n.div_ceil(8);
    Some(SourceEvidence {
        q: d[16 + 8 * k + i],
        denied: d[16 + 9 * k + i],
        empirical: bit(d, b, i),
        top: bit(d, b + k.div_ceil(8), i),
    })
}
fn witnessed(lang: Lang, word: &str) -> bool {
    let d = side(lang);
    let n = u32_at(d, 4);
    let k = u32_at(d, 8);
    let m = u32_at(d, 12);
    let p = 16 + k * 10 + 2 * n.div_ceil(8) + 2 * k.div_ceil(8);
    let Some(i) = find(d, p, hash_word(word), 0, m) else {
        return false;
    };
    let offsets = p + 8 * m;
    let bytes = offsets + 4 * (m + 1);
    &d[bytes + u32_at(d, offsets + i * 4)..bytes + u32_at(d, offsets + (i + 1) * 4)]
        == word.as_bytes()
}
pub(crate) fn command(w: &str) -> bool {
    guard::known_cli_program(w)
        || matches!(
            w,
            "pwd" | "dir" | "ip" | "ping" | "rmdir" | "touch" | "echo" | "cat" | "rustc" | "gcc"
        )
}
pub(crate) fn forbidden_word(w: &str) -> bool {
    kazakh::is_protected_word(w) || hard_word(w)
}
// Unlike the protective typed-source vocabulary, these structural and
// technical denials apply on both sides, including ordinary direct output.
pub(crate) fn hard_word(w: &str) -> bool {
    score::protected_identifier(w)
        || score::protected_russian_abbreviation(w)
        || w.contains(['@', '/', '\\', '_'])
        || w.contains("://")
        || w.starts_with("www.")
        || hard_technical_alias(w)
}
pub(crate) fn hard_technical_alias(w: &str) -> bool {
    matches!(
        w,
        "chmod"
            | "chown"
            | "kubectl"
            | "sudo"
            | "argv"
            | "stdout"
            | "stdin"
            | "stderr"
            | "nullptr"
            | "async"
            | "cmd"
            | "doas"
            | "mkdir"
            | "nohup"
            | "npx"
            | "openssl"
            | "pwsh"
            | "rsync"
            | "scp"
            | "ssh"
            | "systemctl"
            | "wget"
            | "xargs"
            | "zsh"
            | "pwd"
            | "rmdir"
            | "rustc"
            | "gcc"
            | "exe"
            | "dll"
            | "json"
            | "yaml"
            | "toml"
            | "ini"
            | "http"
            | "https"
    )
}
// Numeric scores become usable only for this exact physical collision. This function is not
// exposed to context voting, guard release, normalizers, typo enumeration, or public scoring.
pub(crate) fn paired(
    lang: Lang,
    raw: &str,
    other: Lang,
    alt: &str,
) -> Option<(SourceEvidence, SourceEvidence)> {
    let a = evidence(lang, raw)?;
    let b = evidence(other, alt)?;
    (a.collision_only()
        && b.collision_only()
        && (a.denied | b.denied) != 0
        && witnessed(lang, raw)
        && witnessed(other, alt)
        && !forbidden_word(raw)
        && !forbidden_word(alt)
        && !command(raw)
        && !command(alt)
        && !guard::looks_like_technical_abbreviation(raw)
        && !guard::looks_like_technical_abbreviation(alt))
    .then_some((a, b))
}
pub(crate) fn denied(lang: Lang, word: &str) -> bool {
    let d = side(lang);
    find(d, 16, hash_word(word), 0, u32_at(d, 8)).is_some()
}
