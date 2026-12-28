package graphula

import (
	"encoding/json"
	"fmt"
	"math/big"
)

// Direction selects maximization or minimization for 1D and 2D optimization.
type Direction string

const (
	DirectionMaximize Direction = "maximize"
	DirectionMinimize Direction = "minimize"
)

// TuneObjective selects the exact metric maximized (or minimized, for cost)
// during continuous 1D/2D parameter tuning.
type TuneObjective string

const (
	ObjectiveF1        TuneObjective = "f1"
	ObjectiveCost      TuneObjective = "cost"
	ObjectiveRecall    TuneObjective = "recall"
	ObjectivePrecision TuneObjective = "precision"
	ObjectiveAccuracy  TuneObjective = "accuracy"
)

// CLIError is returned when the graphula binary exits with a failure status
// and does not produce a structured domain report.
type CLIError struct {
	Command  string
	ExitCode int
	Stderr   string
	Err      error
}

func (e *CLIError) Error() string {
	if e.Stderr != "" {
		return fmt.Sprintf("graphula %s (exit %d): %s", e.Command, e.ExitCode, e.Stderr)
	}
	if e.Err != nil {
		return fmt.Sprintf("graphula %s (exit %d): %v", e.Command, e.ExitCode, e.Err)
	}
	return fmt.Sprintf("graphula %s failed with exit %d", e.Command, e.ExitCode)
}

func (e *CLIError) Unwrap() error {
	return e.Err
}

// Record represents one evaluation or labeled calibration/tuning row.
// Use Missing as a Params value to encode JSON null (explicitly missing input).
// SetCircumstances encodes multi-select list-valued circumstances (`kind: "set"`).
// Expected encodes symbolic label expectations; for Set-typed expected tags,
// stream raw JSONL via JSONLReader or JSONLFile.
type Record struct {
	ID               string              `json:"id,omitempty"`
	Circumstances    map[string]string   `json:"circumstances,omitempty"`
	SetCircumstances map[string][]string `json:"-"`
	Params           map[string]Scalar   `json:"params,omitempty"`
	Expected         map[string]string   `json:"expected,omitempty"`
}

// MarshalJSON encodes Record into Graphula JSONL format, validating every
// numeric Scalar and encoding Missing as JSON null.
func (r Record) MarshalJSON() ([]byte, error) {
	wire := make(map[string]any, 4)
	if r.ID != "" {
		wire["id"] = r.ID
	}
	if len(r.Circumstances) > 0 || len(r.SetCircumstances) > 0 {
		circs := make(map[string]any, len(r.Circumstances)+len(r.SetCircumstances))
		for k, v := range r.Circumstances {
			circs[k] = v
		}
		for k, vs := range r.SetCircumstances {
			if _, dup := circs[k]; dup {
				return nil, fmt.Errorf("graphula: record %q specifies circumstance %q as both scalar and set", r.ID, k)
			}
			if vs == nil {
				circs[k] = []string{}
			} else {
				circs[k] = vs
			}
		}
		wire["circumstances"] = circs
	}
	if len(r.Params) > 0 {
		params := make(map[string]any, len(r.Params))
		for k, v := range r.Params {
			if k == "" {
				return nil, fmt.Errorf("graphula: record %q has empty param name", r.ID)
			}
			if v.IsMissing() {
				params[k] = nil
				continue
			}
			if err := v.Validate(); err != nil {
				return nil, fmt.Errorf("graphula: record %q param %q: %w", r.ID, k, err)
			}
			params[k] = string(v)
		}
		wire["params"] = params
	}
	if len(r.Expected) > 0 {
		wire["expected"] = r.Expected
	}
	return json.Marshal(wire)
}

// Point2D is an exact rational coordinate in 2D parameter space.
type Point2D struct {
	X Scalar `json:"x"`
	Y Scalar `json:"y"`
}

// Interval is an exact 1D interval with open/closed endpoint flags.
type Interval struct {
	Lo          Scalar `json:"lo"`
	LoInclusive bool   `json:"lo_inclusive"`
	Hi          Scalar `json:"hi"`
	HiInclusive bool   `json:"hi_inclusive"`
	Notation    string `json:"notation"`
}

// OutcomeScalar is a 3-valued scalar evaluation outcome: determined (num, sym,
// or set), unresolved, or outsideScope.
//
// UnmarshalJSON accepts both canonical graphula/v1 fields ("sym", "tags") and
// local-cell's unified "value" encoding so Client.LocalCell and Client.LocalCellStep
// decode num, sym, and set outputs cleanly.
type OutcomeScalar struct {
	Status   string   `json:"status"`
	Type     string   `json:"type,omitempty"`
	Value    Scalar   `json:"value,omitempty"`
	Sym      string   `json:"sym,omitempty"`
	Tags     []string `json:"tags,omitempty"`
	Missing  string   `json:"missing,omitempty"`
	Boundary string   `json:"boundary,omitempty"`
}

func (o *OutcomeScalar) UnmarshalJSON(data []byte) error {
	var aux struct {
		Status   string          `json:"status"`
		Type     string          `json:"type,omitempty"`
		RawValue json.RawMessage `json:"value,omitempty"`
		Sym      string          `json:"sym,omitempty"`
		Tags     []string        `json:"tags,omitempty"`
		Missing  string          `json:"missing,omitempty"`
		Boundary string          `json:"boundary,omitempty"`
	}
	if err := json.Unmarshal(data, &aux); err != nil {
		return err
	}
	o.Status = aux.Status
	o.Type = aux.Type
	o.Value = ""
	o.Sym = aux.Sym
	o.Tags = aux.Tags
	o.Missing = aux.Missing
	o.Boundary = aux.Boundary
	if len(aux.RawValue) > 0 && string(aux.RawValue) != "null" {
		switch aux.Type {
		case "sym":
			if o.Sym == "" {
				var s string
				if err := json.Unmarshal(aux.RawValue, &s); err != nil {
					return err
				}
				o.Sym = s
			}
		case "set":
			if len(o.Tags) == 0 {
				var tags []string
				if err := json.Unmarshal(aux.RawValue, &tags); err != nil {
					return err
				}
				o.Tags = tags
			}
		default:
			var sc Scalar
			if err := json.Unmarshal(aux.RawValue, &sc); err != nil {
				return err
			}
			o.Value = sc
		}
	}
	return nil
}

// ParseRat parses the exact numeric Value as a *big.Rat when Status=="determined"
// and Type=="num".
func (o OutcomeScalar) ParseRat() (*big.Rat, error) {
	if o.Status != "determined" || o.Type != "num" {
		return nil, fmt.Errorf("graphula: outcome is not a determined number (status=%q, type=%q)", o.Status, o.Type)
	}
	return o.Value.ParseRat()
}

// OutcomeFormula is a 3-valued 1D cell formula (affine num, constant sym/set,
// unresolved, or outsideScope).
type OutcomeFormula struct {
	Status    string   `json:"status"`
	Type      string   `json:"type,omitempty"`
	Slope     Scalar   `json:"slope,omitempty"`
	Intercept Scalar   `json:"intercept,omitempty"`
	Expr      string   `json:"expr,omitempty"`
	Sym       string   `json:"sym,omitempty"`
	Tags      []string `json:"tags,omitempty"`
	Missing   string   `json:"missing,omitempty"`
	Boundary  string   `json:"boundary,omitempty"`
}

// OutcomeFormula2D is a 3-valued 2D cell formula (affine num, constant sym/set,
// unresolved, or outsideScope).
type OutcomeFormula2D struct {
	Status    string   `json:"status"`
	Type      string   `json:"type,omitempty"`
	SlopeX    Scalar   `json:"slope_x,omitempty"`
	SlopeY    Scalar   `json:"slope_y,omitempty"`
	Intercept Scalar   `json:"intercept,omitempty"`
	Expr      string   `json:"expr,omitempty"`
	Sym       string   `json:"sym,omitempty"`
	Tags      []string `json:"tags,omitempty"`
	Missing   string   `json:"missing,omitempty"`
	Boundary  string   `json:"boundary,omitempty"`
}

// LabelFlip records a symbolic label transition from one value to another.
type LabelFlip struct {
	From string `json:"from"`
	To   string `json:"to"`
}

// TagFlip records tags added and removed across a boundary or scenario diff.
type TagFlip struct {
	Added   []string `json:"added"`
	Removed []string `json:"removed"`
}

// Boundary describes an exact 1D regime transition point.
type Boundary struct {
	At                  Scalar               `json:"at"`
	LeftRegime          int                  `json:"left_regime"`
	RightRegime         int                  `json:"right_regime"`
	Kind                string               `json:"kind"`
	ValueJumps          map[string]Scalar    `json:"value_jumps"`
	SlopeJumps          map[string]Scalar    `json:"slope_jumps"`
	LabelFlips          map[string]LabelFlip `json:"label_flips"`
	TagFlips            map[string]TagFlip   `json:"tag_flips"`
	ActivatedBranches   []string             `json:"activated_branches"`
	DeactivatedBranches []string             `json:"deactivated_branches"`
}

// VersionInfo is returned by Client.Version.
type VersionInfo struct {
	Version       string `json:"version"`
	Schema        string `json:"schema"`
	WitnessSchema string `json:"witness_schema"`
}

// ValidateReport is returned by Client.Validate.
type ValidateReport struct {
	Valid         bool   `json:"valid"`
	ID            string `json:"id"`
	Schema        string `json:"schema"`
	Params        int    `json:"params"`
	Circumstances int    `json:"circumstances"`
	Nodes         int    `json:"nodes"`
}

