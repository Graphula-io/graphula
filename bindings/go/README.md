# Graphula Go SDK (`bindings/go`)

Zero-dependency, `CGO_ENABLED=0` Go SDK for the Graphula exact-rational discretization engine.

- **Exact scalars at compile time:** `Scalar` only accepts `Int`, `Uint`, `Frac`, `Rat(*big.Rat)`, or validated decimal/rational strings (`Dec`). Raw `float32`/`float64` values have no constructor, keeping IEEE-754 drift out of graphs and queries.
- **Fluent `GraphBuilder` DSL:** Author complete `graphula/v1` graphs in pure Go (`NewGraph`, `Param`, `Circumstance`, `Node`, `FirstMatch`, `When`, `Brackets`, `LinearPhaseout`, `TagIf`, `SetUnion`, `SetDiff`).
- **Zero-CGo CLI transport:** `Client` invokes the standalone Rust `graphula` binary over canonical `--json` and stdin JSONL (`--input -`) with `context.Context` support across all 24 CLI subcommands (including multi-D `LocalCell` / `LocalCellStep`). Works across OS/architectures and scratch/distroless containers without a C toolchain.

## Quick start

Build the Rust CLI once:

```sh
cargo build --release -p graphula-cli
```

Author a rule graph and run exact 1D tuning in Go:

```go
package main

import (
	"context"
	"fmt"
	"log"

	graphula "github.com/graphula-io/graphula/bindings/go"
)

func main() {
	g := graphula.NewGraph("brand-rules", "Brand Lookalike Rules")
	vis := g.Param("visual_sim", graphula.WithRange(graphula.Int(0), graphula.Int(100)), graphula.WithDefault(graphula.Int(50)))
	lex := g.Param("lexical_sim", graphula.WithRange(graphula.Int(0), graphula.Int(100)), graphula.WithDefault(graphula.Int(50)))
	w := g.Param("visual_weight", graphula.WithRange(graphula.Int(0), graphula.Int(100)), graphula.WithDefault(graphula.Int(50)))
	cut := g.Param("cutoff", graphula.WithRange(graphula.Int(20), graphula.Int(90)), graphula.WithDefault(graphula.Int(65)))
	g.Circumstance("allowlist", []string{"none", "owner"}, "none")

	blend := g.Node("blend", w.Mul(vis).Add(graphula.Const(graphula.Int(100)).Sub(w).Mul(lex)).Scale(graphula.Frac(1, 100)))
	g.Node("verdict", graphula.FirstMatch([]graphula.MatchCase{
		graphula.Case("owner", graphula.CircumstanceEq("allowlist", "owner"), graphula.Sym("benign")),
		graphula.Case("alert", blend.Ge(cut), graphula.Sym("impersonation")),
	}, graphula.Sym("benign"), "verdict"))

	// Opt in to discovering local target/{release,debug}/graphula; production callers put graphula on PATH or set GRAPHULA_BIN.
	client, err := graphula.NewClient(graphula.WithWorkspaceDiscovery())
	if err != nil {
		log.Fatal(err)
	}

	rows := graphula.Records{
		{
			ID:       "r1",
			Params:   map[string]graphula.Scalar{"visual_sim": graphula.Int(90), "lexical_sim": graphula.Int(40)},
			Expected: map[string]string{"verdict": "impersonation"},
		},
		{
			ID:       "r2",
			Params:   map[string]graphula.Scalar{"visual_sim": graphula.Int(20), "lexical_sim": graphula.Int(85)},
			Expected: map[string]string{"verdict": "benign"},
		},
	}

	tuned, err := client.Tune(context.Background(), g, rows, graphula.TuneOptions{
		Param:    "visual_weight",
		Output:   "verdict",
		Positive: "impersonation",
	})
	if err != nil {
		log.Fatal(err)
	}
	fmt.Println(tuned.Best.Interval, tuned.Best.Witness, *tuned.Best.F1)
}
```

## Binary discovery & hardening

`NewClient(opts ...ClientOption)` checks, in order:

1. `WithBinary(path)`
2. `GRAPHULA_BIN` environment variable
3. Local checkout `target/release/graphula` or `target/debug/graphula` — **only when `WithWorkspaceDiscovery()` is passed** (disabled by default so untrusted working directories cannot hijack binary resolution)
4. `graphula` on `PATH`

Default client safety bounds (overrideable via `ClientOption`):

- `WithTimeout(d)` (default `DefaultTimeout = 120s`): terminates the CLI process group on deadline expiration or `ctx` cancellation.
- `WithMaxOutputBytes(n)` (default `DefaultMaxOutputBytes = 64 MiB`): caps buffered subprocess stdout/stderr (`ErrOutputLimitExceeded`).
- `WithCleanEnv(env)` / `WithEnv(env)`: replace or append child environment variables cleanly.

A timeout or cancellation returns an error that matches `errors.Is(err, context.DeadlineExceeded)` (or `context.Canceled`). On Unix the CLI runs in its own process group, so any child processes it starts are killed too.

## Oracle commands and missing inputs

**Breaking change:** `Verify` and `Probe` pass `Oracle` to the CLI, which runs it through `sh -c`. Both now fail closed unless the caller sets `AllowShellOracle: true` in `VerifyOptions` or `ProbeOptions`. Set it only for an oracle command you control; never build `Oracle` from untrusted input.

```go
rep, err := client.Verify(ctx, graph, graphula.VerifyOptions{
	Oracle:           "python3 -I my_oracle.py",
	AllowShellOracle: true,
})
```

`StrictMissing: true`, on every option struct that takes circumstances or parameters, passes `--strict-missing`: an input the caller leaves unset is treated as missing, so outputs that depend on it are `unresolved` instead of being computed from the graph's declared default. Without it the CLI fills declared defaults as before, and the report lists the inputs it filled in `Defaulted` (`DefaultedRecords` counts them in a `BatchReport`).

## Exact scalars

`ParseScalar`, `Scalar.Validate()` and `Scalar.ParseRat()` reject strings longer than 1024 characters, to bound `big.Int` work on caller input. Wide `tune2d` fractions in a report can be longer than that, so read them as strings rather than passing them back through `ParseRat()`.

## Testing

```sh
cargo build -p graphula-cli
cd bindings/go && CGO_ENABLED=0 GRAPHULA_BIN=../../target/debug/graphula go test -v ./...
```
