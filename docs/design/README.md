# Subsystem Designs

Significant subsystem specifications live here, one file per subsystem, linked from `docs/DESIGN.md` §5 and reviewed before the code they govern merges.

Active subsystem designs:
- [m1-typed-values-and-rules.md](m1-typed-values-and-rules.md) — unified `Num`/`Sym`/`Set` node values, `first_match` priority chains, tag aggregation, and `LabelFlip` boundaries (governs M1.0)
- [m1-polyhedral-discretization.md](m1-polyhedral-discretization.md) — exact 2D convex-polygon splitting and regime adjacency graph (governs M1.1)
- [m1-oracle-modality.md](m1-oracle-modality.md) — differential verification and adaptive bisection over `graphula.witness/v1` (governs M1.2)

Planned subsystem designs:
- `m2-lever-optimization.md` — per-cell optimization across reachable regimes (governs M2.1)
