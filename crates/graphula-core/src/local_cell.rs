//! Exact multi-dimensional local-cell extraction, inscribed L-infinity solid core,
//! and 1-hop wall-crossing traversal (`graphula local-cell`).
//!
//! Instead of globally enumerating O(n^d) polyhedra across d parameters, this module
//! traces a single concrete operating point `x_0` through the `FormulaGraph` symbolically
//! over exact `i128` multi-variable affine forms `c_0 + sum(a_k * p_k)`.
//!
//! Every branching/piecewise decision evaluated along the active path records its exact
//! linear half-space wall `a_i . p <op> b_i`. From the deduplicated wall set `P(x_0)`,
//! the engine computes in O(m * d) exact rational operations (zero LP solver, zero floats):
//! - The exact inscribed L-infinity hypercube ("solid core"):
//!   `r_inf = min_i (b_i - a_i . x_0) / ||a_i||_1`,
//!   provably guaranteeing that every point inside the solid core satisfies all active
//!   walls and preserves exact formula, output, branch, and citation invariance.
//! - Exact 1D axis clearances along every active coordinate axis in both `-` and `+`
//!   directions.
//! - Deterministic canonical `cell_id` (SHA-256 over canonical walls, circumstances,
//!   active formulas, and branches) so any two points in the same cell yield the same ID.
//! - Stateless 1-hop wall-crossing (`step_across_wall`) to lazily materialize an adjacent
//!   cell across any policy wall.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use graphula_ir::{
    CmpOp, Condition, Expr, FormulaGraph, JsonValue, MatchCase, Outcome, Rational, SCHEMA_V1,
};

use crate::descent::point_map_json;
use crate::engine::{select_outputs, StateInput};
use crate::pwa::{
    first_refusal, is_refusal, prunes, settle_owned, CellVal, CoreError, ScalarValue,
};
use crate::set_axis::{
    analyze_set_axis_sensitivity, set_axis_sensitivity_json, SetAxisSensitivity,
};

/// Exact d-dimensional rational affine expression `constant + sum_k coeffs[k] * p_k`.
///
/// Only non-zero coefficients are stored in `coeffs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MultiAffine {
    pub constant: Rational,
    pub coeffs: BTreeMap<String, Rational>,
}

impl MultiAffine {
    pub fn constant(c: Rational) -> Self {
        Self {
            constant: c,
            coeffs: BTreeMap::new(),
        }
    }

    pub fn var(name: String) -> Self {
        let mut coeffs = BTreeMap::new();
        coeffs.insert(name, Rational::ONE);
        Self {
            constant: Rational::ZERO,
            coeffs,
        }
    }

    pub fn is_constant(&self) -> bool {
        self.coeffs.is_empty()
    }

    pub fn eval_at(&self, point: &BTreeMap<String, Rational>) -> Result<Rational, CoreError> {
        let mut acc = self.constant;
        for (axis, &coeff) in &self.coeffs {
            let val = point.get(axis).copied().ok_or_else(|| {
                CoreError::InvalidInput(format!(
                    "missing coordinate for active axis '{}' during evaluation",
                    axis
                ))
            })?;
            let term = coeff.checked_mul(val)?;
            acc = acc.checked_add(term)?;
        }
        Ok(acc)
    }

    pub fn checked_add(&self, rhs: &Self) -> Result<Self, CoreError> {
        let constant = self.constant.checked_add(rhs.constant)?;
        let mut coeffs = self.coeffs.clone();
        for (k, &v) in &rhs.coeffs {
            let sum = match coeffs.get(k).copied() {
                Some(existing) => existing.checked_add(v)?,
                None => v,
            };
            if sum.is_zero() {
                coeffs.remove(k);
            } else {
                coeffs.insert(k.clone(), sum);
            }
        }
        Ok(Self { constant, coeffs })
    }

    pub fn checked_neg(&self) -> Result<Self, CoreError> {
        let constant = self.constant.checked_neg()?;
        let mut coeffs = BTreeMap::new();
        for (k, &v) in &self.coeffs {
            coeffs.insert(k.clone(), v.checked_neg()?);
        }
        Ok(Self { constant, coeffs })
    }

    pub fn checked_sub(&self, rhs: &Self) -> Result<Self, CoreError> {
        self.checked_add(&rhs.checked_neg()?)
    }

    pub fn checked_scale(&self, factor: Rational) -> Result<Self, CoreError> {
        if factor.is_zero() {
            return Ok(Self::constant(Rational::ZERO));
        }
        let constant = self.constant.checked_mul(factor)?;
        let mut coeffs = BTreeMap::new();
        for (k, &v) in &self.coeffs {
            let scaled = v.checked_mul(factor)?;
            if !scaled.is_zero() {
                coeffs.insert(k.clone(), scaled);
            }
        }
        Ok(Self { constant, coeffs })
    }

    pub fn checked_mul_affine(&self, rhs: &Self) -> Result<Self, CoreError> {
        if self.is_constant() {
            rhs.checked_scale(self.constant)
        } else if rhs.is_constant() {
            self.checked_scale(rhs.constant)
        } else {
            let lhs_axes: Vec<&str> = self.coeffs.keys().map(String::as_str).collect();
            let rhs_axes: Vec<&str> = rhs.coeffs.keys().map(String::as_str).collect();
            Err(CoreError::NonAffineSweep(format!(
                "multiplying expressions that both depend on active axes ([{}] * [{}]); pin one side outside --axes",
                lhs_axes.join(", "),
                rhs_axes.join(", ")
            )))
        }
    }

    pub fn l1_norm(&self) -> Result<Rational, CoreError> {
        let mut acc = Rational::ZERO;
        for &v in self.coeffs.values() {
            acc = acc.checked_add(v.checked_abs()?)?;
        }
        Ok(acc)
    }

    pub fn to_formula_string(&self) -> String {
        if self.coeffs.is_empty() {
            return self.constant.to_exact_string();
        }
        let mut out = format_linear_terms(&self.coeffs);
        if !self.constant.is_zero() {
            if self.constant.is_positive() {
                out.push_str(" + ");
                out.push_str(&self.constant.to_exact_string());
            } else {
                let abs = self
                    .constant
                    .checked_abs()
                    .map(|r| r.to_exact_string())
                    .unwrap_or_else(|_| self.constant.to_exact_string());
                out.push_str(" - ");
                out.push_str(&abs);
            }
        }
        out
    }
}

impl fmt::Display for MultiAffine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_formula_string())
    }
}

fn format_linear_terms(coeffs: &BTreeMap<String, Rational>) -> String {
    let mut parts = Vec::with_capacity(coeffs.len());
    for (idx, (axis, &c)) in coeffs.iter().enumerate() {
        let neg = c.is_negative();
        let abs = c.checked_abs().unwrap_or(c);
        let mag = if abs == Rational::ONE {
            axis.clone()
        } else {
            format!("{}*{}", abs.to_exact_string(), axis)
        };
        if idx == 0 {
            if neg {
                parts.push(format!("-{}", mag));
            } else {
                parts.push(mag);
            }
        } else if neg {
            parts.push(format!(" - {}", mag));
        } else {
            parts.push(format!(" + {}", mag));
        }
    }
    parts.concat()
}

/// Exact formula carried by an output across a multi-D local cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalFormula {
    Num(MultiAffine),
    Sym(String),
    Set(BTreeSet<String>),
}

impl LocalFormula {
    pub fn eval_at(&self, point: &BTreeMap<String, Rational>) -> Result<ScalarValue, CoreError> {
        match self {
            LocalFormula::Num(aff) => Ok(ScalarValue::Num(aff.eval_at(point)?)),
            LocalFormula::Sym(s) => Ok(ScalarValue::Sym(s.clone())),
            LocalFormula::Set(set) => Ok(ScalarValue::Set(set.clone())),
        }
    }

    pub fn to_formula_string(&self) -> String {
        match self {
            LocalFormula::Num(aff) => aff.to_formula_string(),
            LocalFormula::Sym(s) => format!("\"{}\"", s),
            LocalFormula::Set(set) => {
                let items: Vec<&str> = set.iter().map(String::as_str).collect();
                format!("{{{}}}", items.join(", "))
            }
        }
    }
}

impl fmt::Display for LocalFormula {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_formula_string())
    }
}

/// Canonical half-space comparator oriented so `coeffs . x_0 <= rhs` (or `==` for `Eq`).
///
/// Variant ordering `Eq < Lt < Le` reflects tightness on identical hyperplanes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HalfSpaceOp {
    Eq,
    Lt,
    Le,
}

impl HalfSpaceOp {
    pub fn as_str(self) -> &'static str {
        match self {
            HalfSpaceOp::Eq => "==",
            HalfSpaceOp::Lt => "<",
            HalfSpaceOp::Le => "<=",
        }
    }

    pub fn satisfies(self, lhs: Rational, rhs: Rational) -> bool {
        match self {
            HalfSpaceOp::Eq => lhs == rhs,
            HalfSpaceOp::Lt => lhs < rhs,
            HalfSpaceOp::Le => lhs <= rhs,
        }
    }
}

/// AST construct that originated a half-space wall.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum WallKind {
    Cmp,
    Min,
    Max,
    Clamp,
    Brackets,
    LinearPhaseout,
    ParamBound,
}

impl WallKind {
    pub fn as_str(self) -> &'static str {
        match self {
            WallKind::Cmp => "cmp",
            WallKind::Min => "min",
            WallKind::Max => "max",
            WallKind::Clamp => "clamp",
            WallKind::Brackets => "brackets",
            WallKind::LinearPhaseout => "linear_phaseout",
            WallKind::ParamBound => "param_bound",
        }
    }
}

/// Provenance record identifying where a half-space wall arose in the graph.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct WallSource {
    pub node: String,
    pub kind: WallKind,
    pub detail: String,
}

/// Exact 1D distance from `x_0` to one wall along a single coordinate axis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AxisWallClearance {
    /// `+1` if increasing the axis moves toward the wall, `-1` if decreasing does,
    /// `0` for an equality wall (tight at distance 0 in both directions).
    pub direction: i8,
    pub distance: Rational,
    pub hit_value: Rational,
}

/// One canonical active linear half-space `coeffs . p <op> rhs` bounding the local cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HalfSpaceWall {
    pub id: usize,
    pub coeffs: BTreeMap<String, Rational>,
    pub op: HalfSpaceOp,
    pub rhs: Rational,
    pub sources: Vec<WallSource>,
    pub is_param_bound: bool,
    pub slack: Rational,
    pub l1_norm: Rational,
    pub linf_clearance: Rational,
    pub axis_clearances: BTreeMap<String, AxisWallClearance>,
    pub touch_point: BTreeMap<String, Rational>,
}

impl HalfSpaceWall {
    pub fn formula_string(&self) -> String {
        format!(
            "{} {} {}",
            format_linear_terms(&self.coeffs),
            self.op.as_str(),
            self.rhs.to_exact_string()
        )
    }

    pub fn contains(&self, point: &BTreeMap<String, Rational>) -> Result<bool, CoreError> {
        let mut lhs = Rational::ZERO;
        for (axis, &coeff) in &self.coeffs {
            let val = point.get(axis).copied().ok_or_else(|| {
                CoreError::InvalidInput(format!(
                    "missing coordinate for active axis '{}' in point membership check",
                    axis
                ))
            })?;
            lhs = lhs.checked_add(coeff.checked_mul(val)?)?;
        }
        Ok(self.op.satisfies(lhs, self.rhs))
    }
}

/// Exact 1D reach inside the local cell along one active coordinate axis while all other
/// axes remain pinned at `x_0`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AxisReach {
    pub axis: String,
    pub at: Rational,
    pub lower_clearance: Option<Rational>,
    pub lower_bound: Option<Rational>,
    pub lower_closed: bool,
    pub lower_wall_id: Option<usize>,
    pub upper_clearance: Option<Rational>,
    pub upper_bound: Option<Rational>,
    pub upper_closed: bool,
    pub upper_wall_id: Option<usize>,
}

/// Exact inscribed L-infinity hypercube ("solid core") centered at `x_0` inside `P(x_0)`.
///
/// Every point `x` accepted by `solid_core_contains` satisfies every active half-space
/// wall of the local cell with zero dot-product evaluation (O(d) coordinate checks).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SolidCore {
    pub center: BTreeMap<String, Rational>,
    /// Exact L-infinity radius `min_i (slack_i / ||a_i||_1)` across all walls (including
    /// parameter domain bounds when enabled). `None` iff no walls constrain the active axes.
    pub linf_radius: Option<Rational>,
    /// True if points at exact distance `||x - x_0||_inf == r` are included (all tightest
    /// walls are non-strict `<=`, or the box is unbounded / singleton at `x_0`).
    pub closed: bool,
    /// True iff `linf_radius == Some(0)` (`x_0` sits directly on a wall or equality locus).
    pub on_boundary: bool,
    /// Wall IDs achieving `linf_radius`.
    pub tightest_walls: Vec<usize>,
    /// Exact axis bounds `[center[k] - r, center[k] + r]` when `linf_radius = Some(r)`.
    pub box_bounds: BTreeMap<String, (Rational, Rational)>,
    /// Exact L-infinity clearance to the nearest non-param-bound policy wall (`None` if no
    /// policy wall depends on the active axes).
    pub policy_linf_radius: Option<Rational>,
    /// True if all tightest policy walls are non-strict `<=` (or no policy walls exist).
    pub policy_closed: bool,
    /// Policy wall IDs achieving `policy_linf_radius`.
    pub tightest_policy_walls: Vec<usize>,
}

/// Output value at `x_0` paired with its exact multi-D formula across the cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalOutput {
    pub value: Outcome<ScalarValue>,
    pub formula: Outcome<LocalFormula>,
}

/// Configuration for `extract_local_cell`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalCellConfig {
    /// Active numeric parameters to treat as free coordinates. When empty, defaults to all
    /// declared numeric parameters with concrete (non-missing) values at `state`.
    pub active_axes: Vec<String>,
    /// Include declared parameter `[min, max]` domain bounds as walls (default: `true`).
    pub include_param_bounds: bool,
}

impl Default for LocalCellConfig {
    fn default() -> Self {
        Self {
            active_axes: Vec::new(),
            include_param_bounds: true,
        }
    }
}

/// Full local-cell report returned by `extract_local_cell`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalCellReport {
    pub graph_id: String,
    pub cell_id: String,
    pub active_axes: Vec<String>,
    pub active_set_axes: Vec<String>,
    pub point: BTreeMap<String, Rational>,
    pub fixed_params: BTreeMap<String, Option<Rational>>,
    pub circumstances: BTreeMap<String, String>,
    pub set_circumstances: BTreeMap<String, BTreeSet<String>>,
    pub missing_circumstances: BTreeSet<String>,
    pub defaulted: BTreeSet<String>,
    pub include_param_bounds: bool,
    pub outputs: BTreeMap<String, LocalOutput>,
    pub active_branches: BTreeSet<String>,
    pub citations: BTreeSet<String>,
    pub walls: Vec<HalfSpaceWall>,
    pub solid_core: SolidCore,
    pub axis_reaches: BTreeMap<String, AxisReach>,
    pub set_axes: Vec<SetAxisSensitivity>,
}

/// Report produced by stepping across one wall of a local cell into its adjacent cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WallStepReport {
    pub graph_id: String,
    pub from_cell_id: String,
    pub to_cell_id: String,
    pub same_cell: bool,
    pub wall_id: usize,
    pub wall_formula: String,
    pub wall_kind: WallKind,
    pub nudge: Rational,
    pub touch_point: BTreeMap<String, Rational>,
    pub cross_point: BTreeMap<String, Rational>,
    pub output_changes: BTreeMap<String, (Outcome<ScalarValue>, Outcome<ScalarValue>)>,
    pub activated_branches: BTreeSet<String>,
    pub deactivated_branches: BTreeSet<String>,
    pub to_cell: LocalCellReport,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct RawWall {
    /// Oriented so `coeffs . x_0 <= rhs` (or `==` with first coeff > 0).
    coeffs: BTreeMap<String, Rational>,
    op: HalfSpaceOp,
    rhs: Rational,
    source: WallSource,
}

#[derive(Debug, Clone)]
struct LocalVal {
    cell: CellVal<LocalFormula>,
    walls: Vec<RawWall>,
}

#[derive(Debug, Clone)]
struct LocalNum {
    cell: CellVal<MultiAffine>,
    walls: Vec<RawWall>,
}

#[derive(Debug, Clone)]
struct LocalCond {
    cell: CellVal<bool>,
    walls: Vec<RawWall>,
    touches_active_set: bool,
}

/// Canonical scale-invariant key `(coeffs / |first_coeff|, rhs / |first_coeff|)`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct CanonicalPlaneKey {
    coeffs: BTreeMap<String, Rational>,
    rhs: Rational,
}

fn canonicalize_plane(
    coeffs: &BTreeMap<String, Rational>,
    rhs: Rational,
) -> Result<CanonicalPlaneKey, CoreError> {
    let first = coeffs
        .values()
        .next()
        .copied()
        .ok_or_else(|| CoreError::Internal("empty half-space wall coefficients".to_string()))?;
    let scale = first.checked_abs()?;
    let mut norm_coeffs = BTreeMap::new();
    for (k, &v) in coeffs {
        norm_coeffs.insert(k.clone(), v.checked_div(scale)?);
    }
    let norm_rhs = rhs.checked_div(scale)?;
    Ok(CanonicalPlaneKey {
        coeffs: norm_coeffs,
        rhs: norm_rhs,
    })
}

