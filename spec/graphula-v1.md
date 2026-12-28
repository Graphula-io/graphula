# Graphula v1 Specification (`graphula/v1`)

> Status: Draft v1.0, 2026-11-29. Language-neutral interchange contract for Formula Graphs, Scenario Evaluations, Adapted Regime Atlases, and Scenario Diffs.

## 1. Exact Numbers

All numeric constants in `graphula/v1` are encoded as JSON strings representing exact decimal or rational numbers (for example `"14600"`, `"0.24"`, `"-100.50"`, or `"3/25"`). Consumers and producers MUST NOT rely on IEEE-754 floating-point equality when parsing or comparing thresholds. Integer JSON numbers are accepted by reference parsers as exact integers, while JSON floats are rejected in strict mode to prevent silent binary-rounding drift.

## 2. Three-Valued Outcome (`Outcome`)

Every formula evaluation yields one of three disjoint variants:

| Variant | JSON shape | Meaning |
|---|---|---|
| `determined` | `{"status": "determined", "value": "<rational>"}` (point) or `{"status": "determined", "slope": "<r>", "intercept": "<r>"}` (cell affine form) | Exact value or adapted closed form |
| `unresolved` | `{"status": "unresolved", "missing": "<fact>"}` | Required input fact was missing (`null`, omitted with no default, or omitted under `--strict-missing`) |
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
    },
    {
      "name": "domains",
      "kind": "set",
      "values": ["web", "database", "payment", "personal"],
      "default": ["web"]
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

### Defaults and Missing Inputs

A declared `"default"` on a `param` or `circumstance` is an **evaluation and sweep fallback**. Each entry in `"circumstances"` defaults to `"kind": "scalar"` (single string value); `"kind": "set"` declares a multi-select fact over the declared `"values"` universe whose optional `"default"` must be a deduplicated array of declared values (`[]` is a valid empty-set default, distinct from omitted or `null`):

- **Standard mode (default):** When a caller omits an input key that declares `"default"`, the engine fills that input from `"default"` and records the input's name in `"defaulted"` (`eval`, `atlas`, `atlas2d`, `batch`, and `explain`). Explicitly supplying the same value as `"default"` produces the same outputs with that input absent from `"defaulted"`, keeping *"omitted and defaulted"* distinct from *"explicitly stated as the default value"*.
- **Inputs with no `"default"`:** Omitting a `param` with no `"default"` resolves to missing (`unresolved(<name>)` wherever read). Omitting a `circumstance` with no `"default"` under standard mode fails closed with an invalid-input error.
- **Explicitly missing inputs:** Supplying `null` in JSON/JSONL (or `missing`/`null` on the CLI, when not a declared circumstance value; `none` also marks a numeric `param` missing) never falls back to `"default"` and resolves to missing (`unresolved(<name>)` wherever read) for both `param` and `circumstance`.
- **Strict-missing mode (`--strict-missing` / `strict_missing: true`):** Ignores `"default"` for every omitted non-swept `param` and every omitted `circumstance`. Every omitted non-swept input resolves to missing (`unresolved(<name>)` wherever read) and `"defaulted"` is empty.

### Supported Expression Operators (`expr.op`)

Every expression has a static value type (`Num`, `Sym`, or `Set`), verified during DAG validation. `unresolved` and `outside_scope` are polymorphic across all three value types.

| `op` | Type | Fields | Exact semantics |
|---|---|---|---|
| `const` | `Num` | `value: "<rational>"` | Exact numeric constant |
| `param` | `Num` | `name: "<param>"` | Ordered parameter; returns `unresolved(name)` when missing (explicitly `null`/`missing`, omitted with no `default`, or omitted under `--strict-missing`), otherwise falls back to declared `default` and records `name` in `defaulted` |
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
| `circumstance_eq` | `name`, `value` | True when scalar discrete circumstance equals `value`; returns `unresolved(name)` when circumstance is missing |
| `circumstance_in` | `name`, `values: [...]` | True when scalar discrete circumstance is in `values`; returns `unresolved(name)` when circumstance is missing |
| `set_intersects` | `name`, `values: [...]` | True when set-valued circumstance (`kind: "set"`) shares at least one member with `values`; returns `unresolved(name)` when missing |
| `set_contains` | `name`, `value` XOR `values: [...]` | True when set-valued circumstance contains `value` (or every member in `values`); exactly one of `value` or `values` is required; returns `unresolved(name)` when missing |
| `set_subset` | `name`, `values: [...]` | True when every member of set-valued circumstance belongs to `values`; returns `unresolved(name)` when missing |
| `param_missing` | `name` | True when ordered parameter `name` is missing (explicitly missing, omitted with no `default`, or omitted under `--strict-missing`) |
| `and` / `or` | `args: [cond, ...]` | Boolean conjunction / disjunction |
| `not` | `cond` | Boolean negation |

### Outcomes in conditions

A condition evaluates to `true`, `false`, `unresolved` or `outside_scope`.

- `cmp` combines the outcomes of its two operands by the precedence of §2. When both have the same precedence, the left operand supplies the reported `missing` fact or `boundary`. `sym_eq`, `sym_in` and `has_tag` take the outcome of their expression when it is not `determined`. `circumstance_eq`, `circumstance_in`, `set_intersects`, `set_contains`, and `set_subset` return `unresolved(name)` when circumstance `name` is missing.
- `not` swaps `true` and `false` and leaves `unresolved` and `outside_scope` unchanged.
- The outcome of `and` and `or` does not depend on the order of their operands. An operand **settles** an `and` when it is `false`, and an `or` when it is `true`.
  1. If any operand settles the condition, that is its outcome, whatever the other operands are: `false` for an `and`, `true` for an `or`.
  2. Otherwise, if any operand is `outside_scope`, so is the condition. Otherwise, if any operand is `unresolved`, so is the condition. This is the precedence of §2. When several operands have the outcome that is reported, the `boundary` or `missing` fact reported is the one whose text sorts first, compared by Unicode code point.
  3. Otherwise every operand is determined and none settles: an `and` is `true` and an `or` is `false`.

A fact that is missing or out of scope therefore leaves a condition open only where the facts that are present do not settle it. With `y` omitted, `and(x < 5, y > 0)` and `and(y > 0, x < 5)` are both `false` wherever `x >= 5` and `unresolved(y)` wherever `x < 5`. `and(a, b)` with `a` `unresolved` and `b` `outside_scope` is `outside_scope` in either order, and `false` in either order once a third operand is `false`.

What a condition cites does not depend on the order of its operands either.

- A condition that some operand settles carries the active branches and citations of one settling operand, and of no other operand. The other operands cannot change the outcome there, so they are not part of the reason for it. When several operands settle, the one taken is the one with the fewest active branches and citations counted together; among those with as many, the one whose set of active branches sorts first, and then the one whose set of citations does. Sets are compared as sorted lists, element by element, by Unicode code point.
- A condition that no operand settles carries the active branches and citations of every operand: each was needed to reach the outcome.

An operand that settles a condition and cites nothing, such as a comparison of a circumstance or of a parameter with a constant, therefore **prunes** the other operands wherever it holds: they leave no active branch, no citation and no regime boundary behind, wherever in the list they were written. `and(mode == "on", a > 0, b > 0)` with `mode` off is `false` with nothing cited, and a sweep of a parameter that only `a` reads is one regime.

**Refusals.** Where an operand that prunes holds over the whole of a sweep, or at the point evaluated, the other operands are not needed, and a refusal met while evaluating one of them (an arithmetic overflow, a non-affine product, a cell budget) is dropped. In a sweep that covers a refusal in the operand's own expression only: a sweep evaluates every node of the graph before any condition, so a refusal in a node that the operand refers to still refuses the sweep, as it does when no condition reads that node. In every other case all operands are evaluated and a refusal in any of them refuses the condition; of several refusals the same one is reported whatever the order. Consulting every operand costs more than stopping at the first that settles: a sweep or a point evaluation can be refused, and a sweep can be cut into more cells on the way to its answer, where a rule that stopped early was not.

*Changed from `v0.1.0`.* The specification of `v0.1.0` did not state a rule for these two operators. Its point evaluator (`eval`) took the operands from left to right and stopped at the first that was not `true` (`and`) or not `false` (`or`), taking its outcome, and its regime engine did not always agree with its point evaluator (finding R12 in `docs/DESIGN.md`). The rule above differs from left to right in three cases, each of which needs an operand that is not determined: a later operand settles a condition that an earlier one left `unresolved` or `outside_scope`; a later operand is `outside_scope` where an earlier one is `unresolved` and none settles; and, among several operands with the reported outcome, the text reported is the one that sorts first, where it was the leftmost. A condition all of whose operands are determined has the same outcome under both rules. What it cites can differ: left to right cited every operand up to the one that stopped it, and the rule above cites one settling operand, or all operands where none settles.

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

- **Edges.** By default a polygon includes its edges, and two neighbouring regimes both include the edge they share (`atlas2d` emitted by `graphula` does not assert edge ownership). An optional per-regime `"edge_strict": [bool, ...]` array (aligned 1-to-1 with `"vertices"`, where `edge_strict[i] == true` marks the open inward half-space along edge `vertices[i] -> vertices[(i + 1) % n]`) may be emitted by strict-inequality compilers; when omitted, all edges are treated as closed (`false`).
- **Equality loci.** On a piece of the box where both sides of an `==` comparison have one affine form each, the comparison is evaluated exactly when the two sides differ by a constant, and is taken as false throughout the piece when their difference varies. In the second case the line inside the piece on which the two sides are equal is an equality locus, and it is not represented.

A regime's reported witness is a point of its polygon, and it can lie on an equality locus. For any single point, direct evaluation (`eval` without `--axis`) is the authority.

The regimes of `atlas2d` are convex cells, and a region on which every requested output has one closed form and the active branches are the same can be reported as several cells. `adjacencies` lists a shared edge only when an outcome, a closed form or the active branches differ across it. How a region is cut into cells is not specified. Two documents that differ only in the order of the operands of an `and` or an `or` describe the same regions, with the same outcomes, active branches and citations, and may cut them into different cells. One of the two can also be refused where the other is answered, because cutting cells in another order does other arithmetic; where both are answered, they agree.

## 5. Local-Cell Extraction (`local-cell --json`)

`local-cell` extracts the exact active linear half-space cell `P(x_0)` around a single concrete operating point `x_0` without enumerating the global `O(n^d)` arrangement. It emits `"schema": "graphula/v1"`, `"kind": "local_cell"` (or `"kind": "local_cell_step"` when stepping across a wall via `--step-wall`), and exact rational strings on every numeric field:

- **Identity & state:** `graph_id`, canonical SHA-256 `cell_id` (computed over `graph_id`, `active_axes`, `active_set_axes`, `include_param_bounds`, `fixed_params`, resolved scalar/set/missing `circumstances`, canonical scale-normalized walls, output formulas, `active_branches`, and `citations`), sorted numeric `active_axes`, `dimension`, `point`, `fixed_params`, `circumstances`, `defaulted`, `include_param_bounds`, and `wall_count`.
- **Outputs:** `outputs.<node>` pairs the concrete evaluated `value` (`{"status":"determined","type":"num"|"sym"|"set","value":...}` or `unresolved` / `outsideScope`) with the exact multi-variable affine/symbolic/tag `formula` valid everywhere inside `P(x_0)` (also using `"value"` for `sym` strings and `set` string arrays).
- **Active walls (`walls[]`):** Deduplicated canonical half-spaces `sum(coeffs[k] * p_k) <op> rhs` (`op` in `"<=" | "<" | "=="`) with `id`, `formula`, `coeffs`, `op`, `rhs`, and `is_param_bound`. Full mode additionally emits `slack`, `l1_norm`, `linf_clearance`, `touch_point`, `axis_clearances`, and provenance `sources[]`.
- **Solid core (`solid_core`):** Exact inscribed `L∞` hypercube centered at `x_0` with `center`, `linf_radius = min_i (slack_i / ||a_i||_1)` (or `null` when unbounded or 0-dimensional), `unbounded` (`linf_radius == null && dimension > 0`), `closed`, `on_boundary`, and `tightest_walls[]`. Full mode additionally emits `box_bounds`, `policy_linf_radius`, `policy_closed`, and `tightest_policy_walls[]`. Every point inside `solid_core` provably satisfies all active walls and preserves exact output formulas, branches, and citations.
- **1D reaches & set-valued boundaries:** Full mode emits per-axis 1D clearances (`axis_reaches`) and discrete set-circumstance sensitivity boundaries (`active_set_axes[]`, `set_axes[]`) for any active `kind: "set"` circumstance (retaining numeric walls in hybrid `and`/`or` expressions whenever an active set axis participates).
- **Compact wire mode (`--compact` / `compact: true`):** Emits minimal wall records (`id`, `formula`, `coeffs`, `op`, `rhs`, `is_param_bound`) and minimal `solid_core` (`center`, `linf_radius`, `unbounded`, `closed`, `on_boundary`, `tightest_walls`), omitting `slack`, `l1_norm`, `linf_clearance`, `sources`, `touch_point`, `axis_clearances`, `box_bounds`, `policy_linf_radius`, `policy_closed`, `tightest_policy_walls`, `axis_reaches`, and `set_axes` (and emitting `active_set_axes` only when non-empty), while preserving exact walls, `outputs`, and canonical `cell_id`.
- **1-hop wall crossing (`--step-wall N [--nudge q]`):** Steps along wall `N`'s unit-`L∞` touch direction past `touch_point` by exact rational `nudge` (default `"1/1000"`), returning `kind: "local_cell_step"`, `from_cell_id`, `to_cell_id`, `same_cell`, `wall_id`, `wall_formula`, `wall_kind`, `nudge`, `touch_point`, `cross_point`, `output_changes`, `activated_branches`, `deactivated_branches`, and the full neighbor `to_cell`.

## 6. Streaming Batch Output (`batch --jsonl`) and Sparse Branch Mode (`--fired-only`)

`batch --jsonl` (with optional `--jobs N`, `1 <= N <= 256`, default `1`) reads JSONL records line-by-line in bounded memory and writes one compact JSON object per emitted record (matching the exact fields of `batch --json` `items[]`) strictly in input order, followed by a single final summary JSON line containing the exact top-level count and drift fields of `batch --json` (`schema`, `graph_a_id`, `graph_b_id`, `total_records`, `defaulted_records`, `drifted_records`, `status_counts`, `category_counts`, `transition_matrix`, `max_numeric_deltas`). Multi-core `--jobs N` output is byte-for-byte identical to `--jobs 1`.

**Streaming contract differences vs. `batch --json`:**
- **Duplicate record IDs:** To maintain `O(1)` memory over arbitrarily long streams, `batch --jsonl` does not buffer a global `seen_ids` set and therefore does not reject duplicate `id` values across lines (unlike `batch --json`, which rejects duplicates fail-closed).
- **Bounded `transition_matrix` cardinality:** When comparing a numeric output against a non-numeric status (`unresolved` or `outsideScope`), `transition_matrix` buckets numeric outcomes under `"determined:num"` so summary memory stays `O(1)` independent of record count.
- **Early pipe termination:** Closing stdout (`BrokenPipe`) cancels active worker threads and exits cleanly with status `0`.

**Sparse branch reporting (`--fired-only` / `"fired_only": true`):**
- Available on point `eval` (without `--axis`) and `batch` (both `--json` and `--jsonl`). Full branch reporting remains the default.
- Output values (`outputs`) and `citations` are unchanged. For `tag_if` rules whose condition evaluates to `false`, the engine omits `<label>:off` and non-firing guard branches from `active_branches`, sizing output by the rules that fired rather than total rules in the graph (zero branch labels emitted for a record matching zero `tag_if` rules). Combining `--fired-only` with `eval --axis` is rejected fail-closed.

## 7. Bounded Region Border Witnesses (`tune2d --json`)

When `tune2d` lists regions (`cells_count <= 2048`), the top-level report includes `"max_border_records"` (default `16`, or `null` when `--all-border-records` / `--max-border-records 0` / `"all_border_records": true` is requested), and each entry in `regions[].boundaries[]` includes:

- `neighbor`: neighboring region index
- `changes_count`: exact total count of labeled records whose class differs between the two regions
- `changes`: up to `max_border_records` records in corpus order (`{"id", "from", "to"}`), or all `changes_count` records when `max_border_records` is `null`

Cross-edge consistency between two regions is verified across all `changes_count` differing records even when `changes` is truncated to `max_border_records`. Passing both `--max-border-records` and `--all-border-records` is rejected fail-closed.
