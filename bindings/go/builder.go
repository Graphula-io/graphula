package graphula

import (
	"encoding/json"
	"fmt"
	"strings"
)

// Graph is an immutable, validated graphula/v1 formula graph document ready to
// serialize to JSON or pass to any Client method.
type Graph struct {
	Schema        string            `json:"schema"`
	ID            string            `json:"id"`
	Title         string            `json:"title"`
	Description   string            `json:"description,omitempty"`
	Domain        string            `json:"domain,omitempty"`
	Params        []ParamDef        `json:"params"`
	Circumstances []CircumstanceDef `json:"circumstances"`
	Nodes         []NodeDef         `json:"nodes"`
}

// JSON returns the canonical compact JSON encoding of g.
func (g *Graph) JSON() ([]byte, error) {
	if g == nil {
		return nil, fmt.Errorf("graphula: nil graph")
	}
	return json.Marshal(g)
}

// PrettyJSON returns an indented JSON encoding of g.
func (g *Graph) PrettyJSON() ([]byte, error) {
	if g == nil {
		return nil, fmt.Errorf("graphula: nil graph")
	}
	return json.MarshalIndent(g, "", "  ")
}

// ParamDef declares a continuous exact-rational parameter in graphula/v1.
type ParamDef struct {
	Name    string  `json:"name"`
	Unit    string  `json:"unit,omitempty"`
	Min     *Scalar `json:"min,omitempty"`
	Max     *Scalar `json:"max,omitempty"`
	Default *Scalar `json:"default,omitempty"`
}

// CircumstanceDef declares a finite-domain categorical input (scalar or set) in graphula/v1.
type CircumstanceDef struct {
	Name       string   `json:"name"`
	Kind       string   `json:"kind,omitempty"`
	Values     []string `json:"values"`
	Default    string   `json:"default,omitempty"`
	DefaultSet []string `json:"-"`
}

// MarshalJSON encodes CircumstanceDef into graphula/v1 JSON, preserving scalar defaults
// and emitting array defaults (including empty arrays) when Kind == "set".
func (c CircumstanceDef) MarshalJSON() ([]byte, error) {
	if c.Kind == "set" && c.Default != "" {
		return nil, fmt.Errorf("graphula: set circumstance %q cannot specify scalar Default", c.Name)
	}
	if c.Kind != "set" && c.DefaultSet != nil {
		return nil, fmt.Errorf("graphula: scalar circumstance %q cannot specify DefaultSet", c.Name)
	}
	wire := map[string]any{
		"name":   c.Name,
		"values": c.Values,
	}
	if c.Kind != "" {
		wire["kind"] = c.Kind
	}
	if c.Kind == "set" {
		if c.DefaultSet != nil {
			wire["default"] = c.DefaultSet
		}
	} else if c.Default != "" {
		wire["default"] = c.Default
	}
	return json.Marshal(wire)
}

// UnmarshalJSON decodes graphula/v1 circumstance definitions, routing string defaults to
// Default and array defaults (including empty arrays) to DefaultSet.
func (c *CircumstanceDef) UnmarshalJSON(data []byte) error {
	var raw struct {
		Name       string          `json:"name"`
		Kind       string          `json:"kind,omitempty"`
		Values     []string        `json:"values"`
		RawDefault json.RawMessage `json:"default,omitempty"`
	}
	if err := json.Unmarshal(data, &raw); err != nil {
		return err
	}
	c.Name = raw.Name
	c.Kind = raw.Kind
	c.Values = raw.Values
	c.Default = ""
	c.DefaultSet = nil

	trimmed := strings.TrimSpace(string(raw.RawDefault))
	if trimmed == "" || trimmed == "null" {
		return nil
	}
	if strings.HasPrefix(trimmed, "[") {
		if c.Kind != "set" {
			return fmt.Errorf("graphula: circumstance %q has array default without kind \"set\"", c.Name)
		}
		var arr []string
		if err := json.Unmarshal(raw.RawDefault, &arr); err != nil {
			return fmt.Errorf("graphula: circumstance %q default array: %w", c.Name, err)
		}
		if arr == nil {
			arr = []string{}
		}
		c.DefaultSet = arr
		return nil
	}
	if strings.HasPrefix(trimmed, "\"") {
		if c.Kind == "set" {
			return fmt.Errorf("graphula: set circumstance %q cannot have string default", c.Name)
		}
		var s string
		if err := json.Unmarshal(raw.RawDefault, &s); err != nil {
			return fmt.Errorf("graphula: circumstance %q default string: %w", c.Name, err)
		}
		c.Default = s
		return nil
	}
	return fmt.Errorf("graphula: circumstance %q default must be a string, array of strings, or null", c.Name)
}

