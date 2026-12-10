//! Deterministic multi-parameter descent built from exact rational line searches (M9.2 & M9.3).
//!
//! Each step executes a standalone exact 1D line search (`tune_line`) along a fixed rational
//! direction inside the declared parameter box, moving only on strict objective improvement (or
//! from an infeasible start to a feasible interval). When a full cycle of all searched directions
//! finds no improving direction at the current iterate, descent terminates with an explicit
//! directional optimality certificate scoped strictly to the searched directions.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use graphula_ir::{FormulaGraph, JsonValue, Rational, SCHEMA_V1};

use crate::calibrate::{
    box_line_bounds, ensure_categorical_output, tune_line, LabeledRecord, TuneConstraints,
    TuneInterval, TuneObjective,
};
use crate::pwa::CoreError;
use crate::validation::{eval_summary_json, evaluate_held_out_line, EvalSummary};

/// Mandatory scope statement carried by every descent report (M9.3).
pub const DESCENT_SCOPE_LABEL: &str =
    "optimal along the searched directions (not a global optimum over >2 parameters)";

pub const DEFAULT_DESCENT_ITERS: usize = 50;
pub const MAX_DESCENT_ITERS: usize = 1000;
pub const DEFAULT_DESCENT_RESTARTS: usize = 3;
pub const MAX_DESCENT_RESTARTS: usize = 100;

/// Built-in deterministic direction-set presets for `descent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectionPreset {
    /// Canonical unit vectors `e_i` for each parameter (`D` directions).
    Coordinate,
    /// Unit vectors plus all pairwise diagonals `e_i + e_j` and `e_i - e_j` (`D^2` directions).
    CoordinateAndDiagonal,
}

impl DirectionPreset {
    pub fn parse(s: &str) -> Result<Self, CoreError> {
        match s.to_ascii_lowercase().as_str() {
            "coordinate" | "coord" | "axes" => Ok(DirectionPreset::Coordinate),
            "coordinate+diagonal" | "coord+diag" | "diagonals" | "diagonal" => {
                Ok(DirectionPreset::CoordinateAndDiagonal)
            }
            other => Err(CoreError::InvalidInput(format!(
                "unknown directions preset '{}'; expected coordinate or coordinate+diagonal",
                other
            ))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            DirectionPreset::Coordinate => "coordinate",
            DirectionPreset::CoordinateAndDiagonal => "coordinate+diagonal",
        }
    }
}

/// Builds a deterministic fixed direction set over `params` from a preset.
pub fn build_direction_set(
    params: &[String],
    preset: DirectionPreset,
) -> Result<Vec<BTreeMap<String, Rational>>, CoreError> {
    if params.is_empty() {
        return Err(CoreError::InvalidInput(
            "descent requires at least one parameter".to_string(),
        ));
    }
    let mut dirs = Vec::new();
    for p in params {
        dirs.push(BTreeMap::from([(p.clone(), Rational::ONE)]));
    }
    if matches!(preset, DirectionPreset::CoordinateAndDiagonal) {
        let neg_one = Rational::from_int(-1);
        for i in 0..params.len() {
            for j in (i + 1)..params.len() {
                dirs.push(BTreeMap::from([
                    (params[i].clone(), Rational::ONE),
                    (params[j].clone(), Rational::ONE),
                ]));
                dirs.push(BTreeMap::from([
                    (params[i].clone(), Rational::ONE),
                    (params[j].clone(), neg_one),
                ]));
            }
        }
    }
    Ok(dirs)
}

/// Resolves exact box bounds `[lo, hi]` for every parameter in `params`, taking explicit
/// overrides first and falling back to declared `min`/`max` bounds on `graph`.
pub fn resolve_param_bounds(
    graph: &FormulaGraph,
    params: &[String],
    overrides: &BTreeMap<String, (Rational, Rational)>,
) -> Result<BTreeMap<String, (Rational, Rational)>, CoreError> {
    if params.is_empty() {
        return Err(CoreError::InvalidInput(
            "descent requires at least one parameter".to_string(),
        ));
    }
    let mut seen = BTreeSet::new();
    for p in params {
        if !seen.insert(p.as_str()) {
            return Err(CoreError::InvalidInput(format!(
                "duplicate descent parameter '{}'",
                p
            )));
        }
        if graph.param_def(p).is_none() {
            return Err(CoreError::InvalidInput(format!(
                "unknown descent parameter '{}'",
                p
            )));
        }
    }
    for k in overrides.keys() {
        if !seen.contains(k.as_str()) {
            return Err(CoreError::InvalidInput(format!(
                "bounds override '{}' is not in descent params {:?}",
                k, params
            )));
        }
    }
    let mut bounds = BTreeMap::new();
    for p in params {
        let (lo, hi) = if let Some(&(lo, hi)) = overrides.get(p) {
            (lo, hi)
        } else {
            let def = graph.param_def(p).expect("validated above");
            let lo = def.min.ok_or_else(|| {
                CoreError::InvalidInput(format!(
                    "parameter '{}' has no declared min bound (supply --bounds {}=lo:hi)",
                    p, p
                ))
            })?;
            let hi = def.max.ok_or_else(|| {
                CoreError::InvalidInput(format!(
                    "parameter '{}' has no declared max bound (supply --bounds {}=lo:hi)",
                    p, p
                ))
            })?;
            (lo, hi)
        };
        if lo > hi {
            return Err(CoreError::InvalidRange(format!(
                "parameter '{}' min ({}) exceeds max ({})",
                p, lo, hi
            )));
        }
        bounds.insert(p.clone(), (lo, hi));
    }
    Ok(bounds)
}

/// Outcome status of a descent run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DescentStatus {
    /// Every searched direction was checked at the final point and none strictly improved the objective.
    CertifiedDirectionalOptimum,
    /// Iteration limit was reached before completing a full non-improving direction cycle.
    MaxItersReached,
    /// No feasible point was found at the start point or along any searched direction.
    Infeasible,
}