func decodeCircumstancesMap(raw map[string]json.RawMessage) (map[string]string, map[string][]string, error) {
	if raw == nil {
		return nil, nil, nil
	}
	scalars := make(map[string]string)
	var sets map[string][]string
	for k, v := range raw {
		trimmed := string(v)
		if trimmed == "null" {
			continue
		}
		if len(trimmed) > 0 && trimmed[0] == '[' {
			var arr []string
			if err := json.Unmarshal(v, &arr); err != nil {
				return nil, nil, fmt.Errorf("decode set circumstance %q: %w", k, err)
			}
			if sets == nil {
				sets = make(map[string][]string)
			}
			sets[k] = arr
			continue
		}
		var s string
		if err := json.Unmarshal(v, &s); err != nil {
			return nil, nil, fmt.Errorf("decode circumstance %q: %w", k, err)
		}
		scalars[k] = s
	}
	return scalars, sets, nil
}

func encodeCircumstancesMap(scalars map[string]string, sets map[string][]string) (map[string]any, error) {
	out := make(map[string]any, len(scalars)+len(sets))
	for k, v := range scalars {
		out[k] = v
	}
	for k, v := range sets {
		if _, dup := out[k]; dup {
			return nil, fmt.Errorf("graphula: circumstance %q present in both Circumstances and SetCircumstances", k)
		}
		if v == nil {
			out[k] = []string{}
		} else {
			out[k] = v
		}
	}
	return out, nil
}

// PointEval is returned by Client.Eval.
type PointEval struct {
	Schema           string                   `json:"schema"`
	GraphID          string                   `json:"graph_id"`
	Circumstances    map[string]string        `json:"-"`
	SetCircumstances map[string][]string      `json:"-"`
	Params           map[string]*Scalar       `json:"params"`
	Defaulted        []string                 `json:"defaulted,omitempty"`
	Outputs          map[string]OutcomeScalar `json:"outputs"`
	MarginalSlopes   map[string]Scalar        `json:"marginal_slopes"`
	RegimeInterval   *Interval                `json:"regime_interval"`
	ActiveBranches   []string                 `json:"active_branches"`
	Citations        []string                 `json:"citations"`
}

func (p PointEval) MarshalJSON() ([]byte, error) {
	type alias PointEval
	circs, err := encodeCircumstancesMap(p.Circumstances, p.SetCircumstances)
	if err != nil {
		return nil, err
	}
	return json.Marshal(struct {
		alias
		Circumstances map[string]any `json:"circumstances"`
	}{
		alias:         alias(p),
		Circumstances: circs,
	})
}

func (p *PointEval) UnmarshalJSON(data []byte) error {
	type alias PointEval
	var aux struct {
		*alias
		RawCircs map[string]json.RawMessage `json:"circumstances"`
	}
	aux.alias = (*alias)(p)
	if err := json.Unmarshal(data, &aux); err != nil {
		return err
	}
	sc, sets, err := decodeCircumstancesMap(aux.RawCircs)
	if err != nil {
		return err
	}
	p.Circumstances = sc
	p.SetCircumstances = sets
	return nil
}

// RegimeOutput holds an output's 1D collapsed formula and endpoint values.
type RegimeOutput struct {
	Formula       OutcomeFormula `json:"formula"`
	AtLo          OutcomeScalar  `json:"at_lo"`
	AtHi          OutcomeScalar  `json:"at_hi"`
	MarginalSlope *Scalar        `json:"marginal_slope"`
}

// AtlasRegime is one exact 1D piecewise-affine interval regime.
type AtlasRegime struct {
	Index          int                     `json:"index"`
	Interval       Interval                `json:"interval"`
	Outputs        map[string]RegimeOutput `json:"outputs"`
	ActiveBranches []string                `json:"active_branches"`
	Citations      []string                `json:"citations"`
}

// Atlas is returned by Client.Atlas.
type Atlas struct {
	Schema           string              `json:"schema"`
	GraphID          string              `json:"graph_id"`
	Axis             string              `json:"axis"`
	Range            Interval            `json:"range"`
	Circumstances    map[string]string   `json:"-"`
	SetCircumstances map[string][]string `json:"-"`
	FixedParams      map[string]*Scalar  `json:"fixed_params"`
	Defaulted        []string            `json:"defaulted,omitempty"`
	Regimes          []AtlasRegime       `json:"regimes"`
	Boundaries       []Boundary          `json:"boundaries"`
}

func (a Atlas) MarshalJSON() ([]byte, error) {
	type alias Atlas
	circs, err := encodeCircumstancesMap(a.Circumstances, a.SetCircumstances)
	if err != nil {
		return nil, err
	}
	return json.Marshal(struct {
		alias
		Circumstances map[string]any `json:"circumstances"`
	}{
		alias:         alias(a),
		Circumstances: circs,
	})
}

func (a *Atlas) UnmarshalJSON(data []byte) error {
	type alias Atlas
	var aux struct {
		*alias
		RawCircs map[string]json.RawMessage `json:"circumstances"`
	}
	aux.alias = (*alias)(a)
	if err := json.Unmarshal(data, &aux); err != nil {
		return err
	}
	sc, sets, err := decodeCircumstancesMap(aux.RawCircs)
	if err != nil {
		return err
	}
	a.Circumstances = sc
	a.SetCircumstances = sets
	return nil
}

// Regime2DOutput holds an output's 2D collapsed formula and witness value.
type Regime2DOutput struct {
	Formula   OutcomeFormula2D `json:"formula"`
	AtWitness OutcomeScalar    `json:"at_witness"`
}

// Atlas2DRegime is one exact 2D convex polygon cell.
type Atlas2DRegime struct {
	Index          int                       `json:"index"`
	Vertices       []Point2D                 `json:"vertices"`
	EdgeStrict     []bool                    `json:"edge_strict,omitempty"`
	Area           Scalar                    `json:"area"`
	AreaFraction   Scalar                    `json:"area_fraction"`
	Witness        Point2D                   `json:"witness"`
	Outputs        map[string]Regime2DOutput `json:"outputs"`
	ActiveBranches []string                  `json:"active_branches"`
	Citations      []string                  `json:"citations"`
}

// Adjacency2D describes a shared segment between two 2D convex cells.
type Adjacency2D struct {
	LeftRegime          int                  `json:"left_regime"`
	RightRegime         int                  `json:"right_regime"`
	Edge                [2]Point2D           `json:"edge"`
	Kind                string               `json:"kind"`
	LabelFlips          map[string]LabelFlip `json:"label_flips"`
	TagFlips            map[string]TagFlip   `json:"tag_flips"`
	ValueJumps          map[string]Scalar    `json:"value_jumps"`
	ActivatedBranches   []string             `json:"activated_branches"`
	DeactivatedBranches []string             `json:"deactivated_branches"`
}

// Atlas2D is returned by Client.Atlas2D.
type Atlas2D struct {
	Schema           string              `json:"schema"`
	GraphID          string              `json:"graph_id"`
	AxisX            string              `json:"axis_x"`
	AxisY            string              `json:"axis_y"`
	TotalArea        Scalar              `json:"total_area"`
	Circumstances    map[string]string   `json:"-"`
	SetCircumstances map[string][]string `json:"-"`
	Defaulted        []string            `json:"defaulted,omitempty"`
	Regimes          []Atlas2DRegime     `json:"regimes"`
	Adjacencies      []Adjacency2D       `json:"adjacencies"`
}

func (a Atlas2D) MarshalJSON() ([]byte, error) {
	type alias Atlas2D
	circs, err := encodeCircumstancesMap(a.Circumstances, a.SetCircumstances)
	if err != nil {
		return nil, err
	}
	return json.Marshal(struct {
		alias
		Circumstances map[string]any `json:"circumstances"`
	}{
		alias:         alias(a),
		Circumstances: circs,
	})
}

func (a *Atlas2D) UnmarshalJSON(data []byte) error {
	type alias Atlas2D
	var aux struct {
		*alias
		RawCircs map[string]json.RawMessage `json:"circumstances"`
	}
	aux.alias = (*alias)(a)
	if err := json.Unmarshal(data, &aux); err != nil {
		return err
	}
	sc, sets, err := decodeCircumstancesMap(aux.RawCircs)
	if err != nil {
		return err
	}
	a.Circumstances = sc
	a.SetCircumstances = sets
	return nil
}

// NearestBoundary pairs an exact distance with the nearest boundary.
type NearestBoundary struct {
	Distance Scalar   `json:"distance"`
	Boundary Boundary `json:"boundary"`
}

// CliffProximity reports distance from --at to the nearest lower and upper boundaries.
type CliffProximity struct {
	At             Scalar           `json:"at"`
	ActiveRegime   int              `json:"active_regime"`
	RegimeInterval Interval         `json:"regime_interval"`
	NearestLower   *NearestBoundary `json:"nearest_lower"`
	NearestUpper   *NearestBoundary `json:"nearest_upper"`
}

// CliffReport is returned by Client.Cliffs.
type CliffReport struct {
	Schema      string          `json:"schema"`
	GraphID     string          `json:"graph_id"`
	Axis        string          `json:"axis"`
	RegimeCount int             `json:"regime_count"`
	Boundaries  []Boundary      `json:"boundaries"`
	Proximity   *CliffProximity `json:"proximity"`
}

// SetCliffBoundary describes a 1-member set transition in SetCliffReport.
type SetCliffBoundary struct {
	FromRegime          int                  `json:"from_regime"`
	ToRegime            int                  `json:"to_regime"`
	Member              string               `json:"member"`
	Action              string               `json:"action"`
	Kind                string               `json:"kind"`
	WitnessFrom         []string             `json:"witness_from"`
	WitnessTo           []string             `json:"witness_to"`
	ValueJumps          map[string]Scalar    `json:"value_jumps"`
	LabelFlips          map[string]LabelFlip `json:"label_flips"`
	TagFlips            map[string]TagFlip   `json:"tag_flips"`
	ActivatedBranches   []string             `json:"activated_branches"`
	DeactivatedBranches []string             `json:"deactivated_branches"`
}

