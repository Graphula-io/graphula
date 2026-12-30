<!-- markframe:start -->
<p align="center">
  <picture><source media="(prefers-color-scheme: dark)" srcset="./brand/readme/hero.svg"/><source media="(prefers-color-scheme: light)" srcset="./brand/readme/hero-light.svg"/><img src="./brand/readme/hero.svg" width="100%" alt="Graphula -- Exact geometry for rule engines &amp; scorers."/></picture>
</p>

<p align="center">
  <a href="https://graphula-io.github.io/graphula/"><picture><source media="(prefers-color-scheme: dark)" srcset="./brand/readme/nav-live-demos.svg"/><source media="(prefers-color-scheme: light)" srcset="./brand/readme/nav-live-demos-light.svg"/><img src="./brand/readme/nav-live-demos.svg" alt="Live Demos ↗"/></picture></a>&nbsp;
  <a href="docs/case-study-pareto-wall.md"><picture><source media="(prefers-color-scheme: dark)" srcset="./brand/readme/nav-case-study.svg"/><source media="(prefers-color-scheme: light)" srcset="./brand/readme/nav-case-study-light.svg"/><img src="./brand/readme/nav-case-study.svg" alt="Case Study"/></picture></a>&nbsp;
  <a href="#60-second-tour"><picture><source media="(prefers-color-scheme: dark)" srcset="./brand/readme/nav-60-sec-tour.svg"/><source media="(prefers-color-scheme: light)" srcset="./brand/readme/nav-60-sec-tour-light.svg"/><img src="./brand/readme/nav-60-sec-tour.svg" alt="60-Sec Tour"/></picture></a>&nbsp;
  <a href="#how-it-works"><picture><source media="(prefers-color-scheme: dark)" srcset="./brand/readme/nav-architecture.svg"/><source media="(prefers-color-scheme: light)" srcset="./brand/readme/nav-architecture-light.svg"/><img src="./brand/readme/nav-architecture.svg" alt="Architecture"/></picture></a>&nbsp;
  <a href="#quick-start"><picture><source media="(prefers-color-scheme: dark)" srcset="./brand/readme/nav-quick-start.svg"/><source media="(prefers-color-scheme: light)" srcset="./brand/readme/nav-quick-start-light.svg"/><img src="./brand/readme/nav-quick-start.svg" alt="Quick Start"/></picture></a>&nbsp;
  <a href="#cli-reference"><picture><source media="(prefers-color-scheme: dark)" srcset="./brand/readme/nav-cli.svg"/><source media="(prefers-color-scheme: light)" srcset="./brand/readme/nav-cli-light.svg"/><img src="./brand/readme/nav-cli.svg" alt="CLI"/></picture></a>
</p>

<p align="center">
  <picture><source media="(prefers-color-scheme: dark)" srcset="./brand/readme/stats.svg"/><source media="(prefers-color-scheme: light)" srcset="./brand/readme/stats-light.svg"/><img src="./brand/readme/stats.svg" width="100%" alt="VERIFIED ACROSS LINUX, MACOS &amp; WASM32 · SH HACK/CI.SH -- RUNTIME DEPS: 0, ARITHMETIC: i128, CLI SURFACE: 24, MILESTONES: M0-M12"/></picture>
</p>

---
<!-- markframe:end -->

Graphula reads a set of if-then rules and shows the exact ranges of inputs where the answer stays the same, and which settings make those rules agree with examples you have already labeled.

**Graphula** reads the rules inside tax engines, policy classifiers, and risk scorers and gives you **exact answers** — where every cliff sits, which rule branch caused a false alarm, what input change flips a verdict, and what exact threshold or signal weight maximizes accuracy — **without guessing on a grid or losing precision to floating-point rounding.**

