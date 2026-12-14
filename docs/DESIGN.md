# Graphula — design

> Graphula: a standalone discretization modality for formulaic graph adaptation, built on a language-neutral exact-rational IR (`graphula/v1`) and a zero-dependency Rust reference engine, with U.S. federal taxes and personal finance as its first domain pack.
>
> Status: baseline design, v0.1, 2026-11-29. Initial M0 design written alongside M0 vertical-slice implementation; independent design review pending. Subsystem designs go in `docs/design/`, one file each, reviewed before significant subsystem implementation merges. Revised 2026-12-01 after a read of tagged `v0.1.0` against its own claims: findings R5–R13 in §3 and slices M6–M11 in §7. M6, M7 (M7.1–M7.5), M8 (M8.1–M8.3), M9 (M9.1–M9.3), M10.1, M10.3, and M11 (M11.1–M11.3) are done and shipped in tagged `v0.2.0` (`8bef9a69`); M10.2 remains blocked on an external witness runner.
> Marks: ✅ verified (command named) · ⚠️ verified but constrained · ⬜ design claim awaiting named spike/milestone · ❌ excised. Sections and numbers follow `method/docs/design-doc-standard.md`; `docs/PHASES.md` cites them.

## 1. Context

Piecewise rule systems — tax codes, personal financial planning, benefit cliffs, SaaS pricing tiers, equity schedules, and utility tariffs — are governed by directed acyclic formula graphs whose active branches shift discontinuously as continuous quantities (e.g., salary, proceeds, contributions) and discrete circumstances (e.g., filing status, dependents, eligibility flags) change.

Existing approaches leave a gap:
- **Point calculators** evaluate one input vector to one scalar output, hiding nearby cliffs, phase-outs, and structural rule activations.
- **Dense numeric grid sweeps / Monte Carlo** spend redundant evaluations across flat affine segments, miss exact \$0.01/\$1 discontinuities between grid points, and produce raw samples rather than simplified per-regime formulas with rule provenance.
- **Formal statutory rule engines** (such as `craneq-io/engine` in Lean 4, inspected at commit `208ef96`) excel at statutory traceability and compile-time checked legal interpretations (`determined` / `unresolved` / `outsideScope`), but are designed as statutory truth authorities rather than portable scenario-discretization and interactive graph-adaptation engines.

**Target outcome:** A standalone, domain-agnostic methodology and engine (`graphula`) that partitions continuous and categorical circumstance spaces into canonical discrete regimes, adapts the formula graph per regime (pruning dead branches, collapsing active chains into exact closed forms, and computing exact marginal slopes and boundary cliff deltas), and serves both standalone users and formal rule engines like CraneQ through a clean, language-neutral schema (`spec/graphula-v1.md`).

**Prior art and positioning (desk review, 2026-11-29):** Graphula synthesizes techniques that exist separately across adjacent disciplines:
- *Multiparametric programming / explicit MPC* (`mp-LP`/`mp-QP`, MPT3) partitions continuous parameters into convex polyhedral critical regions with cell-local affine laws, but targets MATLAB control optimization rather than portable software rule DAGs with symbolic verdicts, multi-label sets, and 3-valued epistemic outcomes.
- *Computational law DSLs* (Catala + CUTECat) formalize legal exceptions in default logic and generate SMT-backed unit test suites, rather than exposing portable regime atlases, 2D polytopes, or non-legal policy/categorization workflows.
- *Tax/benefit microsimulators* (OpenFisca, PolicyEngine) sweep floating-point household grids rather than deriving exact symbolic breakpoints and collapsed cell formulas.
- *Decision-graph and policy engines* (GoRules ZEN Engine, OPA partial evaluation, AWS Cedar, OMG DMN) focus on point evaluation, authorization AST reduction, or Boolean SMT proofs rather than exact rational hyperplane discretization with cliff/kink derivatives and `label_flip` margins.

Checked lineage, for both discretization and tuning, is recorded in [docs/lineage.md](lineage.md). Each citation there names the source it was checked against and the date of that check. The desk review in this section is the positioning; the lineage page is the sourced record (finding R11).

**Boundary:** Core crates (`graphula-ir`, `graphula-core`, `graphula-cli`) stay 100% domain-agnostic. Domain rules live as external `graphula/v1` packs/fixtures (`fixtures/craneq-parity.json`, `fixtures/us-tax-2024.json`, `fixtures/derived-categorization.json`). Graphula does not replace statutory formalization in `craneq-io/engine`; it discretizes and adapts scenarios over formula graphs and differentially verifies against external rule engines over `spec/graphula-witness-v1.md`.

## 2. The core constraint

