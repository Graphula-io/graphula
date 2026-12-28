package graphula

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"sort"
	"strconv"
	"strings"
	"time"
)

// DefaultTimeout bounds CLI subprocess runs when ctx has no deadline.
const DefaultTimeout = 120 * time.Second

// DefaultMaxOutputBytes bounds CLI stdout and stderr buffers (64 MiB each).
const DefaultMaxOutputBytes int64 = 64 << 20

// ErrOutputLimitExceeded is returned when subprocess stdout or stderr exceeds MaxOutputBytes.
var ErrOutputLimitExceeded = errors.New("graphula: subprocess output limit exceeded")

// ErrUnsafeAssumptions is returned by Client.Omissions when FailOnAssumed is true and
// one or more audited inputs changed an output or could not be proven invariant.
var ErrUnsafeAssumptions = errors.New("graphula: omissions audit detected sensitive or unproven assumed inputs")

// GraphSource supplies a graphula/v1 JSON document to a Client call.
// Built-in implementations: *Graph, *GraphBuilder, GraphFile, and GraphJSON.
type GraphSource interface {
	materializeGraph() (path string, cleanup func(), err error)
}

// GraphFile references an existing graphula/v1 JSON file on disk without copying.
type GraphFile string

func (p GraphFile) materializeGraph() (string, func(), error) {
	if string(p) == "" {
		return "", func() {}, fmt.Errorf("graphula: empty graph file path")
	}
	return string(p), func() {}, nil
}

// GraphJSON supplies raw graphula/v1 JSON bytes.
type GraphJSON []byte

func (raw GraphJSON) materializeGraph() (string, func(), error) {
	if len(raw) == 0 {
		return "", func() {}, fmt.Errorf("graphula: empty graph JSON")
	}
	return writeTempJSON("graphula-graph-*.json", raw)
}

func (g *Graph) materializeGraph() (string, func(), error) {
	raw, err := g.JSON()
	if err != nil {
		return "", func() {}, err
	}
	return writeTempJSON("graphula-graph-*.json", raw)
}

func (b *GraphBuilder) materializeGraph() (string, func(), error) {
	if b == nil {
		return "", func() {}, fmt.Errorf("graphula: nil GraphBuilder")
	}
	raw, err := b.JSON()
	if err != nil {
		return "", func() {}, err
	}
	return writeTempJSON("graphula-graph-*.json", raw)
}

func writeTempJSON(pattern string, data []byte) (string, func(), error) {
	f, err := os.CreateTemp("", pattern)
	if err != nil {
		return "", func() {}, fmt.Errorf("graphula: create temp graph file: %w", err)
	}
	path := f.Name()
	cleanup := func() { _ = os.Remove(path) }
	if _, err := f.Write(data); err != nil {
		_ = f.Close()
		cleanup()
		return "", func() {}, fmt.Errorf("graphula: write temp graph file: %w", err)
	}
	if err := f.Close(); err != nil {
		cleanup()
		return "", func() {}, fmt.Errorf("graphula: close temp graph file: %w", err)
	}
	return path, cleanup, nil
}

// RecordSource supplies JSONL records to Batch, Omissions, Calibrate, Tune, Tune2D, TuneLine, and Descent.
// Built-in implementations: Records, JSONLFile, and JSONLReader.
type RecordSource interface {
	bindInput() (inputFlag string, stdin io.Reader, err error)
}

// Records streams a slice of Record values as JSONL over stdin ("--input -").
type Records []Record

func (rows Records) bindInput() (string, io.Reader, error) {
	var buf bytes.Buffer
	for i, row := range rows {
		line, err := json.Marshal(row)
		if err != nil {
			return "", nil, fmt.Errorf("graphula: marshal record[%d]: %w", i, err)
		}
		buf.Write(line)
		buf.WriteByte('\n')
	}
	return "-", &buf, nil
}

// JSONLFile passes an existing JSONL file path directly to "--input <path>".
// To stream from stdin, use JSONLReader(os.Stdin) rather than JSONLFile("-").
type JSONLFile string

func (p JSONLFile) bindInput() (string, io.Reader, error) {
	if string(p) == "" {
		return "", nil, fmt.Errorf("graphula: empty JSONL file path")
	}
	if string(p) == "-" {
		return "", nil, fmt.Errorf("graphula: JSONLFile(\"-\") is unsupported; use JSONLReader(os.Stdin)")
	}
	return string(p), nil, nil
}

type jsonlReaderSource struct{ r io.Reader }

func (s jsonlReaderSource) bindInput() (string, io.Reader, error) {
	if s.r == nil {
		return "", nil, fmt.Errorf("graphula: nil JSONL reader")
	}
	return "-", s.r, nil
}

// JSONLReader streams raw JSONL bytes from r directly over stdin ("--input -").
func JSONLReader(r io.Reader) RecordSource {
	return jsonlReaderSource{r: r}
}

func materializeRecordFile(src RecordSource) (string, func(), error) {
	flag, r, err := src.bindInput()
	if err != nil {
		return "", func() {}, err
	}
	if r == nil {
		return flag, func() {}, nil
	}
	data, err := io.ReadAll(r)
	if err != nil {
		return "", func() {}, fmt.Errorf("graphula: read held-out records: %w", err)
	}
	return writeTempJSON("graphula-heldout-*.jsonl", data)
}

// Client invokes the standalone Rust graphula CLI over canonical JSON/JSONL
// with zero external dependencies and CGO_ENABLED=0.
type Client struct {
	binary         string
	env            []string
	cleanEnv       bool
	timeout        time.Duration
	maxOutputBytes int64
}

// ClientOption configures a Client created by NewClient.
type ClientOption func(*clientConfig)

type clientConfig struct {
	binary             string
	env                []string
	cleanEnv           bool
	workspaceDiscovery bool
	timeout            time.Duration
	maxOutputBytes     int64
}

// WithBinary overrides binary discovery with an explicit path to graphula.
func WithBinary(path string) ClientOption {
	return func(c *clientConfig) { c.binary = path }
}

// WithEnv appends additional KEY=VALUE environment entries for subprocess calls.
func WithEnv(env []string) ClientOption {
	return func(c *clientConfig) { c.env = append(c.env, env...) }
}

// WithCleanEnv replaces the inherited parent environment with env (or an empty
// environment when env is nil) for subprocess calls.
func WithCleanEnv(env []string) ClientOption {
	return func(c *clientConfig) {
		c.cleanEnv = true
		c.env = append([]string(nil), env...)
	}
}

// WithWorkspaceDiscovery opts in to scanning up to 6 ancestor target/{release,debug}
// directories when WithBinary and GRAPHULA_BIN are unset. Disabled by default so
// untrusted working directories cannot hijack binary resolution.
func WithWorkspaceDiscovery() ClientOption {
	return func(c *clientConfig) { c.workspaceDiscovery = true }
}

// WithTimeout sets the default subprocess timeout applied when ctx has no deadline.
func WithTimeout(d time.Duration) ClientOption {
	return func(c *clientConfig) { c.timeout = d }
}

// WithMaxOutputBytes caps buffered stdout/stderr per subprocess invocation.
func WithMaxOutputBytes(n int64) ClientOption {
	return func(c *clientConfig) { c.maxOutputBytes = n }
}

// NewClient locates the graphula CLI binary and returns a ready Client.
//
// Resolution order:
//  1. WithBinary(path)
//  2. GRAPHULA_BIN environment variable
//  3. Local checkout target/{release,debug}/graphula (only when WithWorkspaceDiscovery is passed)
//  4. PATH lookup ("graphula")
func NewClient(opts ...ClientOption) (*Client, error) {
	cfg := clientConfig{
		timeout:        DefaultTimeout,
		maxOutputBytes: DefaultMaxOutputBytes,
	}
	for _, opt := range opts {
		if opt != nil {
			opt(&cfg)
		}
	}
	if cfg.timeout < 0 {
		return nil, fmt.Errorf("graphula: timeout cannot be negative (%v)", cfg.timeout)
	}
	if cfg.maxOutputBytes < 0 {
		return nil, fmt.Errorf("graphula: maxOutputBytes cannot be negative (%d)", cfg.maxOutputBytes)
	}
	bin, err := resolveBinary(cfg.binary, cfg.workspaceDiscovery)
	if err != nil {
		return nil, err
	}
	return &Client{
		binary:         bin,
		env:            cfg.env,
		cleanEnv:       cfg.cleanEnv,
		timeout:        cfg.timeout,
		maxOutputBytes: cfg.maxOutputBytes,
	}, nil
}

// Binary returns the resolved path to the graphula CLI executable.
func (c *Client) Binary() string {
	return c.binary
}

func resolveExplicitBinary(raw, source string) (string, error) {
	if filepath.Base(raw) == raw {
		found, err := exec.LookPath(raw)
		if err != nil {
			return "", fmt.Errorf("graphula: %s %q: %w", source, raw, err)
		}
		if !isExecutableFile(found) {
			return "", fmt.Errorf("graphula: %s %q (%s) is not safely executable", source, raw, found)
		}
		return found, nil
	}
	abs, err := filepath.Abs(raw)
	if err != nil {
		return "", fmt.Errorf("graphula: %s %q: %w", source, raw, err)
	}
	if !isExecutableFile(abs) {
		return "", fmt.Errorf("graphula: %s %q not found or not executable", source, raw)
	}
	return abs, nil
}

func resolveBinary(explicit string, workspaceDiscovery bool) (string, error) {
	if explicit != "" {
		return resolveExplicitBinary(explicit, "binary")
	}
	if envBin := strings.TrimSpace(os.Getenv("GRAPHULA_BIN")); envBin != "" {
		return resolveExplicitBinary(envBin, "GRAPHULA_BIN")
	}

	exeName := "graphula"
	if runtime.GOOS == "windows" {
		exeName = "graphula.exe"
	}

	if workspaceDiscovery {
		var searchRoots []string
		if wd, err := os.Getwd(); err == nil {
			searchRoots = append(searchRoots, wd)
		}
		if _, file, _, ok := runtime.Caller(0); ok {
			searchRoots = append(searchRoots, filepath.Dir(file))
		}
		for _, start := range searchRoots {
			if found := findWorkspaceBinary(start, exeName); found != "" {
				return found, nil
			}
		}
	}
	if pathBin, err := exec.LookPath(exeName); err == nil && isExecutableFile(pathBin) {
		return pathBin, nil
	}
	return "", fmt.Errorf("graphula: could not locate %q (set GRAPHULA_BIN, pass WithBinary, or pass WithWorkspaceDiscovery)", exeName)
}

