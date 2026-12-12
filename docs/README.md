# Graphula Documentation Hub

> **Exact geometry for rule engines — zero floats, zero grid search, zero external dependencies.**

Welcome to the central Graphula documentation hub. Use the tables below to navigate system architecture, threat models, CLI & SDK usage, visual diagrams, and engineering specifications.

## Core Reference Suite

| Document | Scope | Audience |
|---|---|---|
| **[Purpose & Threat Model](purpose.md)** | Why Graphula exists, exact rational & epistemic guarantees, and security trust boundaries | Architects, security reviewers, evaluators |
| **[System Architecture](architecture.md)** | Crate topology, 1D/2D discretization pipeline, M7 arrangement dual graph, M8 margin/validation, M9 line search/descent, Mermaid diagrams | Contributors, systems engineers |
| **[Running & CLI Reference](running.md)** | Prerequisites, offline builds, all 22 CLI subcommands, environment variables, exit codes | Operators, CI engineers, SDK users |
| **[How-To Guides & Troubleshooting](how-to.md)** | 7 end-to-end recipes using synthetic fixtures, Go SDK usage, debugging & troubleshooting matrix | Application engineers, policy analysts |
| **[Visual Diagram Catalog](diagrams/README.md)** | Multi-format architecture diagrams in ASCII text, Mermaid (`.mmd`), and native draw.io (`.drawio`) | All readers |

## User Walkthroughs & Case Studies

| Guide | Focus |
|---|---|
| **[User Guide Index](user/README.md)** | Guided onboarding path across the synthetic domain packs |
| **[Case Study: Breaking a Pareto Wall](case-study-pareto-wall.md)** | Deterministic 120/80 train/held-out walkthrough: why threshold tuning stalls with empty 5-fold consensus, and how exact weight + 2D tuning achieve 100% F1 / 0% FPR with proven box margins |
| **[Core Concepts](user/concepts.md)** | Formula graphs, three-valued `Outcome` semantics, exact discretization, and tuning |
| **[Quickstart](user/quickstart.md)** | Tax & CraneQ-parity regimes, non-convex cliff optimization, and interactive HTML export |
| **[Brand-Impersonation Detection & Tuning](user/brand-detection.md)** | Decision cards (`explain`), blame forensics (`calibrate`), 1D/2D tuning, and Python SDK example |
| **[Formulaic Web Categorization](user/web-categorization.md)** | 8-signal rules, `rank-axes`, `flip2d --step`, `transition`, and `batch --compare` |
| **[Limitations](user/limitations.md)** | Current fail-closed boundaries and planned capabilities |

## Language Bindings & Contracts

| Component | Authority |
|---|---|
| **Go SDK (Primary Binding)** | [`bindings/go/README.md`](../bindings/go/README.md) — zero-dependency, `CGO_ENABLED=0` `GraphBuilder` DSL & hardened CLI client |
| **C / WebAssembly ABI** | [`crates/graphula-ffi/include/graphula.h`](../crates/graphula-ffi/include/graphula.h) — 16 JSON endpoints + version/memory helpers |
| **Python Binding (Secondary)** | [`bindings/python/graphula.py`](../bindings/python/graphula.py) — stdlib `ctypes` wrapper & float-rejecting `GraphBuilder` |
| **Formula Graph IR Contract** | [`spec/graphula-v1.md`](../spec/graphula-v1.md) — canonical `graphula/v1` schema, operators, and outcome rules |
| **Oracle Witness Protocol** | [`spec/graphula-witness-v1.md`](../spec/graphula-witness-v1.md) — decoupled JSONL witness contract (`verify`, `probe`) |

## Engineering Design & Release Records

- **[Engineering Design (`DESIGN.md`)](DESIGN.md)** — core constraints (`C1`–`C4`), review findings (`R4`–`R13`), and subsystem links in [`docs/design/`](design/README.md)
- **[Authoritative Delivery Ledger (`PHASES.md`)](PHASES.md)** — machine-verified milestone ledger (`M0`–`M9` complete) checked by [`hack/ci.sh`](../hack/ci.sh)
- **[Baseline Setup Review](setup-review.md)** — toolchain and parity baseline
- **[Changelog](../CHANGELOG.md)** · **[Roadmap](../ROADMAP.md)** · **[Security Policy](../SECURITY.md)** · **[Contributing](../CONTRIBUTING.md)**
