# Limitations

This page records what Graphula M0 does **not** do yet.

- **1D sweep axis only in M0:** `atlas` and `cliffs` discretize along one ordered parameter axis at a time while holding other ordered parameters fixed at supplied values. Joint 2D/multi-D polyhedral partitioning is planned for M1.
- **Affine expressions along the sweep axis:** Multiplying two expressions that both depend non-trivially on the active sweep axis (quadratic or higher degree) returns an explicit `NonAffineSweep` error rather than silently approximating. Scaling by constants or parameters fixed off-axis is exact.
- **Integer-backed rational bounds:** Exact arithmetic uses `i128` numerator/denominator with checked overflow detection (`ArithmeticOverflow` error). Arbitrary-precision `BigInt` fallback is deferred until a domain requires denominators exceeding `i128`.
- **No external oracle adapter yet:** Differential execution against a compiled `craneq-io/engine` binary is planned for M1. M0 proves semantic parity via the static `fixtures/craneq-parity.json` fixture.
- **Synthetic fixtures are not tax advice:** `fixtures/us-tax-2024.json` is an educational/engineering demonstration of Graphula's discretization mechanics over synthetic 2024 federal parameters, not a complete or legally reviewed tax return engine.
- **Pre-release status:** No tagged release, binary installer, or published crate exists yet.