func findWorkspaceBinary(startDir, exeName string) string {
	dir := startDir
	for i := 0; i < 6; i++ {
		rel := filepath.Join(dir, "target", "release", exeName)
		dbg := filepath.Join(dir, "target", "debug", exeName)
		relOK := isExecutableFile(rel)
		dbgOK := isExecutableFile(dbg)
		if relOK && dbgOK {
			relInfo, relErr := os.Stat(rel)
			dbgInfo, dbgErr := os.Stat(dbg)
			if relErr == nil && dbgErr == nil && !relInfo.ModTime().Before(dbgInfo.ModTime()) {
				return rel
			}
			return dbg
		}
		if relOK {
			return rel
		}
		if dbgOK {
			return dbg
		}
		parent := filepath.Dir(dir)
		if parent == dir {
			break
		}
		dir = parent
	}
	return ""
}

func isExecutableFile(path string) bool {
	info, err := os.Stat(path)
	if err != nil || !info.Mode().IsRegular() {
		return false
	}
	if runtime.GOOS == "windows" {
		ext := strings.ToLower(filepath.Ext(path))
		return ext == ".exe" || ext == ".bat" || ext == ".cmd"
	}
	mode := info.Mode().Perm()
	// Reject world-writable executables to prevent unprivileged binary tampering.
	if mode&0o002 != 0 {
		return false
	}
	return mode&0o111 != 0
}

// --- Command Option Structs ---

// EvalOptions configures Client.Eval.
type EvalOptions struct {
	Circumstances    map[string]string
	SetCircumstances map[string][]string
	Params           map[string]Scalar
	StrictMissing    bool
	FiredOnly        bool
	Axis             string
	Min              *Scalar
	Max              *Scalar
	Outputs          []string
}

// LocalCellOptions configures Client.LocalCell.
type LocalCellOptions struct {
	Axes             []string
	Circumstances    map[string]string
	SetCircumstances map[string][]string
	Params           map[string]Scalar
	Outputs          []string
	StrictMissing    bool
	NoParamBounds    bool
	Compact          bool
}

// LocalCellStepOptions configures Client.LocalCellStep (1-hop neighbor crossing across one cell wall).
type LocalCellStepOptions struct {
	LocalCellOptions
	WallID int
	Nudge  *Scalar
}

// AtlasSetOptions configures Client.AtlasSet for a `kind: "set"` circumstance axis.
type AtlasSetOptions struct {
	Axis             string
	Circumstances    map[string]string
	SetCircumstances map[string][]string
	Params           map[string]Scalar
	StrictMissing    bool
	Outputs          []string
}

// TransitionSetOptions configures Client.TransitionSet for a `kind: "set"` circumstance axis.
type TransitionSetOptions struct {
	Axis              string
	Circumstances     map[string]string
	SetCircumstances  map[string][]string
	Params            map[string]Scalar
	ACircumstances    map[string]string
	ASetCircumstances map[string][]string
	AParams           map[string]Scalar
	BCircumstances    map[string]string
	BSetCircumstances map[string][]string
	BParams           map[string]Scalar
	StrictMissing     bool
	Outputs           []string
}

// FlipSetOptions configures Client.FlipSet for minimal set-edit counterfactuals.
type FlipSetOptions struct {
	Axis             string
	Targets          []string
	Circumstances    map[string]string
	SetCircumstances map[string][]string
	Params           map[string]Scalar
	StrictMissing    bool
	Outputs          []string
}

// AtlasOptions configures Client.Atlas.
type AtlasOptions struct {
	Axis             string
	Min              *Scalar
	Max              *Scalar
	Circumstances    map[string]string
	SetCircumstances map[string][]string
	Params           map[string]Scalar
	StrictMissing    bool
	Outputs          []string
}

// Atlas2DOptions configures Client.Atlas2D.
type Atlas2DOptions struct {
	AxisX            string
	MinX             *Scalar
	MaxX             *Scalar
	AxisY            string
	MinY             *Scalar
	MaxY             *Scalar
	MaxCells         int
	Circumstances    map[string]string
	SetCircumstances map[string][]string
	Params           map[string]Scalar
	StrictMissing    bool
	Outputs          []string
}

// CliffsOptions configures Client.Cliffs.
type CliffsOptions struct {
	Axis             string
	Min              *Scalar
	Max              *Scalar
	At               *Scalar
	Circumstances    map[string]string
	SetCircumstances map[string][]string
	Params           map[string]Scalar
	StrictMissing    bool
	Outputs          []string
}

// DiffOptions configures Client.Diff.
type DiffOptions struct {
	Axis              string
	Min               *Scalar
	Max               *Scalar
	ACircumstances    map[string]string
	ASetCircumstances map[string][]string
	AParams           map[string]Scalar
	BCircumstances    map[string]string
	BSetCircumstances map[string][]string
	BParams           map[string]Scalar
	StrictMissing     bool
	Outputs           []string
}

// VerifyOptions configures Client.Verify.
//
// Security note: Oracle is passed to the graphula CLI's --oracle flag, which
// executes the command via `sh -c`. AllowShellOracle must be set explicitly to
// acknowledge shell execution; never populate Oracle from untrusted input.
type VerifyOptions struct {
	Oracle           string
	AllowShellOracle bool
	Rule             string
	Axis             string
	Min              *Scalar
	Max              *Scalar
	Output           string
	Unit             string
	Grid             *Scalar
	Context          map[string]string
	Circumstances    map[string]string
	Params           map[string]Scalar
	StrictMissing    bool
}

// ProbeOptions configures Client.Probe.
//
// Security note: Oracle is passed to the graphula CLI's --oracle flag, which
// executes the command via `sh -c`. AllowShellOracle must be set explicitly to
// acknowledge shell execution; never populate Oracle from untrusted input.
type ProbeOptions struct {
	Oracle           string
	AllowShellOracle bool
	Rule             string
	Axis             string
	Min              Scalar
	Max              Scalar
	MaxDepth         int
	MinSpan          *Scalar
	Grid             *Scalar
	Unit             string
	Context          map[string]string
	Circumstances    map[string]string
	Params           map[string]Scalar
}

// OptimizeOptions configures Client.Optimize.
type OptimizeOptions struct {
	Axis             string
	Min              *Scalar
	Max              *Scalar
	Objective        string
	Direction        Direction
	Constraints      []string
	Circumstances    map[string]string
	SetCircumstances map[string][]string
	Params           map[string]Scalar
	StrictMissing    bool
	Outputs          []string
}

// Optimize2DOptions configures Client.Optimize2D.
type Optimize2DOptions struct {
	AxisX            string
	MinX             *Scalar
	MaxX             *Scalar
	AxisY            string
	MinY             *Scalar
	MaxY             *Scalar
	MaxCells         int
	Objective        string
	Direction        Direction
	Constraints      []string
	Circumstances    map[string]string
	SetCircumstances map[string][]string
	Params           map[string]Scalar
	StrictMissing    bool
	Outputs          []string
}

// FlipOptions configures Client.Flip.
type FlipOptions struct {
	Axis             string
	Min              *Scalar
	Max              *Scalar
	At               Scalar
	Targets          []string
	Step             *Scalar
	Circumstances    map[string]string
	SetCircumstances map[string][]string
	Params           map[string]Scalar
	StrictMissing    bool
	Outputs          []string
}

// Flip2DOptions configures Client.Flip2D.
type Flip2DOptions struct {
	AxisX            string
	MinX             *Scalar
	MaxX             *Scalar
	AtX              Scalar
	AxisY            string
	MinY             *Scalar
	MaxY             *Scalar
	AtY              Scalar
	WeightX          *Scalar
	WeightY          *Scalar
	Step             *Scalar
	MaxCells         int
	Targets          []string
	Circumstances    map[string]string
	SetCircumstances map[string][]string
	Params           map[string]Scalar
	StrictMissing    bool
	Outputs          []string
}

// TransitionOptions configures Client.Transition.
type TransitionOptions struct {
	Axis              string
	Min               *Scalar
	Max               *Scalar
	Circumstances     map[string]string
	SetCircumstances  map[string][]string
	Params            map[string]Scalar
	ACircumstances    map[string]string
	ASetCircumstances map[string][]string
	AParams           map[string]Scalar
	BCircumstances    map[string]string
	BSetCircumstances map[string][]string
	BParams           map[string]Scalar
	StrictMissing     bool
	Outputs           []string
}

// RankAxesOptions configures Client.RankAxes.
type RankAxesOptions struct {
	Circumstances    map[string]string
	SetCircumstances map[string][]string
	Params           map[string]Scalar
	StrictMissing    bool
	Outputs          []string
}

// CliffsSetOptions configures Client.CliffsSet for a set-valued circumstance axis.
type CliffsSetOptions struct {
	Axis             string
	At               []string
	HasAt            bool
	Circumstances    map[string]string
	SetCircumstances map[string][]string
	Params           map[string]Scalar
	StrictMissing    bool
	Outputs          []string
}

// BatchOptions configures Client.Batch and Client.BatchStream.
type BatchOptions struct {
	Compare       GraphSource
	Outputs       []string
	DriftedOnly   bool
	FiredOnly     bool
	StrictMissing bool
	Jobs          int
}

// OmissionsOptions configures Client.Omissions.
type OmissionsOptions struct {
	Outputs       []string
	AbsentOnly    bool
	StrictMissing bool
	// FailOnAssumed passes --fail-on-assumed to the CLI and returns both the decoded
	// report and ErrUnsafeAssumptions when sensitive or unproven assumptions are found.
	FailOnAssumed bool
}

// ExplainOptions configures Client.Explain.
type ExplainOptions struct {
	Circumstances    map[string]string
	SetCircumstances map[string][]string
	Params           map[string]Scalar
	StrictMissing    bool
	Outputs          []string
	Targets          []string
	Step             *Scalar
}

