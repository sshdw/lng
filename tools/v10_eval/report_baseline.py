#!/usr/bin/env python3
"""Summarize lng-eval output + timing harness JSON into a baseline report.

No dataset rows are embedded here; pass paths at runtime. Keeps sealed
row-level artifacts wherever the caller puts them (sealed-owner only).
"""
import argparse, json, math, re
from collections import Counter, defaultdict
from pathlib import Path


def wilson(k, n, z=1.96):
    if n <= 0:
        return [0.0, 0.0]
    p = k / n
    den = 1 + z * z / n
    center = (p + z * z / (2 * n)) / den
    half = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n)) / den
    return [max(0.0, center - half), min(1.0, center + half)]


def parse_tables(text):
    sections = {}
    cur = None
    for line in text.splitlines():
        m = re.match(r"^== (.+) ==$", line.strip())
        if m:
            cur = m.group(1)
            sections[cur] = []
            continue
        if cur and line.strip() and not line.startswith("bucket"):
            sections[cur].append(line.strip())
    return sections


def parse_bucket_rows(lines, kind):
    out = []
    for line in lines:
        cols = line.split()
        if kind == "length_dir":
            # ToEn len 1 <t> <v> <rec>% <prec>% <fp>% <m> <w> <fp>
            if len(cols) != 11:
                continue
            label = " ".join(cols[:3])
            nums = cols[3:]
        elif kind == "category":
            if len(cols) != 9:
                continue
            label, nums = cols[0], cols[1:]
        elif kind == "dir":
            if len(cols) != 9:
                continue
            label, nums = cols[0], cols[1:]
        else:
            continue
        try:
            t, v = int(nums[0]), int(nums[1])
            rec = float(nums[2].rstrip("%"))
            prec = float(nums[3].rstrip("%"))
            fp_rate = float(nums[4].rstrip("%"))
            missed, wrong, fp = int(nums[5]), int(nums[6]), int(nums[7])
        except Exception:
            continue
        out.append({
            "bucket": label, "targets": t, "valid": v, "recall_pct": rec,
            "precision_pct": prec, "fp_rate_pct": fp_rate, "missed": missed,
            "abstentions": missed, "wrong": wrong, "fp": fp,
            "fp_wilson95_pct": [100 * x for x in wilson(fp, v)],
        })
    return out


