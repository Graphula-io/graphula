# Governance

> **Status: bootstrapping.** Graphula is in early development with a single founding maintainer. This document describes the intended maintainer-council model as the project grows. [MAINTAINERS.md](MAINTAINERS.md) records the current maintainer set.

## Roles

- **Contributor** — anyone who submits a pull request, issue, specification review, or domain fixture. Contributions require a [DCO](DCO) sign-off.
- **Reviewer** — a contributor with a track record in a subsystem (`spec`, `graphula-ir`, `graphula-core`, `graphula-cli`, `graphula-ffi`, `bindings/python`, or a domain fixture pack) who provides advisory technical review.
- **Maintainer** — holds merge and release authority, listed in [MAINTAINERS.md](MAINTAINERS.md).

## Decision making

- **Routine changes** proceed by lazy consensus: one maintainer approval, a passing local gate (`hack/ci.sh`), and no unresolved objections.
- **Substantial or architectural changes** (IR schema changes, discretization semantics, new modalities) require a design update in `docs/DESIGN.md` or a subsystem document in `docs/design/` reviewed before implementation merges.
- **Disagreements** are resolved through documented technical discussion; if consensus cannot be reached, a simple majority of maintainers decides.

## Changes to governance

Adding or removing a maintainer, or amending this document, requires a two-thirds supermajority of current maintainers.

## Code of Conduct

All participation is governed by [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