// NodeDef declares one named formula node in a graphula/v1 DAG.
type NodeDef struct {
	ID          string          `json:"id"`
	Description string          `json:"description,omitempty"`
	Citations   []string        `json:"citations,omitempty"`
	Expr        json.RawMessage `json:"expr"`
}

// Cond is an immutable graphula/v1 boolean condition AST node.
type Cond struct {
	payload map[string]any
	err     error
}

// And returns a conjunction of c and other.
func (c Cond) And(other Cond) Cond {
	return And(c, other)
}

// Or returns a disjunction of c and other.
func (c Cond) Or(other Cond) Cond {
	return Or(c, other)
}

// Not returns the negation of c.
func (c Cond) Not() Cond {
	return Not(c)
}

// And constructs an n-ary logical conjunction (requires at least one condition).
func And(conds ...Cond) Cond {
	if len(conds) == 0 {
		return Cond{err: fmt.Errorf("graphula: And requires at least one condition")}
	}
	args := make([]map[string]any, 0, len(conds))
	for _, c := range conds {
		if err := c.check(); err != nil {
			return Cond{err: err}
		}
		args = append(args, c.payload)
	}
	return Cond{payload: map[string]any{"op": "and", "args": args}}
}

// Or constructs an n-ary logical disjunction (requires at least one condition).
func Or(conds ...Cond) Cond {
	if len(conds) == 0 {
		return Cond{err: fmt.Errorf("graphula: Or requires at least one condition")}
	}
	args := make([]map[string]any, 0, len(conds))
	for _, c := range conds {
		if err := c.check(); err != nil {
			return Cond{err: err}
		}
		args = append(args, c.payload)
	}
	return Cond{payload: map[string]any{"op": "or", "args": args}}
}

// Not constructs a logical negation.
func Not(c Cond) Cond {
	if err := c.check(); err != nil {
		return Cond{err: err}
	}
	return Cond{payload: map[string]any{"op": "not", "cond": c.payload}}
}

// CircumstanceEq tests whether categorical circumstance name equals value.
func CircumstanceEq(name, value string) Cond {
	if name == "" {
		return Cond{err: fmt.Errorf("graphula: CircumstanceEq requires non-empty name")}
	}
	return Cond{payload: map[string]any{"op": "circumstance_eq", "name": name, "value": value}}
}

// CircumstanceIn tests whether categorical circumstance name is in values.
func CircumstanceIn(name string, values ...string) Cond {
	if name == "" {
		return Cond{err: fmt.Errorf("graphula: CircumstanceIn requires non-empty name")}
	}
	cp := make([]string, len(values))
	copy(cp, values)
	return Cond{payload: map[string]any{"op": "circumstance_in", "name": name, "values": cp}}
}

// SetIntersects tests whether set-valued circumstance name shares at least one member with values.
func SetIntersects(name string, values ...string) Cond {
	if name == "" {
		return Cond{err: fmt.Errorf("graphula: SetIntersects requires non-empty name")}
	}
	cp := make([]string, len(values))
	copy(cp, values)
	return Cond{payload: map[string]any{"op": "set_intersects", "name": name, "values": cp}}
}