| | Fact | Command | Result |
|---|---|---|---|
| C1 | Statutory and financial thresholds fail under IEEE-754 float rounding (e.g. `0.1 + 0.2 != 0.3`, cent-level cliff boundaries) | `cargo test -p graphula-ir` | All arithmetic in `graphula-ir` and `graphula-core` uses exact reduced `i128` rationals (`Rational`) with checked overflow |
| C2 | A \$1 discontinuity or narrow dead zone (such as IRC § 1015 dual-basis gift `[80, 100]`) is silently missed by naive sampling | `sh hack/acceptance/m0.sh` | Exact structural discretization derives every breakpoint symbolically with open/closed interval semantics (`[0, 80)`, `[80, 100]`, `(100, 200]`) |
| C3 | Missing facts and out-of-scope cases must never silently coerce to zero | `cargo test -p graphula-core` | Three-valued `Outcome` (`outsideScope` > `unresolved` > `determined`) propagates across every interval and expression |
| C4 | Offline, hermetic builds without toolchain sprawl are required for reproducible verification and Darwin arm64 container execution | `cargo build --workspace` | Zero external Cargo dependencies; builds and tests offline using Rust `std` only |

Everything in the engine bends to **exactness first**: exact rational coordinates, exact open/closed interval partitions, and explicit 3-valued epistemic/scope states.

## 3. Review findings and revisions

Status: **M1 cross-track technical review completed (2026-11-29)**; full independent external review remains pending.

Challenged assumptions and observed evidence:
- ⚠️ **Assumption A1 (`i128` rational range — challenged & empirically bounded 2026-11-29):** Verified by `cargo test -p graphula-core poly2d_prime_slope_chained_hyperplanes_stress_i128` (8 distinct coprime prime-ratio diagonal hyperplanes on `[0, 1000] × [0, 1000]`): 2D discretization succeeded cleanly with **30 exact regimes**, **50 adjacencies**, and `max_vertex_den = 1,909,809` in 0.03s (individual vertices intersect only two original lines). However, summing all 30 coprime cell areas in `i128` tripped checked `RationalError::Overflow` via denominator LCM growth (no silent wrap). **Revision:** `i128` is sufficient for 1D/2D cell geometry and typical tax/policy denominators, but any future cross-cell global rational summation across coprime slopes or 3D+ chained intersections will require an arbitrary-precision `BigInt` rational fallback.
- ⚠️ **Assumption A2 (External Lean oracle integration — revised 2026-11-29):** `graphula.witness/v1` batch JSONL execution and differential verification are verified (`hack/acceptance/m1.sh`: 7/7 gift witnesses, § 63 witnesses, 38-query black-box `probe`, plus injected 1-cent and unit-mismatch failure checks against `craneq_oracle_stub.py`). Live verification against a compiled `craneq-io/engine` binary remains pending a public `graphula.witness/v1` runner entrypoint in `craneq-io/engine`.
- ✅ **Assumption A3 (Multi-D cell explosion & non-affine rules — constrained & verified 2026-11-29):** Full-space $d > 3$ hyperplane enumeration grows $O(n^d)$ and is intentionally out of scope. Graphula enforces anchored 1D/2D slicing, cone-of-influence `first_match` pruning, fail-closed `--max-cells` budgets (`CoreError::CellLimitExceeded`), and fail-closed bilinear/non-affine rejection (`CoreError::NonAffineSweep`) — verified by `poly2d_non_affine_bilinear_and_cell_limit_fail_closed`.
- ✅ **Finding R4 (Strict unit parity — added 2026-11-29):** `craneq-io/engine` represents `PropertyBasis`/`Section1001` in `usd_cents` and `Section63`/`Form8949` in whole-dollar `usd` with zero implicit conversion. Revised `spec/graphula-witness-v1.md`, `crates/graphula-core/src/oracle.rs`, and `fixtures/craneq-parity.json` so `unit` is mandatory on both witness requests and responses, failing closed on mismatch even when the output value is `"0"`.

**v0.1.0 review (2026-12-01).** A read of the tagged `v0.1.0` source against its own claims. R12 and R13 are wrong results. The others are limits on what the current algorithm or evidence supports. Each finding names the code or document it rests on and the slice in §7 that answers it. The evidence for every finding is the source at the tag; none rests on a measurement.

