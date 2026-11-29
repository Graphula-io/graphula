# Security Policy

## Scope

Graphula is a deterministic formula-graph discretization library and CLI. Security-relevant bugs include:

- Parser panics, unbounded recursion, or memory exhaustion on untrusted `graphula/v1` JSON inputs.
- Arithmetic overflow, silent wrapping, or soundness errors in exact rational discretization that produce wrong cliff/regime calculations.
- Path traversal or unsafe file writes in CLI commands.

## Supported versions

Graphula is pre-release (`M0` on `main`). Fixes land directly on `main`.

## Reporting a vulnerability

Do **not** open a public issue for a suspected security vulnerability. Report privately to `@veronaimars` via GitHub Private Vulnerability Reporting once the repository is published. Include a minimal synthetic reproducer (never real financial or taxpayer data) and the command/revision that triggered it.
