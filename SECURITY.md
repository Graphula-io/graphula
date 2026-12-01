# Security Policy

## Scope

Graphula is a deterministic, zero-dependency formula-graph discretization engine, CLI, and C/WASM/Python FFI library. Security-relevant bugs include:

- Parser panics, unbounded recursion, or memory exhaustion on untrusted `graphula/v1` JSON or JSONL inputs.
- Arithmetic overflow, silent wrapping, or soundness errors in exact `i128` rational discretization that produce wrong cliff, regime, or tuning calculations.
- Memory-safety bugs across the C ABI (`crates/graphula-ffi`) or `wasm32` linear-memory boundary.
- Path traversal or unsafe file writes in CLI commands (such as `--out` / `--html`).

## Supported versions

Graphula is pre-release (`M0`–`M4` on `main`, no tagged release yet). Security fixes land directly on `main`.

## Reporting a vulnerability

Do **not** open a public issue for a suspected security vulnerability. Report privately via [GitHub Private Vulnerability Reporting](https://github.com/VeronAImars/graphula/security/advisories/new) to `@VeronAImars`. Include a minimal synthetic reproducer (never real financial, personal, or taxpayer data) and the exact command and commit SHA that triggered it.