- ⚠️ **Finding R5 (2D tuning does cells × records work):** `tune_2d` in `crates/graphula-core/src/tune2d.rs` splits every existing cell against each new separating line, then calls `eval_point` for every labeled record at every cell's witness. `n` lines whose pairwise crossings are distinct points inside the box make `(n² + n + 2) / 2` cells, so the work can grow with lines² × records, and 64 such lines already exceed the default `--max-cells` budget of 2048. `hack/bench.sh` runs `tune2d` only on the 20-record fixture, so no checked-in script shows this growth. **Revision:** M7 carries counts from a cell to its neighbor, so a record is re-examined only at an edge it owns, and adds a benchmark that counts evaluations. **Partly addressed 2026-12-01** by M7.1: `tune_2d` reads each record's class once and does not call `eval_point`, and `cargo test -p graphula-core --test tune2d_paths` asserts both counts. **Addressed 2026-12-01** by M7.2: `tune_2d` builds the cells by a plane sweep that holds only the cells its line crosses, the default cell budget of 2D tuning is 1048576, and `hack/bench.sh` runs `tune2d` on generated corpora of up to 3200 records and prints the counts of work (`cargo test -p graphula-core --test tune2d_paths`, `sh hack/bench.sh`).
- ✅ **Finding R6 (cells refine the true regions):** `tune_2d` turns each class-changing edge of a record into its full supporting line (`CanonicalLine::from_edge` at the tag, `from_directed_edge` since M7.1) and splits every cell by it. A record's class is still constant inside every cell, but a line also cuts cells where its record does not change class. The reported cell count and the "largest optimal cell" therefore depend on the refinement. The plateau area fraction does not, because it sums every optimal cell. **Revision:** M7.3 merges cells across edges where no record changes class and reports the resulting regions. **Addressed 2026-12-02** in M7.3 for `tune_2d`: it reports the regions, chooses the best region where it chose the best cell, and names the records that change class at each boundary of a region. Verified by `cargo test -p graphula-core --test tune2d_paths` and `hack/acceptance/m7.sh`. The cell count is unchanged and is still reported, and `atlas2d` still reports cells only.
- ✅ **Finding R7 (the witness is not a margin):** in 2D the witness was the vertex centroid of the largest-area optimal cell (`compare_tune_2d_candidates`, `Polygon::centroid`), and in 1D point intervals of width zero remained feasible candidates without a normalized margin constraint. **Addressed 2026-12-06** in M8.1 (`crates/graphula-core/src/margin.rs`): every `TuneInterval` reports its exact normalized 1D box margin `width / (2 * span)` and every `TuneRegion2D` computes its exact normalized 2D box `margin` and max-margin `witness` in `WideRational` arithmetic (handling phantom edge cancellation, T-junctions, non-convex unions, and holes); tied optimal regions rank by `margin DESC` before `area DESC`; `--min-margin` enforces a minimum normalized box margin on `tune` and `tune2d` (exiting `2` when infeasible). Verified by `cargo test -p graphula-core --test m8_margin_and_heldout` and `hack/acceptance/m8.sh`.
- ⚠️ **Finding R8 (2D candidates are full-dimensional cells only):** `tune_2d` evaluates one witness per cell. An edge or a vertex of the arrangement can carry counts that no cell has, when two records sit exactly on their boundaries there, but it has zero margin in at least one direction. Leaving these out is intended and was unstated. **Revision:** the M7 design states it in the tuning contract.
- ⚠️ **Finding R9 (exactness is checked on fixed inputs only):** the 19 unit tests and `hack/acceptance/m0.sh`–`m5.sh` assert results on fixed fixtures and inline values. `grep -rnEi 'rng|random|seed' crates` finds nothing: no test generates a graph and compares the regime engine with direct point evaluation, so agreement away from those inputs is argued, not checked. **Revision:** M6. This describes `v0.1.0`. **Addressed 2026-12-01** by M6.1 for 1D sweeps and by M6.2 for 2D sweeps and tuning (`cargo test -p graphula-core`).
- ✅ **Finding R10 (tuned metrics are in-sample):** `tune` and `tune2d` previously reported only in-sample counts on the tuning corpus, and the case study tuned in-sample on 20 synthetic records. **Addressed 2026-12-06** in M8.2 and M8.3 (`crates/graphula-core/src/validation.rs`, `hack/generate_brand_corpus.py`, `docs/case-study-pareto-wall.md`): `tune` and `tune2d` accept `--held-out <file.jsonl>` (scoring at the exact witness with `eval_point` parity to `calibrate`) and `--folds <k>` (deterministic `i % k` k-fold evaluation with exact geometric consensus intersection of per-fold optimal sets in 1D and 2D); the case study is rebuilt on a deterministic 120/80 train/held-out corpus. Verified by `hack/acceptance/m8.sh`.
- ✅ **Finding R11 (tuning lineage is unrecorded):** §1 of this document records prior art for discretization and none for tuning. Threshold sweeps over sorted scores, exact line search over a piecewise-constant error surface, and arrangements of lines are established techniques. **Addressed 2026-12-13** in M11.1: [docs/lineage.md](lineage.md) (written 2026-12-11, linked from §1, with each of S1–S11 naming the source it was checked against on 2026-12-11) passed maintainer source read-through on 2026-12-13 (`M11.1-a1`, verified by `hack/acceptance/m11.sh`).
- ⚠️ **Finding R12 (the two evaluators disagree on a later boolean operand that is not determined):** the direct point evaluator (`PointCtx::eval_cond` in `crates/graphula-core/src/engine.rs`) stops an `and` at the first operand that is not `true`, and an `or` at the first that is not `false`. The regime engine evaluates the next operand whenever the operands so far are `true` (for `and`) somewhere in the swept window, and then combines outcomes on every interval (`pwa_bool_and` and `pwa_bool_or` in `pwa.rs`, and the same construction in `poly2d.rs`). Where an earlier operand has already decided the result and a later one is `unresolved` or `outside_scope`, the regime engine reports the later outcome. `eval` and `atlas` therefore differ at the same point, and the regime answer at a fixed point changes with the window. The two also differ when an earlier operand is `unresolved` and a later one is `outside_scope`: the point evaluator stops at the first and reports `unresolved`, and the regime engine reports `outside_scope` wherever it consults the second. To reproduce, take a graph whose only node is `when(and(x < 5, y > 0), "yes", "no")` and omit `y`: `graphula eval --param x=7 --param y=missing` gives `"no"`; adding `--axis x --min 0 --max 10` gives `unresolved(y)`; with `--min 6` it gives `"no"` again. **Revision:** M6.0 adopts the point evaluator's rule, left to right with later operands not consulted. It states the rule in `spec/graphula-v1.md`, including that an operand that is not consulted takes no part in the precedence of §2 there, makes the regime engine follow it, and pins the reproduction as a test. **Fixed 2026-12-01** in M6.0, verified by `cargo test -p graphula-core --test condition_agreement`. The fix also stops a regime from listing the active branches and citations of an operand that was not consulted, which `v0.1.0` did. **Changed 2026-12-02** in M6.4: the rule both evaluators follow is no longer left to right, because under it the order in which two conditions were written could change an answer. A `false` operand makes an `and` false and a `true` operand makes an `or` true whatever the others are, and the precedence of the specification applies across all operands otherwise. A condition that an operand settles cites one settling operand, the one that cites least, so that an operand that settles and cites nothing prunes the others wherever it was written; a condition that none settles cites every operand. The reproduction above now gives `"no"` in all three runs, and in either order of the two operands. Verified by `cargo test -p graphula-core --test condition_agreement --test condition_order`.
- ⚠️ **Finding R13 (2D discretization drops loci of measure zero and does not say so):** in `discretize_2d`, an `==` whose two sides differ by an amount that varies over the box is taken as false on the whole polygon (`poly2d.rs`, under `Condition::Cmp`), and `split_by_line` gives the splitting line to both halves, so 2D regimes are closed polygons and no regime owns a shared edge. The 1D engine represents the same cases exactly, as point regimes and open or closed ends. `atlas2d` can therefore state a value at a regime's witness that `eval` contradicts: for `when(x == 50, "pos", "neg")` over `[0, 100] × [0, 100]` it reports one regime `"neg"` with witness `(50, 50)`, where `eval` gives `"pos"`. `tune_2d` counts each cell by evaluating every record at the cell's vertex centroid, which can lie on such a locus and stand for a value that holds only on a line. **Revision:** M6.2 states the 2D contract in the specification: a 2D regime describes the interior of its polygon, and boundaries and equality loci are not represented. M7 takes each record's class from that record's own regimes, not from a point evaluation. **Contract stated 2026-12-01** in M6.2 (`spec/graphula-v1.md` §4). **Tuning half fixed 2026-12-01** in M7.1: `tune_2d` counts a cell from the classes of the regimes that cover it. The two seeds pinned in `crates/graphula-core/tests/differential_tune2d.rs` reproduced the miscount until then and now pass with a witness still on a locus (`cargo test -p graphula-core --test differential_tune2d`). The `atlas2d` half stands as the stated contract.