/// Builds a canonical `RawWall` from `diff(p) <op> 0` where `diff = a . p + c_0`.
///
/// Returns `None` if `diff` is constant over all active axes (no geometric wall).
fn build_raw_wall(
    diff: &MultiAffine,
    op: CmpOp,
    source: WallSource,
) -> Result<Option<RawWall>, CoreError> {
    if diff.is_constant() {
        return Ok(None);
    }
    let raw_rhs = diff.constant.checked_neg()?;
    let (coeffs, hs_op, rhs) = match op {
        CmpOp::Le => (diff.coeffs.clone(), HalfSpaceOp::Le, raw_rhs),
        CmpOp::Lt => (diff.coeffs.clone(), HalfSpaceOp::Lt, raw_rhs),
        CmpOp::Ge => {
            let neg = diff.checked_neg()?;
            (neg.coeffs, HalfSpaceOp::Le, diff.constant)
        }
        CmpOp::Gt => {
            let neg = diff.checked_neg()?;
            (neg.coeffs, HalfSpaceOp::Lt, diff.constant)
        }
        CmpOp::Eq => {
            let first_neg = diff
                .coeffs
                .values()
                .next()
                .map(|c| c.is_negative())
                .unwrap_or(false);
            if first_neg {
                let neg = diff.checked_neg()?;
                (neg.coeffs, HalfSpaceOp::Eq, diff.constant)
            } else {
                (diff.coeffs.clone(), HalfSpaceOp::Eq, raw_rhs)
            }
        }
    };
    Ok(Some(RawWall {
        coeffs,
        op: hs_op,
        rhs,
        source,
    }))
}

fn cmp_op_str(op: CmpOp) -> &'static str {
    match op {
        CmpOp::Lt => "<",
        CmpOp::Le => "<=",
        CmpOp::Eq => "==",
        CmpOp::Ge => ">=",
        CmpOp::Gt => ">",
    }
}

fn scalar_cmp(lhs: Rational, op: CmpOp, rhs: Rational) -> bool {
    match op {
        CmpOp::Lt => lhs < rhs,
        CmpOp::Le => lhs <= rhs,
        CmpOp::Eq => lhs == rhs,
        CmpOp::Ge => lhs >= rhs,
        CmpOp::Gt => lhs > rhs,
    }
}

fn negate_cmp_op(op: CmpOp, diff_val: Rational) -> CmpOp {
    match op {
        CmpOp::Lt => CmpOp::Ge,
        CmpOp::Le => CmpOp::Gt,
        CmpOp::Gt => CmpOp::Le,
        CmpOp::Ge => CmpOp::Lt,
        CmpOp::Eq => {
            if diff_val < Rational::ZERO {
                CmpOp::Lt
            } else {
                CmpOp::Gt
            }
        }
    }
}

fn local_val_as_num(v: LocalVal) -> Result<LocalNum, CoreError> {
    let outcome = match v.cell.outcome {
        Outcome::Determined(LocalFormula::Num(aff)) => Outcome::Determined(aff),
        Outcome::Determined(other) => {
            return Err(CoreError::TypeMismatch(format!(
                "expected numeric formula, got {}",
                other
            )))
        }
        Outcome::Unresolved(m) => Outcome::Unresolved(m),
        Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
    };
    Ok(LocalNum {
        cell: CellVal::with_provenance(outcome, v.cell.branches, v.cell.citations),
        walls: v.walls,
    })
}

fn local_num_to_val(v: LocalNum) -> LocalVal {
    LocalVal {
        cell: CellVal::with_provenance(
            v.cell.outcome.map(LocalFormula::Num),
            v.cell.branches,
            v.cell.citations,
        ),
        walls: v.walls,
    }
}

fn raw_wall_linf_clearance(
    w: &RawWall,
    point: &BTreeMap<String, Rational>,
) -> Result<Rational, CoreError> {
    if w.op == HalfSpaceOp::Eq {
        return Ok(Rational::ZERO);
    }
    let mut lhs = Rational::ZERO;
    let mut l1 = Rational::ZERO;
    for (k, &c) in &w.coeffs {
        let x = point.get(k).copied().ok_or_else(|| {
            CoreError::Internal(format!("missing coordinate '{}' for wall clearance", k))
        })?;
        lhs = lhs.checked_add(c.checked_mul(x)?)?;
        l1 = l1.checked_add(c.checked_abs()?)?;
    }
    let slack = w.rhs.checked_sub(lhs)?;
    Ok(slack.checked_div(l1)?)
}

fn raw_walls_min_clearance(
    walls: &[RawWall],
    point: &BTreeMap<String, Rational>,
) -> Result<Option<Rational>, CoreError> {
    let mut best: Option<Rational> = None;
    for w in walls {
        let r = raw_wall_linf_clearance(w, point)?;
        best = Some(match best {
            None => r,
            Some(cur) => cur.min(r),
        });
    }
    Ok(best)
}

/// Drops exact duplicate walls in place, keeping each first occurrence and the order of the
/// walls that stay.
///
/// Nothing that reads a wall list can tell the difference. The emptiness check, the minimum
/// clearance and the canonical signature ignore repeats. The final merge keys walls by
/// canonical plane, keeps the tightest op and the set of sources, and takes its coefficients
/// and right-hand side from the first wall on a plane; an exact duplicate adds nothing to any
/// of these, and the first wall on every plane stays first.
fn dedup_raw_walls(walls: &mut Vec<RawWall>) {
    if walls.len() < 2 {
        return;
    }
    let keep: Vec<bool> = {
        let mut seen: BTreeSet<&RawWall> = BTreeSet::new();
        walls.iter().map(|w| seen.insert(w)).collect()
    };
    let mut keep = keep.into_iter();
    walls.retain(|_| keep.next().unwrap_or(true));
}

fn raw_walls_canonical_signature(
    walls: &[RawWall],
) -> Result<Vec<(CanonicalPlaneKey, HalfSpaceOp)>, CoreError> {
    let mut sig = Vec::with_capacity(walls.len());
    for w in walls {
        sig.push((canonicalize_plane(&w.coeffs, w.rhs)?, w.op));
    }
    sig.sort();
    sig.dedup();
    Ok(sig)
}

struct LocalCtx<'a> {
    graph: &'a FormulaGraph,
    circumstances: &'a BTreeMap<String, Option<String>>,
    set_circumstances: &'a BTreeMap<String, Option<BTreeSet<String>>>,
    active_set_axes: BTreeSet<&'a str>,
    fixed_params: &'a BTreeMap<String, Option<Rational>>,
    active_point: &'a BTreeMap<String, Rational>,
    node_values: BTreeMap<&'a str, LocalVal>,
    current_node: &'a str,
}

impl<'a> LocalCtx<'a> {
    fn eval_node(&mut self, node_id: &'a str) -> Result<LocalVal, CoreError> {
        if let Some(cached) = self.node_values.get(node_id) {
            return Ok(cached.clone());
        }
        let node = self
            .graph
            .node_def(node_id)
            .ok_or_else(|| CoreError::Internal(format!("unknown node '{}'", node_id)))?;
        let prev = self.current_node;
        self.current_node = node.id.as_str();
        let res = self.eval_expr(&node.expr);
        self.current_node = prev;
        let mut val = res?;
        if !node.citations.is_empty() {
            val.cell.citations.extend(node.citations.iter().cloned());
        }
        // Every read of a node gets a copy of its wall list, and an operator joins the lists
        // it keeps from its operands. Without this, a list grows with the number of paths
        // through the graph to a comparison, not with the number of distinct walls.
        dedup_raw_walls(&mut val.walls);
        self.node_values.insert(node.id.as_str(), val.clone());
        Ok(val)
    }

    fn settle(&mut self, args: &[Condition], settles: bool) -> Result<LocalCond, CoreError> {
        let mut evaluated: Vec<LocalCond> = Vec::new();
        let mut refusals: Vec<CoreError> = Vec::new();
        for c in args {
            match self.eval_cond(c) {
                Ok(v)
                    if prunes(&v.cell, settles) && v.walls.is_empty() && !v.touches_active_set =>
                {
                    return Ok(v)
                }
                Ok(v) => evaluated.push(v),
                Err(e) if is_refusal(&e) => refusals.push(e),
                Err(e) => return Err(e),
            }
        }

        // Any operand that settles with empty provenance (branches & citations) and does not
        // depend on an active set axis makes all other operands irrelevant inside its walls —
        // even if another operand would have raised a refusal such as NonAffineSweep. Choose the
        // settling operand with the largest minimum L-infinity clearance (tie-breaking canonically).
        type PrunerCandidate = (
            Option<Rational>,
            Vec<(CanonicalPlaneKey, HalfSpaceOp)>,
            LocalCond,
        );
        let mut best_pruner: Option<PrunerCandidate> = None;
        for v in &evaluated {
            if prunes(&v.cell, settles) && !v.touches_active_set {
                let min_r = raw_walls_min_clearance(&v.walls, self.active_point)?;
                let sig = raw_walls_canonical_signature(&v.walls)?;
                let replace = match &best_pruner {
                    None => true,
                    Some((cur_r, cur_sig, _)) => match (min_r, *cur_r) {
                        (None, None) => sig < *cur_sig,
                        (None, Some(_)) => true,
                        (Some(_), None) => false,
                        (Some(nr), Some(cr)) => match nr.cmp(&cr) {
                            Ordering::Greater => true,
                            Ordering::Less => false,
                            Ordering::Equal => sig < *cur_sig,
                        },
                    },
                };
                if replace {
                    best_pruner = Some((min_r, sig, v.clone()));
                }
            }
        }
        if let Some((_, _, winner)) = best_pruner {
            return Ok(winner);
        }

        if let Some(e) = first_refusal(refusals) {
            return Err(e);
        }

        // No pruning-settler held: fold outcomes/provenance identically to PointCtx::settle,
        // and keep all evaluated operands' walls so outcome and provenance remain invariant.
        let mut acc: Option<CellVal<bool>> = None;
        let mut walls: Vec<RawWall> = Vec::new();
        let mut touches_active_set = false;
        for v in evaluated {
            walls.extend(v.walls);
            touches_active_set |= v.touches_active_set;
            acc = Some(match acc.take() {
                None => v.cell,
                Some(held) => settle_owned(held, v.cell, settles),
            });
        }
        let cell =
            acc.ok_or_else(|| CoreError::Internal("a condition has no operand".to_string()))?;
        Ok(LocalCond {
            cell,
            walls,
            touches_active_set,
        })
    }

    fn eval_cond(&mut self, cond: &Condition) -> Result<LocalCond, CoreError> {
        match cond {
            Condition::Cmp { op, lhs, rhs } => {
                let mut l = local_val_as_num(self.eval_expr(lhs)?)?;
                let r = local_val_as_num(self.eval_expr(rhs)?)?;
                l.cell.branches.extend(r.cell.branches);
                l.cell.citations.extend(r.cell.citations);
                l.walls.extend(r.walls);
                let mut extra_wall: Option<RawWall> = None;
                let outcome = Outcome::combine(l.cell.outcome, r.cell.outcome, |a, b| {
                    let diff = a.checked_sub(&b)?;
                    let diff_val = diff.eval_at(self.active_point)?;
                    let truth = scalar_cmp(diff_val, *op, Rational::ZERO);
                    let eff_op = if truth {
                        *op
                    } else {
                        negate_cmp_op(*op, diff_val)
                    };
                    let detail = format!("cmp({}):{}", cmp_op_str(*op), truth);
                    extra_wall = build_raw_wall(
                        &diff,
                        eff_op,
                        WallSource {
                            node: self.current_node.to_string(),
                            kind: WallKind::Cmp,
                            detail,
                        },
                    )?;
                    Ok::<bool, CoreError>(truth)
                })?;
                if let Some(w) = extra_wall {
                    l.walls.push(w);
                }
                Ok(LocalCond {
                    cell: CellVal::with_provenance(outcome, l.cell.branches, l.cell.citations),
                    walls: l.walls,
                    touches_active_set: false,
                })
            }
            Condition::SymEq { expr, value } => {
                let v = self.eval_expr(expr)?;
                let outcome = match v.cell.outcome {
                    Outcome::Determined(LocalFormula::Sym(s)) => Outcome::Determined(s == *value),
                    Outcome::Determined(other) => {
                        return Err(CoreError::TypeMismatch(format!(
                            "expected sym value, got {}",
                            other
                        )))
                    }
                    Outcome::Unresolved(m) => Outcome::Unresolved(m),
                    Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
                };
                Ok(LocalCond {
                    cell: CellVal::with_provenance(outcome, v.cell.branches, v.cell.citations),
                    walls: v.walls,
                    touches_active_set: false,
                })
            }
            Condition::SymIn { expr, values } => {
                let v = self.eval_expr(expr)?;
                let outcome = match v.cell.outcome {
                    Outcome::Determined(LocalFormula::Sym(s)) => {
                        Outcome::Determined(values.iter().any(|x| x == &s))
                    }
                    Outcome::Determined(other) => {
                        return Err(CoreError::TypeMismatch(format!(
                            "expected sym value, got {}",
                            other
                        )))
                    }
                    Outcome::Unresolved(m) => Outcome::Unresolved(m),
                    Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
                };
                Ok(LocalCond {
                    cell: CellVal::with_provenance(outcome, v.cell.branches, v.cell.citations),
                    walls: v.walls,
                    touches_active_set: false,
                })
            }
            Condition::HasTag { expr, tag } => {
                let v = self.eval_expr(expr)?;
                let outcome = match v.cell.outcome {
                    Outcome::Determined(LocalFormula::Set(set)) => {
                        Outcome::Determined(set.contains(tag))
                    }
                    Outcome::Determined(other) => {
                        return Err(CoreError::TypeMismatch(format!(
                            "expected set value for has_tag, got {}",
                            other
                        )))
                    }
                    Outcome::Unresolved(m) => Outcome::Unresolved(m),
                    Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
                };
                Ok(LocalCond {
                    cell: CellVal::with_provenance(outcome, v.cell.branches, v.cell.citations),
                    walls: v.walls,
                    touches_active_set: false,
                })
            }
            Condition::CircumstanceEq { name, value } => match self.circumstances.get(name) {
                Some(Some(actual)) => Ok(LocalCond {
                    cell: CellVal::new(Outcome::Determined(actual == value)),
                    walls: Vec::new(),
                    touches_active_set: false,
                }),
                Some(None) => Ok(LocalCond {
                    cell: CellVal::new(Outcome::Unresolved(name.clone())),
                    walls: Vec::new(),
                    touches_active_set: false,
                }),
                None => Err(CoreError::InvalidInput(format!(
                    "missing circumstance '{}'",
                    name
                ))),
            },
            Condition::CircumstanceIn { name, values } => match self.circumstances.get(name) {
                Some(Some(actual)) => Ok(LocalCond {
                    cell: CellVal::new(Outcome::Determined(values.contains(actual))),
                    walls: Vec::new(),
                    touches_active_set: false,
                }),
                Some(None) => Ok(LocalCond {
                    cell: CellVal::new(Outcome::Unresolved(name.clone())),
                    walls: Vec::new(),
                    touches_active_set: false,
                }),
                None => Err(CoreError::InvalidInput(format!(
                    "missing circumstance '{}'",
                    name
                ))),
            },
            Condition::SetIntersects { name, values } => {
                let touches = self.active_set_axes.contains(name.as_str());
                match self.set_circumstances.get(name) {
                    Some(Some(actual)) => Ok(LocalCond {
                        cell: CellVal::new(Outcome::Determined(
                            values.iter().any(|v| actual.contains(v)),
                        )),
                        walls: Vec::new(),
                        touches_active_set: touches,
                    }),
                    Some(None) => Ok(LocalCond {
                        cell: CellVal::new(Outcome::Unresolved(name.clone())),
                        walls: Vec::new(),
                        touches_active_set: touches,
                    }),
                    None => Err(CoreError::InvalidInput(format!(
                        "missing set circumstance '{}'",
                        name
                    ))),
                }
            }
            Condition::SetContains { name, values } => {
                let touches = self.active_set_axes.contains(name.as_str());
                match self.set_circumstances.get(name) {
                    Some(Some(actual)) => Ok(LocalCond {
                        cell: CellVal::new(Outcome::Determined(
                            values.iter().all(|v| actual.contains(v)),
                        )),
                        walls: Vec::new(),
                        touches_active_set: touches,
                    }),
                    Some(None) => Ok(LocalCond {
                        cell: CellVal::new(Outcome::Unresolved(name.clone())),
                        walls: Vec::new(),
                        touches_active_set: touches,
                    }),
                    None => Err(CoreError::InvalidInput(format!(
                        "missing set circumstance '{}'",
                        name
                    ))),
                }
            }
            Condition::SetSubset { name, values } => {
                let touches = self.active_set_axes.contains(name.as_str());
                match self.set_circumstances.get(name) {
                    Some(Some(actual)) => Ok(LocalCond {
                        cell: CellVal::new(Outcome::Determined(
                            actual.iter().all(|v| values.contains(v)),
                        )),
                        walls: Vec::new(),
                        touches_active_set: touches,
                    }),
                    Some(None) => Ok(LocalCond {
                        cell: CellVal::new(Outcome::Unresolved(name.clone())),
                        walls: Vec::new(),
                        touches_active_set: touches,
                    }),
                    None => Err(CoreError::InvalidInput(format!(
                        "missing set circumstance '{}'",
                        name
                    ))),
                }
            }
            Condition::ParamMissing(name) => {
                let missing = !self.active_point.contains_key(name)
                    && self.fixed_params.get(name).copied().flatten().is_none();
                Ok(LocalCond {
                    cell: CellVal::new(Outcome::Determined(missing)),
                    walls: Vec::new(),
                    touches_active_set: false,
                })
            }
            Condition::And(args) => self.settle(args, false),
            Condition::Or(args) => self.settle(args, true),
            Condition::Not(inner) => {
                let mut v = self.eval_cond(inner)?;
                v.cell.outcome = v.cell.outcome.map(|b| !b);
                Ok(v)
            }
        }
    }

