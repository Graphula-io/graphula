# Limitations

This page records what Graphula (`M0` + `M1`) does **not** do yet.

- **Up to 2D continuous sweeps today:** `atlas` discretizes 1D intervals and `atlas2d` discretizes exact 2D convex polygons (subject to `--max-cells`, default 2048). Higher-dimensional sweeps (3D+ polytopes) remain unimplemented; slice along 1–2 axes at a time around anchored cohorts.
- **Affine expressions along active sweep axes:** Multiplying two expressions that both depend non-trivially on active sweep axes (quadratic or higher degree) returns an explicit `NonAffineSweep` error rather than silently approximating. Scaling by constants or off-axis parameters is exact.
- **Integer-backed rational bounds:** Exact arithmetic uses `i128` numerator/denominator with checked overflow detection (`ArithmeticOverflow` error). Arbitrary-precision `BigInt` fallback is deferred until a domain requires denominators exceeding `i128`.
- **Oracle verification tested on synthetic stub:** `graphula verify` and `graphula probe` are proven against `hack/acceptance/craneq_oracle_stub.py` implementing `graphula.witness/v1` (with strict `usd_cents` vs `usd` unit parity); live differential verification against `craneq-io/engine` awaits a public `graphula.witness/v1` CLI entrypoint there.
- **Lever optimization & WASM/FFI deferred to M2:** `graphula optimize` and WebAssembly/Python/C bindings are planned for M2.
- **Synthetic fixtures only:** `fixtures/us-tax-2024.json` and `fixtures/derived-categorization.json` are clean-room educational/engineering demonstrations, not legal tax advice or production security policies.
- **Pre-release status:** No tagged release, binary installer, or published crate exists yet.
