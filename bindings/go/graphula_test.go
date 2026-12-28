package graphula_test

import (
	"context"
	"encoding/json"
	"errors"
	"math/big"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"

	graphula "github.com/graphula-io/graphula/bindings/go"
)

func repoRoot(t *testing.T) string {
	t.Helper()
	wd, err := os.Getwd()
	if err != nil {
		t.Fatalf("getwd: %v", err)
	}
	root := filepath.Clean(filepath.Join(wd, "..", ".."))
	if _, err := os.Stat(filepath.Join(root, "fixtures", "us-tax-2024.json")); err != nil {
		t.Fatalf("could not find repo root from %s: %v", wd, err)
	}
	return root
}

func testClient(t *testing.T) *graphula.Client {
	t.Helper()
	c, err := graphula.NewClient(graphula.WithWorkspaceDiscovery())
	if err != nil {
		t.Fatalf("NewClient() failed (build graphula-cli first with cargo build -p graphula-cli): %v", err)
	}
	return c
}

func TestScalarValidation(t *testing.T) {
	valid := []struct {
		sc   graphula.Scalar
		want string
	}{
		{graphula.Int(0), "0"},
		{graphula.Int(-42), "-42"},
		{graphula.Uint(100000), "100000"},
		{graphula.Frac(3, 4), "3/4"},
		{graphula.Frac(-6, 4), "-3/2"},
		{graphula.Rat(big.NewRat(5, 8)), "5/8"},
		{graphula.Dec("0.25"), "1/4"},
		{graphula.Dec("-12.50"), "-25/2"},
		// Leading zeros and signed denominators must parse in strict base-10,
		// matching Rust Rational::parse_exact (never octal).
		{graphula.Dec("010"), "10"},
		{graphula.Dec("010/3"), "10/3"},
		{graphula.Dec("1/010"), "1/10"},
		{graphula.Dec("08/3"), "8/3"},
		{graphula.Dec("1/-2"), "-1/2"},
		{graphula.Dec("1/+2"), "1/2"},
		{graphula.Dec("010.50"), "21/2"},
		{graphula.Dec("-00.25"), "-1/4"},
	}
	for _, tc := range valid {
		if err := tc.sc.Validate(); err != nil {
			t.Errorf("Validate(%q) unexpected error: %v", tc.sc, err)
		}
		rat, err := tc.sc.ParseRat()
		if err != nil {
			t.Errorf("ParseRat(%q) unexpected error: %v", tc.sc, err)
			continue
		}
		if got := rat.RatString(); got != tc.want {
			t.Errorf("ParseRat(%q) = %s, want %s", tc.sc, got, tc.want)
		}
	}

	parsed, err := graphula.ParseScalar(" 7/3 ")
	if err != nil || parsed != "7/3" {
		t.Fatalf("ParseScalar(\" 7/3 \") = (%q, %v), want (\"7/3\", nil)", parsed, err)
	}

	invalid := []graphula.Scalar{
		"",
		"   ",
		graphula.Frac(1, 0),
		graphula.Rat(nil),
		graphula.Dec("1e5"),
		graphula.Dec("1E-3"),
		graphula.Dec("NaN"),
		graphula.Dec("Inf"),
		graphula.Dec("1/2/3"),
		graphula.Dec("1.2.3"),
		graphula.Dec("abc"),
		graphula.Missing,
		graphula.Dec("0." + strings.Repeat("1", 1100)),
	}
	for _, sc := range invalid {
		if err := sc.Validate(); !errors.Is(err, graphula.ErrInvalidScalar) {
			t.Errorf("Validate(%q) = %v, want ErrInvalidScalar", sc, err)
		}
	}
}

func TestGraphBuilderAllOpsValidateAndEval(t *testing.T) {
	ctx := context.Background()
	client := testClient(t)

	g := graphula.NewGraph("go-all-ops", "Go SDK Full IR Coverage").
		Description("Synthetic graph exercising every graphula/v1 expression and condition op").
		Domain("testing")

	x := g.Param("x",
		graphula.WithUnit("points"),
		graphula.WithRange(graphula.Int(0), graphula.Int(100)),
		graphula.WithDefault(graphula.Int(40)),
	)
	y := g.Param("y",
		graphula.WithRange(graphula.Int(0), graphula.Int(100)),
		graphula.WithDefault(graphula.Int(10)),
	)
	opt := g.Param("opt", graphula.WithMin(graphula.Int(0)), graphula.WithMax(graphula.Int(50)))
	g.Circumstance("mode", []string{"standard", "strict", "exempt"}, "standard")

	arith := g.Node("arith",
		graphula.Max(
			graphula.Min(
				x.Add(y).Sub(graphula.Const(graphula.Int(5))).Scale(graphula.Frac(1, 2)),
				graphula.Const(graphula.Int(100)),
			),
			graphula.Const(graphula.Int(0)),
		).Clamp(graphula.Int(0), graphula.Int(80)),
		graphula.WithNodeDescription("clamped linear expression"),
		graphula.WithCitations("GO-TEST-1"),
	)
	scaledProd := g.Node("prod", graphula.Const(graphula.Int(2)).Mul(y))
	prog := g.Node("prog", graphula.Brackets(x, []graphula.BracketTier{
		graphula.Tier(graphula.Int(20), graphula.Dec("0.10"), "t1"),
		graphula.TopTier(graphula.Dec("0.25"), "t2"),
	}, "prog_brackets"))
	phased := g.Node("phased", graphula.LinearPhaseout(
		graphula.Const(graphula.Int(100)),
		x,
		graphula.Int(20),
		graphula.Int(60),
		"phaseout",
	))
	tags := g.Node("flags", graphula.SetDiff(
		graphula.SetUnion(
			graphula.Tags("base", "drop_me"),
			graphula.TagIf(
				graphula.And(
					arith.Ge(graphula.Const(graphula.Int(20))),
					y.Gt(graphula.Const(graphula.Int(0))),
					y.Le(graphula.Const(graphula.Int(10))),
				),
				"high",
				"tag_high",
			),
		),
		graphula.Tags("drop_me"),
	))
	label := g.Node("label", graphula.FirstMatch([]graphula.MatchCase{
		graphula.Case("exempt", graphula.CircumstanceEq("mode", "exempt"), graphula.Sym("skip")),
		graphula.Case("strict_or_eq",
			graphula.Or(
				graphula.CircumstanceIn("mode", "strict"),
				scaledProd.Eq(graphula.Const(graphula.Int(999))),
			),
			graphula.Sym("strict_hit"),
		),
		graphula.Case("high_tag", tags.HasTag("high").And(x.Lt(graphula.Const(graphula.Int(10))).Not()), graphula.Sym("elevated")),
	}, graphula.Sym("normal"), "label_rule"))
	epistemic := g.Node("epistemic", graphula.When(
		graphula.ParamMissing("opt"),
		graphula.Unresolved("opt"),
		graphula.When(
			label.SymEq("skip").Or(label.SymIn("strict_hit")),
			graphula.OutsideScope("special_mode"),
			opt.Add(graphula.Const(graphula.Int(1))),
			"scope_gate",
		),
		"opt_gate",
	))
	_ = prog
	_ = phased
	_ = epistemic

	built, err := g.Build()
	if err != nil {
		t.Fatalf("Build() failed: %v", err)
	}
	val, err := client.Validate(ctx, built)
	if err != nil {
		t.Fatalf("Validate() failed: %v", err)
	}
	if !val.Valid || val.ID != "go-all-ops" || val.Params != 3 || val.Circumstances != 1 || val.Nodes != 7 {
		t.Fatalf("unexpected ValidateReport: %+v", val)
	}

	// Evaluate default state with missing opt -> epistemic=unresolved(opt)
	ev, err := client.Eval(ctx, built, graphula.EvalOptions{
		Params:  map[string]graphula.Scalar{"opt": graphula.Missing},
		Outputs: []string{"arith", "prog", "phased", "flags", "label", "epistemic"},
	})
	if err != nil {
		t.Fatalf("Eval() failed: %v", err)
	}
	// arith = (40 + 10 - 5) / 2 = 45/2
	arithRat, err := ev.Outputs["arith"].ParseRat()
	if err != nil || arithRat.RatString() != "45/2" {
		t.Fatalf("arith = %+v (err=%v), want 45/2", ev.Outputs["arith"], err)
	}
	// prog = 20*0.10 + 20*0.25 = 2 + 5 = 7
	progRat, err := ev.Outputs["prog"].ParseRat()
	if err != nil || progRat.RatString() != "7" {
		t.Fatalf("prog = %+v (err=%v), want 7", ev.Outputs["prog"], err)
	}
	// phased at x=40 in [20,60] = 50
	phasedRat, err := ev.Outputs["phased"].ParseRat()
	if err != nil || phasedRat.RatString() != "50" {
		t.Fatalf("phased = %+v (err=%v), want 50", ev.Outputs["phased"], err)
	}
	if len(ev.Outputs["flags"].Tags) != 2 || ev.Outputs["flags"].Tags[0] != "base" || ev.Outputs["flags"].Tags[1] != "high" {
		t.Fatalf("flags = %+v, want [base high]", ev.Outputs["flags"])
	}
	if ev.Outputs["label"].Sym != "elevated" {
		t.Fatalf("label = %+v, want elevated", ev.Outputs["label"])
	}
	if ev.Outputs["epistemic"].Status != "unresolved" || ev.Outputs["epistemic"].Missing != "opt" {
		t.Fatalf("epistemic = %+v, want unresolved(opt)", ev.Outputs["epistemic"])
	}

	// Evaluate exempt mode with opt=5 -> epistemic=outsideScope(special_mode)
	ev2, err := client.Eval(ctx, built, graphula.EvalOptions{
		Circumstances: map[string]string{"mode": "exempt"},
		Params:        map[string]graphula.Scalar{"opt": graphula.Int(5)},
		Outputs:       []string{"label", "epistemic"},
	})
	if err != nil {
		t.Fatalf("Eval(exempt) failed: %v", err)
	}
	if ev2.Outputs["label"].Sym != "skip" || ev2.Outputs["epistemic"].Status != "outsideScope" || ev2.Outputs["epistemic"].Boundary != "special_mode" {
		t.Fatalf("unexpected exempt eval: %+v", ev2.Outputs)
	}
}

func TestGraphBuilderFailClosedErrors(t *testing.T) {
	cases := []struct {
		name string
		fn   func() (*graphula.Graph, error)
	}{
		{"empty id", func() (*graphula.Graph, error) {
			g := graphula.NewGraph("", "Title")
			g.Node("y", graphula.Const(graphula.Int(1)))
			return g.Build()
		}},
		{"empty nodes", func() (*graphula.Graph, error) {
			return graphula.NewGraph("id", "Title").Build()
		}},
		{"zero denominator", func() (*graphula.Graph, error) {
			g := graphula.NewGraph("id", "Title")
			g.Node("y", graphula.Const(graphula.Frac(1, 0)))
			return g.Build()
		}},
		{"const missing", func() (*graphula.Graph, error) {
			g := graphula.NewGraph("id", "Title")
			g.Node("y", graphula.Const(graphula.Missing))
			return g.Build()
		}},
		{"clamp min > max", func() (*graphula.Graph, error) {
			g := graphula.NewGraph("id", "Title")
			x := g.Param("x", graphula.WithRange(graphula.Int(0), graphula.Int(10)))
			g.Node("y", x.Clamp(graphula.Int(10), graphula.Int(5)))
			return g.Build()
		}},
		{"clamp leading-zero base-10 min > max", func() (*graphula.Graph, error) {
			// 010/3 is 10/3 (> 3), never octal 8/3 (< 3)
			g := graphula.NewGraph("id", "Title")
			x := g.Param("x", graphula.WithRange(graphula.Int(0), graphula.Int(10)))
			g.Node("y", x.Clamp(graphula.Dec("010/3"), graphula.Int(3)))
			return g.Build()
		}},
		{"nil GraphBuilder", func() (*graphula.Graph, error) {
			var g *graphula.GraphBuilder
			return g.Build()
		}},
		{"Tier extra label", func() (*graphula.Graph, error) {
			g := graphula.NewGraph("id", "Title")
			x := g.Param("x")
			g.Node("y", graphula.Brackets(x, []graphula.BracketTier{
				graphula.Tier(graphula.Int(10), graphula.Dec("0.1"), "a", "b"),
			}))
			return g.Build()
		}},
		{"phaseout start >= end", func() (*graphula.Graph, error) {
			g := graphula.NewGraph("id", "Title")
			x := g.Param("x")
			g.Node("y", graphula.LinearPhaseout(graphula.Const(graphula.Int(10)), x, graphula.Int(50), graphula.Int(50)))
			return g.Build()
		}},
		{"empty And", func() (*graphula.Graph, error) {
			g := graphula.NewGraph("id", "Title")
			g.Node("y", graphula.When(graphula.And(), graphula.Const(graphula.Int(1)), graphula.Const(graphula.Int(0))))
			return g.Build()
		}},
		{"empty FirstMatch", func() (*graphula.Graph, error) {
			g := graphula.NewGraph("id", "Title")
			g.Node("y", graphula.FirstMatch(nil, graphula.Sym("a")))
			return g.Build()
		}},
		{"zero value Expr", func() (*graphula.Graph, error) {
			g := graphula.NewGraph("id", "Title")
			g.Node("y", graphula.Expr{})
			return g.Build()
		}},
		{"extra circumstance default", func() (*graphula.Graph, error) {
			g := graphula.NewGraph("id", "Title")
			g.Circumstance("m", []string{"a", "b"}, "a", "b")
			g.Node("y", graphula.Const(graphula.Int(1)))
			return g.Build()
		}},
	}
	for _, tc := range cases {
		if _, err := tc.fn(); err == nil {
			t.Errorf("%s: expected error, got nil", tc.name)
		}
	}
}