    fn eval_first_match(
        &mut self,
        label: Option<&str>,
        cases: &[MatchCase],
        default_expr: &Expr,
    ) -> Result<LocalVal, CoreError> {
        let mut branches = BTreeSet::new();
        let mut citations = BTreeSet::new();
        let mut walls = Vec::new();
        for case in cases {
            let cond = self.eval_cond(&case.cond)?;
            branches.extend(cond.cell.branches);
            citations.extend(cond.cell.citations);
            walls.extend(cond.walls);
            match cond.cell.outcome {
                Outcome::Determined(true) => {
                    let mut chosen = self.eval_expr(&case.then_expr)?;
                    branches.extend(chosen.cell.branches);
                    citations.extend(chosen.cell.citations);
                    walls.extend(chosen.walls);
                    let tag = match label {
                        Some(lbl) => format!("{}:{}", lbl, case.name),
                        None => case.name.clone(),
                    };
                    branches.insert(tag);
                    chosen.cell.branches = branches;
                    chosen.cell.citations = citations;
                    chosen.walls = walls;
                    return Ok(chosen);
                }
                Outcome::Determined(false) => {}
                Outcome::Unresolved(m) => {
                    return Ok(LocalVal {
                        cell: CellVal::with_provenance(Outcome::Unresolved(m), branches, citations),
                        walls,
                    });
                }
                Outcome::OutsideScope(b) => {
                    return Ok(LocalVal {
                        cell: CellVal::with_provenance(
                            Outcome::OutsideScope(b),
                            branches,
                            citations,
                        ),
                        walls,
                    });
                }
            }
        }
        let mut def = self.eval_expr(default_expr)?;
        branches.extend(def.cell.branches);
        citations.extend(def.cell.citations);
        walls.extend(def.walls);
        if let Some(lbl) = label {
            branches.insert(format!("{}:default", lbl));
        }
        def.cell.branches = branches;
        def.cell.citations = citations;
        def.walls = walls;
        Ok(def)
    }

    fn eval_expr(&mut self, expr: &Expr) -> Result<LocalVal, CoreError> {
        match expr {
            Expr::Const(r) => Ok(LocalVal {
                cell: CellVal::new(Outcome::Determined(LocalFormula::Num(
                    MultiAffine::constant(*r),
                ))),
                walls: Vec::new(),
            }),
            Expr::Sym(s) => Ok(LocalVal {
                cell: CellVal::new(Outcome::Determined(LocalFormula::Sym(s.clone()))),
                walls: Vec::new(),
            }),
            Expr::Tags(set) => Ok(LocalVal {
                cell: CellVal::new(Outcome::Determined(LocalFormula::Set(set.clone()))),
                walls: Vec::new(),
            }),
            Expr::Param(name) => {
                if self.active_point.contains_key(name) {
                    Ok(LocalVal {
                        cell: CellVal::new(Outcome::Determined(LocalFormula::Num(
                            MultiAffine::var(name.clone()),
                        ))),
                        walls: Vec::new(),
                    })
                } else {
                    match self.fixed_params.get(name).copied().flatten() {
                        Some(v) => Ok(LocalVal {
                            cell: CellVal::new(Outcome::Determined(LocalFormula::Num(
                                MultiAffine::constant(v),
                            ))),
                            walls: Vec::new(),
                        }),
                        None => Ok(LocalVal {
                            cell: CellVal::new(Outcome::Unresolved(name.clone())),
                            walls: Vec::new(),
                        }),
                    }
                }
            }
            Expr::Ref(node_id) => {
                // Find the &str referencing the graph's own node ID lifetime.
                let canonical_id = self
                    .graph
                    .node_def(node_id)
                    .map(|n| n.id.as_str())
                    .ok_or_else(|| CoreError::Internal(format!("unknown node '{}'", node_id)))?;
                self.eval_node(canonical_id)
            }
            Expr::Add(a, b) => {
                let mut l = local_val_as_num(self.eval_expr(a)?)?;
                let r = local_val_as_num(self.eval_expr(b)?)?;
                l.cell.branches.extend(r.cell.branches);
                l.cell.citations.extend(r.cell.citations);
                l.walls.extend(r.walls);
                let outcome =
                    Outcome::combine(l.cell.outcome, r.cell.outcome, |x, y| x.checked_add(&y))?;
                Ok(local_num_to_val(LocalNum {
                    cell: CellVal::with_provenance(outcome, l.cell.branches, l.cell.citations),
                    walls: l.walls,
                }))
            }
            Expr::Sub(a, b) => {
                let mut l = local_val_as_num(self.eval_expr(a)?)?;
                let r = local_val_as_num(self.eval_expr(b)?)?;
                l.cell.branches.extend(r.cell.branches);
                l.cell.citations.extend(r.cell.citations);
                l.walls.extend(r.walls);
                let outcome =
                    Outcome::combine(l.cell.outcome, r.cell.outcome, |x, y| x.checked_sub(&y))?;
                Ok(local_num_to_val(LocalNum {
                    cell: CellVal::with_provenance(outcome, l.cell.branches, l.cell.citations),
                    walls: l.walls,
                }))
            }
            Expr::Scale { factor, expr } => {
                let inner = local_val_as_num(self.eval_expr(expr)?)?;
                let outcome = inner.cell.outcome.try_map(|a| a.checked_scale(*factor))?;
                Ok(local_num_to_val(LocalNum {
                    cell: CellVal::with_provenance(
                        outcome,
                        inner.cell.branches,
                        inner.cell.citations,
                    ),
                    walls: inner.walls,
                }))
            }
            Expr::Mul(a, b) => {
                let mut l = local_val_as_num(self.eval_expr(a)?)?;
                let r = local_val_as_num(self.eval_expr(b)?)?;
                l.cell.branches.extend(r.cell.branches);
                l.cell.citations.extend(r.cell.citations);
                l.walls.extend(r.walls);
                let outcome = Outcome::combine(l.cell.outcome, r.cell.outcome, |x, y| {
                    x.checked_mul_affine(&y)
                })?;
                Ok(local_num_to_val(LocalNum {
                    cell: CellVal::with_provenance(outcome, l.cell.branches, l.cell.citations),
                    walls: l.walls,
                }))
            }
            Expr::Min(args) => self.eval_minmax(args, true),
            Expr::Max(args) => self.eval_minmax(args, false),
            Expr::Clamp { expr, min, max } => {
                let mut inner = local_val_as_num(self.eval_expr(expr)?)?;
                let mut extra_walls = Vec::new();
                let outcome = inner.cell.outcome.try_map(|aff| {
                    let v = aff.eval_at(self.active_point)?;
                    if v < *min {
                        let diff = aff.checked_sub(&MultiAffine::constant(*min))?;
                        if let Some(w) = build_raw_wall(
                            &diff,
                            CmpOp::Le,
                            WallSource {
                                node: self.current_node.to_string(),
                                kind: WallKind::Clamp,
                                detail: format!("clamp:below_min({})", min.to_exact_string()),
                            },
                        )? {
                            extra_walls.push(w);
                        }
                        Ok::<MultiAffine, CoreError>(MultiAffine::constant(*min))
                    } else if v > *max {
                        let diff = aff.checked_sub(&MultiAffine::constant(*max))?;
                        if let Some(w) = build_raw_wall(
                            &diff,
                            CmpOp::Ge,
                            WallSource {
                                node: self.current_node.to_string(),
                                kind: WallKind::Clamp,
                                detail: format!("clamp:above_max({})", max.to_exact_string()),
                            },
                        )? {
                            extra_walls.push(w);
                        }
                        Ok(MultiAffine::constant(*max))
                    } else {
                        let diff_lo = aff.checked_sub(&MultiAffine::constant(*min))?;
                        if let Some(w) = build_raw_wall(
                            &diff_lo,
                            CmpOp::Ge,
                            WallSource {
                                node: self.current_node.to_string(),
                                kind: WallKind::Clamp,
                                detail: format!("clamp:min({})", min.to_exact_string()),
                            },
                        )? {
                            extra_walls.push(w);
                        }
                        let diff_hi = aff.checked_sub(&MultiAffine::constant(*max))?;
                        if let Some(w) = build_raw_wall(
                            &diff_hi,
                            CmpOp::Le,
                            WallSource {
                                node: self.current_node.to_string(),
                                kind: WallKind::Clamp,
                                detail: format!("clamp:max({})", max.to_exact_string()),
                            },
                        )? {
                            extra_walls.push(w);
                        }
                        Ok(aff)
                    }
                })?;
                inner.walls.extend(extra_walls);
                Ok(local_num_to_val(LocalNum {
                    cell: CellVal::with_provenance(
                        outcome,
                        inner.cell.branches,
                        inner.cell.citations,
                    ),
                    walls: inner.walls,
                }))
            }
            Expr::TagIf { label, cond, tag } => {
                let mut c = self.eval_cond(cond)?;
                let outcome = match c.cell.outcome {
                    Outcome::Determined(true) => {
                        if let Some(lbl) = label {
                            c.cell.branches.insert(format!("{}:on", lbl));
                        }
                        let mut set = BTreeSet::new();
                        set.insert(tag.clone());
                        Outcome::Determined(LocalFormula::Set(set))
                    }
                    Outcome::Determined(false) => {
                        if let Some(lbl) = label {
                            c.cell.branches.insert(format!("{}:off", lbl));
                        }
                        Outcome::Determined(LocalFormula::Set(BTreeSet::new()))
                    }
                    Outcome::Unresolved(m) => Outcome::Unresolved(m),
                    Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
                };
                Ok(LocalVal {
                    cell: CellVal::with_provenance(outcome, c.cell.branches, c.cell.citations),
                    walls: c.walls,
                })
            }
            Expr::SetUnion(args) => {
                let mut acc = self.eval_expr(&args[0])?;
                for e in &args[1..] {
                    let rhs = self.eval_expr(e)?;
                    acc.cell.branches.extend(rhs.cell.branches);
                    acc.cell.citations.extend(rhs.cell.citations);
                    acc.walls.extend(rhs.walls);
                    acc.cell.outcome =
                        Outcome::combine(acc.cell.outcome, rhs.cell.outcome, |x, y| {
                            match (x, y) {
                                (LocalFormula::Set(mut sa), LocalFormula::Set(sb)) => {
                                    sa.extend(sb);
                                    Ok(LocalFormula::Set(sa))
                                }
                                (lx, ly) => Err(CoreError::TypeMismatch(format!(
                                    "set_union expects set operands, got {} and {}",
                                    lx, ly
                                ))),
                            }
                        })?;
                }
                Ok(acc)
            }
            Expr::SetDiff(a, b) => {
                let mut l = self.eval_expr(a)?;
                let r = self.eval_expr(b)?;
                l.cell.branches.extend(r.cell.branches);
                l.cell.citations.extend(r.cell.citations);
                l.walls.extend(r.walls);
                let outcome =
                    Outcome::combine(l.cell.outcome, r.cell.outcome, |x, y| match (x, y) {
                        (LocalFormula::Set(sa), LocalFormula::Set(sb)) => {
                            Ok(LocalFormula::Set(sa.difference(&sb).cloned().collect()))
                        }
                        (lx, ly) => Err(CoreError::TypeMismatch(format!(
                            "set_diff expects set operands, got {} and {}",
                            lx, ly
                        ))),
                    })?;
                Ok(LocalVal {
                    cell: CellVal::with_provenance(outcome, l.cell.branches, l.cell.citations),
                    walls: l.walls,
                })
            }
            Expr::When {
                label,
                cond,
                then_expr,
                else_expr,
            } => {
                let mut c = self.eval_cond(cond)?;
                match c.cell.outcome {
                    Outcome::Determined(true) => {
                        let mut t = self.eval_expr(then_expr)?;
                        c.cell.branches.extend(t.cell.branches);
                        c.cell.citations.extend(t.cell.citations);
                        c.walls.extend(t.walls);
                        if let Some(lbl) = label {
                            c.cell.branches.insert(format!("{}:then", lbl));
                        }
                        t.cell.branches = c.cell.branches;
                        t.cell.citations = c.cell.citations;
                        t.walls = c.walls;
                        Ok(t)
                    }
                    Outcome::Determined(false) => {
                        let mut e = self.eval_expr(else_expr)?;
                        c.cell.branches.extend(e.cell.branches);
                        c.cell.citations.extend(e.cell.citations);
                        c.walls.extend(e.walls);
                        if let Some(lbl) = label {
                            c.cell.branches.insert(format!("{}:else", lbl));
                        }
                        e.cell.branches = c.cell.branches;
                        e.cell.citations = c.cell.citations;
                        e.walls = c.walls;
                        Ok(e)
                    }
                    Outcome::Unresolved(m) => Ok(LocalVal {
                        cell: CellVal::with_provenance(
                            Outcome::Unresolved(m),
                            c.cell.branches,
                            c.cell.citations,
                        ),
                        walls: c.walls,
                    }),
                    Outcome::OutsideScope(b) => Ok(LocalVal {
                        cell: CellVal::with_provenance(
                            Outcome::OutsideScope(b),
                            c.cell.branches,
                            c.cell.citations,
                        ),
                        walls: c.walls,
                    }),
                }
            }
            Expr::FirstMatch {
                label,
                cases,
                default_expr,
            } => self.eval_first_match(label.as_deref(), cases, default_expr),
            Expr::Brackets {
                label,
                input,
                tiers,
            } => {
                let mut inp = local_val_as_num(self.eval_expr(input)?)?;
                let mut extra_walls = Vec::new();
                let outcome = match inp.cell.outcome {
                    Outcome::Determined(f_in) => {
                        let u_val = f_in.eval_at(self.active_point)?;
                        if u_val <= Rational::ZERO {
                            if let Some(lbl) = label {
                                inp.cell.branches.insert(format!("{}:zero", lbl));
                            }
                            if let Some(w) = build_raw_wall(
                                &f_in,
                                CmpOp::Le,
                                WallSource {
                                    node: self.current_node.to_string(),
                                    kind: WallKind::Brackets,
                                    detail: format!(
                                        "{}:zero",
                                        label.as_deref().unwrap_or("brackets")
                                    ),
                                },
                            )? {
                                extra_walls.push(w);
                            }
                            Outcome::Determined(LocalFormula::Num(MultiAffine::constant(
                                Rational::ZERO,
                            )))
                        } else {
                            let mut prev_cap = Rational::ZERO;
                            let mut accum_tax = Rational::ZERO;
                            let mut matched: Option<MultiAffine> = None;
                            for (idx, t) in tiers.iter().enumerate() {
                                let in_tier = match t.up_to {
                                    Some(cap) => u_val > prev_cap && u_val <= cap,
                                    None => u_val > prev_cap,
                                };
                                if in_tier {
                                    let tname = t
                                        .label
                                        .clone()
                                        .unwrap_or_else(|| format!("tier_{}", idx + 1));
                                    if let Some(lbl) = label {
                                        inp.cell.branches.insert(format!("{}:{}", lbl, tname));
                                    }
                                    let detail_prefix = format!(
                                        "{}:{}",
                                        label.as_deref().unwrap_or("brackets"),
                                        tname
                                    );
                                    let diff_lo =
                                        f_in.checked_sub(&MultiAffine::constant(prev_cap))?;
                                    if let Some(w) = build_raw_wall(
                                        &diff_lo,
                                        CmpOp::Gt,
                                        WallSource {
                                            node: self.current_node.to_string(),
                                            kind: WallKind::Brackets,
                                            detail: format!("{}:lower", detail_prefix),
                                        },
                                    )? {
                                        extra_walls.push(w);
                                    }
                                    if let Some(cap) = t.up_to {
                                        let diff_hi =
                                            f_in.checked_sub(&MultiAffine::constant(cap))?;
                                        if let Some(w) = build_raw_wall(
                                            &diff_hi,
                                            CmpOp::Le,
                                            WallSource {
                                                node: self.current_node.to_string(),
                                                kind: WallKind::Brackets,
                                                detail: format!("{}:upper", detail_prefix),
                                            },
                                        )? {
                                            extra_walls.push(w);
                                        }
                                    }
                                    let excess =
                                        f_in.checked_sub(&MultiAffine::constant(prev_cap))?;
                                    let marg = excess.checked_scale(t.rate)?;
                                    let tax =
                                        marg.checked_add(&MultiAffine::constant(accum_tax))?;
                                    matched = Some(tax);
                                    break;
                                }
                                if let Some(cap) = t.up_to {
                                    let width = cap.checked_sub(prev_cap)?;
                                    accum_tax =
                                        accum_tax.checked_add(width.checked_mul(t.rate)?)?;
                                    prev_cap = cap;
                                }
                            }
                            let res = match matched {
                                Some(aff) => aff,
                                None => {
                                    if let Some(lbl) = label {
                                        inp.cell.branches.insert(format!("{}:capped", lbl));
                                    }
                                    let diff_cap =
                                        f_in.checked_sub(&MultiAffine::constant(prev_cap))?;
                                    if let Some(w) = build_raw_wall(
                                        &diff_cap,
                                        CmpOp::Gt,
                                        WallSource {
                                            node: self.current_node.to_string(),
                                            kind: WallKind::Brackets,
                                            detail: format!(
                                                "{}:capped",
                                                label.as_deref().unwrap_or("brackets")
                                            ),
                                        },
                                    )? {
                                        extra_walls.push(w);
                                    }
                                    MultiAffine::constant(accum_tax)
                                }
                            };
                            Outcome::Determined(LocalFormula::Num(res))
                        }
                    }
                    Outcome::Unresolved(m) => Outcome::Unresolved(m),
                    Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
                };
                inp.walls.extend(extra_walls);
                Ok(LocalVal {
                    cell: CellVal::with_provenance(outcome, inp.cell.branches, inp.cell.citations),
                    walls: inp.walls,
                })
            }
            Expr::LinearPhaseout {
                label,
                base,
                metric,
                start,
                end,
            } => {
                let mut b = local_val_as_num(self.eval_expr(base)?)?;
                let m = local_val_as_num(self.eval_expr(metric)?)?;
                b.cell.branches.extend(m.cell.branches);
                b.cell.citations.extend(m.cell.citations);
                b.walls.extend(m.walls);
                let width = end.checked_sub(*start)?;
                let mut extra_walls = Vec::new();
                let lbl_prefix = label.as_deref().unwrap_or("linear_phaseout");
                let outcome = match (b.cell.outcome, m.cell.outcome) {
                    (Outcome::Determined(fb), Outcome::Determined(fm)) => {
                        let mval = fm.eval_at(self.active_point)?;
                        if mval <= *start {
                            if let Some(lbl) = label {
                                b.cell.branches.insert(format!("{}:full", lbl));
                            }
                            let diff = fm.checked_sub(&MultiAffine::constant(*start))?;
                            if let Some(w) = build_raw_wall(
                                &diff,
                                CmpOp::Le,
                                WallSource {
                                    node: self.current_node.to_string(),
                                    kind: WallKind::LinearPhaseout,
                                    detail: format!("{}:full", lbl_prefix),
                                },
                            )? {
                                extra_walls.push(w);
                            }
                            Outcome::Determined(LocalFormula::Num(fb))
                        } else if mval >= *end {
                            if let Some(lbl) = label {
                                b.cell.branches.insert(format!("{}:exhausted", lbl));
                            }
                            let diff = fm.checked_sub(&MultiAffine::constant(*end))?;
                            if let Some(w) = build_raw_wall(
                                &diff,
                                CmpOp::Ge,
                                WallSource {
                                    node: self.current_node.to_string(),
                                    kind: WallKind::LinearPhaseout,
                                    detail: format!("{}:exhausted", lbl_prefix),
                                },
                            )? {
                                extra_walls.push(w);
                            }
                            Outcome::Determined(LocalFormula::Num(MultiAffine::constant(
                                Rational::ZERO,
                            )))
                        } else {
                            if let Some(lbl) = label {
                                b.cell.branches.insert(format!("{}:phaseout", lbl));
                            }
                            let diff_lo = fm.checked_sub(&MultiAffine::constant(*start))?;
                            if let Some(w) = build_raw_wall(
                                &diff_lo,
                                CmpOp::Gt,
                                WallSource {
                                    node: self.current_node.to_string(),
                                    kind: WallKind::LinearPhaseout,
                                    detail: format!("{}:phaseout_start", lbl_prefix),
                                },
                            )? {
                                extra_walls.push(w);
                            }
                            let diff_hi = fm.checked_sub(&MultiAffine::constant(*end))?;
                            if let Some(w) = build_raw_wall(
                                &diff_hi,
                                CmpOp::Lt,
                                WallSource {
                                    node: self.current_node.to_string(),
                                    kind: WallKind::LinearPhaseout,
                                    detail: format!("{}:phaseout_end", lbl_prefix),
                                },
                            )? {
                                extra_walls.push(w);
                            }
                            let rem = MultiAffine::constant(*end).checked_sub(&fm)?;
                            let frac = rem.checked_scale(Rational::ONE.checked_div(width)?)?;
                            let prod = fb.checked_mul_affine(&frac)?;
                            Outcome::Determined(LocalFormula::Num(prod))
                        }
                    }
                    (oa, ob) => Outcome::combine(oa, ob, |x, _| {
                        Ok::<LocalFormula, CoreError>(LocalFormula::Num(x))
                    })?,
                };
                b.walls.extend(extra_walls);
                Ok(LocalVal {
                    cell: CellVal::with_provenance(outcome, b.cell.branches, b.cell.citations),
                    walls: b.walls,
                })
            }
            Expr::Unresolved(m) => Ok(LocalVal {
                cell: CellVal::new(Outcome::Unresolved(m.clone())),
                walls: Vec::new(),
            }),
            Expr::OutsideScope(b) => Ok(LocalVal {
                cell: CellVal::new(Outcome::OutsideScope(b.clone())),
                walls: Vec::new(),
            }),
        }
    }

