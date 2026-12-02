# Subsystem Designs

Significant subsystem specifications live here, one file per subsystem, linked from `docs/DESIGN.md` §5 and reviewed before the code they govern merges.

Active subsystem designs:
- [m1-typed-values-and-rules.md](m1-typed-values-and-rules.md) — unified `Num`/`Sym`/`Set` node values, `first_match` priority chains, tag aggregation, and `LabelFlip` boundaries (governs M1.0)
- [m1-polyhedral-discretization.md](m1-polyhedral-discretization.md) — exact 2D convex-polygon splitting and regime adjacency graph (governs M1.1)
- [m1-oracle-modality.md](m1-oracle-modality.md) — differential verification and adaptive bisection over `graphula.witness/v1` (governs M1.2)
- [m2-lever-optimization.md](m2-lever-optimization.md) — exact 1D/2D constrained per-regime optimization, weighted-L1 counterfactual flips, multi-period transitions, C/Python/WASM FFI, and zero-CDN HTML explorer (governs M2.1 + M2.2)
- [m3-sensitivity-and-batch.md](m3-sensitivity-and-batch.md) — multi-axis sensitivity radar (`rank-axes`), deterministic JSONL batch policy auditing (`batch`), verified `--step` attained counterfactuals, human decimal UX, and SVG curve/arrow visual exports (governs M3.1 + M3.2)
- [m4-calibration-tuning-and-explain.md](m4-calibration-tuning-and-explain.md) — exact ground-truth corpus calibration & forensics (`calibrate`), continuous 1D exact threshold/weight tuning (`tune`), plain-English decision cards (`explain`), full FFI parity, and zero-dep Python `GraphBuilder` DSL (governs M4.1 + M4.2)
- [m5-joint-2d-tuning-and-benchmarks.md](m5-joint-2d-tuning-and-benchmarks.md) — exact 2D joint parameter/weight polygon tuning (`tune2d`), zero-CDN 2D heatmap HTML visualization, direct exact scalar point evaluation, and deterministic release throughput benchmarks (governs M5.1 + M5.2)
- [m6-randomized-differential-harness.md](m6-randomized-differential-harness.md): a seeded generator of formula graphs, a reference interpreter written from the specification, the properties that compare both production evaluators against it, and the fix for the boolean disagreement of finding R12 (governs M6.0 to M6.3)
- [m12-throughput-and-bounded-reports.md](m12-throughput-and-bounded-reports.md): proposed and not yet in the plan. What was measured after M6.5 and M7.5, and six proposals: a batch that streams, a batch on several cores, less allocation for every record, a condition that stops at the first operand that settles it, borders of a bounded size, and regions that keep nothing behind the sweep line.
- [m7-arrangement-dual-graph-tuning.md](m7-arrangement-dual-graph-tuning.md): 2D tuning that classifies the corpus once and carries confusion counts across the edges of the arrangement's dual graph, a sweep construction whose own state is linear in the number of lines, regions of constant classification, and overflow-free sums (governs M7.1 to M7.4, all implemented)