func TestClientEndToEndAllCommands(t *testing.T) {
	ctx := context.Background()
	client := testClient(t)
	root := repoRoot(t)

	tax2024 := graphula.GraphFile(filepath.Join(root, "fixtures", "us-tax-2024.json"))
	tax2025 := graphula.GraphFile(filepath.Join(root, "fixtures", "us-tax-2025.json"))
	derived := graphula.GraphFile(filepath.Join(root, "fixtures", "derived-categorization.json"))
	webV1 := graphula.GraphFile(filepath.Join(root, "fixtures", "web-categorization.json"))
	webV2 := graphula.GraphFile(filepath.Join(root, "fixtures", "web-categorization-v2.json"))
	webSample := graphula.JSONLFile(filepath.Join(root, "fixtures", "web-categorization-sample.jsonl"))
	brandV1 := graphula.GraphFile(filepath.Join(root, "fixtures", "brand-impersonation.json"))
	brandV2 := graphula.GraphFile(filepath.Join(root, "fixtures", "brand-impersonation-v2.json"))
	brandLabeled := graphula.JSONLFile(filepath.Join(root, "fixtures", "brand-impersonation-labeled.jsonl"))

	// 1. Version
	ver, err := client.Version(ctx)
	if err != nil {
		t.Fatalf("Version() failed: %v", err)
	}
	if ver.Schema != graphula.SchemaV1 || ver.WitnessSchema != graphula.WitnessSchemaV1 || ver.Version == "" {
		t.Fatalf("unexpected VersionInfo: %+v", ver)
	}

	// 2. Validate via GraphFile & GraphJSON
	rawTax, err := os.ReadFile(string(tax2024))
	if err != nil {
		t.Fatalf("read tax2024: %v", err)
	}
	val, err := client.Validate(ctx, graphula.GraphJSON(rawTax))
	if err != nil || !val.Valid {
		t.Fatalf("Validate(GraphJSON) = (%+v, %v)", val, err)
	}

	// 3. Eval with axis window
	ev, err := client.Eval(ctx, tax2024, graphula.EvalOptions{
		Circumstances: map[string]string{"filing_status": "single", "qualifying_children": "0"},
		Params:        map[string]graphula.Scalar{"salary": graphula.Int(100000), "pretax_401k": graphula.Int(0)},
		Axis:          "salary",
		Min:           graphula.Opt(graphula.Int(0)),
		Max:           graphula.Opt(graphula.Int(400000)),
		Outputs:       []string{"total_tax", "net_cash"},
	})
	if err != nil {
		t.Fatalf("Eval() failed: %v", err)
	}
	if ev.RegimeInterval == nil || ev.Outputs["total_tax"].Status != "determined" {
		t.Fatalf("unexpected Eval: %+v", ev)
	}

	// 4. Atlas (1D)
	atlas, err := client.Atlas(ctx, tax2024, graphula.AtlasOptions{
		Axis:          "salary",
		Min:           graphula.Opt(graphula.Int(0)),
		Max:           graphula.Opt(graphula.Int(400000)),
		Circumstances: map[string]string{"filing_status": "single"},
		Params:        map[string]graphula.Scalar{"pretax_401k": graphula.Int(0)},
		Outputs:       []string{"total_tax"},
	})
	if err != nil {
		t.Fatalf("Atlas() failed: %v", err)
	}
	if len(atlas.Regimes) < 5 || len(atlas.Boundaries) < 4 {
		t.Fatalf("unexpected Atlas: regimes=%d boundaries=%d", len(atlas.Regimes), len(atlas.Boundaries))
	}

	// 5. Atlas2D
	atlas2d, err := client.Atlas2D(ctx, derived, graphula.Atlas2DOptions{
		AxisX:   "anomaly_score",
		MinX:    graphula.Opt(graphula.Int(0)),
		MaxX:    graphula.Opt(graphula.Int(100)),
		AxisY:   "trust_score",
		MinY:    graphula.Opt(graphula.Int(0)),
		MaxY:    graphula.Opt(graphula.Int(100)),
		Outputs: []string{"verdict"},
	})
	if err != nil {
		t.Fatalf("Atlas2D() failed: %v", err)
	}
	if len(atlas2d.Regimes) == 0 || len(atlas2d.Adjacencies) == 0 {
		t.Fatalf("unexpected Atlas2D: regimes=%d adj=%d", len(atlas2d.Regimes), len(atlas2d.Adjacencies))
	}

	// 6. Cliffs with --at proximity
	cliffs, err := client.Cliffs(ctx, tax2024, graphula.CliffsOptions{
		Axis:          "salary",
		Min:           graphula.Opt(graphula.Int(0)),
		Max:           graphula.Opt(graphula.Int(200000)),
		At:            graphula.Opt(graphula.Int(100000)),
		Circumstances: map[string]string{"filing_status": "single"},
		Outputs:       []string{"total_tax"},
	})
	if err != nil {
		t.Fatalf("Cliffs() failed: %v", err)
	}
	if cliffs.Proximity == nil || cliffs.RegimeCount < 2 {
		t.Fatalf("unexpected Cliffs: %+v", cliffs)
	}

	// 7. Diff
	diff, err := client.Diff(ctx, derived, graphula.DiffOptions{
		AParams: map[string]graphula.Scalar{"anomaly_score": graphula.Int(10), "trust_score": graphula.Int(90)},
		BParams: map[string]graphula.Scalar{"anomaly_score": graphula.Int(90), "trust_score": graphula.Int(10)},
		Outputs: []string{"composite_risk", "verdict"},
	})
	if err != nil {
		t.Fatalf("Diff() failed: %v", err)
	}
	if _, ok := diff.LabelChanges["verdict"]; !ok {
		t.Fatalf("expected verdict label change in Diff, got %+v", diff.LabelChanges)
	}

	// 8. Optimize (1D feasible + exit-2 infeasible)
	opt1d, err := client.Optimize(ctx, tax2024, graphula.OptimizeOptions{
		Axis:          "pretax_401k",
		Min:           graphula.Opt(graphula.Int(0)),
		Max:           graphula.Opt(graphula.Int(23000)),
		Objective:     "total_tax",
		Direction:     graphula.DirectionMinimize,
		Constraints:   []string{"net_cash>=32600"},
		Circumstances: map[string]string{"filing_status": "single", "qualifying_children": "0"},
		Params:        map[string]graphula.Scalar{"salary": graphula.Int(42000)},
		Outputs:       []string{"savers_credit_cliff"},
	})
	if err != nil {
		t.Fatalf("Optimize() failed: %v", err)
	}
	if opt1d.Best == nil || opt1d.FeasibleRegimes == 0 {
		t.Fatalf("expected feasible Optimize1D, got %+v", opt1d)
	}
	optInfeas, err := client.Optimize(ctx, tax2024, graphula.OptimizeOptions{
		Axis:          "pretax_401k",
		Min:           graphula.Opt(graphula.Int(0)),
		Max:           graphula.Opt(graphula.Int(23000)),
		Objective:     "total_tax",
		Direction:     graphula.DirectionMinimize,
		Constraints:   []string{"net_cash>=999999999"},
		Circumstances: map[string]string{"filing_status": "single"},
		Params:        map[string]graphula.Scalar{"salary": graphula.Int(42000)},
	})
	if err != nil {
		t.Fatalf("infeasible Optimize() should decode exit-2 JSON report without error, got: %v", err)
	}
	if optInfeas.Best != nil || optInfeas.FeasibleRegimes != 0 {
		t.Fatalf("expected infeasible Optimize1D Best==nil, got %+v", optInfeas)
	}

	// 9. Optimize2D (feasible + exit-2 infeasible)
	opt2d, err := client.Optimize2D(ctx, tax2024, graphula.Optimize2DOptions{
		AxisX:         "salary",
		MinX:          graphula.Opt(graphula.Int(120000)),
		MaxX:          graphula.Opt(graphula.Int(220000)),
		AxisY:         "pretax_401k",
		MinY:          graphula.Opt(graphula.Int(0)),
		MaxY:          graphula.Opt(graphula.Int(23000)),
		Objective:     "net_cash",
		Direction:     graphula.DirectionMaximize,
		Constraints:   []string{"roth_eligibility_tier==full"},
		Circumstances: map[string]string{"filing_status": "single", "qualifying_children": "0"},
		Outputs:       []string{"roth_ira_limit"},
	})
	if err != nil {
		t.Fatalf("Optimize2D() failed: %v", err)
	}
	if opt2d.Best == nil {
		t.Fatalf("expected feasible Optimize2D, got %+v", opt2d)
	}
	opt2dInfeas, err := client.Optimize2D(ctx, tax2024, graphula.Optimize2DOptions{
		AxisX:         "salary",
		MinX:          graphula.Opt(graphula.Int(120000)),
		MaxX:          graphula.Opt(graphula.Int(220000)),
		AxisY:         "pretax_401k",
		MinY:          graphula.Opt(graphula.Int(0)),
		MaxY:          graphula.Opt(graphula.Int(23000)),
		Objective:     "net_cash",
		Direction:     graphula.DirectionMaximize,
		Constraints:   []string{"net_cash>=999999999"},
		Circumstances: map[string]string{"filing_status": "single"},
	})
	if err != nil {
		t.Fatalf("infeasible Optimize2D() returned error: %v", err)
	}
	if opt2dInfeas.Best != nil || opt2dInfeas.FeasibleRegimes != 0 {
		t.Fatalf("expected infeasible Optimize2D Best==nil, got %+v", opt2dInfeas)
	}

	// 10. Flip (1D feasible with --step + exit-2 infeasible)
	flip1d, err := client.Flip(ctx, derived, graphula.FlipOptions{
		Axis:    "anomaly_score",
		Min:     graphula.Opt(graphula.Int(0)),
		Max:     graphula.Opt(graphula.Int(100)),
		At:      graphula.Int(75),
		Params:  map[string]graphula.Scalar{"trust_score": graphula.Int(20)},
		Targets: []string{"verdict==allow"},
		Step:    graphula.Opt(graphula.Int(1)),
		Outputs: []string{"composite_risk"},
	})
	if err != nil {
		t.Fatalf("Flip() failed: %v", err)
	}
	if flip1d.Best == nil || flip1d.Best.Actionable == nil {
		t.Fatalf("expected actionable Flip1D, got %+v", flip1d)
	}
	flipInfeas, err := client.Flip(ctx, derived, graphula.FlipOptions{
		Axis:          "anomaly_score",
		Min:           graphula.Opt(graphula.Int(0)),
		Max:           graphula.Opt(graphula.Int(100)),
		At:            graphula.Int(75),
		Circumstances: map[string]string{"override_policy": "blocklist"},
		Params:        map[string]graphula.Scalar{"trust_score": graphula.Int(20)},
		Targets:       []string{"verdict==allow"},
	})
	if err != nil {
		t.Fatalf("infeasible Flip() returned error: %v", err)
	}
	if flipInfeas.Best != nil {
		t.Fatalf("expected infeasible Flip1D Best==nil, got %+v", flipInfeas)
	}

	// 11. Flip2D (feasible + exit-2 infeasible)
	flip2d, err := client.Flip2D(ctx, derived, graphula.Flip2DOptions{
		AxisX:   "anomaly_score",
		MinX:    graphula.Opt(graphula.Int(0)),
		MaxX:    graphula.Opt(graphula.Int(100)),
		AtX:     graphula.Int(75),
		AxisY:   "trust_score",
		MinY:    graphula.Opt(graphula.Int(0)),
		MaxY:    graphula.Opt(graphula.Int(100)),
		AtY:     graphula.Int(20),
		WeightX: graphula.Opt(graphula.Int(2)),
		WeightY: graphula.Opt(graphula.Int(1)),
		Step:    graphula.Opt(graphula.Int(1)),
		Targets: []string{"verdict==allow"},
		Outputs: []string{"composite_risk"},
	})
	if err != nil {
		t.Fatalf("Flip2D() failed: %v", err)
	}
	if flip2d.Best == nil || flip2d.Best.Actionable == nil {
		t.Fatalf("expected actionable Flip2D, got %+v", flip2d)
	}
	flip2dInfeas, err := client.Flip2D(ctx, derived, graphula.Flip2DOptions{
		AxisX:         "anomaly_score",
		MinX:          graphula.Opt(graphula.Int(0)),
		MaxX:          graphula.Opt(graphula.Int(100)),
		AtX:           graphula.Int(75),
		AxisY:         "trust_score",
		MinY:          graphula.Opt(graphula.Int(0)),
		MaxY:          graphula.Opt(graphula.Int(100)),
		AtY:           graphula.Int(20),
		Circumstances: map[string]string{"override_policy": "blocklist"},
		Targets:       []string{"verdict==allow"},
	})
	if err != nil {
		t.Fatalf("infeasible Flip2D() returned error: %v", err)
	}
	if flip2dInfeas.Best != nil {
		t.Fatalf("expected infeasible Flip2D Best==nil, got %+v", flip2dInfeas)
	}

	// 12. Transition (tax num_delta + synthetic sym_transition, set_transition, and status_change)
	trTax, err := client.Transition(ctx, tax2024, tax2025, graphula.TransitionOptions{
		Axis:          "salary",
		Min:           graphula.Opt(graphula.Int(0)),
		Max:           graphula.Opt(graphula.Int(200000)),
		Circumstances: map[string]string{"filing_status": "single"},
		Outputs:       []string{"total_tax"},
	})
	if err != nil {
		t.Fatalf("Transition(tax) failed: %v", err)
	}
	if trTax.ChangedSegments == 0 || len(trTax.Segments) == 0 {
		t.Fatalf("expected changed segments in tax Transition, got %+v", trTax)
	}

	// Synthetic Transition pinning OutputTransition.UnmarshalJSON across all 4 kinds,
	// also exercising negative CLI range bounds (--min -10).
	gA := graphula.NewGraph("tr-a", "Transition A")
	axA := gA.Param("x", graphula.WithRange(graphula.Int(-10), graphula.Int(10)), graphula.WithDefault(graphula.Int(0)))
	gA.Node("lbl", graphula.When(axA.Ge(graphula.Const(graphula.Int(5))), graphula.Sym("hi"), graphula.Sym("lo")))
	gA.Node("tset", graphula.Tags("old"))
	gA.Node("st", graphula.When(axA.Ge(graphula.Const(graphula.Int(5))), graphula.Unresolved("k"), graphula.Const(graphula.Int(1))))

	gB := graphula.NewGraph("tr-b", "Transition B")
	axB := gB.Param("x", graphula.WithRange(graphula.Int(-10), graphula.Int(10)), graphula.WithDefault(graphula.Int(0)))
	gB.Node("lbl", graphula.When(axB.Ge(graphula.Const(graphula.Int(3))), graphula.Sym("hi"), graphula.Sym("lo")))
	gB.Node("tset", graphula.Tags("new"))
	gB.Node("st", graphula.Const(graphula.Int(2)))

	trMix, err := client.Transition(ctx, gA, gB, graphula.TransitionOptions{
		Axis:    "x",
		Min:     graphula.Opt(graphula.Int(-10)),
		Max:     graphula.Opt(graphula.Int(10)),
		Outputs: []string{"lbl", "tset", "st"},
	})
	if err != nil {
		t.Fatalf("Transition(synthetic) failed: %v", err)
	}
	sawNumDelta := false
	sawSymFlip := false
	sawSetChange := false
	sawStatusChange := false
	for _, seg := range trMix.Segments {
		if o, ok := seg.Outputs["st"]; ok && o.Kind == "num_delta" && o.Changed {
			sawNumDelta = true
		}
		if o, ok := seg.Outputs["lbl"]; ok && o.Kind == "sym_transition" && o.Flipped && o.FromSym == "lo" && o.ToSym == "hi" {
			sawSymFlip = true
		}
		if o, ok := seg.Outputs["tset"]; ok && o.Kind == "set_transition" && o.Changed && len(o.Added) == 1 && o.Added[0] == "new" && len(o.Removed) == 1 && o.Removed[0] == "old" {
			sawSetChange = true
		}
		if o, ok := seg.Outputs["st"]; ok && o.Kind == "status_change" && o.FromOutcome != nil && o.FromOutcome.Missing == "k" && o.ToOutcome != nil && o.ToOutcome.Status == "determined" {
			sawStatusChange = true
		}
	}
	if !sawNumDelta || !sawSymFlip || !sawSetChange || !sawStatusChange {
		t.Fatalf("Transition UnmarshalJSON missed variant: num=%v sym=%v set=%v status=%v segments=%+v", sawNumDelta, sawSymFlip, sawSetChange, sawStatusChange, trMix.Segments)
	}

	// 13. RankAxes
	rank, err := client.RankAxes(ctx, webV1, graphula.RankAxesOptions{
		Circumstances: map[string]string{"known_publisher": "false"},
		Params: map[string]graphula.Scalar{
			"lexical_entropy":     graphula.Int(60),
			"domain_age_days":     graphula.Int(10),
			"brand_similarity":    graphula.Int(60),
			"outbound_link_ratio": graphula.Int(25),
			"commerce_signal":     graphula.Int(10),
			"editorial_signal":    graphula.Int(10),
			"script_obfuscation":  graphula.Int(35),
			"reputation_score":    graphula.Int(20),
		},
		Outputs: []string{"content_category", "action"},
	})
	if err != nil {
		t.Fatalf("RankAxes() failed: %v", err)
	}
	if len(rank.Axes) == 0 {
		t.Fatalf("expected non-empty RankAxes, got %+v", rank)
	}

	// 14. Batch via Records (including Missing -> JSON null), JSONLReader, and JSONLFile + Compare
	batchMem, err := client.Batch(ctx, webV1, graphula.Records{
		{
			ID:            "mem-missing-age",
			Circumstances: map[string]string{"known_publisher": "false"},
			Params: map[string]graphula.Scalar{
				"lexical_entropy":     graphula.Int(40),
				"domain_age_days":     graphula.Missing,
				"brand_similarity":    graphula.Int(25),
				"outbound_link_ratio": graphula.Int(20),
				"commerce_signal":     graphula.Int(15),
				"editorial_signal":    graphula.Int(20),
				"script_obfuscation":  graphula.Int(15),
				"reputation_score":    graphula.Int(50),
			},
		},
	}, graphula.BatchOptions{Outputs: []string{"content_category", "action"}})
	if err != nil {
		t.Fatalf("Batch(Records) failed: %v", err)
	}
	if batchMem.TotalRecords != 1 || batchMem.Items[0].Outputs["action"].Status != "unresolved" || batchMem.Items[0].Outputs["action"].Missing != "domain_age_days" {
		t.Fatalf("unexpected Batch(Records) with Missing param: %+v", batchMem)
	}

	batchCmp, err := client.Batch(ctx, webV1, webSample, graphula.BatchOptions{
		Compare:     webV2,
		Outputs:     []string{"content_category", "action"},
		DriftedOnly: true,
	})
	if err != nil {
		t.Fatalf("Batch(JSONLFile, Compare) failed: %v", err)
	}
	if batchCmp.TotalRecords != 12 || batchCmp.GraphBID == nil {
		t.Fatalf("unexpected Batch(Compare): %+v", batchCmp)
	}

	jsonlLine := `{"id":"reader-1","circumstances":{"known_publisher":"true"},"params":{"lexical_entropy":"20","domain_age_days":"2200","brand_similarity":"5","outbound_link_ratio":"15","commerce_signal":"10","editorial_signal":"82","script_obfuscation":"5","reputation_score":"90"}}` + "\n"
	batchReader, err := client.Batch(ctx, webV1, graphula.JSONLReader(strings.NewReader(jsonlLine)), graphula.BatchOptions{Outputs: []string{"content_category", "action"}})
	if err != nil || batchReader.TotalRecords != 1 {
		t.Fatalf("Batch(JSONLReader) = (%+v, %v)", batchReader, err)
	}

	// 15. Explain
	expl, err := client.Explain(ctx, brandV1, graphula.ExplainOptions{
		Params: map[string]graphula.Scalar{
			"visual_similarity":  graphula.Int(44),
			"lexical_similarity": graphula.Int(86),
			"login_form_score":   graphula.Int(72),
			"domain_age_days":    graphula.Int(45),
			"cert_age_days":      graphula.Int(12),
			"hosting_trust":      graphula.Int(15),
		},
		Outputs: []string{"composite_risk", "verdict"},
		Targets: []string{"verdict==benign"},
		Step:    graphula.Opt(graphula.Int(1)),
	})
	if err != nil {
		t.Fatalf("Explain() failed: %v", err)
	}
	if expl.Stability != "borderline" || expl.Recommendation == nil || expl.Recommendation.Axis != "lexical_similarity" {
		t.Fatalf("unexpected ExplainReport: %+v", expl)
	}

	// 16. Calibrate with Compare
	cal, err := client.Calibrate(ctx, brandV1, brandLabeled, graphula.CalibrateOptions{
		Output:   "verdict",
		Positive: "impersonation",
		Compare:  brandV2,
	})
	if err != nil {
		t.Fatalf("Calibrate() failed: %v", err)
	}
	if cal.Primary.LabeledRecords != 20 || cal.Primary.Binary == nil || cal.Comparison == nil {
		t.Fatalf("unexpected CalibrateReport: %+v", cal)
	}

	// 17. Tune (1D feasible + HTMLOut + exit-2 infeasible)
	tuneHTML := filepath.Join(t.TempDir(), "tune.html")
	tuned, err := client.Tune(ctx, brandV1, brandLabeled, graphula.TuneOptions{
		Param:     "visual_weight",
		Output:    "verdict",
		Positive:  "impersonation",
		Objective: graphula.ObjectiveF1,
		HTMLOut:   tuneHTML,
	})
	if err != nil {
		t.Fatalf("Tune() failed: %v", err)
	}
	if tuned.Best == nil || tuned.Best.F1 == nil || *tuned.Best.F1 != "1" {
		t.Fatalf("expected optimal F1=1 in Tune, got %+v", tuned.Best)
	}
	if tuned.Best.SimpleWitness == "" {
		t.Fatalf("expected non-empty SimpleWitness in Tune, got %+v", tuned.Best)
	}
	htmlBytes, err := os.ReadFile(tuneHTML)
	if err != nil || !strings.Contains(string(htmlBytes), "<svg") {
		t.Fatalf("expected Tune HTML output at %s, err=%v", tuneHTML, err)
	}

	tunedInfeas, err := client.Tune(ctx, brandV1, brandLabeled, graphula.TuneOptions{
		Param:        "impersonation_threshold",
		Output:       "verdict",
		Positive:     "impersonation",
		MinPrecision: graphula.Opt(graphula.Int(1)),
		MinRecall:    graphula.Opt(graphula.Int(1)),
	})
	if err != nil {
		t.Fatalf("infeasible Tune() returned error: %v", err)
	}
	if tunedInfeas.Best != nil {
		t.Fatalf("expected infeasible Tune Best==nil, got %+v", tunedInfeas.Best)
	}

	// 18. Tune2D (feasible + exit-2 infeasible)
	tuned2d, err := client.Tune2D(ctx, brandV1, brandLabeled, graphula.Tune2DOptions{
		ParamX:    "impersonation_threshold",
		ParamY:    "visual_weight",
		Output:    "verdict",
		Positive:  "impersonation",
		Objective: graphula.ObjectiveF1,
	})
	if err != nil {
		t.Fatalf("Tune2D() failed: %v", err)
	}
	if tuned2d.Best == nil || tuned2d.BestRegion == nil || tuned2d.RegionsCount == 0 || tuned2d.Counters.PointEvaluations != 0 || tuned2d.Counters.RecordClassifications == 0 {
		t.Fatalf("unexpected TuneReport2D: best=%+v region=%+v counters=%+v", tuned2d.Best, tuned2d.BestRegion, tuned2d.Counters)
	}
	tuned2dInfeas, err := client.Tune2D(ctx, brandV1, brandLabeled, graphula.Tune2DOptions{
		ParamX:       "impersonation_threshold",
		MinX:         graphula.Opt(graphula.Int(80)),
		MaxX:         graphula.Opt(graphula.Int(90)),
		ParamY:       "visual_weight",
		MinY:         graphula.Opt(graphula.Int(0)),
		MaxY:         graphula.Opt(graphula.Int(10)),
		Output:       "verdict",
		Positive:     "impersonation",
		MinPrecision: graphula.Opt(graphula.Int(1)),
		MinRecall:    graphula.Opt(graphula.Int(1)),
	})
	if err != nil {
		t.Fatalf("infeasible Tune2D() returned error: %v", err)
	}
	if tuned2dInfeas.Best != nil {
		t.Fatalf("expected infeasible Tune2D Best==nil, got %+v", tuned2dInfeas.Best)
	}

	// 19. ExportHTML (1D and 2D)
	html1d, err := client.ExportHTML(ctx, tax2024, graphula.ExportHTMLOptions{
		Axis:          "salary",
		Min:           graphula.Opt(graphula.Int(0)),
		Max:           graphula.Opt(graphula.Int(200000)),
		Circumstances: map[string]string{"filing_status": "single"},
		Outputs:       []string{"total_tax"},
	})
	if err != nil || !strings.Contains(html1d, "<svg") {
		t.Fatalf("ExportHTML(1D) failed: err=%v len=%d", err, len(html1d))
	}
	html2d, err := client.ExportHTML(ctx, derived, graphula.ExportHTMLOptions{
		AxisX:   "anomaly_score",
		MinX:    graphula.Opt(graphula.Int(0)),
		MaxX:    graphula.Opt(graphula.Int(100)),
		AxisY:   "trust_score",
		MinY:    graphula.Opt(graphula.Int(0)),
		MaxY:    graphula.Opt(graphula.Int(100)),
		Outputs: []string{"verdict"},
	})
	if err != nil || !strings.Contains(html2d, "<svg") {
		t.Fatalf("ExportHTML(2D) failed: err=%v len=%d", err, len(html2d))
	}

	// 20 & 21. Verify (pass + exit-1 mismatch + unit protocol error) and Probe against craneq_oracle_stub.py
	t.Run("VerifyAndProbe", func(t *testing.T) {
		pyPath, err := exec.LookPath("python3")
		if err != nil {
			t.Fatalf("python3 is required to verify Verify and Probe against craneq_oracle_stub.py: %v", err)
		}
		stub := filepath.Join(root, "hack", "acceptance", "craneq_oracle_stub.py")
		shellQuote := func(s string) string {
			return "'" + strings.ReplaceAll(s, "'", "'\"'\"'") + "'"
		}
		oracleCmd := shellQuote(pyPath) + " " + shellQuote(stub) + " --strict-nat"
		craneqGraph := graphula.GraphFile(filepath.Join(root, "fixtures", "craneq-parity.json"))

		verOK, err := client.Verify(ctx, craneqGraph, graphula.VerifyOptions{
			Oracle:           oracleCmd,
			AllowShellOracle: true,
			Rule:             "us.irc.property_basis.realized2024",
			Axis:             "proceeds",
			Min:              graphula.Opt(graphula.Int(0)),
			Max:              graphula.Opt(graphula.Int(20000)),
			Output:           "realized_gain_loss",
			Unit:             "usd_cents",
			Grid:             graphula.Opt(graphula.Int(1)),
			Context:          map[string]string{"jurisdiction": "usFederal", "period": "calendarYear:2024"},
			Circumstances:    map[string]string{"basis_mode": "outright_gift"},
			Params: map[string]graphula.Scalar{
				"carryover_basis": graphula.Int(10000),
				"gift_fmv":        graphula.Int(8000),
			},
		})
		if err != nil {
			t.Fatalf("Verify(pass) failed: %v", err)
		}
		if !verOK.OK || verOK.TotalWitnesses == 0 || len(verOK.Mismatches) != 0 {
			t.Fatalf("expected passing VerifyReport, got %+v", verOK)
		}

		// Injected 1-cent oracle bug triggers a witness mismatch (CLI exits 1 with valid JSON report)
		verBad, err := client.Verify(ctx, craneqGraph, graphula.VerifyOptions{
			Oracle:           shellQuote(pyPath) + " " + shellQuote(stub) + " --inject-bug --strict-nat",
			AllowShellOracle: true,
			Rule:             "us.irc.property_basis.realized2024",
			Axis:             "proceeds",
			Min:              graphula.Opt(graphula.Int(0)),
			Max:              graphula.Opt(graphula.Int(20000)),
			Output:           "realized_gain_loss",
			Unit:             "usd_cents",
			Grid:             graphula.Opt(graphula.Int(1)),
			Context:          map[string]string{"jurisdiction": "usFederal", "period": "calendarYear:2024"},
			Circumstances:    map[string]string{"basis_mode": "outright_gift"},
			Params: map[string]graphula.Scalar{
				"carryover_basis": graphula.Int(10000),
				"gift_fmv":        graphula.Int(8000),
			},
		})
		if err != nil {
			t.Fatalf("Verify(mismatch) should decode exit-1 JSON report, got err=%v", err)
		}
		if verBad.OK || len(verBad.Mismatches) == 0 {
			t.Fatalf("expected VerifyReport with mismatches, got %+v", verBad)
		}

		// Unit mismatch fails closed at the oracle protocol layer as *CLIError
		_, unitErr := client.Verify(ctx, craneqGraph, graphula.VerifyOptions{
			Oracle:           oracleCmd,
			AllowShellOracle: true,
			Rule:             "us.irc.property_basis.realized2024",
			Axis:             "proceeds",
			Min:              graphula.Opt(graphula.Int(0)),
			Max:              graphula.Opt(graphula.Int(20000)),
			Output:           "realized_gain_loss",
			Unit:             "usd",
			Grid:             graphula.Opt(graphula.Int(1)),
			Context:          map[string]string{"jurisdiction": "usFederal", "period": "calendarYear:2024"},
			Circumstances:    map[string]string{"basis_mode": "outright_gift"},
			Params: map[string]graphula.Scalar{
				"carryover_basis": graphula.Int(10000),
				"gift_fmv":        graphula.Int(8000),
			},
		})
		var unitCLIErr *graphula.CLIError
		if !errors.As(unitErr, &unitCLIErr) || unitCLIErr.ExitCode == 0 {
			t.Fatalf("Verify(unit mismatch) expected non-zero *CLIError, got %v", unitErr)
		}

		probed, err := client.Probe(ctx, graphula.ProbeOptions{
			Oracle:           oracleCmd,
			AllowShellOracle: true,
			Rule:             "us.irc.property_basis.realized2024",
			Axis:             "proceeds",
			Min:              graphula.Int(0),
			Max:              graphula.Int(20000),
			MaxDepth:         12,
			MinSpan:          graphula.Opt(graphula.Int(10)),
			Unit:             "usd_cents",
			Grid:             graphula.Opt(graphula.Int(1)),
			Context:          map[string]string{"jurisdiction": "usFederal", "period": "calendarYear:2024"},
			Circumstances:    map[string]string{"basis_mode": "outright_gift"},
			Params: map[string]graphula.Scalar{
				"carryover_basis": graphula.Int(10000),
				"gift_fmv":        graphula.Int(8000),
			},
		})
		if err != nil {
			t.Fatalf("Probe() failed: %v", err)
		}
		if probed.TotalOracleQueries == 0 || len(probed.Regimes) < 3 {
			t.Fatalf("unexpected ProbeReport: %+v", probed)
		}
	})
}