    fn eval_minmax(&mut self, args: &[Expr], is_min: bool) -> Result<LocalVal, CoreError> {
        let mut acc = local_val_as_num(self.eval_expr(&args[0])?)?;
        let kind = if is_min { WallKind::Min } else { WallKind::Max };
        for (idx, e) in args[1..].iter().enumerate() {
            let rhs = local_val_as_num(self.eval_expr(e)?)?;
            acc.cell.branches.extend(rhs.cell.branches);
            acc.cell.citations.extend(rhs.cell.citations);
            acc.walls.extend(rhs.walls);
            let mut extra_wall: Option<RawWall> = None;
            acc.cell.outcome = Outcome::combine(acc.cell.outcome, rhs.cell.outcome, |x, y| {
                let vx = x.eval_at(self.active_point)?;
                let vy = y.eval_at(self.active_point)?;
                let pick_x = if is_min { vx <= vy } else { vx >= vy };
                let (winner, loser) = if pick_x { (x, y) } else { (y, x) };
                let diff = winner.checked_sub(&loser)?;
                let op = if is_min { CmpOp::Le } else { CmpOp::Ge };
                extra_wall = build_raw_wall(
                    &diff,
                    op,
                    WallSource {
                        node: self.current_node.to_string(),
                        kind,
                        detail: format!("{}:arg_{}", kind.as_str(), idx + 1),
                    },
                )?;
                Ok::<MultiAffine, CoreError>(winner)
            })?;
            if let Some(w) = extra_wall {
                acc.walls.push(w);
            }
        }
        Ok(local_num_to_val(acc))
    }
}

/// Resolves active axes and validates concrete coordinate values + declared bounds.
#[allow(clippy::type_complexity)]
fn resolve_active_axes(
    graph: &FormulaGraph,
    state: &StateInput,
    config: &LocalCellConfig,
) -> Result<
    (
        Vec<String>,
        Vec<String>,
        BTreeMap<String, Rational>,
        BTreeMap<String, Option<Rational>>,
        crate::engine::ResolvedInputs,
    ),
    CoreError,
> {
    let resolved = state.resolve_inputs(graph, &[])?;
    let mut active_axes = Vec::new();
    let mut active_set_axes = Vec::new();
    if config.active_axes.is_empty() {
        for p in &graph.params {
            if let Some(Some(_)) = resolved.params.get(&p.name) {
                active_axes.push(p.name.clone());
            }
        }
        for c in &graph.circumstances {
            if c.is_set()
                && resolved
                    .set_circumstances
                    .get(&c.name)
                    .is_some_and(|v| v.is_some())
            {
                active_set_axes.push(c.name.clone());
            }
        }
        if active_axes.is_empty() && active_set_axes.is_empty() {
            return Err(CoreError::InvalidInput(format!(
                "graph '{}' has no concrete numeric parameters or set-valued circumstances at this state",
                graph.id
            )));
        }
    } else {
        let mut seen = BTreeSet::new();
        for axis in &config.active_axes {
            if !seen.insert(axis.as_str()) {
                return Err(CoreError::InvalidInput(format!(
                    "duplicate active axis '{}'",
                    axis
                )));
            }
            if graph.param_def(axis).is_some() {
                if resolved.params.get(axis).copied().flatten().is_none() {
                    return Err(CoreError::InvalidInput(format!(
                        "active axis '{}' is missing at the evaluation point",
                        axis
                    )));
                }
                active_axes.push(axis.clone());
            } else if let Some(cdef) = graph.circumstance_def(axis) {
                if !cdef.is_set() {
                    return Err(CoreError::InvalidInput(format!(
                        "circumstance '{}' is scalar-valued; local-cell active axes accept numeric params or kind 'set' circumstances",
                        axis
                    )));
                }
                if resolved
                    .set_circumstances
                    .get(axis)
                    .and_then(|v| v.as_ref())
                    .is_none()
                {
                    return Err(CoreError::InvalidInput(format!(
                        "active set axis '{}' is missing at the evaluation point",
                        axis
                    )));
                }
                active_set_axes.push(axis.clone());
            } else {
                return Err(CoreError::InvalidInput(format!(
                    "unknown parameter or set circumstance '{}' in active axes for graph '{}'",
                    axis, graph.id
                )));
            }
        }
    }
    active_axes.sort();
    active_set_axes.sort();

    let mut point = BTreeMap::new();
    let mut fixed_params = BTreeMap::new();
    let active_set: BTreeSet<&str> = active_axes.iter().map(String::as_str).collect();
    for (k, &v) in &resolved.params {
        if active_set.contains(k.as_str()) {
            let val = v.ok_or_else(|| {
                CoreError::InvalidInput(format!("active axis '{}' has no numeric value", k))
            })?;
            if config.include_param_bounds {
                if let Some(pdef) = graph.param_def(k) {
                    if let Some(lo) = pdef.min {
                        if val < lo {
                            return Err(CoreError::InvalidRange(format!(
                                "param '{}' value {} lies below declared min {} (pass --no-param-bounds to inspect unconstrained space)",
                                k, val, lo
                            )));
                        }
                    }
                    if let Some(hi) = pdef.max {
                        if val > hi {
                            return Err(CoreError::InvalidRange(format!(
                                "param '{}' value {} lies above declared max {} (pass --no-param-bounds to inspect unconstrained space)",
                                k, val, hi
                            )));
                        }
                    }
                }
            }
            point.insert(k.clone(), val);
        } else {
            fixed_params.insert(k.clone(), v);
        }
    }

    Ok((active_axes, active_set_axes, point, fixed_params, resolved))
}

/// Extracts the exact multi-dimensional local cell `P(x_0)`, its inscribed L-infinity solid
/// core, exact 1D per-axis reaches, and canonical `cell_id` around `state`.
pub fn extract_local_cell(
    graph: &FormulaGraph,
    state: &StateInput,
    config: &LocalCellConfig,
    requested_outputs: &[String],
) -> Result<LocalCellReport, CoreError> {
    extract_local_cell_inner(graph, state, config, requested_outputs, false)
}

/// Compact variant of `extract_local_cell` for high-dimensional wire consumers: skips O(d^2)
/// dense per-wall `touch_point`, `axis_clearances`, and `axis_reaches` allocations while
/// preserving exact walls, `SolidCore`, output formulas, and canonical `cell_id`.
pub fn extract_local_cell_compact(
    graph: &FormulaGraph,
    state: &StateInput,
    config: &LocalCellConfig,
    requested_outputs: &[String],
) -> Result<LocalCellReport, CoreError> {
    extract_local_cell_inner(graph, state, config, requested_outputs, true)
}

fn extract_local_cell_inner(
    graph: &FormulaGraph,
    state: &StateInput,
    config: &LocalCellConfig,
    requested_outputs: &[String],
    compact: bool,
) -> Result<LocalCellReport, CoreError> {
    let output_ids = select_outputs(graph, requested_outputs)?;
    let (active_axes, active_set_axes, point, fixed_params, resolved) =
        resolve_active_axes(graph, state, config)?;

    let mut ctx = LocalCtx {
        graph,
        circumstances: &resolved.circumstances,
        set_circumstances: &resolved.set_circumstances,
        active_set_axes: active_set_axes.iter().map(String::as_str).collect(),
        fixed_params: &fixed_params,
        active_point: &point,
        node_values: BTreeMap::new(),
        current_node: "",
    };

    let mut outputs = BTreeMap::new();
    let mut active_branches = BTreeSet::new();
    let mut citations = BTreeSet::new();
    let mut raw_walls: Vec<RawWall> = Vec::new();

    for oid in &output_ids {
        let canonical_id = graph
            .node_def(oid)
            .map(|n| n.id.as_str())
            .ok_or_else(|| CoreError::Internal(format!("unknown output node '{}'", oid)))?;
        let val = ctx.eval_node(canonical_id)?;
        active_branches.extend(val.cell.branches);
        citations.extend(val.cell.citations);
        raw_walls.extend(val.walls);
        let scalar = val.cell.outcome.clone().try_map(|f| f.eval_at(&point))?;
        outputs.insert(
            oid.clone(),
            LocalOutput {
                value: scalar,
                formula: val.cell.outcome,
            },
        );
    }

    if config.include_param_bounds {
        for axis in &active_axes {
            if let Some(pdef) = graph.param_def(axis) {
                if let Some(lo) = pdef.min {
                    let aff =
                        MultiAffine::var(axis.clone()).checked_sub(&MultiAffine::constant(lo))?;
                    if let Some(w) = build_raw_wall(
                        &aff,
                        CmpOp::Ge,
                        WallSource {
                            node: "<param_bound>".to_string(),
                            kind: WallKind::ParamBound,
                            detail: format!("{}:min({})", axis, lo.to_exact_string()),
                        },
                    )? {
                        raw_walls.push(w);
                    }
                }
                if let Some(hi) = pdef.max {
                    let aff =
                        MultiAffine::var(axis.clone()).checked_sub(&MultiAffine::constant(hi))?;
                    if let Some(w) = build_raw_wall(
                        &aff,
                        CmpOp::Le,
                        WallSource {
                            node: "<param_bound>".to_string(),
                            kind: WallKind::ParamBound,
                            detail: format!("{}:max({})", axis, hi.to_exact_string()),
                        },
                    )? {
                        raw_walls.push(w);
                    }
                }
            }
        }
    }

    // Deduplicate walls by canonical scale-invariant hyperplane key; merge duplicate walls
    // keeping the tightest HalfSpaceOp (Eq < Lt < Le) and the sorted union of sources.
    #[allow(clippy::type_complexity)]
    let mut merged: BTreeMap<
        CanonicalPlaneKey,
        (
            BTreeMap<String, Rational>,
            HalfSpaceOp,
            Rational,
            BTreeSet<WallSource>,
        ),
    > = BTreeMap::new();
    for rw in raw_walls {
        let key = canonicalize_plane(&rw.coeffs, rw.rhs)?;
        merged
            .entry(key)
            .and_modify(|(_, existing_op, _, sources)| {
                if rw.op < *existing_op {
                    *existing_op = rw.op;
                }
                sources.insert(rw.source.clone());
            })
            .or_insert_with(|| {
                let mut s = BTreeSet::new();
                s.insert(rw.source);
                (rw.coeffs, rw.op, rw.rhs, s)
            });
    }

    let mut canonical_wall_records: Vec<(CanonicalPlaneKey, HalfSpaceOp)> =
        Vec::with_capacity(merged.len());
    let mut walls = Vec::with_capacity(merged.len());
    for (idx, (key, (coeffs, op, rhs, source_set))) in merged.into_iter().enumerate() {
        canonical_wall_records.push((key, op));
        let mut lhs_at_x0 = Rational::ZERO;
        let mut l1_norm = Rational::ZERO;
        for (axis, &c) in &coeffs {
            let x = point[axis];
            lhs_at_x0 = lhs_at_x0.checked_add(c.checked_mul(x)?)?;
            l1_norm = l1_norm.checked_add(c.checked_abs()?)?;
        }
        let slack = if op == HalfSpaceOp::Eq {
            Rational::ZERO
        } else {
            let s = rhs.checked_sub(lhs_at_x0)?;
            if s.is_negative() {
                return Err(CoreError::Internal(format!(
                    "wall {} violated at evaluation point (slack={})",
                    idx, s
                )));
            }
            s
        };
        let linf_clearance = if op == HalfSpaceOp::Eq {
            Rational::ZERO
        } else {
            slack.checked_div(l1_norm)?
        };

        let touch_point = if compact {
            BTreeMap::new()
        } else {
            let mut tp = point.clone();
            for (axis, &c) in &coeffs {
                let delta = if c.is_positive() {
                    linf_clearance
                } else if c.is_negative() {
                    linf_clearance.checked_neg()?
                } else {
                    Rational::ZERO
                };
                let next = point[axis].checked_add(delta)?;
                tp.insert(axis.clone(), next);
            }
            tp
        };

        let mut axis_clearances = BTreeMap::new();
        if !compact {
            for (axis, &c) in &coeffs {
                if op == HalfSpaceOp::Eq {
                    axis_clearances.insert(
                        axis.clone(),
                        AxisWallClearance {
                            direction: 0,
                            distance: Rational::ZERO,
                            hit_value: point[axis],
                        },
                    );
                } else if c.is_positive() {
                    let dist = slack.checked_div(c)?;
                    let hit = point[axis].checked_add(dist)?;
                    axis_clearances.insert(
                        axis.clone(),
                        AxisWallClearance {
                            direction: 1,
                            distance: dist,
                            hit_value: hit,
                        },
                    );
                } else if c.is_negative() {
                    let dist = slack.checked_div(c.checked_abs()?)?;
                    let hit = point[axis].checked_sub(dist)?;
                    axis_clearances.insert(
                        axis.clone(),
                        AxisWallClearance {
                            direction: -1,
                            distance: dist,
                            hit_value: hit,
                        },
                    );
                }
            }
        }

        let sources: Vec<WallSource> = source_set.into_iter().collect();
        let is_param_bound = sources.iter().all(|s| s.kind == WallKind::ParamBound);

        walls.push(HalfSpaceWall {
            id: idx,
            coeffs,
            op,
            rhs,
            sources,
            is_param_bound,
            slack,
            l1_norm,
            linf_clearance,
            axis_clearances,
            touch_point,
        });
    }

    let solid_core = build_solid_core(&point, &walls, compact)?;
    let axis_reaches = if compact {
        BTreeMap::new()
    } else {
        build_axis_reaches(&active_axes, &point, &walls)?
    };

    let (circumstances, set_circumstances, missing_circumstances) = resolved.split_circumstances();
    let mut set_axes = Vec::new();
    if !compact && !active_set_axes.is_empty() {
        let base_scalar_outputs: BTreeMap<String, Outcome<ScalarValue>> = outputs
            .iter()
            .map(|(k, v)| (k.clone(), v.value.clone()))
            .collect();
        for saxis in &active_set_axes {
            if let Some(cur_set) = set_circumstances.get(saxis) {
                set_axes.push(analyze_set_axis_sensitivity(
                    graph,
                    saxis,
                    state,
                    &base_scalar_outputs,
                    cur_set,
                    &output_ids,
                )?);
            }
        }
    }
    let cell_id = compute_cell_id(
        &graph.id,
        &active_axes,
        &active_set_axes,
        &fixed_params,
        config.include_param_bounds,
        &circumstances,
        &set_circumstances,
        &missing_circumstances,
        &canonical_wall_records,
        &outputs,
        &active_branches,
        &citations,
    );

    Ok(LocalCellReport {
        graph_id: graph.id.clone(),
        cell_id,
        active_axes,
        active_set_axes,
        point,
        fixed_params,
        circumstances,
        set_circumstances,
        missing_circumstances,
        defaulted: resolved.defaulted,
        include_param_bounds: config.include_param_bounds,
        outputs,
        active_branches,
        citations,
        walls,
        solid_core,
        axis_reaches,
        set_axes,
    })
}