impl DescentStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            DescentStatus::CertifiedDirectionalOptimum => "certified_directional_optimum",
            DescentStatus::MaxItersReached => "max_iters_reached",
            DescentStatus::Infeasible => "infeasible",
        }
    }
}

/// Full configuration for deterministic multi-parameter descent.
#[derive(Debug, Clone)]
pub struct DescentConfig {
    pub params: Vec<String>,
    pub bounds: BTreeMap<String, (Rational, Rational)>,
    pub directions: Vec<BTreeMap<String, Rational>>,
    pub seed: u64,
    pub restarts: usize,
    pub start: Option<BTreeMap<String, Rational>>,
    pub max_iters: usize,
    pub objective: TuneObjective,
    pub fp_cost: Rational,
    pub fn_cost: Rational,
    pub constraints: TuneConstraints,
}

/// One accepted line-search step in a descent trajectory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DescentStep {
    pub step_index: usize,
    pub iter: usize,
    pub direction_index: usize,
    pub direction: BTreeMap<String, Rational>,
    pub from: BTreeMap<String, Rational>,
    pub to: BTreeMap<String, Rational>,
    pub t_lo: Rational,
    pub t_hi: Rational,
    pub t_star: Rational,
    pub interval: TuneInterval,
    pub before: EvalSummary,
    pub after: EvalSummary,
}

/// Verification record for one direction evaluated at a candidate final point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectionCheck {
    pub direction_index: usize,
    pub direction: BTreeMap<String, Rational>,
    pub t_lo: Rational,
    pub t_hi: Rational,
    pub intervals_count: usize,
    pub best_t: Option<Rational>,
    pub best_margin: Option<Rational>,
    pub best_eval: Option<EvalSummary>,
    pub improves_objective: bool,
}

/// Optimality certificate scoped explicitly to the fixed searched direction set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DescentCertificate {
    pub status: DescentStatus,
    pub certified: bool,
    pub scope_label: String,
    pub verified_at: BTreeMap<String, Rational>,
    pub directions_checked: Vec<DirectionCheck>,
}

/// Complete trace of one seeded descent restart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DescentRestart {
    pub restart_index: usize,
    pub start_point: BTreeMap<String, Rational>,
    pub start_eval: EvalSummary,
    pub final_point: BTreeMap<String, Rational>,
    pub final_eval: EvalSummary,
    pub final_feasible: bool,
    pub steps: Vec<DescentStep>,
    pub iters_used: usize,
    pub line_searches: usize,
    pub certificate: DescentCertificate,
}

/// Complete report of deterministic multi-start descent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DescentReport {
    pub graph_id: String,
    pub output: String,
    pub positive_label: String,
    pub objective: TuneObjective,
    pub fp_cost: Rational,
    pub fn_cost: Rational,
    pub constraints: TuneConstraints,
    pub params: Vec<String>,
    pub bounds: BTreeMap<String, (Rational, Rational)>,
    pub directions: Vec<BTreeMap<String, Rational>>,
    pub seed: u64,
    pub restarts_requested: usize,
    pub max_iters: usize,
    pub total_records: usize,
    pub evaluated_records: usize,
    pub skipped_unlabeled: usize,
    pub scope_label: String,
    pub best_restart_index: usize,
    pub final_point: Option<BTreeMap<String, Rational>>,
    pub final_eval: Option<EvalSummary>,
    pub certificate: DescentCertificate,
    pub restarts: Vec<DescentRestart>,
}

/// Pure 64-bit SplitMix64 PRNG (zero floats, deterministic across platforms).
struct SplitMix64(u64);

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

fn eval_metrics_feasible(ev: &EvalSummary, constraints: &TuneConstraints) -> bool {
    let fpr_ok = constraints
        .max_fpr
        .is_none_or(|cap| ev.fpr.is_none_or(|v| v <= cap));
    let prec_ok = constraints
        .min_precision
        .is_none_or(|floor| ev.precision.is_some_and(|v| v >= floor));
    let rec_ok = constraints
        .min_recall
        .is_none_or(|floor| ev.recall.is_some_and(|v| v >= floor));
    fpr_ok && prec_ok && rec_ok
}

