# Core Concepts

## 1. Formula Graph
A Graphula model is a typed directed acyclic graph (DAG) of pure rules over two input classes:
- **Ordered parameters** (`params`): exact rational quantities (dollars, cents, units, rates).
- **Discrete circumstances** (`circumstances`): finite categorical states (`filing_status`, `basis_mode`, `tier`, `region`).

Every node defines an expression and optional provenance citations.

## 2. Three-Valued Epistemic Outcomes
Every formula evaluates to one of three explicit states (matching formal rule engines such as `craneq-io/engine`):
- **`determined(value)`** — exact value or adapted closed-form formula.
- **`unresolved(missing)`** — a required input fact was omitted (`null` / absent).
- **`outsideScope(boundary)`** — an input falls outside the modeled legal or domain scope.

`outsideScope` takes precedence over `unresolved`, which takes precedence over `determined`.

## 3. Discretization Modalities
Graphula treats parameter-space discretization as a pluggable modality:
- **Structural exact discretization (M0):** extracts exact rational breakpoints from every `when`, `min`, `max`, `clamp`, `brackets`, and `linear_phaseout` operator, producing an exact interval partition with open/closed endpoint fidelity and zero grid-sampling blind spots.
- **Circumstance stratification (M0):** partitions categorical state combinations and connects them through scenario transitions (`diff`).
- **Adaptive oracle discretization (planned M1):** probes external compiled verifiers (e.g., Lean rule engines) to discover and verify regime boundaries automatically.

## 4. Formulaic Graph Adaptation
Inside each discrete regime cell, Graphula specializes the graph:
- Dead conditional branches are pruned.
- Active affine chains collapse to `slope * x + intercept`, directly exposing the exact local marginal rate (`slope`).
- Active branch tags and rule citations are preserved as the cell's provenance record.
- Adjacent cells are inspected at their shared boundary for **kinks** (marginal slope jump) and **cliffs** (discontinuous value jump).