func TestClientErrorAndCancellationPaths(t *testing.T) {
	if _, err := graphula.NewClient(graphula.WithBinary("/nonexistent/path/to/graphula")); err == nil {
		t.Fatalf("NewClient(nonexistent) expected error")
	}

	client := testClient(t)

	// Invalid JSON graph returns *CLIError
	_, err := client.Validate(context.Background(), graphula.GraphJSON([]byte(`{"schema":"bad"}`)))
	var cliErr *graphula.CLIError
	if !errors.As(err, &cliErr) || cliErr.ExitCode == 0 {
		t.Fatalf("expected non-zero *CLIError for invalid graph, got %v", err)
	}

	// Pre-flight validation rejects invalid scalars and '=' keys before running subprocess
	if _, err := client.Eval(context.Background(), graphula.GraphFile("ignored.json"), graphula.EvalOptions{
		Params: map[string]graphula.Scalar{"x": graphula.Dec("1e5")},
	}); !errors.Is(err, graphula.ErrInvalidScalar) {
		t.Fatalf("expected ErrInvalidScalar for 1e5, got %v", err)
	}
	if _, err := client.Eval(context.Background(), graphula.GraphFile("ignored.json"), graphula.EvalOptions{
		Params: map[string]graphula.Scalar{"bad=key": graphula.Int(1)},
	}); err == nil {
		t.Fatalf("expected error for param key containing '='")
	}

	// Record MarshalJSON rejects invalid scalar and encodes Missing as JSON null
	badRec := graphula.Record{ID: "r1", Params: map[string]graphula.Scalar{"x": graphula.Frac(1, 0)}}
	if _, err := json.Marshal(badRec); !errors.Is(err, graphula.ErrInvalidScalar) {
		t.Fatalf("expected ErrInvalidScalar marshaling bad Record, got %v", err)
	}
	okRec := graphula.Record{ID: "r2", Params: map[string]graphula.Scalar{"x": graphula.Int(5), "y": graphula.Missing}}
	raw, err := json.Marshal(okRec)
	if err != nil {
		t.Fatalf("marshal valid Record failed: %v", err)
	}
	if !strings.Contains(string(raw), `"y":null`) || !strings.Contains(string(raw), `"x":"5"`) {
		t.Fatalf("unexpected Record JSON: %s", string(raw))
	}

	// Cancelled context fails cleanly
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	if _, err := client.Version(ctx); err == nil {
		t.Fatalf("Version(cancelled ctx) expected error")
	}

	// JSONLFile("-") fails closed
	if _, err := client.Batch(context.Background(), graphula.GraphFile("ignored.json"), graphula.JSONLFile("-"), graphula.BatchOptions{}); err == nil {
		t.Fatalf("Batch(JSONLFile(\"-\")) expected error")
	}

	// Negative MaxCells and MaxDepth fail closed before spawning subprocess
	if _, err := client.Atlas2D(context.Background(), graphula.GraphFile("ignored.json"), graphula.Atlas2DOptions{
		AxisX: "x", AxisY: "y", MaxCells: -1,
	}); err == nil {
		t.Fatalf("Atlas2D(MaxCells=-1) expected error")
	}
	if _, err := client.Probe(context.Background(), graphula.ProbeOptions{
		Oracle: "true", AllowShellOracle: true, Rule: "r", Axis: "x", Min: graphula.Int(0), Max: graphula.Int(10), MaxDepth: -1,
	}); err == nil {
		t.Fatalf("Probe(MaxDepth=-1) expected error")
	}
	// Shell oracle execution requires explicit AllowShellOracle opt-in
	if _, err := client.Verify(context.Background(), graphula.GraphFile("ignored.json"), graphula.VerifyOptions{
		Oracle: "true", Rule: "r", Axis: "x", Output: "y",
	}); err == nil {
		t.Fatalf("Verify without AllowShellOracle expected error")
	}
	if _, err := client.Probe(context.Background(), graphula.ProbeOptions{
		Oracle: "true", Rule: "r", Axis: "x", Min: graphula.Int(0), Max: graphula.Int(10),
	}); err == nil {
		t.Fatalf("Probe without AllowShellOracle expected error")
	}
	// Empty outputs and whitespace-only graph IDs fail closed
	if _, err := client.Eval(context.Background(), graphula.GraphFile("ignored.json"), graphula.EvalOptions{
		Outputs: []string{"  "},
	}); err == nil {
		t.Fatalf("Eval with blank output ID expected error")
	}
	if _, err := graphula.NewGraph("   ", "Whitespace ID").Build(); err == nil {
		t.Fatalf("NewGraph with whitespace-only ID expected error")
	}

	// Conflicting ExportHTML 1D + 2D axes fail closed
	if _, err := client.ExportHTML(context.Background(), graphula.GraphFile("ignored.json"), graphula.ExportHTMLOptions{
		Axis: "x", AxisX: "x", AxisY: "y",
	}); err == nil {
		t.Fatalf("ExportHTML(Axis + AxisX/AxisY) expected error")
	}
	if _, err := client.ExportHTML(context.Background(), graphula.GraphFile("ignored.json"), graphula.ExportHTMLOptions{
		AxisX: "x",
	}); err == nil {
		t.Fatalf("ExportHTML(lone AxisX) expected error")
	}
}

