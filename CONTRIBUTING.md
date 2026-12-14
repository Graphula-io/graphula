# Contributing to Graphula

Thank you for contributing to Graphula. By participating, you agree to abide by the [Code of Conduct](CODE_OF_CONDUCT.md).

## Building and checking locally

Graphula follows a strict stack hierarchy: a **zero-external-dependency** Rust workspace (`crates/graphula-ir`, `crates/graphula-core`, `crates/graphula-cli`), a first-class stdlib **Go SDK** (`bindings/go/`, `CGO_ENABLED=0`), a C/WASM ABI (`crates/graphula-ffi`), and an optional secondary Python wrapper (`bindings/python/graphula.py`). Every change must pass the single local commit gate before opening a pull request:

```sh
sh hack/ci.sh
```

`hack/ci.sh` runs:
1. Workflow hygiene check (`.github/workflows/ci.yml` must delegate directly to `sh hack/ci.sh`)
2. `cargo fmt --all -- --check` (Rust formatting) and `cargo clippy --workspace --all-targets -- -D warnings` (Rust lints)
3. `cargo test --workspace` (unit and integration tests across all Rust crates) plus a `wasm32-unknown-unknown` compile check on `graphula-ffi` when that target is installed
4. Go SDK checks (`gofmt`, `CGO_ENABLED=0 go vet ./...`, and `CGO_ENABLED=0 go test -count=1 ./...` in `bindings/go/`)
5. Acceptance manifest validation (`hack/acceptance/phases.json` paths, ledger cross-check against `docs/PHASES.md`, and completed milestone gates `m0.sh`–`m11.sh`)
6. DCO sign-off verification (`Signed-off-by:` present on every commit)

GitHub Actions (`.github/workflows/ci.yml`) runs this exact script on `ubuntu-latest` and `macos-latest` with Rust (`rustfmt`, `clippy`, `wasm32-unknown-unknown`) and Go installed.

The M6 gate (`hack/acceptance/m6.sh`) runs the differential harness against the sources of the tag `v0.1.0`, so your clone needs that tag. A fork made from the default branch alone does not have it; fetch tags from the upstream repository.

## Developer Certificate of Origin (DCO)

Every commit must carry a `Signed-off-by:` trailer certifying the [DCO](DCO). Add it with:

```sh
git commit -s -m "type(scope): imperative lowercase summary"
```

## Commit messages

Graphula uses [Conventional Commits](https://www.conventionalcommits.org/) with a closed type set (`feat`, `fix`, `docs`, `test`, `refactor`, `perf`, `build`, `ci`, `chore`, `revert`):

- Format: `<type>(<scope>): <imperative lowercase summary>` (max 72 chars, no trailing period).
- `scope` is the directory or crate changed (`graphula-ir`, `graphula-core`, `graphula-cli`, `graphula-ffi`, `go`, `python`, `spec`, `fixtures`, `docs`, `assets`, `hack`). Omit scope for repo-wide changes.
- One concern per commit.

## Pull requests

1. Branch off `main` and sign off every commit (`git commit -s`).
2. Run `sh hack/ci.sh` locally and record the observed output.
3. Use a Conventional Commit PR title (becomes the squash-merge subject) and fill every section of [.github/PULL_REQUEST_TEMPLATE.md](.github/PULL_REQUEST_TEMPLATE.md) (`Summary`, `Gate`, `Merge preconditions`, `Review`, `Ledger`, `Checklist`).
4. Keep all examples and fixtures strictly synthetic — never include real personal, financial, or taxpayer records.