// SetCliffProximity reports Hamming distance from --at to nearest set-axis flips.
type SetCliffProximity struct {
	At                []string          `json:"at"`
	ActiveRegime      int               `json:"active_regime"`
	MinFlipDistance   *int              `json:"min_flip_distance"`
	NearestFlip       *SetFlipCandidate `json:"nearest_flip"`
	SingleMemberFlips []SetMemberFlip   `json:"single_member_flips"`
	SearchTruncated   bool              `json:"search_truncated"`
}

// SetCliffReport is returned by Client.CliffsSet.
type SetCliffReport struct {
	Schema        string             `json:"schema"`
	GraphID       string             `json:"graph_id"`
	Axis          string             `json:"axis"`
	AxisKind      string             `json:"axis_kind"`
	Universe      []string           `json:"universe"`
	ActiveMembers []string           `json:"active_members"`
	PrunedMembers []string           `json:"pruned_members"`
	RegimeCount   int                `json:"regime_count"`
	Boundaries    []SetCliffBoundary `json:"boundaries"`
	Proximity     *SetCliffProximity `json:"proximity"`
}

// ScenarioDiff is returned by Client.Diff.
type ScenarioDiff struct {
	Schema              string               `json:"schema"`
	GraphID             string               `json:"graph_id"`
	A                   PointEval            `json:"a"`
	B                   PointEval            `json:"b"`
	OutputDeltas        map[string]*Scalar   `json:"output_deltas"`
	LabelChanges        map[string]LabelFlip `json:"label_changes"`
	TagChanges          map[string]TagFlip   `json:"tag_changes"`
	SlopeDeltas         map[string]Scalar    `json:"slope_deltas"`
	ActivatedBranches   []string             `json:"activated_branches"`
	DeactivatedBranches []string             `json:"deactivated_branches"`
	AddedCitations      []string             `json:"added_citations"`
	RemovedCitations    []string             `json:"removed_citations"`
}

// VerifyMismatch describes a single differential witness disagreement.
type VerifyMismatch struct {
	WitnessID string        `json:"witness_id"`
	Label     string        `json:"label"`
	Expected  OutcomeScalar `json:"expected"`
	Actual    OutcomeScalar `json:"actual"`
}

// VerifyReport is returned by Client.Verify.
type VerifyReport struct {
	Schema         string           `json:"schema"`
	GraphID        string           `json:"graph_id"`
	Rule           string           `json:"rule"`
	Output         string           `json:"output"`
	TotalWitnesses int              `json:"total_witnesses"`
	Passed         int              `json:"passed"`
	OK             bool             `json:"ok"`
	Mismatches     []VerifyMismatch `json:"mismatches"`
}

// ProbedRegime is one regime discovered by adaptive black-box oracle probing.
type ProbedRegime struct {
	Index     int      `json:"index"`
	Interval  Interval `json:"interval"`
	Kind      string   `json:"kind"`
	Expr      string   `json:"expr,omitempty"`
	Slope     Scalar   `json:"slope,omitempty"`
	Intercept Scalar   `json:"intercept,omitempty"`
	Sym       string   `json:"sym,omitempty"`
	Tags      []string `json:"tags,omitempty"`
	Missing   string   `json:"missing,omitempty"`
	Boundary  string   `json:"boundary,omitempty"`
}

// ProbeReport is returned by Client.Probe.
type ProbeReport struct {
	Schema               string         `json:"schema"`
	Rule                 string         `json:"rule"`
	Axis                 string         `json:"axis"`
	TotalOracleQueries   int            `json:"total_oracle_queries"`
	DiscoveredBoundaries []Scalar       `json:"discovered_boundaries"`
	Regimes              []ProbedRegime `json:"regimes"`
}

// RegimeOpt1D is one feasible regime optimum for 1D constrained optimization.
type RegimeOpt1D struct {
	RegimeIndex      int                      `json:"regime_index"`
	FeasibleInterval Interval                 `json:"feasible_interval"`
	OptimalAt        Scalar                   `json:"optimal_at"`
	ObjectiveValue   Scalar                   `json:"objective_value"`
	Attained         bool                     `json:"attained"`
	Plateau          bool                     `json:"plateau"`
	Formula          string                   `json:"formula"`
	Outputs          map[string]OutcomeScalar `json:"outputs"`
	ActiveBranches   []string                 `json:"active_branches"`
	Citations        []string                 `json:"citations"`
}

// OptimizeReport1D is returned by Client.Optimize.
// When no regime satisfies all constraints, Best is nil (even though the CLI
// exits with status 2).
type OptimizeReport1D struct {
	Schema            string        `json:"schema"`
	GraphID           string        `json:"graph_id"`
	Axis              string        `json:"axis"`
	Objective         string        `json:"objective"`
	Direction         Direction     `json:"direction"`
	Constraints       []string      `json:"constraints"`
	TotalRegimes      int           `json:"total_regimes"`
	FeasibleRegimes   int           `json:"feasible_regimes"`
	InfeasibleRegimes int           `json:"infeasible_regimes"`
	Best              *RegimeOpt1D  `json:"best"`
	PerRegime         []RegimeOpt1D `json:"per_regime"`
}

// RegimeOpt2D is one feasible cell optimum for 2D polyhedral optimization.
type RegimeOpt2D struct {
	RegimeIndex      int                      `json:"regime_index"`
	FeasibleVertices []Point2D                `json:"feasible_vertices"`
	OptimalAt        Point2D                  `json:"optimal_at"`
	ObjectiveValue   Scalar                   `json:"objective_value"`
	Attained         bool                     `json:"attained"`
	Formula          string                   `json:"formula"`
	Outputs          map[string]OutcomeScalar `json:"outputs"`
	ActiveBranches   []string                 `json:"active_branches"`
	Citations        []string                 `json:"citations"`
}

// OptimizeReport2D is returned by Client.Optimize2D.
type OptimizeReport2D struct {
	Schema            string        `json:"schema"`
	GraphID           string        `json:"graph_id"`
	AxisX             string        `json:"axis_x"`
	AxisY             string        `json:"axis_y"`
	Objective         string        `json:"objective"`
	Direction         Direction     `json:"direction"`
	Constraints       []string      `json:"constraints"`
	TotalRegimes      int           `json:"total_regimes"`
	FeasibleRegimes   int           `json:"feasible_regimes"`
	InfeasibleRegimes int           `json:"infeasible_regimes"`
	Best              *RegimeOpt2D  `json:"best"`
	PerRegime         []RegimeOpt2D `json:"per_regime"`
}

// ActionableFlip1D is a step-snapped, re-verified 1D counterfactual point.
type ActionableFlip1D struct {
	Step     Scalar                   `json:"step"`
	TargetAt Scalar                   `json:"target_at"`
	Delta    Scalar                   `json:"delta"`
	Distance Scalar                   `json:"distance"`
	Outputs  map[string]OutcomeScalar `json:"outputs"`
}

// FlipCandidate1D is one 1D counterfactual flip candidate.
type FlipCandidate1D struct {
	RegimeIndex    int                      `json:"regime_index"`
	TargetAt       Scalar                   `json:"target_at"`
	Delta          Scalar                   `json:"delta"`
	Distance       Scalar                   `json:"distance"`
	Attained       bool                     `json:"attained"`
	Actionable     *ActionableFlip1D        `json:"actionable"`
	Outputs        map[string]OutcomeScalar `json:"outputs"`
	ActiveBranches []string                 `json:"active_branches"`
	Citations      []string                 `json:"citations"`
}

// FlipReport1D is returned by Client.Flip.
type FlipReport1D struct {
	Schema           string            `json:"schema"`
	GraphID          string            `json:"graph_id"`
	Axis             string            `json:"axis"`
	StartAt          Scalar            `json:"start_at"`
	AlreadySatisfied bool              `json:"already_satisfied"`
	Targets          []string          `json:"targets"`
	Best             *FlipCandidate1D  `json:"best"`
	Candidates       []FlipCandidate1D `json:"candidates"`
}

// ActionableFlip2D is a step-snapped, re-verified 2D counterfactual point.
type ActionableFlip2D struct {
	Step               Scalar                   `json:"step"`
	TargetAt           Point2D                  `json:"target_at"`
	DeltaX             Scalar                   `json:"delta_x"`
	DeltaY             Scalar                   `json:"delta_y"`
	WeightedL1Distance Scalar                   `json:"weighted_l1_distance"`
	Outputs            map[string]OutcomeScalar `json:"outputs"`
}

// FlipCandidate2D is one 2D weighted-L1 counterfactual flip candidate.
type FlipCandidate2D struct {
	RegimeIndex        int                      `json:"regime_index"`
	TargetAt           Point2D                  `json:"target_at"`
	DeltaX             Scalar                   `json:"delta_x"`
	DeltaY             Scalar                   `json:"delta_y"`
	WeightedL1Distance Scalar                   `json:"weighted_l1_distance"`
	Attained           bool                     `json:"attained"`
	Actionable         *ActionableFlip2D        `json:"actionable"`
	Outputs            map[string]OutcomeScalar `json:"outputs"`
	ActiveBranches     []string                 `json:"active_branches"`
	Citations          []string                 `json:"citations"`
}