// SetContains tests whether set-valued circumstance name contains every member of values.
func SetContains(name string, values ...string) Cond {
	if name == "" {
		return Cond{err: fmt.Errorf("graphula: SetContains requires non-empty name")}
	}
	cp := make([]string, len(values))
	copy(cp, values)
	return Cond{payload: map[string]any{"op": "set_contains", "name": name, "values": cp}}
}

// SetSubset tests whether every member of set-valued circumstance name belongs to values.
func SetSubset(name string, values ...string) Cond {
	if name == "" {
		return Cond{err: fmt.Errorf("graphula: SetSubset requires non-empty name")}
	}
	cp := make([]string, len(values))
	copy(cp, values)
	return Cond{payload: map[string]any{"op": "set_subset", "name": name, "values": cp}}
}

// ParamMissing tests whether numeric parameter name is absent/missing.
func ParamMissing(name string) Cond {
	if name == "" {
		return Cond{err: fmt.Errorf("graphula: ParamMissing requires non-empty name")}
	}
	return Cond{payload: map[string]any{"op": "param_missing", "name": name}}
}

func (c Cond) check() error {
	if c.err != nil {
		return c.err
	}
	if c.payload == nil {
		return fmt.Errorf("graphula: zero-value Cond is invalid")
	}
	return nil
}

// Expr is an immutable graphula/v1 expression AST node.
type Expr struct {
	payload map[string]any
	err     error
}

func (e Expr) check() error {
	if e.err != nil {
		return e.err
	}
	if e.payload == nil {
		return fmt.Errorf("graphula: zero-value Expr is invalid")
	}
	return nil
}

// Const creates an exact numeric constant expression.
func Const(value Scalar) Expr {
	if err := value.Validate(); err != nil {
		return Expr{err: err}
	}
	return Expr{payload: map[string]any{"op": "const", "value": string(value)}}
}

// Param references a declared numeric parameter.
func Param(name string) Expr {
	if name == "" {
		return Expr{err: fmt.Errorf("graphula: Param requires non-empty name")}
	}
	return Expr{payload: map[string]any{"op": "param", "name": name}}
}

// Ref references an earlier node in the formula graph DAG.
func Ref(nodeID string) Expr {
	if nodeID == "" {
		return Expr{err: fmt.Errorf("graphula: Ref requires non-empty node ID")}
	}
	return Expr{payload: map[string]any{"op": "ref", "node": nodeID}}
}

// Sym creates a symbolic label literal expression.
func Sym(value string) Expr {
	return Expr{payload: map[string]any{"op": "sym", "value": value}}
}

// Tags creates a literal tag-set expression.
func Tags(values ...string) Expr {
	cp := make([]string, len(values))
	copy(cp, values)
	return Expr{payload: map[string]any{"op": "tags", "values": cp}}
}

// Unresolved creates an epistemic unresolved leaf naming the missing fact.
func Unresolved(missing string) Expr {
	if missing == "" {
		return Expr{err: fmt.Errorf("graphula: Unresolved requires non-empty missing name")}
	}
	return Expr{payload: map[string]any{"op": "unresolved", "missing": missing}}
}

// OutsideScope creates an out-of-scope leaf naming the violated boundary.
func OutsideScope(boundary string) Expr {
	if boundary == "" {
		return Expr{err: fmt.Errorf("graphula: OutsideScope requires non-empty boundary name")}
	}
	return Expr{payload: map[string]any{"op": "outside_scope", "boundary": boundary}}
}

// Add returns e + other.
func (e Expr) Add(other Expr) Expr {
	if err := e.check(); err != nil {
		return Expr{err: err}
	}
	if err := other.check(); err != nil {
		return Expr{err: err}
	}
	return Expr{payload: map[string]any{"op": "add", "lhs": e.payload, "rhs": other.payload}}
}

// Sub returns e - other.
func (e Expr) Sub(other Expr) Expr {
	if err := e.check(); err != nil {
		return Expr{err: err}
	}
	if err := other.check(); err != nil {
		return Expr{err: err}
	}
	return Expr{payload: map[string]any{"op": "sub", "lhs": e.payload, "rhs": other.payload}}
}

