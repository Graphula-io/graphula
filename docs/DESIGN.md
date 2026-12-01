# Graphula — design

> Graphula: a standalone discretization modality for formulaic graph adaptation, built on a language-neutral exact-rational IR (`graphula/v1`) and a zero-dependency Rust reference engine, with U.S. federal taxes and personal finance as its first domain pack.
>
> Status: baseline design, v0.1, 2026-11-29. Initial M0 design written alongside M0 vertical-slice implementation; independent design review pending. Subsystem designs go in `docs/design/`, one file each, reviewed before significant subsystem implementation merges.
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
                                          ▼
                              bindings/python/graphula.py   (stdlib ctypes)
```

| Component | Responsibility | Package or path |
|---|---|---|
| Specification | Versioned language-neutral schema for formula graphs and the oracle witness contract | `spec/graphula-v1.md`, `spec/graphula-witness-v1.md` |
| IR & Arithmetic | Exact `i128` `Rational`, 3-valued `Outcome`, AST/DAG types, validator, zero-dep JSON codec | `crates/graphula-ir` |
| Discretization Core | Exact 1D piecewise-affine (`Pwa`) and 2D convex-cell discretization, graph adaptation, boundary classification, optimization, counterfactuals, calibration, tuning, oracle verification | `crates/graphula-core` |
| CLI | User-facing binary with human tables and canonical `--json` output | `crates/graphula-cli` |
| Bindings | C ABI, `wasm32` exports and a stdlib-only Python wrapper over the same core | `crates/graphula-ffi`, `bindings/python/graphula.py` |
| Reference Fixtures | Synthetic domain packs: tax and finance, derived categorization, web categorization, brand impersonation | `fixtures/` |
| Gate & Acceptance | Local commit gate, manifest validation, and one acceptance gate per milestone (`m0.sh`–`m5.sh`) | `hack/ci.sh`, `hack/acceptance/` |

## 5. Subsystem designs

### Platform constraints
- **Language & toolchain:** Rust (2021 edition, `rustc`/`cargo`), zero external crates in M0.
- **Host execution:** Runs locally on macOS/Linux without network access, container daemons, or external libraries.
- **Portability:** Zero-dependency `graphula-ir` and `graphula-core` build for `wasm32-unknown-unknown` and sit behind a C ABI (`crates/graphula-ffi`) and a stdlib `ctypes` Python wrapper (`bindings/python/graphula.py`). All three shipped in M2 without changes to core logic.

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
- [docs/design/m5-joint-2d-tuning-and-benchmarks.md](design/m5-joint-2d-tuning-and-benchmarks.md) (✅ M5 verified, `hack/acceptance/m5.sh`)

## 6. Repositories

Graphula is a **single standalone repository** (`graphula`, Apache-2.0, maintainer `@veronaimars`) with an internal Rust workspace:
- `graphula-ir` imports nothing outside Rust `std`.
- `graphula-core` imports `graphula-ir`.
- `graphula-cli` imports `graphula-ir` and `graphula-core`.
- `graphula-ffi` imports `graphula-ir` and `graphula-core`; `bindings/python/graphula.py` loads the `graphula-ffi` library through `ctypes`.

**External consumer relationship (`craneq-io`):**
- `graphula` has **zero compile-time dependency** on `craneq-io/engine` or `craneq-io/tax-sources`.
- `fixtures/craneq-parity.json` encodes synthetic cases aligned with `craneq-io/engine` (`PropertyBasis.lean`, `Section63.lean`) to prove semantic parity.
- In M1.2, an optional oracle adapter will invoke a compiled `craneq-io/engine` CLI over JSON stdin/stdout using a versioned witness contract, keeping both repositories decoupled.

## 7. Build roadmap as slices

- **M0 (1D exact structural discretization + graph adaptation + tax/finance proof):** realizes §1, §2, §4, §5 (1D `Pwa` invariants), and §6. Proves the thinnest end-to-end path: load a `graphula/v1` JSON graph -> exact regime atlas + cliff/kink detection + counterfactual scenario diff on both `craneq-parity.json` and `us-tax-2024.json`.
- **M1 (Multi-D discretization + Adaptive Oracle modality + second non-tax domain pack):** realizes multi-axis sweeps (`salary × capital_gains` / `salary × 401k`), external differential verification against `craneq-io/engine`, and domain-agnostic validation on a non-tax pricing/benefits pack.
- **M2 (Per-regime lever optimization + temporal transitions + WASM/Python/C bindings):** turns adapted closed forms into fast exact decision optimization and interactive visual graph adaptation in the browser.
- **M3 (Sensitivity ranking + batch evaluation + attained counterfactuals):** ranks every bounded axis by its normalized margin to the nearest label flip, then to the nearest boundary, then by local slope; evaluates JSONL corpora in one pass, compares two graph versions record by record, and snaps counterfactuals to a step that is verified to attain the flip.
- **M4 (Calibration + exact 1D tuning + explanation):** scores a graph against a labeled corpus with exact confusion counts, sweeps one threshold or weight into exact constant-count intervals, and explains a single decision in plain language.
- **M5 (Exact 2D tuning + throughput benchmark):** sweeps two parameters jointly into exact convex cells with constant counts, and adds `hack/bench.sh`.

## 8. Risks and mitigations

| Risk | Verified how | Mitigation |
|---|---|---|
| `i128` rational overflow under deeply chained fractions | Unit tests on `Rational` checked arithmetic (`crates/graphula-ir`) | Return explicit `ArithmeticOverflow` error (never wrap); evaluate `BigInt` fallback in M1.1 |
| Silent coercion of missing facts or out-of-scope inputs | Unit + M0 acceptance tests on `unresolved` and `outsideScope` regions | Enforce `outsideScope` > `unresolved` > `determined` precedence in `Outcome` combinators |
| Coupling Graphula core to tax-specific semantics | Code review + domain-agnostic IR audit (`crates/` contains zero tax identifiers) | Keep all domain logic in `fixtures/` JSON packs; prove with a non-tax pack in M1 |
| Drift between synthetic tax fixtures and formal Lean rules | M0 static parity assertions; M1.2 automated differential oracle against `craneq-io/engine` | Pin fixture citations and cross-check boundary witnesses directly against CraneQ once its native build lands |

## 9. Verification

The single local commit gate is:

```sh
sh hack/ci.sh
```

It runs:
1. `cargo fmt --check`
2. `cargo test --workspace` (exact `Rational`, `Outcome`, JSON codec, `Pwa` interval invariants, cliff/kink math, scenario diff)
3. Manifest & ledger consistency validation (`hack/acceptance/phases.json` vs `docs/PHASES.md`, verifying completed gates pass and skeleton gates fail cleanly)
4. `hack/acceptance/m0.sh` — end-to-end CLI proof on `fixtures/craneq-parity.json` (verifying exact `[0, 80)`, `[80, 100]`, `(100, 200]` regimes + `unresolved` + `outsideScope`), `fixtures/us-tax-2024.json` (verifying exact brackets, SS wage-base cap kink, NIIT/Additional Medicare kinks, Roth MAGI phase-out bounds, scenario diff), plus a **discriminating failure test** verifying malformed / cyclic / non-affine inputs exit non-zero
5. Local DCO sign-off verification on git history (when commits exist)

## 10. Prerequisites and decisions

**Settled decisions (2026-11-29):**
- **License:** Apache-2.0 with DCO 1.1 (`LICENSE`, `DCO`, `NOTICE`).
- **Core language:** Rust (zero external dependencies in M0) with a language-neutral `graphula/v1` JSON IR.
- **Repository boundary:** Standalone repository (`graphula`), decoupled from `craneq-io`.
- **Workflow policy:** Local commit gate (`hack/ci.sh`) is the proof of record. Hosted CI (`.github/workflows/ci.yml`, added 2026-11-30) checks out the repository, installs the toolchain and runs `sh hack/ci.sh`. `hack/ci.sh` step 1 fails if a `.github/workflows` directory exists without a `ci.yml` that contains the text `sh hack/ci.sh`.
- **Repository:** public at `VeronAImars/graphula`; `v0.1.0` tagged 2026-11-30.

**Open decisions:**
- Package registry names (`crates.io` / PyPI) before the first registry publish (noting `freckle/graphula` on Hackage, `graphul` on crates.io, and `Graphulo` on arXiv; workspace crate names `graphula-ir` / `graphula-core` / `graphula-cli` avoid collision).
- Live `graphula.witness/v1` CLI entrypoint in `craneq-io/engine` to promote M1.2 differential verification from the synthetic stub to the compiled Lean verifier.