**When to use Graphula (and when not to):** Graphula does not read raw unstructured text, images, or audio. Keep ML/LLMs for turning raw chaos into scores and tags (bridged via [Graphula-ML](https://github.com/Graphula-io/graphula-ml)). Use Graphula for the **exact policy layer** acting on those numbers and categories (including messy *structured* inputs like missing/null fields and uncertainty ranges). Explore the **[Interactive Platform & 3D Collapse Showcase](https://graphula-io.github.io/graphula/)** (with side-by-side **[Open Core vs. Pro Comparison](https://graphula-io.github.io/graphula/#compare)**) or jump straight to the Open Source **[Use Cases](https://graphula-io.github.io/graphula/open-source.html#use-cases)**, **[Two Kinds of Messy Data](https://graphula-io.github.io/graphula/open-source.html#messy-data)**, and **[Problem → Command Cookbook](https://graphula-io.github.io/graphula/open-source.html#cookbook)**.

Most calculators and rule engines are black boxes that only score one row at a time. Graphula parses your piecewise formula graph directly and carves continuous and categorical input spaces into **exact 1D intervals and 2D convex polygons** using checked `i128` rational math — written in **zero-dependency Rust** with a first-class stdlib **Go SDK (`CGO_ENABLED=0`)**, a C/WebAssembly ABI, and optional Python bindings.

<!-- markframe:block:try-browser:start -->
<p align="center">
  <a href="https://graphula-io.github.io/graphula/">
    <picture><source media="(prefers-color-scheme: dark)" srcset="./brand/readme/callout-try-browser.svg"/><source media="(prefers-color-scheme: light)" srcset="./brand/readme/callout-try-browser-light.svg"/><img src="./brand/readme/callout-try-browser.svg" width="100%" alt="TIP: Try Graphula in your browser (zero install)"/></picture>
  </a>
</p>
<!-- markframe:block:try-browser:end -->

<!-- markframe:block:sec-showcase:start -->
<a id="see-what-graphula-sees"></a>
<p align="center">
  <picture><source media="(prefers-color-scheme: dark)" srcset="./brand/readme/section-sec-showcase.svg"/><source media="(prefers-color-scheme: light)" srcset="./brand/readme/section-sec-showcase-light.svg"/><img src="./brand/readme/section-sec-showcase.svg" width="100%" alt="01 -- See What Graphula Sees"/></picture>
</p>
<!-- markframe:block:sec-showcase:end -->

<p align="center">
  <img src="assets/studio-demo.gif" width="100%" alt="Graphula Atlas local zero-CDN WebGL2 WASM Studio: 3D AST rule-flow glass slabs, sculpted 2D/3D exact polytopes with max-margin beacons and flip arch, and live Page-Skip Stride vs Graphula Exact wall-walk comparison"/>
</p>

> Live capture of the local zero-CDN WebGL2 WASM Studio ([`viz/`](viz/), build with `sh hack/build-viz.sh`): 3D AST rule-flow slabs, sculpted exact `i128` polytopes (`Plane 3D`), and `Cadence Compare` (traditional page-skip stride vs. Graphula's 1-pass symbolic wall-walk).

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/showcase-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/showcase-light.svg">
    <img alt="Graphula exact geometry showcase: non-convex cliff optimization, 2D convex polytopes with weighted-L1 counterfactual flip, and continuous feature-weight tuning" src="assets/showcase-dark.svg" width="100%">
  </picture>
</p>

> Every interval, cliff jump, convex polygon vertex, counterfactual vector, and tuning bound above is computed directly from the clean-room synthetic graphs in [`fixtures/`](fixtures/).

<!-- markframe:block:sec-why:start -->
<a id="why-teams-use-graphula"></a>
<p align="center">
  <picture><source media="(prefers-color-scheme: dark)" srcset="./brand/readme/section-sec-why.svg"/><source media="(prefers-color-scheme: light)" srcset="./brand/readme/section-sec-why-light.svg"/><img src="./brand/readme/section-sec-why.svg" width="100%" alt="02 -- Why Teams Use Graphula"/></picture>
</p>
<!-- markframe:block:sec-why:end -->

| Question | What Graphula proves (with exact rationals) | Commands |
|---|---|---|
| **Why did this case get flagged?** | Plain-English decision card with stability verdict (`LOCKED BY POLICY OVERRIDE` / `BORDERLINE` / `MODERATE MARGIN` / `STABLE`), closest tipping point, active rule citations, and smallest verified flip | `explain`, `rank-axes`, `flip`, `flip2d` |
| **Where are the hidden cliffs & best levers?** | Exact 1D intervals & 2D Sutherland-Hodgman convex polygons, exact marginal slopes, discontinuous cliff jumps, and global non-convex constrained optima | `atlas`, `atlas2d`, `cliffs`, `optimize`, `optimize2d` |
| **Which rule causes false alarms — and what fixes it?** | Exact rational confusion matrices, active-branch FP/FN blame, near-miss vs. override-locked forensics, omission/default sensitivity audits, and continuous 1D/2D sweeps over thresholds & signal weights | `calibrate`, `tune`, `tune2d`, `batch`, `omissions`, `transition` |
| **Does our rule graph match a formal verifier?** | Batch JSONL differential verification and adaptive black-box bisection over [`graphula.witness/v1`](spec/graphula-witness-v1.md) (aligned with [`craneq-io/engine`](https://github.com/craneq-io/engine)) | `verify`, `probe` |

<!-- markframe:block:sec-tour:start -->
<a id="60-second-tour"></a>
<p align="center">
  <picture><source media="(prefers-color-scheme: dark)" srcset="./brand/readme/section-sec-tour.svg"/><source media="(prefers-color-scheme: light)" srcset="./brand/readme/section-sec-tour-light.svg"/><img src="./brand/readme/section-sec-tour.svg" width="100%" alt="03 -- 60-Second Tour"/></picture>
</p>
<!-- markframe:block:sec-tour:end -->

### 1. Explain a borderline decision & find the smallest verified flip

```sh
cargo run --release -p graphula-cli -- explain fixtures/brand-impersonation.json \
  --param visual_similarity=44 --param lexical_similarity=86 \
  --param login_form_score=72 --param domain_age_days=45 \
  --param cert_age_days=12 --param hosting_trust=15 \
  --output composite_risk --output verdict \
  --target "verdict==benign" --step 1
```

```text
Decision: composite_risk = 64.75, verdict = "impersonation" (BORDERLINE)

Stability: Decision is borderline: a small movement (<= 10% of range) on a single signal flips the outcome.
Closest tipping point: raising cert_age_days by 2 (from 12 to 14) flips verdict from "impersonation" to "suspicious" (0.55% of full [0, 365] range).

How to change the outcome:
  -> To achieve verdict == "benign", lower lexical_similarity by 83 (from 86 to 3; exact boundary 3.27 (exact: 36/11), step 1 verified).
```

### 2. Sweep a feature weight continuously — zero grid search

When sweeping a cutoff hits a hard precision/recall wall, sweep the formula's signal weight across the entire continuous interval `[0, 100]`:

```sh
cargo run --release -p graphula-cli -- tune fixtures/brand-impersonation.json \
  --input fixtures/brand-impersonation-labeled.jsonl \
  --param visual_weight --output verdict --positive impersonation \
  --objective f1 --html tune-weight.html
```

```text
Exact 1D Parameter Tune: brand-impersonation-v1-synthetic | visual_weight ∈ [0, 100] | verdict == "impersonation" | objective=f1
Evaluated 20 labeled records (0 skipped) -> 4 exact constant-confusion intervals

OPTIMAL INTERVAL: visual_weight ∈ (16300/231, 100]  (width 29.44 (exact: 6800/231), margin 14.72% (34/231), witness 85.28 (exact: 19700/231))
  Counts: TP=8 FP=0 TN=10 FN=0 (unresolved=1, outsideScope=1)
  Metrics: Precision=100.00% (1) | Recall=100.00% (1) | FPR=0.00% (0) | F1=100.00% (1) | Cost=0
  Boundary records: left=[cand-09] | right=[]
```

### 3. Author & tune directly from Go (zero dependencies, `CGO_ENABLED=0`)

Build the standalone CLI once (`cargo build --release -p graphula-cli`), then drive Graphula from pure stdlib Go ([`bindings/go/`](bindings/go/README.md)) (`WithWorkspaceDiscovery()` discovers `target/release/graphula` in a local checkout; production callers install `graphula` on `PATH` or set `GRAPHULA_BIN`):

```go
g := graphula.NewGraph("brand-rules", "Brand Lookalike Rules")
vis := g.Param("visual_sim", graphula.WithRange(graphula.Int(0), graphula.Int(100)), graphula.WithDefault(graphula.Int(50)))
lex := g.Param("lexical_sim", graphula.WithRange(graphula.Int(0), graphula.Int(100)), graphula.WithDefault(graphula.Int(50)))
w   := g.Param("visual_weight", graphula.WithRange(graphula.Int(0), graphula.Int(100)), graphula.WithDefault(graphula.Int(50)))
cut := g.Param("cutoff", graphula.WithRange(graphula.Int(20), graphula.Int(90)), graphula.WithDefault(graphula.Int(65)))
g.Circumstance("allowlist", []string{"none", "owner"}, "none")

blend := g.Node("blend", w.Mul(vis).Add(graphula.Const(graphula.Int(100)).Sub(w).Mul(lex)).Scale(graphula.Frac(1, 100)))
g.Node("verdict", graphula.FirstMatch([]graphula.MatchCase{
    graphula.Case("owner", graphula.CircumstanceEq("allowlist", "owner"), graphula.Sym("benign")),
    graphula.Case("alert", blend.Ge(cut), graphula.Sym("impersonation")),
}, graphula.Sym("benign"), "verdict"))

client, _ := graphula.NewClient(graphula.WithWorkspaceDiscovery())
tuned, _ := client.Tune(ctx, g, rows, graphula.TuneOptions{
    Param: "visual_weight", Output: "verdict", Positive: "impersonation",
})
fmt.Println(tuned.Best.Interval, tuned.Best.Witness, *tuned.Best.F1)
```

`graphula.Scalar` has no `float32`/`float64` constructor — pass `Int`, `Uint`, `Frac`, `Rat(*big.Rat)`, or validated decimal strings (`Dec`) so IEEE-754 drift cannot enter a graph. C/WASM embeddings use [`crates/graphula-ffi/`](crates/graphula-ffi/include/graphula.h), and a secondary stdlib Python wrapper lives in [`bindings/python/graphula.py`](bindings/python/graphula.py).

<!-- markframe:block:sec-arch:start -->
<a id="how-it-works"></a>
<p align="center">
  <picture><source media="(prefers-color-scheme: dark)" srcset="./brand/readme/section-sec-arch.svg"/><source media="(prefers-color-scheme: light)" srcset="./brand/readme/section-sec-arch-light.svg"/><img src="./brand/readme/section-sec-arch.svg" width="100%" alt="04 -- How It Works"/></picture>
</p>
<!-- markframe:block:sec-arch:end -->

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/architecture-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/architecture-light.svg">
    <img alt="Graphula 4-stage architecture: Author, Discretize, Solve and Prove, Ship Anywhere" src="assets/architecture-dark.svg" width="100%">
  </picture>
</p>

Four engineering guarantees sit at the core of Graphula's architecture (formally, a **standalone discretization modality for formulaic graph adaptation**):

- **Domain-agnostic core:** `graphula-ir`, `graphula-core`, `graphula-cli`, and `graphula-ffi` know nothing about taxes, phishing, or web policy. Every domain lives purely in data (`graphula/v1` graphs).
- **Exact `i128` rational arithmetic:** Every threshold, slope, polygon vertex, area fraction, and Pareto coordinate is exact with checked overflow detection — zero IEEE-754 threshold drift.
- **Three-valued epistemic outcomes:** Every expression evaluates to `outsideScope` > `unresolved` > `determined`. Explicitly missing facts (or any omitted input under `--strict-missing`) propagate as `unresolved(name)`, and any omitted input filled from a graph's declared `default` is reported explicitly in `defaulted` rather than silently coerced.
- **Cone-of-influence pruning:** Policy overrides (verified owners, blocklists, eligibility exclusions) prune unreachable subgraphs automatically and prove zero sensitivity on masked axes.

<!-- markframe:block:sec-quickstart:start -->
<a id="quick-start"></a>
<p align="center">
  <picture><source media="(prefers-color-scheme: dark)" srcset="./brand/readme/section-sec-quickstart.svg"/><source media="(prefers-color-scheme: light)" srcset="./brand/readme/section-sec-quickstart-light.svg"/><img src="./brand/readme/section-sec-quickstart.svg" width="100%" alt="05 -- Quick Start"/></picture>
</p>
<!-- markframe:block:sec-quickstart:end -->

Requires Rust (`rustc` / `cargo`, edition 2021) and Go (`1.21+` for `bindings/go` tests). Both the Rust workspace and the Go SDK have **zero external dependencies** and build completely offline:

```sh
cargo build --workspace
sh hack/ci.sh
```

Extract a full exact 1D tax regime atlas in one command:

```sh
cargo run -p graphula-cli -- atlas fixtures/us-tax-2024.json \
  --axis salary --min 0 --max 400000 \
  --circumstance filing_status=single \
  --param pretax_401k=0 \
  --output total_tax --output roth_ira_limit --output net_cash
```

Every analysis command accepts `--json` for canonical machine-readable output. See [docs/user/quickstart.md](docs/user/quickstart.md) for end-to-end walkthroughs.

<!-- markframe:block:sec-packs:start -->
<a id="built-in-reference-packs"></a>
<p align="center">
  <picture><source media="(prefers-color-scheme: dark)" srcset="./brand/readme/section-sec-packs.svg"/><source media="(prefers-color-scheme: light)" srcset="./brand/readme/section-sec-packs-light.svg"/><img src="./brand/readme/section-sec-packs.svg" width="100%" alt="06 -- Built-in Reference Packs"/></picture>
</p>
<!-- markframe:block:sec-packs:end -->

Four clean-room domain pack groups ship in [`fixtures/`](fixtures/) to demonstrate cross-domain generality with zero core coupling (all evaluated strictly on synthetic scenarios):

| Domain pack | Fixtures | Walkthrough |
|---|---|---|
| **U.S. Federal Tax & Cited 2024 Statutory Pack** | `us-tax-2024.json`, `us-tax-2025.json`, `craneq-parity.json`, `cited-reference-pack.json` | [Quickstart](docs/user/quickstart.md) |
| **Formulaic Web Categorization (8-signal)** | `web-categorization.json`, `web-categorization-v2.json`, `web-categorization-sample.jsonl`, `derived-categorization.json` | [Web Categorization Guide](docs/user/web-categorization.md) |
| **Brand-Impersonation Detection & Tuning** | `brand-impersonation.json`, `brand-impersonation-v2.json`, `brand-impersonation-labeled.jsonl` | [Brand Detection Guide](docs/user/brand-detection.md) |
| **Multi-Signal 4-Parameter Scoring** | `multi-signal-scoring.json`, `multi-signal-scoring-labeled.jsonl` | [Core Concepts](docs/user/concepts.md) |

<!-- markframe:block:sec-cli:start -->
<a id="cli-reference"></a>
<p align="center">
  <picture><source media="(prefers-color-scheme: dark)" srcset="./brand/readme/section-sec-cli.svg"/><source media="(prefers-color-scheme: light)" srcset="./brand/readme/section-sec-cli-light.svg"/><img src="./brand/readme/section-sec-cli.svg" width="100%" alt="07 -- CLI Reference"/></picture>
</p>
<!-- markframe:block:sec-cli:end -->

<details open>
<summary><strong>Discretize, explain &amp; inspect</strong></summary>

| Command | Purpose |
|---|---|
| `graphula validate <graph.json>` | Validate `graphula/v1` schema, DAG acyclicity, static `Num`/`Sym`/`Set` types, and exact rationals |
| `graphula eval <graph.json> ...` | Evaluate one state with active regime bounds, marginal slope, active branches, and citations |
| `graphula local-cell <graph.json> ...` | Extract the exact active multi-D half-space cell, inscribed `L∞` solid core (`--compact` for high-D wire), and 1-hop `--step-wall` neighbor without `O(n^d)` enumeration |
| `graphula explain <graph.json> ...` | Plain-English decision card: stability verdict, closest tipping point, active rules, and `--target` flip plan |
| `graphula atlas <graph.json> ...` | Exact 1D structural discretization across `[min, max]` for a circumstance stratum |
| `graphula atlas2d <graph.json> ...` | Exact 2D convex-polygon discretization across `[x_min, x_max] × [y_min, y_max]` with exact areas & adjacency |
| `graphula cliffs <graph.json> ...` | Enumerate every kink, cliff, and `label_flip` boundary with exact jump magnitudes and `--at` proximity |
| `graphula rank-axes <graph.json> ...` | Sweep every bounded numeric axis to rank flip margins, local slopes, and pruned zero-influence signals |

</details>

<details>
<summary><strong>Optimize &amp; counterfactuals</strong></summary>

| Command | Purpose |
|---|---|
| `graphula optimize <graph.json> ...` | Exact 1D constrained per-regime optimization (`--maximize`/`--minimize` + `--where` constraints) |
| `graphula optimize2d <graph.json> ...` | Exact 2D constrained polyhedral vertex optimization across convex regimes |
| `graphula flip <graph.json> ...` | Exact 1D minimal-perturbation counterfactual solver (`--target`, optional `--step` verified snapping) |
| `graphula flip2d <graph.json> ...` | Exact 2D weighted-L1 counterfactual solver via 4-quadrant affine polygon splitting |

</details>

<details>
<summary><strong>Calibrate, tune, compare &amp; audit</strong></summary>

| Command | Purpose |
|---|---|
| `graphula diff <graph.json> ...` | Compare two parameter/circumstance scenarios with exact deltas, label/tag flips, and rule diffs |
| `graphula transition <a.json> <b.json> ...` | Exact common-refinement policy/period transition diff with max-divergence witnesses & flip fractions |
| `graphula batch <graph.json> --input ...` | Deterministic JSONL batch evaluator with `--compare <b.json>` category migration matrix and drift ledger |
| `graphula omissions <graph.json> --input ...` | Omission & default-sensitivity audit across JSONL records with single-input invariance proofs, joint-unresolved guard, and `--fail-on-assumed` gating |
| `graphula calibrate <graph.json> --input ...` | Ground-truth JSONL confusion matrix, branch FP/FN blame, error-margin forensics, and `--compare` diff |
| `graphula tune <graph.json> --input ...` | Exact continuous 1D sweep over any threshold or weight for optimal safe intervals, Pareto frontier & `--html` |
| `graphula tune2d <graph.json> --input ...` | Exact 2D joint parameter arrangement (e.g. threshold × weight) with optimal safe polygons, the regions they form and the records that change class at each border, Pareto frontier, `--html` 2D heatmap & `--html-3d` WebGL2 3D relief |
| `graphula descent <graph.json> --input ...` | Exact line searches over a fixed set of directions through more than two parameters, ending with a certificate that the final point is optimal along those directions only |

</details>

<details>
<summary><strong>Verify, visualize &amp; tooling</strong></summary>

| Command | Purpose |
|---|---|
| `graphula verify <graph.json> --oracle ...` | Differentially verify discretized witness points against any external `graphula.witness/v1` oracle |
| `graphula probe --oracle ...` | Adaptively bisect a black-box external oracle across `[min, max]` (with optional `--grid <step>`) |
| `graphula export-html <graph.json> ...` | Export a zero-CDN single-file interactive explorer (1D curve+cliffs, 2D polygons, flip arrows, or `--3d [--z-output <node>]` WebGL2 3D extrusion) |
| `graphula version` | Print Graphula version and supported IR / witness schemas |

</details>

<!-- markframe:block:sec-map:start -->
<a id="repository-map"></a>
<p align="center">
  <picture><source media="(prefers-color-scheme: dark)" srcset="./brand/readme/section-sec-map.svg"/><source media="(prefers-color-scheme: light)" srcset="./brand/readme/section-sec-map-light.svg"/><img src="./brand/readme/section-sec-map.svg" width="100%" alt="08 -- Repository Map"/></picture>
</p>
<!-- markframe:block:sec-map:end -->

| Path | Responsibility |
|---|---|
| [`spec/graphula-v1.md`](spec/graphula-v1.md) | Language-neutral `graphula/v1` Formula Graph IR and Adapted Scenario Graph contract |
| [`spec/graphula-witness-v1.md`](spec/graphula-witness-v1.md) | Decoupled JSONL differential witness & oracle protocol |
| `crates/graphula-ir/` | Zero-dependency exact `i128` rational arithmetic, exact sums of any size (`WideSum`), 3-valued `Outcome`, IR types, validator, JSON codec |
| `crates/graphula-core/` | 1D & 2D piecewise-affine discretizer, optimizer, counterfactuals, transitions, calibration, tuning, oracle client, 2D SVG & 3D WebGL2 HTML export |
| `crates/graphula-cli/` | `graphula` CLI binary (24 commands, human decimal+exact formatting, canonical `--json`) |
| [`bindings/go/`](bindings/go/README.md) | **Primary SDK:** zero-dependency, `CGO_ENABLED=0` Go `GraphBuilder` DSL + CLI client across all 24 commands |
| `crates/graphula-ffi/` | Zero-dependency C ABI (`include/graphula.h`) and `wasm32` linear-memory exports across 18 JSON endpoints |
| `bindings/python/` | Secondary/optional stdlib Python 3 `GraphBuilder` DSL + `ctypes` FFI wrapper (`graphula.py`) |
| `viz/` | Zero-CDN interactive WebGL2 3D & rule-flow WASM Studio (`sh hack/build-viz.sh` compiles `graphula_ffi.wasm` directly into `viz/`) |
| `fixtures/` | Clean-room reference domain packs (tax/CraneQ parity, cited 2024 statutory pack, 8-signal web categorization, brand impersonation, 4-parameter multi-signal scoring) |
| [`docs/`](docs/user/README.md) | [Pareto Frontier Case Study](docs/case-study-pareto-wall.md), user guides ([quickstart](docs/user/quickstart.md), [concepts](docs/user/concepts.md), [limitations](docs/user/limitations.md)), [lineage](docs/lineage.md), [DESIGN.md](docs/DESIGN.md), and [PHASES.md](docs/PHASES.md) |
| [`hack/ci.sh`](hack/ci.sh) | Single commit gate (`cargo fmt`, `cargo clippy`, `cargo test`, `wasm32`, `bindings/go` `gofmt`/`go vet`/`CGO_ENABLED=0 go test`, `M0`–`M12` acceptance gates with `M10.2` blocked on an external witness runner, `local_cell.sh`, DCO) mirrored by [`.github/workflows/ci.yml`](.github/workflows/ci.yml), plus [`hack/bench.sh`](hack/bench.sh) and [`hack/bench_m12.py`](hack/bench_m12.py) release benchmarks |

## Maturity & boundaries

Graphula **[v0.3.1](CHANGELOG.md)** ships `M0`–`M9`, `M10.1`/`M10.3`, `M11`, and `M12` (including §3.6 open-cell `RegionTracker` and tag-verified release archives; `M10.2` remains blocked on an external `graphula.witness/v1` runner), superseding **[v0.3.0](https://github.com/Graphula-io/graphula/releases/tag/v0.3.0)**, **[v0.2.0](https://github.com/Graphula-io/graphula/releases/tag/v0.2.0)** (`M6`–`M11`), and **[v0.1.0](https://github.com/Graphula-io/graphula/releases/tag/v0.1.0)** (`M0`–`M5`); annotated tag `v0.3.1` names the release, and the [hosted site](https://graphula-io.github.io/graphula/) tracks the interactive `3D → 0D` collapse platform, [Open Core vs. Pro comparison](https://graphula-io.github.io/graphula/#compare), and dedicated [Open Source Docs, Demos & Cookbook](https://graphula-io.github.io/graphula/open-source.html). PyPI wheels and crates.io packages are not published yet — download a tag-verified release archive from GitHub Releases, build directly offline from source, or explore the [hosted site](https://graphula-io.github.io/graphula/) and [live demos](https://graphula-io.github.io/graphula/open-source.html#live-demos). See [ROADMAP.md](ROADMAP.md) for milestone history, [docs/PHASES.md](docs/PHASES.md) for verified acceptance evidence, [docs/lineage.md](docs/lineage.md) for what is established and what Graphula adds, and [docs/user/limitations.md](docs/user/limitations.md) for current fail-closed boundaries.

## Contributing & license

- Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request and run `sh hack/ci.sh` locally.
- Every commit requires a [DCO](DCO) sign-off (`git commit -s`) and Conventional Commit formatting.
- Maintainers, governance, and security reporting live in [MAINTAINERS.md](MAINTAINERS.md), [GOVERNANCE.md](GOVERNANCE.md), and [SECURITY.md](SECURITY.md).
- Licensed under the [Apache License, Version 2.0](LICENSE) — see [NOTICE](NOTICE) for attribution requirements.

---

<div align="center">

<sub>Visual modules rendered with [markframe](https://github.com/grassclaw/markframe)</sub>

</div>