// Mul returns e * other.
func (e Expr) Mul(other Expr) Expr {
	if err := e.check(); err != nil {
		return Expr{err: err}
	}
	if err := other.check(); err != nil {
		return Expr{err: err}
	}
	return Expr{payload: map[string]any{"op": "mul", "lhs": e.payload, "rhs": other.payload}}
}

// Scale multiplies e by exact rational factor.
func (e Expr) Scale(factor Scalar) Expr {
	if err := e.check(); err != nil {
		return Expr{err: err}
	}
	if err := factor.Validate(); err != nil {
		return Expr{err: err}
	}
	return Expr{payload: map[string]any{"op": "scale", "factor": string(factor), "expr": e.payload}}
}

// Clamp bounds e to [minVal, maxVal].
func (e Expr) Clamp(minVal, maxVal Scalar) Expr {
	if err := e.check(); err != nil {
		return Expr{err: err}
	}
	lo, err := minVal.ParseRat()
	if err != nil {
		return Expr{err: fmt.Errorf("graphula: clamp min: %w", err)}
	}
	hi, err := maxVal.ParseRat()
	if err != nil {
		return Expr{err: fmt.Errorf("graphula: clamp max: %w", err)}
	}
	if lo.Cmp(hi) > 0 {
		return Expr{err: fmt.Errorf("graphula: clamp min (%s) exceeds max (%s)", minVal, maxVal)}
	}
	return Expr{payload: map[string]any{
		"op":   "clamp",
		"expr": e.payload,
		"min":  string(minVal),
		"max":  string(maxVal),
	}}
}

// Lt constructs e < other.
func (e Expr) Lt(other Expr) Cond { return cmpCond("<", e, other) }

// Le constructs e <= other.
func (e Expr) Le(other Expr) Cond { return cmpCond("<=", e, other) }

// Eq constructs exact numeric equality e == other.
func (e Expr) Eq(other Expr) Cond { return cmpCond("==", e, other) }

// Ge constructs e >= other.
func (e Expr) Ge(other Expr) Cond { return cmpCond(">=", e, other) }

// Gt constructs e > other.
func (e Expr) Gt(other Expr) Cond { return cmpCond(">", e, other) }

func cmpCond(op string, lhs, rhs Expr) Cond {
	if err := lhs.check(); err != nil {
		return Cond{err: err}
	}
	if err := rhs.check(); err != nil {
		return Cond{err: err}
	}
	return Cond{payload: map[string]any{"op": "cmp", "cmp": op, "lhs": lhs.payload, "rhs": rhs.payload}}
}

// SymEq tests whether symbolic expression e equals value.
func (e Expr) SymEq(value string) Cond {
	if err := e.check(); err != nil {
		return Cond{err: err}
	}
	return Cond{payload: map[string]any{"op": "sym_eq", "expr": e.payload, "value": value}}
}

// SymIn tests whether symbolic expression e is one of values.
func (e Expr) SymIn(values ...string) Cond {
	if err := e.check(); err != nil {
		return Cond{err: err}
	}
	cp := make([]string, len(values))
	copy(cp, values)
	return Cond{payload: map[string]any{"op": "sym_in", "expr": e.payload, "values": cp}}
}

// HasTag tests whether tag-set expression e contains tag.
func (e Expr) HasTag(tag string) Cond {
	if err := e.check(); err != nil {
		return Cond{err: err}
	}
	return Cond{payload: map[string]any{"op": "has_tag", "expr": e.payload, "tag": tag}}
}

// Min constructs the minimum over one or more numeric expressions.
func Min(exprs ...Expr) Expr {
	return variadicExpr("min", exprs)
}

// Max constructs the maximum over one or more numeric expressions.
func Max(exprs ...Expr) Expr {
	return variadicExpr("max", exprs)
}

// SetUnion constructs the union over one or more tag-set expressions.
func SetUnion(exprs ...Expr) Expr {
	return variadicExpr("set_union", exprs)
}

