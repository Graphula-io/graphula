# Running Graphula: Installation, CLI Options, Environment & Exit Codes

## Prerequisites

All Rust crates and Go SDK packages build **100% offline with zero external package downloads**.

| Tool | Required? | Purpose |
|---|---|---|
| **Rust (`rustc` / `cargo`, 2021 edition)** | Required | Compiles `graphula-ir`, `graphula-core`, `graphula-cli`, and `graphula-ffi` |
| **Go (1.21+, `CGO_ENABLED=0`)** | Required for `bindings/go` & `hack/ci.sh` | Runs stdlib Go SDK (`gofmt`, `go vet`, `go test`) |
| **Python 3** | Required for `hack/ci.sh` | Acceptance scripts and `bindings/python/graphula.py` |
| **`wasm32-unknown-unknown` target** | Optional (required for WASM FFI) | `rustup target add wasm32-unknown-unknown` for `graphula-ffi` `wasm32` builds |
| **C compiler (`cc`)** | Optional (`m2.sh` / `m7.sh`) | Compiles C ABI verification harness against `crates/graphula-ffi/include/graphula.h` |

## Build & Gate Commands

```sh
# 1. Build entire workspace offline (debug or release)
cargo build --workspace
cargo build --release -p graphula-cli

# 2. Run the full single commit gate (formats, Rust + wasm32 + Go tests, M0–M11 gates, DCO)
sh hack/ci.sh

# 3. Run performance/work-count benchmarks or randomized differential soak
sh hack/bench.sh
sh hack/soak.sh
```

---

## Complete CLI Reference (`graphula`)

Every analysis subcommand accepts `--json` for canonical machine-readable output (unless producing standalone HTML via `--out` or `--html`). Multiple `--param`, `--circumstance`, `--output`, `--where`, and `--target` flags can be repeated. Pass `missing` as a param/circumstance value to mark a fact explicitly unresolved, or `--strict-missing` to disable schema default fallback.

| Subcommand | Synopsis & Key Flags |
|---|---|
| `version` | `graphula version [--json]` |
| `validate` | `graphula validate <graph.json> [--json]` |
| `eval` | `graphula eval <graph.json> [-c\|--circumstance k=v\|missing]... [-p\|--param k=v\|missing]... [--strict-missing] [--axis name [--min lo] [--max hi]] [--output id]... [--json]` |
| `atlas` | `graphula atlas <graph.json> --axis name [--min lo] [--max hi] [--circumstance k=v\|missing]... [--param k=v\|missing]... [--strict-missing] [--output id]... [--json]` |
| `atlas2d` | `graphula atlas2d <graph.json> --axis-x name [--min-x lo] [--max-x hi] --axis-y name [--min-y lo] [--max-y hi] [--max-cells N] [--circumstance k=v\|missing]... [--param k=v\|missing]... [--strict-missing] [--output id]... [--json]` |
| `cliffs` | `graphula cliffs <graph.json> --axis name [--min lo] [--max hi] [--at val] [--circumstance k=v\|missing]... [--param k=v\|missing]... [--strict-missing] [--output id]... [--json]` |
| `diff` | `graphula diff <graph.json> [--axis name [--min lo] [--max hi]] [--a-circumstance k=v\|missing]... [--a-param k=v\|missing]... [--b-circumstance k=v\|missing]... [--b-param k=v\|missing]... [--strict-missing] [--output id]... [--json]` |
| `verify` | `graphula verify <graph.json> --oracle <cmd> --rule <rule_id> --axis name [--min lo] [--max hi] --output <node> [--unit usd] [--grid step] [--context k=v]... [--circumstance k=v\|missing]... [--param k=v\|missing]... [--strict-missing] [--json]` |
| `probe` | `graphula probe --oracle <cmd> --rule <rule_id> --axis name --min lo --max hi [--max-depth 8] [--min-span 1] [--grid step] [--unit usd] [--context k=v]... [--circumstance k=v]... [--param k=v\|missing]... [--json]` |
| `optimize` | `graphula optimize <graph.json> --axis name [--min lo] [--max hi] (--maximize node \| --minimize node) [--where expr]... [--circumstance k=v\|missing]... [--param k=v\|missing]... [--strict-missing] [--output id]... [--json]` |
| `optimize2d` | `graphula optimize2d <graph.json> --axis-x name [--min-x lo] [--max-x hi] --axis-y name [--min-y lo] [--max-y hi] [--max-cells N] (--maximize node \| --minimize node) [--where expr]... [--circumstance k=v\|missing]... [--param k=v\|missing]... [--strict-missing] [--output id]... [--json]` |
| `flip` | `graphula flip <graph.json> --axis name [--min lo] [--max hi] --at val --target expr... [--step val] [--circumstance k=v\|missing]... [--param k=v\|missing]... [--strict-missing] [--output id]... [--json]` |
| `flip2d` | `graphula flip2d <graph.json> --axis-x name [--min-x lo] [--max-x hi] --at-x val --axis-y name [--min-y lo] [--max-y hi] --at-y val [--weight-x 1] [--weight-y 1] [--step val] [--max-cells N] --target expr... [--circumstance k=v\|missing]... [--param k=v\|missing]... [--strict-missing] [--output id]... [--json]` |
| `transition` | `graphula transition <graph_a.json> <graph_b.json> --axis name [--min lo] [--max hi] [--circumstance k=v\|missing]... [--param k=v\|missing]... [--a-circumstance k=v\|missing]... [--a-param k=v\|missing]... [--b-circumstance k=v\|missing]... [--b-param k=v\|missing]... [--strict-missing] [--output id]... [--json]` |
| `rank-axes` | `graphula rank-axes <graph.json> [--circumstance k=v\|missing]... [--param k=v\|missing]... [--strict-missing] [--output id]... [--json]` |
| `batch` | `graphula batch <graph.json> --input <file.jsonl\|-> [--compare <graph_b.json>] [--output id]... [--drifted-only] [--strict-missing] [--json]` |
| `explain` | `graphula explain <graph.json> [--circumstance k=v\|missing]... [--param k=v\|missing]... [--strict-missing] [--output id]... [--target expr]... [--step val] [--json]` |
| `calibrate` | `graphula calibrate <graph.json> --input <file.jsonl\|-> --output <node> [--positive label] [--compare <graph_b.json>] [--strict-missing] [--json]` |
| `tune` | `graphula tune <graph.json> --input <file.jsonl\|-> (--param <axis> \| --direction <p1=d1,p2=d2,...> [--origin <p1=v1,...>]) [--min lo] [--max hi] --output <node> --positive <label> [--objective f1\|cost\|recall\|precision\|accuracy] [--fp-cost 1] [--fn-cost 1] [--max-fpr q] [--min-precision q] [--min-recall q] [--min-margin q] [--held-out <file.jsonl\|->] [--folds k] [--strict-missing] [--html file.html] [--json]` |
| `tune2d` | `graphula tune2d <graph.json> --input <file.jsonl\|-> --param-x <ax> [--min-x lo] [--max-x hi] --param-y <ay> [--min-y lo] [--max-y hi] [--max-cells N] --output <node> --positive <label> [--objective f1\|cost\|recall\|precision\|accuracy] [--fp-cost 1] [--fn-cost 1] [--max-fpr q] [--min-precision q] [--min-recall q] [--min-margin q] [--held-out <file.jsonl\|->] [--folds k] [--strict-missing] [--html file.html] [--json]` |
| `descent` | `graphula descent <graph.json> --input <file.jsonl\|-> --params <p1,p2,...> --output <node> --positive <label> [--bounds <p=lo:hi,...>] [--directions coordinate\|coordinate+diagonal \| --direction <p1=d1,...>...] [--start <p1=v1,...>] [--seed 0] [--restarts 3] [--max-iters 50] [--objective f1\|cost\|recall\|precision\|accuracy] [--fp-cost 1] [--fn-cost 1] [--max-fpr q] [--min-precision q] [--min-recall q] [--min-margin q] [--held-out <file.jsonl\|->] [--strict-missing] [--json]` |
| `export-html` | `graphula export-html <graph.json> (--axis name [--min lo] [--max hi] \| --axis-x name [--min-x lo] [--max-x hi] --axis-y name [--min-y lo] [--max-y hi]) [--maximize node \| --minimize node] [--where expr]... [--flip-at-x val --flip-at-y val --target expr... [--step val]] [--circumstance k=v\|missing]... [--param k=v\|missing]... [--strict-missing] [--output id]... [--out file.html]` |