fn build_solid_core(
    point: &BTreeMap<String, Rational>,
    walls: &[HalfSpaceWall],
    compact: bool,
) -> Result<SolidCore, CoreError> {
    let mut linf_radius: Option<Rational> = None;
    for w in walls {
        linf_radius = Some(match linf_radius {
            None => w.linf_clearance,
            Some(cur) => cur.min(w.linf_clearance),
        });
    }
    let mut tightest_walls = Vec::new();
    let mut closed = true;
    if let Some(r) = linf_radius {
        for w in walls {
            if w.linf_clearance == r {
                tightest_walls.push(w.id);
                if r.is_positive() && w.op != HalfSpaceOp::Le {
                    closed = false;
                }
            }
        }
    }
    let on_boundary = linf_radius == Some(Rational::ZERO);

    let mut box_bounds = BTreeMap::new();
    if !compact {
        if let Some(r) = linf_radius {
            for (axis, &v) in point {
                let lo = v.checked_sub(r)?;
                let hi = v.checked_add(r)?;
                box_bounds.insert(axis.clone(), (lo, hi));
            }
        }
    }

    let mut policy_linf_radius: Option<Rational> = None;
    for w in walls {
        if !w.is_param_bound {
            policy_linf_radius = Some(match policy_linf_radius {
                None => w.linf_clearance,
                Some(cur) => cur.min(w.linf_clearance),
            });
        }
    }
    let mut tightest_policy_walls = Vec::new();
    let mut policy_closed = true;
    if let Some(pr) = policy_linf_radius {
        for w in walls {
            if !w.is_param_bound && w.linf_clearance == pr {
                tightest_policy_walls.push(w.id);
                if pr.is_positive() && w.op != HalfSpaceOp::Le {
                    policy_closed = false;
                }
            }
        }
    }

    Ok(SolidCore {
        center: point.clone(),
        linf_radius,
        closed,
        on_boundary,
        tightest_walls,
        box_bounds,
        policy_linf_radius,
        policy_closed,
        tightest_policy_walls,
    })
}

fn build_axis_reaches(
    active_axes: &[String],
    point: &BTreeMap<String, Rational>,
    walls: &[HalfSpaceWall],
) -> Result<BTreeMap<String, AxisReach>, CoreError> {
    let mut out = BTreeMap::new();
    for axis in active_axes {
        let at = point[axis];
        let mut lower_clearance: Option<Rational> = None;
        let mut lower_bound: Option<Rational> = None;
        let mut lower_closed = true;
        let mut lower_wall_id: Option<usize> = None;

        let mut upper_clearance: Option<Rational> = None;
        let mut upper_bound: Option<Rational> = None;
        let mut upper_closed = true;
        let mut upper_wall_id: Option<usize> = None;

        for w in walls {
            let Some(ac) = w.axis_clearances.get(axis) else {
                continue;
            };
            let wall_is_closed =
                w.op == HalfSpaceOp::Le || (w.op == HalfSpaceOp::Eq && ac.distance.is_zero());
            if ac.direction <= 0 {
                let replace = match lower_clearance {
                    None => true,
                    Some(cur) => {
                        ac.distance < cur || (ac.distance == cur && lower_closed && !wall_is_closed)
                    }
                };
                if replace {
                    lower_clearance = Some(ac.distance);
                    lower_bound = Some(ac.hit_value);
                    lower_closed = wall_is_closed;
                    lower_wall_id = Some(w.id);
                }
            }
            if ac.direction >= 0 {
                let replace = match upper_clearance {
                    None => true,
                    Some(cur) => {
                        ac.distance < cur || (ac.distance == cur && upper_closed && !wall_is_closed)
                    }
                };
                if replace {
                    upper_clearance = Some(ac.distance);
                    upper_bound = Some(ac.hit_value);
                    upper_closed = wall_is_closed;
                    upper_wall_id = Some(w.id);
                }
            }
        }

        out.insert(
            axis.clone(),
            AxisReach {
                axis: axis.clone(),
                at,
                lower_clearance,
                lower_bound,
                lower_closed,
                lower_wall_id,
                upper_clearance,
                upper_bound,
                upper_closed,
                upper_wall_id,
            },
        );
    }
    Ok(out)
}

/// O(d) exact check: returns `true` iff `candidate` lies inside the inscribed L-infinity
/// solid core of `core` (provably guaranteeing zero wall crossings).
pub fn solid_core_contains(
    core: &SolidCore,
    candidate: &BTreeMap<String, Rational>,
) -> Result<bool, CoreError> {
    let mut max_dist = Rational::ZERO;
    for (axis, &c0) in &core.center {
        let v = candidate.get(axis).copied().ok_or_else(|| {
            CoreError::InvalidInput(format!(
                "missing coordinate for active axis '{}' in solid_core_contains",
                axis
            ))
        })?;
        let d = v.checked_sub(c0)?.checked_abs()?;
        if d > max_dist {
            max_dist = d;
        }
    }
    match core.linf_radius {
        None => Ok(true),
        Some(r) => {
            if core.closed {
                Ok(max_dist <= r)
            } else {
                Ok(max_dist < r)
            }
        }
    }
}

/// O(m * d) exact check: returns `true` iff `candidate` satisfies every half-space wall of
/// `report` (i.e. lies inside the extracted local cell `P(x_0)`).
pub fn local_cell_contains(
    report: &LocalCellReport,
    candidate: &BTreeMap<String, Rational>,
) -> Result<bool, CoreError> {
    for axis in &report.active_axes {
        if !candidate.contains_key(axis) {
            return Err(CoreError::InvalidInput(format!(
                "missing coordinate for active axis '{}' in local_cell_contains",
                axis
            )));
        }
    }
    for w in &report.walls {
        if !w.contains(candidate)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Checks whether a candidate coordinate vector satisfies all declared `[min, max]` parameter
/// bounds on `graph`.
fn point_within_declared_bounds(graph: &FormulaGraph, pt: &BTreeMap<String, Rational>) -> bool {
    for (axis, &val) in pt {
        if let Some(pdef) = graph.param_def(axis) {
            if let Some(lo) = pdef.min {
                if val < lo {
                    return false;
                }
            }
            if let Some(hi) = pdef.max {
                if val > hi {
                    return false;
                }
            }
        }
    }
    true
}

/// Computes an exact crossing point just beyond `wall` (`!wall.contains(cross_point)`) while
/// remaining inside declared parameter bounds when `include_param_bounds` is enabled.
fn compute_wall_crossing_point(
    graph: &FormulaGraph,
    report: &LocalCellReport,
    wall: &HalfSpaceWall,
    nudge: Rational,
) -> Result<(Rational, BTreeMap<String, Rational>), CoreError> {
    // Attempt 1: Move along the wall's L-infinity steepest normal from `touch_point`.
    let try_linf = |step: Rational| -> Result<BTreeMap<String, Rational>, CoreError> {
        let mut pt = wall.touch_point.clone();
        for (axis, &c) in &wall.coeffs {
            let delta = if c.is_positive() {
                step
            } else if c.is_negative() {
                step.checked_neg()?
            } else {
                Rational::ZERO
            };
            let next = wall.touch_point[axis].checked_add(delta)?;
            pt.insert(axis.clone(), next);
        }
        Ok(pt)
    };

    let primary = try_linf(nudge)?;
    if !report.include_param_bounds || point_within_declared_bounds(graph, &primary) {
        return Ok((nudge, primary));
    }

    // Attempt 2: If `touch_point` itself is strictly inside bounds along every moving axis,
    // shrink `nudge` to half the remaining margin to the nearest bound.
    if point_within_declared_bounds(graph, &wall.touch_point) {
        let mut max_step: Option<Rational> = None;
        let mut feasible = true;
        for (axis, &c) in &wall.coeffs {
            if let Some(pdef) = graph.param_def(axis) {
                let tv = wall.touch_point[axis];
                if c.is_positive() {
                    if let Some(hi) = pdef.max {
                        let rem = hi.checked_sub(tv)?;
                        if !rem.is_positive() {
                            feasible = false;
                            break;
                        }
                        max_step = Some(match max_step {
                            None => rem,
                            Some(cur) => cur.min(rem),
                        });
                    }
                } else if c.is_negative() {
                    if let Some(lo) = pdef.min {
                        let rem = tv.checked_sub(lo)?;
                        if !rem.is_positive() {
                            feasible = false;
                            break;
                        }
                        max_step = Some(match max_step {
                            None => rem,
                            Some(cur) => cur.min(rem),
                        });
                    }
                }
            }
        }
        if feasible {
            if let Some(rem) = max_step {
                let shrunk = rem.checked_div(Rational::from_int(2))?;
                let eff = shrunk.min(nudge);
                if eff.is_positive() {
                    let pt = try_linf(eff)?;
                    if point_within_declared_bounds(graph, &pt) {
                        return Ok((eff, pt));
                    }
                }
            }
        }
    }

    // Attempt 3: Try the shortest single-axis crossing that stays inside declared bounds.
    let mut single_candidates: Vec<(Rational, &String, i8, Rational)> = Vec::new();
    for (axis, ac) in &wall.axis_clearances {
        let dir = if ac.direction != 0 {
            ac.direction
        } else if wall.coeffs[axis].is_positive() {
            1
        } else {
            -1
        };
        single_candidates.push((ac.distance, axis, dir, ac.hit_value));
    }
    single_candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));

    for (_, axis, dir, hit_val) in single_candidates {
        let mut step = nudge;
        if let Some(pdef) = graph.param_def(axis) {
            if dir > 0 {
                if let Some(hi) = pdef.max {
                    let rem = hi.checked_sub(hit_val)?;
                    if !rem.is_positive() {
                        continue;
                    }
                    step = step.min(rem.checked_div(Rational::from_int(2))?);
                }
            } else if let Some(lo) = pdef.min {
                let rem = hit_val.checked_sub(lo)?;
                if !rem.is_positive() {
                    continue;
                }
                step = step.min(rem.checked_div(Rational::from_int(2))?);
            }
        }
        if !step.is_positive() {
            continue;
        }
        let mut pt = report.point.clone();
        let next = if dir > 0 {
            hit_val.checked_add(step)?
        } else {
            hit_val.checked_sub(step)?
        };
        pt.insert(axis.clone(), next);
        if point_within_declared_bounds(graph, &pt) && !wall.contains(&pt)? {
            return Ok((step, pt));
        }
    }

    Err(CoreError::InvalidRange(format!(
        "cannot step across wall {} ({}) without exiting declared parameter bounds",
        wall.id,
        wall.formula_string()
    )))
}

/// Stateless 1-hop molecule bond traversal: steps just across `wall_id` of `from_cell`
/// (with positive rational `nudge`) and lazily extracts the adjacent local cell.
pub fn step_across_wall(
    graph: &FormulaGraph,
    state: &StateInput,
    config: &LocalCellConfig,
    requested_outputs: &[String],
    from_cell: &LocalCellReport,
    wall_id: usize,
    nudge: Rational,
) -> Result<WallStepReport, CoreError> {
    if !nudge.is_positive() {
        return Err(CoreError::InvalidInput(format!(
            "wall step nudge must be strictly positive, got {}",
            nudge
        )));
    }
    let wall = from_cell.walls.get(wall_id).ok_or_else(|| {
        CoreError::InvalidInput(format!(
            "wall index {} out of range (cell has {} walls)",
            wall_id,
            from_cell.walls.len()
        ))
    })?;
    if wall.is_param_bound && config.include_param_bounds {
        return Err(CoreError::InvalidInput(format!(
            "wall {} ({}) is a parameter domain bound; crossing it exits declared bounds (pass --no-param-bounds to inspect unconstrained space)",
            wall.id,
            wall.formula_string()
        )));
    }

    let (eff_nudge, cross_point) = compute_wall_crossing_point(graph, from_cell, wall, nudge)?;
    let mut next_state = state.clone();
    for (axis, &v) in &cross_point {
        next_state.params.insert(axis.clone(), Some(v));
    }
    let to_cell = extract_local_cell(graph, &next_state, config, requested_outputs)?;

    let mut output_changes = BTreeMap::new();
    for (oid, from_out) in &from_cell.outputs {
        if let Some(to_out) = to_cell.outputs.get(oid) {
            if from_out.value != to_out.value {
                output_changes.insert(oid.clone(), (from_out.value.clone(), to_out.value.clone()));
            }
        }
    }
    let activated_branches = to_cell
        .active_branches
        .difference(&from_cell.active_branches)
        .cloned()
        .collect();
    let deactivated_branches = from_cell
        .active_branches
        .difference(&to_cell.active_branches)
        .cloned()
        .collect();

    let wall_kind = wall
        .sources
        .first()
        .map(|s| s.kind)
        .unwrap_or(WallKind::Cmp);

    Ok(WallStepReport {
        graph_id: graph.id.clone(),
        from_cell_id: from_cell.cell_id.clone(),
        to_cell_id: to_cell.cell_id.clone(),
        same_cell: from_cell.cell_id == to_cell.cell_id,
        wall_id: wall.id,
        wall_formula: wall.formula_string(),
        wall_kind,
        nudge: eff_nudge,
        touch_point: wall.touch_point.clone(),
        cross_point,
        output_changes,
        activated_branches,
        deactivated_branches,
        to_cell,
    })
}

// ---------------------------------------------------------------------------
// Deterministic canonical cell ID (zero-dependency FIPS 180-4 SHA-256)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn compute_cell_id(
    graph_id: &str,
    active_axes: &[String],
    active_set_axes: &[String],
    fixed_params: &BTreeMap<String, Option<Rational>>,
    include_param_bounds: bool,
    circumstances: &BTreeMap<String, String>,
    set_circumstances: &BTreeMap<String, BTreeSet<String>>,
    missing_circumstances: &BTreeSet<String>,
    canonical_walls: &[(CanonicalPlaneKey, HalfSpaceOp)],
    outputs: &BTreeMap<String, LocalOutput>,
    active_branches: &BTreeSet<String>,
    citations: &BTreeSet<String>,
) -> String {
    let mut buf = Vec::with_capacity(512);
    push_str(&mut buf, "graphula.cell/v1");
    push_str(&mut buf, graph_id);
    push_usize(&mut buf, active_axes.len());
    for a in active_axes {
        push_str(&mut buf, a);
    }
    push_usize(&mut buf, active_set_axes.len());
    for a in active_set_axes {
        push_str(&mut buf, a);
    }
    buf.push(if include_param_bounds { 1 } else { 0 });
    push_usize(&mut buf, fixed_params.len());
    for (k, v) in fixed_params {
        push_str(&mut buf, k);
        match v {
            Some(r) => {
                buf.push(1);
                push_str(&mut buf, &r.to_exact_string());
            }
            None => buf.push(0),
        }
    }
    push_usize(&mut buf, circumstances.len());
    for (k, v) in circumstances {
        push_str(&mut buf, k);
        push_str(&mut buf, v);
    }
    push_usize(&mut buf, set_circumstances.len());
    for (k, vs) in set_circumstances {
        push_str(&mut buf, k);
        push_usize(&mut buf, vs.len());
        for v in vs {
            push_str(&mut buf, v);
        }
    }
    push_usize(&mut buf, missing_circumstances.len());
    for k in missing_circumstances {
        push_str(&mut buf, k);
    }
    push_usize(&mut buf, canonical_walls.len());
    for (key, op) in canonical_walls {
        push_str(&mut buf, op.as_str());
        push_str(&mut buf, &key.rhs.to_exact_string());
        push_usize(&mut buf, key.coeffs.len());
        for (k, v) in &key.coeffs {
            push_str(&mut buf, k);
            push_str(&mut buf, &v.to_exact_string());
        }
    }
    push_usize(&mut buf, outputs.len());
    for (oid, out) in outputs {
        push_str(&mut buf, oid);
        match &out.formula {
            Outcome::Determined(LocalFormula::Num(aff)) => {
                push_str(&mut buf, "num");
                push_str(&mut buf, &aff.constant.to_exact_string());
                push_usize(&mut buf, aff.coeffs.len());
                for (k, v) in &aff.coeffs {
                    push_str(&mut buf, k);
                    push_str(&mut buf, &v.to_exact_string());
                }
            }
            Outcome::Determined(LocalFormula::Sym(s)) => {
                push_str(&mut buf, "sym");
                push_str(&mut buf, s);
            }
            Outcome::Determined(LocalFormula::Set(set)) => {
                push_str(&mut buf, "set");
                push_usize(&mut buf, set.len());
                for item in set {
                    push_str(&mut buf, item);
                }
            }
            Outcome::Unresolved(m) => {
                push_str(&mut buf, "unresolved");
                push_str(&mut buf, m);
            }
            Outcome::OutsideScope(b) => {
                push_str(&mut buf, "outside_scope");
                push_str(&mut buf, b);
            }
        }
    }
    push_usize(&mut buf, active_branches.len());
    for b in active_branches {
        push_str(&mut buf, b);
    }
    push_usize(&mut buf, citations.len());
    for c in citations {
        push_str(&mut buf, c);
    }

    let digest = sha256(&buf);
    let mut hex = String::with_capacity(7 + 64);
    hex.push_str("sha256:");
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{:02x}", byte);
    }
    hex
}