func variadicExpr(op string, exprs []Expr) Expr {
	if len(exprs) == 0 {
		return Expr{err: fmt.Errorf("graphula: %s requires at least one expression", op)}
	}
	args := make([]map[string]any, 0, len(exprs))
	for _, ex := range exprs {
		if err := ex.check(); err != nil {
			return Expr{err: err}
		}
		args = append(args, ex.payload)
	}
	return Expr{payload: map[string]any{"op": op, "args": args}}
}

// SetDiff returns the set difference lhs \ rhs.
func SetDiff(lhs, rhs Expr) Expr {
	if err := lhs.check(); err != nil {
		return Expr{err: err}
	}
	if err := rhs.check(); err != nil {
		return Expr{err: err}
	}
	return Expr{payload: map[string]any{"op": "set_diff", "lhs": lhs.payload, "rhs": rhs.payload}}
}

// When constructs an if/then/else branch with an optional provenance label.
func When(cond Cond, thenExpr, elseExpr Expr, label ...string) Expr {
	if err := cond.check(); err != nil {
		return Expr{err: err}
	}
	if err := thenExpr.check(); err != nil {
		return Expr{err: err}
	}
	if err := elseExpr.check(); err != nil {
		return Expr{err: err}
	}
	d := map[string]any{
		"op":   "when",
		"cond": cond.payload,
		"then": thenExpr.payload,
		"else": elseExpr.payload,
	}
	if len(label) > 1 {
		return Expr{err: fmt.Errorf("graphula: expression accepts at most one label")}
	}
	if len(label) == 1 && label[0] != "" {
		d["label"] = label[0]
	}
	return Expr{payload: d}
}

// MatchCase is one ordered rule arm inside FirstMatch.
type MatchCase struct {
	Name string
	Cond Cond
	Then Expr
}

// Case constructs a MatchCase cleanly for FirstMatch.
func Case(name string, cond Cond, thenExpr Expr) MatchCase {
	return MatchCase{Name: name, Cond: cond, Then: thenExpr}
}

// FirstMatch evaluates cases in priority order and falls back to defaultExpr.
func FirstMatch(cases []MatchCase, defaultExpr Expr, label ...string) Expr {
	if len(cases) == 0 {
		return Expr{err: fmt.Errorf("graphula: FirstMatch requires at least one case")}
	}
	if err := defaultExpr.check(); err != nil {
		return Expr{err: err}
	}
	rawCases := make([]map[string]any, 0, len(cases))
	for i, c := range cases {
		if c.Name == "" {
			return Expr{err: fmt.Errorf("graphula: FirstMatch case[%d] requires non-empty name", i)}
		}
		if err := c.Cond.check(); err != nil {
			return Expr{err: err}
		}
		if err := c.Then.check(); err != nil {
			return Expr{err: err}
		}
		rawCases = append(rawCases, map[string]any{
			"name": c.Name,
			"cond": c.Cond.payload,
			"then": c.Then.payload,
		})
	}
	d := map[string]any{
		"op":      "first_match",
		"cases":   rawCases,
		"default": defaultExpr.payload,
	}
	if len(label) > 1 {
		return Expr{err: fmt.Errorf("graphula: expression accepts at most one label")}
	}
	if len(label) == 1 && label[0] != "" {
		d["label"] = label[0]
	}
	return Expr{payload: d}
}

// TagIf emits a singleton tag set {tag} when cond is true, or {} otherwise.
func TagIf(cond Cond, tag string, label ...string) Expr {
	if err := cond.check(); err != nil {
		return Expr{err: err}
	}
	if tag == "" {
		return Expr{err: fmt.Errorf("graphula: TagIf requires non-empty tag")}
	}
	d := map[string]any{
		"op":   "tag_if",
		"cond": cond.payload,
		"tag":  tag,
	}
	if len(label) > 1 {
		return Expr{err: fmt.Errorf("graphula: expression accepts at most one label")}
	}
	if len(label) == 1 && label[0] != "" {
		d["label"] = label[0]
	}
	return Expr{payload: d}
}

