use std::collections::{BTreeMap, BTreeSet};

use graphula_ir::{CircumstanceKind, FormulaGraph, JsonValue, Outcome, Rational, SCHEMA_V1};

use crate::analysis::BatchRecord;
#[cfg(test)]
use crate::engine::eval_point;
use crate::engine::{discretize_1d, select_outputs, Regime};
use crate::pwa::{CellFormula, CoreError, Interval, ScalarValue};
use crate::set_axis::{find_nearest_set_flips_for_omission, format_set_exact};

/// Whether an audited omitted/assumed input is a numeric parameter or a discrete circumstance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum OmissionInputKind {
    Param,
    Circumstance,
}

impl OmissionInputKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            OmissionInputKind::Param => "param",
            OmissionInputKind::Circumstance => "circumstance",
        }
    }
}

/// How an audited input entered the record's base evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum OmissionSource {
    /// Omitted from the record and filled from the graph's declared default.
    AbsentDefault,
    /// Explicitly null, omitted with no default, or omitted under `--strict-missing`.
    ExplicitMissing,
    /// Explicitly supplied in the record with a value equal to the graph's declared default.
    EqualsDefault,
}

impl OmissionSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            OmissionSource::AbsentDefault => "absent_default",
            OmissionSource::ExplicitMissing => "explicit_missing",
            OmissionSource::EqualsDefault => "equals_default",
        }
    }
}

/// Which counterfactual probe revealed an output change for an audited input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum OmissionProbeKind {
    Unresolved,
    Alternative,
    BoundMin,
    BoundMax,
    NearestFlip,
}

impl OmissionProbeKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            OmissionProbeKind::Unresolved => "unresolved",
            OmissionProbeKind::Alternative => "alternative",
            OmissionProbeKind::BoundMin => "bound_min",
            OmissionProbeKind::BoundMax => "bound_max",
            OmissionProbeKind::NearestFlip => "nearest_flip",
        }
    }
}

/// Configuration for `audit_omissions`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OmissionConfig {
    /// When true, audit only inputs absent or explicitly null in the record, skipping inputs
    /// explicitly stated with a value equal to the declared default.
    pub absent_only: bool,
    /// When true, treat all omitted inputs across the audit as missing (`unresolved`) instead of
    /// falling back to declared defaults, and preserve `strict_missing: true` even on empty batches.
    pub strict_missing: bool,
}

/// One output change triggered by probing an omitted or default-valued input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OmissionChange {
    pub record: String,
    pub input: String,
    pub input_kind: OmissionInputKind,
    pub source: OmissionSource,
    pub assumed: Option<String>,
    pub probe: OmissionProbeKind,
    pub probe_value: Option<String>,
    pub witness_value: Option<String>,
    pub flip_distance: Option<Rational>,
    pub attained: Option<bool>,
    pub output: String,
    pub from: Outcome<ScalarValue>,
    pub to: Outcome<ScalarValue>,
}

/// An audited input whose continuous domain could not be proven invariant (fail-closed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnprovenInput {
    pub input: String,
    pub input_kind: OmissionInputKind,
    pub source: OmissionSource,
    pub assumed: Option<String>,
    pub reason: String,
}

/// Per-record omission audit breakdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OmissionRecordReport {
    pub record: String,
    pub base_outputs: BTreeMap<String, Outcome<ScalarValue>>,
    pub audited_inputs: Vec<String>,
    pub safe_inputs: Vec<String>,
    pub sensitive_inputs: Vec<String>,
    pub unproven_inputs: Vec<UnprovenInput>,
    pub changes: Vec<OmissionChange>,
}

/// Full omission audit report across a batch of records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OmissionsReport {
    pub graph_id: String,
    pub outputs: Vec<String>,
    pub absent_only: bool,
    pub strict_missing: bool,
    pub total_records: usize,
    pub records_with_changes: usize,
    pub records_with_unproven: usize,
    pub total_changes: usize,
    pub changes: Vec<OmissionChange>,
    pub items: Vec<OmissionRecordReport>,
}

impl OmissionsReport {
    /// True when at least one audited input changed an output or could not be proven safe.
    pub fn has_unsafe_assumptions(&self) -> bool {
        self.records_with_changes > 0 || self.records_with_unproven > 0
    }
}

fn interval_distance_to_point(
    iv: &Interval,
    cur: Rational,
) -> Result<(Rational, Rational, bool), CoreError> {
    if cur < iv.lo {
        Ok((iv.lo, iv.lo.checked_sub(cur)?, iv.lo_inc))
    } else if cur > iv.hi {
        Ok((iv.hi, cur.checked_sub(iv.hi)?, iv.hi_inc))
    } else if iv.contains(cur) {
        Ok((cur, Rational::ZERO, true))
    } else {
        // cur sits on an excluded endpoint (e.g. cur == iv.lo with !lo_inc)
        Ok((cur, Rational::ZERO, false))
    }
}

fn regime_matches_base_identically(
    reg: &Regime,
    oid: &str,
    base_out: &Outcome<ScalarValue>,
) -> bool {
    let Some(ro) = reg.outputs.get(oid) else {
        return false;
    };
    if reg.interval.is_point() {
        return ro.at_lo == *base_out;
    }
    match (&ro.formula, base_out) {
        (Outcome::Determined(CellFormula::Num(aff)), Outcome::Determined(ScalarValue::Num(b))) => {
            aff.slope.is_zero() && aff.intercept == *b
        }
        (Outcome::Determined(CellFormula::Sym(s)), Outcome::Determined(ScalarValue::Sym(b))) => {
            s == b
        }
        (Outcome::Determined(CellFormula::Set(s)), Outcome::Determined(ScalarValue::Set(b))) => {
            s == b
        }
        (Outcome::Unresolved(a), Outcome::Unresolved(b)) => a == b,
        (Outcome::OutsideScope(a), Outcome::OutsideScope(b)) => a == b,
        _ => false,
    }
}

fn pick_interior_witness_avoiding(
    iv: &Interval,
    avoid: Rational,
) -> Result<Option<Rational>, CoreError> {
    if iv.is_point() || iv.lo >= iv.hi {
        return Ok(None);
    }
    let mid = iv.midpoint()?;
    if mid != avoid && iv.contains(mid) {
        return Ok(Some(mid));
    }
    let two = Rational::from_int(2);
    let upper_mid = mid.checked_add(iv.hi)?.checked_div(two)?;
    if upper_mid != avoid && iv.contains(upper_mid) {
        return Ok(Some(upper_mid));
    }
    let lower_mid = iv.lo.checked_add(mid)?.checked_div(two)?;
    if lower_mid != avoid && iv.contains(lower_mid) {
        return Ok(Some(lower_mid));
    }
    Ok(None)
}

struct SafeCandidate {
    name: String,
    kind: OmissionInputKind,
    source: OmissionSource,
    assumed: Option<String>,
}