func TestClientBinaryResolution(t *testing.T) {
	realClient := testClient(t)
	realBin := realClient.Binary()

	// 1. GRAPHULA_BIN set to a bare binary name on PATH resolves and works
	pathDir := t.TempDir()
	linked := filepath.Join(pathDir, "graphula-custom-name")
	if err := os.Symlink(realBin, linked); err != nil {
		t.Fatalf("symlink: %v", err)
	}
	t.Setenv("PATH", pathDir)
	t.Setenv("GRAPHULA_BIN", "graphula-custom-name")
	cPath, err := graphula.NewClient()
	if err != nil {
		t.Fatalf("NewClient() with bare GRAPHULA_BIN on PATH failed: %v", err)
	}
	if _, err := cPath.Version(context.Background()); err != nil {
		t.Fatalf("Version() on PATH-resolved client failed: %v", err)
	}

	// 2. Bare name matching ./graphula in CWD (not on PATH) must fail closed
	// at NewClient instead of returning an exec.ErrDot-poisoned Client.
	dotDir := t.TempDir()
	dotBin := filepath.Join(dotDir, "graphula")
	if err := os.Symlink(realBin, dotBin); err != nil {
		t.Fatalf("symlink dotBin: %v", err)
	}
	origWD, err := os.Getwd()
	if err != nil {
		t.Fatalf("getwd: %v", err)
	}
	t.Cleanup(func() { _ = os.Chdir(origWD) })
	if err := os.Chdir(dotDir); err != nil {
		t.Fatalf("chdir dotDir: %v", err)
	}
	t.Setenv("PATH", t.TempDir())
	t.Setenv("GRAPHULA_BIN", "")

	if _, err := graphula.NewClient(graphula.WithBinary("graphula")); err == nil {
		t.Fatalf("WithBinary(\"graphula\") with ./graphula in CWD not on PATH expected error")
	}
	t.Setenv("GRAPHULA_BIN", "graphula")
	if _, err := graphula.NewClient(); err == nil {
		t.Fatalf("GRAPHULA_BIN=graphula with ./graphula in CWD not on PATH expected error")
	}

	// Explicit relative path ./graphula works and normalizes to an absolute path
	t.Setenv("GRAPHULA_BIN", "")
	cRel, err := graphula.NewClient(graphula.WithBinary("./graphula"), graphula.WithEnv([]string{"A=1"}), graphula.WithEnv([]string{"B=2"}))
	if err != nil {
		t.Fatalf("WithBinary(\"./graphula\") failed: %v", err)
	}
	if !filepath.IsAbs(cRel.Binary()) {
		t.Fatalf("expected absolute Binary() path, got %q", cRel.Binary())
	}
	if _, err := cRel.Version(context.Background()); err != nil {
		t.Fatalf("Version() on ./graphula client failed: %v", err)
	}

	// 3. Workspace discovery skips non-executable target/release/graphula and picks executable debug build
	wsDir := t.TempDir()
	relDir := filepath.Join(wsDir, "target", "release")
	dbgDir := filepath.Join(wsDir, "target", "debug")
	if err := os.MkdirAll(relDir, 0o755); err != nil {
		t.Fatalf("mkdir relDir: %v", err)
	}
	if err := os.MkdirAll(dbgDir, 0o755); err != nil {
		t.Fatalf("mkdir dbgDir: %v", err)
	}
	nonExecRel := filepath.Join(relDir, "graphula")
	if err := os.WriteFile(nonExecRel, []byte("not executable"), 0o644); err != nil {
		t.Fatalf("write nonExecRel: %v", err)
	}
	execDbg := filepath.Join(dbgDir, "graphula")
	if err := os.Symlink(realBin, execDbg); err != nil {
		t.Fatalf("symlink execDbg: %v", err)
	}
	if err := os.Chdir(wsDir); err != nil {
		t.Fatalf("chdir wsDir: %v", err)
	}
	// Without WithWorkspaceDiscovery(), NewClient must NOT implicitly pick up cwd target/debug/graphula.
	if _, err := graphula.NewClient(); err == nil {
		t.Fatalf("default NewClient() unexpectedly discovered workspace binary without WithWorkspaceDiscovery")
	}
	cWS, err := graphula.NewClient(graphula.WithWorkspaceDiscovery())
	if err != nil {
		t.Fatalf("workspace discovery failed when release file was non-executable: %v", err)
	}
	wantDbg, _ := filepath.EvalSymlinks(execDbg)
	gotDbg, _ := filepath.EvalSymlinks(cWS.Binary())
	if gotDbg != wantDbg {
		t.Fatalf("workspace discovery picked %q, want %q", cWS.Binary(), execDbg)
	}

	// 4. Reject world-writable binaries on Unix
	writableDir := t.TempDir()
	writableBin := filepath.Join(writableDir, "graphula-writable")
	binBytes, err := os.ReadFile(realBin)
	if err != nil {
		t.Fatalf("read realBin: %v", err)
	}
	if err := os.WriteFile(writableBin, binBytes, 0o777); err != nil {
		t.Fatalf("write writableBin: %v", err)
	}
	if err := os.Chmod(writableBin, 0o777); err != nil {
		t.Fatalf("chmod writableBin: %v", err)
	}
	if _, err := graphula.NewClient(graphula.WithBinary(writableBin)); err == nil {
		t.Fatalf("NewClient(WithBinary) unexpectedly accepted world-writable binary")
	}
}