// FlipReport2D is returned by Client.Flip2D.
type FlipReport2D struct {
	Schema           string            `json:"schema"`
	GraphID          string            `json:"graph_id"`
	AxisX            string            `json:"axis_x"`
	AxisY            string            `json:"axis_y"`
	StartAt          Point2D           `json:"start_at"`
	WeightX          Scalar            `json:"weight_x"`
	WeightY          Scalar            `json:"weight_y"`
	AlreadySatisfied bool              `json:"already_satisfied"`
	Targets          []string          `json:"targets"`
	Best             *FlipCandidate2D  `json:"best"`
	Candidates       []FlipCandidate2D `json:"candidates"`
}

// MaxNumericDivergence records the point of maximum numeric delta between two graphs.
type MaxNumericDivergence struct {
	At       Scalar `json:"at"`
	Delta    Scalar `json:"delta"`
	AbsDelta Scalar `json:"abs_delta"`
}

// OutputTransition describes how one output changed across a refined segment
// between Graph A and Graph B. Depending on Kind ("num_delta", "sym_transition",
// "set_transition", or "status_change"), the corresponding typed fields are set.
type OutputTransition struct {
	Kind        string          `json:"kind"`
	Changed     bool            `json:"changed,omitempty"`
	DeltaExpr   string          `json:"delta_expr,omitempty"`
	DeltaSlope  Scalar          `json:"delta_slope,omitempty"`
	DeltaAtLo   Scalar          `json:"delta_at_lo,omitempty"`
	DeltaAtHi   Scalar          `json:"delta_at_hi,omitempty"`
	FromSym     string          `json:"-"`
	ToSym       string          `json:"-"`
	Flipped     bool            `json:"flipped,omitempty"`
	Added       []string        `json:"added,omitempty"`
	Removed     []string        `json:"removed,omitempty"`
	FromOutcome *OutcomeFormula `json:"-"`
	ToOutcome   *OutcomeFormula `json:"-"`
}

// UnmarshalJSON decodes both symbolic string and status_change formula object
// shapes for "from" and "to".
func (t *OutputTransition) UnmarshalJSON(data []byte) error {
	type rawTransition struct {
		Kind       string          `json:"kind"`
		Changed    bool            `json:"changed"`
		DeltaExpr  string          `json:"delta_expr"`
		DeltaSlope Scalar          `json:"delta_slope"`
		DeltaAtLo  Scalar          `json:"delta_at_lo"`
		DeltaAtHi  Scalar          `json:"delta_at_hi"`
		From       json.RawMessage `json:"from"`
		To         json.RawMessage `json:"to"`
		Flipped    bool            `json:"flipped"`
		Added      []string        `json:"added"`
		Removed    []string        `json:"removed"`
	}
	var raw rawTransition
	if err := json.Unmarshal(data, &raw); err != nil {
		return err
	}
	*t = OutputTransition{
		Kind:       raw.Kind,
		Changed:    raw.Changed,
		DeltaExpr:  raw.DeltaExpr,
		DeltaSlope: raw.DeltaSlope,
		DeltaAtLo:  raw.DeltaAtLo,
		DeltaAtHi:  raw.DeltaAtHi,
		Flipped:    raw.Flipped,
		Added:      raw.Added,
		Removed:    raw.Removed,
	}
	switch raw.Kind {
	case "sym_transition":
		if len(raw.From) > 0 {
			if err := json.Unmarshal(raw.From, &t.FromSym); err != nil {
				return fmt.Errorf("graphula: decode sym_transition.from: %w", err)
			}
		}
		if len(raw.To) > 0 {
			if err := json.Unmarshal(raw.To, &t.ToSym); err != nil {
				return fmt.Errorf("graphula: decode sym_transition.to: %w", err)
			}
		}
	case "status_change":
		if len(raw.From) > 0 {
			var f OutcomeFormula
			if err := json.Unmarshal(raw.From, &f); err != nil {
				return fmt.Errorf("graphula: decode status_change.from: %w", err)
			}
			t.FromOutcome = &f
		}
		if len(raw.To) > 0 {
			var f OutcomeFormula
			if err := json.Unmarshal(raw.To, &f); err != nil {
				return fmt.Errorf("graphula: decode status_change.to: %w", err)
			}
			t.ToOutcome = &f
		}
	}
	return nil
}

// TransitionSegment1D is one common-refinement interval comparing two graphs.
type TransitionSegment1D struct {
	Index     int                         `json:"index"`
	Interval  Interval                    `json:"interval"`
	RegimeA   int                         `json:"regime_a"`
	RegimeB   int                         `json:"regime_b"`
	AnyChange bool                        `json:"any_change"`
	Outputs   map[string]OutputTransition `json:"outputs"`
}

// TransitionReport1D is returned by Client.Transition.
type TransitionReport1D struct {
	Schema                string                          `json:"schema"`
	GraphAID              string                          `json:"graph_a_id"`
	GraphBID              string                          `json:"graph_b_id"`
	Axis                  string                          `json:"axis"`
	ChangedSegments       int                             `json:"changed_segments"`
	ChangedDomainFraction Scalar                          `json:"changed_domain_fraction"`
	MaxNumericDivergences map[string]MaxNumericDivergence `json:"max_numeric_divergences"`
	SymFlipFractions      map[string]Scalar               `json:"sym_flip_fractions"`
	Segments              []TransitionSegment1D           `json:"segments"`
}

// BoundaryJumpInfo summarizes the nearest boundary or label flip on one axis.
type BoundaryJumpInfo struct {
	At               Scalar               `json:"at"`
	Distance         Scalar               `json:"distance"`
	SignedDelta      Scalar               `json:"signed_delta"`
	NormalizedMargin Scalar               `json:"normalized_margin"`
	Kind             string               `json:"kind"`
	LabelFlips       map[string]LabelFlip `json:"label_flips"`
	TagFlips         map[string]TagFlip   `json:"tag_flips"`
	ValueJumps       map[string]Scalar    `json:"value_jumps"`
	SlopeJumps       map[string]Scalar    `json:"slope_jumps"`
}

// AxisSensitivity reports exact local slope and nearest flips for one bounded axis.
type AxisSensitivity struct {
	Axis                string            `json:"axis"`
	Unit                *string           `json:"unit"`
	CurrentValue        Scalar            `json:"current_value"`
	Min                 Scalar            `json:"min"`
	Max                 Scalar            `json:"max"`
	RegimesCount        int               `json:"regimes_count"`
	BoundariesCount     int               `json:"boundaries_count"`
	PrunedZeroInfluence bool              `json:"pruned_zero_influence"`
	LocalSlopes         map[string]Scalar `json:"local_slopes"`
	NearestBoundary     *BoundaryJumpInfo `json:"nearest_boundary"`
	NearestLabelFlip    *BoundaryJumpInfo `json:"nearest_label_flip"`
}

// RankAxesReport is returned by Client.RankAxes.
type RankAxesReport struct {
	Schema               string                   `json:"schema"`
	GraphID              string                   `json:"graph_id"`
	Outputs              []string                 `json:"outputs"`
	BaseOutputs          map[string]OutcomeScalar `json:"base_outputs"`
	Axes                 []AxisSensitivity        `json:"axes"`
	SetAxes              []SetAxisSensitivity     `json:"set_axes,omitempty"`
	SkippedUnboundedAxes []string                 `json:"skipped_unbounded_axes"`
}

// MaxRecordDelta identifies the record with largest numeric drift in batch --compare.
type MaxRecordDelta struct {
	RecordID string `json:"record_id"`
	Delta    Scalar `json:"delta"`
}

// BatchItem is one evaluated record in BatchReport.
type BatchItem struct {
	ID             string                   `json:"id"`
	Defaulted      []string                 `json:"defaulted,omitempty"`
	Outputs        map[string]OutcomeScalar `json:"outputs"`
	ActiveBranches []string                 `json:"active_branches"`
	CompareOutputs map[string]OutcomeScalar `json:"compare_outputs,omitempty"`
	Drifted        bool                     `json:"drifted,omitempty"`
	LabelChanges   map[string]LabelFlip     `json:"label_changes,omitempty"`
	NumericDeltas  map[string]Scalar        `json:"numeric_deltas,omitempty"`
	TagChanges     map[string]TagFlip       `json:"tag_changes,omitempty"`
}

// BatchSummary is the final summary object emitted by Client.BatchStream (--jsonl).
type BatchSummary struct {
	Schema           string                    `json:"schema"`
	Kind             string                    `json:"kind"`
	GraphAID         string                    `json:"graph_a_id"`
	GraphBID         *string                   `json:"graph_b_id"`
	TotalRecords     int                       `json:"total_records"`
	DriftedRecords   int                       `json:"drifted_records"`
	DefaultedRecords int                       `json:"defaulted_records,omitempty"`
	StatusCounts     map[string]map[string]int `json:"status_counts"`
	CategoryCounts   map[string]map[string]int `json:"category_counts"`
	TransitionMatrix map[string]map[string]int `json:"transition_matrix"`
	MaxNumericDeltas map[string]MaxRecordDelta `json:"max_numeric_deltas"`
}

// BatchReport is returned by Client.Batch.
type BatchReport struct {
	Schema           string                    `json:"schema"`
	GraphAID         string                    `json:"graph_a_id"`
	GraphBID         *string                   `json:"graph_b_id"`
	TotalRecords     int                       `json:"total_records"`
	DriftedRecords   int                       `json:"drifted_records"`
	DefaultedRecords int                       `json:"defaulted_records,omitempty"`
	StatusCounts     map[string]map[string]int `json:"status_counts"`
	CategoryCounts   map[string]map[string]int `json:"category_counts"`
	TransitionMatrix map[string]map[string]int `json:"transition_matrix"`
	MaxNumericDeltas map[string]MaxRecordDelta `json:"max_numeric_deltas"`
	Items            []BatchItem               `json:"items"`
}

