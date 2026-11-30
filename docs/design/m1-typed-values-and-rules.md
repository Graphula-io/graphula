# M1.0 Subsystem Design — Typed Values (`Num`, `Sym`, `Set`) and Derived Rule Operators

> Governs M1.0 (`graphula-ir`, `graphula-core`, `graphula-cli`). Linked from [docs/DESIGN.md](../DESIGN.md) §5.
> Status: active implementation spec, 2026-11-29.

## 1. Motivation

M0 represents every node as a rational numeric expression (`Outcome<Affine>`). Real rule graphs across both taxes/finance and formulaic categorization require three first-class value types flowing through the same DAG and discretization engine:

1. **`Num`** — exact rational scalars (`total_tax`, `net_cash`, `composite_risk`).
2. **`Sym`** — discrete symbolic verdicts/tiers (`roth_eligibility_tier`, `verdict`, `action`).
3. **`Set`** — multi-label derived tag sets (`required_forms`, `derived_tags`).

Supporting all three natively avoids integer-encoding hacks, lets downstream rules predicate directly on upstream derived verdicts (`sym_eq`, `sym_in`) and derived tags (`has_tag`), and enables exact categorical decision-boundary reporting (`LabelFlip`) alongside numeric `Cliff` and `Kink` boundaries.

## 2. Static Type Discipline (`graphula-ir`)

Every `Expr` has a statically inferable `ValueType` (`Num`, `Sym`, `Set`, or `Any` for polymorphic `unresolved`/`outside_scope` literals):

- `const`, `param`, `add`, `sub`, `scale`, `mul`, `min`, `max`, `clamp`, `brackets`, `linear_phaseout` → `Num`.
- `sym` → `Sym`.
- `tags`, `tag_if`, `set_union`, `set_diff` → `Set`.
- `when` and `first_match` → unified branch type (`Num`, `Sym`, or `Set`), rejecting mixed-type branches at validation time.
- `ref(node_id)` → inferred type of the referenced topologically earlier node.

Validation rejects type mismatches (e.g., adding a `Sym` to a `Num`, or passing a `Num` to `has_tag`) with an explicit `IrError::Validation` error before execution.

## 3. Priority Rule Chains (`first_match`) & Cone-of-Influence Pruning

```json
{
  "op": "first_match",
  "label": "verdict_policy",
  "cases": [
    { "name": "blocklist_override", "cond": { "op": "circumstance_eq", "name": "override_policy", "value": "blocklist" }, "then": { "op": "sym", "value": "block" } },
    { "name": "high_risk", "cond": { "op": "cmp", "cmp": ">=", "lhs": { "op": "ref", "node": "composite_risk" }, "rhs": { "op": "const", "value": "75" } }, "then": { "op": "sym", "value": "block" } }
  ],
  "default": { "op": "sym", "value": "allow" }
}
```

- Semantics: desugars to a short-circuiting ordered cascade where case `i` fires only if cases `0..i` were `false` and case `i` is `true`.
- **Cone-of-influence pruning:** If case `0` evaluates to `Determined(true)` across the entire active domain (e.g., an explicit `blocklist` circumstance override), cases `1..n` and `default` are **never evaluated**, preventing irrelevant downstream conditions from splitting the active regime or leaking inactive branch tags into provenance.

## 4. Discretization & Boundary Semantics

`Pwa<T>` is already generic over `T: Clone + Eq`, so `PwaSym = Pwa<CellVal<String>>` and `PwaSet = Pwa<CellVal<BTreeSet<String>>>` share identical interval refinement and coalescing invariants with `PwaNum`.

At a regime boundary `at`:
- `label_flips`: records `(left_sym, right_sym)` for every `Sym` output whose determined symbol changes.
- `tag_flips`: records `(added_tags, removed_tags)` for every `Set` output whose determined tag set changes.
- Boundary kind priority: `StatusChange` > `Cliff` > `LabelFlip` > `Kink` > `RuleChange`.