func TestClientHardeningOptions(t *testing.T) {
	realClient := testClient(t)
	ctx := context.Background()

	// WithCleanEnv + WithTimeout work cleanly
	cleanClient, err := graphula.NewClient(
		graphula.WithBinary(realClient.Binary()),
		graphula.WithCleanEnv(nil),
		graphula.WithTimeout(30*time.Second),
	)
	if err != nil {
		t.Fatalf("NewClient(WithCleanEnv) failed: %v", err)
	}
	if _, err := cleanClient.Version(ctx); err != nil {
		t.Fatalf("Version() under clean env failed: %v", err)
	}

	// WithMaxOutputBytes fails closed with ErrOutputLimitExceeded on oversized CLI JSON output
	tinyClient, err := graphula.NewClient(
		graphula.WithBinary(realClient.Binary()),
		graphula.WithMaxOutputBytes(16),
	)
	if err != nil {
		t.Fatalf("NewClient(WithMaxOutputBytes) failed: %v", err)
	}
	if _, err := tinyClient.Version(ctx); !errors.Is(err, graphula.ErrOutputLimitExceeded) {
		t.Fatalf("expected ErrOutputLimitExceeded, got %v", err)
	}
}

func TestClientStrictMissingAndDefaulted(t *testing.T) {
	realClient := testClient(t)
	ctx := context.Background()

	g := graphula.NewGraph("go-strict-missing", "Go Strict Missing")
	x := g.Param("x", graphula.WithRange(graphula.Int(0), graphula.Int(10)), graphula.WithDefault(graphula.Int(5)))
	g.Circumstance("mode", []string{"off", "on"}, "off")
	g.Node("y", graphula.When(graphula.CircumstanceEq("mode", "on"), x, graphula.Const(graphula.Int(0))))

	evDef, err := realClient.Eval(ctx, g, graphula.EvalOptions{Outputs: []string{"y"}})
	if err != nil {
		t.Fatalf("Eval(default) failed: %v", err)
	}
	if len(evDef.Defaulted) != 2 {
		t.Fatalf("expected 2 defaulted inputs, got %+v", evDef.Defaulted)
	}
	evStrict, err := realClient.Eval(ctx, g, graphula.EvalOptions{
		StrictMissing: true,
		Outputs:       []string{"y"},
	})
	if err != nil {
		t.Fatalf("Eval(strict) failed: %v", err)
	}
	if len(evStrict.Defaulted) != 0 || evStrict.Outputs["y"].Status != "unresolved" {
		t.Fatalf("expected unresolved output and no defaulted under StrictMissing, got %+v", evStrict)
	}
}

func TestReadmeExample(t *testing.T) {
	client := testClient(t)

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
		t.Fatalf("README example Tune failed: %v", err)
	}
	if tuned.Best == nil || tuned.Best.F1 == nil || *tuned.Best.F1 != "1" {
		t.Fatalf("README example expected F1=1, got %+v", tuned.Best)
	}
}

func TestTuneM8MarginHeldOutAndFolds(t *testing.T) {
	client := testClient(t)
	root := repoRoot(t)
	graph := graphula.GraphFile(filepath.Join(root, "fixtures", "brand-impersonation.json"))
	corpusPath := filepath.Join(root, "fixtures", "brand-impersonation-labeled.jsonl")
	rawBytes, err := os.ReadFile(corpusPath)
	if err != nil {
		t.Fatalf("read brand corpus: %v", err)
	}
	lines := strings.Split(strings.TrimSpace(string(rawBytes)), "\n")
	if len(lines) != 20 {
		t.Fatalf("expected 20 rows in fixture corpus, got %d", len(lines))
	}
	trainJSONL := strings.Join(lines[:14], "\n") + "\n"
	heldOutJSONL := strings.Join(lines[14:], "\n") + "\n"

	// 1D Tune with HeldOut + Folds + MinMargin
	minM := graphula.Frac(1, 20)
	t1, err := client.Tune(
		context.Background(),
		graph,
		graphula.JSONLReader(strings.NewReader(trainJSONL)),
		graphula.TuneOptions{
			Param:     "visual_weight",
			Output:    "verdict",
			Positive:  "impersonation",
			MinMargin: &minM,
			HeldOut:   graphula.JSONLReader(strings.NewReader(heldOutJSONL)),
			Folds:     3,
		},
	)
	if err != nil {
		t.Fatalf("Tune with M8 options failed: %v", err)
	}
	if t1.Best == nil || t1.Best.Margin == "" {
		t.Fatalf("expected feasible 1D best with exact Margin, got %+v", t1.Best)
	}
	if t1.HeldOut == nil || t1.HeldOut.LabeledRecords != 6 {
		t.Fatalf("expected HeldOut with 6 labeled records, got %+v", t1.HeldOut)
	}
	if t1.KFold == nil || t1.KFold.K != 3 || len(t1.KFold.Folds) != 3 {
		t.Fatalf("expected 3-fold 1D KFold report, got %+v", t1.KFold)
	}

	// 2D Tune2D with HeldOut + Folds + region Margin/Witness
	t2, err := client.Tune2D(
		context.Background(),
		graph,
		graphula.JSONLFile(corpusPath),
		graphula.Tune2DOptions{
			ParamX:   "impersonation_threshold",
			ParamY:   "visual_weight",
			Output:   "verdict",
			Positive: "impersonation",
			HeldOut:  graphula.JSONLReader(strings.NewReader(heldOutJSONL)),
			Folds:    4,
		},
	)
	if err != nil {
		t.Fatalf("Tune2D with M8 options failed: %v", err)
	}
	if t2.BestRegion == nil || t2.BestRegion.Margin != "73/1113" || !t2.BestRegion.Feasible {
		t.Fatalf("expected exact M8 BestRegion margin 73/1113, got %+v", t2.BestRegion)
	}
	if t2.BestRegion.Witness.X != "113432/1855" || t2.BestRegion.Witness.Y != "104000/1113" {
		t.Fatalf("unexpected M8 max-margin witness: %+v", t2.BestRegion.Witness)
	}
	if t2.HeldOut == nil || t2.HeldOut.LabeledRecords != 6 {
		t.Fatalf("expected 2D HeldOut with 6 labeled records, got %+v", t2.HeldOut)
	}
	if t2.KFold == nil || t2.KFold.K != 4 || t2.KFold.Consensus.Empty || t2.KFold.Consensus.Margin == nil || *t2.KFold.Consensus.Margin != "73/1113" {
		t.Fatalf("expected non-empty 4-fold 2D consensus with margin 73/1113, got %+v", t2.KFold)
	}

	// Impossible MinMargin > 1/2 returns Best==nil cleanly (CLI exits 2)
	tooLarge := graphula.Frac(3, 5)
	infeas, err := client.Tune2D(
		context.Background(),
		graph,
		graphula.JSONLFile(corpusPath),
		graphula.Tune2DOptions{
			ParamX:    "impersonation_threshold",
			ParamY:    "visual_weight",
			Output:    "verdict",
			Positive:  "impersonation",
			MinMargin: &tooLarge,
		},
	)
	if err != nil {
		t.Fatalf("Tune2D infeasible min-margin should not return CLIError: %v", err)
	}
	if infeas.Best != nil || infeas.BestRegion != nil {
		t.Fatalf("expected nil Best and BestRegion for min-margin 3/5, got best=%+v reg=%+v", infeas.Best, infeas.BestRegion)
	}
}

func TestM9TuneLineAndDescent(t *testing.T) {
	client := testClient(t)
	root := repoRoot(t)
	graph := graphula.GraphFile(filepath.Join(root, "fixtures", "brand-impersonation.json"))
	corpusPath := filepath.Join(root, "fixtures", "brand-impersonation-labeled.jsonl")

	// 1. TuneLine along a diagonal direction
	lineRep, err := client.TuneLine(
		context.Background(),
		graph,
		graphula.JSONLFile(corpusPath),
		graphula.TuneLineOptions{
			Direction: map[string]graphula.Scalar{
				"visual_weight":           graphula.Int(1),
				"impersonation_threshold": graphula.Int(-1),
			},
			Origin: map[string]graphula.Scalar{
				"visual_weight":           graphula.Int(50),
				"impersonation_threshold": graphula.Int(60),
			},
			Output:   "verdict",
			Positive: "impersonation",
		},
	)
	if err != nil {
		t.Fatalf("TuneLine failed: %v", err)
	}
	if lineRep.Best == nil || len(lineRep.BestPoint) != 2 {
		t.Fatalf("expected feasible TuneLine with 2-coord BestPoint, got best=%+v pt=%+v", lineRep.Best, lineRep.BestPoint)
	}

	// 2. Deterministic Descent with coordinate+diagonal directions and certificate
	opts := graphula.DescentOptions{
		Params:           []string{"visual_weight", "impersonation_threshold"},
		DirectionsPreset: "coordinate+diagonal",
		Seed:             42,
		Restarts:         2,
		Output:           "verdict",
		Positive:         "impersonation",
	}
	d1, err := client.Descent(context.Background(), graph, graphula.JSONLFile(corpusPath), opts)
	if err != nil {
		t.Fatalf("Descent failed: %v", err)
	}
	d2, err := client.Descent(context.Background(), graph, graphula.JSONLFile(corpusPath), opts)
	if err != nil {
		t.Fatalf("Descent repeat failed: %v", err)
	}
	if !d1.Certificate.Certified || d1.Certificate.Status != "certified_directional_optimum" {
		t.Fatalf("expected certified directional optimum, got %+v", d1.Certificate)
	}
	if !strings.Contains(d1.ScopeLabel, "optimal along the searched directions") {
		t.Fatalf("missing scope label in DescentReport: %q", d1.ScopeLabel)
	}
	if len(d1.Certificate.DirectionsChecked) != 4 {
		t.Fatalf("expected 4 directions checked, got %d", len(d1.Certificate.DirectionsChecked))
	}
	if d1.FinalPoint["visual_weight"] != d2.FinalPoint["visual_weight"] ||
		d1.FinalPoint["impersonation_threshold"] != d2.FinalPoint["impersonation_threshold"] {
		t.Fatalf("same seed diverged: %+v vs %+v", d1.FinalPoint, d2.FinalPoint)
	}

	// 3. Impossible min-margin exits 2 cleanly (FinalPoint == nil)
	tooLarge := graphula.Frac(3, 5)
	infeas, err := client.Descent(
		context.Background(),
		graph,
		graphula.JSONLFile(corpusPath),
		graphula.DescentOptions{
			Params:    []string{"visual_weight", "impersonation_threshold"},
			Seed:      1,
			Restarts:  1,
			Output:    "verdict",
			Positive:  "impersonation",
			MinMargin: &tooLarge,
		},
	)
	if err != nil {
		t.Fatalf("infeasible Descent should not return error: %v", err)
	}
	if infeas.FinalPoint != nil || infeas.Certificate.Certified || infeas.Certificate.Status != "infeasible" {
		t.Fatalf("expected infeasible DescentReport, got %+v", infeas)
	}

	// 4. Pre-flight delimiter smuggling rejection on Direction, Origin, Params, Bounds, Start, Directions
	if _, err := client.TuneLine(context.Background(), graph, graphula.JSONLFile(corpusPath), graphula.TuneLineOptions{
		Direction: map[string]graphula.Scalar{"visual_weight=1,impersonation_threshold": graphula.Int(-1)},
		Output:    "verdict",
		Positive:  "impersonation",
	}); err == nil {
		t.Fatalf("TuneLine accepted smuggled Direction key containing '=' and ','")
	}
	if _, err := client.TuneLine(context.Background(), graph, graphula.JSONLFile(corpusPath), graphula.TuneLineOptions{
		Direction: map[string]graphula.Scalar{"visual_weight": graphula.Int(1)},
		Origin:    map[string]graphula.Scalar{"visual_weight=50,impersonation_threshold": graphula.Int(60)},
		Output:    "verdict",
		Positive:  "impersonation",
	}); err == nil {
		t.Fatalf("TuneLine accepted smuggled Origin key containing '=' and ','")
	}
	if _, err := client.Descent(context.Background(), graph, graphula.JSONLFile(corpusPath), graphula.DescentOptions{
		Params:   []string{"visual_weight,impersonation_threshold"},
		Seed:     1,
		Restarts: 1,
		Output:   "verdict",
		Positive: "impersonation",
	}); err == nil {
		t.Fatalf("Descent accepted smuggled Params entry containing ','")
	}
	if _, err := client.Descent(context.Background(), graph, graphula.JSONLFile(corpusPath), graphula.DescentOptions{
		Params: []string{"visual_weight", "impersonation_threshold"},
		Bounds: map[string]graphula.DescentBound{
			"visual_weight=0:100,impersonation_threshold": {Min: graphula.Int(0), Max: graphula.Int(100)},
		},
		Seed:     1,
		Restarts: 1,
		Output:   "verdict",
		Positive: "impersonation",
	}); err == nil {
		t.Fatalf("Descent accepted smuggled Bounds key containing '=', ':', ','")
	}
	if _, err := client.Descent(context.Background(), graph, graphula.JSONLFile(corpusPath), graphula.DescentOptions{
		Params:     []string{"visual_weight"},
		Directions: []map[string]graphula.Scalar{{}},
		Seed:       1,
		Restarts:   1,
		Output:     "verdict",
		Positive:   "impersonation",
	}); err == nil {
		t.Fatalf("Descent accepted empty map in Directions")
	}
	if _, err := client.Descent(context.Background(), graph, graphula.JSONLFile(corpusPath), graphula.DescentOptions{
		Params:   []string{"visual_weight", "impersonation_threshold"},
		Start:    map[string]graphula.Scalar{"visual_weight=50,impersonation_threshold": graphula.Int(60)},
		Seed:     1,
		Restarts: 1,
		Output:   "verdict",
		Positive: "impersonation",
	}); err == nil {
		t.Fatalf("Descent accepted smuggled Start key containing '=' and ','")
	}
}

