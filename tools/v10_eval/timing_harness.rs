//! Generic per-row timing + count harness for lng-eval-compatible TSV files.
//!
//! Usage:
//!   timing_harness FILE.tsv [--predictions OUT.tsv] [--engine-prior 0.0]
//!
//! Runs a warmup pass, then measures fresh-session `correction_context` latency
//! per row (ns) and reports p50/p95/p99 overall, per category, and per
//! direction as JSON on stdout. This file contains no dataset rows.

use std::collections::BTreeMap;
use std::env;
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::time::Instant;

use lng_core::{correction_context, Direction};

#[allow(dead_code)]
struct Row {
    line_no: usize,
    category: String,
    flags: String,
    dir: Direction,
    dir_s: String,
    token: String,
    expected: String,
    before: String,
    #[allow(dead_code)]
    after: String,
}

#[derive(Default, Clone)]
struct Counts {
    total: usize,
    targets: usize,
    valid: usize,
    changed: usize,
    correct: usize,
    missed: usize,
    wrong: usize,
    fp: usize,
}

impl Counts {
    #[allow(dead_code)]
    fn add(&mut self, other: &Counts) {
        self.total += other.total;
        self.targets += other.targets;
        self.valid += other.valid;
        self.changed += other.changed;
        self.correct += other.correct;
        self.missed += other.missed;
        self.wrong += other.wrong;
        self.fp += other.fp;
    }
    fn record(&mut self, row: &Row, out: &Option<String>) {
        let changed = out.as_deref().is_some_and(|o| o != row.token);
        let actual = out.as_deref().unwrap_or(&row.token);
        let ok = actual == row.expected;
        let is_target = row.expected != row.token;
        self.total += 1;
        if is_target {
            self.targets += 1;
            if ok && changed {
                self.correct += 1;
            } else if changed {
                self.wrong += 1;
            } else {
                self.missed += 1;
            }
        } else {
            self.valid += 1;
            if changed {
                self.fp += 1;
            }
        }
        if changed {
            self.changed += 1;
        }
    }
}

fn percentile(sorted: &[u64], q: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() as f64) * q).ceil() as usize;
    sorted[idx.saturating_sub(1).min(sorted.len() - 1)]
}

fn timing_json(sorted: &[u64]) -> String {
    if sorted.is_empty() {
        return "{\"count\":0}".to_string();
    }
    let n = sorted.len() as f64;
    let mean = sorted.iter().map(|&x| x as f64).sum::<f64>() / n;
    format!(
        "{{\"count\":{},\"p50_ns\":{},\"p95_ns\":{},\"p99_ns\":{},\"mean_ns\":{:.1},\"max_ns\":{}}}",
        sorted.len(),
        percentile(sorted, 0.50),
        percentile(sorted, 0.95),
        percentile(sorted, 0.99),
        mean,
        sorted[sorted.len() - 1]
    )
}