// BracketTier defines one marginal tier in a progressive Brackets schedule.
// Leave UpTo nil for an open-ended top bracket.
type BracketTier struct {
	UpTo  *Scalar
	Rate  Scalar
	Label string
	err   error
}

// Tier constructs a bounded BracketTier with upper ceiling upTo and marginal rate.
func Tier(upTo, rate Scalar, label ...string) BracketTier {
	u := upTo
	t := BracketTier{UpTo: &u, Rate: rate}
	if len(label) > 1 {
		t.err = fmt.Errorf("graphula: Tier accepts at most one label")
		return t
	}
	if len(label) == 1 {
		t.Label = label[0]
	}
	return t
}

// TopTier constructs an unbounded top BracketTier with marginal rate.
func TopTier(rate Scalar, label ...string) BracketTier {
	t := BracketTier{Rate: rate}
	if len(label) > 1 {
		t.err = fmt.Errorf("graphula: TopTier accepts at most one label")
		return t
	}
	if len(label) == 1 {
		t.Label = label[0]
	}
	return t
}

// Brackets constructs a progressive piecewise-linear bracket schedule.
func Brackets(input Expr, tiers []BracketTier, label ...string) Expr {
	if err := input.check(); err != nil {
		return Expr{err: err}
	}
	if len(tiers) == 0 {
		return Expr{err: fmt.Errorf("graphula: Brackets requires at least one tier")}
	}
	rawTiers := make([]map[string]any, 0, len(tiers))
	for i, tier := range tiers {
		if tier.err != nil {
			return Expr{err: fmt.Errorf("graphula: Brackets tier[%d]: %w", i, tier.err)}
		}
		if err := tier.Rate.Validate(); err != nil {
			return Expr{err: fmt.Errorf("graphula: Brackets tier[%d] rate: %w", i, err)}
		}
		td := map[string]any{"rate": string(tier.Rate)}
		if tier.UpTo != nil {
			if err := tier.UpTo.Validate(); err != nil {
				return Expr{err: fmt.Errorf("graphula: Brackets tier[%d] up_to: %w", i, err)}
			}
			td["up_to"] = string(*tier.UpTo)
		}
		if tier.Label != "" {
			td["label"] = tier.Label
		}
		rawTiers = append(rawTiers, td)
	}
	d := map[string]any{
		"op":    "brackets",
		"input": input.payload,
		"tiers": rawTiers,
	}
	if len(label) > 1 {
		return Expr{err: fmt.Errorf("graphula: expression accepts at most one label")}
	}
	if len(label) == 1 && label[0] != "" {
		d["label"] = label[0]
	}
	return Expr{payload: d}
}

// LinearPhaseout phases base linearly from 100% at metric <= start to 0% at metric >= end.
func LinearPhaseout(base, metric Expr, start, end Scalar, label ...string) Expr {
	if err := base.check(); err != nil {
		return Expr{err: err}
	}
	if err := metric.check(); err != nil {
		return Expr{err: err}
	}
	sRat, err := start.ParseRat()
	if err != nil {
		return Expr{err: fmt.Errorf("graphula: LinearPhaseout start: %w", err)}
	}
	eRat, err := end.ParseRat()
	if err != nil {
		return Expr{err: fmt.Errorf("graphula: LinearPhaseout end: %w", err)}
	}
	if sRat.Cmp(eRat) >= 0 {
		return Expr{err: fmt.Errorf("graphula: LinearPhaseout requires start (%s) < end (%s)", start, end)}
	}
	d := map[string]any{
		"op":     "linear_phaseout",
		"base":   base.payload,
		"metric": metric.payload,
		"start":  string(start),
		"end":    string(end),
	}
	if len(label) > 1 {
		return Expr{err: fmt.Errorf("graphula: expression accepts at most one label")}
	}
	if len(label) == 1 && label[0] != "" {
		d["label"] = label[0]
	}
	return Expr{payload: d}
}

// ParamOption configures optional metadata on a declared graph parameter.
type ParamOption func(*ParamDef, *error)