### Default Resource Limits

- `--max-cells` defaults to `2048` on `atlas2d`, `optimize2d`, `flip2d`, and `export-html`, with a hard ceiling of `1,000,000`.
- `--max-cells` defaults to `1,048,576` on `tune2d`, with a hard ceiling of `16,777,216`; detailed cell/region lists omit above `2048` cells (`cells_listed: false`).
- `probe --max-depth` defaults to `8` and rejects values above `16`.
- `MAX_SEGMENTS_1D` fails closed above `1,000,000` segments per operation.

---

## Environment Variables

| Variable | Consumer | Purpose |
|---|---|---|
| `GRAPHULA_BIN` | `bindings/go` (`NewClient`) | Explicit path or `PATH` binary name for the `graphula` CLI executable |
| `GRAPHULA_LIB_PATH` | `bindings/python/graphula.py` | Explicit path to `libgraphula_ffi.so` / `.dylib` / `.dll` |
| `GRAPHULA_CHECK_SEED` | `crates/graphula-core/tests/*` | Starting PRNG seed for randomized differential property & order tests |
| `GRAPHULA_CHECK_CASES` | `crates/graphula-core/tests/*` | Number of seeds to execute per differential test run |
| `GRAPHULA_CHECK_MUTANT` | `crates/graphula-core/tests/differential_1d.rs` | Set to `1` to verify the harness catches a deliberately injected bug |
| `GRAPHULA_SOAK_CASES` | `hack/soak.sh` | Total sweep test count for long differential soak runs (default `5000`; tuning uses `CASES / 10`) |
| `CARGO`, `GO` | `hack/ci.sh` | Override toolchain binary paths |

---

## Exit Codes

| Exit Code | Meaning | Triggered By |
|---|---|---|
| **`0`** | Success / feasible solution found / all differential witnesses matched | All commands on valid feasible inputs |
| **`1`** | Operational, validation, arithmetic, budget, or verification error | Bad CLI flags, missing/invalid JSON/JSONL, DAG cycle, `NonAffineSweep`, `RationalError::Overflow`, `CellLimitExceeded`, `SegmentLimitExceeded`, oracle timeout/mismatch in `verify` |
| **`2`** | Infeasible (valid graph, zero solutions satisfy constraints/targets) | `optimize`, `optimize2d`, `flip`, `flip2d`, `tune`, `tune2d`, `descent` when `report.best` is `None` (or `--min-margin` / bounds infeasible) |