/// Compares two `EvalSummary` results on `objective` (`Ordering::Less` means `a` is strictly better).
pub fn compare_objective_eval(
    a: &EvalSummary,
    b: &EvalSummary,
    objective: TuneObjective,
) -> Ordering {
    let opt_desc = |x: Option<Rational>, y: Option<Rational>| match (x, y) {
        (Some(vx), Some(vy)) => vy.cmp(&vx),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    };
    match objective {
        TuneObjective::F1 => opt_desc(a.f1, b.f1),
        TuneObjective::Recall => opt_desc(a.recall, b.recall),
        TuneObjective::Precision => opt_desc(a.precision, b.precision),
        TuneObjective::Accuracy => opt_desc(a.accuracy, b.accuracy),
        TuneObjective::Cost => a.weighted_cost.cmp(&b.weighted_cost),
    }
}

fn seeded_start_point(
    rng: &mut SplitMix64,
    params: &[String],
    bounds: &BTreeMap<String, (Rational, Rational)>,
) -> Result<BTreeMap<String, Rational>, CoreError> {
    let mut pt = BTreeMap::new();
    for p in params {
        let (lo, hi) = bounds[p];
        let span = hi.checked_sub(lo)?;
        let k = (rng.next_u64() % 101) as i128;
        let frac = Rational::new(k, 100)?;
        let val = lo.checked_add(span.checked_mul(frac)?)?;
        pt.insert(p.clone(), val);
    }
    Ok(pt)
}

fn validate_config(
    graph: &FormulaGraph,
    config: &DescentConfig,
    output: &str,
) -> Result<Vec<BTreeMap<String, Rational>>, CoreError> {
    if config.params.is_empty() {
        return Err(CoreError::InvalidInput(
            "descent requires at least one parameter".to_string(),
        ));
    }
    if config.restarts == 0 || config.restarts > MAX_DESCENT_RESTARTS {
        return Err(CoreError::InvalidInput(format!(
            "descent restarts must be in 1..={}, got {}",
            MAX_DESCENT_RESTARTS, config.restarts
        )));
    }
    if config.max_iters == 0 || config.max_iters > MAX_DESCENT_ITERS {
        return Err(CoreError::InvalidInput(format!(
            "descent max_iters must be in 1..={}, got {}",
            MAX_DESCENT_ITERS, config.max_iters
        )));
    }
    if config.fp_cost.is_negative() || config.fn_cost.is_negative() {
        return Err(CoreError::InvalidInput(
            "fp_cost and fn_cost must be non-negative".to_string(),
        ));
    }
    if let Some(floor) = config.constraints.min_margin {
        if floor.is_negative() {
            return Err(CoreError::InvalidInput(
                "min_margin must be non-negative".to_string(),
            ));
        }
    }
    ensure_categorical_output(graph, output)?;

    let mut param_set = BTreeSet::new();
    for p in &config.params {
        if !param_set.insert(p.as_str()) {
            return Err(CoreError::InvalidInput(format!(
                "duplicate descent parameter '{}'",
                p
            )));
        }
        if graph.param_def(p).is_none() {
            return Err(CoreError::InvalidInput(format!(
                "unknown descent parameter '{}'",
                p
            )));
        }
        let &(lo, hi) = config.bounds.get(p).ok_or_else(|| {
            CoreError::InvalidInput(format!("missing box bounds for descent parameter '{}'", p))
        })?;
        if lo > hi {
            return Err(CoreError::InvalidRange(format!(
                "parameter '{}' min ({}) exceeds max ({})",
                p, lo, hi
            )));
        }
    }
    for k in config.bounds.keys() {
        if !param_set.contains(k.as_str()) {
            return Err(CoreError::InvalidInput(format!(
                "bounds entry '{}' is not in descent params",
                k
            )));
        }
    }

    if config.directions.is_empty() {
        return Err(CoreError::InvalidInput(
            "descent requires at least one search direction".to_string(),
        ));
    }
    let mut normalized_dirs = Vec::with_capacity(config.directions.len());
    for (idx, dir) in config.directions.iter().enumerate() {
        let mut active = BTreeMap::new();
        for (k, &d) in dir {
            if !param_set.contains(k.as_str()) {
                return Err(CoreError::InvalidInput(format!(
                    "direction #{} references parameter '{}' outside descent params",
                    idx, k
                )));
            }
            if !d.is_zero() {
                active.insert(k.clone(), d);
            }
        }
        if active.is_empty() {
            return Err(CoreError::InvalidInput(format!(
                "direction #{} must have at least one non-zero component",
                idx
            )));
        }
        normalized_dirs.push(active);
    }

    if let Some(start) = &config.start {
        for k in start.keys() {
            if !param_set.contains(k.as_str()) {
                return Err(CoreError::InvalidInput(format!(
                    "start parameter '{}' is not in descent params",
                    k
                )));
            }
        }
        for p in &config.params {
            let val = match start.get(p) {
                Some(&v) => v,
                None => graph.param_def(p).and_then(|d| d.default).ok_or_else(|| {
                    CoreError::InvalidInput(format!(
                        "missing start value for '{}' (no default declared)",
                        p
                    ))
                })?,
            };
            let (lo, hi) = config.bounds[p];
            if val < lo || val > hi {
                return Err(CoreError::InvalidRange(format!(
                    "start value '{}' = {} lies outside bounds [{}, {}]",
                    p, val, lo, hi
                )));
            }
        }
    }

    Ok(normalized_dirs)
}

