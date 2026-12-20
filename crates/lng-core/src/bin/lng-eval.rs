//! Dataset evaluator for LNG language correction engines.
//!
//! Usage: lng-eval --engine v81|v9|v10 --data file.tsv [--split dev]
//!                  [--fresh-session] [--errors 20]
//!
//! TSV columns:
//! split category length flags dir token expected context_before context_after

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{BufRead, BufReader};

#[derive(Default, Clone)]
struct Bucket {
    total: usize,
    targets: usize,
    valid: usize,
    corrected: usize,
    changed: usize,
    correct: usize,
    missed: usize,
    wrong: usize,
    fp: usize,
}

impl Bucket {
    fn recall(&self) -> f64 {
        if self.targets == 0 {
            0.0
        } else {
            self.correct as f64 / self.targets as f64
        }
    }
    fn precision(&self) -> f64 {
        if self.changed == 0 {
            1.0
        } else {
            self.correct.min(self.changed) as f64 / self.changed as f64
        }
    }
    fn fp_rate(&self) -> f64 {
        if self.valid == 0 {
            0.0
        } else {
            self.fp as f64 / self.valid as f64
        }
    }
    fn add(&mut self, other: &Bucket) {
        self.total += other.total;
        self.targets += other.targets;
        self.valid += other.valid;
        self.corrected += other.corrected;
        self.changed += other.changed;
        self.correct += other.correct;
        self.missed += other.missed;
        self.wrong += other.wrong;
        self.fp += other.fp;
    }
}

struct Row {
    split: String,
    category: String,
    length: usize,
    flags: String,
    dir: String,
    token: String,
    expected: String,
    before: String,
    #[allow(dead_code)]
    after: String,
}

fn parse(line: &str) -> Option<Row> {
    let cols: Vec<&str> = line.split('\t').collect();
    if cols.len() < 9 {
        return None;
    }
    Some(Row {
        split: cols[0].to_string(),
        category: cols[1].to_string(),
        length: cols[2].parse().unwrap_or(0),
        flags: cols[3].to_string(),
        dir: cols[4].to_string(),
        token: cols[5].to_string(),
        expected: cols[6].to_string(),
        before: cols[7].to_string(),
        after: cols[8].to_string(),
    })
}

fn run_engine(engine: &str, row: &Row, session: &mut lng_core::Session) -> Option<String> {
    match engine {
        "v81" => {
            let dir = if row.dir == "ToRu" {
                lng_core::v81::Direction::ToRu
            } else {
                lng_core::v81::Direction::ToEn
            };
            lng_core::v81::correction(&row.token, dir)
        }
        "v9" => {
            let dir = if row.dir == "ToRu" {
                lng_core::Direction::ToRu
            } else {
                lng_core::Direction::ToEn
            };
            let out = lng_core::correction_context(&row.token, dir, &row.before, session.prior());
            let observed = out.as_deref().unwrap_or(&row.token);
            session.observe(&row.before, observed);
            out
        }
        "v10" => {
            let dir = if row.dir == "ToRu" {
                lng_core::Direction::ToRu
            } else {
                lng_core::Direction::ToEn
            };
            let decision =
                lng_core::decide_context(&row.token, dir, &row.before, session.prior());
            let out = decision.replacement().map(str::to_string);
            let observed = out.as_deref().unwrap_or(&row.token);
            session.observe(&row.before, observed);
            out
        }
        _ => None,
    }
}

fn len_bucket(n: usize) -> &'static str {
    match n {
        0 | 1 => "1",
        2 => "2",
        3 => "3",
        4 => "4",
        5 => "5",
        6..=10 => "6-10",
        _ => "11+",
    }
}

