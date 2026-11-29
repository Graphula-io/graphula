# Subsystem Designs

Significant subsystem specifications live here, one file per subsystem, linked from `docs/DESIGN.md` §5 and reviewed before the code they govern merges.

Planned subsystem designs:
- `m1-polyhedral-discretization.md` — 2D/multi-D hyperplane splitting and cell adjacency (governs M1.1)
- `m1-oracle-modality.md` — adaptive bisection and differential verification against external evaluators such as `craneq-io/engine` (governs M1.2)
- `m2-lever-optimization.md` — per-cell optimization across reachable regimes (governs M2.1)
