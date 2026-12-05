# Graphula Differential Witness Protocol (`graphula.witness/v1`)

> Status: Draft v1.0, 2026-11-29. Decoupled JSON-lines (JSONL) stdin/stdout interchange protocol allowing `graphula` to verify discretized regimes against, or adaptively probe, any external rule evaluator (such as `craneq-io/engine` in Lean 4) with zero compile-time coupling.

## 1. Transport

- The oracle is invoked as a subprocess (`graphula verify --oracle <cmd>` or `graphula probe --oracle <cmd>`).
- Graphula writes one compact JSON object per line (UTF-8, `\n`-terminated) to the oracle's `stdin`, then closes `stdin`.
- The oracle writes one compact JSON object per line to `stdout` in the **same request order**, exiting `0` on clean completion.
- Graphula writes requests while concurrently draining `stdout` and `stderr`, so an oracle may answer incrementally or only after reading all input.
- Each invocation is bounded: if the oracle has not exited within 60 s, or emits more than 64 MiB on `stdout` (1 MiB of `stderr` is retained), graphula kills it and fails with an error.
- Floating-point JSON numbers are forbidden in both requests and responses; exact numbers are encoded as decimal or rational strings.

## 2. Request Record

```json
{
  "schema": "graphula.witness/v1",
  "id": "w0",
  "rule": "us.irc.property_basis.realized2024",
  "context": { "jurisdiction": "usFederal", "period": "calendarYear:2024" },
  "circumstances": { "basis_mode": "outright_gift" },
  "params": { "carryover_basis": "10000", "gift_fmv": "8000", "proceeds": "9000" },
  "unit": "usd_cents"
}
```

- `params` values are exact rational strings or `null` (representing an explicitly missing fact to exercise `unresolved`).
- `unit` documents the numeric unit expected by `rule` (for example `"usd"`, `"usd_cents"`, `"ratio"`).

## 3. Response Record

```json
{
  "schema": "graphula.witness/v1",
  "id": "w0",
  "rule": "us.irc.property_basis.realized2024",
  "unit": "usd_cents",
  "outcome": { "status": "determined", "value": "0" },
  "source_revision": "54739fc202d8c5f8fb1ad5659bb578067a6c188c",
  "engine_revision": "208ef96",
  "citations": ["26 USC 1001(a)", "26 USC 1015(a)"]
}
```

- **`unit` is required on both request and response** and MUST match identically (no implicit unit conversion between `usd` and `usd_cents`). Graphula fails closed if `response.unit != request.unit`, even when the numeric value is `"0"`.
- **`context` is explicit and fail-closed**: an oracle MUST NOT silently default a missing `jurisdiction` or `period` when its rule requires scope context; callers pass `--context jurisdiction=... --context period=...`.
- **`engine_revision` is optional** alongside `source_revision` so an oracle can report both its statutory source pin and its own engine commit/version.
- **Integer-grid probing (`--grid <step>`)**: for external oracles whose domain is discrete (for example integer USD cents `Nat`), `graphula probe --grid 1` restricts every bisection sample and root refinement query to exact integer multiples of `<step>` relative to `--min`, ensuring no off-grid fractional queries are ever emitted.

### Supported `outcome` shapes

| Outcome | Numeric (`Num`) | Symbolic (`Sym`) | Tag Set (`Set`) |
|---|---|---|---|
| `determined` | `{"status":"determined","value":"-10"}` | `{"status":"determined","sym":"block"}` | `{"status":"determined","tags":["a","b"]}` |
| `unresolved` | `{"status":"unresolved","missing":"carryover basis"}` | same | same |
| `outsideScope` | `{"status":"outsideScope","boundary":"special basis or adjustment rule"}` | same | same |

## 4. Verification Contract

For `graphula verify`, Graphula generates witness points covering every regime in the discretized atlas (interior midpoints and exact boundary endpoints) plus optional negative/epistemic witnesses (`missing` parameters or out-of-scope circumstances). Any mismatch in `status`, exact `value`/`sym`/`tags`, or missing/boundary reason fails verification with exit code `1` and reports the exact witness vector and divergence.
