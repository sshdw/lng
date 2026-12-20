//! Public acceptance regression suite for LNG v10.
//!
//! Reads `tests/v10_acceptance.tsv` and drives the public `lng_core` API
//! (`correction_context` + `Session`) without any token allowlist or
//! engine-internal hooks. Every row carries explicit metadata; failures are
//! reported grouped by category and flag.
//!
//! Sequential rows share a `Session` within their `session_group`; `fresh`
//! rows are independent (session prior 0.0).

use std::collections::{BTreeMap, HashMap};

use lng_core::{correction_context, Direction, Session};

const TSV: &str = include_str!("../../../tests/v10_acceptance.tsv");

struct Row {
    id: String,
    category: String,
    dir: Direction,
    token: String,
    before: String,
    after: String,
    expected: String,
    flags: Vec<String>,
    session_group: String,
}

fn parse_rows() -> Vec<Row> {
    let mut rows = Vec::new();
    for (line_no, line) in TSV.lines().enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        assert_eq!(
            cols.len(),
            9,
            "tests/v10_acceptance.tsv:{}: expected 9 columns, got {}",
            line_no + 1,
            cols.len()
        );
        let dir = match cols[2] {
            "ToRu" => Direction::ToRu,
            "ToEn" => Direction::ToEn,
            other => panic!("tests/v10_acceptance.tsv:{}: bad dir {other}", line_no + 1),
        };
        rows.push(Row {
            id: cols[0].to_string(),
            category: cols[1].to_string(),
            dir,
            token: cols[3].to_string(),
            before: cols[4].to_string(),
            after: cols[5].to_string(),
            expected: cols[6].to_string(),
            flags: cols[7]
                .split(',')
                .filter(|f| !f.is_empty())
                .map(str::to_string)
                .collect(),
            session_group: cols[8].to_string(),
        });
    }
    rows
}

fn expected_matches(row: &Row, actual: &str) -> bool {
    row.expected.split('|').any(|alt| {
        if alt == "@unchanged" {
            actual == row.token
        } else {
            actual == alt
        }
    })
}

#[test]
fn v10_public_acceptance_suite() {
    let rows = parse_rows();
    assert!(!rows.is_empty(), "acceptance TSV is empty");

    let mut sessions: HashMap<String, Session> = HashMap::new();
    let mut passed = 0usize;
    let mut failed: Vec<String> = Vec::new();
    let mut known_baseline_failures: Vec<String> = Vec::new();
    let mut category_totals: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut flag_totals: BTreeMap<String, (usize, usize)> = BTreeMap::new();

    for row in &rows {
        let out = if row.session_group == "fresh" {
            correction_context(&row.token, row.dir, &row.before, 0.0)
        } else {
            let session = sessions.entry(row.session_group.clone()).or_default();
            let out = correction_context(&row.token, row.dir, &row.before, session.prior());
            let observed = out.as_deref().unwrap_or(&row.token).to_string();
            session.observe(&row.before, &observed);
            out
        };
        let actual = out.as_deref().unwrap_or(&row.token);
        let ok = expected_matches(row, actual);

        let entry = category_totals.entry(row.category.clone()).or_default();
        entry.0 += 1;
        if !ok {
            entry.1 += 1;
        }
        for flag in &row.flags {
            let fe = flag_totals.entry(flag.clone()).or_default();
            fe.0 += 1;
            if !ok {
                fe.1 += 1;
            }
        }

        // The API receives context by immutable slice; verify the row's
        // recorded context survives reconstructing the token output.
        let reconstructed = format!("{}{}{}", row.before, actual, row.after);
        assert!(reconstructed.starts_with(&row.before));
        assert!(reconstructed.ends_with(&row.after));

        if ok {
            passed += 1;
        } else {
            let known = row.flags.iter().any(|f| f == "baseline_v9_known_miss");
            let line = format!(
                "[{}] category={} dir={:?} token={:?} before={:?} after={:?} expected={:?} got={:?} flags={}",
                row.id,
                row.category,
                row.dir,
                row.token,
                row.before,
                row.after,
                row.expected,
                out,
                row.flags.join(",")
            );
            if known {
                known_baseline_failures.push(line.clone());
            }
            failed.push(line);
        }
    }

    println!(
        "V10 ACCEPTANCE: total={} passed={} failed={} baseline_known={} regressions={}",
        rows.len(),
        passed,
        failed.len(),
        known_baseline_failures.len(),
        failed.len() - known_baseline_failures.len()
    );
    println!("\nPer-category results (failed/total):");
    for (cat, (total, bad)) in &category_totals {
        println!("  {:<34} {:>3}/{:<3} failed", cat, bad, total);
    }
    println!("\nPer-flag results (only flags with failures, failed/total):");
    for (flag, (total, bad)) in &flag_totals {
        if *bad > 0 {
            println!("  {:<34} {:>3}/{:<3} failed", flag, bad, total);
        }
    }
    if !failed.is_empty() {
        println!("\nFailures ({}):", failed.len());
        for line in &failed {
            let known = line.contains("baseline_v9_known_miss");
            println!("  {}{}", if known { "KNOWN-V9 " } else { "FAIL      " }, line);
        }
    }

    assert!(
        failed.is_empty(),
        "v10 acceptance: {} of {} rows failed ({} flagged baseline_v9_known_miss, {} regressions); see category breakdown above",
        failed.len(),
        rows.len(),
        known_baseline_failures.len(),
        failed.len() - known_baseline_failures.len()
    );
}