func TestOmissionsAudit(t *testing.T) {
	client := testClient(t)

	g := graphula.NewGraph("go-omissions", "Go Omissions Audit Test")
	g.Circumstance("override", []string{"none", "allowlist"}, "none")
	g.Circumstance("unused", []string{"a", "b"}, "a")
	risk := g.Param("risk", graphula.WithRange(graphula.Int(0), graphula.Int(100)), graphula.WithDefault(graphula.Int(40)))
	g.Param("dead", graphula.WithRange(graphula.Int(0), graphula.Int(100)), graphula.WithDefault(graphula.Int(5)))
	g.Node("verdict", graphula.FirstMatch([]graphula.MatchCase{
		graphula.Case("allow", graphula.CircumstanceEq("override", "allowlist"), graphula.Sym("benign")),
		graphula.Case("alert", risk.Ge(graphula.Const(graphula.Int(70))), graphula.Sym("block")),
	}, graphula.Sym("benign"), "verdict"))

	rows := graphula.Records{
		{ID: "r-default"},
		{ID: "r-pruned", Circumstances: map[string]string{"override": "allowlist"}},
	}

	rep, err := client.Omissions(context.Background(), g, rows, graphula.OmissionsOptions{
		Outputs: []string{"verdict"},
	})
	if err != nil {
		t.Fatalf("Omissions failed: %v", err)
	}
	if rep.TotalRecords != 2 || rep.RecordsWithChanges != 1 || rep.RecordsWithUnproven != 0 || !rep.HasUnsafeAssumptions() {
		t.Fatalf("unexpected OmissionsReport summary: %+v", rep)
	}

	// FailOnAssumed returns both decoded report and ErrUnsafeAssumptions
	gatedRep, gateErr := client.Omissions(context.Background(), g, rows, graphula.OmissionsOptions{
		Outputs:       []string{"verdict"},
		FailOnAssumed: true,
	})
	if !errors.Is(gateErr, graphula.ErrUnsafeAssumptions) {
		t.Fatalf("expected ErrUnsafeAssumptions, got %v", gateErr)
	}
	if gatedRep == nil || gatedRep.RecordsWithChanges != 1 {
		t.Fatalf("expected decoded report alongside ErrUnsafeAssumptions, got %+v", gatedRep)
	}

	// AbsentOnly skips explicit equals-default inputs and passes FailOnAssumed cleanly
	explicitRows := graphula.Records{
		{
			ID:            "r-explicit",
			Circumstances: map[string]string{"override": "none", "unused": "b"},
			Params:        map[string]graphula.Scalar{"risk": graphula.Int(85), "dead": graphula.Int(5)},
		},
	}
	cleanRep, err := client.Omissions(context.Background(), g, explicitRows, graphula.OmissionsOptions{
		Outputs:       []string{"verdict"},
		AbsentOnly:    true,
		FailOnAssumed: true,
	})
	if err != nil {
		t.Fatalf("expected AbsentOnly FailOnAssumed pass, got %v", err)
	}
	if cleanRep.HasUnsafeAssumptions() || !cleanRep.AbsentOnly {
		t.Fatalf("expected clean AbsentOnly report, got %+v", cleanRep)
	}

	// Verify decoded nearest_flip metadata (FlipDistance, Attained) and StrictMissing on empty corpus
	var foundFlip bool
	for _, ch := range rep.Changes {
		if ch.Input == "risk" && ch.Probe == "nearest_flip" {
			foundFlip = true
			if ch.FlipDistance == nil || *ch.FlipDistance != "30" {
				t.Fatalf("expected FlipDistance 30, got %+v", ch.FlipDistance)
			}
			if ch.Attained == nil || !*ch.Attained {
				t.Fatalf("expected Attained=true, got %+v", ch.Attained)
			}
		}
	}
	if !foundFlip {
		t.Fatalf("expected nearest_flip change on risk, got %+v", rep.Changes)
	}

	emptyStrict, err := client.Omissions(context.Background(), g, graphula.Records{}, graphula.OmissionsOptions{
		Outputs:       []string{"verdict"},
		StrictMissing: true,
	})
	if err != nil {
		t.Fatalf("empty StrictMissing Omissions failed: %v", err)
	}
	if !emptyStrict.StrictMissing || emptyStrict.TotalRecords != 0 {
		t.Fatalf("expected StrictMissing=true on empty corpus, got %+v", emptyStrict)
	}

	// Unbounded parameter fails closed with UnprovenInputs + ErrUnsafeAssumptions
	unb := graphula.NewGraph("go-omissions-unb", "Unbounded")
	unb.Param("u", graphula.WithDefault(graphula.Int(0)))
	unb.Node("out", graphula.Const(graphula.Int(1)))
	unbRep, unbErr := client.Omissions(context.Background(), unb, graphula.Records{{ID: "r1"}}, graphula.OmissionsOptions{
		FailOnAssumed: true,
	})
	if !errors.Is(unbErr, graphula.ErrUnsafeAssumptions) {
		t.Fatalf("expected ErrUnsafeAssumptions for unbounded input, got %v", unbErr)
	}
	if unbRep == nil || unbRep.RecordsWithUnproven != 1 || len(unbRep.Items[0].UnprovenInputs) != 1 || unbRep.Items[0].UnprovenInputs[0].Reason != "unbounded" {
		t.Fatalf("expected unproven unbounded input, got %+v", unbRep)
	}
}

func TestSetCircumstances(t *testing.T) {
	client := testClient(t)

	buildPolicy := func(id string, withWAF bool) *graphula.GraphBuilder {
		g := graphula.NewGraph(id, "Go Set Circumstance Policy")
		g.Circumstance("override", []string{"none", "exempt"}, "none")
		g.SetCircumstance("surface", []string{"web", "database", "payment", "personal", "batch"}, []string{"web"})
		args := []graphula.Expr{
			graphula.TagIf(graphula.SetIntersects("surface", "payment", "personal"), "encrypt", "sens"),
			graphula.TagIf(graphula.SetContains("surface", "web", "database"), "segment", "tier"),
			graphula.TagIf(graphula.SetSubset("surface", "web", "batch"), "low_risk", "web_only"),
		}
		if withWAF {
			args = append(args, graphula.TagIf(graphula.SetContains("surface", "web"), "waf", "waf_rule"))
		}
		g.Node("controls", graphula.When(
			graphula.CircumstanceEq("override", "exempt"),
			graphula.Tags("exempt_audit"),
			graphula.SetUnion(args...),
			"exempt_gate",
		))
		return g
	}

	v1 := buildPolicy("go-set-v1", false)
	v2 := buildPolicy("go-set-v2", true)

	// 1. Eval with SetCircumstances
	ev, err := client.Eval(context.Background(), v1, graphula.EvalOptions{
		SetCircumstances: map[string][]string{"surface": {"web", "database", "payment"}},
		Outputs:          []string{"controls"},
	})
	if err != nil {
		t.Fatalf("Eval with SetCircumstances failed: %v", err)
	}
	if len(ev.SetCircumstances["surface"]) != 3 || len(ev.Outputs["controls"].Tags) != 2 {
		t.Fatalf("unexpected Eval result: circs=%+v out=%+v", ev.SetCircumstances, ev.Outputs["controls"])
	}

	// 2. AtlasSet prunes unread "batch"
	atlas, err := client.AtlasSet(context.Background(), v1, graphula.AtlasSetOptions{
		Axis:    "surface",
		Outputs: []string{"controls"},
	})
	if err != nil {
		t.Fatalf("AtlasSet failed: %v", err)
	}
	if atlas.AxisKind != "set" || len(atlas.PrunedMembers) != 1 || atlas.PrunedMembers[0] != "batch" {
		t.Fatalf("expected pruned_members=[batch], got %+v", atlas)
	}

	// 3. TransitionSet v1 -> v2
	tr, err := client.TransitionSet(context.Background(), v1, v2, graphula.TransitionSetOptions{
		Axis:    "surface",
		Outputs: []string{"controls"},
	})
	if err != nil {
		t.Fatalf("TransitionSet failed: %v", err)
	}
	if tr.ChangedFraction != "0.5" {
		t.Fatalf("expected changed_fraction 0.5, got %+v", tr)
	}

	// 4. Batch --compare with Record.SetCircumstances
	rows := graphula.Records{
		{ID: "svc-web", SetCircumstances: map[string][]string{"surface": {"web", "payment"}}},
		{ID: "svc-db", SetCircumstances: map[string][]string{"surface": {"database"}}},
	}
	brep, err := client.Batch(context.Background(), v1, rows, graphula.BatchOptions{
		Compare: v2,
		Outputs: []string{"controls"},
	})
	if err != nil {
		t.Fatalf("Batch compare on set records failed: %v", err)
	}
	if brep.DriftedRecords != 1 {
		t.Fatalf("expected 1 drifted record, got %+v", brep)
	}

	// 5. RankAxes surfaces SetAxes
	rk, err := client.RankAxes(context.Background(), v1, graphula.RankAxesOptions{
		SetCircumstances: map[string][]string{"surface": {"web"}},
		Outputs:          []string{"controls"},
	})
	if err != nil {
		t.Fatalf("RankAxes failed: %v", err)
	}
	if len(rk.SetAxes) != 1 || rk.SetAxes[0].MinFlipDistance == nil || *rk.SetAxes[0].MinFlipDistance != 1 {
		t.Fatalf("expected SetAxes with min_flip_distance=1, got %+v", rk.SetAxes)
	}

	// 6. FlipSet finds minimal edit (+database) and handles infeasible exit 2 cleanly
	fl, err := client.FlipSet(context.Background(), v1, graphula.FlipSetOptions{
		Axis:             "surface",
		SetCircumstances: map[string][]string{"surface": {"web"}},
		Targets:          []string{"controls~segment"},
		Outputs:          []string{"controls"},
	})
	if err != nil {
		t.Fatalf("FlipSet failed: %v", err)
	}
	if fl.Best == nil || fl.Best.Distance != 1 || len(fl.Best.Add) != 1 || fl.Best.Add[0] != "database" {
		t.Fatalf("expected minimal edit +database, got %+v", fl)
	}

	infeas, err := client.FlipSet(context.Background(), v1, graphula.FlipSetOptions{
		Axis:          "surface",
		Circumstances: map[string]string{"override": "exempt"},
		Targets:       []string{"controls~segment"},
	})
	if err != nil {
		t.Fatalf("infeasible FlipSet should not error: %v", err)
	}
	if infeas.Best != nil {
		t.Fatalf("expected nil Best on infeasible FlipSet, got %+v", infeas.Best)
	}
}

func TestCircumstanceDefJSONRoundTrip(t *testing.T) {
	// Scalar + set (non-empty and empty) round-trip through Graph JSON.
	g := graphula.NewGraph("roundtrip-circs", "Roundtrip Circumstances")
	g.Circumstance("tier", []string{"a", "b"}, "a")
	g.SetCircumstance("tags_nonempty", []string{"x", "y"}, []string{"x"})
	g.SetCircumstance("tags_empty", []string{"x", "y"}, []string{})
	g.SetCircumstance("tags_required", []string{"x", "y"}, nil)
	g.Node("out", graphula.Sym("ok"))

	doc, err := g.Build()
	if err != nil {
		t.Fatalf("Build failed: %v", err)
	}
	raw, err := json.Marshal(doc)
	if err != nil {
		t.Fatalf("Marshal Graph failed: %v", err)
	}
	var decoded graphula.Graph
	if err := json.Unmarshal(raw, &decoded); err != nil {
		t.Fatalf("Unmarshal Graph failed: %v", err)
	}
	if len(decoded.Circumstances) != 4 {
		t.Fatalf("expected 4 circumstances, got %d", len(decoded.Circumstances))
	}
	if decoded.Circumstances[0].Default != "a" || decoded.Circumstances[0].DefaultSet != nil {
		t.Fatalf("scalar round-trip mismatch: %+v", decoded.Circumstances[0])
	}
	if decoded.Circumstances[1].Kind != "set" || len(decoded.Circumstances[1].DefaultSet) != 1 || decoded.Circumstances[1].DefaultSet[0] != "x" {
		t.Fatalf("non-empty set default mismatch: %+v", decoded.Circumstances[1])
	}
	if decoded.Circumstances[2].Kind != "set" || decoded.Circumstances[2].DefaultSet == nil || len(decoded.Circumstances[2].DefaultSet) != 0 {
		t.Fatalf("empty set default mismatch: %+v", decoded.Circumstances[2])
	}
	if decoded.Circumstances[3].Kind != "set" || decoded.Circumstances[3].DefaultSet != nil {
		t.Fatalf("omitted set default mismatch: %+v", decoded.Circumstances[3])
	}

	// Mismatched Default / DefaultSet must fail closed at MarshalJSON.
	badSet := graphula.CircumstanceDef{Name: "s", Kind: "set", Values: []string{"a"}, Default: "a"}
	if _, err := json.Marshal(badSet); err == nil {
		t.Fatalf("expected error marshaling set CircumstanceDef with scalar Default")
	}
	badScalar := graphula.CircumstanceDef{Name: "s", Values: []string{"a"}, DefaultSet: []string{"a"}}
	if _, err := json.Marshal(badScalar); err == nil {
		t.Fatalf("expected error marshaling scalar CircumstanceDef with DefaultSet")
	}
}