// ActiveRule is a node provenance entry inside ExplainReport.
type ActiveRule struct {
	NodeID      string   `json:"node_id"`
	Description *string  `json:"description"`
	Citations   []string `json:"citations"`
}

// ExplainRecommendation summarizes the smallest verified flip for ExplainReport.
type ExplainRecommendation struct {
	Axis             string  `json:"axis"`
	CurrentValue     Scalar  `json:"current_value"`
	ExactTarget      Scalar  `json:"exact_target"`
	ExactDelta       Scalar  `json:"exact_delta"`
	Attained         bool    `json:"attained"`
	ActionableTarget *Scalar `json:"actionable_target"`
	ActionableDelta  *Scalar `json:"actionable_delta"`
	Step             *Scalar `json:"step"`
	Summary          string  `json:"summary"`
}

// ExplainSetRecommendation summarizes the smallest verified set-edit flip for ExplainReport.
type ExplainSetRecommendation struct {
	Axis       string   `json:"axis"`
	CurrentSet []string `json:"current_set"`
	TargetSet  []string `json:"target_set"`
	Add        []string `json:"add"`
	Remove     []string `json:"remove"`
	Distance   int      `json:"distance"`
	Summary    string   `json:"summary"`
}

// ExplainReport is returned by Client.Explain.
type ExplainReport struct {
	Schema              string                    `json:"schema"`
	GraphID             string                    `json:"graph_id"`
	GraphTitle          string                    `json:"graph_title"`
	Stability           string                    `json:"stability"`
	Headline            string                    `json:"headline"`
	DecisionLines       []string                  `json:"decision_lines"`
	StabilitySummary    string                    `json:"stability_summary"`
	ClosestTippingPoint *string                   `json:"closest_tipping_point"`
	Defaulted           []string                  `json:"defaulted,omitempty"`
	BaseOutputs         map[string]OutcomeScalar  `json:"base_outputs"`
	ActiveBranches      []string                  `json:"active_branches"`
	ActiveRules         []ActiveRule              `json:"active_rules"`
	Recommendation      *ExplainRecommendation    `json:"recommendation"`
	SetAxes             []SetAxisSensitivity      `json:"set_axes,omitempty"`
	SetRecommendation   *ExplainSetRecommendation `json:"set_recommendation,omitempty"`
}

// BinaryMetrics holds exact rational binary classification metrics.
type BinaryMetrics struct {
	PositiveLabel string  `json:"positive_label"`
	TP            int     `json:"tp"`
	FP            int     `json:"fp"`
	TN            int     `json:"tn"`
	FN            int     `json:"fn"`
	Precision     *Scalar `json:"precision"`
	Recall        *Scalar `json:"recall"`
	FPR           *Scalar `json:"fpr"`
	FNR           *Scalar `json:"fnr"`
	F1            *Scalar `json:"f1"`
}

// BranchBlame tracks per-branch correct/incorrect/FP/FN counts.
type BranchBlame struct {
	BranchID  string `json:"branch_id"`
	Total     int    `json:"total"`
	Correct   int    `json:"correct"`
	Incorrect int    `json:"incorrect"`
	FP        int    `json:"fp"`
	FN        int    `json:"fn"`
}

// ErrorForensic describes one misclassified record and its closest flip axis.
type ErrorForensic struct {
	ID                      string   `json:"id"`
	Expected                string   `json:"expected"`
	Predicted               string   `json:"predicted"`
	ErrorKind               string   `json:"error_kind"`
	MarginClass             string   `json:"margin_class"`
	ActiveBranches          []string `json:"active_branches"`
	ClosestAxis             *string  `json:"closest_axis"`
	ClosestDelta            *Scalar  `json:"closest_delta"`
	ClosestNormalizedMargin *Scalar  `json:"closest_normalized_margin"`
	FlipDetail              *string  `json:"flip_detail"`
}

// SingleCalibration holds calibration results for one graph.
type SingleCalibration struct {
	GraphID             string                    `json:"graph_id"`
	TotalRecords        int                       `json:"total_records"`
	LabeledRecords      int                       `json:"labeled_records"`
	DeterminedRecords   int                       `json:"determined_records"`
	UnresolvedRecords   int                       `json:"unresolved_records"`
	OutsideScopeRecords int                       `json:"outside_scope_records"`
	CorrectRecords      int                       `json:"correct_records"`
	IncorrectRecords    int                       `json:"incorrect_records"`
	Accuracy            *Scalar                   `json:"accuracy"`
	ConfusionMatrix     map[string]map[string]int `json:"confusion_matrix"`
	Binary              *BinaryMetrics            `json:"binary"`
	BranchBlame         []BranchBlame             `json:"branch_blame"`
	ErrorForensics      []ErrorForensic           `json:"error_forensics"`
}

// CalibrationComparison compares Graph A against Graph B on the same corpus.
type CalibrationComparison struct {
	GraphB        SingleCalibration `json:"graph_b"`
	FixedIDs      []string          `json:"fixed_ids"`
	RegressedIDs  []string          `json:"regressed_ids"`
	StillWrongIDs []string          `json:"still_wrong_ids"`
	AccuracyDelta *Scalar           `json:"accuracy_delta"`
	FPDelta       *int              `json:"fp_delta"`
	FNDelta       *int              `json:"fn_delta"`
}

// CalibrateReport is returned by Client.Calibrate.
type CalibrateReport struct {
	Schema        string                 `json:"schema"`
	Output        string                 `json:"output"`
	PositiveLabel *string                `json:"positive_label"`
	Primary       SingleCalibration      `json:"primary"`
	Comparison    *CalibrationComparison `json:"comparison,omitempty"`
}

// EvalSummary holds exact confusion counts and rational metrics on a corpus split.
type EvalSummary struct {
	LabeledRecords    int     `json:"labeled_records"`
	DeterminedRecords int     `json:"determined_records"`
	TP                int     `json:"tp"`
	FP                int     `json:"fp"`
	TN                int     `json:"tn"`
	FN                int     `json:"fn"`
	Unresolved        int     `json:"unresolved"`
	OutsideScope      int     `json:"outside_scope"`
	Precision         *Scalar `json:"precision"`
	Recall            *Scalar `json:"recall"`
	FPR               *Scalar `json:"fpr"`
	FNR               *Scalar `json:"fnr"`
	Accuracy          *Scalar `json:"accuracy"`
	F1                *Scalar `json:"f1"`
	WeightedCost      Scalar  `json:"weighted_cost"`
}

// FoldResult1D holds train/val evidence and optimal intervals for one 1D fold.
type FoldResult1D struct {
	Fold             int          `json:"fold"`
	TrainRecords     int          `json:"train_records"`
	ValRecords       int          `json:"val_records"`
	BestWitness      *Scalar      `json:"best_witness"`
	BestMargin       *Scalar      `json:"best_margin"`
	Train            *EvalSummary `json:"train"`
	Val              *EvalSummary `json:"val"`
	OptimalIntervals []Interval   `json:"optimal_intervals"`
}

// Consensus1D holds the exact intersection of per-fold 1D optimal interval sets.
type Consensus1D struct {
	Empty         bool       `json:"empty"`
	Intervals     []Interval `json:"intervals"`
	TotalWidth    Scalar     `json:"total_width"`
	WidthFraction Scalar     `json:"width_fraction"`
	Witness       *Scalar    `json:"witness"`
	Margin        *Scalar    `json:"margin"`
}

// KFoldReport1D holds deterministic k-fold validation and consensus for Client.Tune.
type KFoldReport1D struct {
	K              int            `json:"k"`
	EvaluatedFolds int            `json:"evaluated_folds"`
	AggregateVal   EvalSummary    `json:"aggregate_val"`
	Folds          []FoldResult1D `json:"folds"`
	Consensus      Consensus1D    `json:"consensus"`
}

// FoldResult2D holds train/val evidence for one 2D fold.
type FoldResult2D struct {
	Fold                int          `json:"fold"`
	TrainRecords        int          `json:"train_records"`
	ValRecords          int          `json:"val_records"`
	BestWitness         *Point2D     `json:"best_witness"`
	BestMargin          *Scalar      `json:"best_margin"`
	Train               *EvalSummary `json:"train"`
	Val                 *EvalSummary `json:"val"`
	OptimalCellsCount   int          `json:"optimal_cells_count"`
	OptimalRegionsCount int          `json:"optimal_regions_count"`
	OptimalAreaFraction Scalar       `json:"optimal_area_fraction"`
}

// Consensus2D holds the exact intersection of per-fold 2D optimal region sets.
type Consensus2D struct {
	Empty        bool        `json:"empty"`
	CellsCount   int         `json:"cells_count"`
	Cells        [][]Point2D `json:"cells"`
	TotalArea    Scalar      `json:"total_area"`
	AreaFraction Scalar      `json:"area_fraction"`
	Witness      *Point2D    `json:"witness"`
	Margin       *Scalar     `json:"margin"`
}

// KFoldReport2D holds deterministic k-fold validation and consensus for Client.Tune2D.
type KFoldReport2D struct {
	K              int            `json:"k"`
	EvaluatedFolds int            `json:"evaluated_folds"`
	AggregateVal   EvalSummary    `json:"aggregate_val"`
	Folds          []FoldResult2D `json:"folds"`
	Consensus      Consensus2D    `json:"consensus"`
}

