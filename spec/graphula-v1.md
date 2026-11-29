# Graphula v1 Specification (`graphula/v1`)

> Status: Draft v1.0, 2026-11-29. Language-neutral interchange contract for Formula Graphs, Scenario Evaluations, Adapted Regime Atlases, and Scenario Diffs.

## 1. Exact Numbers

All numeric constants in `graphula/v1` are encoded as JSON strings representing exact decimal or rational numbers (for example `"14600"`, `"0.24"`, `"-100.50"`, or `"3/25"`). Consumers and producers MUST NOT rely on IEEE-754 floating-point equality when parsing or comparing thresholds. Integer JSON numbers are accepted by reference parsers as exact integers, while JSON floats are rejected in strict mode to prevent silent binary-rounding drift.

## 2. Three-Valued Outcome (`Outcome`)

Every formula evaluation yields one of three disjoint variants:

| Variant | JSON shape | Meaning |
|---|---|---|
| `determined` | `{"status": "determined", "value": "<rational>"}` (point) or `{"status": "determined", "slope": "<r>", "intercept": "<r>"}` (cell affine form) | Exact value or adapted closed form |
| `unresolved` | `{"status": "unresolved", "missing": "<fact>"}` | Required input fact was omitted (`null`/absent) |
| `outsideScope` | `{"status": "outsideScope", "boundary": "<reason>"}` | Input falls outside modeled statutory or domain scope |

**Precedence:** `outsideScope` > `unresolved` > `determined`. A known scope mismatch overrides a missing fact.

## 3. Formula Graph Document

```json
{
  "schema": "graphula/v1",
  "id": "example-graph",
  "title": "Human-readable title",
  "description": "Optional summary",
  "domain": "us-federal-tax",
  "params": [
    {
      "name": "salary",
      "unit": "usd",
      "min": "0",
      "max": "400000",
      "default": "0"
    }
  ],
  "circumstances": [
    {
      "name": "filing_status",
      "values": ["single", "married_joint"],
      "default": "single"
    }
  ],
  "nodes": [
    {
      "id": "taxable_income",
      "description": "Adjusted gross income minus standard deduction, floored at zero",
      "citations": ["26 USC 63(a)"],
      "expr": {
        "op": "max",
        "args": [
          { "op": "const", "value": "0" },
          {
            "op": "sub",
            "lhs": { "op": "ref", "node": "agi" },
            "rhs": { "op": "ref", "node": "standard_deduction" }
          }
        ]
      }
    }
  ]
}
```

### Supported Expression Operators (`expr.op`)

| `op` | Fields | Exact semantics |
|---|---|---|
| `const` | `value: "<rational>"` | Exact constant |
| `param` | `name: "<param>"` | Ordered parameter; returns `unresolved(name)` if omitted |
| `ref` | `node: "<node_id>"` | References an earlier node in topological order |
| `add` | `lhs`, `rhs` | Exact addition |
| `sub` | `lhs`, `rhs` | Exact subtraction |
| `scale` | `factor: "<rational>"`, `expr` | Multiply by exact rational constant |
| `mul` | `lhs`, `rhs` | Exact multiplication (at least one operand must be constant along the active 1D sweep axis in M0) |
| `min` / `max` | `args: [expr, ...]` | Exact piecewise min/max; splits interval at exact affine intersections |
| `clamp` | `expr`, `min: "<r>"`, `max: "<r>"` | Equivalent to `min(max(expr, min), max)` |
| `when` | `label?`, `cond`, `then`, `else` | Conditional branch; records active branch label in cell provenance |
| `brackets` | `label?`, `input`, `tiers: [{"up_to": "<r>" | null, "rate": "<r>", "label?"}]` | Progressive marginal bracket schedule on `max(0, input)` |
| `linear_phaseout` | `label?`, `base`, `metric`, `start: "<r>"`, `end: "<r>"` | Full `base` when `metric <= start`, linear reduction across `(start, end)`, `0` when `metric >= end` |
| `unresolved` | `missing: "<fact>"` | Explicit unresolved outcome |
| `outside_scope` | `boundary: "<reason>"` | Explicit out-of-scope outcome |

### Supported Condition Predicates (`cond.op`)

| `op` | Fields | Semantics |
|---|---|---|
| `cmp` | `cmp: "<" \| "<=" \| "==" \| ">=" \| ">"`, `lhs`, `rhs` | Exact rational comparison; splits interval at exact root of `lhs - rhs = 0` |
| `circumstance_eq` | `name`, `value` | True when discrete circumstance equals `value` |
| `circumstance_in` | `name`, `values: [...]` | True when discrete circumstance is in `values` |
| `param_missing` | `name` | True when ordered parameter `name` is omitted |
| `and` / `or` | `args: [cond, ...]` | Boolean conjunction / disjunction |
| `not` | `cond` | Boolean negation |

## 4. Adapted Regime Atlas Output (`atlas --json`)

Each regime cell represents an exact interval (`lo_inclusive`, `lo`, `hi`, `hi_inclusive`) on the sweep axis where every requested output has one fixed `Outcome<Affine>` formula (`slope * x + intercept`) and one fixed set of active branches and citations. Adjacent regimes are joined by explicit boundary transitions recording:

- `at`: exact rational threshold
- `kind`: `"cliff"` (non-zero output value discontinuity), `"kink"` (continuous value, non-zero slope jump), `"status_change"` (transition across `determined`/`unresolved`/`outsideScope`), or `"rule_change"` (branch provenance change)
- `value_jumps`: per-output right-limit minus left-limit jump
- `slope_jumps`: per-output right-slope minus left-slope jump
- `activated_branches` / `deactivated_branches`: exact subgraph adaptation diff