## 4. Architecture

```text
  graphula/v1 JSON   ──▶  graphula-ir   (strict JSON parser, exact Rational, Outcome, DAG validator)
                               │
                               ▼
                         graphula-core  (1D intervals and 2D convex cells, branch pruning, affine collapse,
                               │         cliffs and kinks, optimize, flip, transition, rank-axes, batch,
                               │         calibrate, tune, tune2d, explain, oracle verify and probe, HTML export)
                     ┌─────────┴──────────┐
                     ▼                    ▼
               graphula-cli          graphula-ffi   (C ABI and wasm32 exports)
          (text and --json output)        │
                     │                    ▼
                     ▼       bindings/python/graphula.py  (secondary stdlib ctypes)
             bindings/go/   (primary SDK: stdlib Go, CGO_ENABLED=0)
```

| Component | Responsibility | Package or path |
|---|---|---|
| Specification | Versioned language-neutral schema for formula graphs and the oracle witness contract | `spec/graphula-v1.md`, `spec/graphula-witness-v1.md` |
| IR & Arithmetic | Exact `i128` `Rational`, 3-valued `Outcome`, AST/DAG types, validator, zero-dep JSON codec | `crates/graphula-ir` |
| Discretization Core | Exact 1D piecewise-affine (`Pwa`) and 2D convex-cell discretization, graph adaptation, boundary classification, optimization, counterfactuals, calibration, tuning, oracle verification | `crates/graphula-core` |
| CLI | User-facing binary with human tables and canonical `--json` output | `crates/graphula-cli` |
| Primary SDK (Go) | Zero-dependency, `CGO_ENABLED=0` Go `GraphBuilder` DSL and CLI client across all 22 commands | `bindings/go/` |
| Native ABI & Secondary Bindings | C ABI, `wasm32` exports, and an optional stdlib Python wrapper over the same core | `crates/graphula-ffi`, `bindings/python/graphula.py` |
| Reference Fixtures | Clean-room domain packs: tax and finance, cited 2024 statutory pack, derived categorization, web categorization, brand impersonation, multi-signal scoring | `fixtures/` |
| Gate & Acceptance | Local commit gate, manifest validation, and one acceptance gate per milestone (`m0.sh`–`m11.sh` all run; `M10.2` remains blocked) | `hack/ci.sh`, `hack/acceptance/` |