func TestReportJSONMarshalPreservesCircumstances(t *testing.T) {
	client := testClient(t)
	ctx := context.Background()

	g := graphula.NewGraph("marshal-reports", "Marshal Reports")
	x := g.Param("x", graphula.WithRange(graphula.Int(0), graphula.Int(10)), graphula.WithDefault(graphula.Int(5)))
	y := g.Param("y", graphula.WithRange(graphula.Int(0), graphula.Int(10)), graphula.WithDefault(graphula.Int(5)))
	g.Circumstance("mode", []string{"std", "strict"}, "std")
	g.SetCircumstance("flags", []string{"a", "b"}, []string{"a"})
	g.Node("score", graphula.When(
		graphula.SetContains("flags", "a"),
		x.Add(y),
		graphula.Const(graphula.Int(0)),
	))

	// PointEval round-trip
	ev, err := client.Eval(ctx, g, graphula.EvalOptions{
		Circumstances:    map[string]string{"mode": "strict"},
		SetCircumstances: map[string][]string{"flags": {"a", "b"}},
		Outputs:          []string{"score"},
	})
	if err != nil {
		t.Fatalf("Eval failed: %v", err)
	}
	rawEv, err := json.Marshal(ev)
	if err != nil {
		t.Fatalf("Marshal PointEval failed: %v", err)
	}
	var ev2 graphula.PointEval
	if err := json.Unmarshal(rawEv, &ev2); err != nil {
		t.Fatalf("Unmarshal PointEval failed: %v", err)
	}
	if ev2.Circumstances["mode"] != "strict" || len(ev2.SetCircumstances["flags"]) != 2 {
		t.Fatalf("PointEval lost circumstances across marshal/unmarshal: %+v / %+v", ev2.Circumstances, ev2.SetCircumstances)
	}

	// Atlas round-trip
	a1, err := client.Atlas(ctx, g, graphula.AtlasOptions{
		Axis:             "x",
		Circumstances:    map[string]string{"mode": "strict"},
		SetCircumstances: map[string][]string{"flags": {"a"}},
		Outputs:          []string{"score"},
	})
	if err != nil {
		t.Fatalf("Atlas failed: %v", err)
	}
	rawA1, err := json.Marshal(a1)
	if err != nil {
		t.Fatalf("Marshal Atlas failed: %v", err)
	}
	var a1b graphula.Atlas
	if err := json.Unmarshal(rawA1, &a1b); err != nil {
		t.Fatalf("Unmarshal Atlas failed: %v", err)
	}
	if a1b.Circumstances["mode"] != "strict" || len(a1b.SetCircumstances["flags"]) != 1 {
		t.Fatalf("Atlas lost circumstances: %+v / %+v", a1b.Circumstances, a1b.SetCircumstances)
	}

	// Atlas2D round-trip
	a2, err := client.Atlas2D(ctx, g, graphula.Atlas2DOptions{
		AxisX:            "x",
		AxisY:            "y",
		Circumstances:    map[string]string{"mode": "strict"},
		SetCircumstances: map[string][]string{"flags": {}},
		Outputs:          []string{"score"},
	})
	if err != nil {
		t.Fatalf("Atlas2D failed: %v", err)
	}
	rawA2, err := json.Marshal(a2)
	if err != nil {
		t.Fatalf("Marshal Atlas2D failed: %v", err)
	}
	var a2b graphula.Atlas2D
	if err := json.Unmarshal(rawA2, &a2b); err != nil {
		t.Fatalf("Unmarshal Atlas2D failed: %v", err)
	}
	if a2b.Circumstances["mode"] != "strict" || a2b.SetCircumstances["flags"] == nil || len(a2b.SetCircumstances["flags"]) != 0 {
		t.Fatalf("Atlas2D lost circumstances: %+v / %+v", a2b.Circumstances, a2b.SetCircumstances)
	}

	// SetAtlas round-trip
	sa, err := client.AtlasSet(ctx, g, graphula.AtlasSetOptions{
		Axis:          "flags",
		Circumstances: map[string]string{"mode": "strict"},
		Outputs:       []string{"score"},
	})
	if err != nil {
		t.Fatalf("AtlasSet failed: %v", err)
	}
	rawSA, err := json.Marshal(sa)
	if err != nil {
		t.Fatalf("Marshal SetAtlas failed: %v", err)
	}
	var sab graphula.SetAtlas
	if err := json.Unmarshal(rawSA, &sab); err != nil {
		t.Fatalf("Unmarshal SetAtlas failed: %v", err)
	}
	if sab.Circumstances["mode"] != "strict" {
		t.Fatalf("SetAtlas lost circumstances: %+v", sab.Circumstances)
	}

	// Record collision must fail closed.
	badRec := graphula.Record{
		ID:               "dup",
		Circumstances:    map[string]string{"flags": "a"},
		SetCircumstances: map[string][]string{"flags": {"a"}},
	}
	if _, err := json.Marshal(badRec); err == nil {
		t.Fatalf("expected error on Record scalar+set circumstance key collision")
	}
}

func TestSetCircumstanceSentinelAndMixedCommands(t *testing.T) {
	client := testClient(t)
	ctx := context.Background()

	// Graph whose declared universe does NOT contain "[]", "missing", or " web ".
	g := graphula.NewGraph("sentinel-check", "Sentinel Check")
	x := g.Param("x", graphula.WithRange(graphula.Int(0), graphula.Int(100)), graphula.WithDefault(graphula.Int(50)))
	g.SetCircumstance("surface", []string{"web", "db"}, nil) // required, no default
	g.Node("verdict", graphula.When(
		graphula.SetContains("surface", "web").And(x.Ge(graphula.Const(graphula.Int(40)))),
		graphula.Sym("allow"),
		graphula.Sym("deny"),
	))

	// Undeclared sentinel values and whitespace-padded values must fail closed in Client.Eval.
	for _, bad := range [][]string{{"[]"}, {"{}"}, {""}, {"missing"}, {"null"}, {" web "}} {
		if _, err := client.Eval(ctx, g, graphula.EvalOptions{
			SetCircumstances: map[string][]string{"surface": bad},
			Outputs:          []string{"verdict"},
		}); err == nil {
			t.Fatalf("Eval unexpectedly accepted undeclared SetCircumstances %q", bad)
		}
	}

	// Graph where literal "[]" IS a declared member: empty slice must evaluate as empty set, NOT {"[]"}.
	gLit := graphula.NewGraph("literal-brackets", "Literal Brackets")
	gLit.SetCircumstance("surface", []string{"[]", "web"}, nil)
	gLit.Node("has_brackets", graphula.When(
		graphula.SetContains("surface", "[]"),
		graphula.Sym("yes"),
		graphula.Sym("no"),
	))
	evEmpty, err := client.Eval(ctx, gLit, graphula.EvalOptions{
		SetCircumstances: map[string][]string{"surface": {}},
		Outputs:          []string{"has_brackets"},
	})
	if err != nil {
		t.Fatalf("Eval with empty set on literal-brackets graph failed: %v", err)
	}
	if evEmpty.Outputs["has_brackets"].Sym != "no" {
		t.Fatalf("empty set misparsed as literal [\"[]\"]: got %+v", evEmpty.Outputs["has_brackets"])
	}
	evLit, err := client.Eval(ctx, gLit, graphula.EvalOptions{
		SetCircumstances: map[string][]string{"surface": {"[]"}},
		Outputs:          []string{"has_brackets"},
	})
	if err != nil {
		t.Fatalf("Eval with literal [\"[]\"] failed: %v", err)
	}
	if evLit.Outputs["has_brackets"].Sym != "yes" {
		t.Fatalf("literal [\"[]\"] did not match: got %+v", evLit.Outputs["has_brackets"])
	}

	// Mixed graph numeric Atlas & Diff supply required set circumstance via SetCircumstances.
	a, err := client.Atlas(ctx, g, graphula.AtlasOptions{
		Axis:             "x",
		SetCircumstances: map[string][]string{"surface": {"web"}},
		Outputs:          []string{"verdict"},
	})
	if err != nil {
		t.Fatalf("Atlas on mixed graph with SetCircumstances failed: %v", err)
	}
	if len(a.Regimes) != 2 {
		t.Fatalf("expected 2 numeric regimes when surface=[web], got %d", len(a.Regimes))
	}

	diff, err := client.Diff(ctx, g, graphula.DiffOptions{
		ASetCircumstances: map[string][]string{"surface": {"web"}},
		BSetCircumstances: map[string][]string{"surface": {"db"}},
		Outputs:           []string{"verdict"},
	})
	if err != nil {
		t.Fatalf("Diff with ASetCircumstances/BSetCircumstances failed: %v", err)
	}
	if diff.A.Outputs["verdict"].Sym != "allow" || diff.B.Outputs["verdict"].Sym != "deny" {
		t.Fatalf("unexpected Diff verdicts: A=%+v B=%+v", diff.A.Outputs["verdict"], diff.B.Outputs["verdict"])
	}
}

func TestExportHTML3DAndTune2D3D(t *testing.T) {
	client := testClient(t)
	ctx := context.Background()

	derived := filepath.Join("..", "..", "fixtures", "derived-categorization.json")
	html, err := client.ExportHTML(ctx, graphula.GraphFile(derived), graphula.ExportHTMLOptions{
		AxisX:   "anomaly_score",
		AxisY:   "trust_score",
		ThreeD:  true,
		ZOutput: "composite_risk",
		Outputs: []string{"verdict"},
	})
	if err != nil {
		t.Fatalf("ExportHTML 3D failed: %v", err)
	}
	if strings.Contains(html, "http://") || strings.Contains(html, "https://") {
		t.Fatalf("3D ExportHTML unexpectedly contains external URL")
	}
	if !strings.Contains(html, `"mode":"atlas2d_3d"`) || !strings.Contains(html, "#version 300 es") {
		t.Fatalf("3D ExportHTML missing WebGL2 3D markers")
	}

	// Negative option validation
	if _, err := client.ExportHTML(ctx, graphula.GraphFile(derived), graphula.ExportHTMLOptions{
		Axis:   "anomaly_score",
		ThreeD: true,
	}); err == nil {
		t.Fatalf("expected error for ThreeD in 1D mode")
	}
	if _, err := client.ExportHTML(ctx, graphula.GraphFile(derived), graphula.ExportHTMLOptions{
		AxisX:   "anomaly_score",
		AxisY:   "trust_score",
		ZOutput: "composite_risk",
	}); err == nil {
		t.Fatalf("expected error for ZOutput without ThreeD")
	}

	// Tune2D --html-3d
	brand := filepath.Join("..", "..", "fixtures", "brand-impersonation.json")
	brandJSONL := filepath.Join("..", "..", "fixtures", "brand-impersonation-labeled.jsonl")
	out3D := filepath.Join(t.TempDir(), "tune2d-3d.html")
	if _, err := client.Tune2D(ctx, graphula.GraphFile(brand), graphula.JSONLFile(brandJSONL), graphula.Tune2DOptions{
		ParamX:    "impersonation_threshold",
		ParamY:    "visual_weight",
		Output:    "verdict",
		Positive:  "impersonation",
		HTML3DOut: out3D,
	}); err != nil {
		t.Fatalf("Tune2D HTML3DOut failed: %v", err)
	}
	raw, err := os.ReadFile(out3D)
	if err != nil {
		t.Fatalf("read tune2d-3d.html: %v", err)
	}
	content := string(raw)
	if strings.Contains(content, "http://") || strings.Contains(content, "https://") {
		t.Fatalf("Tune2D 3D HTML unexpectedly contains external URL")
	}
	if !strings.Contains(content, `"mode":"tune2d_3d"`) || !strings.Contains(content, "#version 300 es") {
		t.Fatalf("Tune2D 3D HTML missing WebGL2 3D markers")
	}
}

func TestClientLocalCellAndStepWall(t *testing.T) {
	client := testClient(t)
	ctx := context.Background()
	derived := filepath.Join("..", "..", "fixtures", "derived-categorization.json")

	// 1. Full local-cell report across multi-D active axes
	rep, err := client.LocalCell(ctx, graphula.GraphFile(derived), graphula.LocalCellOptions{
		Axes: []string{"anomaly_score", "trust_score", "entity_age_days"},
		Params: map[string]graphula.Scalar{
			"anomaly_score":   graphula.Int(40),
			"trust_score":     graphula.Int(60),
			"entity_age_days": graphula.Int(30),
		},
		Outputs: []string{"verdict"},
	})
	if err != nil {
		t.Fatalf("LocalCell failed: %v", err)
	}
	if rep.Kind != "local_cell" || rep.Dimension != 3 || !strings.HasPrefix(rep.CellID, "sha256:") {
		t.Fatalf("unexpected LocalCell header: kind=%q dim=%d cell_id=%q", rep.Kind, rep.Dimension, rep.CellID)
	}
	if rep.WallCount == 0 || len(rep.Walls) != rep.WallCount {
		t.Fatalf("expected non-empty walls, got count=%d len=%d", rep.WallCount, len(rep.Walls))
	}
	if len(rep.AxisReaches) != 3 {
		t.Fatalf("expected 3 axis_reaches entries, got %d", len(rep.AxisReaches))
	}
	if rep.SolidCore.LinfRadius == nil {
		t.Fatalf("expected finite solid_core linf_radius")
	}
	verdictOut, ok := rep.Outputs["verdict"]
	if !ok || verdictOut.Value.Status != "determined" || verdictOut.Value.Type != "sym" || verdictOut.Value.Sym == "" || verdictOut.Value.Value != "" {
		t.Fatalf("expected sym LocalCell output decoded into Value.Sym (not Value.Value), got %+v", verdictOut.Value)
	}

	// 2. Compact wire mode preserves exact cell_id and solid_core while omitting dense axis_reaches
	compactRep, err := client.LocalCell(ctx, graphula.GraphFile(derived), graphula.LocalCellOptions{
		Axes: []string{"anomaly_score", "trust_score", "entity_age_days"},
		Params: map[string]graphula.Scalar{
			"anomaly_score":   graphula.Int(40),
			"trust_score":     graphula.Int(60),
			"entity_age_days": graphula.Int(30),
		},
		Outputs: []string{"verdict"},
		Compact: true,
	})
	if err != nil {
		t.Fatalf("LocalCell compact failed: %v", err)
	}
	if compactRep.CellID != rep.CellID {
		t.Fatalf("compact cell_id %q != full cell_id %q", compactRep.CellID, rep.CellID)
	}
	if len(compactRep.AxisReaches) != 0 {
		t.Fatalf("compact mode should omit axis_reaches, got %d", len(compactRep.AxisReaches))
	}

	// 3. 1-hop step across the first non-param-bound policy wall
	policyWall := -1
	for _, w := range rep.Walls {
		if !w.IsParamBound {
			policyWall = w.ID
			break
		}
	}
	if policyWall < 0 {
		t.Fatalf("expected at least one policy wall in derived-categorization")
	}
	step, err := client.LocalCellStep(ctx, graphula.GraphFile(derived), graphula.LocalCellStepOptions{
		LocalCellOptions: graphula.LocalCellOptions{
			Axes: []string{"anomaly_score", "trust_score", "entity_age_days"},
			Params: map[string]graphula.Scalar{
				"anomaly_score":   graphula.Int(40),
				"trust_score":     graphula.Int(60),
				"entity_age_days": graphula.Int(30),
			},
			Outputs: []string{"verdict"},
		},
		WallID: policyWall,
	})
	if err != nil {
		t.Fatalf("LocalCellStep failed: %v", err)
	}
	if step.Kind != "local_cell_step" || step.FromCellID != rep.CellID || step.SameCell {
		t.Fatalf("unexpected LocalCellStep: kind=%q same=%v from=%q to=%q", step.Kind, step.SameCell, step.FromCellID, step.ToCellID)
	}

	// 4. Negative validation fails closed
	if _, err := client.LocalCellStep(ctx, graphula.GraphFile(derived), graphula.LocalCellStepOptions{WallID: -1}); err == nil {
		t.Fatalf("expected error for negative WallID")
	}
	if _, err := client.LocalCellStep(ctx, graphula.GraphFile(derived), graphula.LocalCellStepOptions{
		LocalCellOptions: graphula.LocalCellOptions{Compact: true},
		WallID:           0,
	}); err == nil {
		t.Fatalf("expected error for Compact combined with LocalCellStep")
	}
}

