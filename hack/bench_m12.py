#!/usr/bin/env python3
"""Reproducible M12 benchmark for `graphula`:
  1. 10,000-rule (20,000-node) single-point `eval --json` end-to-end CLI timing (median of N runs).
  2. 100,000-record `batch` on `fixtures/web-categorization.json` comparing document `--json`
     against streaming `--jsonl` across `--jobs 1, 2, 4, 8` (wall time, rec/s, peak RSS).
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import platform
import re
import statistics
import subprocess
import tempfile
import time
from typing import Any, Dict, List, Optional, Tuple

ROOT = Path(__file__).resolve().parents[1]


def _run_timed(cmd: List[str], discard_stdout: bool = True) -> Tuple[float, Optional[float]]:
    sys_name = platform.system()
    time_bin = Path("/usr/bin/time")
    wrapped = cmd
    mode = "none"
    if time_bin.is_file():
        if sys_name == "Darwin":
            wrapped = [str(time_bin), "-l", *cmd]
            mode = "darwin"
        elif sys_name == "Linux":
            wrapped = [str(time_bin), "-v", *cmd]
            mode = "linux"

    t0 = time.perf_counter()
    res = subprocess.run(
        wrapped,
        stdout=subprocess.DEVNULL if discard_stdout else subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        check=False,
    )
    wall_s = time.perf_counter() - t0
    if res.returncode != 0:
        raise RuntimeError(f"command failed (exit {res.returncode}): {' '.join(cmd)}\n{res.stderr.strip()}")

    rss_mb: Optional[float] = None
    if mode == "darwin":
        m = re.search(r"(\d+)\s+maximum resident set size", res.stderr)
        if m:
            rss_mb = int(m.group(1)) / (1024.0 * 1024.0)
    elif mode == "linux":
        m = re.search(r"Maximum resident set size \(kbytes\):\s*(\d+)", res.stderr)
        if m:
            rss_mb = int(m.group(1)) / 1024.0
    return wall_s, rss_mb


def _build_10k_rule_graph(n_rules: int) -> Dict[str, Any]:
    nodes: List[Dict[str, Any]] = []
    for i in range(n_rules):
        nodes.append(
            {
                "id": f"r{i}",
                "value_type": "num",
                "citations": [],
                "expr": {
                    "op": "when",
                    "cond": {
                        "op": "cmp",
                        "cmp": ">=",
                        "lhs": {"op": "param", "name": "x"},
                        "rhs": {"op": "const", "value": str(i + 1)},
                    },
                    "then": {"op": "const", "value": "1"},
                    "else": {"op": "const", "value": "0"},
                },
            }
        )
        if i == 0:
            nodes.append(
                {
                    "id": "s0",
                    "value_type": "num",
                    "citations": [],
                    "expr": {"op": "ref", "node": "r0"},
                }
            )
        else:
            nodes.append(
                {
                    "id": f"s{i}",
                    "value_type": "num",
                    "citations": [],
                    "expr": {
                        "op": "add",
                        "lhs": {"op": "ref", "node": f"s{i - 1}"},
                        "rhs": {"op": "ref", "node": f"r{i}"},
                    },
                }
            )
    return {
        "schema": "graphula/v1",
        "id": f"bench-{n_rules}-rules",
        "title": f"Synthetic {n_rules}-rule threshold chain",
        "params": [
            {"name": "x", "min": "0", "max": str(n_rules), "default": str(n_rules // 2)}
        ],
        "circumstances": [],
        "nodes": nodes,
    }


def main() -> int:
    ap = argparse.ArgumentParser(description="Reproducible Graphula M12 EvalPlan + streaming batch benchmark")
    ap.add_argument("--bin", default=str(ROOT / "target" / "release" / "graphula"))
    ap.add_argument("--n-rules", type=int, default=10000)
    ap.add_argument("--n-records", type=int, default=100000)
    ap.add_argument("--reps", type=int, default=3)
    ap.add_argument("--jobs", default="1,2,4,8")
    ap.add_argument("--json", action="store_true")
    args = ap.parse_args()

    bin_path = Path(args.bin)
    if not bin_path.is_file():
        raise SystemExit(f"missing release binary: {bin_path}")
    web_cat = ROOT / "fixtures" / "web-categorization.json"
    jobs_list = [int(x.strip()) for x in args.jobs.split(",") if x.strip()]

    with tempfile.TemporaryDirectory(prefix="graphula_m12_bench_") as td:
        tmp = Path(td)

        # 1. 10k-rule eval
        g10k_path = tmp / f"rules_{args.n_rules}.json"
        g10k_path.write_text(json.dumps(_build_10k_rule_graph(args.n_rules)), encoding="utf-8")
        last_node = f"s{args.n_rules - 1}"
        eval_times: List[float] = []
        eval_rss: List[float] = []
        for _ in range(args.reps):
            w, r = _run_timed(
                [
                    str(bin_path),
                    "eval",
                    str(g10k_path),
                    "--param",
                    f"x={args.n_rules // 2}",
                    "--output",
                    last_node,
                    "--json",
                ]
            )
            eval_times.append(w * 1000.0)
            if r is not None:
                eval_rss.append(r)

        # 2. 100k-record batch (document vs streaming across --jobs)
        recs_path = tmp / f"webcat_{args.n_records}.jsonl"
        with recs_path.open("w", encoding="utf-8") as fh:
            for i in range(args.n_records):
                fh.write(
                    f'{{"id":"r-{i}","params":{{"lexical_entropy":"{i % 101}",'
                    f'"brand_similarity":"{(i * 7) % 101}","script_obfuscation":"{(i * 13) % 101}"}}}}\n'
                )

        batch_rows: List[Dict[str, Any]] = []
        for mode, flag, j_list in [
            ("document", "--json", [1]),
            ("streaming", "--jsonl", jobs_list),
        ]:
            for j in j_list:
                times_ms: List[float] = []
                rss_vals: List[float] = []
                for _ in range(args.reps):
                    w, r = _run_timed(
                        [
                            str(bin_path),
                            "batch",
                            str(web_cat),
                            "--input",
                            str(recs_path),
                            flag,
                            "--jobs",
                            str(j),
                        ]
                    )
                    times_ms.append(w * 1000.0)
                    if r is not None:
                        rss_vals.append(r)
                med_ms = statistics.median(times_ms)
                batch_rows.append(
                    {
                        "mode": mode,
                        "flag": flag,
                        "jobs": j,
                        "n_records": args.n_records,
                        "median_ms": round(med_ms, 2),
                        "min_ms": round(min(times_ms), 2),
                        "rec_per_s": round(args.n_records / (med_ms / 1000.0), 1),
                        "max_rss_mb": round(max(rss_vals), 2) if rss_vals else None,
                    }
                )

    payload = {
        "schema": "graphula.m12-bench/v1",
        "reps": args.reps,
        "rules_eval": {
            "n_rules": args.n_rules,
            "n_nodes": args.n_rules * 2,
            "median_ms": round(statistics.median(eval_times), 2),
            "min_ms": round(min(eval_times), 2),
            "max_rss_mb": round(max(eval_rss), 2) if eval_rss else None,
        },
        "batch": batch_rows,
    }
    if args.json:
        print(json.dumps(payload, indent=2))
        return 0

    re_info = payload["rules_eval"]
    print(
        f"### 1. {re_info['n_rules']:,}-Rule ({re_info['n_nodes']:,}-Node) CLI `eval --json` "
        f"(median of {args.reps} runs): {re_info['median_ms']:.2f} ms (min {re_info['min_ms']:.2f} ms, RSS {re_info['max_rss_mb']} MB)"
    )
    print()
    print(f"### 2. {args.n_records:,}-Record `batch` on `fixtures/web-categorization.json` (median of {args.reps} runs)")
    print("| Mode | Flag | `--jobs` | Median Wall (ms) | Throughput (rec/s) | Peak RSS (MB) |")
    print("|---|---|---:|---:|---:|---:|")
    for row in batch_rows:
        print(
            f"| {row['mode']} | `{row['flag']}` | {row['jobs']} | "
            f"{row['median_ms']:.2f} | {row['rec_per_s']:,.1f} | {row['max_rss_mb']} |"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