// TuneInterval is one exact constant-confusion 1D interval from Client.Tune.
type TuneInterval struct {
	Index         int      `json:"index"`
	Interval      string   `json:"interval"`
	Lo            Scalar   `json:"lo"`
	LoInc         bool     `json:"lo_inc"`
	Hi            Scalar   `json:"hi"`
	HiInc         bool     `json:"hi_inc"`
	Width         Scalar   `json:"width"`
	Margin        Scalar   `json:"margin"`
	Witness       Scalar   `json:"witness"`
	SimpleWitness Scalar   `json:"simple_witness"`
	TP            int      `json:"tp"`
	FP            int      `json:"fp"`
	TN            int      `json:"tn"`
	FN            int      `json:"fn"`
	Unresolved    int      `json:"unresolved"`
	OutsideScope  int      `json:"outside_scope"`
	Precision     *Scalar  `json:"precision"`
	Recall        *Scalar  `json:"recall"`
	FPR           *Scalar  `json:"fpr"`
	FNR           *Scalar  `json:"fnr"`
	Accuracy      *Scalar  `json:"accuracy"`
	F1            *Scalar  `json:"f1"`
	WeightedCost  Scalar   `json:"weighted_cost"`
	Feasible      bool     `json:"feasible"`
	LeftFlipIDs   []string `json:"left_flip_ids"`
	RightFlipIDs  []string `json:"right_flip_ids"`
}

// TuneReport is returned by Client.Tune.
type TuneReport struct {
	Schema           string         `json:"schema"`
	GraphID          string         `json:"graph_id"`
	Axis             string         `json:"axis"`
	Lo               Scalar         `json:"lo"`
	Hi               Scalar         `json:"hi"`
	Output           string         `json:"output"`
	PositiveLabel    string         `json:"positive_label"`
	Objective        TuneObjective  `json:"objective"`
	FPCost           Scalar         `json:"fp_cost"`
	FNCost           Scalar         `json:"fn_cost"`
	TotalRecords     int            `json:"total_records"`
	EvaluatedRecords int            `json:"evaluated_records"`
	SkippedUnlabeled int            `json:"skipped_unlabeled"`
	Best             *TuneInterval  `json:"best"`
	ParetoFrontier   []TuneInterval `json:"pareto_frontier"`
	Intervals        []TuneInterval `json:"intervals"`
	HeldOut          *EvalSummary   `json:"held_out,omitempty"`
	KFold            *KFoldReport1D `json:"kfold,omitempty"`
}

// TuneCounters2D exposes machine-independent work counts from exact 2D tuning.
type TuneCounters2D struct {
	RecordClassifications int `json:"record_classifications"`
	PointEvaluations      int `json:"point_evaluations"`
	Cells                 int `json:"cells"`
	DualEdges             int `json:"dual_edges"`
	OwnerUpdates          int `json:"owner_updates"`
	PeakActiveCells       int `json:"peak_active_cells"`
	PeakQueuedEvents      int `json:"peak_queued_events"`
	WideSums              int `json:"wide_sums"`
	Regions               int `json:"regions"`
	PhantomEdges          int `json:"phantom_edges"`
	PeakOpenRegions       int `json:"peak_open_regions"`
}

// TuneCell2D is one exact convex polygon cell in 2D joint parameter tuning.
type TuneCell2D struct {
	Index        int       `json:"index"`
	Vertices     []Point2D `json:"vertices"`
	Area         Scalar    `json:"area"`
	AreaFraction Scalar    `json:"area_fraction"`
	Witness      Point2D   `json:"witness"`
	TP           int       `json:"tp"`
	FP           int       `json:"fp"`
	TN           int       `json:"tn"`
	FN           int       `json:"fn"`
	Unresolved   int       `json:"unresolved"`
	OutsideScope int       `json:"outside_scope"`
	Precision    *Scalar   `json:"precision"`
	Recall       *Scalar   `json:"recall"`
	FPR          *Scalar   `json:"fpr"`
	FNR          *Scalar   `json:"fnr"`
	Accuracy     *Scalar   `json:"accuracy"`
	F1           *Scalar   `json:"f1"`
	WeightedCost Scalar    `json:"weighted_cost"`
	Feasible     bool      `json:"feasible"`
}

// RegionBoundaryChange names a record whose class changes across a region border.
type RegionBoundaryChange struct {
	ID   string `json:"id"`
	From string `json:"from"`
	To   string `json:"to"`
}

// RegionBoundary2D describes the border between a region and a neighboring region.
type RegionBoundary2D struct {
	Neighbor     int                    `json:"neighbor"`
	ChangesCount int                    `json:"changes_count"`
	Changes      []RegionBoundaryChange `json:"changes"`
}

// TuneRegion2D is a maximal union of adjacent 2D cells with identical record classes.
type TuneRegion2D struct {
	Index        int                `json:"index"`
	Area         Scalar             `json:"area"`
	AreaFraction Scalar             `json:"area_fraction"`
	Margin       Scalar             `json:"margin"`
	Witness      Point2D            `json:"witness"`
	Feasible     bool               `json:"feasible"`
	Pieces       int                `json:"pieces"`
	LargestCell  TuneCell2D         `json:"largest_cell"`
	Cells        []int              `json:"cells"`
	Boundaries   []RegionBoundary2D `json:"boundaries"`
}

// TuneReport2D is returned by Client.Tune2D.
type TuneReport2D struct {
	Schema               string         `json:"schema"`
	GraphID              string         `json:"graph_id"`
	AxisX                string         `json:"axis_x"`
	XLo                  Scalar         `json:"x_lo"`
	XHi                  Scalar         `json:"x_hi"`
	AxisY                string         `json:"axis_y"`
	YLo                  Scalar         `json:"y_lo"`
	YHi                  Scalar         `json:"y_hi"`
	TotalArea            Scalar         `json:"total_area"`
	Output               string         `json:"output"`
	PositiveLabel        string         `json:"positive_label"`
	Objective            TuneObjective  `json:"objective"`
	FPCost               Scalar         `json:"fp_cost"`
	FNCost               Scalar         `json:"fn_cost"`
	TotalRecords         int            `json:"total_records"`
	EvaluatedRecords     int            `json:"evaluated_records"`
	SkippedUnlabeled     int            `json:"skipped_unlabeled"`
	SeparatingLinesCount int            `json:"separating_lines_count"`
	CellsCount           int            `json:"cells_count"`
	CellsListed          bool           `json:"cells_listed"`
	Counters             TuneCounters2D `json:"counters"`
	RegionsCount         int            `json:"regions_count"`
	OptimalRegionsCount  int            `json:"optimal_regions_count"`
	MaxBorderRecords     *int           `json:"max_border_records"`
	BestRegion           *TuneRegion2D  `json:"best_region"`
	Regions              []TuneRegion2D `json:"regions"`
	OptimalAreaFraction  Scalar         `json:"optimal_area_fraction"`
	OptimalCellsCount    int            `json:"optimal_cells_count"`
	Best                 *TuneCell2D    `json:"best"`
	ParetoFrontier       []TuneCell2D   `json:"pareto_frontier"`
	Cells                []TuneCell2D   `json:"cells"`
	HeldOut              *EvalSummary   `json:"held_out,omitempty"`
	KFold                *KFoldReport2D `json:"kfold,omitempty"`
}

// TuneLineReport is returned by Client.TuneLine.
type TuneLineReport struct {
	TuneReport
	Origin    map[string]Scalar `json:"origin"`
	Direction map[string]Scalar `json:"direction"`
	BestPoint map[string]Scalar `json:"best_point"`
}

// DescentBound specifies explicit [Min, Max] box bounds for one descent parameter.
type DescentBound struct {
	Min Scalar `json:"min"`
	Max Scalar `json:"max"`
}

// DescentStep records one accepted exact line-search step during Client.Descent.
type DescentStep struct {
	StepIndex      int               `json:"step_index"`
	Iter           int               `json:"iter"`
	DirectionIndex int               `json:"direction_index"`
	Direction      map[string]Scalar `json:"direction"`
	From           map[string]Scalar `json:"from"`
	To             map[string]Scalar `json:"to"`
	TLo            Scalar            `json:"t_lo"`
	THi            Scalar            `json:"t_hi"`
	TStar          Scalar            `json:"t_star"`
	Interval       string            `json:"interval"`
	Margin         Scalar            `json:"margin"`
	Before         EvalSummary       `json:"before"`
	After          EvalSummary       `json:"after"`
}

// DirectionCheck records the exact line-search verification for one searched direction at final_point.
type DirectionCheck struct {
	DirectionIndex    int               `json:"direction_index"`
	Direction         map[string]Scalar `json:"direction"`
	TLo               Scalar            `json:"t_lo"`
	THi               Scalar            `json:"t_hi"`
	IntervalsCount    int               `json:"intervals_count"`
	BestT             *Scalar           `json:"best_t"`
	BestMargin        *Scalar           `json:"best_margin"`
	BestEval          *EvalSummary      `json:"best_eval"`
	ImprovesObjective bool              `json:"improves_objective"`
}

// DescentCertificate certifies directional optimality along the fixed searched direction set.
type DescentCertificate struct {
	Status            string            `json:"status"`
	Certified         bool              `json:"certified"`
	ScopeLabel        string            `json:"scope_label"`
	VerifiedAt        map[string]Scalar `json:"verified_at"`
	DirectionsChecked []DirectionCheck  `json:"directions_checked"`
}

// DescentRestart holds the full trace of one seeded descent restart.
type DescentRestart struct {
	RestartIndex  int                `json:"restart_index"`
	StartPoint    map[string]Scalar  `json:"start_point"`
	StartEval     EvalSummary        `json:"start_eval"`
	FinalPoint    map[string]Scalar  `json:"final_point"`
	FinalEval     EvalSummary        `json:"final_eval"`
	FinalFeasible bool               `json:"final_feasible"`
	ItersUsed     int                `json:"iters_used"`
	LineSearches  int                `json:"line_searches"`
	Steps         []DescentStep      `json:"steps"`
	Certificate   DescentCertificate `json:"certificate"`
}

