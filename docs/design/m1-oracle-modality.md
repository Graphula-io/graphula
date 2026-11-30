# M1.2 Subsystem Design — Adaptive Oracle Modality & Differential Verification

> Governs M1.2 (`crates/graphula-core/src/oracle.rs`, `graphula verify`, `graphula probe`). Linked from [docs/DESIGN.md](../DESIGN.md) §5.
> Status: active implementation spec, 2026-11-29.

## 1. Purpose

Graphula supports two oracle workflows over the decoupled [spec/graphula-witness-v1.md](../../spec/graphula-witness-v1.md) JSONL protocol:

1. **Differential Verification (`graphula verify --oracle <cmd>`):**
   - Discretizes a white-box `graphula/v1` formula graph into exact regimes (1D).
   - Generates a deterministic witness suite covering every regime's interior midpoint, boundary coordinates, and optional missing-param / out-of-scope probes.
   - Executes `<cmd>` once in batch mode over stdin/stdout, compares every exact `Outcome` (`determined` value/sym/tags, `unresolved`, `outsideScope`) against Graphula's own evaluation, and exits `0` only on 100% exact match.
2. **Adaptive Oracle Discretization (`graphula probe --oracle <cmd>`):**
   - Treats `<cmd>` as a black-box evaluator over an axis `[lo, hi]` with no white-box IR required.
   - Evaluates `[lo, mid, hi]` (and probes interior points `(lo+mid)/2`, `(mid+hi)/2`) to check whether the interval exhibits a single constant `Sym`/`Set`/`Status` or single affine `Num` formula (collinearity check: three points `(a, fa)`, `(m, fm)`, `(b, fb)` lie on one exact rational line!).
   - Subdivides any non-uniform/non-collinear subinterval via exact rational bisection up to `--max-depth` (or `--tolerance`), isolating discontinuities (`Cliff` / `LabelFlip` / `StatusChange`) and slope changes (`Kink`) automatically!

## 2. Verification

- `hack/acceptance/m1.sh` exercises both modes against a synthetic reference oracle implementing `craneq-io/engine`'s § 1015 dual-basis gift and § 63 standard deduction rules:
  - `graphula verify` passes 100% on exact match.
  - Injecting a 1-cent discrepancy into the oracle fails `graphula verify` with exit code `1` (discriminating failure check).
  - `graphula probe` rediscovers the exact `80` and `100` breakpoints on `[0, 200]` without seeing the formula graph.
