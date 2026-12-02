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

Every expression has a static value type (`Num`, `Sym`, or `Set`), verified during DAG validation. `unresolved` and `outside_scope` are polymorphic across all three value types.

| `op` | Type | Fields | Exact semantics |
|---|---|---|---|
| `const` | `Num` | `value: "<rational>"` | Exact numeric constant |
| `param` | `Num` | `name: "<param>"` | Ordered parameter; returns `unresolved(name)` if omitted |
| `sym` | `Sym` | `value: "<label>"` | Exact discrete symbolic verdict/category constant |
| `tags` | `Set` | `values: ["<tag>", ...]` | Exact multi-label tag set constant |
| `ref` | any | `node: "<node_id>"` | References an earlier node in topological order |
| `add` | `Num` | `lhs`, `rhs` | Exact addition |
| `sub` | `Num` | `lhs`, `rhs` | Exact subtraction |
| `scale` | `Num` | `factor: "<rational>"`, `expr` | Multiply by exact rational constant |
| `mul` | `Num` | `lhs`, `rhs` | Exact multiplication (at least one operand constant along active sweep axis/axes) |
| `min` / `max` | `Num` | `args: [expr, ...]` | Exact piecewise min/max; splits regimes at exact affine intersections |
| `clamp` | `Num` | `expr`, `min: "<r>"`, `max: "<r>"` | Equivalent to `min(max(expr, min), max)` |
| `tag_if` | `Set` | `label?`, `cond`, `tag: "<tag>"` | Returns `{tag}` when `cond` is true, `{}` when false |
| `set_union` | `Set` | `args: [expr, ...]` | Exact union of tag-set expressions |
| `set_diff` | `Set` | `lhs`, `rhs` | Exact set difference `lhs \ rhs` |
| `when` | `T` | `label?`, `cond`, `then`, `else` | Polymorphic conditional branch (`Num`, `Sym`, or `Set`); records active branch label |
| `first_match` | `T` | `label?`, `cases: [{"name", "cond", "then"}]`, `default` | Ordered priority rule chain with short-circuit cone-of-influence pruning |
| `brackets` | `Num` | `label?`, `input`, `tiers: [{"up_to": "<r>" \| null, "rate": "<r>", "label?"}]` | Progressive marginal bracket schedule on `max(0, input)` |
| `linear_phaseout` | `Num` | `label?`, `base`, `metric`, `start: "<r>"`, `end: "<r>"` | Full `base` when `metric <= start`, linear reduction across `(start, end)`, `0` when `metric >= end` |
| `unresolved` | any | `missing: "<fact>"` | Explicit unresolved outcome |
| `outside_scope` | any | `boundary: "<reason>"` | Explicit out-of-scope outcome |

### Outcomes in expressions

- `add`, `sub`, `mul`, `min`, `max`, `set_union`, `set_diff`, and `linear_phaseout` over its `base` and `metric`, evaluate every operand and combine the outcomes by the precedence of §2. Among operands of equal precedence, the leftmost supplies the reported `missing` fact or `boundary`.
- `scale`, `clamp` and `brackets` take the outcome of their operand when it is not `determined`.
- `when` evaluates its condition and then only the branch the condition selects. If the condition is `unresolved` or `outside_scope`, so is the result, and neither branch is evaluated.
- `first_match` evaluates its cases in order and yields the `then` of the first case whose condition is `true`. A case whose condition is `unresolved` or `outside_scope` ends the chain with that outcome. If every condition is `false`, the result is `default`.
- `tag_if` takes the outcome of its condition when that is not `determined`.

Two operators need their arithmetic stated:

- `brackets`: with `u = max(0, input)`, each tier contributes `rate × max(0, min(u, up_to) − floor)`, where `floor` is the previous tier's `up_to`, or `0` for the first tier, and an open-ended tier (`up_to: null`) has no upper limit. Above the last `up_to` of a schedule with no open-ended tier, nothing more is added. Validation rejects a schedule in which an `up_to` is not above the previous tier's, or not above `0` for the first tier, and one in which an open-ended tier comes before the last.
- `linear_phaseout`: `start` must be below `end`, and a document in which it is not is rejected. With both operands `determined`, the value is `base` when `metric <= start`, `0` when `metric >= end`, and `base × (end − metric) / (end − start)` in between.

### Supported Condition Predicates (`cond.op`)