## 5. Subsystem designs

### Platform constraints
- **Language & toolchain:** Rust (2021 edition, `rustc`/`cargo`), zero external crates in M0.
- **Host execution:** Runs locally on macOS/Linux without network access, container daemons, or external libraries.
- **Portability & binding hierarchy:** Core and CLI live in zero-dependency Rust (`graphula-ir`, `graphula-core`, `graphula-cli`). Go (`bindings/go/`, stdlib-only, `CGO_ENABLED=0`) is the primary SDK over the CLI's canonical JSON/JSONL interface; `graphula-ffi` provides the C ABI and `wasm32-unknown-unknown` exports, with `bindings/python/graphula.py` maintained as a secondary stdlib `ctypes` binding.

### Schemas and contracts
- Canonical IR and JSON output contract are specified with literal examples in [spec/graphula-v1.md](../spec/graphula-v1.md).
- Every `Pwa` partition of `[lo, hi]` obeys four invariants verified by unit tests:
  1. **Coverage:** Union of all segments covers `[lo, hi]` with no gaps.
  2. **Disjointness:** Adjacent segments share at most a boundary coordinate where exactly one side is closed (or a closed point segment `[t, t]` separates open intervals `(..., t)` and `(t, ...)`).
  3. **Canonical ordering:** Segments are strictly ordered by increasing endpoint coordinate.
  4. **Exact coalescence:** Adjacent segments merge only when both their `Outcome<Affine>` formulas and active branch provenance sets are identical.

Subsystem specifications under `docs/design/`:
- [docs/design/m1-typed-values-and-rules.md](design/m1-typed-values-and-rules.md) (✅ M1.0 verified)
- [docs/design/m1-polyhedral-discretization.md](design/m1-polyhedral-discretization.md) (✅ M1.1 verified)
- [docs/design/m1-oracle-modality.md](design/m1-oracle-modality.md) (✅ M1.2 verified against synthetic oracle; live Lean verification awaits a public `graphula.witness/v1` CLI entrypoint in `craneq-io/engine`)
- [docs/design/m2-lever-optimization.md](design/m2-lever-optimization.md) (✅ M2 verified, `hack/acceptance/m2.sh`)
- [docs/design/m3-sensitivity-and-batch.md](design/m3-sensitivity-and-batch.md) (✅ M3 verified, `hack/acceptance/m3.sh`)
- [docs/design/m4-calibration-tuning-and-explain.md](design/m4-calibration-tuning-and-explain.md) (✅ M4 verified, `hack/acceptance/m4.sh`)
- [docs/design/m5-joint-2d-tuning-and-benchmarks.md](design/m5-joint-2d-tuning-and-benchmarks.md) (⚠️ M5 verified on the 20-record fixture, `hack/acceptance/m5.sh`; constrained by §3 findings R5–R8 and R13)
- [docs/design/m6-randomized-differential-harness.md](design/m6-randomized-differential-harness.md) (✅ M6 verified, `hack/acceptance/m6.sh`)
- [docs/design/m7-arrangement-dual-graph-tuning.md](design/m7-arrangement-dual-graph-tuning.md) (✅ M7.1 to M7.5 verified, `cargo test -p graphula-core --test tune2d_paths` and `hack/acceptance/m7.sh`)
- [docs/design/m8-margin-and-held-out-evidence.md](design/m8-margin-and-held-out-evidence.md) (✅ M8.1 to M8.3 verified, `cargo test -p graphula-core --test m8_margin_and_heldout` and `hack/acceptance/m8.sh`)
- [docs/design/m9-exact-line-search.md](design/m9-exact-line-search.md) (✅ M9.1 to M9.3 verified, `cargo test -p graphula-core --test differential_tune` and `hack/acceptance/m9.sh`)
- [docs/design/m10-cited-reference-pack.md](design/m10-cited-reference-pack.md) (✅ M10.1 + M10.3 verified, `hack/acceptance/m10.sh`; M10.2 blocked)