fn print_table(title: &str, map: &BTreeMap<String, Bucket>) {
    println!("\n== {title} ==");
    println!(
        "{:<28} {:>7} {:>7} {:>7} {:>8} {:>8} {:>8} {:>7} {:>7}",
        "bucket", "targets", "valid", "recall", "prec", "fp_rate", "missed", "wrong", "fp"
    );
    for (k, b) in map {
        println!(
            "{:<28} {:>7} {:>7} {:>7.2}% {:>7.2}% {:>8.3}% {:>8} {:>7} {:>7}",
            k,
            b.targets,
            b.valid,
            b.recall() * 100.0,
            b.precision() * 100.0,
            b.fp_rate() * 100.0,
            b.missed,
            b.wrong,
            b.fp
        );
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let mut engine = "v81".to_string();
    let mut data = Vec::new();
    let mut filter_split: Option<String> = None;
    let mut filter_category: Option<String> = None;
    let mut error_limit = 0usize;
    let mut fresh_session = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--engine" => {
                engine = args[i + 1].clone();
                i += 2;
            }
            "--split" => {
                filter_split = Some(args[i + 1].clone());
                i += 2;
            }
            "--category" => {
                filter_category = Some(args[i + 1].clone());
                i += 2;
            }
            "--errors" => {
                error_limit = args[i + 1].parse().unwrap_or(0);
                i += 2;
            }
            "--fresh-session" => {
                fresh_session = true;
                i += 1;
            }
            other => {
                data.push(other.to_string());
                i += 1;
            }
        }
    }
    if data.is_empty() {
        eprintln!(
            "usage: lng-eval --engine v81|v9|v10 --split dev [--fresh-session] [--errors N] file.tsv..."
        );
        std::process::exit(2);
    }

    let mut overall = Bucket::default();
    let mut by_category: BTreeMap<String, Bucket> = BTreeMap::new();
    let mut by_length: BTreeMap<String, Bucket> = BTreeMap::new();
    let mut by_dir: BTreeMap<String, Bucket> = BTreeMap::new();
    let mut by_flag: BTreeMap<String, Bucket> = BTreeMap::new();
    let mut errors: Vec<String> = Vec::new();
    let mut session = lng_core::Session::default();

    for path in &data {
        let file = fs::File::open(path).unwrap_or_else(|e| panic!("open {path}: {e}"));
        for (line_no, line) in BufReader::new(file).lines().enumerate() {
            let line = line.unwrap();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some(row) = parse(&line) else {
                eprintln!("{path}:{}: bad row", line_no + 1);
                continue;
            };
            if filter_split.as_deref().is_some_and(|s| s != row.split) {
                continue;
            }
            if filter_category
                .as_deref()
                .is_some_and(|s| s != row.category)
            {
                continue;
            }
            if fresh_session {
                session = lng_core::Session::default();
            }
            let out = run_engine(&engine, &row, &mut session);
            let changed = out.as_deref().is_some_and(|o| o != row.token);
            let output = if changed {
                out.clone().unwrap()
            } else {
                row.token.clone()
            };
            let is_target = row.expected != row.token;
            let ok = output == row.expected;
            let mut b = Bucket::default();
            b.total = 1;
            if is_target {
                b.targets = 1;
                if ok && changed {
                    b.correct = 1;
                } else if changed {
                    b.wrong = 1;
                } else {
                    b.missed = 1;
                }
            } else {
                b.valid = 1;
                if changed {
                    b.fp = 1;
                } else {
                    b.correct = 0;
                }
            }
            if changed {
                b.changed = 1;
            }
            if row.category.starts_with("wrong") || row.category.starts_with("seq") {
                b.corrected += usize::from(ok && changed);
            }
            overall.add(&b);
            by_category.entry(row.category.clone()).or_default().add(&b);
            by_length
                .entry(format!("{:<4} len {}", row.dir, len_bucket(row.length)))
                .or_default()
                .add(&b);
            by_length
                .entry(format!("any  len {}", len_bucket(row.length)))
                .or_default()
                .add(&b);
            by_dir.entry(row.dir.clone()).or_default().add(&b);
            for flag in row
                .flags
                .split(',')
                .filter(|f| !f.is_empty() && *f != "none")
            {
                by_flag
                    .entry(format!("{flag} {}", row.dir))
                    .or_default()
                    .add(&b);
            }
            if !ok && errors.len() < error_limit {
                errors.push(format!(
                    "[{}/{}] {} len={} token={:?} expected={:?} got={:?} before={:?}",
                    row.split,
                    row.category,
                    row.dir,
                    row.length,
                    row.token,
                    row.expected,
                    out,
                    row.before
                ));
            }
        }
    }

    println!(
        "engine={} split={}",
        engine,
        filter_split.as_deref().unwrap_or("all")
    );
    println!(
        "OVERALL total={} targets={} valid={} recall={:.2}% precision={:.2}% fp_rate={:.3}% missed={} wrong={} fp={}",
        overall.total,
        overall.targets,
        overall.valid,
        overall.recall() * 100.0,
        overall.precision() * 100.0,
        overall.fp_rate() * 100.0,
        overall.missed,
        overall.wrong,
        overall.fp
    );
    print_table("by category", &by_category);
    print_table("by length and direction", &by_length);
    print_table("by direction", &by_dir);
    print_table("by flag", &by_flag);
    if error_limit > 0 {
        println!("\n== sample errors ({} shown) ==", errors.len());
        for e in errors {
            println!("{e}");
        }
    }
}
