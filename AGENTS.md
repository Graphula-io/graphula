# Agent Routing — Graphula

This repository is governed by the following authorities. Read them before changing code or documentation:

- **Overall architecture and constraints:** [docs/DESIGN.md](docs/DESIGN.md)
- **Delivery ledger (authoritative milestone status):** [docs/PHASES.md](docs/PHASES.md)
- **Baseline parity record:** [docs/setup-review.md](docs/setup-review.md)
- **Language-neutral IR contract:** [spec/graphula-v1.md](spec/graphula-v1.md)
- **Local commit gate (proof of record):** `sh hack/ci.sh`
- **Acceptance manifest:** [hack/acceptance/phases.json](hack/acceptance/phases.json)

## Rules

1. Keep `crates/graphula-ir`, `crates/graphula-core`, and `crates/graphula-cli` domain-agnostic; domain packs belong under `fixtures/` (or future pack crates), never hardcoded into core discretization passes.
2. Preserve exact arithmetic (`Rational` over `i128`) in all discretization and adaptation passes; never introduce IEEE-754 floating-point comparisons on thresholds.
3. Run `sh hack/ci.sh` before claiming green. Keep `.github/workflows/ci.yml` strictly delegating to `sh hack/ci.sh` (single gate of record).
4. Use Conventional Commits with `git commit -s` (DCO). Never add co-author or attribution trailers.
5. Keep all examples and fixtures strictly synthetic; no real names, emails, taxpayer data, or private workspace paths. Published reference figures are not personal records, and the scenarios evaluated against them stay synthetic.
6. Follow the repository language and binding hierarchy: **Rust core & CLI** (`crates/graphula-{ir,core,cli}`) -> **Go primary SDK** (`bindings/go/`, stdlib-only, `CGO_ENABLED=0`) -> **C/WASM ABI** (`crates/graphula-ffi`) -> **Python secondary binding** (`bindings/python/`). Lead new SDK features and user examples with Rust CLI and Go.