## 6. Repositories

Graphula is a **single standalone repository** (`graphula`, Apache-2.0, maintainer `@veronaimars`) with an internal Rust workspace:
- `graphula-ir` imports nothing outside Rust `std`.
- `graphula-core` imports `graphula-ir`.
- `graphula-cli` imports `graphula-ir` and `graphula-core`; `bindings/go/` wraps the standalone `graphula` CLI with zero external Go dependencies (`CGO_ENABLED=0`).
- `graphula-ffi` imports `graphula-ir` and `graphula-core`; `bindings/python/graphula.py` loads `graphula-ffi` through `ctypes` as a secondary binding.

**External consumer relationship (`craneq-io`):**
- `graphula` has **zero compile-time dependency** on `craneq-io/engine` or `craneq-io/tax-sources`.
- `fixtures/craneq-parity.json` encodes synthetic cases aligned with `craneq-io/engine` (`PropertyBasis.lean`, `Section63.lean`) to prove semantic parity.
- The oracle adapter (`graphula verify` / `graphula probe`, shipped in M1.2) invokes external engines over JSONL stdin/stdout via [spec/graphula-witness-v1.md](../spec/graphula-witness-v1.md), keeping both repositories decoupled. Live verification against a compiled `craneq-io/engine` witness runner is tracked as M10.2.

## 7. Build roadmap as slices

- **M0 (1D exact structural discretization + graph adaptation + tax/finance proof):** realizes §1, §2, §4, §5 (1D `Pwa` invariants), and §6. Proves the thinnest end-to-end path: load a `graphula/v1` JSON graph -> exact regime atlas + cliff/kink detection + counterfactual scenario diff on both `craneq-parity.json` and `us-tax-2024.json`.
- **M1 (Multi-D discretization + Adaptive Oracle modality + second non-tax domain pack):** realizes multi-axis sweeps (`salary × capital_gains` / `salary × 401k`), external differential verification against `craneq-io/engine`, and domain-agnostic validation on a non-tax pricing/benefits pack.
- **M2 (Per-regime lever optimization + temporal transitions + WASM/Python/C bindings):** turns adapted closed forms into fast exact decision optimization and interactive visual graph adaptation in the browser.
- **M3 (Sensitivity ranking + batch evaluation + attained counterfactuals):** ranks every bounded axis by its normalized margin to the nearest label flip, then to the nearest boundary, then by local slope; evaluates JSONL corpora in one pass, compares two graph versions record by record, and snaps counterfactuals to a step that is verified to attain the flip.
- **M4 (Calibration + exact 1D tuning + explanation):** scores a graph against a labeled corpus with exact confusion counts, sweeps one threshold or weight into exact constant-count intervals, and explains a single decision in plain language.
- **M5 (Exact 2D tuning + throughput benchmark):** sweeps two parameters jointly into exact convex cells with constant counts, and adds `hack/bench.sh`.

**Planned slices for v0.2.0 (opened 2026-12-01).** Each slice is one thread: what enters, what comes out, and what proves it. They are ordered by dependency and carry no dates. Status is kept in [docs/PHASES.md](PHASES.md). Two terms recur. A *tracer bullet* is the thinnest end-to-end version of a slice, built to show that the path exists and expected to be replaced. A *steel thread* is the version that stays.

