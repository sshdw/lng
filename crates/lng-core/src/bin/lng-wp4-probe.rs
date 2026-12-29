//! WP4-K2: a strict local UTF-8 TSV physical-event protocol, not a native adapter.
//! Input: K2, layout, left/right real-bound flags, lo/hi UTF-8 offsets, initial
//! literal text, zero or more explicit events (tab-separated). No word shorthand,
//! arbitrary Unicode as typed input, implicit final Space, gold, or permission flags.
mod wp4_actor;
use std::io::{self, BufRead, Write};
use wp4_actor::{Actor, Layout, Outcome, View};
type R<T> = Result<T, &'static str>;
fn layout(s: &str) -> R<Layout> {
    match s {
        "US" => Ok(Layout::Us),
        "RU" => Ok(Layout::Ru),
        _ => Err("layout"),
    }
}
fn bit(s: &str) -> R<bool> {
    match s {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err("bit"),
    }
}
fn offset(s: &str) -> R<usize> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) || s.len() > 1 && s.starts_with('0') {
        Err("offset")
    } else {
        s.parse().map_err(|_| "offset")
    }
}
fn view<'a>(mut it: impl Iterator<Item = &'a str>) -> R<View> {
    let mut get = || it.next().ok_or("missing view field");
    let v = View {
        field_start: bit(get()?)?,
        field_end: bit(get()?)?,
        lo: offset(get()?)?,
        hi: offset(get()?)?,
        text: get()?.to_owned(),
    };
    if !v.valid() {
        return Err("view offset not UTF-8 boundary/selection");
    }
    Ok(v)
}
enum Op<'a> {
    Stroke(&'a str, bool),
    Down(&'a str, bool),
    Ack(usize),
    Reject(usize),
    Barrier,
    Mouse,
    Focus(bool),
    Ime(bool),
    Unknown,
    External(View),
    ExternalField(View),
    Layout(Option<Layout>),
}
fn op(s: &str) -> R<Op<'_>> {
    Ok(match s {
        _ if s.starts_with("ack:") => Op::Ack(offset(&s[4..])?),
        _ if s.starts_with("reject:") => Op::Reject(offset(&s[7..])?),
        // Idle alone is elapsed time, not a change to the editor. A mouse
        // notification carries no resulting caret/selection; supply view: to rebind.
        "idle" => Op::Barrier,
        "mouse" => Op::Mouse,
        "focus-out" => Op::Focus(false),
        "focus-in" => Op::Focus(true),
        "ime-on" => Op::Ime(true),
        "ime-off" => Op::Ime(false),
        // No text, including the next key, is assumed after a producer we cannot simulate.
        "injected" | "repeat" | "shortcut" | "dead" | "unknown" => Op::Unknown,
        "layout:other" => Op::Layout(None),
        _ if s.starts_with("layout:") => Op::Layout(Some(layout(&s[7..])?)),
        _ if s.starts_with("view:")
            || s.starts_with("paste:")
            || s.starts_with("ime:")
            || s.starts_with("preload:")
            || s.starts_with("caret:")
            || s.starts_with("field:") =>
        {
            let (tag, tail) = s.split_once(':').unwrap();
            let v = view(tail.splitn(5, ':'))?;
            if tag == "field" {
                return Ok(Op::ExternalField(v));
            }
            Op::External(v)
        }
        _ => {
            let mut p = s.split(':');
            let action = p.next();
            let key = p.next().ok_or("event")?;
            let shift = bit(p.next().ok_or("modifier")?)?;
            if key.is_empty()
                || !key.bytes().all(|c| c.is_ascii_alphanumeric())
                || p.next().is_some()
            {
                return Err("physical key syntax");
            }
            match action {
                Some("k") => Op::Stroke(key, shift),
                Some("d") => Op::Down(key, shift),
                _ => return Err("unknown event"),
            }
        }
    })
}
// Percent escape only the list/field delimiters. All other UTF-8 stays literal.
fn esc(s: &str) -> String {
    s.replace('%', "%25")
        .replace('\t', "%09")
        .replace('\n', "%0A")
        .replace('\r', "%0D")
        .replace('|', "%7C")
}
fn emit(n: usize, o: Outcome, diagnostics: bool) -> String {
    let (a, b) = o.typed.map_or((String::new(), String::new()), |(a, b)| {
        (a.to_string(), b.to_string())
    });
    let (ea, eb, rep) = o.edits.map_or(
        (String::new(), String::new(), String::new()),
        |(a, b, r)| (a.to_string(), b.to_string(), r),
    );
    let diag = if diagnostics {
        o.candidates
            .iter()
            .map(|s| esc(s))
            .collect::<Vec<_>>()
            .join("|")
    } else {
        String::new()
    };
    [
        "B2".into(),
        n.to_string(),
        o.epoch.to_string(),
        format!("{:?}", o.layout),
        format!("{:?}", o.anchor),
        format!("{:?}", o.edge),
        o.reason.into(),
        a,
        b,
        o.pre.lo.to_string(),
        esc(&o.pre.text),
        o.post_key.lo.to_string(),
        esc(&o.post_key.text),
        o.after.lo.to_string(),
        esc(&o.after.text),
        o.prior.to_string(),
        o.next_prior.to_string(),
        o.callbacks.to_string(),
        o.observations.to_string(),
        esc(&o.decision),
        esc(&o.direct),
        o.why.to_owned(),
        u8::from(o.replace).to_string(),
        o.retro.to_string(),
        ea,
        eb,
        esc(&rep),
        diag,
    ]
    .join("\t")
}
fn execute(line: &str, capture: bool, diagnostics: bool) -> R<Vec<String>> {
    if line
        .chars()
        .any(|c| matches!(c, '\r' | '\n' | '\0' | '\u{feff}') || (c.is_control() && c != '\t'))
    {
        return Err("forbidden transport scalar");
    }
    let mut it = line.split('\t');
    if it.next() != Some("K2") {
        return Err("expected K2");
    }
    let l = layout(it.next().ok_or("missing layout")?)?;
    let v = view(it.by_ref().take(5))?;
    let ops = it.map(op).collect::<R<Vec<_>>>()?;
    let mut a = Actor::new(v, l, capture);
    let mut out = vec![];
    let mut dispatched = None;
    for (i, op) in ops.into_iter().enumerate() {
        let was_input = matches!(
            op,
            Op::Down(..) | Op::Stroke(..) | Op::Ack(..) | Op::Reject(..) | Op::Unknown
        );
        let o = match op {
            Op::Stroke(k, s) => a.stroke(k, s),
            Op::Down(k, s) => {
                dispatched = a.down(k, s).map(|t| (i, t));
                None
            }
            Op::Ack(n) => a.accept(dispatched.take().filter(|(at, _)| *at == n).map(|(_, t)| t)),
            Op::Reject(n) => {
                if a.reject(dispatched.take().filter(|(at, _)| *at == n).map(|(_, t)| t)) {
                    out.push(format!("I2\t{i}\trejected"));
                }
                None
            }
            Op::Barrier => {
                a.invalidate();
                None
            }
            Op::Mouse => {
                a.uncertain();
                None
            }
            Op::Layout(l) => {
                a.select_layout(l);
                None
            }
            Op::Focus(on) => {
                a.focus(on);
                None
            }
            Op::Ime(on) => {
                a.ime(on);
                None
            }
            Op::Unknown => {
                a.uncertain();
                None
            }
            Op::External(v) => {
                a.external(v);
                None
            }
            Op::ExternalField(v) => {
                a.select_layout(None);
                a.external(v);
                None
            }
        };
        if let Some(o) = o {
            out.push(emit(i, o, diagnostics));
        } else if was_input && a.status() == "unknown_editor" {
            out.push(format!("I2\t{i}\tunknown_editor"));
        }
    }
    out.push(
        [
            "E2".into(),
            a.epoch.to_string(),
            a.view.lo.to_string(),
            a.view.hi.to_string(),
            esc(&a.view.text),
            u8::from(a.pending.is_some()).to_string(),
            a.status().to_owned(),
        ]
        .join("\t"),
    );
    Ok(out)
}
fn stream(
    mut input: impl BufRead,
    mut out: impl Write,
    capture: bool,
    diagnostics: bool,
) -> Result<(), String> {
    let mut bytes = vec![];
    let mut n = 0;
    loop {
        bytes.clear();
        if input
            .read_until(b'\n', &mut bytes)
            .map_err(|e| e.to_string())?
            == 0
        {
            break;
        }
        n += 1;
        if bytes.last() == Some(&b'\n') {
            bytes.pop();
            if bytes.last() == Some(&b'\r') {
                bytes.pop();
            }
        }
        let line = std::str::from_utf8(&bytes).map_err(|_| format!("record {n}: invalid UTF-8"))?;
        for row in execute(line, capture, diagnostics).map_err(|e| format!("record {n}: {e}"))? {
            writeln!(out, "{row}").map_err(|e| e.to_string())?;
        }
    }
    out.flush().map_err(|e| e.to_string())
}
fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let (capture, diag) = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] | ["--trace"] => (true, true),
        ["--audit-actor-on"] => (true, false),
        ["--audit-actor-off"] => (false, false),
        _ => {
            eprintln!("expected --trace, --audit-actor-on, or --audit-actor-off");
            return std::process::ExitCode::FAILURE;
        }
    };
    match stream(
        io::stdin().lock(),
        io::BufWriter::new(io::stdout().lock()),
        capture,
        diag,
    ) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            std::process::ExitCode::FAILURE
        }
    }
}