// WithUnit sets the parameter's unit label (for example "usd" or "days").
func WithUnit(unit string) ParamOption {
	return func(p *ParamDef, _ *error) { p.Unit = unit }
}

// WithMin sets the parameter's exact lower bound.
func WithMin(minVal Scalar) ParamOption {
	return func(p *ParamDef, errOut *error) {
		if *errOut != nil {
			return
		}
		if err := minVal.Validate(); err != nil {
			*errOut = fmt.Errorf("graphula: param %q min: %w", p.Name, err)
			return
		}
		v := minVal
		p.Min = &v
	}
}

// WithMax sets the parameter's exact upper bound.
func WithMax(maxVal Scalar) ParamOption {
	return func(p *ParamDef, errOut *error) {
		if *errOut != nil {
			return
		}
		if err := maxVal.Validate(); err != nil {
			*errOut = fmt.Errorf("graphula: param %q max: %w", p.Name, err)
			return
		}
		v := maxVal
		p.Max = &v
	}
}

// WithRange sets both exact lower and upper bounds on a parameter.
func WithRange(minVal, maxVal Scalar) ParamOption {
	return func(p *ParamDef, errOut *error) {
		WithMin(minVal)(p, errOut)
		WithMax(maxVal)(p, errOut)
	}
}

// WithDefault sets the parameter's exact default value.
func WithDefault(defaultVal Scalar) ParamOption {
	return func(p *ParamDef, errOut *error) {
		if *errOut != nil {
			return
		}
		if err := defaultVal.Validate(); err != nil {
			*errOut = fmt.Errorf("graphula: param %q default: %w", p.Name, err)
			return
		}
		v := defaultVal
		p.Default = &v
	}
}

// NodeOption configures optional metadata on a formula graph node.
type NodeOption func(*NodeDef)

// WithNodeDescription attaches a human-readable description to a node.
func WithNodeDescription(desc string) NodeOption {
	return func(n *NodeDef) { n.Description = desc }
}

// WithCitations attaches rule or policy citations to a node.
func WithCitations(citations ...string) NodeOption {
	return func(n *NodeDef) { n.Citations = append([]string(nil), citations...) }
}

// GraphBuilder fluently constructs a validated graphula/v1 Graph in pure Go.
type GraphBuilder struct {
	id            string
	title         string
	description   string
	domain        string
	params        []ParamDef
	circumstances []CircumstanceDef
	nodes         []NodeDef
	err           error
}

// NewGraph starts a new graphula/v1 GraphBuilder with the given ID and title.
func NewGraph(id, title string) *GraphBuilder {
	b := &GraphBuilder{
		id:            id,
		title:         title,
		params:        []ParamDef{},
		circumstances: []CircumstanceDef{},
		nodes:         []NodeDef{},
	}
	if strings.TrimSpace(id) == "" {
		b.err = fmt.Errorf("graphula: graph ID cannot be empty")
	} else if strings.TrimSpace(title) == "" {
		b.err = fmt.Errorf("graphula: graph title cannot be empty")
	}
	return b
}

// Description sets the optional graph description.
func (b *GraphBuilder) Description(desc string) *GraphBuilder {
	b.description = desc
	return b
}

// Domain sets the optional domain tag for the graph.
func (b *GraphBuilder) Domain(domain string) *GraphBuilder {
	b.domain = domain
	return b
}

// Param declares a numeric parameter and returns an Expr referencing it.
func (b *GraphBuilder) Param(name string, opts ...ParamOption) Expr {
	if name == "" {
		b.recordErr(fmt.Errorf("graphula: parameter name cannot be empty"))
		return Expr{err: b.err}
	}
	def := ParamDef{Name: name}
	var optErr error
	for _, opt := range opts {
		if opt != nil {
			opt(&def, &optErr)
		}
	}
	if optErr != nil {
		b.recordErr(optErr)
		return Expr{err: optErr}
	}
	b.params = append(b.params, def)
	return Param(name)
}

