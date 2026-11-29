# Contributing to Graphula

Thank you for contributing to Graphula. By participating, you agree to abide by the [Code of Conduct](CODE_OF_CONDUCT.md).

## Building and checking locally

Graphula uses a zero-external-dependency Rust workspace (`crates/graphula-ir`, `crates/graphula-core`, `crates/graphula-cli`). Every change must pass the single local commit gate before opening a pull request:

```sh
sh hack/ci.sh
```

`hack/ci.sh` runs:
1. `cargo fmt --check` (formatting)
2. `cargo test --workspace` (unit and integration tests across all crates)
3. Acceptance manifest validation (`hack/acceptance/phases.json` paths, ledger cross-check against `docs/PHASES.md`, and completed milestone gates such as `hack/acceptance/m0.sh`)
4. DCO sign-off verification (`Signed-off-by:` present on every commit)
5. Public-hygiene and synthetic-fixture checks

No hosted GitHub Actions workflows are configured; `hack/ci.sh` is the proof of record.

## Developer Certificate of Origin (DCO)

Every commit must carry a `Signed-off-by:` trailer certifying the [DCO](DCO). Add it with:

```sh
git commit -s -m "type(scope): imperative lowercase summary"
```

## Commit messages

Graphula uses [Conventional Commits](https://www.conventionalcommits.org/) with a closed type set (`feat`, `fix`, `docs`, `test`, `refactor`, `perf`, `build`, `ci`, `chore`, `revert`):

- Format: `<type>(<scope>): <imperative lowercase summary>` (max 72 chars, no trailing period).
- `scope` is the directory or crate changed (`graphula-ir`, `graphula-core`, `graphula-cli`, `spec`, `fixtures`, `docs`, `hack`). Omit scope for repo-wide changes.
- One concern per commit.

## Pull requests

1. Branch off `main` and sign off every commit (`git commit -s`).
2. Run `sh hack/ci.sh` locally and record the observed output.
3. Use a Conventional Commit PR title (becomes the squash-merge subject) and fill every section of `.github/PULL_REQUEST_TEMPLATE.md` (`Summary`, `Gate`, `Merge preconditions`, `Review`, `Ledger`, `Checklist`).
4. Never include real personal, financial, or taxpayer records in examples or fixtures.
