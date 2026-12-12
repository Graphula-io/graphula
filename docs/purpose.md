# Purpose, Mathematical Guarantees & Threat Model

## Problem Statement

Piecewise rule engines — tax codes, benefit eligibility calculators, compliance policies, SaaS pricing schedules, and multi-signal fraud or trust classifiers — behave unpredictably near discontinuous thresholds and policy overrides. Traditional tools leave critical blind spots:

- **Point evaluators** answer only one coordinate at a time, hiding adjacent cliffs, alternative branches, and minimal counterfactual flips.
- **Grid sweeps and Monte Carlo sampling** waste evaluations on affine regions while missing `$0.01`-wide cliffs or equality loci (`[80, 100]` dead zones, Savers Credit cliffs, weight/threshold intersection corners).
- **Floating-point arithmetic (IEEE-754)** introduces silent rounding drift (`0.1 + 0.2 != 0.3`) on inequality boundaries and polygon intersections.

**Graphula** eliminates sampling guesswork and floating-point drift by parsing a declarative formula DAG (`graphula/v1`) and computing **exact rational 1D intervals and 2D convex polygons** directly in zero-dependency Rust.

## Core Mathematical & Engineering Guarantees

1. **Domain-Agnostic Core:** `graphula-ir`, `graphula-core`, `graphula-cli`, and `graphula-ffi` contain zero hardcoded tax, security, or domain rules. All domain logic lives in external `graphula/v1` graphs (demonstrated across synthetic U.S. tax, web categorization, and brand-impersonation fixtures under [`fixtures/`](../fixtures/)).
2. **Checked Exact Arithmetic (`Rational` + `WideSum`):**
   - Point values, constraints, polygon half-spaces, vertices, and witness coordinates use reduced `i128` rationals (`Rational`) with checked arithmetic (`RationalError::Overflow`, never silent integer wrap).
   - High-cardinality area sums and optimal plateau fractions in `tune2d` promote cleanly into arbitrary-precision `WideSum` / `WideRational` (`graphula-ir::wide`) implemented without external crates.
   - Polygon `interior_witness` falls back to an exact rotation-invariant inscribed triangle centroid whenever a high-degree polygon's full-vertex centroid exceeds `i128`.
3. **Three-Valued Epistemic Outcomes (`Outcome`):**
   - Precedence is strictly enforced everywhere: `outsideScope` > `unresolved` > `determined`.
   - Explicitly `"missing"` facts (or omitted facts under `--strict-missing`) propagate as `unresolved(<param>)` instead of silently coercing to zero.
   - Omitted inputs filled from graph defaults are explicitly itemized in `defaulted`.
4. **Order-Independent Condition Semantics (M6.4):**
   - `and` settles to `false` if any operand is `false`; `or` settles to `true` if any operand is `true`, regardless of operand declaration order (`eval`, `atlas`, `atlas2d`, and all derived solvers agree).
   - Unsettled conditions propagate the maximum-precedence non-determined outcome and cite every operand; settled conditions cite the minimum-citation settling operand.
5. **Exact 2D Interior Contract (R13 / M6.2–M7):**
   - `atlas2d` and `tune2d` report open-interior convex polygonal regimes; boundary edges and strict `==` measure-zero loci are explicitly excluded from 2D regime interiors and never misattributed by point-witness sampling in `tune2d`.
   - Separating lines are merged across zero-delta boundaries into connected **constant-classification regions** (`M7.3`) so optimality depends on exact classification equivalence rather than triangulation artifacts.

---

## Security Architecture & Threat Model

Graphula frequently inspects untrusted rule graphs, labeled JSONL corpora, C/WASM host buffers, and exported browser reports. Every layer enforces fail-closed bounds.

### Threat Surface & Mitigations

| Attack Surface | Threat | Mitigation & Code Location |
|---|---|---|
| **Untrusted JSON / JSONL input** | Deep nesting stack overflow, malformed unicode escapes, unbounded decimals in `WideSum`, unknown fields silently using defaults | Strict linear-time JSON parser rejects non-hex `\uXXXX` escapes (e.g. `\u+041`); batch/labeled JSONL rejects non-object `params`/`circumstances`, duplicate record IDs, raw floats, and unknown keys; `WideSum` enforces decimal length caps (`crates/graphula-ir`) |
| **Algorithmic DoS / combinatorial explosion** | Nonlinear products (`x * y`), deeply nested `first_match`, billion-cell 2D arrangements | Bilinear/higher-degree sweeps fail closed with `NonAffineSweep`; `first_match` is iterative in 1D/2D; 1D caps at `MAX_SEGMENTS_1D` (`1,000,000`); 2D caps via `--max-cells` up to `MAX_CELLS_CEILING` (`1,000,000` in `atlas2d`/`optimize2d`/`flip2d`, `16,777,216` in `tune2d`) |
| **XSS in exported HTML pages** | Script injection via crafted graph `id`, node `id`, branch `id`, `citations`, or JSONL record IDs rendered into inspector panels | [`html.rs`](../crates/graphula-core/src/html.rs) HTML-escapes dynamic text at every `innerHTML` sink (`esc(...)`) in addition to script-tag JSON escaping; tested by `html_inspectors_escape_untrusted_strings_at_innerhtml_sink` |
| **C ABI & WebAssembly memory safety** | NULL pointers, non-UTF-8 buffers, Rust panics unwinding across FFI, silent `max_cells` truncation | Single `max_cells` validator rejects negative/out-of-range integers; `guard_json` wraps all C/WASM JSON entrypoints in `catch_unwind` returning `{"ok":false,"error":...}`; null/zero-length pointers handled safely; `graphula_free_string` & `graphula_wasm_free` are null-safe (`crates/graphula-ffi`) |
| **Go SDK subprocess & binary hijacking** | Untrusted CWD `target/` binary hijacking, env leakage, runaway CLI hangs, OOM stdout buffering | `bindings/go/client.go` disables ancestor `target/` discovery by default (`WithWorkspaceDiscovery` is opt-in); verifies executable permissions; supports `WithCleanEnv`; kills process groups (`proc_unix.go`) on timeout (`DefaultTimeout = 120s`); bounds buffered stdout/stderr (`DefaultMaxOutputBytes = 64 MiB`) |
| **External Oracle execution (`--oracle`)** | Command injection, pipe deadlock on large witness batches, infinite oracle hangs, unit confusion (`usd` vs `usd_cents`) | Concurrent writer thread + drained stdout/stderr pipes prevent deadlocks; 60 s wall-clock kill timeout + 64 MiB stdout / 1 MiB stderr caps; `probe --max-depth` capped at 16; strict mandatory `unit` match; **`--oracle <cmd>` intentionally executes via `sh -c` and MUST NOT receive untrusted user strings** ([`SECURITY.md`](../SECURITY.md)) |
| **CI Supply Chain** | Mutable action tags, stalled jobs, local module shadowing in inline Python scripts | `.github/workflows/ci.yml` delegates solely to `sh hack/ci.sh` with commit-SHA pinned GitHub Actions and 30-min timeout; CI scripts invoke `python3 -I -B` and verify `Signed-off-by:` DCO trailers on every commit |

### Explicit Non-Goals & Trust Assumptions

1. **CLI `--oracle <cmd>` is privileged input:** callers must treat `--oracle` exactly like a local shell command.
2. **CLI local filesystem paths (`--out`, `--html`, `<graph.json>`):** intended for trusted local operator paths; callers embedding Graphula as a web service should invoke `graphula-ffi` / `wasm32` in-memory APIs rather than forwarding raw user filenames to the CLI.