// DescentReport is returned by Client.Descent.
type DescentReport struct {
	Schema            string                  `json:"schema"`
	GraphID           string                  `json:"graph_id"`
	Output            string                  `json:"output"`
	PositiveLabel     string                  `json:"positive_label"`
	Objective         TuneObjective           `json:"objective"`
	FPCost            Scalar                  `json:"fp_cost"`
	FNCost            Scalar                  `json:"fn_cost"`
	Params            []string                `json:"params"`
	Bounds            map[string]DescentBound `json:"bounds"`
	Directions        []map[string]Scalar     `json:"directions"`
	Seed              uint64                  `json:"seed"`
	RestartsRequested int                     `json:"restarts_requested"`
	MaxIters          int                     `json:"max_iters"`
	TotalRecords      int                     `json:"total_records"`
	EvaluatedRecords  int                     `json:"evaluated_records"`
	SkippedUnlabeled  int                     `json:"skipped_unlabeled"`
	ScopeLabel        string                  `json:"scope_label"`
	BestRestartIndex  int                     `json:"best_restart_index"`
	FinalPoint        map[string]Scalar       `json:"final_point"`
	FinalEval         *EvalSummary            `json:"final_eval"`
	Certificate       DescentCertificate      `json:"certificate"`
	Restarts          []DescentRestart        `json:"restarts"`
	HeldOut           *EvalSummary            `json:"held_out,omitempty"`
}

// OmissionChange records one output change triggered by probing an omitted or default-valued input.
type OmissionChange struct {
	Record       string        `json:"record"`
	Input        string        `json:"input"`
	InputKind    string        `json:"input_kind"`
	Source       string        `json:"source"`
	Assumed      *string       `json:"assumed"`
	Probe        string        `json:"probe"`
	ProbeValue   *string       `json:"probe_value"`
	WitnessValue *string       `json:"witness_value,omitempty"`
	FlipDistance *Scalar       `json:"flip_distance,omitempty"`
	Attained     *bool         `json:"attained,omitempty"`
	Output       string        `json:"output"`
	From         OutcomeScalar `json:"from"`
	To           OutcomeScalar `json:"to"`
}

// UnprovenInput records an audited input whose domain could not be proven invariant (fail-closed).
type UnprovenInput struct {
	Input     string  `json:"input"`
	InputKind string  `json:"input_kind"`
	Source    string  `json:"source"`
	Assumed   *string `json:"assumed"`
	Reason    string  `json:"reason"`
}

// OmissionRecordReport summarizes omission sensitivity for a single JSONL record.
type OmissionRecordReport struct {
	Record          string                   `json:"record"`
	BaseOutputs     map[string]OutcomeScalar `json:"base_outputs"`
	AuditedInputs   []string                 `json:"audited_inputs"`
	SafeInputs      []string                 `json:"safe_inputs"`
	SensitiveInputs []string                 `json:"sensitive_inputs"`
	UnprovenInputs  []UnprovenInput          `json:"unproven_inputs"`
	Changes         []OmissionChange         `json:"changes"`
}

// OmissionsReport is returned by Client.Omissions.
type OmissionsReport struct {
	Schema              string                 `json:"schema"`
	GraphID             string                 `json:"graph_id"`
	Outputs             []string               `json:"outputs"`
	AbsentOnly          bool                   `json:"absent_only"`
	StrictMissing       bool                   `json:"strict_missing"`
	TotalRecords        int                    `json:"total_records"`
	RecordsWithChanges  int                    `json:"records_with_changes"`
	RecordsWithUnproven int                    `json:"records_with_unproven"`
	TotalChanges        int                    `json:"total_changes"`
	Changes             []OmissionChange       `json:"changes"`
	Items               []OmissionRecordReport `json:"items"`
}

// HasUnsafeAssumptions reports whether any audited input changed an output or could not be proven safe.
func (r *OmissionsReport) HasUnsafeAssumptions() bool {
	if r == nil {
		return false
	}
	return r.RecordsWithChanges > 0 || r.RecordsWithUnproven > 0
}

// SetFlipCandidate describes one exact minimal set edit (`Add` + `Remove`) on a set-valued circumstance.
type SetFlipCandidate struct {
	Add             []string                 `json:"add"`
	Remove          []string                 `json:"remove"`
	Distance        int                      `json:"distance"`
	TargetSet       []string                 `json:"target_set"`
	OutputsAtTarget map[string]OutcomeScalar `json:"outputs_at_target"`
	ActiveBranches  []string                 `json:"active_branches"`
	Citations       []string                 `json:"citations"`
}

// SetMemberFlip describes a single-member toggle (`add` or `remove`) that changes an output.
type SetMemberFlip struct {
	Member     string               `json:"member"`
	Action     string               `json:"action"`
	LabelFlips map[string]LabelFlip `json:"label_flips"`
	TagFlips   map[string]TagFlip   `json:"tag_flips"`
	ValueJumps map[string]Scalar    `json:"value_jumps"`
}

// SetAxisSensitivity reports exact edit-distance flip sensitivity for one set-valued circumstance.
type SetAxisSensitivity struct {
	Axis                string            `json:"axis"`
	CurrentSet          []string          `json:"current_set"`
	UniverseSize        int               `json:"universe_size"`
	ActiveMembers       []string          `json:"active_members"`
	PrunedMembers       []string          `json:"pruned_members"`
	PrunedZeroInfluence bool              `json:"pruned_zero_influence"`
	SearchTruncated     bool              `json:"search_truncated"`
	MinFlipDistance     *int              `json:"min_flip_distance"`
	NearestFlip         *SetFlipCandidate `json:"nearest_flip"`
	SingleMemberFlips   []SetMemberFlip   `json:"single_member_flips"`
}

// SetRegime is one exact grouped outcome regime over a discrete set-valued circumstance axis.
type SetRegime struct {
	Index            int                      `json:"index"`
	SubsetCount      int                      `json:"subset_count"`
	CoverageFraction Scalar                   `json:"coverage_fraction"`
	MustInclude      []string                 `json:"must_include"`
	MustExclude      []string                 `json:"must_exclude"`
	Witness          []string                 `json:"witness"`
	Outputs          map[string]OutcomeScalar `json:"outputs"`
	ActiveBranches   []string                 `json:"active_branches"`
	Citations        []string                 `json:"citations"`
}

// SetTransition describes a single-member flip transition between two SetRegime entries.
type SetTransition struct {
	FromRegime          int                  `json:"from_regime"`
	ToRegime            int                  `json:"to_regime"`
	Member              string               `json:"member"`
	Action              string               `json:"action"`
	WitnessFrom         []string             `json:"witness_from"`
	WitnessTo           []string             `json:"witness_to"`
	ValueJumps          map[string]Scalar    `json:"value_jumps"`
	LabelFlips          map[string]LabelFlip `json:"label_flips"`
	TagFlips            map[string]TagFlip   `json:"tag_flips"`
	ActivatedBranches   []string             `json:"activated_branches"`
	DeactivatedBranches []string             `json:"deactivated_branches"`
}

// SetAtlas is returned by Client.AtlasSet.
type SetAtlas struct {
	Schema           string              `json:"schema"`
	GraphID          string              `json:"graph_id"`
	Axis             string              `json:"axis"`
	AxisKind         string              `json:"axis_kind"`
	Outputs          []string            `json:"outputs"`
	Universe         []string            `json:"universe"`
	ActiveMembers    []string            `json:"active_members"`
	PrunedMembers    []string            `json:"pruned_members"`
	TotalSubsets     int                 `json:"total_subsets"`
	Circumstances    map[string]string   `json:"-"`
	SetCircumstances map[string][]string `json:"-"`
	FixedParams      map[string]*Scalar  `json:"fixed_params"`
	Defaulted        []string            `json:"defaulted,omitempty"`
	Regimes          []SetRegime         `json:"regimes"`
	Transitions      []SetTransition     `json:"transitions"`
}

func (a SetAtlas) MarshalJSON() ([]byte, error) {
	type alias SetAtlas
	circs, err := encodeCircumstancesMap(a.Circumstances, a.SetCircumstances)
	if err != nil {
		return nil, err
	}
	return json.Marshal(struct {
		alias
		Circumstances map[string]any `json:"circumstances"`
	}{
		alias:         alias(a),
		Circumstances: circs,
	})
}

func (a *SetAtlas) UnmarshalJSON(data []byte) error {
	type alias SetAtlas
	var aux struct {
		*alias
		RawCircs map[string]json.RawMessage `json:"circumstances"`
	}
	aux.alias = (*alias)(a)
	if err := json.Unmarshal(data, &aux); err != nil {
		return err
	}
	sc, sets, err := decodeCircumstancesMap(aux.RawCircs)
	if err != nil {
		return err
	}
	a.Circumstances = sc
	a.SetCircumstances = sets
	return nil
}

// SetMigration is one grouped v1->v2 change over a set-valued circumstance axis.
type SetMigration struct {
	SubsetCount int                      `json:"subset_count"`
	Fraction    Scalar                   `json:"fraction"`
	Witness     []string                 `json:"witness"`
	OutputsA    map[string]OutcomeScalar `json:"outputs_a"`
	OutputsB    map[string]OutcomeScalar `json:"outputs_b"`
	ValueJumps  map[string]Scalar        `json:"value_jumps"`
	LabelFlips  map[string]LabelFlip     `json:"label_flips"`
	TagFlips    map[string]TagFlip       `json:"tag_flips"`
}

