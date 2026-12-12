# Graphula Documentation

> **Exact geometry for rule engines — zero floats, zero grid search, zero external dependencies.**

Start here to learn how Graphula turns piecewise formula graphs into exact 1D intervals, 2D convex polygons, optimal levers, counterfactual flips, and continuous tuning bounds:

| Guide | What you'll learn |
|---|---|
| 0. **[Live Interactive Demos ↗](https://graphula-io.github.io/graphula/)** | Click through 4 zero-CDN interactive SVG explorers generated directly by the CLI |
| 1. **[Case Study: Breaking a Pareto Wall](../case-study-pareto-wall.md)** | Deterministic 120/80 train/held-out walkthrough: why threshold tuning stalls with empty 5-fold consensus, and how exact weight + 2D tuning achieve 100% F1 / 0% FPR with proven box margins |
| 2. **[Core Concepts](concepts.md)** | Plain-English overview, formula graphs, 3-valued epistemic outcomes, exact discretization, calibration, and continuous tuning |
| 3. **[Quickstart](quickstart.md)** | Build offline from source, extract exact tax & CraneQ-parity regimes, jump non-convex cliffs, and export interactive SVG explorers |
| 4. **[Go SDK (Primary Binding)](../../bindings/go/README.md)** | Author `graphula/v1` graphs and drive all 21 commands from stdlib Go (`CGO_ENABLED=0`, zero dependencies) |
| 5. **[Brand-Impersonation Detection & Tuning](brand-detection.md)** | Plain-English `explain` cards, ground-truth `calibrate` blame forensics, continuous threshold & weight `tune`, and secondary Python `GraphBuilder` walkthrough |
| 6. **[Formulaic Web Categorization](web-categorization.md)** | 8-signal categorization graphs, `rank-axes` sensitivity radar, `flip2d --step` counterfactuals, `transition`, and `batch --compare` |
| 7. **[Limitations](limitations.md)** | Current fail-closed boundaries and planned capabilities |

## Specifications & engineering references

- **Central Documentation Hub:** [Documentation Hub](../README.md) ([Purpose & Threat Model](../purpose.md) · [Architecture](../architecture.md) · [Running & CLI](../running.md) · [How-To & Troubleshooting](../how-to.md) · [Diagrams](../diagrams/README.md))
- **Formula Graph IR contract:** [spec/graphula-v1.md](../../spec/graphula-v1.md)
- **External oracle witness protocol:** [spec/graphula-witness-v1.md](../../spec/graphula-witness-v1.md)
- **Engineering design:** [docs/DESIGN.md](../DESIGN.md) and subsystem specs in [docs/design/](../design/README.md)
- **Authoritative delivery ledger:** [docs/PHASES.md](../PHASES.md)