| `op` | Fields | Semantics |
|---|---|---|
| `cmp` | `cmp: "<" \| "<=" \| "==" \| ">=" \| ">"`, `lhs` (`Num`), `rhs` (`Num`) | Exact rational comparison; splits regime along `lhs - rhs = 0` |
| `sym_eq` | `expr` (`Sym`), `value` | True when derived `Sym` expression equals `value` |
| `sym_in` | `expr` (`Sym`), `values: [...]` | True when derived `Sym` expression is in `values` |
| `has_tag` | `expr` (`Set`), `tag` | True when derived `Set` expression contains `tag` |
| `circumstance_eq` | `name`, `value` | True when discrete circumstance equals `value` |
| `circumstance_in` | `name`, `values: [...]` | True when discrete circumstance is in `values` |
| `param_missing` | `name` | True when ordered parameter `name` is omitted |
| `and` / `or` | `args: [cond, ...]` | Boolean conjunction / disjunction |
| `not` | `cond` | Boolean negation |

### Outcomes in conditions

A condition evaluates to `true`, `false`, `unresolved` or `outside_scope`.

- `cmp` combines the outcomes of its two operands by the precedence of §2. When both have the same precedence, the left operand supplies the reported `missing` fact or `boundary`. `sym_eq`, `sym_in` and `has_tag` take the outcome of their expression when it is not `determined`.
- `not` swaps `true` and `false` and leaves `unresolved` and `outside_scope` unchanged.
- `and` and `or` evaluate their operands left to right. `and` stops at the first operand that is not `true` and takes that operand's outcome. `or` stops at the first operand that is not `false` and takes that operand's outcome. Operands after that one are not consulted.

An operand that is `unresolved` or `outside_scope` therefore affects an `and` only when every operand before it is `true`, and an `or` only when every operand before it is `false`. With `y` omitted, `and(x < 5, y > 0)` is `false` wherever `x >= 5` and `unresolved(y)` wherever `x < 5`. Operand order is significant: `and(y > 0, x < 5)` with `y` omitted is `unresolved(y)` everywhere.

An operand that is not consulted takes no part in the precedence of §2, and contributes no active branch and no citation. `and(a, b)` with `a` `unresolved` and `b` `outside_scope` is `unresolved`, because `b` is never reached; `and(b, a)` is `outside_scope`.

In a sweep of one parameter, the outcome of a condition at a point is the same whether the point is evaluated directly or located in a regime, and it does not depend on the interval swept. A sweep of two parameters does not represent the boundaries of its cells, nor the line on which an `==` holds when the difference of its two sides varies. Away from those, it agrees with direct evaluation.

## 4. Adapted Regime Atlas Output (`atlas --json`, `atlas2d --json`)

Each regime cell represents an exact interval (`atlas`) or exact convex polygon (`atlas2d`) where every requested output has one fixed `Outcome<Affine>` (`Num`), `Outcome<String>` (`Sym`), or `Outcome<BTreeSet<String>>` (`Set`) and one fixed set of active branches and citations. Adjacent regimes are joined by explicit boundary transitions recording:

- `at` (1D) or `edge` (2D): exact rational threshold or shared polygon segment
- `kind`: `"status_change"`, `"cliff"` (numeric value discontinuity), `"label_flip"` (`Sym` verdict flip or `Set` tag addition/removal), `"kink"` (numeric slope discontinuity), or `"rule_change"` (branch provenance change)
- `value_jumps` / `slope_jumps` / `label_flips` / `tag_flips`: exact per-output transition deltas
- `activated_branches` / `deactivated_branches`: exact subgraph adaptation diff

### What a regime describes in one and in two dimensions

`atlas` over one parameter is exact at every point of the swept interval. Regimes are intervals with open or closed ends, each point belongs to exactly one regime, and a single point at which an output differs from both sides is a regime of its own.

`atlas2d` over two parameters is exact at every point that lies strictly inside a regime's polygon and on no equality locus, as defined below. Two kinds of points, each a set of zero area, are not described:

- **Edges.** A polygon includes its edges, and two neighbouring regimes both include the edge they share. Neither regime's closed form is a statement about a point on that edge.
- **Equality loci.** On a piece of the box where both sides of an `==` comparison have one affine form each, the comparison is evaluated exactly when the two sides differ by a constant, and is taken as false throughout the piece when their difference varies. In the second case the line inside the piece on which the two sides are equal is an equality locus, and it is not represented.

A regime's reported witness is a point of its polygon, and it can lie on an equality locus. For any single point, direct evaluation (`eval` without `--axis`) is the authority.