// Circumstance declares a categorical circumstance and returns its name.
func (b *GraphBuilder) Circumstance(name string, values []string, defaultVal ...string) string {
	if name == "" {
		b.recordErr(fmt.Errorf("graphula: circumstance name cannot be empty"))
		return name
	}
	if len(values) == 0 {
		b.recordErr(fmt.Errorf("graphula: circumstance %q requires at least one value", name))
		return name
	}
	def := CircumstanceDef{
		Name:   name,
		Values: append([]string(nil), values...),
	}
	if len(defaultVal) > 1 {
		b.recordErr(fmt.Errorf("graphula: circumstance %q accepts at most one default value", name))
		return name
	}
	if len(defaultVal) == 1 && defaultVal[0] != "" {
		def.Default = defaultVal[0]
	}
	b.circumstances = append(b.circumstances, def)
	return name
}

// SetCircumstance declares a multi-select set-valued circumstance (kind: "set") and returns its name.
// Pass defaultSet == nil for no default, or []string{} for an empty default set.
func (b *GraphBuilder) SetCircumstance(name string, values []string, defaultSet []string) string {
	if name == "" {
		b.recordErr(fmt.Errorf("graphula: set circumstance name cannot be empty"))
		return name
	}
	if len(values) == 0 {
		b.recordErr(fmt.Errorf("graphula: set circumstance %q requires at least one value", name))
		return name
	}
	def := CircumstanceDef{
		Name:   name,
		Kind:   "set",
		Values: append([]string(nil), values...),
	}
	if defaultSet != nil {
		cp := make([]string, len(defaultSet))
		copy(cp, defaultSet)
		def.DefaultSet = cp
	}
	b.circumstances = append(b.circumstances, def)
	return name
}

// Node appends a named formula node to the DAG and returns a Ref(id) Expr.
func (b *GraphBuilder) Node(id string, expr Expr, opts ...NodeOption) Expr {
	if id == "" {
		b.recordErr(fmt.Errorf("graphula: node ID cannot be empty"))
		return Expr{err: b.err}
	}
	if err := expr.check(); err != nil {
		b.recordErr(fmt.Errorf("graphula: node %q: %w", id, err))
		return Expr{err: err}
	}
	raw, err := json.Marshal(expr.payload)
	if err != nil {
		b.recordErr(fmt.Errorf("graphula: marshal node %q: %w", id, err))
		return Expr{err: err}
	}
	nd := NodeDef{ID: id, Expr: raw}
	for _, opt := range opts {
		if opt != nil {
			opt(&nd)
		}
	}
	b.nodes = append(b.nodes, nd)
	return Ref(id)
}

// Err returns the first builder error encountered, if any.
func (b *GraphBuilder) Err() error {
	if b == nil {
		return fmt.Errorf("graphula: nil GraphBuilder")
	}
	return b.err
}

// Build returns the finalized immutable *Graph or the first builder error.
func (b *GraphBuilder) Build() (*Graph, error) {
	if b == nil {
		return nil, fmt.Errorf("graphula: nil GraphBuilder")
	}
	if b.err != nil {
		return nil, b.err
	}
	if len(b.nodes) == 0 {
		return nil, fmt.Errorf("graphula: graph %q requires at least one node", b.id)
	}
	params := make([]ParamDef, len(b.params))
	copy(params, b.params)
	circumstances := make([]CircumstanceDef, len(b.circumstances))
	copy(circumstances, b.circumstances)
	nodes := make([]NodeDef, len(b.nodes))
	copy(nodes, b.nodes)
	return &Graph{
		Schema:        SchemaV1,
		ID:            b.id,
		Title:         b.title,
		Description:   b.description,
		Domain:        b.domain,
		Params:        params,
		Circumstances: circumstances,
		Nodes:         nodes,
	}, nil
}

// JSON builds and marshals the graph to compact JSON.
func (b *GraphBuilder) JSON() ([]byte, error) {
	g, err := b.Build()
	if err != nil {
		return nil, err
	}
	return g.JSON()
}

func (b *GraphBuilder) recordErr(err error) {
	if b.err == nil && err != nil {
		b.err = err
	}
}