fn push_usize(buf: &mut Vec<u8>, n: usize) {
    buf.extend_from_slice(&(n as u64).to_be_bytes());
}

fn push_str(buf: &mut Vec<u8>, s: &str) {
    push_usize(buf, s.len());
    buf.extend_from_slice(s.as_bytes());
}

fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

// ---------------------------------------------------------------------------
// Canonical JSON serialization
// ---------------------------------------------------------------------------

fn outcome_scalar_json(o: &Outcome<ScalarValue>) -> JsonValue {
    let mut m = BTreeMap::new();
    match o {
        Outcome::Determined(ScalarValue::Num(r)) => {
            m.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            m.insert("type".to_string(), JsonValue::Str("num".to_string()));
            m.insert("value".to_string(), JsonValue::Str(r.to_exact_string()));
        }
        Outcome::Determined(ScalarValue::Sym(s)) => {
            m.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            m.insert("type".to_string(), JsonValue::Str("sym".to_string()));
            m.insert("value".to_string(), JsonValue::Str(s.clone()));
        }
        Outcome::Determined(ScalarValue::Set(set)) => {
            m.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            m.insert("type".to_string(), JsonValue::Str("set".to_string()));
            m.insert(
                "value".to_string(),
                JsonValue::Array(set.iter().map(|s| JsonValue::Str(s.clone())).collect()),
            );
        }
        Outcome::Unresolved(missing) => {
            m.insert(
                "status".to_string(),
                JsonValue::Str("unresolved".to_string()),
            );
            m.insert("missing".to_string(), JsonValue::Str(missing.clone()));
        }
        Outcome::OutsideScope(boundary) => {
            m.insert(
                "status".to_string(),
                JsonValue::Str("outsideScope".to_string()),
            );
            m.insert("boundary".to_string(), JsonValue::Str(boundary.clone()));
        }
    }
    JsonValue::Object(m)
}

fn outcome_formula_json(o: &Outcome<LocalFormula>) -> JsonValue {
    let mut m = BTreeMap::new();
    match o {
        Outcome::Determined(LocalFormula::Num(aff)) => {
            m.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            m.insert("type".to_string(), JsonValue::Str("num".to_string()));
            m.insert(
                "constant".to_string(),
                JsonValue::Str(aff.constant.to_exact_string()),
            );
            m.insert("coeffs".to_string(), point_map_json(&aff.coeffs));
            m.insert(
                "formula".to_string(),
                JsonValue::Str(aff.to_formula_string()),
            );
        }
        Outcome::Determined(LocalFormula::Sym(s)) => {
            m.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            m.insert("type".to_string(), JsonValue::Str("sym".to_string()));
            m.insert("value".to_string(), JsonValue::Str(s.clone()));
        }
        Outcome::Determined(LocalFormula::Set(set)) => {
            m.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            m.insert("type".to_string(), JsonValue::Str("set".to_string()));
            m.insert(
                "value".to_string(),
                JsonValue::Array(set.iter().map(|s| JsonValue::Str(s.clone())).collect()),
            );
        }
        Outcome::Unresolved(missing) => {
            m.insert(
                "status".to_string(),
                JsonValue::Str("unresolved".to_string()),
            );
            m.insert("missing".to_string(), JsonValue::Str(missing.clone()));
        }
        Outcome::OutsideScope(boundary) => {
            m.insert(
                "status".to_string(),
                JsonValue::Str("outsideScope".to_string()),
            );
            m.insert("boundary".to_string(), JsonValue::Str(boundary.clone()));
        }
    }
    JsonValue::Object(m)
}

fn wall_to_json(w: &HalfSpaceWall) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("id".to_string(), JsonValue::Int(w.id as i128));
    m.insert("formula".to_string(), JsonValue::Str(w.formula_string()));
    m.insert("coeffs".to_string(), point_map_json(&w.coeffs));
    m.insert("op".to_string(), JsonValue::Str(w.op.as_str().to_string()));
    m.insert("rhs".to_string(), JsonValue::Str(w.rhs.to_exact_string()));
    m.insert(
        "is_param_bound".to_string(),
        JsonValue::Bool(w.is_param_bound),
    );
    m.insert(
        "slack".to_string(),
        JsonValue::Str(w.slack.to_exact_string()),
    );
    m.insert(
        "l1_norm".to_string(),
        JsonValue::Str(w.l1_norm.to_exact_string()),
    );
    m.insert(
        "linf_clearance".to_string(),
        JsonValue::Str(w.linf_clearance.to_exact_string()),
    );
    m.insert("touch_point".to_string(), point_map_json(&w.touch_point));

    let mut ac_map = BTreeMap::new();
    for (axis, ac) in &w.axis_clearances {
        let mut am = BTreeMap::new();
        am.insert(
            "direction".to_string(),
            JsonValue::Int(ac.direction as i128),
        );
        am.insert(
            "distance".to_string(),
            JsonValue::Str(ac.distance.to_exact_string()),
        );
        am.insert(
            "hit_value".to_string(),
            JsonValue::Str(ac.hit_value.to_exact_string()),
        );
        ac_map.insert(axis.clone(), JsonValue::Object(am));
    }
    m.insert("axis_clearances".to_string(), JsonValue::Object(ac_map));

    m.insert(
        "sources".to_string(),
        JsonValue::Array(
            w.sources
                .iter()
                .map(|s| {
                    let mut sm = BTreeMap::new();
                    sm.insert("node".to_string(), JsonValue::Str(s.node.clone()));
                    sm.insert(
                        "kind".to_string(),
                        JsonValue::Str(s.kind.as_str().to_string()),
                    );
                    sm.insert("detail".to_string(), JsonValue::Str(s.detail.clone()));
                    JsonValue::Object(sm)
                })
                .collect(),
        ),
    );
    JsonValue::Object(m)
}

fn solid_core_to_json(sc: &SolidCore) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("center".to_string(), point_map_json(&sc.center));
    m.insert(
        "linf_radius".to_string(),
        match sc.linf_radius {
            Some(r) => JsonValue::Str(r.to_exact_string()),
            None => JsonValue::Null,
        },
    );
    m.insert(
        "unbounded".to_string(),
        JsonValue::Bool(sc.linf_radius.is_none() && !sc.center.is_empty()),
    );
    m.insert("closed".to_string(), JsonValue::Bool(sc.closed));
    m.insert("on_boundary".to_string(), JsonValue::Bool(sc.on_boundary));
    m.insert(
        "tightest_walls".to_string(),
        JsonValue::Array(
            sc.tightest_walls
                .iter()
                .map(|&id| JsonValue::Int(id as i128))
                .collect(),
        ),
    );
    let mut box_map = BTreeMap::new();
    for (k, (lo, hi)) in &sc.box_bounds {
        let mut bm = BTreeMap::new();
        bm.insert("min".to_string(), JsonValue::Str(lo.to_exact_string()));
        bm.insert("max".to_string(), JsonValue::Str(hi.to_exact_string()));
        box_map.insert(k.clone(), JsonValue::Object(bm));
    }
    m.insert("box_bounds".to_string(), JsonValue::Object(box_map));
    m.insert(
        "policy_linf_radius".to_string(),
        match sc.policy_linf_radius {
            Some(r) => JsonValue::Str(r.to_exact_string()),
            None => JsonValue::Null,
        },
    );
    m.insert(
        "policy_closed".to_string(),
        JsonValue::Bool(sc.policy_closed),
    );
    m.insert(
        "tightest_policy_walls".to_string(),
        JsonValue::Array(
            sc.tightest_policy_walls
                .iter()
                .map(|&id| JsonValue::Int(id as i128))
                .collect(),
        ),
    );
    JsonValue::Object(m)
}

fn axis_reach_to_json(ar: &AxisReach) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("axis".to_string(), JsonValue::Str(ar.axis.clone()));
    m.insert("at".to_string(), JsonValue::Str(ar.at.to_exact_string()));
    m.insert(
        "lower_clearance".to_string(),
        match ar.lower_clearance {
            Some(r) => JsonValue::Str(r.to_exact_string()),
            None => JsonValue::Null,
        },
    );
    m.insert(
        "lower_bound".to_string(),
        match ar.lower_bound {
            Some(r) => JsonValue::Str(r.to_exact_string()),
            None => JsonValue::Null,
        },
    );
    m.insert("lower_closed".to_string(), JsonValue::Bool(ar.lower_closed));
    m.insert(
        "lower_wall_id".to_string(),
        match ar.lower_wall_id {
            Some(id) => JsonValue::Int(id as i128),
            None => JsonValue::Null,
        },
    );
    m.insert(
        "upper_clearance".to_string(),
        match ar.upper_clearance {
            Some(r) => JsonValue::Str(r.to_exact_string()),
            None => JsonValue::Null,
        },
    );
    m.insert(
        "upper_bound".to_string(),
        match ar.upper_bound {
            Some(r) => JsonValue::Str(r.to_exact_string()),
            None => JsonValue::Null,
        },
    );
    m.insert("upper_closed".to_string(), JsonValue::Bool(ar.upper_closed));
    m.insert(
        "upper_wall_id".to_string(),
        match ar.upper_wall_id {
            Some(id) => JsonValue::Int(id as i128),
            None => JsonValue::Null,
        },
    );
    JsonValue::Object(m)
}

fn wall_to_compact_json(w: &HalfSpaceWall) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("id".to_string(), JsonValue::Int(w.id as i128));
    m.insert("formula".to_string(), JsonValue::Str(w.formula_string()));
    m.insert("coeffs".to_string(), point_map_json(&w.coeffs));
    m.insert("op".to_string(), JsonValue::Str(w.op.as_str().to_string()));
    m.insert("rhs".to_string(), JsonValue::Str(w.rhs.to_exact_string()));
    m.insert(
        "is_param_bound".to_string(),
        JsonValue::Bool(w.is_param_bound),
    );
    JsonValue::Object(m)
}

fn solid_core_to_compact_json(sc: &SolidCore) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("center".to_string(), point_map_json(&sc.center));
    m.insert(
        "linf_radius".to_string(),
        match sc.linf_radius {
            Some(r) => JsonValue::Str(r.to_exact_string()),
            None => JsonValue::Null,
        },
    );
    m.insert(
        "unbounded".to_string(),
        JsonValue::Bool(sc.linf_radius.is_none() && !sc.center.is_empty()),
    );
    m.insert("closed".to_string(), JsonValue::Bool(sc.closed));
    m.insert("on_boundary".to_string(), JsonValue::Bool(sc.on_boundary));
    m.insert(
        "tightest_walls".to_string(),
        JsonValue::Array(
            sc.tightest_walls
                .iter()
                .map(|&id| JsonValue::Int(id as i128))
                .collect(),
        ),
    );
    JsonValue::Object(m)
}

/// Canonical JSON serialization for `LocalCellReport`.
pub fn local_cell_report_json(rep: &LocalCellReport) -> JsonValue {
    local_cell_report_json_inner(rep, false)
}

/// Compact canonical JSON serialization omitting dense O(d^2) `touch_point`, `axis_clearances`,
/// `box_bounds`, and `axis_reaches` fields while preserving exact walls, `solid_core`,
/// formulas, and canonical `cell_id`.
pub fn local_cell_report_compact_json(rep: &LocalCellReport) -> JsonValue {
    local_cell_report_json_inner(rep, true)
}

fn local_cell_report_json_inner(rep: &LocalCellReport, compact: bool) -> JsonValue {
    let mut root = BTreeMap::new();
    root.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    root.insert("kind".to_string(), JsonValue::Str("local_cell".to_string()));
    root.insert("graph_id".to_string(), JsonValue::Str(rep.graph_id.clone()));
    root.insert("cell_id".to_string(), JsonValue::Str(rep.cell_id.clone()));
    root.insert(
        "active_axes".to_string(),
        JsonValue::Array(
            rep.active_axes
                .iter()
                .map(|a| JsonValue::Str(a.clone()))
                .collect(),
        ),
    );
    root.insert(
        "dimension".to_string(),
        JsonValue::Int(rep.active_axes.len() as i128),
    );
    root.insert("point".to_string(), point_map_json(&rep.point));
    root.insert(
        "include_param_bounds".to_string(),
        JsonValue::Bool(rep.include_param_bounds),
    );

    let mut fixed = BTreeMap::new();
    for (k, v) in &rep.fixed_params {
        fixed.insert(
            k.clone(),
            match v {
                Some(r) => JsonValue::Str(r.to_exact_string()),
                None => JsonValue::Null,
            },
        );
    }
    root.insert("fixed_params".to_string(), JsonValue::Object(fixed));

    let mut circs = BTreeMap::new();
    for (k, v) in &rep.circumstances {
        circs.insert(k.clone(), JsonValue::Str(v.clone()));
    }
    for (k, vs) in &rep.set_circumstances {
        circs.insert(
            k.clone(),
            JsonValue::Array(vs.iter().map(|s| JsonValue::Str(s.clone())).collect()),
        );
    }
    for k in &rep.missing_circumstances {
        circs.insert(k.clone(), JsonValue::Null);
    }
    root.insert("circumstances".to_string(), JsonValue::Object(circs));

    root.insert(
        "defaulted".to_string(),
        JsonValue::Array(
            rep.defaulted
                .iter()
                .map(|s| JsonValue::Str(s.clone()))
                .collect(),
        ),
    );

    let mut outs = BTreeMap::new();
    for (oid, out) in &rep.outputs {
        let mut om = BTreeMap::new();
        om.insert("value".to_string(), outcome_scalar_json(&out.value));
        om.insert("formula".to_string(), outcome_formula_json(&out.formula));
        outs.insert(oid.clone(), JsonValue::Object(om));
    }
    root.insert("outputs".to_string(), JsonValue::Object(outs));

    root.insert(
        "active_branches".to_string(),
        JsonValue::Array(
            rep.active_branches
                .iter()
                .map(|s| JsonValue::Str(s.clone()))
                .collect(),
        ),
    );
    root.insert(
        "citations".to_string(),
        JsonValue::Array(
            rep.citations
                .iter()
                .map(|s| JsonValue::Str(s.clone()))
                .collect(),
        ),
    );
    root.insert(
        "wall_count".to_string(),
        JsonValue::Int(rep.walls.len() as i128),
    );
    root.insert(
        "walls".to_string(),
        JsonValue::Array(
            rep.walls
                .iter()
                .map(if compact {
                    wall_to_compact_json
                } else {
                    wall_to_json
                })
                .collect(),
        ),
    );
    root.insert(
        "solid_core".to_string(),
        if compact {
            solid_core_to_compact_json(&rep.solid_core)
        } else {
            solid_core_to_json(&rep.solid_core)
        },
    );

    if !compact {
        let mut reaches = BTreeMap::new();
        for (axis, ar) in &rep.axis_reaches {
            reaches.insert(axis.clone(), axis_reach_to_json(ar));
        }
        root.insert("axis_reaches".to_string(), JsonValue::Object(reaches));
        root.insert(
            "active_set_axes".to_string(),
            JsonValue::Array(
                rep.active_set_axes
                    .iter()
                    .map(|a| JsonValue::Str(a.clone()))
                    .collect(),
            ),
        );
        root.insert(
            "set_axes".to_string(),
            JsonValue::Array(rep.set_axes.iter().map(set_axis_sensitivity_json).collect()),
        );
    } else if !rep.active_set_axes.is_empty() {
        root.insert(
            "active_set_axes".to_string(),
            JsonValue::Array(
                rep.active_set_axes
                    .iter()
                    .map(|a| JsonValue::Str(a.clone()))
                    .collect(),
            ),
        );
    }

    JsonValue::Object(root)
}