func TestClientSetLocalCellExplainCliffsAndBatchStream(t *testing.T) {
	client := testClient(t)
	ctx := context.Background()

	// Pure-set graph with BOTH sym and set-typed outputs.
	setGraphJSON := []byte(`{
	  "schema": "graphula/v1",
	  "id": "go-set-sdk-test",
	  "title": "Go Set SDK Parity Test",
	  "circumstances": [
	    {"name": "surface", "kind": "set", "values": ["web", "db", "admin"], "default": ["web"]}
	  ],
	  "params": [],
	  "nodes": [
	    {
	      "id": "controls",
	      "expr": {
	        "op": "set_union",
	        "args": [
	          {"op": "tag_if", "label": "web_tag", "cond": {"op": "set_contains", "name": "surface", "values": ["web"]}, "tag": "waf"},
	          {"op": "tag_if", "label": "db_tag", "cond": {"op": "set_contains", "name": "surface", "values": ["db"]}, "tag": "encrypt"}
	        ]
	      }
	    },
	    {
	      "id": "tier",
	      "expr": {
	        "op": "when",
	        "label": "db_gate",
	        "cond": {"op": "set_contains", "name": "surface", "values": ["db"]},
	        "then": {"op": "sym", "value": "strict"},
	        "else": {"op": "sym", "value": "standard"}
	      }
	    }
	  ]
	}`)

	// 1. LocalCell decodes set-typed output into Value.Tags and sym into Value.Sym; pure-set unbounded=false.
	lc, err := client.LocalCell(ctx, graphula.GraphJSON(setGraphJSON), graphula.LocalCellOptions{
		Axes:             []string{"surface"},
		SetCircumstances: map[string][]string{"surface": {"web", "db"}},
		Outputs:          []string{"controls", "tier"},
	})
	if err != nil {
		t.Fatalf("LocalCell pure-set failed: %v", err)
	}
	if lc.Dimension != 0 || len(lc.ActiveSetAxes) != 1 || lc.ActiveSetAxes[0] != "surface" {
		t.Fatalf("unexpected pure-set LocalCell axes: dim=%d set_axes=%v", lc.Dimension, lc.ActiveSetAxes)
	}
	if lc.SolidCore.Unbounded {
		t.Fatalf("pure-set LocalCell must not report solid_core.unbounded=true")
	}
	ctrlOut := lc.Outputs["controls"].Value
	if ctrlOut.Type != "set" || len(ctrlOut.Tags) != 2 || ctrlOut.Value != "" {
		t.Fatalf("expected set LocalCell output in Value.Tags, got %+v", ctrlOut)
	}
	tierOut := lc.Outputs["tier"].Value
	if tierOut.Type != "sym" || tierOut.Sym != "strict" || tierOut.Value != "" {
		t.Fatalf("expected sym LocalCell output in Value.Sym, got %+v", tierOut)
	}
	rawRoundTrip, err := json.Marshal(lc)
	if err != nil {
		t.Fatalf("Marshal LocalCellReport failed: %v", err)
	}
	var lcDecoded graphula.LocalCellReport
	if err := json.Unmarshal(rawRoundTrip, &lcDecoded); err != nil {
		t.Fatalf("Unmarshal LocalCellReport round-trip failed: %v", err)
	}
	if len(lcDecoded.SetCircumstances["surface"]) != 2 {
		t.Fatalf("LocalCellReport MarshalJSON lost SetCircumstances: %+v", lcDecoded.SetCircumstances)
	}

	// 2. Explain decodes SetAxes and SetRecommendation.
	exp, err := client.Explain(ctx, graphula.GraphJSON(setGraphJSON), graphula.ExplainOptions{
		SetCircumstances: map[string][]string{"surface": {"web"}},
		Outputs:          []string{"tier"},
		Targets:          []string{"tier==strict"},
	})
	if err != nil {
		t.Fatalf("Explain set graph failed: %v", err)
	}
	if exp.Stability != "borderline" || len(exp.SetAxes) != 1 || exp.SetRecommendation == nil || exp.SetRecommendation.Distance != 1 {
		t.Fatalf("unexpected Explain set fields: stability=%q set_axes=%d rec=%+v", exp.Stability, len(exp.SetAxes), exp.SetRecommendation)
	}

	// 3. CliffsSet decodes boundaries and --at proximity.
	cs, err := client.CliffsSet(ctx, graphula.GraphJSON(setGraphJSON), graphula.CliffsSetOptions{
		Axis:    "surface",
		At:      []string{"web"},
		HasAt:   true,
		Outputs: []string{"tier"},
	})
	if err != nil {
		t.Fatalf("CliffsSet failed: %v", err)
	}
	if cs.AxisKind != "set" || cs.Proximity == nil || cs.Proximity.MinFlipDistance == nil || *cs.Proximity.MinFlipDistance != 1 {
		t.Fatalf("unexpected CliffsSet result: %+v", cs)
	}

	// 4. Batch with Jobs=4 and BatchStream (--jsonl) agree with Batch.
	webCat := filepath.Join("..", "..", "fixtures", "web-categorization.json")
	jsonlPayload := "{\"id\":\"r1\",\"params\":{\"lexical_entropy\":\"20\",\"brand_similarity\":\"10\",\"script_obfuscation\":\"5\"}}\n" +
		"{\"id\":\"r2\",\"params\":{\"lexical_entropy\":\"85\",\"brand_similarity\":\"90\",\"script_obfuscation\":\"80\"}}\n" +
		"{\"id\":\"r3\",\"params\":{\"lexical_entropy\":\"55\",\"brand_similarity\":\"50\",\"script_obfuscation\":\"40\"}}\n"
	docRep, err := client.Batch(ctx, graphula.GraphFile(webCat), graphula.JSONLReader(strings.NewReader(jsonlPayload)), graphula.BatchOptions{Jobs: 4})
	if err != nil {
		t.Fatalf("Batch Jobs=4 failed: %v", err)
	}
	var streamed []graphula.BatchItem
	sum, err := client.BatchStream(ctx, graphula.GraphFile(webCat), graphula.JSONLReader(strings.NewReader(jsonlPayload)), graphula.BatchOptions{Jobs: 4}, func(it graphula.BatchItem) error {
		streamed = append(streamed, it)
		return nil
	})
	if err != nil {
		t.Fatalf("BatchStream failed: %v", err)
	}
	if sum.TotalRecords != docRep.TotalRecords || len(streamed) != len(docRep.Items) {
		t.Fatalf("BatchStream mismatch: summary=%+v items=%d vs doc=%d", sum, len(streamed), len(docRep.Items))
	}

	// 5. Atlas2DRegime preserves optional EdgeStrict across JSON round-trip.
	reg := graphula.Atlas2DRegime{
		Index:      0,
		Vertices:   []graphula.Point2D{{X: "0", Y: "0"}, {X: "10", Y: "0"}, {X: "10", Y: "10"}},
		EdgeStrict: []bool{false, true, false},
	}
	b, err := json.Marshal(reg)
	if err != nil {
		t.Fatalf("marshal Atlas2DRegime: %v", err)
	}
	var regBack graphula.Atlas2DRegime
	if err := json.Unmarshal(b, &regBack); err != nil {
		t.Fatalf("unmarshal Atlas2DRegime: %v", err)
	}
	if len(regBack.EdgeStrict) != 3 || !regBack.EdgeStrict[1] || regBack.EdgeStrict[0] {
		t.Fatalf("Atlas2DRegime EdgeStrict lost on round-trip: %+v", regBack.EdgeStrict)
	}

	// 6. FiredOnly across Eval, Batch, and BatchStream omits :off tag branches.
	derivedCat := filepath.Join("..", "..", "fixtures", "derived-categorization.json")
	evFull, err := client.Eval(ctx, graphula.GraphFile(derivedCat), graphula.EvalOptions{
		Params:  map[string]graphula.Scalar{"anomaly_score": "20", "trust_score": "80"},
		Outputs: []string{"derived_tags", "verdict"},
	})
	if err != nil {
		t.Fatalf("Eval full failed: %v", err)
	}
	evSparse, err := client.Eval(ctx, graphula.GraphFile(derivedCat), graphula.EvalOptions{
		Params:    map[string]graphula.Scalar{"anomaly_score": "20", "trust_score": "80"},
		Outputs:   []string{"derived_tags", "verdict"},
		FiredOnly: true,
	})
	if err != nil {
		t.Fatalf("Eval FiredOnly failed: %v", err)
	}
	if len(evSparse.ActiveBranches) >= len(evFull.ActiveBranches) {
		t.Fatalf("expected FiredOnly branches (%d) < full (%d)", len(evSparse.ActiveBranches), len(evFull.ActiveBranches))
	}
	for _, b := range evSparse.ActiveBranches {
		if strings.HasSuffix(b, ":off") {
			t.Fatalf("Eval FiredOnly emitted :off branch %q", b)
		}
	}
	dcJSONL := "{\"id\":\"r1\",\"params\":{\"anomaly_score\":\"20\",\"trust_score\":\"80\"}}\n"
	var sparseStream []graphula.BatchItem
	_, err = client.BatchStream(ctx, graphula.GraphFile(derivedCat), graphula.JSONLReader(strings.NewReader(dcJSONL)), graphula.BatchOptions{
		Outputs:   []string{"derived_tags", "verdict"},
		FiredOnly: true,
		Jobs:      2,
	}, func(it graphula.BatchItem) error {
		sparseStream = append(sparseStream, it)
		return nil
	})
	if err != nil {
		t.Fatalf("BatchStream FiredOnly failed: %v", err)
	}
	if len(sparseStream) != 1 || len(sparseStream[0].ActiveBranches) != len(evSparse.ActiveBranches) {
		t.Fatalf("BatchStream FiredOnly mismatch: %+v vs %+v", sparseStream, evSparse.ActiveBranches)
	}

	// 7. Tune2D MaxBorderRecords and AllBorderRecords decode ChangesCount and cap Changes.
	biGraph := filepath.Join("..", "..", "fixtures", "brand-impersonation.json")
	biRecs := filepath.Join("..", "..", "fixtures", "brand-impersonation-labeled.jsonl")
	cap2 := 2
	t2Cap, err := client.Tune2D(ctx, graphula.GraphFile(biGraph), graphula.JSONLFile(biRecs), graphula.Tune2DOptions{
		ParamX:           "lexical_similarity",
		ParamY:           "domain_age_days",
		Output:           "verdict",
		Positive:         "impersonation",
		Objective:        graphula.ObjectivePrecision,
		MaxBorderRecords: &cap2,
	})
	if err != nil {
		t.Fatalf("Tune2D MaxBorderRecords=2 failed: %v", err)
	}
	if t2Cap.MaxBorderRecords == nil || *t2Cap.MaxBorderRecords != 2 || t2Cap.BestRegion == nil || len(t2Cap.BestRegion.Boundaries) == 0 {
		t.Fatalf("unexpected Tune2D capped border report: cap=%v best=%+v", t2Cap.MaxBorderRecords, t2Cap.BestRegion)
	}
	for _, b := range t2Cap.BestRegion.Boundaries {
		if len(b.Changes) > 2 || b.ChangesCount < len(b.Changes) {
			t.Fatalf("border cap violated: changes=%d changes_count=%d", len(b.Changes), b.ChangesCount)
		}
	}
	t2All, err := client.Tune2D(ctx, graphula.GraphFile(biGraph), graphula.JSONLFile(biRecs), graphula.Tune2DOptions{
		ParamX:           "lexical_similarity",
		ParamY:           "domain_age_days",
		Output:           "verdict",
		Positive:         "impersonation",
		Objective:        graphula.ObjectivePrecision,
		AllBorderRecords: true,
	})
	if err != nil {
		t.Fatalf("Tune2D AllBorderRecords failed: %v", err)
	}
	if t2All.MaxBorderRecords != nil || t2All.BestRegion == nil {
		t.Fatalf("expected nil MaxBorderRecords for AllBorderRecords=true, got %v", t2All.MaxBorderRecords)
	}
	for _, b := range t2All.BestRegion.Boundaries {
		if b.ChangesCount != len(b.Changes) {
			t.Fatalf("expected full border list under AllBorderRecords, got %d of %d", len(b.Changes), b.ChangesCount)
		}
	}
}