fn counts_json(c: &Counts) -> String {
    let recall = if c.targets > 0 { c.correct as f64 / c.targets as f64 } else { 0.0 };
    let fp_rate = if c.valid > 0 { c.fp as f64 / c.valid as f64 } else { 0.0 };
    format!(
        "{{\"total\":{},\"targets\":{},\"valid\":{},\"correct\":{},\"missed\":{},\"abstentions\":{},\"wrong\":{},\"fp\":{},\"changed\":{},\"recall\":{:.6},\"fp_rate\":{:.6}}}",
        c.total, c.targets, c.valid, c.correct, c.missed, c.missed, c.wrong, c.fp, c.changed,
        recall, fp_rate
    )
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: timing_harness FILE.tsv [--predictions OUT.tsv]");
        std::process::exit(2);
    }
    let path = &args[1];
    let mut pred_path: Option<String> = None;
    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "--predictions" => {
                pred_path = args.get(i + 1).cloned();
                i += 2;
            }
            other => {
                eprintln!("unknown argument {other}");
                std::process::exit(2);
            }
        }
    }
    let file = File::open(path).unwrap_or_else(|e| panic!("open {path}: {e}"));
    let mut rows = Vec::new();
    for (idx, line) in BufReader::new(file).lines().enumerate() {
        let line = line.unwrap();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 9 {
            continue;
        }
        let dir = if cols[4] == "ToRu" { Direction::ToRu } else { Direction::ToEn };
        rows.push(Row {
            line_no: idx + 1,
            category: cols[1].to_string(),
            flags: cols[3].to_string(),
            dir,
            dir_s: cols[4].to_string(),
            token: cols[5].to_string(),
            expected: cols[6].to_string(),
            before: cols[7].to_string(),
            after: cols[8].to_string(),
        });
    }
    // Warmup pass.
    for row in &rows {
        let _ = correction_context(&row.token, row.dir, &row.before, 0.0);
    }
    let mut overall = Counts::default();
    let mut by_cat: BTreeMap<String, Counts> = BTreeMap::new();
    let mut by_dir: BTreeMap<String, Counts> = BTreeMap::new();
    let mut lat_all: Vec<u64> = Vec::with_capacity(rows.len());
    let mut lat_cat: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    let mut lat_dir: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    let mut pred_writer = pred_path.as_ref().map(|p| {
        let f = File::create(p).unwrap_or_else(|e| panic!("create {p}: {e}"));
        let mut w = BufWriter::new(f);
        writeln!(w, "# category\tdir\ttoken\texpected\toutput\tstatus\tflags\tcontext_before").unwrap();
        w
    });
    let measured_start = Instant::now();
    for row in &rows {
        let t0 = Instant::now();
        let out = correction_context(&row.token, row.dir, &row.before, 0.0);
        let ns = t0.elapsed().as_nanos() as u64;
        lat_all.push(ns);
        lat_cat.entry(row.category.clone()).or_default().push(ns);
        lat_dir.entry(row.dir_s.clone()).or_default().push(ns);
        overall.record(row, &out);
        by_cat.entry(row.category.clone()).or_default().record(row, &out);
        by_dir.entry(row.dir_s.clone()).or_default().record(row, &out);
        if let Some(w) = pred_writer.as_mut() {
            let changed = out.as_deref().is_some_and(|o| o != row.token);
            let actual = out.as_deref().unwrap_or(&row.token);
            let ok = actual == row.expected;
            let status = if ok {
                if row.expected != row.token { "correct" } else if changed { "fp" } else { "valid_ok" }
            } else if row.expected != row.token {
                if changed { "wrong" } else { "missed" }
            } else {
                "fp"
            };
            writeln!(
                w,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                row.category,
                row.dir_s,
                row.token,
                row.expected,
                actual,
                status,
                row.flags,
                row.before.replace('\t', " ")
            )
            .unwrap();
        }
    }
    let measured_ns = measured_start.elapsed().as_nanos() as u64;
    if let Some(w) = pred_writer.as_mut() {
        w.flush().unwrap();
    }
    lat_all.sort_unstable();
    for v in lat_cat.values_mut() {
        v.sort_unstable();
    }
    for v in lat_dir.values_mut() {
        v.sort_unstable();
    }
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&format!("  \"rows\":{},\n", rows.len()));
    out.push_str(&format!("  \"measured_total_ns\":{},\n", measured_ns));
    out.push_str(&format!("  \"overall_counts\":{},\n", counts_json(&overall)));
    out.push_str(&format!("  \"overall_timing\":{},\n", timing_json(&lat_all)));
    out.push_str("  \"by_category\":{\n");
    let cats: Vec<&String> = by_cat.keys().collect();
    for (ci, cat) in cats.iter().enumerate() {
        let c = &by_cat[*cat];
        out.push_str(&format!(
            "    \"{}\":{{\"counts\":{},\"timing\":{}}}{}\n",
            cat,
            counts_json(c),
            timing_json(&lat_cat[*cat]),
            if ci + 1 < cats.len() { "," } else { "" }
        ));
    }
    out.push_str("  },\n");
    out.push_str("  \"by_direction\":{\n");
    let dirs: Vec<&String> = by_dir.keys().collect();
    for (di, dir) in dirs.iter().enumerate() {
        let c = &by_dir[*dir];
        out.push_str(&format!(
            "    \"{}\":{{\"counts\":{},\"timing\":{}}}{}\n",
            dir,
            counts_json(c),
            timing_json(&lat_dir[*dir]),
            if di + 1 < dirs.len() { "," } else { "" }
        ));
    }
    out.push_str("  }\n}\n");
    print!("{out}");
    let _ = rows.iter().map(|r| r.line_no).max();
}
