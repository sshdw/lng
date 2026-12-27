// Independent ordinary UTF-8 expectations frozen before the candidate edit.
// Each entry is byte offset:role:mention-before:mention-after.
#[rustfmt::skip]
const ORDINARY: &[(&str, &str, &str)] = &[
    ("ascii_double", "\"Р';я\";", "0:O:0:1 1:I:1:1 3:I:1:1 4:N:1:1 5:I:1:1 7:C:1:0 8:S:0:0"),
    ("ascii_double_open", "\"Rose;", "0:O:0:1 1:I:1:1 2:I:1:1 3:I:1:1 4:I:1:1 5:N:1:1"),
    ("ascii_single", "'Р\";я';", "0:O:0:1 1:I:1:1 3:I:1:1 4:N:1:1 5:I:1:1 7:C:1:0 8:S:0:0"),
    ("ascii_single_open", "'Rose;", "0:O:0:1 1:I:1:1 2:I:1:1 3:I:1:1 4:I:1:1 5:N:1:1"),
    ("grave", "`Р“;я`;", "0:O:0:0 1:I:0:0 3:I:0:0 6:N:0:0 7:I:0:0 9:C:0:0 10:S:0:0"),
    ("grave_open", "`Rose;", "0:O:0:0 1:I:0:0 2:I:0:0 3:I:0:0 4:I:0:0 5:N:0:0"),
    ("left_single", "‘Р\";я’;", "0:O:0:1 3:I:1:1 5:I:1:1 6:N:1:1 7:I:1:1 9:C:1:0 12:S:0:0"),
    ("left_single_open", "‘Rose;", "0:O:0:1 3:I:1:1 4:I:1:1 5:I:1:1 6:I:1:1 7:N:1:1"),
    ("left_double", "“Р«;я”;", "0:O:0:1 3:I:1:1 5:I:1:1 7:N:1:1 8:I:1:1 10:C:1:0 13:S:0:0"),
    ("left_double_open", "“Rose;", "0:O:0:1 3:I:1:1 4:I:1:1 5:I:1:1 6:I:1:1 7:N:1:1"),
    ("guillemet", "«Р‘;я»;", "0:O:0:1 2:I:1:1 4:I:1:1 7:N:1:1 8:I:1:1 10:C:1:0 12:S:0:0"),
    ("guillemet_open", "«Rose;", "0:O:0:1 2:I:1:1 3:I:1:1 4:I:1:1 5:I:1:1 6:N:1:1"),
    ("word_ascii", "'a'2';", "0:O:0:1 1:I:1:1 2:I:1:1 3:I:1:1 4:C:1:0 5:S:0:0"),
    ("word_curly", "‘a’2’;", "0:O:0:1 3:I:1:1 4:I:1:1 7:I:1:1 8:C:1:0 11:S:0:0"),
    ("outside_words", "r2'oс’я;", "0:T:0:0 1:T:0:0 2:T:0:0 3:T:0:0 4:T:0:0 6:T:0:0 9:T:0:0 11:S:0:0"),
    ("case", "rOsE;ЛуНа", "0:T:0:0 1:T:0:0 2:T:0:0 3:T:0:0 4:S:0:0 5:T:0:0 7:T:0:0 9:T:0:0 11:T:0:0"),
    ("unpaired", "’”»;", "0:T:0:0 3:T:0:0 6:T:0:0 8:S:0:0"),
    ("adjacent_directional", "a«[;»;", "0:T:0:0 1:O:0:0 3:I:0:0 4:N:0:0 5:C:0:0 7:S:0:0"),
    ("adjacent_symmetric", "a\"b`2;", "0:T:0:0 1:T:0:0 2:T:0:0 3:T:0:0 4:T:0:0 5:S:0:0"),
    ("punct_opener", ".\";\";", "0:T:0:0 1:O:0:0 2:N:0:0 3:C:0:0 4:S:0:0"),
    ("annotation", "([;);];)];", "0:A:0:0 1:A:0:0 2:N:0:0 3:A:0:0 4:N:0:0 5:A:0:0 6:S:0:0 7:A:0:0 8:A:0:0 9:S:0:0"),
    ("nested_unclosed", "[(;);", "0:A:0:0 1:A:0:0 2:N:0:0 3:A:0:0 4:N:0:0"),
    ("quoted_brackets", "«([»;", "0:O:0:1 2:I:1:1 3:I:1:1 4:C:1:0 6:S:0:0"),
    ("escape_semis", "\\;;\\\\;", "0:B:0:0 1:E:0:0 2:S:0:0 3:B:0:0 4:E:0:0 5:S:0:0"),
    ("escape_closers", "\"\\\";\\\\\";", "0:O:0:1 1:B:1:1 2:E:1:1 3:N:1:1 4:B:1:1 5:E:1:1 6:C:1:0 7:S:0:0"),
    ("escaped_space", "\\ ;", "0:B:0:0 1:E:0:0 2:S:0:0"),
    ("escaped_open_bracket", "\\[;", "0:B:0:0 1:E:0:0 2:S:0:0"),
    ("escaped_open_quote", "\\«;", "0:B:0:0 1:E:0:0 3:S:0:0"),
    ("trailing_escape", "é\\", "0:T:0:0 2:B:0:0"),
];