// CalibrateOptions configures Client.Calibrate.
type CalibrateOptions struct {
	Output        string
	Positive      string
	Compare       GraphSource
	StrictMissing bool
}

// TuneOptions configures Client.Tune.
type TuneOptions struct {
	Param         string
	Min           *Scalar
	Max           *Scalar
	Output        string
	Positive      string
	Objective     TuneObjective
	FPCost        *Scalar
	FNCost        *Scalar
	MaxFPR        *Scalar
	MinPrecision  *Scalar
	MinRecall     *Scalar
	MinMargin     *Scalar
	HeldOut       RecordSource
	Folds         int
	StrictMissing bool
	HTMLOut       string
}

// TuneLineOptions configures Client.TuneLine (exact 1D sweep along p(t) = origin + t * direction).
type TuneLineOptions struct {
	Direction     map[string]Scalar
	Origin        map[string]Scalar
	Min           *Scalar
	Max           *Scalar
	Output        string
	Positive      string
	Objective     TuneObjective
	FPCost        *Scalar
	FNCost        *Scalar
	MaxFPR        *Scalar
	MinPrecision  *Scalar
	MinRecall     *Scalar
	MinMargin     *Scalar
	HeldOut       RecordSource
	Folds         int
	StrictMissing bool
	HTMLOut       string
}

// DescentOptions configures Client.Descent (deterministic multi-start descent over exact line searches).
type DescentOptions struct {
	Params           []string
	Bounds           map[string]DescentBound
	DirectionsPreset string
	Directions       []map[string]Scalar
	Start            map[string]Scalar
	Seed             uint64
	Restarts         int
	MaxIters         int
	Output           string
	Positive         string
	Objective        TuneObjective
	FPCost           *Scalar
	FNCost           *Scalar
	MaxFPR           *Scalar
	MinPrecision     *Scalar
	MinRecall        *Scalar
	MinMargin        *Scalar
	HeldOut          RecordSource
	StrictMissing    bool
}

// Tune2DOptions configures Client.Tune2D.
type Tune2DOptions struct {
	ParamX           string
	MinX             *Scalar
	MaxX             *Scalar
	ParamY           string
	MinY             *Scalar
	MaxY             *Scalar
	MaxCells         int
	MaxBorderRecords *int
	AllBorderRecords bool
	Output           string
	Positive         string
	Objective        TuneObjective
	FPCost           *Scalar
	FNCost           *Scalar
	MaxFPR           *Scalar
	MinPrecision     *Scalar
	MinRecall        *Scalar
	MinMargin        *Scalar
	HeldOut          RecordSource
	Folds            int
	StrictMissing    bool
	HTMLOut          string
	HTML3DOut        string
}

// ExportHTMLOptions configures Client.ExportHTML.
// Set Axis for 1D explorer HTML, or AxisX + AxisY for 2D explorer HTML.
type ExportHTMLOptions struct {
	Axis             string
	Min              *Scalar
	Max              *Scalar
	AxisX            string
	MinX             *Scalar
	MaxX             *Scalar
	AxisY            string
	MinY             *Scalar
	MaxY             *Scalar
	MaxCells         int
	Objective        string
	Direction        Direction
	Constraints      []string
	FlipAtX          *Scalar
	FlipAtY          *Scalar
	WeightX          *Scalar
	WeightY          *Scalar
	Step             *Scalar
	Targets          []string
	Circumstances    map[string]string
	SetCircumstances map[string][]string
	Params           map[string]Scalar
	StrictMissing    bool
	ThreeD           bool
	ZOutput          string
	Outputs          []string
}

// --- Client Methods ---