fn resolve_explicit_start(
    graph: &FormulaGraph,
    params: &[String],
    start: &BTreeMap<String, Rational>,
) -> BTreeMap<String, Rational> {
    let mut out = BTreeMap::new();
    for p in params {
        let val = start.get(p).copied().unwrap_or_else(|| {
            graph
                .param_def(p)
                .and_then(|d| d.default)
                .expect("validated")
        });
        out.insert(p.clone(), val);
    }
    out
}

/// Runs deterministic multi-start descent built strictly from exact 1D rational line searches.
///
/// Each accepted step equals running a standalone `tune_line` from `step.from` along
/// `step.direction` over `[step.t_lo, step.t_hi]`. Terminates when a full cycle of all searched
/// directions yields no strict improvement (issuing a verified directional optimality certificate),
/// when no feasible interval exists along any direction from the start, or when `max_iters` is hit.
pub fn descent(
    graph: &FormulaGraph,
    records: &[LabeledRecord],
    output: &str,
    positive_label: &str,
    config: &DescentConfig,
) -> Result<DescentReport, CoreError> {
    let directions = validate_config(graph, config, output)?;
    let evaluated_records = records
        .iter()
        .filter(|r| r.expected.contains_key(output))
        .count();
    let skipped_unlabeled = records.len() - evaluated_records;

    let mut rng = SplitMix64::new(config.seed);
    let mut restarts = Vec::with_capacity(config.restarts);

    for restart_index in 0..config.restarts {
        let start_point = if restart_index == 0 {
            if let Some(explicit) = &config.start {
                resolve_explicit_start(graph, &config.params, explicit)
            } else {
                seeded_start_point(&mut rng, &config.params, &config.bounds)?
            }
        } else {
            seeded_start_point(&mut rng, &config.params, &config.bounds)?
        };

        let start_eval = evaluate_held_out_line(
            graph,
            &start_point,
            records,
            output,
            positive_label,
            config.fp_cost,
            config.fn_cost,
        )?;
        let mut current_point = start_point.clone();
        let mut current_eval = start_eval.clone();
        let mut current_feasible = config.constraints.min_margin.is_none()
            && eval_metrics_feasible(&current_eval, &config.constraints);

        let mut steps = Vec::new();
        let mut checks: Vec<Option<DirectionCheck>> = vec![None; directions.len()];
        let mut consecutive_no_improve = 0usize;
        let mut iters_used = 0usize;
        let mut line_searches = 0usize;
        let mut certified = false;
        let mut exhausted_infeasible = false;

        'outer: for iter in 0..config.max_iters {
            iters_used = iter + 1;
            for (dir_idx, dir) in directions.iter().enumerate() {
                let (t_lo, t_hi) = box_line_bounds(&current_point, dir, &config.bounds)?;
                let line_res = tune_line(
                    graph,
                    &current_point,
                    dir,
                    t_lo,
                    t_hi,
                    records,
                    output,
                    positive_label,
                    config.objective,
                    config.fp_cost,
                    config.fn_cost,
                    &config.constraints,
                )?;
                line_searches += 1;

                let cand_eval = match &line_res.report.best {
                    Some(b) => Some(EvalSummary::from_counts(
                        b.tp,
                        b.fp,
                        b.tn,
                        b.fn_count,
                        b.unresolved,
                        b.outside_scope,
                        config.fp_cost,
                        config.fn_cost,
                    )?),
                    None => None,
                };
                let improves = match (&line_res.report.best, &cand_eval) {
                    (Some(_), Some(ce)) => {
                        !current_feasible
                            || compare_objective_eval(ce, &current_eval, config.objective)
                                == Ordering::Less
                    }
                    _ => false,
                };

                if improves {
                    let best_iv = line_res.report.best.expect("improves implies best is Some");
                    let next_point = line_res
                        .best_point
                        .expect("improves implies best_point is Some");
                    let next_eval = cand_eval.expect("improves implies cand_eval is Some");
                    steps.push(DescentStep {
                        step_index: steps.len(),
                        iter,
                        direction_index: dir_idx,
                        direction: line_res.direction,
                        from: current_point,
                        to: next_point.clone(),
                        t_lo,
                        t_hi,
                        t_star: best_iv.witness,
                        interval: best_iv,
                        before: current_eval,
                        after: next_eval.clone(),
                    });
                    current_point = next_point;
                    current_eval = next_eval;
                    current_feasible = true;
                    consecutive_no_improve = 0;
                    checks.fill(None);
                } else {
                    checks[dir_idx] = Some(DirectionCheck {
                        direction_index: dir_idx,
                        direction: line_res.direction,
                        t_lo,
                        t_hi,
                        intervals_count: line_res.report.intervals.len(),
                        best_t: line_res.report.best.as_ref().map(|b| b.witness),
                        best_margin: line_res.report.best.as_ref().map(|b| b.margin),
                        best_eval: cand_eval,
                        improves_objective: false,
                    });
                    consecutive_no_improve += 1;
                    if consecutive_no_improve == directions.len() {
                        if current_feasible {
                            certified = true;
                        } else {
                            exhausted_infeasible = true;
                        }
                        break 'outer;
                    }
                }
            }
        }

        let status = if certified {
            DescentStatus::CertifiedDirectionalOptimum
        } else if !current_feasible || exhausted_infeasible {
            DescentStatus::Infeasible
        } else {
            DescentStatus::MaxItersReached
        };
        let directions_checked: Vec<DirectionCheck> = checks.into_iter().flatten().collect();

        let certificate = DescentCertificate {
            status,
            certified,
            scope_label: DESCENT_SCOPE_LABEL.to_string(),
            verified_at: current_point.clone(),
            directions_checked,
        };
        restarts.push(DescentRestart {
            restart_index,
            start_point,
            start_eval,
            final_point: current_point,
            final_eval: current_eval,
            final_feasible: current_feasible,
            steps,
            iters_used,
            line_searches,
            certificate,
        });
    }

    let best_restart_index = (0..restarts.len())
        .min_by(|&a, &b| compare_restarts(&restarts[a], &restarts[b], config.objective))
        .expect("restarts >= 1");
    let winner = &restarts[best_restart_index];
    let (final_point, final_eval) = if winner.final_feasible {
        (
            Some(winner.final_point.clone()),
            Some(winner.final_eval.clone()),
        )
    } else {
        (None, None)
    };
    let certificate = winner.certificate.clone();

    Ok(DescentReport {
        graph_id: graph.id.clone(),
        output: output.to_string(),
        positive_label: positive_label.to_string(),
        objective: config.objective,
        fp_cost: config.fp_cost,
        fn_cost: config.fn_cost,
        constraints: config.constraints.clone(),
        params: config.params.clone(),
        bounds: config.bounds.clone(),
        directions,
        seed: config.seed,
        restarts_requested: config.restarts,
        max_iters: config.max_iters,
        total_records: records.len(),
        evaluated_records,
        skipped_unlabeled,
        scope_label: DESCENT_SCOPE_LABEL.to_string(),
        best_restart_index,
        final_point,
        final_eval,
        certificate,
        restarts,
    })
}

