#!/usr/bin/env python3
"""Reproducible M12 benchmark for `graphula`:
  1. 10,000-rule (20,000-node) single-point `eval --json` end-to-end CLI timing (median of N runs).
  2. 100,000-record `batch` on `fixtures/web-categorization.json` comparing document `--json`
     against streaming `--jsonl` across `--jobs 1, 2, 4, 8` (wall time, rec/s, peak RSS).
  3. M12 §3.7: 1,000-rule sparse `tag_if` set-valued graph over 10,000 records (~17 matching
     rules/record), comparing full `batch --jsonl` vs `--fired-only` (wall time, output bytes,
     bytes/record, peak RSS).
  4. M12 §3.5: 25,000-record listed `tune2d` on a 20x20 grid (400 cells, 400 regions), comparing
     `--all-border-records` vs default (`16`) vs `--max-border-records 4` (JSON bytes, wall time,
     peak RSS).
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


def _run_timed(
    cmd: List[str],
    stdout_path: Optional[Path] = None,
) -> Tuple[float, Optional[float], Optional[int]]:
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
    if stdout_path is not None:
        with stdout_path.open("wb") as out_fh:
            res = subprocess.run(
                wrapped,
                stdout=out_fh,
                stderr=subprocess.PIPE,
                text=True,
                check=False,
            )
    else:
        res = subprocess.run(
            wrapped,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
            text=True,
            check=False,
        )
    wall_s = time.perf_counter() - t0
    if res.returncode != 0:
        raise RuntimeError(
            f"command failed (exit {res.returncode}): {' '.join(cmd)}\n{res.stderr.strip()}"
        )

    rss_mb: Optional[float] = None
    if mode == "darwin":
        m = re.search(r"(\d+)\s+maximum resident set size", res.stderr)
        if m:
            rss_mb = int(m.group(1)) / (1024.0 * 1024.0)
    elif mode == "linux":
        m = re.search(r"Maximum resident set size \(kbytes\):\s*(\d+)", res.stderr)
        if m:
            rss_mb = int(m.group(1)) / 1024.0

    out_bytes = stdout_path.stat().st_size if stdout_path is not None else None
    return wall_s, rss_mb, out_bytes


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


def _build_sparse_tag_graph(n_rules: int) -> Dict[str, Any]:
    """Build `n_rules` `tag_if` rules (1 circumstance guard + 2 thresholds each) unioned into `tags`.

    10 buckets x (n_rules/10) windowed rules per bucket; uniform x in [0, 1000) fires ~17/1000 rules.
    """
    n_buckets = 10
    per_bucket = max(1, n_rules // n_buckets)
    step = 1000 // per_bucket if per_bucket <= 1000 else 1
    window = max(1, int(round(170 * (1000.0 / max(1, n_rules)))))
    if n_rules == 1000:
        # 10 buckets of 100 rules at starts 0, 10, ..., 990 with window width 180 -> ~17.1 matches/record.
        step = 10
        window = 180

    args: List[Dict[str, Any]] = []
    for i in range(n_rules):
        b = i % n_buckets
        k = i // n_buckets
        lo = (k * step) % 1000
        hi = lo + window
        args.append(
            {
                "op": "tag_if",
                "label": f"rule_{i:04d}",
                "tag": f"tag_{i:04d}",
                "cond": {
                    "op": "and",
                    "args": [
                        {"op": "circumstance_eq", "name": "bucket", "value": f"b{b}"},
                        {
                            "op": "cmp",
                            "cmp": ">=",
                            "lhs": {"op": "param", "name": "x"},
                            "rhs": {"op": "const", "value": str(lo)},
                        },
                        {
                            "op": "cmp",
                            "cmp": "<",
                            "lhs": {"op": "param", "name": "x"},
                            "rhs": {"op": "const", "value": str(hi)},
                        },
                    ],
                },
            }
        )

    return {
        "schema": "graphula/v1",
        "id": f"bench-sparse-tags-{n_rules}",
        "title": f"Synthetic {n_rules}-rule sparse tag_if graph",
        "params": [
            {"name": "x", "min": "0", "max": "1200", "default": "500"},
        ],
        "circumstances": [
            {
                "name": "bucket",
                "values": [f"b{b}" for b in range(n_buckets)],
                "default": "b0",
            }
        ],
        "nodes": [
            {
                "id": "tags",
                "value_type": "set",
                "citations": [],
                "expr": {"op": "set_union", "args": args},
            }
        ],
    }


def _build_tune2d_grid_graph() -> Dict[str, Any]:
    return {
        "schema": "graphula/v1",
        "id": "bench-tune2d-borders",
        "title": "Synthetic 2-threshold border density benchmark",
        "params": [
            {"name": "tx", "min": "0", "max": "100", "default": "50"},
            {"name": "ty", "min": "0", "max": "100", "default": "50"},
            {"name": "x", "min": "0", "max": "100", "default": "50"},
            {"name": "y", "min": "0", "max": "100", "default": "50"},
        ],
        "circumstances": [],
        "nodes": [
            {
                "id": "verdict",
                "value_type": "sym",
                "citations": [],
                "expr": {
                    "op": "when",
                    "label": "gate",
                    "cond": {
                        "op": "and",
                        "args": [
                            {
                                "op": "cmp",
                                "cmp": ">=",
                                "lhs": {"op": "param", "name": "x"},
                                "rhs": {"op": "param", "name": "tx"},
                            },
                            {
                                "op": "cmp",
                                "cmp": ">=",
                                "lhs": {"op": "param", "name": "y"},
                                "rhs": {"op": "param", "name": "ty"},
                            },
                        ],
                    },
                    "then": {"op": "sym", "value": "pos"},
                    "else": {"op": "sym", "value": "neg"},
                },
            }
        ],
    }


def main() -> int:
    ap = argparse.ArgumentParser(description="Reproducible Graphula M12 benchmark suite")
    ap.add_argument("--bin", default=str(ROOT / "target" / "release" / "graphula"))
    ap.add_argument("--n-rules", type=int, default=10000)
    ap.add_argument("--n-records", type=int, default=100000)
    ap.add_argument("--sparse-rules", type=int, default=1000)
    ap.add_argument("--sparse-records", type=int, default=10000)
    ap.add_argument("--sparse-jobs", type=int, default=4)
    ap.add_argument("--tune2d-records", type=int, default=25000)
    ap.add_argument("--tune2d-grid", type=int, default=19, help="Distinct x and y thresholds (grid+1)^2 cells")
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
            w, r, _ = _run_timed(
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
                    w, r, _ = _run_timed(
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

        # 3. M12 §3.7: sparse 1,000-rule tag_if graph (full vs --fired-only)
        sparse_graph_path = tmp / f"sparse_{args.sparse_rules}.json"
        sparse_graph_path.write_text(
            json.dumps(_build_sparse_tag_graph(args.sparse_rules)), encoding="utf-8"
        )
        sparse_recs_path = tmp / f"sparse_recs_{args.sparse_records}.jsonl"
        with sparse_recs_path.open("w", encoding="utf-8") as fh:
            for i in range(args.sparse_records):
                x = (i * 97) % 1000
                b = i % 10
                fh.write(
                    f'{{"id":"s-{i}","circumstances":{{"bucket":"b{b}"}},"params":{{"x":"{x}"}}}}\n'
                )

        sparse_rows: List[Dict[str, Any]] = []
        mean_tags_matched: Optional[float] = None
        for label, extra in [("full", []), ("fired-only", ["--fired-only"])]:
            cmd = [
                str(bin_path),
                "batch",
                str(sparse_graph_path),
                "--input",
                str(sparse_recs_path),
                "--output",
                "tags",
                "--jsonl",
                "--jobs",
                str(args.sparse_jobs),
                *extra,
            ]
            # Measure exact output size on one pass, then time cleanly into DEVNULL.
            out_file = tmp / f"sparse_out_{label}.jsonl"
            _, _, out_bytes = _run_timed(cmd, stdout_path=out_file)
            assert out_bytes is not None
            if label == "fired-only":
                total_tags = 0
                total_branches = 0
                counted = 0
                with out_file.open("r", encoding="utf-8") as fh:
                    for line in fh:
                        obj = json.loads(line)
                        if "outputs" in obj:
                            tags_val = obj["outputs"]["tags"].get("tags", [])
                            total_tags += len(tags_val)
                            total_branches += len(obj.get("active_branches", []))
                            counted += 1
                assert counted == args.sparse_records
                mean_tags_matched = round(total_tags / counted, 2)
                assert total_branches == total_tags, (total_branches, total_tags)
            out_file.unlink()

            times_ms = []
            rss_vals = []
            for _ in range(args.reps):
                w, r, _ = _run_timed(cmd)
                times_ms.append(w * 1000.0)
                if r is not None:
                    rss_vals.append(r)
            med_ms = statistics.median(times_ms)
            sparse_rows.append(
                {
                    "mode": label,
                    "n_rules": args.sparse_rules,
                    "n_records": args.sparse_records,
                    "jobs": args.sparse_jobs,
                    "median_ms": round(med_ms, 2),
                    "rec_per_s": round(args.sparse_records / (med_ms / 1000.0), 1),
                    "output_bytes": out_bytes,
                    "bytes_per_record": round(out_bytes / args.sparse_records, 1),
                    "max_rss_mb": round(max(rss_vals), 2) if rss_vals else None,
                }
            )

        # 4. M12 §3.5: bounded tune2d border witness lists (25k records on 20x20 grid = 400 cells)
        t2_graph_path = tmp / "tune2d_grid.json"
        t2_graph_path.write_text(json.dumps(_build_tune2d_grid_graph()), encoding="utf-8")
        t2_recs_path = tmp / f"tune2d_recs_{args.tune2d_records}.jsonl"
        g_dim = args.tune2d_grid
        with t2_recs_path.open("w", encoding="utf-8") as fh:
            for i in range(args.tune2d_records):
                gx = 5 * ((i % g_dim) + 1)
                gy = 5 * (((i // g_dim) % g_dim) + 1)
                exp = "pos" if (gx >= 50 and gy >= 50) else "neg"
                fh.write(
                    f'{{"id":"t-{i}","params":{{"x":"{gx}","y":"{gy}"}},"expected":{{"verdict":"{exp}"}}}}\n'
                )

        tune2d_rows: List[Dict[str, Any]] = []
        tune2d_meta: Dict[str, int] = {}
        for label, extra in [
            ("all (--all-border-records)", ["--all-border-records"]),
            ("default (16)", []),
            ("cap=4 (--max-border-records 4)", ["--max-border-records", "4"]),
        ]:
            cmd = [
                str(bin_path),
                "tune2d",
                str(t2_graph_path),
                "--input",
                str(t2_recs_path),
                "--param-x",
                "tx",
                "--param-y",
                "ty",
                "--output",
                "verdict",
                "--positive",
                "pos",
                "--json",
                *extra,
            ]
            out_file = tmp / f"tune2d_{label.split()[0]}.json"
            _, _, out_bytes = _run_timed(cmd, stdout_path=out_file)
            assert out_bytes is not None
            if not tune2d_meta:
                doc = json.loads(out_file.read_text(encoding="utf-8"))
                tune2d_meta = {
                    "cells_count": doc["cells_count"],
                    "regions_count": doc["regions_count"],
                    "borders_count": sum(len(r["boundaries"]) for r in doc["regions"]),
                }
            out_file.unlink()

            times_ms = []
            rss_vals = []
            for _ in range(args.reps):
                w, r, _ = _run_timed(cmd)
                times_ms.append(w * 1000.0)
                if r is not None:
                    rss_vals.append(r)
            med_ms = statistics.median(times_ms)
            tune2d_rows.append(
                {
                    "mode": label,
                    "n_records": args.tune2d_records,
                    "median_ms": round(med_ms, 2),
                    "output_bytes": out_bytes,
                    "output_mb": round(out_bytes / (1024.0 * 1024.0), 2),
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
        "sparse_fired_only": {
            "n_rules": args.sparse_rules,
            "n_records": args.sparse_records,
            "jobs": args.sparse_jobs,
            "mean_matched_tags": mean_tags_matched,
            "rows": sparse_rows,
        },
        "tune2d_borders": {
            "n_records": args.tune2d_records,
            **tune2d_meta,
            "rows": tune2d_rows,
        },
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
    print(
        f"### 2. {args.n_records:,}-Record `batch` on `fixtures/web-categorization.json` (median of {args.reps} runs)"
    )
    print("| Mode | Flag | `--jobs` | Median Wall (ms) | Throughput (rec/s) | Peak RSS (MB) |")
    print("|---|---|---:|---:|---:|---:|")
    for row in batch_rows:
        print(
            f"| {row['mode']} | `{row['flag']}` | {row['jobs']} | "
            f"{row['median_ms']:.2f} | {row['rec_per_s']:,.1f} | {row['max_rss_mb']} |"
        )
    print()
    print(
        f"### 3. M12 §3.7: {args.sparse_rules:,}-Rule Sparse `tag_if` Batch "
        f"({args.sparse_records:,} records, mean {mean_tags_matched} matches/record, `--jsonl --jobs {args.sparse_jobs}`)"
    )
    print("| Mode | Median Wall (ms) | Throughput (rec/s) | Output Bytes | Bytes/Record | Peak RSS (MB) |")
    print("|---|---:|---:|---:|---:|---:|")
    for row in sparse_rows:
        print(
            f"| {row['mode']} | {row['median_ms']:.2f} | {row['rec_per_s']:,.1f} | "
            f"{row['output_bytes']:,} | {row['bytes_per_record']:,.1f} | {row['max_rss_mb']} |"
        )
    print()
    print(
        f"### 4. M12 §3.5: {args.tune2d_records:,}-Record Listed `tune2d` "
        f"({tune2d_meta['cells_count']} cells, {tune2d_meta['regions_count']} regions, "
        f"{tune2d_meta['borders_count']} directed borders)"
    )
    print("| Border Cap | Median Wall (ms) | JSON Output (bytes) | JSON Size (MB) | Peak RSS (MB) |")
    print("|---|---:|---:|---:|---:|")
    for row in tune2d_rows:
        print(
            f"| {row['mode']} | {row['median_ms']:.2f} | {row['output_bytes']:,} | "
            f"{row['output_mb']:.2f} | {row['max_rss_mb']} |"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