// Version queries the CLI version and supported IR/witness schema identifiers.
func (c *Client) Version(ctx context.Context) (*VersionInfo, error) {
	var out VersionInfo
	if err := c.runJSON(ctx, "version", []string{"version", "--json"}, nil, false, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// Validate validates a graphula/v1 graph's schema, DAG acyclicity, types, and rationals.
func (c *Client) Validate(ctx context.Context, graph GraphSource) (*ValidateReport, error) {
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	var out ValidateReport
	if err := c.runJSON(ctx, "validate", []string{"validate", path, "--json"}, nil, false, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// Eval evaluates a graph at one point (optionally with an axis window for regime bounds and slopes).
func (c *Client) Eval(ctx context.Context, graph GraphSource, opts EvalOptions) (*PointEval, error) {
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	args := []string{"eval", path}
	if err := appendStateFlags(&args, "--circumstance", opts.Circumstances, "--param", opts.Params); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--circumstance-json", opts.Circumstances, opts.SetCircumstances); err != nil {
		return nil, err
	}
	if opts.Axis != "" {
		args = append(args, "--axis", opts.Axis)
	}
	if err := appendOptScalar(&args, "--min", opts.Min); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max", opts.Max); err != nil {
		return nil, err
	}
	if err := appendOutputs(&args, opts.Outputs); err != nil {
		return nil, err
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	if opts.FiredOnly {
		args = append(args, "--fired-only")
	}
	args = append(args, "--json")

	var out PointEval
	if err := c.runJSON(ctx, "eval", args, nil, false, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

func buildLocalCellArgs(path string, opts LocalCellOptions) ([]string, error) {
	args := []string{"local-cell", path}
	if len(opts.Axes) > 0 {
		for _, a := range opts.Axes {
			if strings.TrimSpace(a) == "" {
				return nil, fmt.Errorf("graphula: LocalCell Axes entries must be non-empty")
			}
			args = append(args, "--axis", a)
		}
	}
	if err := appendStateFlags(&args, "--circumstance", opts.Circumstances, "--param", opts.Params); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--circumstance-json", opts.Circumstances, opts.SetCircumstances); err != nil {
		return nil, err
	}
	if err := appendOutputs(&args, opts.Outputs); err != nil {
		return nil, err
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	if opts.NoParamBounds {
		args = append(args, "--no-param-bounds")
	}
	if opts.Compact {
		args = append(args, "--compact")
	}
	return args, nil
}

// LocalCell extracts the exact active multi-D half-space cell, per-axis wall headroom,
// and inscribed L-inf solid core around one point without O(n^d) global enumeration.
func (c *Client) LocalCell(ctx context.Context, graph GraphSource, opts LocalCellOptions) (*LocalCellReport, error) {
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	args, err := buildLocalCellArgs(path, opts)
	if err != nil {
		return nil, err
	}
	args = append(args, "--json")

	var out LocalCellReport
	if err := c.runJSON(ctx, "local-cell", args, nil, false, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// LocalCellStep crosses one wall of the active multi-D local cell and returns the exact
// 1-hop neighbor cell and output transitions.
func (c *Client) LocalCellStep(ctx context.Context, graph GraphSource, opts LocalCellStepOptions) (*LocalCellWallStepReport, error) {
	if opts.WallID < 0 {
		return nil, fmt.Errorf("graphula: LocalCellStep WallID must be >= 0, got %d", opts.WallID)
	}
	if opts.Compact {
		return nil, fmt.Errorf("graphula: LocalCellStep cannot combine Compact with WallID step")
	}
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	args, err := buildLocalCellArgs(path, opts.LocalCellOptions)
	if err != nil {
		return nil, err
	}
	args = append(args, "--step-wall", strconv.Itoa(opts.WallID))
	if err := appendOptScalar(&args, "--nudge", opts.Nudge); err != nil {
		return nil, err
	}
	args = append(args, "--json")

	var out LocalCellWallStepReport
	if err := c.runJSON(ctx, "local-cell", args, nil, false, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// Atlas computes an exact 1D structural discretization across one parameter axis.
func (c *Client) Atlas(ctx context.Context, graph GraphSource, opts AtlasOptions) (*Atlas, error) {
	if opts.Axis == "" {
		return nil, fmt.Errorf("graphula: Atlas requires Axis")
	}
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	args := []string{"atlas", path, "--axis", opts.Axis}
	if err := appendOptScalar(&args, "--min", opts.Min); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max", opts.Max); err != nil {
		return nil, err
	}
	if err := appendStateFlags(&args, "--circumstance", opts.Circumstances, "--param", opts.Params); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--circumstance-json", opts.Circumstances, opts.SetCircumstances); err != nil {
		return nil, err
	}
	if err := appendOutputs(&args, opts.Outputs); err != nil {
		return nil, err
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	args = append(args, "--json")

	var out Atlas
	if err := c.runJSON(ctx, "atlas", args, nil, false, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// Atlas2D computes an exact 2D convex-polygon discretization across two axes.
func (c *Client) Atlas2D(ctx context.Context, graph GraphSource, opts Atlas2DOptions) (*Atlas2D, error) {
	if opts.AxisX == "" || opts.AxisY == "" {
		return nil, fmt.Errorf("graphula: Atlas2D requires AxisX and AxisY")
	}
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	args := []string{"atlas2d", path, "--axis-x", opts.AxisX, "--axis-y", opts.AxisY}
	if err := appendOptScalar(&args, "--min-x", opts.MinX); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max-x", opts.MaxX); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--min-y", opts.MinY); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max-y", opts.MaxY); err != nil {
		return nil, err
	}
	if err := appendOptPositiveInt(&args, "--max-cells", opts.MaxCells); err != nil {
		return nil, err
	}
	if err := appendStateFlags(&args, "--circumstance", opts.Circumstances, "--param", opts.Params); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--circumstance-json", opts.Circumstances, opts.SetCircumstances); err != nil {
		return nil, err
	}
	if err := appendOutputs(&args, opts.Outputs); err != nil {
		return nil, err
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	args = append(args, "--json")

	var out Atlas2D
	if err := c.runJSON(ctx, "atlas2d", args, nil, false, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// Cliffs enumerates every 1D kink, cliff, and label flip along an axis.
func (c *Client) Cliffs(ctx context.Context, graph GraphSource, opts CliffsOptions) (*CliffReport, error) {
	if opts.Axis == "" {
		return nil, fmt.Errorf("graphula: Cliffs requires Axis")
	}
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	args := []string{"cliffs", path, "--axis", opts.Axis}
	if err := appendOptScalar(&args, "--min", opts.Min); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max", opts.Max); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--at", opts.At); err != nil {
		return nil, err
	}
	if err := appendStateFlags(&args, "--circumstance", opts.Circumstances, "--param", opts.Params); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--circumstance-json", opts.Circumstances, opts.SetCircumstances); err != nil {
		return nil, err
	}
	if err := appendOutputs(&args, opts.Outputs); err != nil {
		return nil, err
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	args = append(args, "--json")

	var out CliffReport
	if err := c.runJSON(ctx, "cliffs", args, nil, false, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// CliffsSet enumerates every 1-member boundary and flip proximity along a set-valued circumstance axis.
func (c *Client) CliffsSet(ctx context.Context, graph GraphSource, opts CliffsSetOptions) (*SetCliffReport, error) {
	if opts.Axis == "" {
		return nil, fmt.Errorf("graphula: CliffsSet requires Axis")
	}
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	args := []string{"cliffs", path, "--axis", opts.Axis}
	if opts.HasAt || len(opts.At) > 0 {
		rawAt, err := json.Marshal(opts.At)
		if err != nil {
			return nil, fmt.Errorf("graphula: marshal --at set: %w", err)
		}
		if opts.At == nil {
			rawAt = []byte("[]")
		}
		args = append(args, "--at", string(rawAt))
	}
	if err := appendStateFlags(&args, "--circumstance", opts.Circumstances, "--param", opts.Params); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--circumstance-json", opts.Circumstances, opts.SetCircumstances); err != nil {
		return nil, err
	}
	if err := appendOutputs(&args, opts.Outputs); err != nil {
		return nil, err
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	args = append(args, "--json")

	var out SetCliffReport
	if err := c.runJSON(ctx, "cliffs", args, nil, false, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// Diff compares two parameter/circumstance scenarios on the same graph.
func (c *Client) Diff(ctx context.Context, graph GraphSource, opts DiffOptions) (*ScenarioDiff, error) {
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	args := []string{"diff", path}
	if opts.Axis != "" {
		args = append(args, "--axis", opts.Axis)
	}
	if err := appendOptScalar(&args, "--min", opts.Min); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max", opts.Max); err != nil {
		return nil, err
	}
	if err := appendStateFlags(&args, "--a-circumstance", opts.ACircumstances, "--a-param", opts.AParams); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--a-circumstance-json", opts.ACircumstances, opts.ASetCircumstances); err != nil {
		return nil, err
	}
	if err := appendStateFlags(&args, "--b-circumstance", opts.BCircumstances, "--b-param", opts.BParams); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--b-circumstance-json", opts.BCircumstances, opts.BSetCircumstances); err != nil {
		return nil, err
	}
	if err := appendOutputs(&args, opts.Outputs); err != nil {
		return nil, err
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	args = append(args, "--json")

	var out ScenarioDiff
	if err := c.runJSON(ctx, "diff", args, nil, false, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// Verify differentially verifies discretized witness points against an external
// graphula.witness/v1 oracle command. Mismatches are returned in VerifyReport
// with OK == false rather than as a transport error.
func (c *Client) Verify(ctx context.Context, graph GraphSource, opts VerifyOptions) (*VerifyReport, error) {
	if opts.Oracle == "" || opts.Rule == "" || opts.Axis == "" || opts.Output == "" {
		return nil, fmt.Errorf("graphula: Verify requires Oracle, Rule, Axis, and Output")
	}
	if !opts.AllowShellOracle {
		return nil, fmt.Errorf("graphula: Verify executes Oracle via sh -c; set AllowShellOracle: true to confirm trusted command")
	}
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	args := []string{
		"verify", path,
		"--oracle", opts.Oracle,
		"--rule", opts.Rule,
		"--axis", opts.Axis,
		"--output", opts.Output,
	}
	if err := appendOptScalar(&args, "--min", opts.Min); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max", opts.Max); err != nil {
		return nil, err
	}
	if opts.Unit != "" {
		args = append(args, "--unit", opts.Unit)
	}
	if err := appendOptScalar(&args, "--grid", opts.Grid); err != nil {
		return nil, err
	}
	if err := appendKVFlags(&args, "--context", opts.Context); err != nil {
		return nil, err
	}
	if err := appendStateFlags(&args, "--circumstance", opts.Circumstances, "--param", opts.Params); err != nil {
		return nil, err
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	args = append(args, "--json")

	var out VerifyReport
	if err := c.runJSON(ctx, "verify", args, nil, false, true, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// Probe adaptively bisects a black-box graphula.witness/v1 oracle over [Min, Max].
func (c *Client) Probe(ctx context.Context, opts ProbeOptions) (*ProbeReport, error) {
	if opts.Oracle == "" || opts.Rule == "" || opts.Axis == "" {
		return nil, fmt.Errorf("graphula: Probe requires Oracle, Rule, and Axis")
	}
	if !opts.AllowShellOracle {
		return nil, fmt.Errorf("graphula: Probe executes Oracle via sh -c; set AllowShellOracle: true to confirm trusted command")
	}
	if err := opts.Min.Validate(); err != nil {
		return nil, fmt.Errorf("graphula: Probe Min: %w", err)
	}
	if err := opts.Max.Validate(); err != nil {
		return nil, fmt.Errorf("graphula: Probe Max: %w", err)
	}
	args := []string{
		"probe",
		"--oracle", opts.Oracle,
		"--rule", opts.Rule,
		"--axis", opts.Axis,
		"--min", string(opts.Min),
		"--max", string(opts.Max),
	}
	if err := appendOptPositiveInt(&args, "--max-depth", opts.MaxDepth); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--min-span", opts.MinSpan); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--grid", opts.Grid); err != nil {
		return nil, err
	}
	if opts.Unit != "" {
		args = append(args, "--unit", opts.Unit)
	}
	if err := appendKVFlags(&args, "--context", opts.Context); err != nil {
		return nil, err
	}
	if err := appendStateFlags(&args, "--circumstance", opts.Circumstances, "--param", opts.Params); err != nil {
		return nil, err
	}
	args = append(args, "--json")

	var out ProbeReport
	if err := c.runJSON(ctx, "probe", args, nil, false, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// Optimize solves exact 1D constrained per-regime optimization.
func (c *Client) Optimize(ctx context.Context, graph GraphSource, opts OptimizeOptions) (*OptimizeReport1D, error) {
	if opts.Axis == "" || opts.Objective == "" {
		return nil, fmt.Errorf("graphula: Optimize requires Axis and Objective")
	}
	dirFlag, err := directionFlag(opts.Direction)
	if err != nil {
		return nil, err
	}
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	args := []string{"optimize", path, "--axis", opts.Axis, dirFlag, opts.Objective}
	if err := appendOptScalar(&args, "--min", opts.Min); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max", opts.Max); err != nil {
		return nil, err
	}
	for _, w := range opts.Constraints {
		args = append(args, "--where", w)
	}
	if err := appendStateFlags(&args, "--circumstance", opts.Circumstances, "--param", opts.Params); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--circumstance-json", opts.Circumstances, opts.SetCircumstances); err != nil {
		return nil, err
	}
	if err := appendOutputs(&args, opts.Outputs); err != nil {
		return nil, err
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	args = append(args, "--json")

	var out OptimizeReport1D
	if err := c.runJSON(ctx, "optimize", args, nil, true, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// Optimize2D solves exact 2D constrained polyhedral vertex optimization.
func (c *Client) Optimize2D(ctx context.Context, graph GraphSource, opts Optimize2DOptions) (*OptimizeReport2D, error) {
	if opts.AxisX == "" || opts.AxisY == "" || opts.Objective == "" {
		return nil, fmt.Errorf("graphula: Optimize2D requires AxisX, AxisY, and Objective")
	}
	dirFlag, err := directionFlag(opts.Direction)
	if err != nil {
		return nil, err
	}
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	args := []string{"optimize2d", path, "--axis-x", opts.AxisX, "--axis-y", opts.AxisY, dirFlag, opts.Objective}
	if err := appendOptScalar(&args, "--min-x", opts.MinX); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max-x", opts.MaxX); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--min-y", opts.MinY); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max-y", opts.MaxY); err != nil {
		return nil, err
	}
	if err := appendOptPositiveInt(&args, "--max-cells", opts.MaxCells); err != nil {
		return nil, err
	}
	for _, w := range opts.Constraints {
		args = append(args, "--where", w)
	}
	if err := appendStateFlags(&args, "--circumstance", opts.Circumstances, "--param", opts.Params); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--circumstance-json", opts.Circumstances, opts.SetCircumstances); err != nil {
		return nil, err
	}
	if err := appendOutputs(&args, opts.Outputs); err != nil {
		return nil, err
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	args = append(args, "--json")

	var out OptimizeReport2D
	if err := c.runJSON(ctx, "optimize2d", args, nil, true, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// Flip solves exact 1D minimal-perturbation counterfactuals.
func (c *Client) Flip(ctx context.Context, graph GraphSource, opts FlipOptions) (*FlipReport1D, error) {
	if opts.Axis == "" || len(opts.Targets) == 0 {
		return nil, fmt.Errorf("graphula: Flip requires Axis and at least one Target")
	}
	if err := opts.At.Validate(); err != nil {
		return nil, fmt.Errorf("graphula: Flip At: %w", err)
	}
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	args := []string{"flip", path, "--axis", opts.Axis, "--at", string(opts.At)}
	if err := appendOptScalar(&args, "--min", opts.Min); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max", opts.Max); err != nil {
		return nil, err
	}
	for _, t := range opts.Targets {
		args = append(args, "--target", t)
	}
	if err := appendOptScalar(&args, "--step", opts.Step); err != nil {
		return nil, err
	}
	if err := appendStateFlags(&args, "--circumstance", opts.Circumstances, "--param", opts.Params); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--circumstance-json", opts.Circumstances, opts.SetCircumstances); err != nil {
		return nil, err
	}
	if err := appendOutputs(&args, opts.Outputs); err != nil {
		return nil, err
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	args = append(args, "--json")

	var out FlipReport1D
	if err := c.runJSON(ctx, "flip", args, nil, true, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// Flip2D solves exact 2D weighted-L1 minimal-perturbation counterfactuals.
func (c *Client) Flip2D(ctx context.Context, graph GraphSource, opts Flip2DOptions) (*FlipReport2D, error) {
	if opts.AxisX == "" || opts.AxisY == "" || len(opts.Targets) == 0 {
		return nil, fmt.Errorf("graphula: Flip2D requires AxisX, AxisY, and at least one Target")
	}
	if err := opts.AtX.Validate(); err != nil {
		return nil, fmt.Errorf("graphula: Flip2D AtX: %w", err)
	}
	if err := opts.AtY.Validate(); err != nil {
		return nil, fmt.Errorf("graphula: Flip2D AtY: %w", err)
	}
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	args := []string{
		"flip2d", path,
		"--axis-x", opts.AxisX,
		"--at-x", string(opts.AtX),
		"--axis-y", opts.AxisY,
		"--at-y", string(opts.AtY),
	}
	if err := appendOptScalar(&args, "--min-x", opts.MinX); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max-x", opts.MaxX); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--min-y", opts.MinY); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max-y", opts.MaxY); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--weight-x", opts.WeightX); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--weight-y", opts.WeightY); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--step", opts.Step); err != nil {
		return nil, err
	}
	if err := appendOptPositiveInt(&args, "--max-cells", opts.MaxCells); err != nil {
		return nil, err
	}
	for _, t := range opts.Targets {
		args = append(args, "--target", t)
	}
	if err := appendStateFlags(&args, "--circumstance", opts.Circumstances, "--param", opts.Params); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--circumstance-json", opts.Circumstances, opts.SetCircumstances); err != nil {
		return nil, err
	}
	if err := appendOutputs(&args, opts.Outputs); err != nil {
		return nil, err
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	args = append(args, "--json")

	var out FlipReport2D
	if err := c.runJSON(ctx, "flip2d", args, nil, true, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// Transition computes an exact 1D common-refinement diff between two graphs.
func (c *Client) Transition(ctx context.Context, graphA, graphB GraphSource, opts TransitionOptions) (*TransitionReport1D, error) {
	if opts.Axis == "" {
		return nil, fmt.Errorf("graphula: Transition requires Axis")
	}
	pathA, cleanupA, err := materializeRequiredGraph(graphA)
	if err != nil {
		return nil, err
	}
	defer cleanupA()
	pathB, cleanupB, err := materializeRequiredGraph(graphB)
	if err != nil {
		return nil, err
	}
	defer cleanupB()
	args := []string{"transition", pathA, pathB, "--axis", opts.Axis}
	if err := appendOptScalar(&args, "--min", opts.Min); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max", opts.Max); err != nil {
		return nil, err
	}
	if err := appendStateFlags(&args, "--circumstance", opts.Circumstances, "--param", opts.Params); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--circumstance-json", opts.Circumstances, opts.SetCircumstances); err != nil {
		return nil, err
	}
	if err := appendStateFlags(&args, "--a-circumstance", opts.ACircumstances, "--a-param", opts.AParams); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--a-circumstance-json", opts.ACircumstances, opts.ASetCircumstances); err != nil {
		return nil, err
	}
	if err := appendStateFlags(&args, "--b-circumstance", opts.BCircumstances, "--b-param", opts.BParams); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--b-circumstance-json", opts.BCircumstances, opts.BSetCircumstances); err != nil {
		return nil, err
	}
	if err := appendOutputs(&args, opts.Outputs); err != nil {
		return nil, err
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	args = append(args, "--json")

	var out TransitionReport1D
	if err := c.runJSON(ctx, "transition", args, nil, false, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// RankAxes sweeps every bounded numeric parameter to rank flip proximity and slopes.
func (c *Client) RankAxes(ctx context.Context, graph GraphSource, opts RankAxesOptions) (*RankAxesReport, error) {
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	args := []string{"rank-axes", path}
	if err := appendStateFlags(&args, "--circumstance", opts.Circumstances, "--param", opts.Params); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--circumstance-json", opts.Circumstances, opts.SetCircumstances); err != nil {
		return nil, err
	}
	if err := appendOutputs(&args, opts.Outputs); err != nil {
		return nil, err
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	args = append(args, "--json")

	var out RankAxesReport
	if err := c.runJSON(ctx, "rank-axes", args, nil, false, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// AtlasSet computes an exact discrete regime atlas across a `kind: "set"` circumstance axis
// with automatic cone-of-influence pruning of unread or masked members.
func (c *Client) AtlasSet(ctx context.Context, graph GraphSource, opts AtlasSetOptions) (*SetAtlas, error) {
	if opts.Axis == "" {
		return nil, fmt.Errorf("graphula: AtlasSet requires Axis")
	}
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	args := []string{"atlas", path, "--axis", opts.Axis}
	if err := appendStateFlags(&args, "--circumstance", opts.Circumstances, "--param", opts.Params); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--circumstance-json", opts.Circumstances, opts.SetCircumstances); err != nil {
		return nil, err
	}
	if err := appendOutputs(&args, opts.Outputs); err != nil {
		return nil, err
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	args = append(args, "--json")

	var out SetAtlas
	if err := c.runJSON(ctx, "atlas", args, nil, false, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// TransitionSet computes an exact transition diff between two graphs over a shared `kind: "set"` axis.
func (c *Client) TransitionSet(ctx context.Context, graphA, graphB GraphSource, opts TransitionSetOptions) (*SetTransitionReport, error) {
	if opts.Axis == "" {
		return nil, fmt.Errorf("graphula: TransitionSet requires Axis")
	}
	pathA, cleanupA, err := materializeRequiredGraph(graphA)
	if err != nil {
		return nil, err
	}
	defer cleanupA()
	pathB, cleanupB, err := materializeRequiredGraph(graphB)
	if err != nil {
		return nil, err
	}
	defer cleanupB()
	args := []string{"transition", pathA, pathB, "--axis", opts.Axis}
	if err := appendStateFlags(&args, "--circumstance", opts.Circumstances, "--param", opts.Params); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--circumstance-json", opts.Circumstances, opts.SetCircumstances); err != nil {
		return nil, err
	}
	if err := appendStateFlags(&args, "--a-circumstance", opts.ACircumstances, "--a-param", opts.AParams); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--a-circumstance-json", opts.ACircumstances, opts.ASetCircumstances); err != nil {
		return nil, err
	}
	if err := appendStateFlags(&args, "--b-circumstance", opts.BCircumstances, "--b-param", opts.BParams); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--b-circumstance-json", opts.BCircumstances, opts.BSetCircumstances); err != nil {
		return nil, err
	}
	if err := appendOutputs(&args, opts.Outputs); err != nil {
		return nil, err
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	args = append(args, "--json")

	var out SetTransitionReport
	if err := c.runJSON(ctx, "transition", args, nil, false, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// FlipSet finds the exact minimal Hamming-distance set edit (`Add` + `Remove`) on a set-valued
// circumstance axis that satisfies all target constraints. Returns Best == nil cleanly on exit 2.
func (c *Client) FlipSet(ctx context.Context, graph GraphSource, opts FlipSetOptions) (*FlipSetReport, error) {
	if opts.Axis == "" || len(opts.Targets) == 0 {
		return nil, fmt.Errorf("graphula: FlipSet requires Axis and at least one Target")
	}
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	args := []string{"flip", path, "--axis", opts.Axis}
	for _, t := range opts.Targets {
		args = append(args, "--target", t)
	}
	if err := appendStateFlags(&args, "--circumstance", opts.Circumstances, "--param", opts.Params); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--circumstance-json", opts.Circumstances, opts.SetCircumstances); err != nil {
		return nil, err
	}
	if err := appendOutputs(&args, opts.Outputs); err != nil {
		return nil, err
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	args = append(args, "--json")

	var out FlipSetReport
	if err := c.runJSON(ctx, "flip", args, nil, true, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// Batch deterministically evaluates a corpus of records (and optional comparison graph).
func (c *Client) Batch(ctx context.Context, graph GraphSource, records RecordSource, opts BatchOptions) (*BatchReport, error) {
	if records == nil {
		return nil, fmt.Errorf("graphula: Batch requires records")
	}
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	inputFlag, stdin, err := records.bindInput()
	if err != nil {
		return nil, err
	}
	args := []string{"batch", path, "--input", inputFlag}
	if opts.Compare != nil {
		cmpPath, cmpCleanup, err := opts.Compare.materializeGraph()
		if err != nil {
			return nil, err
		}
		defer cmpCleanup()
		args = append(args, "--compare", cmpPath)
	}
	if err := appendOutputs(&args, opts.Outputs); err != nil {
		return nil, err
	}
	if opts.DriftedOnly {
		args = append(args, "--drifted-only")
	}
	if opts.FiredOnly {
		args = append(args, "--fired-only")
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	if opts.Jobs > 0 {
		args = append(args, "--jobs", strconv.Itoa(opts.Jobs))
	}
	args = append(args, "--json")

	var out BatchReport
	if err := c.runJSON(ctx, "batch", args, stdin, false, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// BatchStream evaluates a record corpus in constant-memory streaming JSONL mode (--jsonl),
// invoking onItem for each emitted BatchItem in exact input order and returning the final BatchSummary.
func (c *Client) BatchStream(ctx context.Context, graph GraphSource, records RecordSource, opts BatchOptions, onItem func(BatchItem) error) (*BatchSummary, error) {
	if records == nil {
		return nil, fmt.Errorf("graphula: BatchStream requires records")
	}
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	inputFlag, stdin, err := records.bindInput()
	if err != nil {
		return nil, err
	}
	args := []string{"batch", path, "--input", inputFlag}
	if opts.Compare != nil {
		cmpPath, cmpCleanup, err := opts.Compare.materializeGraph()
		if err != nil {
			return nil, err
		}
		defer cmpCleanup()
		args = append(args, "--compare", cmpPath)
	}
	if err := appendOutputs(&args, opts.Outputs); err != nil {
		return nil, err
	}
	if opts.DriftedOnly {
		args = append(args, "--drifted-only")
	}
	if opts.FiredOnly {
		args = append(args, "--fired-only")
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	if opts.Jobs > 0 {
		args = append(args, "--jobs", strconv.Itoa(opts.Jobs))
	}
	args = append(args, "--jsonl")

	runCtx := ctx
	var cancel context.CancelFunc
	if _, hasDeadline := ctx.Deadline(); !hasDeadline {
		timeout := c.timeout
		if timeout <= 0 {
			timeout = DefaultTimeout
		}
		runCtx, cancel = context.WithTimeout(ctx, timeout)
		defer cancel()
	}
	cmd := exec.CommandContext(runCtx, c.binary, args...)
	if c.cleanEnv {
		cmd.Env = append([]string(nil), c.env...)
	} else if len(c.env) > 0 {
		cmd.Env = append(os.Environ(), c.env...)
	}
	if stdin != nil {
		cmd.Stdin = stdin
	}
	stdoutPipe, err := cmd.StdoutPipe()
	if err != nil {
		return nil, fmt.Errorf("graphula: BatchStream stdout pipe: %w", err)
	}
	var stderrBuf bytes.Buffer
	cmd.Stderr = &stderrBuf
	if err := cmd.Start(); err != nil {
		return nil, fmt.Errorf("graphula: BatchStream start: %w", err)
	}

	reader := bufio.NewReaderSize(stdoutPipe, 64*1024)
	var summary *BatchSummary
	var cbErr error
	for {
		line, readErr := reader.ReadBytes('\n')
		trimmed := bytes.TrimSpace(line)
		if len(trimmed) > 0 {
			var probe struct {
				Kind     string `json:"kind"`
				GraphAID string `json:"graph_a_id"`
			}
			if err := json.Unmarshal(trimmed, &probe); err != nil {
				cbErr = fmt.Errorf("graphula: BatchStream decode line: %w", err)
				break
			}
			if probe.Kind == "batch_summary" || probe.GraphAID != "" {
				var s BatchSummary
				if err := json.Unmarshal(trimmed, &s); err != nil {
					cbErr = fmt.Errorf("graphula: BatchStream decode summary: %w", err)
					break
				}
				summary = &s
			} else if onItem != nil {
				var item BatchItem
				if err := json.Unmarshal(trimmed, &item); err != nil {
					cbErr = fmt.Errorf("graphula: BatchStream decode item: %w", err)
					break
				}
				if err := onItem(item); err != nil {
					cbErr = err
					break
				}
			}
		}
		if readErr == io.EOF {
			break
		}
		if readErr != nil {
			cbErr = fmt.Errorf("graphula: BatchStream read: %w", readErr)
			break
		}
	}

	if cbErr != nil {
		_ = stdoutPipe.Close()
		if cmd.Process != nil {
			_ = cmd.Process.Kill()
		}
		_ = cmd.Wait()
		return nil, cbErr
	}
	if err := cmd.Wait(); err != nil {
		return nil, fmt.Errorf("graphula: BatchStream failed: %w: %s", err, strings.TrimSpace(stderrBuf.String()))
	}
	if summary == nil {
		return nil, fmt.Errorf("graphula: BatchStream exited without batch_summary line")
	}
	return summary, nil
}

// Omissions audits omitted, missing, and default-valued inputs across a corpus of records.
// When opts.FailOnAssumed is true and unsafe assumptions are found, Omissions returns both
// the decoded *OmissionsReport and ErrUnsafeAssumptions.
func (c *Client) Omissions(ctx context.Context, graph GraphSource, records RecordSource, opts OmissionsOptions) (*OmissionsReport, error) {
	if records == nil {
		return nil, fmt.Errorf("graphula: Omissions requires records")
	}
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	inputFlag, stdin, err := records.bindInput()
	if err != nil {
		return nil, err
	}
	args := []string{"omissions", path, "--input", inputFlag}
	if err := appendOutputs(&args, opts.Outputs); err != nil {
		return nil, err
	}
	if opts.AbsentOnly {
		args = append(args, "--absent-only")
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	if opts.FailOnAssumed {
		args = append(args, "--fail-on-assumed")
	}
	args = append(args, "--json")

	stdout, stderr, exitCode, runErr := c.execCLI(ctx, args, stdin)
	if runErr != nil {
		if !(opts.FailOnAssumed && exitCode == 2 && len(bytes.TrimSpace(stdout)) > 0) {
			return nil, &CLIError{Command: "omissions", ExitCode: exitCode, Stderr: stderr, Err: runErr}
		}
	}
	var out OmissionsReport
	if err := json.Unmarshal(stdout, &out); err != nil {
		return nil, &CLIError{
			Command:  "omissions",
			ExitCode: exitCode,
			Stderr:   stderr,
			Err:      fmt.Errorf("decode JSON output: %w", err),
		}
	}
	if opts.FailOnAssumed && exitCode == 2 {
		return &out, ErrUnsafeAssumptions
	}
	return &out, nil
}

// Explain generates a plain-English decision card with stability classification
// and optional smallest verified flip recommendation.
func (c *Client) Explain(ctx context.Context, graph GraphSource, opts ExplainOptions) (*ExplainReport, error) {
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	args := []string{"explain", path}
	if err := appendStateFlags(&args, "--circumstance", opts.Circumstances, "--param", opts.Params); err != nil {
		return nil, err
	}
	if err := appendSetCircFlags(&args, "--circumstance-json", opts.Circumstances, opts.SetCircumstances); err != nil {
		return nil, err
	}
	if err := appendOutputs(&args, opts.Outputs); err != nil {
		return nil, err
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	for _, t := range opts.Targets {
		args = append(args, "--target", t)
	}
	if err := appendOptScalar(&args, "--step", opts.Step); err != nil {
		return nil, err
	}
	args = append(args, "--json")

	var out ExplainReport
	if err := c.runJSON(ctx, "explain", args, nil, false, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// Calibrate scores a graph against labeled records with branch blame and error forensics.
func (c *Client) Calibrate(ctx context.Context, graph GraphSource, records RecordSource, opts CalibrateOptions) (*CalibrateReport, error) {
	if records == nil || opts.Output == "" {
		return nil, fmt.Errorf("graphula: Calibrate requires records and Output")
	}
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	inputFlag, stdin, err := records.bindInput()
	if err != nil {
		return nil, err
	}
	args := []string{"calibrate", path, "--input", inputFlag, "--output", opts.Output}
	if opts.Positive != "" {
		args = append(args, "--positive", opts.Positive)
	}
	if opts.Compare != nil {
		cmpPath, cmpCleanup, err := opts.Compare.materializeGraph()
		if err != nil {
			return nil, err
		}
		defer cmpCleanup()
		args = append(args, "--compare", cmpPath)
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	args = append(args, "--json")

	var out CalibrateReport
	if err := c.runJSON(ctx, "calibrate", args, stdin, false, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// Tune performs an exact continuous 1D sweep over a threshold or weight parameter.
func (c *Client) Tune(ctx context.Context, graph GraphSource, records RecordSource, opts TuneOptions) (*TuneReport, error) {
	if records == nil || opts.Param == "" || opts.Output == "" || opts.Positive == "" {
		return nil, fmt.Errorf("graphula: Tune requires records, Param, Output, and Positive")
	}
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	inputFlag, stdin, err := records.bindInput()
	if err != nil {
		return nil, err
	}
	args := []string{
		"tune", path,
		"--input", inputFlag,
		"--param", opts.Param,
		"--output", opts.Output,
		"--positive", opts.Positive,
	}
	if err := appendOptScalar(&args, "--min", opts.Min); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max", opts.Max); err != nil {
		return nil, err
	}
	if opts.Objective != "" {
		args = append(args, "--objective", string(opts.Objective))
	}
	if err := appendOptScalar(&args, "--fp-cost", opts.FPCost); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--fn-cost", opts.FNCost); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max-fpr", opts.MaxFPR); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--min-precision", opts.MinPrecision); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--min-recall", opts.MinRecall); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--min-margin", opts.MinMargin); err != nil {
		return nil, err
	}
	if opts.HeldOut != nil {
		hoPath, hoCleanup, err := materializeRecordFile(opts.HeldOut)
		if err != nil {
			return nil, err
		}
		defer hoCleanup()
		args = append(args, "--held-out", hoPath)
	}
	if opts.Folds < 0 || opts.Folds == 1 {
		return nil, fmt.Errorf("graphula: Folds must be >= 2 when set, got %d", opts.Folds)
	}
	if opts.Folds >= 2 {
		args = append(args, "--folds", strconv.Itoa(opts.Folds))
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	if opts.HTMLOut != "" {
		args = append(args, "--html", opts.HTMLOut)
	}
	args = append(args, "--json")

	var out TuneReport
	if err := c.runJSON(ctx, "tune", args, stdin, true, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// Tune2D performs an exact continuous 2D joint parameter sweep over convex polygons and regions.
func (c *Client) Tune2D(ctx context.Context, graph GraphSource, records RecordSource, opts Tune2DOptions) (*TuneReport2D, error) {
	if records == nil || opts.ParamX == "" || opts.ParamY == "" || opts.Output == "" || opts.Positive == "" {
		return nil, fmt.Errorf("graphula: Tune2D requires records, ParamX, ParamY, Output, and Positive")
	}
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	inputFlag, stdin, err := records.bindInput()
	if err != nil {
		return nil, err
	}
	args := []string{
		"tune2d", path,
		"--input", inputFlag,
		"--param-x", opts.ParamX,
		"--param-y", opts.ParamY,
		"--output", opts.Output,
		"--positive", opts.Positive,
	}
	if err := appendOptScalar(&args, "--min-x", opts.MinX); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max-x", opts.MaxX); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--min-y", opts.MinY); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max-y", opts.MaxY); err != nil {
		return nil, err
	}
	if err := appendOptPositiveInt(&args, "--max-cells", opts.MaxCells); err != nil {
		return nil, err
	}
	if opts.AllBorderRecords && opts.MaxBorderRecords != nil {
		return nil, fmt.Errorf("graphula: AllBorderRecords and MaxBorderRecords are mutually exclusive")
	}
	if opts.AllBorderRecords {
		args = append(args, "--all-border-records")
	} else if opts.MaxBorderRecords != nil {
		if *opts.MaxBorderRecords < 0 {
			return nil, fmt.Errorf("graphula: MaxBorderRecords must be >= 0, got %d", *opts.MaxBorderRecords)
		}
		args = append(args, "--max-border-records", strconv.Itoa(*opts.MaxBorderRecords))
	}
	if opts.Objective != "" {
		args = append(args, "--objective", string(opts.Objective))
	}
	if err := appendOptScalar(&args, "--fp-cost", opts.FPCost); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--fn-cost", opts.FNCost); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max-fpr", opts.MaxFPR); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--min-precision", opts.MinPrecision); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--min-recall", opts.MinRecall); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--min-margin", opts.MinMargin); err != nil {
		return nil, err
	}
	if opts.HeldOut != nil {
		hoPath, hoCleanup, err := materializeRecordFile(opts.HeldOut)
		if err != nil {
			return nil, err
		}
		defer hoCleanup()
		args = append(args, "--held-out", hoPath)
	}
	if opts.Folds < 0 || opts.Folds == 1 {
		return nil, fmt.Errorf("graphula: Folds must be >= 2 when set, got %d", opts.Folds)
	}
	if opts.Folds >= 2 {
		args = append(args, "--folds", strconv.Itoa(opts.Folds))
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	if opts.HTMLOut != "" {
		args = append(args, "--html", opts.HTMLOut)
	}
	if opts.HTML3DOut != "" {
		args = append(args, "--html-3d", opts.HTML3DOut)
	}
	args = append(args, "--json")

	var out TuneReport2D
	if err := c.runJSON(ctx, "tune2d", args, stdin, true, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

func validateLineParamKey(field, k string) error {
	if strings.TrimSpace(k) == "" || strings.ContainsAny(k, "=,:") {
		return fmt.Errorf("graphula: invalid %s parameter key %q", field, k)
	}
	return nil
}

func formatScalarMapArg(field string, m map[string]Scalar) (string, error) {
	if len(m) == 0 {
		return "", nil
	}
	keys := make([]string, 0, len(m))
	for k := range m {
		if err := validateLineParamKey(field, k); err != nil {
			return "", err
		}
		keys = append(keys, k)
	}
	sort.Strings(keys)
	parts := make([]string, 0, len(keys))
	for _, k := range keys {
		if err := m[k].Validate(); err != nil {
			return "", fmt.Errorf("graphula: invalid scalar for %s[%q]: %w", field, k, err)
		}
		parts = append(parts, k+"="+string(m[k]))
	}
	return strings.Join(parts, ","), nil
}

// TuneLine performs an exact 1D directional line search along p(t) = origin + t * direction.
func (c *Client) TuneLine(ctx context.Context, graph GraphSource, records RecordSource, opts TuneLineOptions) (*TuneLineReport, error) {
	if records == nil || len(opts.Direction) == 0 || opts.Output == "" || opts.Positive == "" {
		return nil, fmt.Errorf("graphula: TuneLine requires records, Direction, Output, and Positive")
	}
	dirArg, err := formatScalarMapArg("Direction", opts.Direction)
	if err != nil {
		return nil, err
	}
	var origArg string
	if len(opts.Origin) > 0 {
		origArg, err = formatScalarMapArg("Origin", opts.Origin)
		if err != nil {
			return nil, err
		}
	}
	if opts.Folds < 0 || opts.Folds == 1 {
		return nil, fmt.Errorf("graphula: Folds must be >= 2 when set, got %d", opts.Folds)
	}
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	inputFlag, stdin, err := records.bindInput()
	if err != nil {
		return nil, err
	}
	args := []string{
		"tune", path,
		"--input", inputFlag,
		"--direction", dirArg,
		"--output", opts.Output,
		"--positive", opts.Positive,
	}
	if origArg != "" {
		args = append(args, "--origin", origArg)
	}
	if err := appendOptScalar(&args, "--min", opts.Min); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max", opts.Max); err != nil {
		return nil, err
	}
	if opts.Objective != "" {
		args = append(args, "--objective", string(opts.Objective))
	}
	if err := appendOptScalar(&args, "--fp-cost", opts.FPCost); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--fn-cost", opts.FNCost); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max-fpr", opts.MaxFPR); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--min-precision", opts.MinPrecision); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--min-recall", opts.MinRecall); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--min-margin", opts.MinMargin); err != nil {
		return nil, err
	}
	if opts.HeldOut != nil {
		hoPath, hoCleanup, err := materializeRecordFile(opts.HeldOut)
		if err != nil {
			return nil, err
		}
		defer hoCleanup()
		args = append(args, "--held-out", hoPath)
	}
	if opts.Folds >= 2 {
		args = append(args, "--folds", strconv.Itoa(opts.Folds))
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	if opts.HTMLOut != "" {
		args = append(args, "--html", opts.HTMLOut)
	}
	args = append(args, "--json")

	var out TuneLineReport
	if err := c.runJSON(ctx, "tune", args, stdin, true, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// Descent runs deterministic multi-start descent built strictly from exact 1D line searches.
func (c *Client) Descent(ctx context.Context, graph GraphSource, records RecordSource, opts DescentOptions) (*DescentReport, error) {
	if records == nil || len(opts.Params) == 0 || opts.Output == "" || opts.Positive == "" {
		return nil, fmt.Errorf("graphula: Descent requires records, Params, Output, and Positive")
	}
	if opts.DirectionsPreset != "" && len(opts.Directions) > 0 {
		return nil, fmt.Errorf("graphula: Descent accepts either DirectionsPreset or Directions, not both")
	}
	for _, p := range opts.Params {
		if err := validateLineParamKey("Params", p); err != nil {
			return nil, err
		}
	}
	var boundsArg string
	if len(opts.Bounds) > 0 {
		keys := make([]string, 0, len(opts.Bounds))
		for k := range opts.Bounds {
			if err := validateLineParamKey("Bounds", k); err != nil {
				return nil, err
			}
			keys = append(keys, k)
		}
		sort.Strings(keys)
		parts := make([]string, 0, len(keys))
		for _, k := range keys {
			b := opts.Bounds[k]
			if err := b.Min.Validate(); err != nil {
				return nil, fmt.Errorf("graphula: invalid Bounds[%q].Min: %w", k, err)
			}
			if err := b.Max.Validate(); err != nil {
				return nil, fmt.Errorf("graphula: invalid Bounds[%q].Max: %w", k, err)
			}
			parts = append(parts, k+"="+string(b.Min)+":"+string(b.Max))
		}
		boundsArg = strings.Join(parts, ",")
	}
	dirArgs := make([]string, 0, len(opts.Directions))
	for i, dir := range opts.Directions {
		if len(dir) == 0 {
			return nil, fmt.Errorf("graphula: Directions[%d] must not be empty", i)
		}
		dArg, err := formatScalarMapArg("Directions", dir)
		if err != nil {
			return nil, err
		}
		dirArgs = append(dirArgs, dArg)
	}
	var startArg string
	if len(opts.Start) > 0 {
		var err error
		startArg, err = formatScalarMapArg("Start", opts.Start)
		if err != nil {
			return nil, err
		}
	}
	if opts.Restarts < 0 {
		return nil, fmt.Errorf("graphula: Restarts must be >= 0, got %d", opts.Restarts)
	}
	if opts.MaxIters < 0 {
		return nil, fmt.Errorf("graphula: MaxIters must be >= 0, got %d", opts.MaxIters)
	}
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return nil, err
	}
	defer cleanup()
	inputFlag, stdin, err := records.bindInput()
	if err != nil {
		return nil, err
	}
	args := []string{
		"descent", path,
		"--input", inputFlag,
		"--params", strings.Join(opts.Params, ","),
		"--output", opts.Output,
		"--positive", opts.Positive,
		"--seed", strconv.FormatUint(opts.Seed, 10),
	}
	if boundsArg != "" {
		args = append(args, "--bounds", boundsArg)
	}
	if opts.DirectionsPreset != "" {
		args = append(args, "--directions", opts.DirectionsPreset)
	}
	for _, dArg := range dirArgs {
		args = append(args, "--direction", dArg)
	}
	if startArg != "" {
		args = append(args, "--start", startArg)
	}
	if opts.Restarts > 0 {
		args = append(args, "--restarts", strconv.Itoa(opts.Restarts))
	}
	if opts.MaxIters > 0 {
		args = append(args, "--max-iters", strconv.Itoa(opts.MaxIters))
	}
	if opts.Objective != "" {
		args = append(args, "--objective", string(opts.Objective))
	}
	if err := appendOptScalar(&args, "--fp-cost", opts.FPCost); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--fn-cost", opts.FNCost); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--max-fpr", opts.MaxFPR); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--min-precision", opts.MinPrecision); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--min-recall", opts.MinRecall); err != nil {
		return nil, err
	}
	if err := appendOptScalar(&args, "--min-margin", opts.MinMargin); err != nil {
		return nil, err
	}
	if opts.HeldOut != nil {
		hoPath, hoCleanup, err := materializeRecordFile(opts.HeldOut)
		if err != nil {
			return nil, err
		}
		defer hoCleanup()
		args = append(args, "--held-out", hoPath)
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	args = append(args, "--json")

	var out DescentReport
	if err := c.runJSON(ctx, "descent", args, stdin, true, false, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// ExportHTML renders a zero-CDN single-file interactive HTML+SVG explorer for a 1D or 2D atlas.
func (c *Client) ExportHTML(ctx context.Context, graph GraphSource, opts ExportHTMLOptions) (string, error) {
	has1D := opts.Axis != ""
	hasAny2D := opts.AxisX != "" || opts.AxisY != ""
	is2D := opts.AxisX != "" && opts.AxisY != ""
	if has1D && hasAny2D {
		return "", fmt.Errorf("graphula: ExportHTML cannot combine Axis with AxisX/AxisY")
	}
	if hasAny2D && !is2D {
		return "", fmt.Errorf("graphula: ExportHTML 2D mode requires both AxisX and AxisY")
	}
	if !has1D && !is2D {
		return "", fmt.Errorf("graphula: ExportHTML requires Axis (1D) or AxisX and AxisY (2D)")
	}
	if opts.ZOutput != "" && !opts.ThreeD {
		return "", fmt.Errorf("graphula: ExportHTML ZOutput requires ThreeD")
	}
	if opts.ThreeD && !is2D {
		return "", fmt.Errorf("graphula: ExportHTML ThreeD requires 2D mode (AxisX and AxisY)")
	}
	path, cleanup, err := materializeRequiredGraph(graph)
	if err != nil {
		return "", err
	}
	defer cleanup()
	args := []string{"export-html", path}
	if is2D {
		args = append(args, "--axis-x", opts.AxisX, "--axis-y", opts.AxisY)
		if err := appendOptScalar(&args, "--min-x", opts.MinX); err != nil {
			return "", err
		}
		if err := appendOptScalar(&args, "--max-x", opts.MaxX); err != nil {
			return "", err
		}
		if err := appendOptScalar(&args, "--min-y", opts.MinY); err != nil {
			return "", err
		}
		if err := appendOptScalar(&args, "--max-y", opts.MaxY); err != nil {
			return "", err
		}
		if err := appendOptPositiveInt(&args, "--max-cells", opts.MaxCells); err != nil {
			return "", err
		}
	} else {
		args = append(args, "--axis", opts.Axis)
		if err := appendOptScalar(&args, "--min", opts.Min); err != nil {
			return "", err
		}
		if err := appendOptScalar(&args, "--max", opts.Max); err != nil {
			return "", err
		}
	}
	if opts.Objective != "" || opts.Direction != "" {
		if opts.Objective == "" {
			return "", fmt.Errorf("graphula: ExportHTML Direction requires Objective")
		}
		dirFlag, err := directionFlag(opts.Direction)
		if err != nil {
			return "", err
		}
		args = append(args, dirFlag, opts.Objective)
	}
	for _, w := range opts.Constraints {
		args = append(args, "--where", w)
	}
	if err := appendOptScalar(&args, "--flip-at-x", opts.FlipAtX); err != nil {
		return "", err
	}
	if err := appendOptScalar(&args, "--flip-at-y", opts.FlipAtY); err != nil {
		return "", err
	}
	if err := appendOptScalar(&args, "--weight-x", opts.WeightX); err != nil {
		return "", err
	}
	if err := appendOptScalar(&args, "--weight-y", opts.WeightY); err != nil {
		return "", err
	}
	if err := appendOptScalar(&args, "--step", opts.Step); err != nil {
		return "", err
	}
	for _, t := range opts.Targets {
		args = append(args, "--target", t)
	}
	if err := appendStateFlags(&args, "--circumstance", opts.Circumstances, "--param", opts.Params); err != nil {
		return "", err
	}
	if err := appendSetCircFlags(&args, "--circumstance-json", opts.Circumstances, opts.SetCircumstances); err != nil {
		return "", err
	}
	if err := appendOutputs(&args, opts.Outputs); err != nil {
		return "", err
	}
	if opts.StrictMissing {
		args = append(args, "--strict-missing")
	}
	if opts.ThreeD {
		args = append(args, "--3d")
	}
	if opts.ZOutput != "" {
		args = append(args, "--z-output", opts.ZOutput)
	}

	stdout, stderr, exitCode, runErr := c.execCLI(ctx, args, nil)
	if runErr != nil {
		return "", &CLIError{Command: "export-html", ExitCode: exitCode, Stderr: stderr, Err: runErr}
	}
	return string(stdout), nil
}

// --- Subprocess & Flag Helpers ---

func (c *Client) runJSON(
	ctx context.Context,
	subcommand string,
	args []string,
	stdin io.Reader,
	allowExit2 bool,
	allowExit1JSON bool,
	dst any,
) error {
	stdout, stderr, exitCode, runErr := c.execCLI(ctx, args, stdin)
	if runErr != nil {
		allowed := (allowExit2 && exitCode == 2) || (allowExit1JSON && exitCode == 1)
		if !allowed || len(bytes.TrimSpace(stdout)) == 0 {
			return &CLIError{Command: subcommand, ExitCode: exitCode, Stderr: stderr, Err: runErr}
		}
	}
	if err := json.Unmarshal(stdout, dst); err != nil {
		return &CLIError{
			Command:  subcommand,
			ExitCode: exitCode,
			Stderr:   stderr,
			Err:      fmt.Errorf("decode JSON output: %w", err),
		}
	}
	return nil
}

type limitedBuffer struct {
	buf      bytes.Buffer
	limit    int64
	exceeded bool
}

func (w *limitedBuffer) Write(p []byte) (int, error) {
	if w.limit <= 0 {
		return w.buf.Write(p)
	}
	remaining := w.limit - int64(w.buf.Len())
	if remaining <= 0 {
		w.exceeded = true
		return 0, ErrOutputLimitExceeded
	}
	if int64(len(p)) > remaining {
		_, _ = w.buf.Write(p[:remaining])
		w.exceeded = true
		return int(remaining), ErrOutputLimitExceeded
	}
	return w.buf.Write(p)
}

func (c *Client) execCLI(ctx context.Context, args []string, stdin io.Reader) (stdout []byte, stderr string, exitCode int, err error) {
	if ctx == nil {
		ctx = context.Background()
	}
	if c.timeout > 0 {
		if _, hasDeadline := ctx.Deadline(); !hasDeadline {
			var cancel context.CancelFunc
			ctx, cancel = context.WithTimeout(ctx, c.timeout)
			defer cancel()
		}
	}
	cmd := exec.CommandContext(ctx, c.binary, args...)
	configureProcGroup(cmd)
	if c.cleanEnv {
		if len(c.env) == 0 {
			cmd.Env = []string{}
		} else {
			cmd.Env = append([]string(nil), c.env...)
		}
	} else if len(c.env) > 0 {
		cmd.Env = append(os.Environ(), c.env...)
	}
	if stdin != nil {
		cmd.Stdin = stdin
	}
	outBuf := limitedBuffer{limit: c.maxOutputBytes}
	errBuf := limitedBuffer{limit: c.maxOutputBytes}
	cmd.Stdout = &outBuf
	cmd.Stderr = &errBuf

	err = cmd.Run()
	if err != nil {
		if ctxErr := ctx.Err(); ctxErr != nil {
			// Keep both: callers can test errors.Is(err, context.DeadlineExceeded)
			// and still see how the process ended.
			err = fmt.Errorf("%w: %w", ctxErr, err)
		}
	}
	stderr = strings.TrimSpace(errBuf.buf.String())
	if outBuf.exceeded || errBuf.exceeded {
		exitCode = -1
		return outBuf.buf.Bytes(), stderr, exitCode, ErrOutputLimitExceeded
	}
	if err != nil {
		var exitErr *exec.ExitError
		if errors.As(err, &exitErr) {
			exitCode = exitErr.ExitCode()
		} else {
			exitCode = -1
		}
	}
	return outBuf.buf.Bytes(), stderr, exitCode, err
}

func materializeRequiredGraph(src GraphSource) (string, func(), error) {
	if src == nil {
		return "", func() {}, fmt.Errorf("graphula: nil GraphSource")
	}
	return src.materializeGraph()
}

func directionFlag(dir Direction) (string, error) {
	switch dir {
	case DirectionMaximize:
		return "--maximize", nil
	case DirectionMinimize:
		return "--minimize", nil
	default:
		return "", fmt.Errorf("graphula: invalid Direction %q (expected %q or %q)", dir, DirectionMaximize, DirectionMinimize)
	}
}

func appendOptScalar(args *[]string, flag string, v *Scalar) error {
	if v == nil {
		return nil
	}
	if err := v.Validate(); err != nil {
		return fmt.Errorf("graphula: %s: %w", flag, err)
	}
	*args = append(*args, flag, string(*v))
	return nil
}

func appendOptPositiveInt(args *[]string, flag string, v int) error {
	if v < 0 {
		return fmt.Errorf("graphula: %s cannot be negative (%d)", flag, v)
	}
	if v > 0 {
		*args = append(*args, flag, strconv.Itoa(v))
	}
	return nil
}

func appendKVFlags(args *[]string, flag string, kv map[string]string) error {
	if len(kv) == 0 {
		return nil
	}
	keys := make([]string, 0, len(kv))
	for k := range kv {
		if k == "" || strings.ContainsRune(k, '=') {
			return fmt.Errorf("graphula: %s key %q cannot be empty or contain '='", flag, k)
		}
		keys = append(keys, k)
	}
	sort.Strings(keys)
	for _, k := range keys {
		*args = append(*args, flag, k+"="+kv[k])
	}
	return nil
}

func appendStateFlags(args *[]string, circFlag string, circ map[string]string, paramFlag string, params map[string]Scalar) error {
	if err := appendKVFlags(args, circFlag, circ); err != nil {
		return err
	}
	if len(params) == 0 {
		return nil
	}
	keys := make([]string, 0, len(params))
	for k := range params {
		if k == "" || strings.ContainsRune(k, '=') {
			return fmt.Errorf("graphula: %s key %q cannot be empty or contain '='", paramFlag, k)
		}
		keys = append(keys, k)
	}
	sort.Strings(keys)
	for _, k := range keys {
		v := params[k]
		if v.IsMissing() {
			*args = append(*args, paramFlag, k+"=missing")
			continue
		}
		if err := v.Validate(); err != nil {
			return fmt.Errorf("graphula: %s %q: %w", paramFlag, k, err)
		}
		*args = append(*args, paramFlag, k+"="+string(v))
	}
	return nil
}

func appendSetCircFlags(args *[]string, flag string, scalarCircs map[string]string, setCircs map[string][]string) error {
	if len(setCircs) == 0 {
		return nil
	}
	keys := make([]string, 0, len(setCircs))
	for k := range setCircs {
		if k == "" || strings.ContainsRune(k, '=') {
			return fmt.Errorf("graphula: %s set key %q cannot be empty or contain '='", flag, k)
		}
		if _, dup := scalarCircs[k]; dup {
			return fmt.Errorf("graphula: %s %q specified in both Circumstances and SetCircumstances", flag, k)
		}
		keys = append(keys, k)
	}
	sort.Strings(keys)
	for _, k := range keys {
		vals := setCircs[k]
		if vals == nil {
			vals = []string{}
		}
		raw, err := json.Marshal(vals)
		if err != nil {
			return fmt.Errorf("graphula: %s %q: %w", flag, k, err)
		}
		*args = append(*args, flag, k+"="+string(raw))
	}
	return nil
}

func appendOutputs(args *[]string, outputs []string) error {
	for i, o := range outputs {
		if strings.TrimSpace(o) == "" {
			return fmt.Errorf("graphula: outputs[%d] cannot be empty or whitespace", i)
		}
		*args = append(*args, "--output", o)
	}
	return nil
}