fn compare_restarts(a: &DescentRestart, b: &DescentRestart, objective: TuneObjective) -> Ordering {
    b.final_feasible
        .cmp(&a.final_feasible)
        .then_with(|| compare_objective_eval(&a.final_eval, &b.final_eval, objective))
        .then_with(|| b.certificate.certified.cmp(&a.certificate.certified))
        .then_with(|| a.final_eval.fp.cmp(&b.final_eval.fp))
        .then_with(|| b.final_eval.tp.cmp(&a.final_eval.tp))
        .then_with(|| a.restart_index.cmp(&b.restart_index))
}

// --- Canonical JSON Serialization ---

pub fn point_map_json(pt: &BTreeMap<String, Rational>) -> JsonValue {
    let mut m = BTreeMap::new();
    for (k, v) in pt {
        m.insert(k.clone(), JsonValue::Str(v.to_exact_string()));
    }
    JsonValue::Object(m)
}

fn opt_rat_json(v: Option<Rational>) -> JsonValue {
    match v {
        Some(r) => JsonValue::Str(r.to_exact_string()),
        None => JsonValue::Null,
    }
}

fn direction_check_json(c: &DirectionCheck) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert(
        "direction_index".to_string(),
        JsonValue::Int(c.direction_index as i128),
    );
    m.insert("direction".to_string(), point_map_json(&c.direction));
    m.insert("t_lo".to_string(), JsonValue::Str(c.t_lo.to_exact_string()));
    m.insert("t_hi".to_string(), JsonValue::Str(c.t_hi.to_exact_string()));
    m.insert(
        "intervals_count".to_string(),
        JsonValue::Int(c.intervals_count as i128),
    );
    m.insert("best_t".to_string(), opt_rat_json(c.best_t));
    m.insert("best_margin".to_string(), opt_rat_json(c.best_margin));
    m.insert(
        "best_eval".to_string(),
        match &c.best_eval {
            Some(ev) => eval_summary_json(ev),
            None => JsonValue::Null,
        },
    );
    m.insert(
        "improves_objective".to_string(),
        JsonValue::Bool(c.improves_objective),
    );
    JsonValue::Object(m)
}

fn certificate_json(cert: &DescentCertificate) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert(
        "status".to_string(),
        JsonValue::Str(cert.status.as_str().to_string()),
    );
    m.insert("certified".to_string(), JsonValue::Bool(cert.certified));
    m.insert(
        "scope_label".to_string(),
        JsonValue::Str(cert.scope_label.clone()),
    );
    m.insert("verified_at".to_string(), point_map_json(&cert.verified_at));
    m.insert(
        "directions_checked".to_string(),
        JsonValue::Array(
            cert.directions_checked
                .iter()
                .map(direction_check_json)
                .collect(),
        ),
    );
    JsonValue::Object(m)
}

