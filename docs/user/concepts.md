# Core Concepts

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../../assets/architecture-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="../../assets/architecture-light.svg">
    <img alt="Graphula 4-stage architecture" src="../../assets/architecture-dark.svg" width="100%">
  </picture>
</p>

## Plain-English Summary

Most rule systems (tax calculators, risk engines, web categorizers, brand-impersonation detectors) only answer one question at a time: *"What score did this single input get?"*

**Graphula** reads the structure of your rules directly and turns them into an **exact geometric map of every decision zone**:
- **Where do the cliffs and tipping points sit?** (`atlas`, `atlas2d`, `cliffs`)
- **Why did this single case get this verdict, and how close is it to flipping?** (`explain`, `rank-axes`, `flip`, `flip2d`)
- **What input choice maximizes savings or clears a non-convex cliff?** (`optimize`, `optimize2d`)
- **Which rule branch causes false alarms on labeled data, and what exact threshold, weight, or directional policy update fixes it?** (`calibrate`, `tune`, `tune2d`, `descent`, `transition`, `batch`)

Every computation uses checked `i128` rational arithmetic — zero floating-point drift, zero grid-sampling blind spots. On `main` the sums over cells in `tune2d`, the area of the optimal plateau and the area of each region, are taken in integers of any size so that they cannot overflow.

## 1. Formula Graph
A Graphula model is a typed directed acyclic graph (DAG) of pure rules over two input classes:
- **Ordered parameters** (`params`): exact rational quantities (dollars, cents, scores, days, weights, thresholds).
- **Discrete circumstances** (`circumstances`): finite categorical states (`filing_status`, `allowlist_status`, `tld_tier`, `content_availability`).

Nodes produce statically checked `Num`, `Sym` (categorical label), or `Set` (multi-label tag set) outputs and carry optional human descriptions and provenance citations.

## 2. Three-Valued Epistemic Outcomes
Every formula evaluates to one of three explicit states (aligned with formal rule engines such as `craneq-io/engine`):
- **`determined(value)`** — exact value or adapted closed-form formula.
- **`unresolved(missing)`** — a required input fact was missing (`null`, omitted with no `default`, or omitted under `--strict-missing`). Under standard mode, an omitted input that declares a `default` falls back to that value and is listed in `defaulted`.
- **`outsideScope(boundary)`** — an input falls outside the modeled legal or domain scope.

`outsideScope` takes precedence over `unresolved`, which takes precedence over `determined`.

A condition built with `and` or `or` is settled by the facts that are present. One `false` operand makes an `and` false and one `true` operand makes an `or` true, so a missing fact leaves the condition `unresolved` only where no other operand already decides it. A guard that settles a condition and cites nothing, such as a check of a circumstance, prunes the other operands: they leave no regime boundary and no citation behind. The order in which the operands are written changes neither the answer nor what is cited. The exact rule is in [spec/graphula-v1.md](../../spec/graphula-v1.md), under "Outcomes in conditions".

## 3. Discretization Modalities
Graphula treats parameter-space discretization as a pluggable modality:
- **1D & 2D Structural Exact Discretization (`atlas`, `atlas2d`):** extracts exact rational breakpoints and Sutherland-Hodgman convex-polygon half-spaces from `when`, `first_match`, `min`, `max`, `clamp`, `brackets`, and `linear_phaseout` operators with open/closed endpoint fidelity.
- **Circumstance Stratification & Multi-Period Transitions (`diff`, `transition`):** compares categorical cohorts and policy revisions via exact common refinement.
- **Adaptive Oracle Discretization (`verify`, `probe`):** differentially verifies discretized witness points or adaptively bisects external compiled verifiers over `graphula.witness/v1` (with optional `--grid` integer probing).

## 4. Formulaic Graph Adaptation, Calibration & Tuning
Inside each discrete regime cell, Graphula specializes the graph:
- Dead conditional branches and policy-overridden subgraphs are pruned (cone-of-influence pruning).
- Active affine chains collapse to `slope * x + intercept`, exposing exact local marginal rates (`slope`).
- Adjacent cells expose exact **kinks** (slope jumps), **cliffs** (value jumps), and **`label_flip` / `tag_flip`** transitions.
- Across a labeled JSONL corpus, `calibrate` attributes false positives/negatives to exact active rule branches and classifies near-miss vs. override-locked errors, while `tune` runs an exact continuous event-line sweep over any numeric threshold, feature weight, or rational direction through any number of parameters (`--direction`) to prove optimal intervals and exact `(FPR, Recall)` Pareto frontiers.
- For more than two parameters, `descent` chains exact directional line searches from seeded rational starts over a fixed direction set and certifies that no searched direction improves the objective at its final point. **Scope boundary:** each 1D line (single-axis or multi-parameter rational direction) and each 2D slice is exact, whereas a global optimum over more than two parameters is not claimed because exact hyperplane arrangements grow as $O(n^d)$ in the number of parameters $d$.