def flag_metrics(pred_path):
    if not pred_path or not Path(pred_path).exists():
        return {}
    stats = defaultdict(Counter)
    for line in open(pred_path, encoding="utf-8"):
        if line.startswith("#") or not line.strip():
            continue
        p = line.rstrip("\n").split("\t")
        if len(p) < 7:
            continue
        cat, dir_, tok, exp, out, status, flags_s = p[:7]
        flags = flags_s.split(",")
        is_target = exp != tok
        okay = out == exp
        for key in [f"flag:{f}" for f in flags] + [f"category:{cat}", f"dir:{dir_}:{cat}"]:
            stats[key]["total"] += 1
            if is_target:
                stats[key]["targets"] += 1
                if okay and out != tok:
                    stats[key]["correct"] += 1
                elif out != tok:
                    stats[key]["wrong"] += 1
                else:
                    stats[key]["missed"] += 1
            else:
                stats[key]["valid"] += 1
                if out != tok:
                    stats[key]["fp"] += 1
    out = {}
    for key, c in sorted(stats.items()):
        d = dict(c)
        d["abstentions"] = c.get("missed", 0)
        d["recall"] = (c.get("correct", 0) / c["targets"]) if c.get("targets") else None
        d["fp_rate"] = (c.get("fp", 0) / c["valid"]) if c.get("valid") else None
        d["fp_wilson95"] = wilson(c.get("fp", 0), c.get("valid", 0)) if c.get("valid") else None
        out[key] = d
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--eval-output", required=True)
    ap.add_argument("--timing", required=True)
    ap.add_argument("--predictions")
    ap.add_argument("--json-out")
    ap.add_argument("--md-out")
    args = ap.parse_args()
    text = Path(args.eval_output).read_text(encoding="utf-8")
    timing = json.loads(Path(args.timing).read_text())
    sections = parse_tables(text)
    report = {
        "lng_eval_overall_line": next((l for l in text.splitlines() if l.startswith("OVERALL")), ""),
        "overall": timing["overall_counts"],
        "overall_timing": timing["overall_timing"],
        "overall_fp_wilson95": wilson(timing["overall_counts"]["fp"], timing["overall_counts"]["valid"]),
        "by_direction": timing["by_direction"],
        "by_category": timing["by_category"],
        "length_direction": parse_bucket_rows(sections.get("by length and direction", []), "length_dir"),
        "flag_metrics": flag_metrics(args.predictions),
    }
    for d in report["by_direction"].values():
        c = d["counts"]
        d["fp_wilson95"] = wilson(c["fp"], c["valid"])
    for d in report["by_category"].values():
        c = d["counts"]
        d["fp_wilson95"] = wilson(c["fp"], c["valid"])
    # Suite target metrics
    cat = report["by_category"]
    fm = report["flag_metrics"]
    ordinary_t = cat["ordinary_target_to_ru"]["counts"]["targets"] + cat["ordinary_target_to_en"]["counts"]["targets"]
    ordinary_c = cat["ordinary_target_to_ru"]["counts"]["correct"] + cat["ordinary_target_to_en"]["counts"]["correct"]
    mixed = cat["mixed_language"]["counts"]
    mixed_ok = (mixed["targets"] - mixed["missed"] - mixed["wrong"]) + (mixed["valid"] - mixed["fp"])
    slang_t = cat["slang"]["counts"]["targets"]
    slang_c = cat["slang"]["counts"]["correct"]
    typo_t = sum(v["targets"] for k, v in fm.items() if k == "flag:wrong_layout_typo")
    typo_c = sum(v.get("correct", 0) for k, v in fm.items() if k == "flag:wrong_layout_typo")
    report["suite_metrics"] = {
        "ordinary_target_recall": {"correct": ordinary_c, "targets": ordinary_t,
                                    "recall_pct": 100 * ordinary_c / ordinary_t if ordinary_t else None,
                                    "threshold_pct": 99.0},
        "slang_target_recall": {"correct": slang_c, "targets": slang_t,
                                 "recall_pct": 100 * slang_c / slang_t if slang_t else None,
                                 "threshold_pct": 97.0},
        "slang_heldout_target_recall": {
            "correct": sum(v.get("correct", 0) for k, v in fm.items() if k == "flag:slang_heldout"),
            "targets": sum(v.get("targets", 0) for k, v in fm.items() if k == "flag:slang_heldout"),
        },
        "slang_core_target_recall": {
            "correct": sum(v.get("correct", 0) for k, v in fm.items() if k == "flag:slang_core"),
            "targets": sum(v.get("targets", 0) for k, v in fm.items() if k == "flag:slang_core"),
        },
        "mixed_token_accuracy": {"correct": mixed_ok, "total": mixed["total"],
                                  "accuracy_pct": 100 * mixed_ok / mixed["total"] if mixed["total"] else None,
                                  "threshold_pct": 97.0,
                                  "valid_fp": mixed["fp"], "target_missed": mixed["missed"],
                                  "target_wrong": mixed["wrong"]},
        "typo_exact_spelling_target_recall": {"correct": typo_c, "targets": typo_t,
                                              "recall_pct": 100 * typo_c / typo_t if typo_t else None},
    }
    if args.json_out:
        Path(args.json_out).write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    # Markdown aggregate table (no row-level errors)
    lines = []
    lines.append("### Overall baseline v9.0.1 (fresh session)")
    o = report["overall"]
    ci = report["overall_fp_wilson95"]
    ot = report["overall_timing"]
    lines.append(f"- rows={o['total']} targets={o['targets']} valid={o['valid']} correct={o['correct']} missed={o['missed']} (abstentions={o['abstentions']}) wrong={o['wrong']} fp={o['fp']} recall={100*o['recall']:.2f}% precision={o['changed'] and 100*o['correct']/o['changed'] or 0:.2f}% fp_rate={100*o['fp_rate']:.3f}% (Wilson95 [{100*ci[0]:.3f}%, {100*ci[1]:.3f}%])")
    lines.append(f"- timing ns: p50={ot['p50_ns']} p95={ot['p95_ns']} p99={ot['p99_ns']} mean={ot['mean_ns']} max={ot['max_ns']}")
    lines.append("\n### By direction")
    lines.append("| dir | targets | valid | recall | missed/abst | wrong | fp | fp_rate (Wilson95) | p50/p95/p99 ns |")
    lines.append("|---|---:|---:|---:|---:|---:|---:|---|---|")
    for d in ("ToRu", "ToEn"):
        x = report["by_direction"][d]; c = x["counts"]; t = x["timing"]; w = x["fp_wilson95"]
        lines.append(f"| {d} | {c['targets']} | {c['valid']} | {100*c['recall']:.2f}% | {c['missed']}/{c['abstentions']} | {c['wrong']} | {c['fp']} | {100*c['fp_rate']:.3f}% ({100*w[0]:.3f}–{100*w[1]:.3f}%) | {t['p50_ns']}/{t['p95_ns']}/{t['p99_ns']} |")
    lines.append("\n### By category")
    lines.append("| category | targets | valid | recall | missed/abst | wrong | fp | fp_rate (Wilson95) | p50/p95/p99 ns |")
    lines.append("|---|---:|---:|---:|---:|---:|---:|---|---|")
    for name in sorted(report["by_category"]):
        x = report["by_category"][name]; c = x["counts"]; t = x["timing"]; w = x["fp_wilson95"]
        rec = f"{100*c['recall']:.2f}%" if c["targets"] else "—"
        ci_s = f"{100*c['fp_rate']:.3f}% ({100*w[0]:.3f}–{100*w[1]:.3f}%)" if c["valid"] else "—"
        lines.append(f"| {name} | {c['targets']} | {c['valid']} | {rec} | {c['missed']}/{c['abstentions']} | {c['wrong']} | {c['fp']} | {ci_s} | {t['p50_ns']}/{t['p95_ns']}/{t['p99_ns']} |")
    lines.append("\n### By length and direction")
    lines.append("| bucket | targets | valid | recall | missed/abst | wrong | fp | fp_rate (Wilson95) |")
    lines.append("|---|---:|---:|---:|---:|---:|---:|---|")
    for row in report["length_direction"]:
        if row["targets"] == 0 and row["valid"] == 0:
            continue
        rec = f"{row['recall_pct']:.2f}%" if row["targets"] else "—"
        w = row["fp_wilson95_pct"]
        ci_s = f"{row['fp_rate_pct']:.3f}% ({w[0]:.3f}–{w[1]:.3f}%)" if row["valid"] else "—"
        lines.append(f"| {row['bucket']} | {row['targets']} | {row['valid']} | {rec} | {row['missed']}/{row['abstentions']} | {row['wrong']} | {row['fp']} | {ci_s} |")
    lines.append("\n### Suite metrics (baseline v9.0.1)")
    sm = report["suite_metrics"]
    lines.append(f"- ordinary target recall: {sm['ordinary_target_recall']['correct']}/{sm['ordinary_target_recall']['targets']} = {sm['ordinary_target_recall']['recall_pct']:.2f}% (target >=99%)")
    lines.append(f"- slang target recall: {sm['slang_target_recall']['correct']}/{sm['slang_target_recall']['targets']} = {sm['slang_target_recall']['recall_pct']:.2f}% (target >=97%); heldout {sm['slang_heldout_target_recall']['correct']}/{sm['slang_heldout_target_recall']['targets']}, core {sm['slang_core_target_recall']['correct']}/{sm['slang_core_target_recall']['targets']}")
    lines.append(f"- mixed-language token accuracy: {sm['mixed_token_accuracy']['correct']}/{sm['mixed_token_accuracy']['total']} = {sm['mixed_token_accuracy']['accuracy_pct']:.2f}% (target >=97%); valid FP={sm['mixed_token_accuracy']['valid_fp']}, target missed={sm['mixed_token_accuracy']['target_missed']}, target wrong={sm['mixed_token_accuracy']['target_wrong']}")
    lines.append(f"- typo exact-spelling target recall: {sm['typo_exact_spelling_target_recall']['correct']}/{sm['typo_exact_spelling_target_recall']['targets']} = {sm['typo_exact_spelling_target_recall']['recall_pct']:.2f}%")
    md = "\n".join(lines) + "\n"
    if args.md_out:
        Path(args.md_out).write_text(md, encoding="utf-8")
    print(md)


if __name__ == "__main__":
    main()