// SetTransitionReport is returned by Client.TransitionSet.
type SetTransitionReport struct {
	Schema          string         `json:"schema"`
	GraphAID        string         `json:"graph_a_id"`
	GraphBID        string         `json:"graph_b_id"`
	Axis            string         `json:"axis"`
	AxisKind        string         `json:"axis_kind"`
	Outputs         []string       `json:"outputs"`
	Universe        []string       `json:"universe"`
	ActiveMembers   []string       `json:"active_members"`
	PrunedMembers   []string       `json:"pruned_members"`
	TotalSubsets    int            `json:"total_subsets"`
	ChangedSubsets  int            `json:"changed_subsets"`
	ChangedFraction Scalar         `json:"changed_fraction"`
	Migrations      []SetMigration `json:"migrations"`
}

// FlipSetReport is returned by Client.FlipSet.
type FlipSetReport struct {
	Schema           string                   `json:"schema"`
	GraphID          string                   `json:"graph_id"`
	Axis             string                   `json:"axis"`
	AxisKind         string                   `json:"axis_kind"`
	StartSet         []string                 `json:"start_set"`
	StartOutputs     map[string]OutcomeScalar `json:"start_outputs"`
	Targets          []string                 `json:"targets"`
	AlreadySatisfied bool                     `json:"already_satisfied"`
	ActiveMembers    []string                 `json:"active_members"`
	PrunedMembers    []string                 `json:"pruned_members"`
	Best             *SetFlipCandidate        `json:"best"`
	Candidates       []SetFlipCandidate       `json:"candidates"`
}

// LocalCellFormula holds one output's exact local affine formula or symbolic/set outcome inside a multi-D cell.
type LocalCellFormula struct {
	Status    string            `json:"status"`
	Type      string            `json:"type,omitempty"`
	Constant  *Scalar           `json:"constant,omitempty"`
	Coeffs    map[string]Scalar `json:"coeffs,omitempty"`
	Formula   string            `json:"formula,omitempty"`
	Sym       string            `json:"-"`
	SetValues []string          `json:"-"`
	Missing   string            `json:"missing,omitempty"`
	Boundary  string            `json:"boundary,omitempty"`
}

func (f *LocalCellFormula) UnmarshalJSON(data []byte) error {
	type alias LocalCellFormula
	var aux struct {
		*alias
		RawValue json.RawMessage `json:"value"`
	}
	aux.alias = (*alias)(f)
	if err := json.Unmarshal(data, &aux); err != nil {
		return err
	}
	if len(aux.RawValue) > 0 && string(aux.RawValue) != "null" {
		switch f.Type {
		case "sym":
			if err := json.Unmarshal(aux.RawValue, &f.Sym); err != nil {
				return err
			}
		case "set":
			if err := json.Unmarshal(aux.RawValue, &f.SetValues); err != nil {
				return err
			}
		}
	}
	return nil
}

// LocalCellOutput pairs an output's point value with its local affine/symbolic formula inside the active cell.
type LocalCellOutput struct {
	Value   OutcomeScalar    `json:"value"`
	Formula LocalCellFormula `json:"formula"`
}

// LocalCellAxisClearance gives exact 1-axis clearance to one wall along an active parameter.
type LocalCellAxisClearance struct {
	Direction int    `json:"direction"`
	Distance  Scalar `json:"distance"`
	HitValue  Scalar `json:"hit_value"`
}

// LocalCellWallSource identifies the graph node and branch/condition that generated a cell wall.
type LocalCellWallSource struct {
	Node   string `json:"node"`
	Kind   string `json:"kind"`
	Detail string `json:"detail"`
}

// LocalCellWall is one exact affine half-space bounding the active multi-D local cell.
type LocalCellWall struct {
	ID             int                               `json:"id"`
	Formula        string                            `json:"formula"`
	Coeffs         map[string]Scalar                 `json:"coeffs"`
	Op             string                            `json:"op"`
	RHS            Scalar                            `json:"rhs"`
	IsParamBound   bool                              `json:"is_param_bound"`
	Slack          *Scalar                           `json:"slack,omitempty"`
	L1Norm         *Scalar                           `json:"l1_norm,omitempty"`
	LinfClearance  *Scalar                           `json:"linf_clearance,omitempty"`
	TouchPoint     map[string]Scalar                 `json:"touch_point,omitempty"`
	AxisClearances map[string]LocalCellAxisClearance `json:"axis_clearances,omitempty"`
	Sources        []LocalCellWallSource             `json:"sources,omitempty"`
}

// LocalCellBoxBound is the exact [min, max] extent of one axis in the inscribed L-inf solid core.
type LocalCellBoxBound struct {
	Min Scalar `json:"min"`
	Max Scalar `json:"max"`
}

// LocalCellSolidCore is the largest inscribed L-inf hypercube guaranteed to lie inside the local cell.
type LocalCellSolidCore struct {
	Center              map[string]Scalar            `json:"center"`
	LinfRadius          *Scalar                      `json:"linf_radius"`
	Unbounded           bool                         `json:"unbounded"`
	Closed              bool                         `json:"closed"`
	OnBoundary          bool                         `json:"on_boundary"`
	TightestWalls       []int                        `json:"tightest_walls"`
	BoxBounds           map[string]LocalCellBoxBound `json:"box_bounds,omitempty"`
	PolicyLinfRadius    *Scalar                      `json:"policy_linf_radius,omitempty"`
	PolicyClosed        bool                         `json:"policy_closed,omitempty"`
	TightestPolicyWalls []int                        `json:"tightest_policy_walls,omitempty"`
}

// LocalCellAxisReach reports exact per-axis headroom/runway to the nearest lower and upper cell walls.
type LocalCellAxisReach struct {
	Axis           string  `json:"axis"`
	At             Scalar  `json:"at"`
	LowerClearance *Scalar `json:"lower_clearance"`
	LowerBound     *Scalar `json:"lower_bound"`
	LowerClosed    bool    `json:"lower_closed"`
	LowerWallID    *int    `json:"lower_wall_id"`
	UpperClearance *Scalar `json:"upper_clearance"`
	UpperBound     *Scalar `json:"upper_bound"`
	UpperClosed    bool    `json:"upper_closed"`
	UpperWallID    *int    `json:"upper_wall_id"`
}

// LocalCellReport is returned by Client.LocalCell.
type LocalCellReport struct {
	Schema             string                        `json:"schema"`
	Kind               string                        `json:"kind"`
	GraphID            string                        `json:"graph_id"`
	CellID             string                        `json:"cell_id"`
	ActiveAxes         []string                      `json:"active_axes"`
	ActiveSetAxes      []string                      `json:"active_set_axes,omitempty"`
	Dimension          int                           `json:"dimension"`
	Point              map[string]Scalar             `json:"point"`
	IncludeParamBounds bool                          `json:"include_param_bounds"`
	FixedParams        map[string]*Scalar            `json:"fixed_params"`
	Circumstances      map[string]string             `json:"-"`
	SetCircumstances   map[string][]string           `json:"-"`
	Defaulted          []string                      `json:"defaulted"`
	Outputs            map[string]LocalCellOutput    `json:"outputs"`
	ActiveBranches     []string                      `json:"active_branches"`
	Citations          []string                      `json:"citations"`
	WallCount          int                           `json:"wall_count"`
	Walls              []LocalCellWall               `json:"walls"`
	SolidCore          LocalCellSolidCore            `json:"solid_core"`
	AxisReaches        map[string]LocalCellAxisReach `json:"axis_reaches,omitempty"`
	SetAxes            []SetAxisSensitivity          `json:"set_axes,omitempty"`
}

func (r LocalCellReport) MarshalJSON() ([]byte, error) {
	type alias LocalCellReport
	circs, err := encodeCircumstancesMap(r.Circumstances, r.SetCircumstances)
	if err != nil {
		return nil, err
	}
	return json.Marshal(struct {
		alias
		Circumstances map[string]any `json:"circumstances"`
	}{
		alias:         alias(r),
		Circumstances: circs,
	})
}

func (r *LocalCellReport) UnmarshalJSON(data []byte) error {
	type alias LocalCellReport
	var aux struct {
		*alias
		RawCircs map[string]json.RawMessage `json:"circumstances"`
	}
	aux.alias = (*alias)(r)
	if err := json.Unmarshal(data, &aux); err != nil {
		return err
	}
	sc, sets, err := decodeCircumstancesMap(aux.RawCircs)
	if err != nil {
		return err
	}
	r.Circumstances = sc
	r.SetCircumstances = sets
	return nil
}

// LocalCellOutputChange records one output's exact before/after transition across a wall step.
type LocalCellOutputChange struct {
	From OutcomeScalar `json:"from"`
	To   OutcomeScalar `json:"to"`
}

// LocalCellWallStepReport is returned by Client.LocalCellStep.
type LocalCellWallStepReport struct {
	Schema              string                           `json:"schema"`
	Kind                string                           `json:"kind"`
	GraphID             string                           `json:"graph_id"`
	FromCellID          string                           `json:"from_cell_id"`
	ToCellID            string                           `json:"to_cell_id"`
	SameCell            bool                             `json:"same_cell"`
	WallID              int                              `json:"wall_id"`
	WallFormula         string                           `json:"wall_formula"`
	WallKind            string                           `json:"wall_kind"`
	Nudge               Scalar                           `json:"nudge"`
	TouchPoint          map[string]Scalar                `json:"touch_point"`
	CrossPoint          map[string]Scalar                `json:"cross_point"`
	OutputChanges       map[string]LocalCellOutputChange `json:"output_changes"`
	ActivatedBranches   []string                         `json:"activated_branches"`
	DeactivatedBranches []string                         `json:"deactivated_branches"`
	ToCell              LocalCellReport                  `json:"to_cell"`
}