- ✅ **M6 (Randomized differential harness, done 2026-12-01, with M6.4 and M6.5 added 2026-12-02):** a seeded generator produces formula graphs and rational points. Three evaluators answer for every point: the regime engine, the direct point evaluator, and a reference interpreter written from `spec/graphula-v1.md` for the harness alone. M6.0 comes first and fixes R12. The slice exits when all three agree on every generated case under `sh hack/ci.sh`, and `hack/acceptance/m6.sh` shows that a failing case is reproduced from its printed seed and that a deliberately wrong reference is caught. Answers R9 and R12, and writes down the 2D contract of R13. M6.4 (2026-12-02) replaces the left-to-right rule for `and` and `or` that M6.0 wrote down with one that does not depend on the order of the operands, and adds properties that reorder the operands of every generated graph.
- ✅ **M7 (2D tuning over the arrangement's dual graph, done 2026-12-02, with M7.5 added 2026-12-02):** a labeled corpus and two parameters enter; the M5 report comes out, computed from regime classes carried across cell edges. M7.1 is the tracer bullet on the existing cell construction. M7.2 is the steel thread: a sweep whose own state is linear in the number of lines. M7.3 merges cells into regions and labels each boundary with the records that change class there. M7.4 keeps cross-cell sums exact where a partial sum would overflow `i128`. M7.5 reuses each region's largest-cell score and avoids storing region records for single-cell regions. M7.1 exits on reports equal to the retained M5 path in every field but the counters, except where an M5 witness lies on a locus of R13, and on counts of record classifications. M7.2 exits on reports equal to those of the M7.1 path. M7.3 changes selection from cells to regions, so it exits on brute-force properties instead, in `hack/acceptance/m7.sh`. Answers R5, R6, R8 and the tuning half of R13. **M7.1 done 2026-12-01**, verified by `cargo test -p graphula-core --test tune2d_paths`. **M7.2 done 2026-12-01**, verified by the same test and by `sh hack/bench.sh`. **M7.4 done 2026-12-01**, ahead of M7.3, verified by the same test. **M7.3 and M7.5 done 2026-12-02**, verified by the same test against classes it recomputes, and by `hack/acceptance/m7.sh`, which reads the regions from the CLI and checks them with exact fractions.
- ✅ **M8 (Margin and held-out evidence, done 2026-12-06):** a tuned region enters; its normalized box margin and its performance on records it did not see come out. M8.1 adds the exact max-margin witness (`WideRational` 3D LP + exact disjunctive branch-and-bound for non-convex regions/holes), margin-first tie-breaking, and `--min-margin` on `tune` and `tune2d`. M8.2 adds `--held-out` (exact parity with `calibrate` at the witness) and `--folds` (deterministic `i % k` k-fold CV with exact 1D/2D geometric consensus intersection of per-fold optimal sets) across CLI, C/WASM FFI, Go SDK, and Python. M8.3 adds `hack/generate_brand_corpus.py` and rewrites `docs/case-study-pareto-wall.md` on a 120/80 train/held-out split with every number asserted by `hack/acceptance/m8.sh`. Answers R7 and R10.
- ✅ **M9 (Exact line search in any direction, done 2026-12-10):** a start point and a rational direction through any number of parameters enter; exact constant-count intervals along that line come out, from the 1D sweep (`discretize_line`, `tune_line`, `graphula tune --direction`), failing closed with `NonAffineSweep` when two simultaneously swept parameters are multiplied. M9.2 adds `graphula descent` (plus C/WASM FFI, Go SDK, and Python bindings) repeating exact line searches over a fixed direction set from seeded starts and stopping with a verified directional optimality certificate (`certified_directional_optimum`) that no searched direction improves the objective. M9.3 labels every descent report as optimal along the searched directions (not a global optimum over >2 parameters) and documents the $O(n^d)$ limit in `docs/user/limitations.md` and `docs/user/concepts.md`. Verified by `cargo test -p graphula-core --test differential_tune` and `hack/acceptance/m9.sh`. Bounds the open end of A3.
- ⚠️ **M10 (Cited reference pack and a live oracle):** a domain pack in which every figure cites its published source enters; an exact atlas with a citation on every regime comes out, verified against a compiled external rule engine through `graphula.witness/v1` in place of the stub. M10.2 is blocked until such an engine exposes a witness runner, and is a manual check. M10.3 adds a comparison in which a fixed grid misses a boundary or skips an interior regime that the atlas reports. M10.1 and M10.3 exit `0` on `hack/acceptance/m10.sh`. Closes A2 when M10.2 unblocks. **M10.1 done 2026-12-11** (`docs/design/m10-cited-reference-pack.md`, `fixtures/cited-reference-pack.json`). **M10.3 done 2026-12-12** (`hack/acceptance/m10_grid_miss.py`, `hack/acceptance/m10.sh`, `M10.skeleton: false`). M10.2 stays blocked.
- ✅ **M11 (Lineage and v0.2.0, done 2026-12-14):** M6 to M9 (plus M10.1 and M10.3), done, enter. [docs/lineage.md](lineage.md) separates established discretization and tuning techniques (S1–S11, checked 2026-12-11, maintainer read completed 2026-12-13) from what Graphula adds; `README.md` and `docs/user/README.md` open with one plain sentence confirmed by a maintainer on 2026-12-13; `docs/user/limitations.md` matches shipped `M0`–`M11` behavior; `hack/acceptance/m11.sh` proves every documented limit and README shell command; workspace `0.2.0`, `CHANGELOG.md [0.2.0]`, annotated tag `v0.2.0` (`0d65ce63` -> `8bef9a69`), and GitHub Release `v0.2.0` shipped after hosted CI run `49307232129` (`ubuntu-latest` + `macos-latest`) and local `sh hack/bench.sh` passed at the tagged commit (the `gh-pages` demo gallery remains a separate branch). Answers R11.

## 8. Risks and mitigations

| Risk | Verified how | Mitigation |
|---|---|---|
| `i128` rational overflow under deeply chained fractions | Unit tests on `Rational` checked arithmetic (`crates/graphula-ir`) | Return explicit `ArithmeticOverflow` error (never wrap); evaluate `BigInt` fallback in M1.1 |
| Silent coercion of missing facts or out-of-scope inputs | Unit + M0 acceptance tests on `unresolved` and `outsideScope` regions | Enforce `outsideScope` > `unresolved` > `determined` precedence in `Outcome` combinators |
| Coupling Graphula core to tax-specific semantics | Code review + domain-agnostic IR audit (`crates/` contains zero tax identifiers) | Keep all domain logic in `fixtures/` JSON packs; prove with a non-tax pack in M1 |
| Drift between synthetic tax fixtures and formal Lean rules | M0 static parity assertions; M1.2 automated differential oracle against `craneq-io/engine` | Pin fixture citations and cross-check boundary witnesses directly against CraneQ once its native build lands |
| Rewriting 2D tuning changes a result without notice | For M7.1, `cargo test -p graphula-core --test tune2d_paths` compares the new path with the retained M5 path on the labeled fixture corpus and over the M6 generator, and requires every difference it can decide to be an M5 witness on a locus of R13. For M7.2 the same test requires the sweep and the M7.1 path to return reports equal in every field but the counters | Keep the M5 path as a test reference through M7; the check of M7.4 compares against it, and M7.2 compares against the M7.1 path |
| Denominators grow in sweep coordinates and in cross-cell sums | Assumption A1: an area sum over 30 coprime cells overflowed `i128` and was trapped. Since M7.4, `cargo test -p graphula-core --test tune2d_paths` shows the plateau of 2D tuning summed exactly in 25 generated cases where the balanced `i128` sum overflows, in 20 of which the sum of `tune_2d` itself needed wide integers | M7.4 sums cell areas in integers of any size. Coordinates and per-cell arithmetic stay in `i128`, where overflow stays a clean error |
| A global optimum over more than two parameters cannot be enumerated | Assumption A3: cell count grows as lines to the power of the dimension | M9 offers exact lines and 2D slices and states the limit instead of approximating silently |
| No external engine exposes a witness runner | M1.2 runs against a stub | M10.2 stays blocked; M10.1 and M10.3 do not depend on it |

## 9. Verification

The single local commit gate is:

```sh
sh hack/ci.sh
```

It runs:
1. Workflow hygiene check (`.github/workflows/ci.yml` must delegate to `sh hack/ci.sh`)
2. `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings`
3. `cargo test --workspace` plus a `wasm32-unknown-unknown` compile check on `graphula-ffi` when that target is installed
4. Go SDK checks (`gofmt`, `CGO_ENABLED=0 go vet ./...`, and `CGO_ENABLED=0 go test -count=1 ./...` in `bindings/go/`)
5. Manifest & ledger consistency validation (`hack/acceptance/phases.json` vs `docs/PHASES.md`), executing every milestone gate whose manifest row has `skeleton: false` (currently all twelve gates `m0.sh`–`m11.sh`) and verifying any unfinished skeleton gate fails cleanly
6. Local DCO sign-off verification (`Signed-off-by:`) on git history (when commits exist)

## 10. Prerequisites and decisions

**Settled decisions (2026-11-29):**
- **License:** Apache-2.0 with DCO 1.1 (`LICENSE`, `DCO`, `NOTICE`).
- **Core language:** Rust (zero external dependencies in M0) with a language-neutral `graphula/v1` JSON IR.
- **Repository boundary:** Standalone repository (`graphula`), decoupled from `craneq-io`.
- **Workflow policy:** Local commit gate (`hack/ci.sh`) is the proof of record. Hosted CI (`.github/workflows/ci.yml`, added 2026-11-30) checks out the repository, installs the toolchain and runs `sh hack/ci.sh`. `hack/ci.sh` step 1 fails if a `.github/workflows` directory exists without a `ci.yml` that contains the text `sh hack/ci.sh`.
- **Repository:** public at `Graphula-io/graphula`; `v0.1.0` tagged 2026-11-30; `v0.2.0` tagged 2026-12-14 (`8bef9a69`, hosted CI run `49307232129`).

**Open decisions:**
- Package registry names (`crates.io` / PyPI) before the first registry publish (noting `freckle/graphula` on Hackage, `graphul` on crates.io, and `Graphulo` on arXiv; workspace crate names `graphula-ir` / `graphula-core` / `graphula-cli` avoid collision).
- Live `graphula.witness/v1` CLI entrypoint in `craneq-io/engine` to promote M1.2 differential verification from the synthetic stub to the compiled Lean verifier.
