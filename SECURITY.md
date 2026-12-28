# Security Policy

## Scope

Graphula is a deterministic, zero-dependency formula-graph discretization engine, CLI, Go SDK (`bindings/go`), and C/WASM/Python FFI library. Security-relevant bugs include:

- Parser panics, unbounded recursion, or memory exhaustion on untrusted `graphula/v1` JSON or JSONL inputs.
- Arithmetic overflow, silent wrapping, or soundness errors in exact `i128` rational discretization that produce wrong cliff, regime, or tuning calculations.
- Memory-safety bugs across the C ABI (`crates/graphula-ffi`) or `wasm32` linear-memory boundary.
- Path traversal or unsafe file writes in CLI commands (such as `--out` / `--html`).
- Script injection in exported HTML (`export-html`, `tune --html`, `tune2d --html`) from untrusted graph or JSONL strings such as node ids, branch ids, `citations`, or record ids.

`graphula verify` and `graphula probe` run their `--oracle <cmd>` argument through `sh -c` by design; treat an `--oracle` value like any shell command and never take one from an untrusted source. That execution is not a vulnerability in itself.

## Supported versions

Graphula `v0.3.0` (milestones `M0`–`M9`, `M10.1`/`M10.3`, `M11`, and `M12`, plus the Go SDK) and `main` are actively maintained (superseding `v0.2.0` and `v0.1.0`). Security fixes land on `main` and ship in the next tagged release.

## Reporting a vulnerability

Do **not** open a public issue for a suspected security vulnerability. Report privately via [GitHub Private Vulnerability Reporting](https://github.com/Graphula-io/graphula/security/advisories/new) to `@VeronAImars`. Include a minimal synthetic reproducer (never real financial, personal, or taxpayer data) and the exact command and commit SHA that triggered it.