use super::{current_line, Event, PassiveLex, PassiveRole};

fn check(id: &str, text: &str, expected: &str) {
    let mut lex = PassiveLex::default();
    let mut prev = None;
    let mut iter = text.char_indices().peekable();
    let mut entries = expected.split_whitespace();
    while let Some((i, c)) = iter.next() {
        let event = lex.step(Event {
            i,
            c,
            prev,
            next: iter.peek().map(|(_, n)| *n),
        });
        let code = match event.role {
            PassiveRole::Text => 'T',
            PassiveRole::EscapeLead => 'B',
            PassiveRole::Escaped => 'E',
            PassiveRole::Open => 'O',
            PassiveRole::Inside => 'I',
            PassiveRole::Close => 'C',
            PassiveRole::Annotation => 'A',
            PassiveRole::SepTop => 'S',
            PassiveRole::SepContained => 'N',
        };
        let actual = format!(
            "{i}:{code}:{}:{}",
            u8::from(event.mentioned_before),
            u8::from(event.mentioned_after)
        );
        assert_eq!(entries.next(), Some(actual.as_str()), "{id} byte {i}");
        prev = Some(c);
    }
    assert!(entries.next().is_none(), "{id}: incomplete input");
}

#[test]
fn ordinary_passive_roles_at_original_byte_offsets() {
    for &(id, text, roles) in ORDINARY {
        check(id, text, roles);
    }
}

#[test]
fn ordinary_physical_breaks_reset_structural_state() {
    for br in ["\n", "\r", "\r\n", "\u{85}", "\u{2028}", "\u{2029}"] {
        for prefix in ["", "rose (", "rose \u{201c}", "ros\u{e9}\\"] {
            for suffix in ["", "moon", "\u{43b}\u{443}\u{43d}\u{430}"] {
                assert_eq!(current_line(&format!("{prefix}{br}{suffix}")), suffix);
            }
        }
        for prefix in ["rose \u{201c}", "rose\\"] {
            for &(id, suffix, roles) in ORDINARY
                .iter()
                .filter(|&&(id, _, _)| matches!(id, "ascii_double" | "escaped_space"))
            {
                check(id, current_line(&format!("{prefix}{br}{suffix}")), roles);
            }
        }
    }
    for sep in ["", "\t", "\u{b}", "\u{c}", "\u{a0}", ".", "?", "!"] {
        let text = format!("rose{sep}moon");
        assert_eq!(current_line(&text), text);
    }
    assert_eq!(current_line("rose\nmoon\u{2029}a"), "a");
    assert_eq!(current_line("rose\nmoon\r\n"), "");
}

#[test]
fn ordinary_separator_roles_control_response_anchor() {
    use super::{Anchor, Response};
    // These neutral phrases contain no label or sentence boundary. Only an
    // oracle-marked top-level semicolon is allowed to move the anchor.
    for &(id, text, roles) in ORDINARY {
        let mut response = Response::default();
        let mut expected = (Anchor::Root, 0);
        let mut it = text.char_indices().peekable();
        let mut prev = None;
        for role in roles.split_whitespace() {
            let (i, c) = it.next().unwrap();
            response.observe(
                text,
                Event {
                    i,
                    c,
                    prev,
                    next: it.peek().map(|(_, n)| *n),
                },
            );
            if role.split(':').nth(1) == Some("S") {
                expected = (Anchor::Imperative, i + c.len_utf8());
            }
            assert!(response.anchor == expected.0, "{id}: anchor at {i}");
            assert_eq!(response.start, expected.1, "{id}: anchor offset at {i}");
            assert!(!response.active, "{id}: neutral material at {i}");
            prev = Some(c);
        }
        assert!(it.next().is_none());
    }
}