/// Canonical JSON serialization for `WallStepReport`.
pub fn wall_step_report_json(step: &WallStepReport) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    m.insert(
        "kind".to_string(),
        JsonValue::Str("local_cell_step".to_string()),
    );
    m.insert(
        "graph_id".to_string(),
        JsonValue::Str(step.graph_id.clone()),
    );
    m.insert(
        "from_cell_id".to_string(),
        JsonValue::Str(step.from_cell_id.clone()),
    );
    m.insert(
        "to_cell_id".to_string(),
        JsonValue::Str(step.to_cell_id.clone()),
    );
    m.insert("same_cell".to_string(), JsonValue::Bool(step.same_cell));
    m.insert("wall_id".to_string(), JsonValue::Int(step.wall_id as i128));
    m.insert(
        "wall_formula".to_string(),
        JsonValue::Str(step.wall_formula.clone()),
    );
    m.insert(
        "wall_kind".to_string(),
        JsonValue::Str(step.wall_kind.as_str().to_string()),
    );
    m.insert(
        "nudge".to_string(),
        JsonValue::Str(step.nudge.to_exact_string()),
    );
    m.insert("touch_point".to_string(), point_map_json(&step.touch_point));
    m.insert("cross_point".to_string(), point_map_json(&step.cross_point));

    let mut changes = BTreeMap::new();
    for (oid, (from_v, to_v)) in &step.output_changes {
        let mut cm = BTreeMap::new();
        cm.insert("from".to_string(), outcome_scalar_json(from_v));
        cm.insert("to".to_string(), outcome_scalar_json(to_v));
        changes.insert(oid.clone(), JsonValue::Object(cm));
    }
    m.insert("output_changes".to_string(), JsonValue::Object(changes));
    m.insert(
        "activated_branches".to_string(),
        JsonValue::Array(
            step.activated_branches
                .iter()
                .map(|s| JsonValue::Str(s.clone()))
                .collect(),
        ),
    );
    m.insert(
        "deactivated_branches".to_string(),
        JsonValue::Array(
            step.deactivated_branches
                .iter()
                .map(|s| JsonValue::Str(s.clone()))
                .collect(),
        ),
    );
    m.insert("to_cell".to_string(), local_cell_report_json(&step.to_cell));
    JsonValue::Object(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::eval_point;
    use std::path::PathBuf;

    fn fixture_path(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("fixtures")
            .join(name)
    }

    fn load_fixture(name: &str) -> FormulaGraph {
        let raw = std::fs::read_to_string(fixture_path(name)).expect("read fixture");
        FormulaGraph::from_json_str(&raw).expect("parse fixture")
    }

    fn state_with_point(base: &StateInput, pt: &BTreeMap<String, Rational>) -> StateInput {
        let mut st = base.clone();
        for (k, &v) in pt {
            st.params.insert(k.clone(), Some(v));
        }
        st
    }

    fn assert_parity_with_eval_point(
        graph: &FormulaGraph,
        base_state: &StateInput,
        report: &LocalCellReport,
        pt: &BTreeMap<String, Rational>,
        outputs: &[String],
    ) {
        let st = state_with_point(base_state, pt);
        let ev = eval_point(graph, &st, None, outputs).expect("eval_point");
        assert_eq!(
            ev.active_branches, report.active_branches,
            "branch mismatch at {:?}",
            pt
        );
        assert_eq!(
            ev.citations, report.citations,
            "citation mismatch at {:?}",
            pt
        );
        for oid in outputs {
            let expected = report.outputs[oid]
                .formula
                .clone()
                .try_map(|f| f.eval_at(pt))
                .expect("eval formula");
            assert_eq!(
                ev.outputs[oid], expected,
                "output '{}' mismatch at {:?}",
                oid, pt
            );
        }
    }

    #[test]
    fn sha256_matches_fips_180_4_test_vectors() {
        let to_hex = |bytes: [u8; 32]| -> String {
            let mut s = String::with_capacity(64);
            for b in bytes {
                use std::fmt::Write;
                let _ = write!(&mut s, "{:02x}", b);
            }
            s
        };
        assert_eq!(
            to_hex(sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            to_hex(sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn four_d_multi_signal_solid_core_and_all_16_corners_match_eval_point() {
        let graph = load_fixture("multi-signal-scoring.json");
        let mut state = StateInput::default();
        for (k, v) in [
            ("signal_a", 80),
            ("signal_b", 40),
            ("signal_c", 20),
            ("signal_d", 10),
            ("weight_a", 30),
            ("weight_b", 25),
            ("weight_c", 15),
            ("alert_threshold", 50),
        ] {
            state
                .params
                .insert(k.to_string(), Some(Rational::from_int(v)));
        }
        let config = LocalCellConfig {
            active_axes: vec![
                "weight_a".to_string(),
                "weight_b".to_string(),
                "weight_c".to_string(),
                "alert_threshold".to_string(),
            ],
            include_param_bounds: true,
        };
        let outputs = vec!["weighted_score".to_string(), "verdict".to_string()];
        let report = extract_local_cell(&graph, &state, &config, &outputs).unwrap();

        assert_eq!(report.active_axes.len(), 4);
        assert_eq!(report.solid_core.linf_radius, Some(Rational::from_int(4)));
        assert!(report.solid_core.closed);
        assert!(!report.solid_core.on_boundary);
        assert_eq!(
            report.outputs["verdict"].value,
            Outcome::Determined(ScalarValue::Sym("review".to_string()))
        );
        assert_parity_with_eval_point(&graph, &state, &report, &report.point, &outputs);

        // Verify ALL 2^4 = 16 corners of the closed solid core box [x_0 - 4, x_0 + 4]^4.
        let r = report.solid_core.linf_radius.unwrap();
        for mask in 0u8..16 {
            let mut corner = BTreeMap::new();
            for (bit, axis) in report.active_axes.iter().enumerate() {
                let c0 = report.point[axis];
                let v = if (mask & (1 << bit)) != 0 {
                    c0.checked_add(r).unwrap()
                } else {
                    c0.checked_sub(r).unwrap()
                };
                corner.insert(axis.clone(), v);
            }
            assert!(solid_core_contains(&report.solid_core, &corner).unwrap());
            assert!(local_cell_contains(&report, &corner).unwrap());
            assert_parity_with_eval_point(&graph, &state, &report, &corner, &outputs);
        }

        // Verify strictly interior points produce the exact same cell_id.
        let half = Rational::new(1, 2).unwrap();
        let mut interior = BTreeMap::new();
        for (idx, axis) in report.active_axes.iter().enumerate() {
            let delta = if idx % 2 == 0 {
                half
            } else {
                half.checked_neg().unwrap()
            };
            interior.insert(axis.clone(), report.point[axis].checked_add(delta).unwrap());
        }
        let interior_report = extract_local_cell(
            &graph,
            &state_with_point(&state, &interior),
            &config,
            &outputs,
        )
        .unwrap();
        assert_eq!(interior_report.cell_id, report.cell_id);

        // Step across the tightest wall (review_cut) -> flips review -> clear.
        let tight_wall = report.solid_core.tightest_walls[0];
        let step_clear = step_across_wall(
            &graph,
            &state,
            &config,
            &outputs,
            &report,
            tight_wall,
            Rational::new(1, 1000).unwrap(),
        )
        .unwrap();
        assert!(!step_clear.same_cell);
        assert!(!solid_core_contains(&report.solid_core, &step_clear.cross_point).unwrap());
        assert!(!local_cell_contains(&report, &step_clear.cross_point).unwrap());
        assert_eq!(
            step_clear.to_cell.outputs["verdict"].value,
            Outcome::Determined(ScalarValue::Sym("clear".to_string()))
        );
        assert_parity_with_eval_point(
            &graph,
            &state,
            &step_clear.to_cell,
            &step_clear.cross_point,
            &outputs,
        );

        // Find the alert_cut wall (strict '<') and step across it -> flips review -> alert.
        let alert_wall = report
            .walls
            .iter()
            .find(|w| !w.is_param_bound && w.op == HalfSpaceOp::Lt)
            .expect("alert_cut wall");
        let step_alert = step_across_wall(
            &graph,
            &state,
            &config,
            &outputs,
            &report,
            alert_wall.id,
            Rational::new(1, 1000).unwrap(),
        )
        .unwrap();
        assert!(!step_alert.same_cell);
        assert_eq!(
            step_alert.to_cell.outputs["verdict"].value,
            Outcome::Determined(ScalarValue::Sym("alert".to_string()))
        );
    }

    #[test]
    fn strict_lt_wall_produces_open_solid_core_and_flips_at_touch_point() {
        let json = r#"{
            "schema": "graphula/v1",
            "id": "open-core",
            "title": "Open Core Test",
            "params": [
                {"name": "x", "min": "0", "max": "100", "default": "20"},
                {"name": "y", "min": "0", "max": "100", "default": "20"}
            ],
            "nodes": [{
                "id": "verdict",
                "expr": {
                    "op": "when",
                    "label": "cut",
                    "cond": {
                        "op": "cmp",
                        "cmp": ">=",
                        "lhs": {"op": "add", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "param", "name": "y"}},
                        "rhs": {"op": "const", "value": "50"}
                    },
                    "then": {"op": "sym", "value": "high"},
                    "else": {"op": "sym", "value": "low"}
                }
            }]
        }"#;
        let graph = FormulaGraph::from_json_str(json).unwrap();
        let state = StateInput::default();
        let config = LocalCellConfig::default();
        let outputs = vec!["verdict".to_string()];
        // At (20, 20): x + y = 40 < 50; slack = 10, L1 = 2, r_inf = 5 (OPEN).
        let report = extract_local_cell(&graph, &state, &config, &outputs).unwrap();
        assert_eq!(report.solid_core.linf_radius, Some(Rational::from_int(5)));
        assert!(!report.solid_core.closed);

        let w = &report.walls[report.solid_core.tightest_walls[0]];
        // At exact touch_point (25, 25): x + y = 50 >= 50 -> flips to "high"!
        assert!(!solid_core_contains(&report.solid_core, &w.touch_point).unwrap());
        assert!(!local_cell_contains(&report, &w.touch_point).unwrap());
        let ev_touch = eval_point(
            &graph,
            &state_with_point(&state, &w.touch_point),
            None,
            &outputs,
        )
        .unwrap();
        assert_eq!(
            ev_touch.outputs["verdict"],
            Outcome::Determined(ScalarValue::Sym("high".to_string()))
        );

        // Just inside at (24.999, 24.999): strictly inside open solid core -> stays "low".
        let inside = BTreeMap::from([
            ("x".to_string(), Rational::parse_exact("24.999").unwrap()),
            ("y".to_string(), Rational::parse_exact("24.999").unwrap()),
        ]);
        assert!(solid_core_contains(&report.solid_core, &inside).unwrap());
        assert!(local_cell_contains(&report, &inside).unwrap());
        assert_parity_with_eval_point(&graph, &state, &report, &inside, &outputs);
    }

    #[test]
    fn us_tax_2024_brackets_phaseout_and_clamp_differential() {
        let graph = load_fixture("us-tax-2024.json");
        let mut state = StateInput::default();
        state
            .circumstances
            .insert("filing_status".to_string(), "single".to_string());
        state
            .circumstances
            .insert("qualifying_children".to_string(), "1".to_string());
        state
            .params
            .insert("salary".to_string(), Some(Rational::from_int(165_000)));
        state
            .params
            .insert("pretax_401k".to_string(), Some(Rational::from_int(12_000)));
        let outputs = vec![
            "total_tax".to_string(),
            "roth_ira_limit".to_string(),
            "required_forms".to_string(),
        ];
        let config = LocalCellConfig {
            active_axes: vec!["salary".to_string(), "pretax_401k".to_string()],
            include_param_bounds: true,
        };
        let report = extract_local_cell(&graph, &state, &config, &outputs).unwrap();
        assert_parity_with_eval_point(&graph, &state, &report, &report.point, &outputs);

        let r = report.solid_core.linf_radius.expect("finite radius");
        assert!(r.is_positive());
        // Test interior corners at 1/2 radius.
        let half_r = r.checked_div(Rational::from_int(2)).unwrap();
        for (dx, dy) in [(-1, -1), (-1, 1), (1, -1), (1, 1)] {
            let pt = BTreeMap::from([
                (
                    "salary".to_string(),
                    report.point["salary"]
                        .checked_add(half_r.checked_mul(Rational::from_int(dx)).unwrap())
                        .unwrap(),
                ),
                (
                    "pretax_401k".to_string(),
                    report.point["pretax_401k"]
                        .checked_add(half_r.checked_mul(Rational::from_int(dy)).unwrap())
                        .unwrap(),
                ),
            ]);
            assert!(solid_core_contains(&report.solid_core, &pt).unwrap());
            assert!(local_cell_contains(&report, &pt).unwrap());
            assert_parity_with_eval_point(&graph, &state, &report, &pt, &outputs);
        }

        // Confirm both Brackets and LinearPhaseout walls were captured.
        assert!(report
            .walls
            .iter()
            .any(|w| w.sources.iter().any(|s| s.kind == WallKind::LinearPhaseout)));
        let bracket_wall = report
            .walls
            .iter()
            .find(|w| w.sources.iter().any(|s| s.kind == WallKind::Brackets))
            .expect("bracket wall");
        let step = step_across_wall(
            &graph,
            &state,
            &config,
            &outputs,
            &report,
            bracket_wall.id,
            Rational::from_int(1),
        )
        .unwrap();
        assert!(!step.same_cell);
        assert!(
            !step.activated_branches.is_empty() || !step.deactivated_branches.is_empty(),
            "stepping across bracket wall must flip bracket branch"
        );
        assert_parity_with_eval_point(&graph, &state, &step.to_cell, &step.cross_point, &outputs);
    }

    #[test]
    fn ten_dimensional_policy_extracts_exact_cell_without_global_explosion() {
        // 10 continuous parameters with nested slanted thresholds:
        // global enumeration scales O(n^10), while local-cell runs in O(m * d).
        let mut params_json = Vec::new();
        for i in 0..10 {
            params_json.push(format!(
                r#"{{"name": "p{}", "min": "0", "max": "100", "default": "50"}}"#,
                i
            ));
        }
        // Build sum_{i=0..9} (i+1)/10 * p_i
        let mut sum_expr =
            r#"{"op": "scale", "factor": "1/10", "expr": {"op": "param", "name": "p0"}}"#
                .to_string();
        for i in 1..10 {
            let term = format!(
                r#"{{"op": "scale", "factor": "{}/10", "expr": {{"op": "param", "name": "p{}"}}}}"#,
                i + 1,
                i
            );
            sum_expr = format!(r#"{{"op": "add", "lhs": {}, "rhs": {}}}"#, sum_expr, term);
        }
        // Sum at all 50s = 50 * (1+2+...+10)/10 = 50 * 5.5 = 275.
        let json = format!(
            r#"{{
                "schema": "graphula/v1",
                "id": "ten-dim-policy",
                "title": "10D Linear Scoring Policy",
                "params": [{}],
                "nodes": [
                    {{"id": "score", "expr": {}}},
                    {{
                        "id": "tier",
                        "expr": {{
                            "op": "first_match",
                            "label": "tier",
                            "cases": [
                                {{
                                    "name": "critical",
                                    "cond": {{"op": "cmp", "cmp": ">=", "lhs": {{"op": "ref", "node": "score"}}, "rhs": {{"op": "const", "value": "330"}}}},
                                    "then": {{"op": "sym", "value": "critical"}}
                                }},
                                {{
                                    "name": "elevated",
                                    "cond": {{"op": "cmp", "cmp": ">=", "lhs": {{"op": "ref", "node": "score"}}, "rhs": {{"op": "const", "value": "220"}}}},
                                    "then": {{"op": "sym", "value": "elevated"}}
                                }}
                            ],
                            "default": {{"op": "sym", "value": "normal"}}
                        }}
                    }}
                ]
            }}"#,
            params_json.join(","),
            sum_expr
        );
        let graph = FormulaGraph::from_json_str(&json).unwrap();
        let state = StateInput::default();
        let config = LocalCellConfig::default();
        let outputs = vec!["score".to_string(), "tier".to_string()];

        let report = extract_local_cell(&graph, &state, &config, &outputs).unwrap();
        assert_eq!(report.active_axes.len(), 10);
        // L1 norm of score = 5.5 = 11/2. Slack to both 330 and 220 is 55.
        // r_inf = 55 / (11/2) = 10!
        // Because critical is strict (< 330) and elevated is closed (>= 220), r_inf = 10 is OPEN.
        assert_eq!(report.solid_core.linf_radius, Some(Rational::from_int(10)));
        assert!(!report.solid_core.closed);
        assert_parity_with_eval_point(&graph, &state, &report, &report.point, &outputs);

        // Perturb all 10 coordinates simultaneously by +9 (inside open solid core r=10) and -9.
        for sign in [-1i128, 1i128] {
            let pt: BTreeMap<String, Rational> = report
                .active_axes
                .iter()
                .map(|a| (a.clone(), Rational::from_int(50 + 9 * sign)))
                .collect();
            assert!(solid_core_contains(&report.solid_core, &pt).unwrap());
            assert!(local_cell_contains(&report, &pt).unwrap());
            assert_parity_with_eval_point(&graph, &state, &report, &pt, &outputs);
        }

        // Step across the tightest policy wall -> flips tier!
        let critical_wall = report
            .walls
            .iter()
            .find(|w| !w.is_param_bound && w.op == HalfSpaceOp::Lt)
            .expect("critical wall");
        let step = step_across_wall(
            &graph,
            &state,
            &config,
            &outputs,
            &report,
            critical_wall.id,
            Rational::new(1, 100).unwrap(),
        )
        .unwrap();
        assert_eq!(
            step.to_cell.outputs["tier"].value,
            Outcome::Determined(ScalarValue::Sym("critical".to_string()))
        );
    }

    #[test]
    fn equality_wall_true_vs_false_and_boundary_radius() {
        let json = r#"{
            "schema": "graphula/v1",
            "id": "eq-test",
            "title": "Equality Wall Test",
            "params": [{"name": "x", "min": "0", "max": "100", "default": "50"}],
            "nodes": [{
                "id": "hit",
                "expr": {
                    "op": "when",
                    "label": "exact",
                    "cond": {"op": "cmp", "cmp": "==", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "const", "value": "50"}},
                    "then": {"op": "sym", "value": "exact"},
                    "else": {"op": "sym", "value": "miss"}
                }
            }]
        }"#;
        let graph = FormulaGraph::from_json_str(json).unwrap();
        let config = LocalCellConfig::default();
        let outputs = vec!["hit".to_string()];

        // At x = 50: sits on equality locus -> r_inf = 0, on_boundary = true.
        let on_eq = extract_local_cell(&graph, &StateInput::default(), &config, &outputs).unwrap();
        assert_eq!(on_eq.solid_core.linf_radius, Some(Rational::ZERO));
        assert!(on_eq.solid_core.on_boundary);
        assert!(solid_core_contains(&on_eq.solid_core, &on_eq.point).unwrap());
        let off = BTreeMap::from([("x".to_string(), Rational::parse_exact("50.001").unwrap())]);
        assert!(!solid_core_contains(&on_eq.solid_core, &off).unwrap());
        assert!(!local_cell_contains(&on_eq, &off).unwrap());

        // At x = 30: equality is false with x < 50 -> r_inf = 20 (open).
        let mut st30 = StateInput::default();
        st30.params
            .insert("x".to_string(), Some(Rational::from_int(30)));
        let left_cell = extract_local_cell(&graph, &st30, &config, &outputs).unwrap();
        assert_eq!(
            left_cell.solid_core.linf_radius,
            Some(Rational::from_int(20))
        );
        assert!(!left_cell.solid_core.closed);
    }

    #[test]
    fn non_affine_product_fails_closed_when_both_sides_are_active() {
        let graph = load_fixture("multi-signal-scoring.json");
        let config = LocalCellConfig {
            active_axes: vec!["weight_a".to_string(), "signal_a".to_string()],
            include_param_bounds: true,
        };
        let err = extract_local_cell(
            &graph,
            &StateInput::default(),
            &config,
            &["verdict".to_string()],
        )
        .unwrap_err();
        assert!(matches!(err, CoreError::NonAffineSweep(_)));
    }

    #[test]
    fn and_settling_prunes_non_affine_operand_and_picks_wider_clearance() {
        let json = r#"{
            "schema": "graphula/v1",
            "id": "settle-test",
            "title": "Settle Test",
            "params": [
                {"name": "x", "min": "0", "max": "100", "default": "10"},
                {"name": "y", "min": "0", "max": "100", "default": "40"}
            ],
            "circumstances": [
                {"name": "mode", "values": ["off", "on"], "default": "off"}
            ],
            "nodes": [
                {
                    "id": "pruned_non_affine",
                    "expr": {
                        "op": "when",
                        "cond": {
                            "op": "and",
                            "args": [
                                {"op": "circumstance_eq", "name": "mode", "value": "on"},
                                {
                                    "op": "cmp",
                                    "cmp": ">=",
                                    "lhs": {"op": "mul", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "param", "name": "y"}},
                                    "rhs": {"op": "const", "value": "100"}
                                }
                            ]
                        },
                        "then": {"op": "sym", "value": "yes"},
                        "else": {"op": "sym", "value": "no"}
                    }
                },
                {
                    "id": "wider_and",
                    "expr": {
                        "op": "when",
                        "cond": {
                            "op": "and",
                            "args": [
                                {"op": "cmp", "cmp": ">=", "lhs": {"op": "param", "name": "y"}, "rhs": {"op": "const", "value": "50"}},
                                {"op": "cmp", "cmp": ">=", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "const", "value": "50"}}
                            ]
                        },
                        "then": {"op": "sym", "value": "both"},
                        "else": {"op": "sym", "value": "not_both"}
                    }
                }
            ]
        }"#;
        let graph = FormulaGraph::from_json_str(json).unwrap();
        let config = LocalCellConfig {
            active_axes: vec!["x".to_string(), "y".to_string()],
            include_param_bounds: false,
        };
        // Constant-false circumstance prunes x * y without NonAffineSweep.
        let r1 = extract_local_cell(
            &graph,
            &StateInput::default(),
            &config,
            &["pruned_non_affine".to_string()],
        )
        .unwrap();
        assert!(r1.walls.is_empty());
        assert_eq!(r1.solid_core.linf_radius, None);

        // Both x >= 50 (slack 40) and y >= 50 (slack 10) are false; engine picks x < 50 (r=40).
        let r2 = extract_local_cell(
            &graph,
            &StateInput::default(),
            &config,
            &["wider_and".to_string()],
        )
        .unwrap();
        assert_eq!(r2.walls.len(), 1);
        assert_eq!(r2.solid_core.linf_radius, Some(Rational::from_int(40)));
    }

    #[test]
    fn unresolved_and_outside_scope_prune_policy_walls() {
        let graph = load_fixture("multi-signal-scoring.json");
        let config = LocalCellConfig {
            active_axes: vec![
                "weight_a".to_string(),
                "weight_b".to_string(),
                "weight_c".to_string(),
                "alert_threshold".to_string(),
            ],
            include_param_bounds: true,
        };
        let outputs = vec!["weighted_score".to_string(), "verdict".to_string()];

        // OutsideScope via record_scope=excluded
        let mut st_excl = StateInput::default();
        st_excl
            .circumstances
            .insert("record_scope".to_string(), "excluded".to_string());
        let rep_excl = extract_local_cell(&graph, &st_excl, &config, &outputs).unwrap();
        assert!(matches!(
            rep_excl.outputs["verdict"].value,
            Outcome::OutsideScope(_)
        ));
        assert_eq!(rep_excl.solid_core.policy_linf_radius, None);
        assert_parity_with_eval_point(&graph, &st_excl, &rep_excl, &rep_excl.point, &outputs);

        // Unresolved via signal_a=missing
        let mut st_miss = StateInput::default();
        st_miss.params.insert("signal_a".to_string(), None);
        let rep_miss = extract_local_cell(&graph, &st_miss, &config, &outputs).unwrap();
        assert!(matches!(
            rep_miss.outputs["verdict"].value,
            Outcome::Unresolved(_)
        ));
        assert_eq!(rep_miss.solid_core.policy_linf_radius, None);
        assert_parity_with_eval_point(&graph, &st_miss, &rep_miss, &rep_miss.point, &outputs);
    }

    #[test]
    fn param_bound_enforcement_and_no_param_bounds_override() {
        let graph = load_fixture("multi-signal-scoring.json");
        let mut st = StateInput::default();
        st.params
            .insert("weight_a".to_string(), Some(Rational::from_int(150)));
        let config = LocalCellConfig {
            active_axes: vec!["weight_a".to_string()],
            include_param_bounds: true,
        };
        let err = extract_local_cell(&graph, &st, &config, &["verdict".to_string()]).unwrap_err();
        assert!(matches!(err, CoreError::InvalidRange(_)));

        let unconstrained = LocalCellConfig {
            active_axes: vec!["weight_a".to_string()],
            include_param_bounds: false,
        };
        let ok = extract_local_cell(&graph, &st, &unconstrained, &["verdict".to_string()]).unwrap();
        assert!(ok.walls.iter().all(|w| !w.is_param_bound));
    }

    #[test]
    fn local_cell_json_roundtrips_cleanly() {
        let graph = load_fixture("multi-signal-scoring.json");
        let config = LocalCellConfig {
            active_axes: vec![
                "weight_a".to_string(),
                "weight_b".to_string(),
                "weight_c".to_string(),
                "alert_threshold".to_string(),
            ],
            include_param_bounds: true,
        };
        let rep = extract_local_cell(
            &graph,
            &StateInput::default(),
            &config,
            &["verdict".to_string()],
        )
        .unwrap();
        let text = local_cell_report_json(&rep).to_pretty_string();
        let parsed = graphula_ir::parse_json(&text).expect("valid JSON");
        let JsonValue::Object(map) = parsed else {
            panic!("expected JSON object");
        };
        assert_eq!(
            map.get("schema"),
            Some(&JsonValue::Str(SCHEMA_V1.to_string()))
        );
        assert_eq!(
            map.get("kind"),
            Some(&JsonValue::Str("local_cell".to_string()))
        );
        assert_eq!(map.get("dimension"), Some(&JsonValue::Int(4)));
    }

    fn raw_wall(axis: &str, op: HalfSpaceOp, rhs: i128, node: &str) -> RawWall {
        RawWall {
            coeffs: BTreeMap::from([(axis.to_string(), Rational::from_int(1))]),
            op,
            rhs: Rational::from_int(rhs),
            source: WallSource {
                node: node.to_string(),
                kind: WallKind::Cmp,
                detail: String::new(),
            },
        }
    }

    #[test]
    fn dedup_raw_walls_drops_exact_repeats_and_keeps_first_occurrence_order() {
        let a = raw_wall("x", HalfSpaceOp::Le, 0, "n0");
        let b = raw_wall("y", HalfSpaceOp::Le, 0, "n0");
        // Same plane as `a`, but not an exact duplicate: each must survive, because the final
        // merge still needs the tighter op and the second source.
        let a_strict = raw_wall("x", HalfSpaceOp::Lt, 0, "n0");
        let a_elsewhere = raw_wall("x", HalfSpaceOp::Le, 0, "n1");

        let mut walls = vec![
            b.clone(),
            a.clone(),
            b.clone(),
            a_strict.clone(),
            a.clone(),
            a_elsewhere.clone(),
            b.clone(),
            a_strict.clone(),
        ];
        dedup_raw_walls(&mut walls);
        assert_eq!(walls, vec![b, a.clone(), a_strict, a_elsewhere]);

        let mut single = vec![a.clone()];
        dedup_raw_walls(&mut single);
        assert_eq!(single, vec![a.clone()]);

        let mut repeated = vec![a.clone(), a.clone()];
        dedup_raw_walls(&mut repeated);
        assert_eq!(repeated, vec![a]);

        let mut empty: Vec<RawWall> = Vec::new();
        dedup_raw_walls(&mut empty);
        assert!(empty.is_empty());
    }

    /// Synthetic graph with one comparison (`x >= 0`, in `n0`). Every later node adds the node
    /// before it to itself, so `2^depth` paths lead from `n{depth}` back to that comparison.
    fn doubled_graph(depth: usize) -> FormulaGraph {
        let mut nodes = vec![r#"{
            "id": "n0",
            "expr": {
                "op": "when",
                "label": "sign",
                "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "const", "value": "0"}},
                "then": {"op": "param", "name": "x"},
                "else": {"op": "const", "value": "0"}
            }
        }"#
        .to_string()];
        for k in 1..=depth {
            nodes.push(format!(
                r#"{{"id": "n{}", "expr": {{"op": "add", "lhs": {{"op": "ref", "node": "n{}"}}, "rhs": {{"op": "ref", "node": "n{}"}}}}}}"#,
                k,
                k - 1,
                k - 1
            ));
        }
        let json = format!(
            r#"{{
                "schema": "graphula/v1",
                "id": "doubled-{}",
                "title": "Doubled References",
                "params": [{{"name": "x", "min": "-100", "max": "100", "default": "5"}}],
                "nodes": [{}]
            }}"#,
            depth,
            nodes.join(",")
        );
        FormulaGraph::from_json_str(&json).unwrap()
    }

    /// Synthetic graph with one comparison (`x >= 0`, in `n0`, which names the last of `width`
    /// symbols at the default point). Every later node asks case by case which symbol the node
    /// before it named, so `width^depth` paths lead from `n{depth}` back to that comparison.
    /// The tests raise `width` and keep `depth` small: evaluation recurses once per node on a
    /// reference path, and a test thread has a small stack.
    fn fanned_graph(depth: usize, width: usize) -> FormulaGraph {
        let mut nodes = vec![format!(
            r#"{{
                "id": "n0",
                "expr": {{
                    "op": "when",
                    "label": "sign",
                    "cond": {{"op": "cmp", "cmp": ">=", "lhs": {{"op": "param", "name": "x"}}, "rhs": {{"op": "const", "value": "0"}}}},
                    "then": {{"op": "sym", "value": "s{}"}},
                    "else": {{"op": "sym", "value": "s0"}}
                }}
            }}"#,
            width - 1
        )];
        for k in 1..=depth {
            let cases: Vec<String> = (0..width)
                .map(|i| {
                    format!(
                        r#"{{"name": "s{}", "cond": {{"op": "sym_eq", "expr": {{"op": "ref", "node": "n{}"}}, "value": "s{}"}}, "then": {{"op": "sym", "value": "s{}"}}}}"#,
                        i,
                        k - 1,
                        i,
                        i
                    )
                })
                .collect();
            nodes.push(format!(
                r#"{{"id": "n{}", "expr": {{"op": "first_match", "label": "pick{}", "cases": [{}], "default": {{"op": "sym", "value": "none"}}}}}}"#,
                k,
                k,
                cases.join(",")
            ));
        }
        let json = format!(
            r#"{{
                "schema": "graphula/v1",
                "id": "fanned-{}-{}",
                "title": "Fanned First Match",
                "params": [{{"name": "x", "min": "-100", "max": "100", "default": "5"}}],
                "nodes": [{}]
            }}"#,
            depth,
            width,
            nodes.join(",")
        );
        FormulaGraph::from_json_str(&json).unwrap()
    }

    /// Length of the longest wall list that evaluating `node` at the graph's default point
    /// leaves behind: the list `node` hands on, and the list cached for each node evaluated
    /// on the way. All of them exist before the final merge by canonical plane.
    fn longest_wall_list(graph: &FormulaGraph, node: &str) -> usize {
        let state = StateInput::default();
        let config = LocalCellConfig::default();
        let (_, active_set_axes, point, fixed_params, resolved) =
            resolve_active_axes(graph, &state, &config).unwrap();
        let mut ctx = LocalCtx {
            graph,
            circumstances: &resolved.circumstances,
            set_circumstances: &resolved.set_circumstances,
            active_set_axes: active_set_axes.iter().map(String::as_str).collect(),
            fixed_params: &fixed_params,
            active_point: &point,
            node_values: BTreeMap::new(),
            current_node: "",
        };
        let id = graph.node_def(node).map(|n| n.id.as_str()).unwrap();
        let handed_on = ctx.eval_node(id).unwrap().walls.len();
        ctx.node_values
            .values()
            .map(|v| v.walls.len())
            .fold(handed_on, usize::max)
    }

    /// Extracts `n{depth}` of `graph` and checks it against `eval_point` and against the walls
    /// and solid core of `flat`, the same graph cut down to `n0` alone.
    fn assert_cell_matches_flat(graph: &FormulaGraph, flat: &FormulaGraph, depth: usize) {
        let state = StateInput::default();
        let config = LocalCellConfig::default();
        let outputs = vec![format!("n{}", depth)];
        let report = extract_local_cell(graph, &state, &config, &outputs).unwrap();
        let reference = extract_local_cell(flat, &state, &config, &["n0".to_string()]).unwrap();

        // One comparison wall (`x >= 0`, from `n0`) and the two declared bounds of `x`.
        assert_eq!(report.walls.len(), 3);
        assert_eq!(report.walls, reference.walls);
        assert_eq!(report.solid_core, reference.solid_core);
        assert_eq!(report.solid_core.linf_radius, Some(Rational::from_int(5)));

        assert_parity_with_eval_point(graph, &state, &report, &report.point, &outputs);
        for x in [1i128, 9i128] {
            let pt = BTreeMap::from([("x".to_string(), Rational::from_int(x))]);
            assert!(local_cell_contains(&report, &pt).unwrap());
            assert_parity_with_eval_point(graph, &state, &report, &pt, &outputs);
        }
    }

    #[test]
    fn node_read_twice_hands_on_each_distinct_wall_once() {
        // 2^4 = 16 paths lead from n4 back to the one comparison.
        let depth = 4;
        let graph = doubled_graph(depth);
        assert_eq!(longest_wall_list(&graph, "n4"), 1);
        assert_cell_matches_flat(&graph, &doubled_graph(0), depth);

        // n4 = 2^4 * x on this cell.
        let report = extract_local_cell(
            &graph,
            &StateInput::default(),
            &LocalCellConfig::default(),
            &["n4".to_string()],
        )
        .unwrap();
        assert_eq!(
            report.outputs["n4"].value,
            Outcome::Determined(ScalarValue::Num(Rational::from_int(5 * 16)))
        );
    }

    #[test]
    fn first_match_over_one_node_hands_on_each_distinct_wall_once() {
        // 16^3 = 4096 paths lead from n3 back to the one comparison. This count is checked
        // before the wide extraction below, which would otherwise have to hold
        // 1024^3 = 2^30 walls.
        assert_eq!(longest_wall_list(&fanned_graph(3, 16), "n3"), 1);

        let depth = 3;
        let wide = fanned_graph(depth, 1024);
        assert_cell_matches_flat(&wide, &fanned_graph(0, 1024), depth);

        let report = extract_local_cell(
            &wide,
            &StateInput::default(),
            &LocalCellConfig::default(),
            &["n3".to_string()],
        )
        .unwrap();
        assert_eq!(
            report.outputs["n3"].value,
            Outcome::Determined(ScalarValue::Sym("s1023".to_string()))
        );
    }
}