/// Audits omitted, missing, and default-valued inputs across `records` against `graph`.
///
/// For each record and each audited input (one input varied at a time while other inputs remain
/// at the record's base state):
/// 1. Re-evaluates with the input explicitly `unresolved`.
/// 2. For circumstances: re-evaluates at every alternative declared value.
/// 3. For parameters: checks declared bounds and runs an exact 1D sweep across `[min, max]`
///    (when bounded and affine) to find the nearest flipping regime.
/// 4. When two or more audited inputs pass all single-input checks, runs an additional joint
///    `unresolved` check marking all safe candidates missing simultaneously so mutually-pruning
///    `and`/`or` defaults fail closed into `unproven_inputs` rather than being reported safe.
///
/// Continuous invariance is exact per single input (1D) plus the joint-unresolved check; joint
/// continuous multi-parameter shifts (e.g., `a + b >= 100` guarded by `param_missing`) are outside
/// single-input 1D scope.
pub fn audit_omissions(
    graph: &FormulaGraph,
    records: &[BatchRecord],
    requested_outputs: &[String],
    config: OmissionConfig,
) -> Result<OmissionsReport, CoreError> {
    let raw_out_ids = select_outputs(graph, requested_outputs)?;
    let mut seen_out = BTreeSet::new();
    let mut out_ids = Vec::with_capacity(raw_out_ids.len());
    for oid in raw_out_ids {
        if seen_out.insert(oid.clone()) {
            out_ids.push(oid);
        }
    }
    let strict_missing = config.strict_missing || records.iter().any(|r| r.state.strict_missing);

    let mut items = Vec::with_capacity(records.len());
    let mut all_changes = Vec::new();
    let mut records_with_changes = 0usize;
    let mut records_with_unproven = 0usize;
    let plan = crate::plan::EvalPlan::compile(graph)?;
    let mut scratch = crate::plan::EvalScratch::new();

    for rec in records {
        let mut rec_state = rec.state.clone();
        if config.strict_missing {
            rec_state.strict_missing = true;
        }
        let base = plan.eval_point_by_names(&rec_state, &out_ids, &mut scratch)?;
        let mut audited_inputs = Vec::new();
        let mut candidate_safe: Vec<SafeCandidate> = Vec::new();
        let mut sensitive_set = BTreeSet::new();
        let mut unproven_inputs = Vec::new();
        let mut rec_changes = Vec::new();

        // 1. Audit declared circumstances (scalar and set-valued)
        for cdef in &graph.circumstances {
            if cdef.kind == CircumstanceKind::Set {
                let source = if rec_state.missing_circumstances.contains(&cdef.name) {
                    Some(OmissionSource::ExplicitMissing)
                } else if let Some(stated) = rec_state.set_circumstances.get(&cdef.name) {
                    if !config.absent_only && cdef.default_set.as_ref() == Some(stated) {
                        Some(OmissionSource::EqualsDefault)
                    } else {
                        None
                    }
                } else if rec_state.strict_missing {
                    Some(OmissionSource::ExplicitMissing)
                } else if cdef.default_set.is_some() {
                    Some(OmissionSource::AbsentDefault)
                } else {
                    None
                };

                let Some(source) = source else {
                    continue;
                };
                audited_inputs.push(cdef.name.clone());

                let base_set = base.set_circumstances.get(&cdef.name).cloned();
                let assumed = base_set.as_ref().map(format_set_exact);
                let start_len = rec_changes.len();

                // Probe 1: explicitly unresolved (skip if base already had it missing)
                if base_set.is_some() {
                    let mut probe_state = rec_state.clone();
                    probe_state.set_circumstances.remove(&cdef.name);
                    probe_state.missing_circumstances.insert(cdef.name.clone());
                    let probe_eval =
                        plan.eval_point_by_names(&probe_state, &out_ids, &mut scratch)?;
                    for oid in &out_ids {
                        if probe_eval.outputs[oid] != base.outputs[oid] {
                            rec_changes.push(OmissionChange {
                                record: rec.id.clone(),
                                input: cdef.name.clone(),
                                input_kind: OmissionInputKind::Circumstance,
                                source,
                                assumed: assumed.clone(),
                                probe: OmissionProbeKind::Unresolved,
                                probe_value: None,
                                witness_value: None,
                                flip_distance: None,
                                attained: None,
                                output: oid.clone(),
                                from: base.outputs[oid].clone(),
                                to: probe_eval.outputs[oid].clone(),
                            });
                        }
                    }
                }

                // Probe 2: empty set and full universe bounds
                let empty_set: BTreeSet<String> = BTreeSet::new();
                let full_set: BTreeSet<String> = cdef.values.iter().cloned().collect();
                for (probe_kind, bound_set) in [
                    (OmissionProbeKind::BoundMin, &empty_set),
                    (OmissionProbeKind::BoundMax, &full_set),
                ] {
                    if probe_kind == OmissionProbeKind::BoundMax && full_set.is_empty() {
                        continue;
                    }
                    if base_set.as_ref() == Some(bound_set) {
                        continue;
                    }
                    let mut probe_state = rec_state.clone();
                    probe_state.missing_circumstances.remove(&cdef.name);
                    probe_state
                        .set_circumstances
                        .insert(cdef.name.clone(), bound_set.clone());
                    let probe_eval =
                        plan.eval_point_by_names(&probe_state, &out_ids, &mut scratch)?;
                    for oid in &out_ids {
                        if probe_eval.outputs[oid] != base.outputs[oid] {
                            rec_changes.push(OmissionChange {
                                record: rec.id.clone(),
                                input: cdef.name.clone(),
                                input_kind: OmissionInputKind::Circumstance,
                                source,
                                assumed: assumed.clone(),
                                probe: probe_kind,
                                probe_value: Some(format_set_exact(bound_set)),
                                witness_value: None,
                                flip_distance: None,
                                attained: None,
                                output: oid.clone(),
                                from: base.outputs[oid].clone(),
                                to: probe_eval.outputs[oid].clone(),
                            });
                        }
                    }
                }

                // Probe 3: exact minimal-edit nearest flip over active read members
                let mut domain_proven_invariant = false;
                let mut unproven_reason: Option<String> = None;
                match find_nearest_set_flips_for_omission(
                    graph,
                    &cdef.name,
                    &rec_state,
                    base_set.as_ref(),
                    &base.outputs,
                    &out_ids,
                )? {
                    Ok((invariant, flips)) => {
                        domain_proven_invariant = invariant;
                        for (oid, (cand_set, dist_opt, to_val)) in flips {
                            rec_changes.push(OmissionChange {
                                record: rec.id.clone(),
                                input: cdef.name.clone(),
                                input_kind: OmissionInputKind::Circumstance,
                                source,
                                assumed: assumed.clone(),
                                probe: OmissionProbeKind::NearestFlip,
                                probe_value: Some(format_set_exact(&cand_set)),
                                witness_value: None,
                                flip_distance: dist_opt.map(|d| Rational::from_int(d as i128)),
                                attained: Some(true),
                                from: base.outputs[&oid].clone(),
                                output: oid,
                                to: to_val,
                            });
                        }
                    }
                    Err(reason) => {
                        unproven_reason = Some(reason);
                    }
                }

                let had_changes = rec_changes.len() > start_len;
                if had_changes {
                    sensitive_set.insert(cdef.name.clone());
                }
                if let Some(reason) = unproven_reason {
                    unproven_inputs.push(UnprovenInput {
                        input: cdef.name.clone(),
                        input_kind: OmissionInputKind::Circumstance,
                        source,
                        assumed,
                        reason,
                    });
                } else if !had_changes && domain_proven_invariant {
                    candidate_safe.push(SafeCandidate {
                        name: cdef.name.clone(),
                        kind: OmissionInputKind::Circumstance,
                        source,
                        assumed,
                    });
                } else if !had_changes {
                    unproven_inputs.push(UnprovenInput {
                        input: cdef.name.clone(),
                        input_kind: OmissionInputKind::Circumstance,
                        source,
                        assumed,
                        reason: "unverified_set_variation".to_string(),
                    });
                }
                continue;
            }

            let source = if rec_state.missing_circumstances.contains(&cdef.name) {
                Some(OmissionSource::ExplicitMissing)
            } else if let Some(stated) = rec_state.circumstances.get(&cdef.name) {
                if !config.absent_only && cdef.default.as_ref() == Some(stated) {
                    Some(OmissionSource::EqualsDefault)
                } else {
                    None
                }
            } else if rec_state.strict_missing {
                Some(OmissionSource::ExplicitMissing)
            } else if cdef.default.is_some() {
                Some(OmissionSource::AbsentDefault)
            } else {
                None
            };

            let Some(source) = source else {
                continue;
            };
            audited_inputs.push(cdef.name.clone());

            let base_val = base.circumstances.get(&cdef.name).cloned();
            let assumed = base_val.clone();
            let start_len = rec_changes.len();

            // Probe 1: explicitly unresolved (skip if base already had it missing)
            if base_val.is_some() {
                let mut probe_state = rec_state.clone();
                probe_state.circumstances.remove(&cdef.name);
                probe_state.missing_circumstances.insert(cdef.name.clone());
                let probe_eval = plan.eval_point_by_names(&probe_state, &out_ids, &mut scratch)?;
                for oid in &out_ids {
                    if probe_eval.outputs[oid] != base.outputs[oid] {
                        rec_changes.push(OmissionChange {
                            record: rec.id.clone(),
                            input: cdef.name.clone(),
                            input_kind: OmissionInputKind::Circumstance,
                            source,
                            assumed: assumed.clone(),
                            probe: OmissionProbeKind::Unresolved,
                            probe_value: None,
                            witness_value: None,
                            flip_distance: None,
                            attained: None,
                            output: oid.clone(),
                            from: base.outputs[oid].clone(),
                            to: probe_eval.outputs[oid].clone(),
                        });
                    }
                }
            }

            // Probe 2: every alternative declared value
            for alt in &cdef.values {
                if base_val.as_deref() == Some(alt.as_str()) {
                    continue;
                }
                let mut probe_state = rec_state.clone();
                probe_state.missing_circumstances.remove(&cdef.name);
                probe_state
                    .circumstances
                    .insert(cdef.name.clone(), alt.clone());
                let probe_eval = plan.eval_point_by_names(&probe_state, &out_ids, &mut scratch)?;
                for oid in &out_ids {
                    if probe_eval.outputs[oid] != base.outputs[oid] {
                        rec_changes.push(OmissionChange {
                            record: rec.id.clone(),
                            input: cdef.name.clone(),
                            input_kind: OmissionInputKind::Circumstance,
                            source,
                            assumed: assumed.clone(),
                            probe: OmissionProbeKind::Alternative,
                            probe_value: Some(alt.clone()),
                            witness_value: None,
                            flip_distance: None,
                            attained: None,
                            output: oid.clone(),
                            from: base.outputs[oid].clone(),
                            to: probe_eval.outputs[oid].clone(),
                        });
                    }
                }
            }

            if rec_changes.len() > start_len {
                sensitive_set.insert(cdef.name.clone());
            } else {
                candidate_safe.push(SafeCandidate {
                    name: cdef.name.clone(),
                    kind: OmissionInputKind::Circumstance,
                    source,
                    assumed,
                });
            }
        }

        // 2. Audit declared parameters
        for pdef in &graph.params {
            let source = match rec_state.params.get(&pdef.name) {
                Some(None) => Some(OmissionSource::ExplicitMissing),
                Some(Some(val)) => {
                    if !config.absent_only && pdef.default == Some(*val) {
                        Some(OmissionSource::EqualsDefault)
                    } else {
                        None
                    }
                }
                None => {
                    if rec_state.strict_missing || pdef.default.is_none() {
                        Some(OmissionSource::ExplicitMissing)
                    } else {
                        Some(OmissionSource::AbsentDefault)
                    }
                }
            };

            let Some(source) = source else {
                continue;
            };
            audited_inputs.push(pdef.name.clone());

            let base_val = base.params.get(&pdef.name).copied().flatten();
            let assumed = base_val.map(|v| v.to_exact_string());
            let start_len = rec_changes.len();
            let mut unproven_reason: Option<String> = None;

            // Probe 1: explicitly unresolved (skip if base already had it missing)
            if base_val.is_some() {
                let mut probe_state = rec_state.clone();
                probe_state.params.insert(pdef.name.clone(), None);
                match plan.eval_point_by_names(&probe_state, &out_ids, &mut scratch) {
                    Ok(probe_eval) => {
                        for oid in &out_ids {
                            if probe_eval.outputs[oid] != base.outputs[oid] {
                                rec_changes.push(OmissionChange {
                                    record: rec.id.clone(),
                                    input: pdef.name.clone(),
                                    input_kind: OmissionInputKind::Param,
                                    source,
                                    assumed: assumed.clone(),
                                    probe: OmissionProbeKind::Unresolved,
                                    probe_value: None,
                                    witness_value: None,
                                    flip_distance: None,
                                    attained: None,
                                    output: oid.clone(),
                                    from: base.outputs[oid].clone(),
                                    to: probe_eval.outputs[oid].clone(),
                                });
                            }
                        }
                    }
                    Err(CoreError::Rational(_)) => {
                        unproven_reason = Some("rational_overflow".to_string());
                    }
                    Err(e) => return Err(e),
                }
            }

            // Probe 2: declared bounds (works even on half-bounded or non-affine graphs)
            let mut bound_probes: Vec<(OmissionProbeKind, Rational)> = Vec::new();
            if let Some(lo) = pdef.min {
                bound_probes.push((OmissionProbeKind::BoundMin, lo));
            }
            if let Some(hi) = pdef.max {
                if pdef.min != Some(hi) {
                    bound_probes.push((OmissionProbeKind::BoundMax, hi));
                }
            }
            for (probe_kind, bound_val) in bound_probes {
                if base_val == Some(bound_val) {
                    continue;
                }
                let mut probe_state = rec_state.clone();
                probe_state
                    .params
                    .insert(pdef.name.clone(), Some(bound_val));
                match plan.eval_point_by_names(&probe_state, &out_ids, &mut scratch) {
                    Ok(probe_eval) => {
                        for oid in &out_ids {
                            if probe_eval.outputs[oid] != base.outputs[oid] {
                                rec_changes.push(OmissionChange {
                                    record: rec.id.clone(),
                                    input: pdef.name.clone(),
                                    input_kind: OmissionInputKind::Param,
                                    source,
                                    assumed: assumed.clone(),
                                    probe: probe_kind,
                                    probe_value: Some(bound_val.to_exact_string()),
                                    witness_value: None,
                                    flip_distance: None,
                                    attained: None,
                                    output: oid.clone(),
                                    from: base.outputs[oid].clone(),
                                    to: probe_eval.outputs[oid].clone(),
                                });
                            }
                        }
                    }
                    Err(CoreError::Rational(_)) => {
                        unproven_reason.get_or_insert_with(|| "rational_overflow".to_string());
                    }
                    Err(e) => return Err(e),
                }
            }

            // Probe 3: exact 1D sweep over [lo, hi] for single-input invariance and nearest flip
            let mut domain_proven_invariant = false;

            match (pdef.min, pdef.max) {
                (Some(lo), Some(hi)) if lo <= hi => {
                    match discretize_1d(graph, &pdef.name, lo, hi, &rec_state, &out_ids) {
                        Ok(atlas) => {
                            let mut all_outputs_invariant = true;
                            let mut sweep_overflow = false;
                            for oid in &out_ids {
                                let base_out = &base.outputs[oid];
                                let oid_invariant = atlas
                                    .regimes
                                    .iter()
                                    .all(|r| regime_matches_base_identically(r, oid, base_out));
                                if oid_invariant {
                                    continue;
                                }
                                all_outputs_invariant = false;

                                // Find the exact nearest flipping regime across [lo, hi]
                                // Tuple: (at, eval_pt, dist, attained, to_val)
                                let mut best_flip: Option<(
                                    Rational,
                                    Rational,
                                    Rational,
                                    bool,
                                    Outcome<ScalarValue>,
                                )> = None;

                                for reg in &atlas.regimes {
                                    if regime_matches_base_identically(reg, oid, base_out) {
                                        continue;
                                    }
                                    let mid = match reg.interval.midpoint() {
                                        Ok(m) => m,
                                        Err(CoreError::Rational(_)) => {
                                            sweep_overflow = true;
                                            continue;
                                        }
                                        Err(e) => return Err(e),
                                    };
                                    if let Some(cur) = base_val {
                                        let (at, dist, mut attained) =
                                            match interval_distance_to_point(&reg.interval, cur) {
                                                Ok(v) => v,
                                                Err(CoreError::Rational(_)) => {
                                                    sweep_overflow = true;
                                                    continue;
                                                }
                                                Err(e) => return Err(e),
                                            };
                                        let mut eval_pt = if attained { at } else { mid };
                                        let mut probe_state = rec_state.clone();
                                        probe_state.params.insert(pdef.name.clone(), Some(eval_pt));
                                        let mut probe_eval = match plan.eval_point_by_names(
                                            &probe_state,
                                            &out_ids,
                                            &mut scratch,
                                        ) {
                                            Ok(ev) => ev,
                                            Err(CoreError::Rational(_)) => {
                                                sweep_overflow = true;
                                                continue;
                                            }
                                            Err(e) => return Err(e),
                                        };
                                        if probe_eval.outputs[oid] == *base_out {
                                            // Sloped affine regime whose endpoint or midpoint hits
                                            // the unique root f(eval_pt) == base_out: step to a
                                            // distinct interior point (open distance).
                                            attained = false;
                                            let alt_pt = match pick_interior_witness_avoiding(
                                                &reg.interval,
                                                eval_pt,
                                            ) {
                                                Ok(Some(pt)) => pt,
                                                Ok(None) => continue,
                                                Err(CoreError::Rational(_)) => {
                                                    sweep_overflow = true;
                                                    continue;
                                                }
                                                Err(e) => return Err(e),
                                            };
                                            eval_pt = alt_pt;
                                            probe_state
                                                .params
                                                .insert(pdef.name.clone(), Some(eval_pt));
                                            probe_eval = match plan.eval_point_by_names(
                                                &probe_state,
                                                &out_ids,
                                                &mut scratch,
                                            ) {
                                                Ok(ev) => ev,
                                                Err(CoreError::Rational(_)) => {
                                                    sweep_overflow = true;
                                                    continue;
                                                }
                                                Err(e) => return Err(e),
                                            };
                                            if probe_eval.outputs[oid] == *base_out {
                                                continue;
                                            }
                                        }
                                        let to_val = probe_eval.outputs[oid].clone();
                                        let take = match &best_flip {
                                            None => true,
                                            Some((b_at, _, b_dist, b_att, _)) => {
                                                dist < *b_dist
                                                    || (dist == *b_dist && attained && !*b_att)
                                                    || (dist == *b_dist
                                                        && attained == *b_att
                                                        && at < *b_at)
                                            }
                                        };
                                        if take {
                                            best_flip = Some((at, eval_pt, dist, attained, to_val));
                                        }
                                    } else {
                                        // Base was missing: pick first regime whose witness flips base
                                        let mut eval_pt = mid;
                                        let mut probe_state = rec_state.clone();
                                        probe_state.params.insert(pdef.name.clone(), Some(eval_pt));
                                        let mut probe_eval = match plan.eval_point_by_names(
                                            &probe_state,
                                            &out_ids,
                                            &mut scratch,
                                        ) {
                                            Ok(ev) => ev,
                                            Err(CoreError::Rational(_)) => {
                                                sweep_overflow = true;
                                                continue;
                                            }
                                            Err(e) => return Err(e),
                                        };
                                        if probe_eval.outputs[oid] == *base_out {
                                            let alt_pt = match pick_interior_witness_avoiding(
                                                &reg.interval,
                                                eval_pt,
                                            ) {
                                                Ok(Some(pt)) => pt,
                                                Ok(None) => continue,
                                                Err(CoreError::Rational(_)) => {
                                                    sweep_overflow = true;
                                                    continue;
                                                }
                                                Err(e) => return Err(e),
                                            };
                                            eval_pt = alt_pt;
                                            probe_state
                                                .params
                                                .insert(pdef.name.clone(), Some(eval_pt));
                                            probe_eval = match plan.eval_point_by_names(
                                                &probe_state,
                                                &out_ids,
                                                &mut scratch,
                                            ) {
                                                Ok(ev) => ev,
                                                Err(CoreError::Rational(_)) => {
                                                    sweep_overflow = true;
                                                    continue;
                                                }
                                                Err(e) => return Err(e),
                                            };
                                        }
                                        if probe_eval.outputs[oid] != *base_out {
                                            best_flip = Some((
                                                eval_pt,
                                                eval_pt,
                                                Rational::ZERO,
                                                true,
                                                probe_eval.outputs[oid].clone(),
                                            ));
                                            break;
                                        }
                                    }
                                }

                                if let Some((at, eval_pt, dist, attained, to_val)) = best_flip {
                                    let witness_value = if eval_pt != at {
                                        Some(eval_pt.to_exact_string())
                                    } else {
                                        None
                                    };
                                    rec_changes.push(OmissionChange {
                                        record: rec.id.clone(),
                                        input: pdef.name.clone(),
                                        input_kind: OmissionInputKind::Param,
                                        source,
                                        assumed: assumed.clone(),
                                        probe: OmissionProbeKind::NearestFlip,
                                        probe_value: Some(at.to_exact_string()),
                                        witness_value,
                                        flip_distance: base_val.map(|_| dist),
                                        attained: Some(attained),
                                        output: oid.clone(),
                                        from: base_out.clone(),
                                        to: to_val,
                                    });
                                }
                            }
                            if sweep_overflow {
                                unproven_reason
                                    .get_or_insert_with(|| "rational_overflow".to_string());
                            } else {
                                domain_proven_invariant = all_outputs_invariant;
                            }
                        }
                        Err(CoreError::NonAffineSweep(_)) => {
                            unproven_reason = Some("non_affine_sweep".to_string());
                        }
                        Err(CoreError::SegmentLimitExceeded { .. }) => {
                            unproven_reason = Some("segment_limit_exceeded".to_string());
                        }
                        Err(CoreError::Rational(_)) => {
                            unproven_reason = Some("rational_overflow".to_string());
                        }
                        Err(e) => return Err(e),
                    }
                }
                _ => {
                    unproven_reason.get_or_insert_with(|| "unbounded".to_string());
                }
            }

            let had_changes = rec_changes.len() > start_len;
            if had_changes {
                sensitive_set.insert(pdef.name.clone());
            }
            if let Some(reason) = unproven_reason {
                unproven_inputs.push(UnprovenInput {
                    input: pdef.name.clone(),
                    input_kind: OmissionInputKind::Param,
                    source,
                    assumed,
                    reason,
                });
            } else if !had_changes && domain_proven_invariant {
                candidate_safe.push(SafeCandidate {
                    name: pdef.name.clone(),
                    kind: OmissionInputKind::Param,
                    source,
                    assumed,
                });
            } else if !had_changes {
                // Fail-closed invariant: never drop an audited input from safe/sensitive/unproven.
                unproven_inputs.push(UnprovenInput {
                    input: pdef.name.clone(),
                    input_kind: OmissionInputKind::Param,
                    source,
                    assumed,
                    reason: "unverified_regime_variation".to_string(),
                });
            }
        }

        // 3. Joint-unresolved guard on candidate safe inputs: catch mutually-pruning defaults
        // (e.g. `when(a >= 50 && b >= 50, ...)` where each assumed default prunes the other).
        let mut safe_inputs = Vec::new();
        if candidate_safe.len() >= 2 {
            let mut joint_state = rec_state.clone();
            for cand in &candidate_safe {
                match cand.kind {
                    OmissionInputKind::Circumstance => {
                        joint_state.circumstances.remove(&cand.name);
                        joint_state.set_circumstances.remove(&cand.name);
                        joint_state.missing_circumstances.insert(cand.name.clone());
                    }
                    OmissionInputKind::Param => {
                        joint_state.params.insert(cand.name.clone(), None);
                    }
                }
            }
            let joint_changed = match plan.eval_point_by_names(&joint_state, &out_ids, &mut scratch)
            {
                Ok(joint_eval) => out_ids
                    .iter()
                    .any(|oid| joint_eval.outputs[oid] != base.outputs[oid]),
                Err(CoreError::Rational(_)) => true,
                Err(e) => return Err(e),
            };
            if joint_changed {
                for cand in candidate_safe {
                    unproven_inputs.push(UnprovenInput {
                        input: cand.name,
                        input_kind: cand.kind,
                        source: cand.source,
                        assumed: cand.assumed,
                        reason: "joint_omission_interaction".to_string(),
                    });
                }
            } else {
                for cand in candidate_safe {
                    safe_inputs.push(cand.name);
                }
            }
        } else {
            for cand in candidate_safe {
                safe_inputs.push(cand.name);
            }
        }

        if !rec_changes.is_empty() {
            records_with_changes += 1;
        }
        if !unproven_inputs.is_empty() {
            records_with_unproven += 1;
        }
        let sensitive_inputs: Vec<String> = sensitive_set.into_iter().collect();
        all_changes.extend(rec_changes.iter().cloned());

        items.push(OmissionRecordReport {
            record: rec.id.clone(),
            base_outputs: base.outputs,
            audited_inputs,
            safe_inputs,
            sensitive_inputs,
            unproven_inputs,
            changes: rec_changes,
        });
    }

    let total_changes = all_changes.len();
    Ok(OmissionsReport {
        graph_id: graph.id.clone(),
        outputs: out_ids,
        absent_only: config.absent_only,
        strict_missing,
        total_records: records.len(),
        records_with_changes,
        records_with_unproven,
        total_changes,
        changes: all_changes,
        items,
    })
}