fn descent_step_json(s: &DescentStep) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert(
        "step_index".to_string(),
        JsonValue::Int(s.step_index as i128),
    );
    m.insert("iter".to_string(), JsonValue::Int(s.iter as i128));
    m.insert(
        "direction_index".to_string(),
        JsonValue::Int(s.direction_index as i128),
    );
    m.insert("direction".to_string(), point_map_json(&s.direction));
    m.insert("from".to_string(), point_map_json(&s.from));
    m.insert("to".to_string(), point_map_json(&s.to));
    m.insert("t_lo".to_string(), JsonValue::Str(s.t_lo.to_exact_string()));
    m.insert("t_hi".to_string(), JsonValue::Str(s.t_hi.to_exact_string()));
    m.insert(
        "t_star".to_string(),
        JsonValue::Str(s.t_star.to_exact_string()),
    );
    m.insert(
        "interval".to_string(),
        JsonValue::Str(s.interval.interval.to_notation()),
    );
    m.insert(
        "margin".to_string(),
        JsonValue::Str(s.interval.margin.to_exact_string()),
    );
    m.insert("before".to_string(), eval_summary_json(&s.before));
    m.insert("after".to_string(), eval_summary_json(&s.after));
    JsonValue::Object(m)
}

fn restart_json(r: &DescentRestart) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert(
        "restart_index".to_string(),
        JsonValue::Int(r.restart_index as i128),
    );
    m.insert("start_point".to_string(), point_map_json(&r.start_point));
    m.insert("start_eval".to_string(), eval_summary_json(&r.start_eval));
    m.insert("final_point".to_string(), point_map_json(&r.final_point));
    m.insert("final_eval".to_string(), eval_summary_json(&r.final_eval));
    m.insert(
        "final_feasible".to_string(),
        JsonValue::Bool(r.final_feasible),
    );
    m.insert(
        "iters_used".to_string(),
        JsonValue::Int(r.iters_used as i128),
    );
    m.insert(
        "line_searches".to_string(),
        JsonValue::Int(r.line_searches as i128),
    );
    m.insert(
        "steps".to_string(),
        JsonValue::Array(r.steps.iter().map(descent_step_json).collect()),
    );
    m.insert("certificate".to_string(), certificate_json(&r.certificate));
    JsonValue::Object(m)
}

/// Canonical JSON serialization shared by CLI and C/WASM FFI.
pub fn descent_report_json(
    report: &DescentReport,
    held_out: Option<Option<&EvalSummary>>,
) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    m.insert(
        "graph_id".to_string(),
        JsonValue::Str(report.graph_id.clone()),
    );
    m.insert("output".to_string(), JsonValue::Str(report.output.clone()));
    m.insert(
        "positive_label".to_string(),
        JsonValue::Str(report.positive_label.clone()),
    );
    m.insert(
        "objective".to_string(),
        JsonValue::Str(report.objective.as_str().to_string()),
    );
    m.insert(
        "fp_cost".to_string(),
        JsonValue::Str(report.fp_cost.to_exact_string()),
    );
    m.insert(
        "fn_cost".to_string(),
        JsonValue::Str(report.fn_cost.to_exact_string()),
    );
    m.insert(
        "params".to_string(),
        JsonValue::Array(
            report
                .params
                .iter()
                .map(|p| JsonValue::Str(p.clone()))
                .collect(),
        ),
    );
    let mut bounds_map = BTreeMap::new();
    for (k, (lo, hi)) in &report.bounds {
        let mut bm = BTreeMap::new();
        bm.insert("min".to_string(), JsonValue::Str(lo.to_exact_string()));
        bm.insert("max".to_string(), JsonValue::Str(hi.to_exact_string()));
        bounds_map.insert(k.clone(), JsonValue::Object(bm));
    }
    m.insert("bounds".to_string(), JsonValue::Object(bounds_map));
    m.insert(
        "directions".to_string(),
        JsonValue::Array(report.directions.iter().map(point_map_json).collect()),
    );
    m.insert("seed".to_string(), JsonValue::Int(report.seed as i128));
    m.insert(
        "restarts_requested".to_string(),
        JsonValue::Int(report.restarts_requested as i128),
    );
    m.insert(
        "max_iters".to_string(),
        JsonValue::Int(report.max_iters as i128),
    );
    m.insert(
        "total_records".to_string(),
        JsonValue::Int(report.total_records as i128),
    );
    m.insert(
        "evaluated_records".to_string(),
        JsonValue::Int(report.evaluated_records as i128),
    );
    m.insert(
        "skipped_unlabeled".to_string(),
        JsonValue::Int(report.skipped_unlabeled as i128),
    );
    m.insert(
        "scope_label".to_string(),
        JsonValue::Str(report.scope_label.clone()),
    );
    m.insert(
        "best_restart_index".to_string(),
        JsonValue::Int(report.best_restart_index as i128),
    );
    m.insert(
        "final_point".to_string(),
        match &report.final_point {
            Some(pt) => point_map_json(pt),
            None => JsonValue::Null,
        },
    );
    m.insert(
        "final_eval".to_string(),
        match &report.final_eval {
            Some(ev) => eval_summary_json(ev),
            None => JsonValue::Null,
        },
    );
    m.insert(
        "certificate".to_string(),
        certificate_json(&report.certificate),
    );
    m.insert(
        "restarts".to_string(),
        JsonValue::Array(report.restarts.iter().map(restart_json).collect()),
    );
    if let Some(ho) = held_out {
        m.insert(
            "held_out".to_string(),
            match ho {
                Some(s) => eval_summary_json(s),
                None => JsonValue::Null,
            },
        );
    }
    JsonValue::Object(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calibrate::{ExpectedValue, LabeledRecord};
    use crate::engine::StateInput;

    fn four_param_graph() -> FormulaGraph {
        let json = r#"{
            "schema": "graphula/v1",
            "id": "four-param-unit",
            "title": "Four Parameter Unit Graph",
            "params": [
                {"name": "signal_a", "unit": "score", "default": "0"},
                {"name": "signal_b", "unit": "score", "default": "0"},
                {"name": "signal_c", "unit": "score", "default": "0"},
                {"name": "weight_a", "unit": "pct", "min": "0", "max": "100", "default": "50"},
                {"name": "weight_b", "unit": "pct", "min": "0", "max": "100", "default": "50"},
                {"name": "weight_c", "unit": "pct", "min": "0", "max": "100", "default": "50"},
                {"name": "threshold", "unit": "score", "min": "0", "max": "100", "default": "50"}
            ],
            "circumstances": [],
            "nodes": [
                {
                    "id": "score",
                    "expr": {
                        "op": "scale",
                        "factor": "1/100",
                        "expr": {
                            "op": "add",
                            "lhs": {
                                "op": "add",
                                "lhs": {"op": "mul", "lhs": {"op": "param", "name": "weight_a"}, "rhs": {"op": "param", "name": "signal_a"}},
                                "rhs": {"op": "mul", "lhs": {"op": "param", "name": "weight_b"}, "rhs": {"op": "param", "name": "signal_b"}}
                            },
                            "rhs": {"op": "mul", "lhs": {"op": "param", "name": "weight_c"}, "rhs": {"op": "param", "name": "signal_c"}}
                        }
                    }
                },
                {
                    "id": "verdict",
                    "expr": {
                        "op": "when",
                        "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "ref", "node": "score"}, "rhs": {"op": "param", "name": "threshold"}},
                        "then": {"op": "sym", "value": "alert"},
                        "else": {"op": "sym", "value": "clear"}
                    }
                }
            ]
        }"#;
        FormulaGraph::from_json_str(json).unwrap()
    }

    fn mk_rec(id: &str, a: i128, b: i128, c: i128, label: &str) -> LabeledRecord {
        let mut state = StateInput::default();
        state
            .params
            .insert("signal_a".to_string(), Some(Rational::from_int(a)));
        state
            .params
            .insert("signal_b".to_string(), Some(Rational::from_int(b)));
        state
            .params
            .insert("signal_c".to_string(), Some(Rational::from_int(c)));
        let mut expected = BTreeMap::new();
        expected.insert("verdict".to_string(), ExpectedValue::Sym(label.to_string()));
        LabeledRecord {
            id: id.to_string(),
            state,
            expected,
        }
    }

    #[test]
    fn descent_steps_match_standalone_line_search_and_certificate_holds() {
        let g = four_param_graph();
        // True rule roughly separates where 0.6*a + 0.3*b + 0.1*c >= 45
        let records = vec![
            mk_rec("r1", 80, 20, 10, "alert"),
            mk_rec("r2", 70, 50, 20, "alert"),
            mk_rec("r3", 40, 80, 40, "alert"),
            mk_rec("r4", 90, 10, 0, "alert"),
            mk_rec("r5", 20, 90, 90, "clear"),
            mk_rec("r6", 10, 70, 80, "clear"),
            mk_rec("r7", 30, 40, 60, "clear"),
            mk_rec("r8", 50, 10, 20, "clear"),
        ];
        let params = vec![
            "weight_a".to_string(),
            "weight_b".to_string(),
            "weight_c".to_string(),
            "threshold".to_string(),
        ];
        let bounds = resolve_param_bounds(&g, &params, &BTreeMap::new()).unwrap();
        let directions =
            build_direction_set(&params, DirectionPreset::CoordinateAndDiagonal).unwrap();
        let cfg = DescentConfig {
            params,
            bounds: bounds.clone(),
            directions: directions.clone(),
            seed: 42,
            restarts: 2,
            start: None,
            max_iters: 20,
            objective: TuneObjective::F1,
            fp_cost: Rational::ONE,
            fn_cost: Rational::ONE,
            constraints: TuneConstraints::default(),
        };

        let rep1 = descent(&g, &records, "verdict", "alert", &cfg).unwrap();
        let rep2 = descent(&g, &records, "verdict", "alert", &cfg).unwrap();
        // Same seed yields byte-identical report and path.
        assert_eq!(rep1, rep2);
        assert!(rep1.certificate.certified);
        assert_eq!(
            rep1.certificate.status,
            DescentStatus::CertifiedDirectionalOptimum
        );
        assert!(rep1
            .scope_label
            .contains("optimal along the searched directions"));
        assert_eq!(rep1.certificate.directions_checked.len(), directions.len());

        // Every accepted step across every restart must equal a standalone tune_line.
        let mut total_steps = 0usize;
        for restart in &rep1.restarts {
            for step in &restart.steps {
                total_steps += 1;
                let (t_lo, t_hi) = box_line_bounds(&step.from, &step.direction, &bounds).unwrap();
                assert_eq!((t_lo, t_hi), (step.t_lo, step.t_hi));
                let standalone = tune_line(
                    &g,
                    &step.from,
                    &step.direction,
                    t_lo,
                    t_hi,
                    &records,
                    "verdict",
                    "alert",
                    cfg.objective,
                    cfg.fp_cost,
                    cfg.fn_cost,
                    &cfg.constraints,
                )
                .unwrap();
                assert_eq!(standalone.best_point.as_ref().unwrap(), &step.to);
                assert_eq!(standalone.report.best.as_ref().unwrap(), &step.interval);
            }
        }
        assert!(
            total_steps > 0,
            "expected at least one improving descent step"
        );

        // Independently re-verify the directional optimality certificate at final_point.
        let final_pt = rep1.final_point.as_ref().unwrap();
        let final_ev = rep1.final_eval.as_ref().unwrap();
        for dir in &directions {
            let (t_lo, t_hi) = box_line_bounds(final_pt, dir, &bounds).unwrap();
            let check = tune_line(
                &g,
                final_pt,
                dir,
                t_lo,
                t_hi,
                &records,
                "verdict",
                "alert",
                cfg.objective,
                cfg.fp_cost,
                cfg.fn_cost,
                &cfg.constraints,
            )
            .unwrap();
            if let Some(best_iv) = check.report.best {
                let best_ev = EvalSummary::from_counts(
                    best_iv.tp,
                    best_iv.fp,
                    best_iv.tn,
                    best_iv.fn_count,
                    best_iv.unresolved,
                    best_iv.outside_scope,
                    cfg.fp_cost,
                    cfg.fn_cost,
                )
                .unwrap();
                assert_ne!(
                    compare_objective_eval(&best_ev, final_ev, cfg.objective),
                    Ordering::Less,
                    "direction {:?} improved final point!",
                    dir
                );
            }
        }
    }

    #[test]
    fn descent_reports_infeasible_and_max_iters_honestly() {
        let g = four_param_graph();
        let records = vec![
            mk_rec("r1", 80, 20, 10, "alert"),
            mk_rec("r2", 10, 10, 10, "clear"),
        ];
        let params = vec!["weight_a".to_string(), "threshold".to_string()];
        let bounds = resolve_param_bounds(&g, &params, &BTreeMap::new()).unwrap();
        let directions = build_direction_set(&params, DirectionPreset::Coordinate).unwrap();

        // Impossible min_margin > 1/2 yields Infeasible with certified = false.
        let infeasible_constraints = TuneConstraints {
            min_margin: Some(Rational::new(3, 4).unwrap()),
            ..TuneConstraints::default()
        };
        let cfg = DescentConfig {
            params: params.clone(),
            bounds: bounds.clone(),
            directions: directions.clone(),
            seed: 7,
            restarts: 1,
            start: None,
            max_iters: 10,
            objective: TuneObjective::F1,
            fp_cost: Rational::ONE,
            fn_cost: Rational::ONE,
            constraints: infeasible_constraints,
        };
        let rep = descent(&g, &records, "verdict", "alert", &cfg).unwrap();
        assert_eq!(rep.certificate.status, DescentStatus::Infeasible);
        assert!(!rep.certificate.certified);
        assert!(rep.final_point.is_none());

        // Capping max_iters=1 when a step happens in cycle 0 must honestly report MaxItersReached
        // (not certified) because direction 0 was not re-verified at the updated point.
        let bad_start = BTreeMap::from([
            ("weight_a".to_string(), Rational::from_int(0)),
            ("threshold".to_string(), Rational::from_int(90)),
        ]);
        let capped_cfg = DescentConfig {
            params,
            bounds,
            directions,
            seed: 0,
            restarts: 1,
            start: Some(bad_start),
            max_iters: 1,
            objective: TuneObjective::F1,
            fp_cost: Rational::ONE,
            fn_cost: Rational::ONE,
            constraints: TuneConstraints::default(),
        };
        let capped = descent(&g, &records, "verdict", "alert", &capped_cfg).unwrap();
        assert_eq!(capped.certificate.status, DescentStatus::MaxItersReached);
        assert!(!capped.certificate.certified);
        assert!(capped.final_point.is_some());
    }
}