fn outcome_scalar_to_json(out: &Outcome<ScalarValue>) -> JsonValue {
    let mut m = BTreeMap::new();
    match out {
        Outcome::Determined(v) => {
            m.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            match v {
                ScalarValue::Num(r) => {
                    m.insert("type".to_string(), JsonValue::Str("num".to_string()));
                    m.insert("value".to_string(), JsonValue::Str(r.to_exact_string()));
                }
                ScalarValue::Sym(s) => {
                    m.insert("type".to_string(), JsonValue::Str("sym".to_string()));
                    m.insert("sym".to_string(), JsonValue::Str(s.clone()));
                }
                ScalarValue::Set(tags) => {
                    m.insert("type".to_string(), JsonValue::Str("set".to_string()));
                    m.insert(
                        "tags".to_string(),
                        JsonValue::Array(tags.iter().map(|t| JsonValue::Str(t.clone())).collect()),
                    );
                }
            }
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

fn change_to_json(c: &OmissionChange) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("record".to_string(), JsonValue::Str(c.record.clone()));
    m.insert("input".to_string(), JsonValue::Str(c.input.clone()));
    m.insert(
        "input_kind".to_string(),
        JsonValue::Str(c.input_kind.as_str().to_string()),
    );
    m.insert(
        "source".to_string(),
        JsonValue::Str(c.source.as_str().to_string()),
    );
    m.insert(
        "assumed".to_string(),
        match &c.assumed {
            Some(v) => JsonValue::Str(v.clone()),
            None => JsonValue::Null,
        },
    );
    m.insert(
        "probe".to_string(),
        JsonValue::Str(c.probe.as_str().to_string()),
    );
    m.insert(
        "probe_value".to_string(),
        match &c.probe_value {
            Some(v) => JsonValue::Str(v.clone()),
            None => JsonValue::Null,
        },
    );
    if let Some(w) = &c.witness_value {
        m.insert("witness_value".to_string(), JsonValue::Str(w.clone()));
    }
    if let Some(d) = c.flip_distance {
        m.insert(
            "flip_distance".to_string(),
            JsonValue::Str(d.to_exact_string()),
        );
    }
    if let Some(att) = c.attained {
        m.insert("attained".to_string(), JsonValue::Bool(att));
    }
    m.insert("output".to_string(), JsonValue::Str(c.output.clone()));
    m.insert("from".to_string(), outcome_scalar_to_json(&c.from));
    m.insert("to".to_string(), outcome_scalar_to_json(&c.to));
    JsonValue::Object(m)
}

fn unproven_to_json(u: &UnprovenInput) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("input".to_string(), JsonValue::Str(u.input.clone()));
    m.insert(
        "input_kind".to_string(),
        JsonValue::Str(u.input_kind.as_str().to_string()),
    );
    m.insert(
        "source".to_string(),
        JsonValue::Str(u.source.as_str().to_string()),
    );
    m.insert(
        "assumed".to_string(),
        match &u.assumed {
            Some(v) => JsonValue::Str(v.clone()),
            None => JsonValue::Null,
        },
    );
    m.insert("reason".to_string(), JsonValue::Str(u.reason.clone()));
    JsonValue::Object(m)
}

/// Canonical JSON representation shared by CLI, C ABI, WASM, Go SDK, and Python.
pub fn omissions_report_json(rep: &OmissionsReport) -> JsonValue {
    let mut root = BTreeMap::new();
    root.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    root.insert("graph_id".to_string(), JsonValue::Str(rep.graph_id.clone()));
    root.insert(
        "outputs".to_string(),
        JsonValue::Array(
            rep.outputs
                .iter()
                .map(|s| JsonValue::Str(s.clone()))
                .collect(),
        ),
    );
    root.insert("absent_only".to_string(), JsonValue::Bool(rep.absent_only));
    root.insert(
        "strict_missing".to_string(),
        JsonValue::Bool(rep.strict_missing),
    );
    root.insert(
        "total_records".to_string(),
        JsonValue::Int(rep.total_records as i128),
    );
    root.insert(
        "records_with_changes".to_string(),
        JsonValue::Int(rep.records_with_changes as i128),
    );
    root.insert(
        "records_with_unproven".to_string(),
        JsonValue::Int(rep.records_with_unproven as i128),
    );
    root.insert(
        "total_changes".to_string(),
        JsonValue::Int(rep.total_changes as i128),
    );
    root.insert(
        "changes".to_string(),
        JsonValue::Array(rep.changes.iter().map(change_to_json).collect()),
    );
    root.insert(
        "items".to_string(),
        JsonValue::Array(
            rep.items
                .iter()
                .map(|it| {
                    let mut m = BTreeMap::new();
                    m.insert("record".to_string(), JsonValue::Str(it.record.clone()));
                    m.insert(
                        "base_outputs".to_string(),
                        JsonValue::Object(
                            it.base_outputs
                                .iter()
                                .map(|(k, v)| (k.clone(), outcome_scalar_to_json(v)))
                                .collect(),
                        ),
                    );
                    m.insert(
                        "audited_inputs".to_string(),
                        JsonValue::Array(
                            it.audited_inputs
                                .iter()
                                .map(|s| JsonValue::Str(s.clone()))
                                .collect(),
                        ),
                    );
                    m.insert(
                        "safe_inputs".to_string(),
                        JsonValue::Array(
                            it.safe_inputs
                                .iter()
                                .map(|s| JsonValue::Str(s.clone()))
                                .collect(),
                        ),
                    );
                    m.insert(
                        "sensitive_inputs".to_string(),
                        JsonValue::Array(
                            it.sensitive_inputs
                                .iter()
                                .map(|s| JsonValue::Str(s.clone()))
                                .collect(),
                        ),
                    );
                    m.insert(
                        "unproven_inputs".to_string(),
                        JsonValue::Array(it.unproven_inputs.iter().map(unproven_to_json).collect()),
                    );
                    m.insert(
                        "changes".to_string(),
                        JsonValue::Array(it.changes.iter().map(change_to_json).collect()),
                    );
                    JsonValue::Object(m)
                })
                .collect(),
        ),
    );
    JsonValue::Object(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::parse_batch_jsonl;

    fn sample_policy_graph() -> FormulaGraph {
        FormulaGraph::from_json_str(
            r#"{
              "schema": "graphula/v1",
              "id": "omission-test",
              "title": "Omission Audit Test",
              "circumstances": [
                {"name": "override", "values": ["none", "allowlist"], "default": "none"},
                {"name": "unused_flag", "values": ["a", "b"], "default": "a"}
              ],
              "params": [
                {"name": "risk", "min": "0", "max": "100", "default": "40"},
                {"name": "dead_param", "min": "0", "max": "100", "default": "10"}
              ],
              "nodes": [
                {
                  "id": "verdict",
                  "expr": {
                    "op": "first_match",
                    "label": "verdict",
                    "cases": [
                      {"name": "allow", "cond": {"op": "circumstance_eq", "name": "override", "value": "allowlist"}, "then": {"op": "sym", "value": "benign"}},
                      {"name": "alert", "cond": {"op": "cmp", "cmp": ">=", "lhs": {"op": "param", "name": "risk"}, "rhs": {"op": "const", "value": "70"}}, "then": {"op": "sym", "value": "block"}}
                    ],
                    "default": {"op": "sym", "value": "benign"}
                  }
                }
              ]
            }"#,
        )
        .expect("valid graph")
    }

    #[test]
    fn omissions_detects_sensitive_defaults_and_proves_cone_of_influence_safe() {
        let g = sample_policy_graph();
        let records = parse_batch_jsonl(
            r#"{"id":"r-omitted","params":{}}
{"id":"r-override-safe","circumstances":{"override":"allowlist"},"params":{}}
{"id":"r-explicit-safe","circumstances":{"override":"none","unused_flag":"b"},"params":{"risk":"85","dead_param":"20"}}
"#,
        )
        .expect("parse batch");

        let rep = audit_omissions(&g, &records, &["verdict".into()], OmissionConfig::default())
            .expect("audit");
        assert_eq!(rep.total_records, 3);
        assert_eq!(rep.records_with_changes, 2);
        assert_eq!(rep.records_with_unproven, 0);
        assert!(rep.has_unsafe_assumptions());

        // Record 1: risk=40 (absent default) can flip at bound_max=100, nearest_flip=70 (dist 30, attained), and unresolved.
        // unused_flag, override (when risk=40, allowlist also yields benign, but unresolved override still yields benign? wait: override=missing -> unresolved!), dead_param is safe.
        let r1 = &rep.items[0];
        assert!(r1.safe_inputs.contains(&"unused_flag".to_string()));
        assert!(r1.safe_inputs.contains(&"dead_param".to_string()));
        assert!(r1.sensitive_inputs.contains(&"risk".to_string()));
        assert!(r1.sensitive_inputs.contains(&"override".to_string()));
        let flip = r1
            .changes
            .iter()
            .find(|c| c.input == "risk" && c.probe == OmissionProbeKind::NearestFlip)
            .expect("nearest flip on risk");
        assert_eq!(flip.probe_value.as_deref(), Some("70"));
        assert_eq!(flip.flip_distance, Some(Rational::from_int(30)));
        assert_eq!(flip.attained, Some(true));
        assert_eq!(
            flip.from,
            Outcome::Determined(ScalarValue::Sym("benign".into()))
        );
        assert_eq!(
            flip.to,
            Outcome::Determined(ScalarValue::Sym("block".into()))
        );

        // Record 2: override=allowlist explicitly stated (not default) -> prunes risk & dead_param & unused_flag!
        let r2 = &rep.items[1];
        assert!(
            r2.changes.is_empty(),
            "override allowlist prunes all omitted inputs: {:?}",
            r2.changes
        );
        assert!(r2.safe_inputs.contains(&"risk".to_string()));
        assert!(r2.safe_inputs.contains(&"dead_param".to_string()));
        assert!(r2.safe_inputs.contains(&"unused_flag".to_string()));

        // Record 3: override=none explicitly stated (equals default), risk=85 -> override=allowlist flips block->benign!
        let r3 = &rep.items[2];
        assert_eq!(r3.audited_inputs, vec!["override".to_string()]);
        assert_eq!(r3.sensitive_inputs, vec!["override".to_string()]);
        let alt_flip = r3
            .changes
            .iter()
            .find(|c| c.input == "override" && c.probe == OmissionProbeKind::Alternative)
            .expect("override alternative flip");
        assert_eq!(alt_flip.source, OmissionSource::EqualsDefault);
        assert_eq!(alt_flip.assumed.as_deref(), Some("none"));
        assert_eq!(alt_flip.probe_value.as_deref(), Some("allowlist"));
        assert_eq!(
            alt_flip.from,
            Outcome::Determined(ScalarValue::Sym("block".into()))
        );
        assert_eq!(
            alt_flip.to,
            Outcome::Determined(ScalarValue::Sym("benign".into()))
        );
    }

    #[test]
    fn omissions_absent_only_skips_explicit_equals_default() {
        let g = sample_policy_graph();
        let records = parse_batch_jsonl(
            r#"{"id":"r-explicit-default","circumstances":{"override":"none","unused_flag":"b"},"params":{"risk":"85","dead_param":"20"}}"#,
        )
        .expect("parse");

        let default_rep =
            audit_omissions(&g, &records, &["verdict".into()], OmissionConfig::default())
                .expect("audit default");
        assert_eq!(default_rep.records_with_changes, 1);
        assert_eq!(
            default_rep.items[0].changes[0].source,
            OmissionSource::EqualsDefault
        );

        let absent_rep = audit_omissions(
            &g,
            &records,
            &["verdict".into()],
            OmissionConfig {
                absent_only: true,
                strict_missing: false,
            },
        )
        .expect("audit absent_only");
        assert_eq!(absent_rep.records_with_changes, 0);
        assert!(!absent_rep.has_unsafe_assumptions());
        assert!(absent_rep.items[0].audited_inputs.is_empty());
    }

    #[test]
    fn omissions_catches_interior_band_when_both_bounds_match_base() {
        // Interior band (20, 30] returns "band", while both bounds 0 and 100 return "outside".
        let g = FormulaGraph::from_json_str(
            r#"{
              "schema": "graphula/v1",
              "id": "interior-band",
              "title": "Interior Band",
              "params": [{"name": "x", "min": "0", "max": "100", "default": "0"}],
              "nodes": [
                {
                  "id": "label",
                  "expr": {
                    "op": "when",
                    "cond": {
                      "op": "and",
                      "args": [
                        {"op": "cmp", "cmp": ">", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "const", "value": "20"}},
                        {"op": "cmp", "cmp": "<=", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "const", "value": "30"}}
                      ]
                    },
                    "then": {"op": "sym", "value": "band"},
                    "else": {"op": "sym", "value": "outside"}
                  }
                }
              ]
            }"#,
        )
        .expect("valid");
        let records = parse_batch_jsonl(r#"{"id":"r1","params":{}}"#).expect("parse");
        let rep = audit_omissions(&g, &records, &["label".into()], OmissionConfig::default())
            .expect("audit");
        let r1 = &rep.items[0];
        assert!(r1.safe_inputs.is_empty());
        assert!(r1.sensitive_inputs.contains(&"x".to_string()));
        let flip = r1
            .changes
            .iter()
            .find(|c| c.probe == OmissionProbeKind::NearestFlip)
            .expect("interior band caught by nearest_flip");
        assert_eq!(flip.probe_value.as_deref(), Some("20"));
        assert_eq!(flip.witness_value.as_deref(), Some("25"));
        assert_eq!(flip.flip_distance, Some(Rational::from_int(20)));
        assert_eq!(flip.attained, Some(false));
        assert_eq!(
            flip.to,
            Outcome::Determined(ScalarValue::Sym("band".into()))
        );
    }

    #[test]
    fn omissions_handles_explicit_missing_and_strict_missing() {
        let g = sample_policy_graph();
        let mut records = parse_batch_jsonl(
            r#"{"id":"r-nulls","circumstances":{"override":null},"params":{"risk":null}}"#,
        )
        .expect("parse");
        records[0].state.strict_missing = true;

        let rep = audit_omissions(&g, &records, &["verdict".into()], OmissionConfig::default())
            .expect("audit");
        assert!(rep.strict_missing);
        assert_eq!(rep.records_with_changes, 1);
        let r1 = &rep.items[0];
        assert_eq!(
            r1.base_outputs["verdict"],
            Outcome::Unresolved("override".to_string())
        );
        // Setting override -> allowlist flips unresolved("override") -> benign!
        let allow_flip = r1
            .changes
            .iter()
            .find(|c| {
                c.input == "override"
                    && c.probe == OmissionProbeKind::Alternative
                    && c.probe_value.as_deref() == Some("allowlist")
            })
            .expect("override allowlist resolves unresolved base");
        assert_eq!(allow_flip.source, OmissionSource::ExplicitMissing);
        assert_eq!(allow_flip.assumed, None);
        assert_eq!(
            allow_flip.to,
            Outcome::Determined(ScalarValue::Sym("benign".into()))
        );
        // With override unresolved, risk and dead_param are pruned by first_match short-circuiting!
        assert!(r1.safe_inputs.contains(&"risk".to_string()));
        assert!(r1.safe_inputs.contains(&"dead_param".to_string()));
    }

    #[test]
    fn omissions_handles_sloped_numeric_output_and_json_contract() {
        let g = FormulaGraph::from_json_str(
            r#"{
              "schema": "graphula/v1",
              "id": "linear-score",
              "title": "Linear Score",
              "params": [{"name": "x", "min": "0", "max": "100", "default": "10"}],
              "nodes": [
                {"id": "score", "expr": {"op": "scale", "factor": "2", "expr": {"op": "param", "name": "x"}}}
              ]
            }"#,
        )
        .expect("valid");
        let records = parse_batch_jsonl(r#"{"id":"r1","params":{}}"#).expect("parse");
        let rep = audit_omissions(&g, &records, &["score".into()], OmissionConfig::default())
            .expect("audit");
        let r1 = &rep.items[0];
        let flip = r1
            .changes
            .iter()
            .find(|c| c.probe == OmissionProbeKind::NearestFlip)
            .expect("nearest_flip on sloped output");
        assert_eq!(flip.probe_value.as_deref(), Some("10"));
        assert_eq!(flip.flip_distance, Some(Rational::ZERO));
        assert_eq!(flip.attained, Some(false));
        let wit = flip
            .witness_value
            .as_deref()
            .expect("witness for open flip");
        let wit_rat = Rational::parse_exact(wit).expect("exact witness");
        assert_ne!(wit_rat, Rational::from_int(10));
        // Re-evaluate witness via eval_point and confirm it reproduces `to` verbatim
        let mut st = records[0].state.clone();
        st.params.insert("x".into(), Some(wit_rat));
        let verify = eval_point(&g, &st, None, &["score".into()]).expect("eval witness");
        assert_eq!(verify.outputs["score"], flip.to);

        // Verify canonical JSON contract keys
        let j = omissions_report_json(&rep);
        let JsonValue::Object(obj) = j else {
            panic!("expected json object");
        };
        assert_eq!(
            obj.get("graph_id"),
            Some(&JsonValue::Str("linear-score".into()))
        );
        assert_eq!(obj.get("total_records"), Some(&JsonValue::Int(1)));
        assert_eq!(obj.get("records_with_changes"), Some(&JsonValue::Int(1)));
        let Some(JsonValue::Array(ch)) = obj.get("changes") else {
            panic!("expected changes array");
        };
        assert!(ch.len() >= 3);
    }

    #[test]
    fn omissions_marks_unbounded_and_non_affine_unproven_fail_closed() {
        let unbounded = FormulaGraph::from_json_str(
            r#"{
              "schema": "graphula/v1",
              "id": "unbounded",
              "title": "Unbounded",
              "params": [{"name": "u", "default": "0"}],
              "nodes": [{"id": "out", "expr": {"op": "const", "value": "1"}}]
            }"#,
        )
        .expect("valid");
        let records = parse_batch_jsonl(r#"{"id":"r1","params":{}}"#).expect("parse");
        let rep = audit_omissions(
            &unbounded,
            &records,
            &["out".into()],
            OmissionConfig::default(),
        )
        .expect("audit");
        assert!(rep.items[0].safe_inputs.is_empty());
        assert_eq!(rep.records_with_unproven, 1);
        assert_eq!(rep.items[0].unproven_inputs[0].reason, "unbounded");
        assert!(rep.has_unsafe_assumptions());

        let non_affine = FormulaGraph::from_json_str(
            r#"{
              "schema": "graphula/v1",
              "id": "quad",
              "title": "Quadratic",
              "params": [{"name": "q", "min": "-10", "max": "10", "default": "10"}],
              "nodes": [
                {"id": "sq", "expr": {"op": "mul", "lhs": {"op": "param", "name": "q"}, "rhs": {"op": "param", "name": "q"}}},
                {"id": "flag", "expr": {"op": "when", "cond": {"op": "cmp", "cmp": "<", "lhs": {"op": "ref", "node": "sq"}, "rhs": {"op": "const", "value": "25"}}, "then": {"op": "sym", "value": "low"}, "else": {"op": "sym", "value": "high"}}}
              ]
            }"#,
        )
        .expect("valid");
        let rep2 = audit_omissions(
            &non_affine,
            &records,
            &["flag".into()],
            OmissionConfig::default(),
        )
        .expect("audit");
        // At bounds -10 and 10, sq=100 ("high"), matching base default 10, so bounds alone miss (-5, 5)!
        // Because discretize_1d returns NonAffineSweep, q MUST be marked unproven (never falsely safe).
        assert!(rep2.items[0].safe_inputs.is_empty());
        assert_eq!(rep2.records_with_unproven, 1);
        assert_eq!(rep2.items[0].unproven_inputs[0].reason, "non_affine_sweep");
        assert!(rep2.has_unsafe_assumptions());
    }

    #[test]
    fn omissions_nearest_flip_handles_sloped_regime_whose_midpoint_equals_base() {
        // Repro 1: first_match where (0, 20] has f(x) = x - 10, so f(mid=10) == 0 == base_out.
        let g1 = FormulaGraph::from_json_str(
            r#"{
              "schema": "graphula/v1",
              "id": "midpoint-root-1",
              "title": "Midpoint Root 1",
              "params": [{"name": "x", "min": "0", "max": "100", "default": "0"}],
              "nodes": [{
                "id": "y",
                "expr": {
                  "op": "first_match",
                  "cases": [
                    {"name": "zero", "cond": {"op": "cmp", "cmp": "==", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "const", "value": "0"}}, "then": {"op": "const", "value": "0"}},
                    {"name": "slope", "cond": {"op": "cmp", "cmp": "<=", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "const", "value": "20"}}, "then": {"op": "sub", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "const", "value": "10"}}}
                  ],
                  "default": {"op": "const", "value": "999"}
                }
              }]
            }"#,
        )
        .expect("valid");
        let records = parse_batch_jsonl(r#"{"id":"r1","params":{}}"#).expect("parse");
        let rep1 = audit_omissions(&g1, &records, &["y".into()], OmissionConfig::default())
            .expect("audit");
        let flip1 = rep1.items[0]
            .changes
            .iter()
            .find(|c| c.probe == OmissionProbeKind::NearestFlip)
            .expect("nearest_flip on (0, 20]");
        assert_eq!(flip1.probe_value.as_deref(), Some("0"));
        assert_eq!(flip1.flip_distance, Some(Rational::ZERO));
        assert_eq!(flip1.attained, Some(false));
        assert_eq!(flip1.witness_value.as_deref(), Some("15"));
        assert_eq!(
            flip1.to,
            Outcome::Determined(ScalarValue::Num(Rational::from_int(5)))
        );

        // Repro 2: centered open band (20, 40) with f(x)=x-30 (mid=30 -> 0 == base_out), guarded by param_missing.
        let g2 = FormulaGraph::from_json_str(
            r#"{
              "schema": "graphula/v1",
              "id": "midpoint-root-2",
              "title": "Midpoint Root 2",
              "params": [{"name": "x", "min": "0", "max": "100", "default": "0"}],
              "nodes": [{
                "id": "y",
                "expr": {
                  "op": "when",
                  "cond": {"op": "param_missing", "name": "x"},
                  "then": {"op": "const", "value": "0"},
                  "else": {
                    "op": "when",
                    "cond": {
                      "op": "and",
                      "args": [
                        {"op": "cmp", "cmp": ">", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "const", "value": "20"}},
                        {"op": "cmp", "cmp": "<", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "const", "value": "40"}}
                      ]
                    },
                    "then": {"op": "sub", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "const", "value": "30"}},
                    "else": {"op": "const", "value": "0"}
                  }
                }
              }]
            }"#,
        )
        .expect("valid");
        let rep2 = audit_omissions(&g2, &records, &["y".into()], OmissionConfig::default())
            .expect("audit");
        assert!(rep2.has_unsafe_assumptions());
        assert_eq!(rep2.records_with_changes, 1);
        let flip2 = rep2.items[0]
            .changes
            .iter()
            .find(|c| c.probe == OmissionProbeKind::NearestFlip)
            .expect("nearest_flip on (20, 40)");
        assert_eq!(flip2.probe_value.as_deref(), Some("20"));
        assert_eq!(flip2.flip_distance, Some(Rational::from_int(20)));
        assert_eq!(flip2.attained, Some(false));
        assert_eq!(flip2.witness_value.as_deref(), Some("35"));
        assert_eq!(
            flip2.to,
            Outcome::Determined(ScalarValue::Num(Rational::from_int(5)))
        );

        // Repro 3: missing base (no default) where f(mid=50) == 50 == base_out.
        let g3 = FormulaGraph::from_json_str(
            r#"{
              "schema": "graphula/v1",
              "id": "midpoint-root-3",
              "title": "Midpoint Root 3",
              "params": [{"name": "x", "min": "0", "max": "100"}],
              "nodes": [{
                "id": "y",
                "expr": {
                  "op": "when",
                  "cond": {"op": "param_missing", "name": "x"},
                  "then": {"op": "const", "value": "50"},
                  "else": {"op": "param", "name": "x"}
                }
              }]
            }"#,
        )
        .expect("valid");
        let rep3 = audit_omissions(&g3, &records, &["y".into()], OmissionConfig::default())
            .expect("audit");
        let flip3 = rep3.items[0]
            .changes
            .iter()
            .find(|c| c.probe == OmissionProbeKind::NearestFlip)
            .expect("nearest_flip when missing base equals midpoint");
        assert_eq!(flip3.probe_value.as_deref(), Some("75"));
        assert_eq!(
            flip3.to,
            Outcome::Determined(ScalarValue::Num(Rational::from_int(75)))
        );
    }

    #[test]
    fn omissions_proves_point_regime_with_sloped_formula_matching_base_safe() {
        let g1 = FormulaGraph::from_json_str(
            r#"{
              "schema": "graphula/v1",
              "id": "point-eq-slope",
              "title": "Point Eq Slope",
              "params": [{"name": "x", "min": "0", "max": "100", "default": "0"}],
              "nodes": [{
                "id": "y",
                "expr": {
                  "op": "when",
                  "cond": {"op": "param_missing", "name": "x"},
                  "then": {"op": "const", "value": "10"},
                  "else": {
                    "op": "when",
                    "cond": {"op": "cmp", "cmp": "==", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "const", "value": "10"}},
                    "then": {"op": "param", "name": "x"},
                    "else": {"op": "const", "value": "10"}
                  }
                }
              }]
            }"#,
        )
        .expect("valid");
        let records = parse_batch_jsonl(r#"{"id":"r1","params":{}}"#).expect("parse");
        let rep1 = audit_omissions(&g1, &records, &["y".into()], OmissionConfig::default())
            .expect("audit");
        assert_eq!(rep1.items[0].safe_inputs, vec!["x".to_string()]);
        assert!(!rep1.has_unsafe_assumptions());

        // Degenerate point domain min == max == 5 with sloped formula 2*x == 10.
        let g2 = FormulaGraph::from_json_str(
            r#"{
              "schema": "graphula/v1",
              "id": "point-domain-slope",
              "title": "Point Domain Slope",
              "params": [{"name": "x", "min": "5", "max": "5", "default": "5"}],
              "nodes": [{
                "id": "y",
                "expr": {
                  "op": "when",
                  "cond": {"op": "param_missing", "name": "x"},
                  "then": {"op": "const", "value": "10"},
                  "else": {"op": "scale", "factor": "2", "expr": {"op": "param", "name": "x"}}
                }
              }]
            }"#,
        )
        .expect("valid");
        let rep2 = audit_omissions(&g2, &records, &["y".into()], OmissionConfig::default())
            .expect("audit");
        assert_eq!(rep2.items[0].safe_inputs, vec!["x".to_string()]);
        assert!(!rep2.has_unsafe_assumptions());
    }

    #[test]
    fn omissions_does_not_mark_mutually_pruned_omitted_and_inputs_safe() {
        let g = FormulaGraph::from_json_str(
            r#"{
              "schema": "graphula/v1",
              "id": "mutual-and",
              "title": "Mutual Pruning AND",
              "params": [
                {"name": "a", "min": "0", "max": "100", "default": "0"},
                {"name": "b", "min": "0", "max": "100", "default": "0"}
              ],
              "nodes": [{
                "id": "verdict",
                "expr": {
                  "op": "when",
                  "cond": {
                    "op": "and",
                    "args": [
                      {"op": "cmp", "cmp": ">=", "lhs": {"op": "param", "name": "a"}, "rhs": {"op": "const", "value": "50"}},
                      {"op": "cmp", "cmp": ">=", "lhs": {"op": "param", "name": "b"}, "rhs": {"op": "const", "value": "50"}}
                    ]
                  },
                  "then": {"op": "sym", "value": "block"},
                  "else": {"op": "sym", "value": "benign"}
                }
              }]
            }"#,
        )
        .expect("valid");
        let records = parse_batch_jsonl(r#"{"id":"r1","params":{}}"#).expect("parse");
        let rep = audit_omissions(&g, &records, &["verdict".into()], OmissionConfig::default())
            .expect("audit");
        assert!(rep.items[0].safe_inputs.is_empty());
        assert_eq!(rep.records_with_unproven, 1);
        assert_eq!(rep.items[0].unproven_inputs.len(), 2);
        assert!(rep.items[0]
            .unproven_inputs
            .iter()
            .all(|u| u.reason == "joint_omission_interaction"));
        assert!(rep.has_unsafe_assumptions());
    }

    #[test]
    fn omissions_empty_corpus_preserves_strict_missing() {
        let g = sample_policy_graph();
        let rep = audit_omissions(
            &g,
            &[],
            &["verdict".into()],
            OmissionConfig {
                absent_only: false,
                strict_missing: true,
            },
        )
        .expect("audit");
        assert!(rep.strict_missing);
        assert_eq!(rep.total_records, 0);
        assert!(!rep.has_unsafe_assumptions());
    }
}
