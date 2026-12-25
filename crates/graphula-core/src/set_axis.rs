use std::collections::{BTreeMap, BTreeSet};

use graphula_ir::{
    CircumstanceKind, Condition, Expr, FormulaGraph, JsonValue, Outcome, Rational, SCHEMA_V1,
};

use crate::engine::{eval_point, select_outputs, BoundaryKind, StateInput};
use crate::optimize::Constraint;
use crate::pwa::{CoreError, ScalarValue};

/// Default maximum number of active (non-pruned) members enumerated on a discrete set axis (`2^16 = 65536`).
pub const DEFAULT_MAX_SET_BITS: usize = 16;

/// Hard upper ceiling on active set-axis members at untrusted boundaries (`2^16 = 65536` subsets).
pub const MAX_SET_BITS_CEILING: usize = 16;

/// Formats a set of circumstance member names as a canonical compact JSON array string.
pub fn format_set_exact(set: &BTreeSet<String>) -> String {
    JsonValue::Array(set.iter().map(|s| JsonValue::Str(s.clone())).collect()).to_compact_string()
}

fn validate_max_bits(max_bits: usize) -> Result<usize, CoreError> {
    if max_bits > MAX_SET_BITS_CEILING {
        return Err(CoreError::InvalidInput(format!(
            "set-axis bit limit ({}) exceeds ceiling ({})",
            max_bits, MAX_SET_BITS_CEILING
        )));
    }
    Ok(max_bits)
}

fn collect_refs_in_cond(cond: &Condition, refs: &mut Vec<String>) {
    match cond {
        Condition::Cmp { lhs, rhs, .. } => {
            collect_refs_in_expr(lhs, refs);
            collect_refs_in_expr(rhs, refs);
        }
        Condition::SymEq { expr, .. }
        | Condition::SymIn { expr, .. }
        | Condition::HasTag { expr, .. } => collect_refs_in_expr(expr, refs),
        Condition::CircumstanceEq { .. }
        | Condition::CircumstanceIn { .. }
        | Condition::SetIntersects { .. }
        | Condition::SetContains { .. }
        | Condition::SetSubset { .. }
        | Condition::ParamMissing(_) => {}
        Condition::And(args) | Condition::Or(args) => {
            for c in args {
                collect_refs_in_cond(c, refs);
            }
        }
        Condition::Not(inner) => collect_refs_in_cond(inner, refs),
    }
}

fn collect_refs_in_expr(expr: &Expr, refs: &mut Vec<String>) {
    match expr {
        Expr::Const(_)
        | Expr::Param(_)
        | Expr::Sym(_)
        | Expr::Tags(_)
        | Expr::Unresolved(_)
        | Expr::OutsideScope(_) => {}
        Expr::Ref(nid) => refs.push(nid.clone()),
        Expr::Add(a, b) | Expr::Sub(a, b) | Expr::Mul(a, b) | Expr::SetDiff(a, b) => {
            collect_refs_in_expr(a, refs);
            collect_refs_in_expr(b, refs);
        }
        Expr::Scale { expr, .. }
        | Expr::Clamp { expr, .. }
        | Expr::Brackets { input: expr, .. } => {
            collect_refs_in_expr(expr, refs);
        }
        Expr::Min(args) | Expr::Max(args) | Expr::SetUnion(args) => {
            for a in args {
                collect_refs_in_expr(a, refs);
            }
        }
        Expr::TagIf { cond, .. } => collect_refs_in_cond(cond, refs),
        Expr::When {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            collect_refs_in_cond(cond, refs);
            collect_refs_in_expr(then_expr, refs);
            collect_refs_in_expr(else_expr, refs);
        }
        Expr::FirstMatch {
            cases,
            default_expr,
            ..
        } => {
            for c in cases {
                collect_refs_in_cond(&c.cond, refs);
                collect_refs_in_expr(&c.then_expr, refs);
            }
            collect_refs_in_expr(default_expr, refs);
        }
        Expr::LinearPhaseout { base, metric, .. } => {
            collect_refs_in_expr(base, refs);
            collect_refs_in_expr(metric, refs);
        }
    }
}

fn collect_members_in_cond(
    cond: &Condition,
    axis: &str,
    universe: &BTreeSet<String>,
    out: &mut BTreeSet<String>,
) {
    match cond {
        Condition::Cmp { lhs, rhs, .. } => {
            collect_members_in_expr(lhs, axis, universe, out);
            collect_members_in_expr(rhs, axis, universe, out);
        }
        Condition::SymEq { expr, .. }
        | Condition::SymIn { expr, .. }
        | Condition::HasTag { expr, .. } => collect_members_in_expr(expr, axis, universe, out),
        Condition::CircumstanceEq { .. }
        | Condition::CircumstanceIn { .. }
        | Condition::ParamMissing(_) => {}
        Condition::SetIntersects { name, values } | Condition::SetContains { name, values } => {
            if name == axis {
                for v in values {
                    out.insert(v.clone());
                }
            }
        }
        Condition::SetSubset { name, values } => {
            if name == axis {
                // `S ⊆ V` depends on whether any element OUTSIDE `V` is present in `S`.
                // Elements inside `V` cannot affect `S ⊆ V`.
                let allowed: BTreeSet<&str> = values.iter().map(String::as_str).collect();
                for u in universe {
                    if !allowed.contains(u.as_str()) {
                        out.insert(u.clone());
                    }
                }
            }
        }
        Condition::And(args) | Condition::Or(args) => {
            for c in args {
                collect_members_in_cond(c, axis, universe, out);
            }
        }
        Condition::Not(inner) => collect_members_in_cond(inner, axis, universe, out),
    }
}

fn collect_members_in_expr(
    expr: &Expr,
    axis: &str,
    universe: &BTreeSet<String>,
    out: &mut BTreeSet<String>,
) {
    match expr {
        Expr::Const(_)
        | Expr::Param(_)
        | Expr::Sym(_)
        | Expr::Tags(_)
        | Expr::Ref(_)
        | Expr::Unresolved(_)
        | Expr::OutsideScope(_) => {}
        Expr::Add(a, b) | Expr::Sub(a, b) | Expr::Mul(a, b) | Expr::SetDiff(a, b) => {
            collect_members_in_expr(a, axis, universe, out);
            collect_members_in_expr(b, axis, universe, out);
        }
        Expr::Scale { expr, .. }
        | Expr::Clamp { expr, .. }
        | Expr::Brackets { input: expr, .. } => {
            collect_members_in_expr(expr, axis, universe, out);
        }
        Expr::Min(args) | Expr::Max(args) | Expr::SetUnion(args) => {
            for a in args {
                collect_members_in_expr(a, axis, universe, out);
            }
        }
        Expr::TagIf { cond, .. } => collect_members_in_cond(cond, axis, universe, out),
        Expr::When {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            collect_members_in_cond(cond, axis, universe, out);
            collect_members_in_expr(then_expr, axis, universe, out);
            collect_members_in_expr(else_expr, axis, universe, out);
        }
        Expr::FirstMatch {
            cases,
            default_expr,
            ..
        } => {
            for c in cases {
                collect_members_in_cond(&c.cond, axis, universe, out);
                collect_members_in_expr(&c.then_expr, axis, universe, out);
            }
            collect_members_in_expr(default_expr, axis, universe, out);
        }
        Expr::LinearPhaseout { base, metric, .. } => {
            collect_members_in_expr(base, axis, universe, out);
            collect_members_in_expr(metric, axis, universe, out);
        }
    }
}

/// Collects every member of set circumstance `axis` syntactically read by nodes reachable from
/// `output_ids`. Any universe member absent from the returned set is mathematically guaranteed
/// to have zero effect on `output_ids` across all evaluations where `axis` is determined.
pub fn collect_read_set_members(
    graph: &FormulaGraph,
    axis: &str,
    output_ids: &[String],
) -> Result<BTreeSet<String>, CoreError> {
    let cdef = graph.circumstance_def(axis).ok_or_else(|| {
        CoreError::InvalidInput(format!(
            "axis '{}' is not a declared circumstance of '{}'",
            axis, graph.id
        ))
    })?;
    if cdef.kind != CircumstanceKind::Set {
        return Err(CoreError::InvalidInput(format!(
            "circumstance '{}' is scalar-valued, not kind 'set'",
            axis
        )));
    }
    let universe: BTreeSet<String> = cdef.values.iter().cloned().collect();
    let mut visited: BTreeSet<String> = BTreeSet::new();
    let mut stack: Vec<String> = output_ids.to_vec();
    while let Some(nid) = stack.pop() {
        if !visited.insert(nid.clone()) {
            continue;
        }
        if let Some(node) = graph.node_def(&nid) {
            let mut refs = Vec::new();
            collect_refs_in_expr(&node.expr, &mut refs);
            for r in refs {
                if !visited.contains(&r) {
                    stack.push(r);
                }
            }
        }
    }
    let mut read = BTreeSet::new();
    for nid in &visited {
        if let Some(node) = graph.node_def(nid) {
            collect_members_in_expr(&node.expr, axis, &universe, &mut read);
        }
    }
    Ok(read)
}

fn mask_to_set(members: &[String], mask: usize) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    for (i, m) in members.iter().enumerate() {
        if (mask >> i) & 1 == 1 {
            set.insert(m.clone());
        }
    }
    set
}

type OutputDiffs = (
    BTreeMap<String, Rational>,
    BTreeMap<String, (String, String)>,
    BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>,
);

fn diff_output_maps(
    a: &BTreeMap<String, Outcome<ScalarValue>>,
    b: &BTreeMap<String, Outcome<ScalarValue>>,
    out_ids: &[String],
) -> Result<OutputDiffs, CoreError> {
    let mut value_jumps = BTreeMap::new();
    let mut label_flips = BTreeMap::new();
    let mut tag_flips = BTreeMap::new();
    for oid in out_ids {
        match (a.get(oid), b.get(oid)) {
            (
                Some(Outcome::Determined(ScalarValue::Num(va))),
                Some(Outcome::Determined(ScalarValue::Num(vb))),
            ) if va != vb => {
                let d = vb.checked_sub(*va)?;
                value_jumps.insert(oid.clone(), d);
            }
            (
                Some(Outcome::Determined(ScalarValue::Sym(sa))),
                Some(Outcome::Determined(ScalarValue::Sym(sb))),
            ) if sa != sb => {
                label_flips.insert(oid.clone(), (sa.clone(), sb.clone()));
            }
            (
                Some(Outcome::Determined(ScalarValue::Set(sa))),
                Some(Outcome::Determined(ScalarValue::Set(sb))),
            ) if sa != sb => {
                let added: BTreeSet<String> = sb.difference(sa).cloned().collect();
                let removed: BTreeSet<String> = sa.difference(sb).cloned().collect();
                tag_flips.insert(oid.clone(), (added, removed));
            }
            _ => {}
        }
    }
    Ok((value_jumps, label_flips, tag_flips))
}

/// One distinct output/provenance regime over a set-valued circumstance axis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetRegime {
    pub index: usize,
    pub subset_count: usize,
    pub coverage_fraction: Rational,
    pub must_include: BTreeSet<String>,
    pub must_exclude: BTreeSet<String>,
    pub witness: BTreeSet<String>,
    pub outputs: BTreeMap<String, Outcome<ScalarValue>>,
    pub active_branches: BTreeSet<String>,
    pub citations: BTreeSet<String>,
}

/// One single-member add/remove transition between distinct regimes on a set-valued axis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetTransition {
    pub from_regime: usize,
    pub to_regime: usize,
    pub member: String,
    pub action: String,
    pub witness_from: BTreeSet<String>,
    pub witness_to: BTreeSet<String>,
    pub value_jumps: BTreeMap<String, Rational>,
    pub label_flips: BTreeMap<String, (String, String)>,
    pub tag_flips: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>,
    pub activated_branches: BTreeSet<String>,
    pub deactivated_branches: BTreeSet<String>,
}

/// Exact discrete regime atlas over a `kind: "set"` circumstance axis with cone-of-influence pruning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetAtlas {
    pub graph_id: String,
    pub axis: String,
    pub outputs: Vec<String>,
    pub universe: Vec<String>,
    pub active_members: Vec<String>,
    pub pruned_members: Vec<String>,
    pub total_subsets: usize,
    pub circumstances: BTreeMap<String, String>,
    pub set_circumstances: BTreeMap<String, BTreeSet<String>>,
    pub missing_circumstances: BTreeSet<String>,
    pub fixed_params: BTreeMap<String, Option<Rational>>,
    pub defaulted: BTreeSet<String>,
    pub regimes: Vec<SetRegime>,
    pub transitions: Vec<SetTransition>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct EvalSig {
    outputs: BTreeMap<String, OutcomeKey>,
    active_branches: BTreeSet<String>,
    citations: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum OutcomeKey {
    Num(Rational),
    Sym(String),
    Set(BTreeSet<String>),
    Unresolved(String),
    OutsideScope(String),
}

fn outcome_key(o: &Outcome<ScalarValue>) -> OutcomeKey {
    match o {
        Outcome::Determined(ScalarValue::Num(r)) => OutcomeKey::Num(*r),
        Outcome::Determined(ScalarValue::Sym(s)) => OutcomeKey::Sym(s.clone()),
        Outcome::Determined(ScalarValue::Set(s)) => OutcomeKey::Set(s.clone()),
        Outcome::Unresolved(m) => OutcomeKey::Unresolved(m.clone()),
        Outcome::OutsideScope(b) => OutcomeKey::OutsideScope(b.clone()),
    }
}

fn make_sig(
    outputs: &BTreeMap<String, Outcome<ScalarValue>>,
    active_branches: &BTreeSet<String>,
    citations: &BTreeSet<String>,
) -> EvalSig {
    EvalSig {
        outputs: outputs
            .iter()
            .map(|(k, v)| (k.clone(), outcome_key(v)))
            .collect(),
        active_branches: active_branches.clone(),
        citations: citations.clone(),
    }
}

/// Computes an exact discrete regime atlas across all subsets of a `kind: "set"` circumstance,
/// applying both syntactic and semantic cone-of-influence pruning to drop unread or masked members.
pub fn discretize_set_axis(
    graph: &FormulaGraph,
    axis: &str,
    state: &StateInput,
    requested_outputs: &[String],
    max_bits: usize,
) -> Result<SetAtlas, CoreError> {
    let max_bits = validate_max_bits(max_bits)?;
    let cdef = graph.circumstance_def(axis).ok_or_else(|| {
        CoreError::InvalidInput(format!(
            "axis '{}' is not a declared circumstance of '{}'",
            axis, graph.id
        ))
    })?;
    if cdef.kind != CircumstanceKind::Set {
        return Err(CoreError::InvalidInput(format!(
            "circumstance '{}' is scalar-valued, not kind 'set'",
            axis
        )));
    }
    if state.circumstances.contains_key(axis) {
        return Err(CoreError::InvalidInput(format!(
            "circumstance '{}' is set-valued; cannot be supplied as a scalar string",
            axis
        )));
    }
    let out_ids = select_outputs(graph, requested_outputs)?;
    let read_set = collect_read_set_members(graph, axis, &out_ids)?;
    if read_set.len() > max_bits {
        return Err(CoreError::CellLimitExceeded(1usize << max_bits));
    }
    let read_members: Vec<String> = read_set.iter().cloned().collect();
    let k = read_members.len();
    let total_raw = 1usize << k;

    // Prepare base sweep state with `axis` driven by enumeration.
    let plan = crate::plan::EvalPlan::compile(graph)?;
    let mut scratch = crate::plan::EvalScratch::new();
    let mut sweep_state = state.clone();
    sweep_state.missing_circumstances.remove(axis);
    sweep_state
        .set_circumstances
        .insert(axis.to_string(), BTreeSet::new());
    let base_check = plan.eval_point_by_names(&sweep_state, &out_ids, &mut scratch)?;

    type EvalTuple = (
        BTreeMap<String, Outcome<ScalarValue>>,
        BTreeSet<String>,
        BTreeSet<String>,
    );
    let mut sigs: Vec<EvalSig> = Vec::with_capacity(total_raw);
    let mut evals: Vec<EvalTuple> = Vec::with_capacity(total_raw);
    sigs.push(make_sig(
        &base_check.outputs,
        &base_check.active_branches,
        &base_check.citations,
    ));
    evals.push((
        base_check.outputs,
        base_check.active_branches,
        base_check.citations,
    ));
    for mask in 1..total_raw {
        sweep_state
            .set_circumstances
            .insert(axis.to_string(), mask_to_set(&read_members, mask));
        let ev = plan.eval_point_by_names(&sweep_state, &out_ids, &mut scratch)?;
        sigs.push(make_sig(&ev.outputs, &ev.active_branches, &ev.citations));
        evals.push((ev.outputs, ev.active_branches, ev.citations));
    }

    // Semantic cone-of-influence pruning: drop read members that have zero effect under fixed state.
    let mut active_bit_indices: Vec<usize> = Vec::new();
    for bit in 0..k {
        let step = 1usize << bit;
        let mut invariant = true;
        for mask in 0..total_raw {
            if (mask & step) == 0 && sigs[mask] != sigs[mask | step] {
                invariant = false;
                break;
            }
        }
        if !invariant {
            active_bit_indices.push(bit);
        }
    }

    let active_members: Vec<String> = active_bit_indices
        .iter()
        .map(|&b| read_members[b].clone())
        .collect();
    let active_set: BTreeSet<&str> = active_members.iter().map(String::as_str).collect();
    let pruned_members: Vec<String> = cdef
        .values
        .iter()
        .filter(|v| !active_set.contains(v.as_str()))
        .cloned()
        .collect();

    let k_act = active_members.len();
    let total_subsets = 1usize << k_act;

    // Map each active mask back to its original mask (pruned bits = 0) and group by signature.
    let mut active_to_orig: Vec<usize> = Vec::with_capacity(total_subsets);
    let mut groups: BTreeMap<EvalSig, Vec<usize>> = BTreeMap::new();
    for amask in 0..total_subsets {
        let mut orig = 0usize;
        for (new_bit, &old_bit) in active_bit_indices.iter().enumerate() {
            if (amask >> new_bit) & 1 == 1 {
                orig |= 1usize << old_bit;
            }
        }
        active_to_orig.push(orig);
        groups.entry(sigs[orig].clone()).or_default().push(amask);
    }

    // Build regimes sorted deterministically by (witness.len(), witness).
    let mut raw_regimes: Vec<(BTreeSet<String>, Vec<usize>, usize)> = Vec::new();
    for (_sig, masks) in groups {
        let mut best_witness = mask_to_set(&active_members, masks[0]);
        for &m in &masks[1..] {
            let cand = mask_to_set(&active_members, m);
            if cand.len() < best_witness.len()
                || (cand.len() == best_witness.len() && cand < best_witness)
            {
                best_witness = cand;
            }
        }
        let sample_orig = active_to_orig[masks[0]];
        raw_regimes.push((best_witness, masks, sample_orig));
    }
    raw_regimes.sort_by(|a, b| a.0.len().cmp(&b.0.len()).then_with(|| a.0.cmp(&b.0)));

    let mut amask_to_regime: Vec<usize> = vec![0; total_subsets];
    let mut regimes: Vec<SetRegime> = Vec::with_capacity(raw_regimes.len());
    let all_bits_mask = if k_act == 0 {
        0usize
    } else {
        (1usize << k_act) - 1
    };

    for (idx, (witness, masks, sample_orig)) in raw_regimes.into_iter().enumerate() {
        let mut and_mask = all_bits_mask;
        let mut or_mask = 0usize;
        for &m in &masks {
            amask_to_regime[m] = idx;
            and_mask &= m;
            or_mask |= m;
        }
        let must_include = mask_to_set(&active_members, and_mask);
        let must_exclude = mask_to_set(&active_members, all_bits_mask & !or_mask);
        let subset_count = masks.len();
        let coverage_fraction = Rational::new(subset_count as i128, total_subsets as i128)?;
        let (outputs, active_branches, citations) = evals[sample_orig].clone();
        regimes.push(SetRegime {
            index: idx,
            subset_count,
            coverage_fraction,
            must_include,
            must_exclude,
            witness,
            outputs,
            active_branches,
            citations,
        });
    }

    // Deduplicated single-member flip transitions between distinct regimes.
    type EdgeKey = (usize, usize, String, String);
    type EdgeWitness = (BTreeSet<String>, BTreeSet<String>);
    let mut best_edges: BTreeMap<EdgeKey, EdgeWitness> = BTreeMap::new();
    for amask in 0..total_subsets {
        let from_reg = amask_to_regime[amask];
        for (bit, member) in active_members.iter().enumerate() {
            let next_mask = amask ^ (1usize << bit);
            let to_reg = amask_to_regime[next_mask];
            if from_reg == to_reg {
                continue;
            }
            let action = if (amask >> bit) & 1 == 0 {
                "add".to_string()
            } else {
                "remove".to_string()
            };
            let w_from = mask_to_set(&active_members, amask);
            let w_to = mask_to_set(&active_members, next_mask);
            let key = (from_reg, to_reg, member.clone(), action);
            match best_edges.get(&key) {
                None => {
                    best_edges.insert(key, (w_from, w_to));
                }
                Some((prev_from, _)) => {
                    if w_from.len() < prev_from.len()
                        || (w_from.len() == prev_from.len() && w_from < *prev_from)
                    {
                        best_edges.insert(key, (w_from, w_to));
                    }
                }
            }
        }
    }

    let mut transitions = Vec::with_capacity(best_edges.len());
    for ((from_regime, to_regime, member, action), (witness_from, witness_to)) in best_edges {
        let a = &regimes[from_regime];
        let b = &regimes[to_regime];
        let (value_jumps, label_flips, tag_flips) =
            diff_output_maps(&a.outputs, &b.outputs, &out_ids)?;
        let activated_branches = b
            .active_branches
            .difference(&a.active_branches)
            .cloned()
            .collect();
        let deactivated_branches = a
            .active_branches
            .difference(&b.active_branches)
            .cloned()
            .collect();
        transitions.push(SetTransition {
            from_regime,
            to_regime,
            member,
            action,
            witness_from,
            witness_to,
            value_jumps,
            label_flips,
            tag_flips,
            activated_branches,
            deactivated_branches,
        });
    }

    let mut fixed_sets = base_check.set_circumstances;
    fixed_sets.remove(axis);
    let mut defaulted = base_check.defaulted;
    defaulted.remove(axis);

    Ok(SetAtlas {
        graph_id: graph.id.clone(),
        axis: axis.to_string(),
        outputs: out_ids,
        universe: cdef.values.clone(),
        active_members,
        pruned_members,
        total_subsets,
        circumstances: base_check.circumstances,
        set_circumstances: fixed_sets,
        missing_circumstances: base_check.missing_circumstances,
        fixed_params: base_check.params,
        defaulted,
        regimes,
        transitions,
    })
}

/// One grouped output migration between graph A and graph B over a set-valued circumstance axis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetMigration {
    pub subset_count: usize,
    pub fraction: Rational,
    pub witness: BTreeSet<String>,
    pub outputs_a: BTreeMap<String, Outcome<ScalarValue>>,
    pub outputs_b: BTreeMap<String, Outcome<ScalarValue>>,
    pub value_jumps: BTreeMap<String, Rational>,
    pub label_flips: BTreeMap<String, (String, String)>,
    pub tag_flips: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>,
}

/// Exact transition diff between two graphs over a shared `kind: "set"` circumstance axis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetTransitionReport {
    pub graph_a_id: String,
    pub graph_b_id: String,
    pub axis: String,
    pub outputs: Vec<String>,
    pub universe: Vec<String>,
    pub active_members: Vec<String>,
    pub pruned_members: Vec<String>,
    pub total_subsets: usize,
    pub changed_subsets: usize,
    pub changed_fraction: Rational,
    pub migrations: Vec<SetMigration>,
}

/// Exact common-refinement transition diff between two graphs along a shared `kind: "set"` axis.
#[allow(clippy::too_many_arguments)]
pub fn transition_set_axis(
    graph_a: &FormulaGraph,
    graph_b: &FormulaGraph,
    axis: &str,
    state_a: &StateInput,
    state_b: &StateInput,
    requested_outputs: &[String],
    max_bits: usize,
) -> Result<SetTransitionReport, CoreError> {
    let max_bits = validate_max_bits(max_bits)?;
    let ca = graph_a.circumstance_def(axis).ok_or_else(|| {
        CoreError::InvalidInput(format!(
            "axis '{}' is not a declared circumstance of '{}'",
            axis, graph_a.id
        ))
    })?;
    let cb = graph_b.circumstance_def(axis).ok_or_else(|| {
        CoreError::InvalidInput(format!(
            "axis '{}' is not a declared circumstance of '{}'",
            axis, graph_b.id
        ))
    })?;
    if ca.kind != CircumstanceKind::Set || cb.kind != CircumstanceKind::Set {
        return Err(CoreError::InvalidInput(format!(
            "set transition requires '{}' to have kind 'set' in both graphs",
            axis
        )));
    }
    let ua: BTreeSet<String> = ca.values.iter().cloned().collect();
    let ub: BTreeSet<String> = cb.values.iter().cloned().collect();
    if ua != ub {
        return Err(CoreError::InvalidInput(format!(
            "set circumstance '{}' universe differs between '{}' and '{}'",
            axis, graph_a.id, graph_b.id
        )));
    }
    if state_a.circumstances.contains_key(axis) || state_b.circumstances.contains_key(axis) {
        return Err(CoreError::InvalidInput(format!(
            "circumstance '{}' is set-valued; cannot be supplied as a scalar string",
            axis
        )));
    }

    let out_ids = if requested_outputs.is_empty() {
        let a_ids = select_outputs(graph_a, &[])?;
        let b_set: BTreeSet<String> = graph_b.nodes.iter().map(|n| n.id.clone()).collect();
        let common: Vec<String> = a_ids.into_iter().filter(|id| b_set.contains(id)).collect();
        if common.is_empty() {
            return Err(CoreError::InvalidInput(
                "graphs share no common output node ids; specify --output explicitly".to_string(),
            ));
        }
        common
    } else {
        for o in requested_outputs {
            if graph_a.node_def(o).is_none() {
                return Err(CoreError::InvalidInput(format!(
                    "output '{}' not found in graph A ('{}')",
                    o, graph_a.id
                )));
            }
            if graph_b.node_def(o).is_none() {
                return Err(CoreError::InvalidInput(format!(
                    "output '{}' not found in graph B ('{}')",
                    o, graph_b.id
                )));
            }
        }
        requested_outputs.to_vec()
    };

    let mut read_set = collect_read_set_members(graph_a, axis, &out_ids)?;
    read_set.extend(collect_read_set_members(graph_b, axis, &out_ids)?);
    if read_set.len() > max_bits {
        return Err(CoreError::CellLimitExceeded(1usize << max_bits));
    }
    let read_members: Vec<String> = read_set.iter().cloned().collect();
    let k = read_members.len();
    let total_raw = 1usize << k;

    let mut st_a = state_a.clone();
    st_a.missing_circumstances.remove(axis);
    let mut st_b = state_b.clone();
    st_b.missing_circumstances.remove(axis);

    let mut outs_a: Vec<BTreeMap<String, Outcome<ScalarValue>>> = Vec::with_capacity(total_raw);
    let mut outs_b: Vec<BTreeMap<String, Outcome<ScalarValue>>> = Vec::with_capacity(total_raw);
    let mut keys_pair: Vec<(BTreeMap<String, OutcomeKey>, BTreeMap<String, OutcomeKey>)> =
        Vec::with_capacity(total_raw);

    let plan_a = crate::plan::EvalPlan::compile(graph_a)?;
    let plan_b = crate::plan::EvalPlan::compile(graph_b)?;
    let mut scratch_a = crate::plan::EvalScratch::new();
    let mut scratch_b = crate::plan::EvalScratch::new();

    for mask in 0..total_raw {
        let s = mask_to_set(&read_members, mask);
        st_a.set_circumstances.insert(axis.to_string(), s.clone());
        st_b.set_circumstances.insert(axis.to_string(), s);
        let eva = plan_a.eval_point_by_names(&st_a, &out_ids, &mut scratch_a)?;
        let evb = plan_b.eval_point_by_names(&st_b, &out_ids, &mut scratch_b)?;
        let ka: BTreeMap<String, OutcomeKey> = eva
            .outputs
            .iter()
            .map(|(id, v)| (id.clone(), outcome_key(v)))
            .collect();
        let kb: BTreeMap<String, OutcomeKey> = evb
            .outputs
            .iter()
            .map(|(id, v)| (id.clone(), outcome_key(v)))
            .collect();
        keys_pair.push((ka, kb));
        outs_a.push(eva.outputs);
        outs_b.push(evb.outputs);
    }

    // Semantic pruning: drop members invariant in both graph A and graph B.
    let mut active_bits = Vec::new();
    for bit in 0..k {
        let step = 1usize << bit;
        let mut invariant = true;
        for mask in 0..total_raw {
            if (mask & step) == 0 && keys_pair[mask] != keys_pair[mask | step] {
                invariant = false;
                break;
            }
        }
        if !invariant {
            active_bits.push(bit);
        }
    }
    let active_members: Vec<String> = active_bits
        .iter()
        .map(|&b| read_members[b].clone())
        .collect();
    let active_set: BTreeSet<&str> = active_members.iter().map(String::as_str).collect();
    let pruned_members: Vec<String> = ca
        .values
        .iter()
        .filter(|v| !active_set.contains(v.as_str()))
        .cloned()
        .collect();

    let k_act = active_members.len();
    let total_subsets = 1usize << k_act;
    let mut changed_subsets = 0usize;
    type OutcomePairKey = (BTreeMap<String, OutcomeKey>, BTreeMap<String, OutcomeKey>);
    type MigrationAcc = (usize, BTreeSet<String>, usize);
    let mut mig_groups: BTreeMap<OutcomePairKey, MigrationAcc> = BTreeMap::new();

    for amask in 0..total_subsets {
        let mut orig = 0usize;
        for (nb, &ob) in active_bits.iter().enumerate() {
            if (amask >> nb) & 1 == 1 {
                orig |= 1usize << ob;
            }
        }
        if keys_pair[orig].0 != keys_pair[orig].1 {
            changed_subsets += 1;
            let cand = mask_to_set(&active_members, amask);
            mig_groups
                .entry(keys_pair[orig].clone())
                .and_modify(|(cnt, wit, _)| {
                    *cnt += 1;
                    if cand.len() < wit.len() || (cand.len() == wit.len() && cand < *wit) {
                        *wit = cand.clone();
                    }
                })
                .or_insert((1, cand, orig));
        }
    }

    let changed_fraction = Rational::new(changed_subsets as i128, total_subsets as i128)?;
    let mut migrations: Vec<SetMigration> = Vec::with_capacity(mig_groups.len());
    for (_key, (subset_count, witness, sample_orig)) in mig_groups {
        let fraction = Rational::new(subset_count as i128, total_subsets as i128)?;
        let oa = outs_a[sample_orig].clone();
        let ob = outs_b[sample_orig].clone();
        let (value_jumps, label_flips, tag_flips) = diff_output_maps(&oa, &ob, &out_ids)?;
        migrations.push(SetMigration {
            subset_count,
            fraction,
            witness,
            outputs_a: oa,
            outputs_b: ob,
            value_jumps,
            label_flips,
            tag_flips,
        });
    }
    migrations.sort_by(|a, b| {
        b.subset_count
            .cmp(&a.subset_count)
            .then_with(|| a.witness.len().cmp(&b.witness.len()))
            .then_with(|| a.witness.cmp(&b.witness))
    });

    Ok(SetTransitionReport {
        graph_a_id: graph_a.id.clone(),
        graph_b_id: graph_b.id.clone(),
        axis: axis.to_string(),
        outputs: out_ids,
        universe: ca.values.clone(),
        active_members,
        pruned_members,
        total_subsets,
        changed_subsets,
        changed_fraction,
        migrations,
    })
}

/// One minimal set-edit counterfactual (`add` + `remove` members) flipping a set circumstance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetFlipCandidate {
    pub add: Vec<String>,
    pub remove: Vec<String>,
    pub distance: usize,
    pub target_set: BTreeSet<String>,
    pub outputs_at_target: BTreeMap<String, Outcome<ScalarValue>>,
    pub active_branches: BTreeSet<String>,
    pub citations: BTreeSet<String>,
}

/// Report returned by exact minimal set-edit `flip_set_axis`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlipSetReport {
    pub graph_id: String,
    pub axis: String,
    pub start_set: BTreeSet<String>,
    pub start_outputs: BTreeMap<String, Outcome<ScalarValue>>,
    pub targets: Vec<Constraint>,
    pub already_satisfied: bool,
    pub active_members: Vec<String>,
    pub pruned_members: Vec<String>,
    pub best: Option<SetFlipCandidate>,
    pub candidates: Vec<SetFlipCandidate>,
}

/// Generates all combinations of `choose` indices from `0..n` in lexicographical order.
fn for_each_combination<F>(n: usize, choose: usize, mut f: F) -> Result<(), CoreError>
where
    F: FnMut(&[usize]) -> Result<(), CoreError>,
{
    if choose == 0 {
        f(&[])?;
        return Ok(());
    }
    if choose > n {
        return Ok(());
    }
    let mut idxs: Vec<usize> = (0..choose).collect();
    loop {
        f(&idxs)?;
        let mut pos = choose;
        while pos > 0 {
            pos -= 1;
            if idxs[pos] != pos + n - choose {
                idxs[pos] += 1;
                for j in (pos + 1)..choose {
                    idxs[j] = idxs[j - 1] + 1;
                }
                break;
            }
            if pos == 0 {
                return Ok(());
            }
        }
    }
}

fn apply_toggles(
    start_set: &BTreeSet<String>,
    members: &[String],
    toggled_indices: &[usize],
) -> (BTreeSet<String>, Vec<String>, Vec<String>) {
    let mut next = start_set.clone();
    let mut add = Vec::new();
    let mut remove = Vec::new();
    for &idx in toggled_indices {
        let m = &members[idx];
        if next.contains(m) {
            next.remove(m);
            remove.push(m.clone());
        } else {
            next.insert(m.clone());
            add.push(m.clone());
        }
    }
    add.sort();
    remove.sort();
    (next, add, remove)
}

/// Finds the exact minimal Hamming-distance set edit (`add` + `remove`) to `axis` that satisfies
/// all `targets`, searching only cone-of-influence read members in increasing edit-distance order.
pub fn flip_set_axis(
    graph: &FormulaGraph,
    axis: &str,
    state: &StateInput,
    targets: &[Constraint],
    extra_outputs: &[String],
    max_bits: usize,
) -> Result<FlipSetReport, CoreError> {
    let max_bits = validate_max_bits(max_bits)?;
    if targets.is_empty() {
        return Err(CoreError::InvalidInput(
            "flip requires at least one --target constraint".to_string(),
        ));
    }
    let cdef = graph.circumstance_def(axis).ok_or_else(|| {
        CoreError::InvalidInput(format!(
            "axis '{}' is not a declared circumstance of '{}'",
            axis, graph.id
        ))
    })?;
    if cdef.kind != CircumstanceKind::Set {
        return Err(CoreError::InvalidInput(format!(
            "circumstance '{}' is scalar-valued, not kind 'set'",
            axis
        )));
    }

    let mut target_node_set: BTreeSet<String> = BTreeSet::new();
    let mut req_nodes: BTreeSet<String> = BTreeSet::new();
    for t in targets {
        target_node_set.insert(t.node_id().to_string());
        req_nodes.insert(t.node_id().to_string());
    }
    for o in extra_outputs {
        if graph.node_def(o).is_none() {
            return Err(CoreError::InvalidInput(format!(
                "unknown output node '{}'",
                o
            )));
        }
        req_nodes.insert(o.clone());
    }
    let target_nodes: Vec<String> = target_node_set.into_iter().collect();
    let node_list: Vec<String> = req_nodes.into_iter().collect();

    let plan = crate::plan::EvalPlan::compile(graph)?;
    let mut scratch = crate::plan::EvalScratch::new();
    let start_eval = plan.eval_point_by_names(state, &node_list, &mut scratch)?;
    let start_set = start_eval
        .set_circumstances
        .get(axis)
        .cloned()
        .ok_or_else(|| {
            CoreError::InvalidInput(format!(
                "flip on set axis '{}' requires a concrete starting set (got missing/unresolved)",
                axis
            ))
        })?;

    let read_set = collect_read_set_members(graph, axis, &target_nodes)?;
    let read_members: Vec<String> = read_set.iter().cloned().collect();
    let pruned_members: Vec<String> = cdef
        .values
        .iter()
        .filter(|v| !read_set.contains(*v))
        .cloned()
        .collect();

    let already_satisfied = targets.iter().all(|c| {
        start_eval
            .outputs
            .get(c.node_id())
            .is_some_and(|v| c.satisfied_by_scalar(v))
    });
    if already_satisfied {
        let cand = SetFlipCandidate {
            add: Vec::new(),
            remove: Vec::new(),
            distance: 0,
            target_set: start_set.clone(),
            outputs_at_target: start_eval.outputs.clone(),
            active_branches: start_eval.active_branches.clone(),
            citations: start_eval.citations.clone(),
        };
        return Ok(FlipSetReport {
            graph_id: graph.id.clone(),
            axis: axis.to_string(),
            start_set,
            start_outputs: start_eval.outputs,
            targets: targets.to_vec(),
            already_satisfied: true,
            active_members: read_members,
            pruned_members,
            best: Some(cand.clone()),
            candidates: vec![cand],
        });
    }

    if read_members.len() > max_bits {
        return Err(CoreError::CellLimitExceeded(1usize << max_bits));
    }

    let mut candidates = Vec::new();
    let mut probe_state = state.clone();
    probe_state.missing_circumstances.remove(axis);

    for dist in 1..=read_members.len() {
        for_each_combination(read_members.len(), dist, |idxs| {
            let (cand_set, add, remove) = apply_toggles(&start_set, &read_members, idxs);
            probe_state
                .set_circumstances
                .insert(axis.to_string(), cand_set.clone());
            let ev = plan.eval_point_by_names(&probe_state, &node_list, &mut scratch)?;
            let ok = targets.iter().all(|c| {
                ev.outputs
                    .get(c.node_id())
                    .is_some_and(|v| c.satisfied_by_scalar(v))
            });
            if ok {
                candidates.push(SetFlipCandidate {
                    add,
                    remove,
                    distance: dist,
                    target_set: cand_set,
                    outputs_at_target: ev.outputs,
                    active_branches: ev.active_branches,
                    citations: ev.citations,
                });
            }
            Ok(())
        })?;
        if !candidates.is_empty() {
            break;
        }
    }

    candidates.sort_by(|a, b| {
        a.distance
            .cmp(&b.distance)
            .then_with(|| a.add.cmp(&b.add))
            .then_with(|| a.remove.cmp(&b.remove))
    });
    let best = candidates.first().cloned();

    Ok(FlipSetReport {
        graph_id: graph.id.clone(),
        axis: axis.to_string(),
        start_set,
        start_outputs: start_eval.outputs,
        targets: targets.to_vec(),
        already_satisfied: false,
        active_members: read_members,
        pruned_members,
        best,
        candidates,
    })
}

/// One single-member edit (`add` or `remove`) that immediately changes at least one output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetMemberFlip {
    pub member: String,
    pub action: String,
    pub label_flips: BTreeMap<String, (String, String)>,
    pub tag_flips: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>,
    pub value_jumps: BTreeMap<String, Rational>,
}

/// Sensitivity summary for one `kind: "set"` circumstance in `rank_axes`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetAxisSensitivity {
    pub axis: String,
    pub current_set: BTreeSet<String>,
    pub universe_size: usize,
    pub active_members: Vec<String>,
    pub pruned_members: Vec<String>,
    pub pruned_zero_influence: bool,
    pub search_truncated: bool,
    pub min_flip_distance: Option<usize>,
    pub nearest_flip: Option<SetFlipCandidate>,
    pub single_member_flips: Vec<SetMemberFlip>,
}

/// Analyzes exact set-edit flip sensitivity for one `kind: "set"` circumstance around `state`.
pub fn analyze_set_axis_sensitivity(
    graph: &FormulaGraph,
    axis: &str,
    state: &StateInput,
    base_outputs: &BTreeMap<String, Outcome<ScalarValue>>,
    current_set: &BTreeSet<String>,
    out_ids: &[String],
) -> Result<SetAxisSensitivity, CoreError> {
    let cdef = graph.circumstance_def(axis).ok_or_else(|| {
        CoreError::InvalidInput(format!(
            "axis '{}' is not a declared circumstance of '{}'",
            axis, graph.id
        ))
    })?;
    let read_set = collect_read_set_members(graph, axis, out_ids)?;
    let read_members: Vec<String> = read_set.iter().cloned().collect();
    let pruned_members: Vec<String> = cdef
        .values
        .iter()
        .filter(|v| !read_set.contains(*v))
        .cloned()
        .collect();

    let mut probe_state = state.clone();
    probe_state.missing_circumstances.remove(axis);
    let plan = crate::plan::EvalPlan::compile(graph)?;
    let mut scratch = crate::plan::EvalScratch::new();

    // Always evaluate all single-member toggles (distance 1) in O(|read_members|).
    let mut single_member_flips = Vec::new();
    let mut nearest_flip: Option<SetFlipCandidate> = None;

    for (idx, member) in read_members.iter().enumerate() {
        let (cand_set, add, remove) = apply_toggles(current_set, &read_members, &[idx]);
        probe_state
            .set_circumstances
            .insert(axis.to_string(), cand_set.clone());
        let ev = plan.eval_point_by_names(&probe_state, out_ids, &mut scratch)?;
        if out_ids
            .iter()
            .any(|oid| ev.outputs[oid] != base_outputs[oid])
        {
            let action = if add.is_empty() { "remove" } else { "add" }.to_string();
            let (value_jumps, label_flips, tag_flips) =
                diff_output_maps(base_outputs, &ev.outputs, out_ids)?;
            single_member_flips.push(SetMemberFlip {
                member: member.clone(),
                action,
                label_flips,
                tag_flips,
                value_jumps,
            });
            let cand = SetFlipCandidate {
                add,
                remove,
                distance: 1,
                target_set: cand_set,
                outputs_at_target: ev.outputs,
                active_branches: ev.active_branches,
                citations: ev.citations,
            };
            let take = match &nearest_flip {
                None => true,
                Some(prev) => {
                    cand.add < prev.add || (cand.add == prev.add && cand.remove < prev.remove)
                }
            };
            if take {
                nearest_flip = Some(cand);
            }
        }
    }

    let mut search_truncated = false;
    if nearest_flip.is_none() && read_members.len() >= 2 {
        if read_members.len() > DEFAULT_MAX_SET_BITS {
            search_truncated = true;
        } else {
            for dist in 2..=read_members.len() {
                for_each_combination(read_members.len(), dist, |idxs| {
                    let (cand_set, add, remove) = apply_toggles(current_set, &read_members, idxs);
                    probe_state
                        .set_circumstances
                        .insert(axis.to_string(), cand_set.clone());
                    let ev = plan.eval_point_by_names(&probe_state, out_ids, &mut scratch)?;
                    if out_ids
                        .iter()
                        .any(|oid| ev.outputs[oid] != base_outputs[oid])
                    {
                        let cand = SetFlipCandidate {
                            add,
                            remove,
                            distance: dist,
                            target_set: cand_set,
                            outputs_at_target: ev.outputs,
                            active_branches: ev.active_branches,
                            citations: ev.citations,
                        };
                        let take = match &nearest_flip {
                            None => true,
                            Some(prev) => {
                                cand.add < prev.add
                                    || (cand.add == prev.add && cand.remove < prev.remove)
                            }
                        };
                        if take {
                            nearest_flip = Some(cand);
                        }
                    }
                    Ok(())
                })?;
                if nearest_flip.is_some() {
                    break;
                }
            }
        }
    }

    let min_flip_distance = nearest_flip.as_ref().map(|f| f.distance);
    let pruned_zero_influence = !search_truncated && nearest_flip.is_none();

    Ok(SetAxisSensitivity {
        axis: axis.to_string(),
        current_set: current_set.clone(),
        universe_size: cdef.values.len(),
        active_members: read_members,
        pruned_members,
        pruned_zero_influence,
        search_truncated,
        min_flip_distance,
        nearest_flip,
        single_member_flips,
    })
}

/// Finds the nearest subset edit flipping each output (or proving single-input invariance across
/// the full `2^|read_members|` subspace) for `audit_omissions` on a `kind: "set"` circumstance.
#[allow(clippy::type_complexity)]
pub(crate) fn find_nearest_set_flips_for_omission(
    graph: &FormulaGraph,
    axis: &str,
    rec_state: &StateInput,
    base_set: Option<&BTreeSet<String>>,
    base_outputs: &BTreeMap<String, Outcome<ScalarValue>>,
    out_ids: &[String],
) -> Result<
    Result<
        (
            bool,
            BTreeMap<String, (BTreeSet<String>, Option<usize>, Outcome<ScalarValue>)>,
        ),
        String,
    >,
    CoreError,
> {
    let read_set = collect_read_set_members(graph, axis, out_ids)?;
    if read_set.len() > DEFAULT_MAX_SET_BITS {
        return Ok(Err("set_domain_limit_exceeded".to_string()));
    }
    let read_members: Vec<String> = read_set.iter().cloned().collect();
    let mut probe_state = rec_state.clone();
    probe_state.missing_circumstances.remove(axis);
    let plan = crate::plan::EvalPlan::compile(graph)?;
    let mut scratch = crate::plan::EvalScratch::new();

    let mut flips: BTreeMap<String, (BTreeSet<String>, Option<usize>, Outcome<ScalarValue>)> =
        BTreeMap::new();
    let mut remaining: BTreeSet<String> = out_ids.iter().cloned().collect();

    if let Some(start_set) = base_set {
        for dist in 1..=read_members.len() {
            if remaining.is_empty() {
                break;
            }
            for_each_combination(read_members.len(), dist, |idxs| {
                let (cand_set, _, _) = apply_toggles(start_set, &read_members, idxs);
                probe_state
                    .set_circumstances
                    .insert(axis.to_string(), cand_set.clone());
                let ev = plan.eval_point_by_names(&probe_state, out_ids, &mut scratch)?;
                for oid in out_ids {
                    if !remaining.contains(oid) {
                        continue;
                    }
                    if ev.outputs[oid] != base_outputs[oid] {
                        let take = match flips.get(oid) {
                            None => true,
                            Some((prev_set, _, _)) => cand_set < *prev_set,
                        };
                        if take {
                            flips.insert(
                                oid.clone(),
                                (cand_set.clone(), Some(dist), ev.outputs[oid].clone()),
                            );
                        }
                    }
                }
                Ok(())
            })?;
            for oid in flips.keys() {
                remaining.remove(oid);
            }
        }
    } else {
        // Base was missing: find smallest-cardinality subset flipping each output.
        let empty = BTreeSet::new();
        for dist in 0..=read_members.len() {
            if remaining.is_empty() {
                break;
            }
            for_each_combination(read_members.len(), dist, |idxs| {
                let (cand_set, _, _) = apply_toggles(&empty, &read_members, idxs);
                probe_state
                    .set_circumstances
                    .insert(axis.to_string(), cand_set.clone());
                let ev = plan.eval_point_by_names(&probe_state, out_ids, &mut scratch)?;
                for oid in out_ids {
                    if !remaining.contains(oid) {
                        continue;
                    }
                    if ev.outputs[oid] != base_outputs[oid] {
                        let take = match flips.get(oid) {
                            None => true,
                            Some((prev_set, _, _)) => cand_set < *prev_set,
                        };
                        if take {
                            flips.insert(
                                oid.clone(),
                                (cand_set.clone(), None, ev.outputs[oid].clone()),
                            );
                        }
                    }
                }
                Ok(())
            })?;
            for oid in flips.keys() {
                remaining.remove(oid);
            }
        }
    }

    let domain_invariant = flips.is_empty();
    Ok(Ok((domain_invariant, flips)))
}

// --- Canonical JSON Serializers ---

fn outcome_scalar_json(out: &Outcome<ScalarValue>) -> JsonValue {
    let mut m = BTreeMap::new();
    match out {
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
            m.insert("sym".to_string(), JsonValue::Str(s.clone()));
        }
        Outcome::Determined(ScalarValue::Set(tags)) => {
            m.insert(
                "status".to_string(),
                JsonValue::Str("determined".to_string()),
            );
            m.insert("type".to_string(), JsonValue::Str("set".to_string()));
            m.insert(
                "tags".to_string(),
                JsonValue::Array(tags.iter().map(|t| JsonValue::Str(t.clone())).collect()),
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

fn str_set_json(set: &BTreeSet<String>) -> JsonValue {
    JsonValue::Array(set.iter().map(|s| JsonValue::Str(s.clone())).collect())
}

fn str_slice_json(slice: &[String]) -> JsonValue {
    JsonValue::Array(slice.iter().map(|s| JsonValue::Str(s.clone())).collect())
}

fn outputs_map_json(outputs: &BTreeMap<String, Outcome<ScalarValue>>) -> JsonValue {
    JsonValue::Object(
        outputs
            .iter()
            .map(|(k, v)| (k.clone(), outcome_scalar_json(v)))
            .collect(),
    )
}

fn label_flips_json(flips: &BTreeMap<String, (String, String)>) -> JsonValue {
    JsonValue::Object(
        flips
            .iter()
            .map(|(k, (a, b))| {
                let mut m = BTreeMap::new();
                m.insert("from".to_string(), JsonValue::Str(a.clone()));
                m.insert("to".to_string(), JsonValue::Str(b.clone()));
                (k.clone(), JsonValue::Object(m))
            })
            .collect(),
    )
}

fn tag_flips_json(flips: &BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>) -> JsonValue {
    JsonValue::Object(
        flips
            .iter()
            .map(|(k, (added, removed))| {
                let mut m = BTreeMap::new();
                m.insert("added".to_string(), str_set_json(added));
                m.insert("removed".to_string(), str_set_json(removed));
                (k.clone(), JsonValue::Object(m))
            })
            .collect(),
    )
}

fn value_jumps_json(jumps: &BTreeMap<String, Rational>) -> JsonValue {
    JsonValue::Object(
        jumps
            .iter()
            .map(|(k, v)| (k.clone(), JsonValue::Str(v.to_exact_string())))
            .collect(),
    )
}

pub fn set_flip_candidate_json(c: &SetFlipCandidate) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("add".to_string(), str_slice_json(&c.add));
    m.insert("remove".to_string(), str_slice_json(&c.remove));
    m.insert("distance".to_string(), JsonValue::Int(c.distance as i128));
    m.insert("target_set".to_string(), str_set_json(&c.target_set));
    m.insert(
        "outputs_at_target".to_string(),
        outputs_map_json(&c.outputs_at_target),
    );
    m.insert(
        "active_branches".to_string(),
        str_set_json(&c.active_branches),
    );
    m.insert("citations".to_string(), str_set_json(&c.citations));
    JsonValue::Object(m)
}

pub fn set_axis_sensitivity_json(s: &SetAxisSensitivity) -> JsonValue {
    let mut m = BTreeMap::new();
    m.insert("axis".to_string(), JsonValue::Str(s.axis.clone()));
    m.insert("current_set".to_string(), str_set_json(&s.current_set));
    m.insert(
        "universe_size".to_string(),
        JsonValue::Int(s.universe_size as i128),
    );
    m.insert(
        "active_members".to_string(),
        str_slice_json(&s.active_members),
    );
    m.insert(
        "pruned_members".to_string(),
        str_slice_json(&s.pruned_members),
    );
    m.insert(
        "pruned_zero_influence".to_string(),
        JsonValue::Bool(s.pruned_zero_influence),
    );
    m.insert(
        "search_truncated".to_string(),
        JsonValue::Bool(s.search_truncated),
    );
    m.insert(
        "min_flip_distance".to_string(),
        match s.min_flip_distance {
            Some(d) => JsonValue::Int(d as i128),
            None => JsonValue::Null,
        },
    );
    m.insert(
        "nearest_flip".to_string(),
        match &s.nearest_flip {
            Some(f) => set_flip_candidate_json(f),
            None => JsonValue::Null,
        },
    );
    m.insert(
        "single_member_flips".to_string(),
        JsonValue::Array(
            s.single_member_flips
                .iter()
                .map(|mf| {
                    let mut fm = BTreeMap::new();
                    fm.insert("member".to_string(), JsonValue::Str(mf.member.clone()));
                    fm.insert("action".to_string(), JsonValue::Str(mf.action.clone()));
                    fm.insert("label_flips".to_string(), label_flips_json(&mf.label_flips));
                    fm.insert("tag_flips".to_string(), tag_flips_json(&mf.tag_flips));
                    fm.insert("value_jumps".to_string(), value_jumps_json(&mf.value_jumps));
                    JsonValue::Object(fm)
                })
                .collect(),
        ),
    );
    JsonValue::Object(m)
}

/// Proximity to discrete set-edit cliffs around a concrete starting set on a `kind: "set"` axis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetCliffProximity {
    pub at_set: BTreeSet<String>,
    pub active_regime: usize,
    pub min_flip_distance: Option<usize>,
    pub nearest_flip: Option<SetFlipCandidate>,
    pub single_member_flips: Vec<SetMemberFlip>,
    pub search_truncated: bool,
}

/// Exact cliff/transition report over a discrete `kind: "set"` circumstance axis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetCliffReport {
    pub atlas: SetAtlas,
    pub proximity: Option<SetCliffProximity>,
}

fn classify_set_transition_kind(
    a: &BTreeMap<String, Outcome<ScalarValue>>,
    b: &BTreeMap<String, Outcome<ScalarValue>>,
    value_jumps: &BTreeMap<String, Rational>,
    label_flips: &BTreeMap<String, (String, String)>,
    tag_flips: &BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>,
) -> BoundaryKind {
    let status_changed = a.iter().any(|(oid, va)| {
        b.get(oid)
            .is_some_and(|vb| va.status_tag() != vb.status_tag())
    });
    if status_changed {
        BoundaryKind::StatusChange
    } else if !value_jumps.is_empty() {
        BoundaryKind::Cliff
    } else if !label_flips.is_empty() || !tag_flips.is_empty() {
        BoundaryKind::LabelFlip
    } else {
        BoundaryKind::RuleChange
    }
}

/// Computes exact single-member regime boundaries and optional `--at` proximity on a `kind: "set"` axis.
pub fn analyze_set_cliffs(
    graph: &FormulaGraph,
    axis: &str,
    state: &StateInput,
    at_set: Option<&BTreeSet<String>>,
    requested_outputs: &[String],
    max_bits: usize,
) -> Result<SetCliffReport, CoreError> {
    let atlas = discretize_set_axis(graph, axis, state, requested_outputs, max_bits)?;
    let proximity = match at_set {
        None => None,
        Some(cur_set) => {
            let cdef = graph.circumstance_def(axis).ok_or_else(|| {
                CoreError::InvalidInput(format!(
                    "axis '{}' is not a declared circumstance of '{}'",
                    axis, graph.id
                ))
            })?;
            for m in cur_set {
                if !cdef.values.contains(m) {
                    return Err(CoreError::InvalidInput(format!(
                        "set circumstance '{}' member '{}' is not in declared universe {:?}",
                        axis, m, cdef.values
                    )));
                }
            }
            let mut at_state = state.clone();
            at_state.missing_circumstances.remove(axis);
            at_state
                .set_circumstances
                .insert(axis.to_string(), cur_set.clone());
            let ev = eval_point(graph, &at_state, None, &atlas.outputs)?;
            let sig = make_sig(&ev.outputs, &ev.active_branches, &ev.citations);
            let active_regime = atlas
                .regimes
                .iter()
                .find(|r| make_sig(&r.outputs, &r.active_branches, &r.citations) == sig)
                .map(|r| r.index)
                .ok_or_else(|| {
                    CoreError::Internal(format!(
                        "--at set {:?} on '{}' not covered by set atlas",
                        cur_set, axis
                    ))
                })?;
            let sens = analyze_set_axis_sensitivity(
                graph,
                axis,
                &at_state,
                &ev.outputs,
                cur_set,
                &atlas.outputs,
            )?;
            Some(SetCliffProximity {
                at_set: cur_set.clone(),
                active_regime,
                min_flip_distance: sens.min_flip_distance,
                nearest_flip: sens.nearest_flip,
                single_member_flips: sens.single_member_flips,
                search_truncated: sens.search_truncated,
            })
        }
    };
    Ok(SetCliffReport { atlas, proximity })
}

pub fn set_cliff_report_json(rep: &SetCliffReport) -> JsonValue {
    let a = &rep.atlas;
    let mut root = BTreeMap::new();
    root.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    root.insert("graph_id".to_string(), JsonValue::Str(a.graph_id.clone()));
    root.insert("axis".to_string(), JsonValue::Str(a.axis.clone()));
    root.insert("axis_kind".to_string(), JsonValue::Str("set".to_string()));
    root.insert("universe".to_string(), str_slice_json(&a.universe));
    root.insert(
        "active_members".to_string(),
        str_slice_json(&a.active_members),
    );
    root.insert(
        "pruned_members".to_string(),
        str_slice_json(&a.pruned_members),
    );
    root.insert(
        "regime_count".to_string(),
        JsonValue::Int(a.regimes.len() as i128),
    );
    let boundaries = a
        .transitions
        .iter()
        .map(|t| {
            let kind = classify_set_transition_kind(
                &a.regimes[t.from_regime].outputs,
                &a.regimes[t.to_regime].outputs,
                &t.value_jumps,
                &t.label_flips,
                &t.tag_flips,
            );
            let mut m = BTreeMap::new();
            m.insert(
                "from_regime".to_string(),
                JsonValue::Int(t.from_regime as i128),
            );
            m.insert("to_regime".to_string(), JsonValue::Int(t.to_regime as i128));
            m.insert("member".to_string(), JsonValue::Str(t.member.clone()));
            m.insert("action".to_string(), JsonValue::Str(t.action.clone()));
            m.insert(
                "kind".to_string(),
                JsonValue::Str(kind.as_str().to_string()),
            );
            m.insert("witness_from".to_string(), str_set_json(&t.witness_from));
            m.insert("witness_to".to_string(), str_set_json(&t.witness_to));
            m.insert("value_jumps".to_string(), value_jumps_json(&t.value_jumps));
            m.insert("label_flips".to_string(), label_flips_json(&t.label_flips));
            m.insert("tag_flips".to_string(), tag_flips_json(&t.tag_flips));
            m.insert(
                "activated_branches".to_string(),
                str_set_json(&t.activated_branches),
            );
            m.insert(
                "deactivated_branches".to_string(),
                str_set_json(&t.deactivated_branches),
            );
            JsonValue::Object(m)
        })
        .collect();
    root.insert("boundaries".to_string(), JsonValue::Array(boundaries));
    root.insert(
        "proximity".to_string(),
        match &rep.proximity {
            None => JsonValue::Null,
            Some(p) => {
                let mut pm = BTreeMap::new();
                pm.insert("at".to_string(), str_set_json(&p.at_set));
                pm.insert(
                    "active_regime".to_string(),
                    JsonValue::Int(p.active_regime as i128),
                );
                pm.insert(
                    "min_flip_distance".to_string(),
                    match p.min_flip_distance {
                        Some(d) => JsonValue::Int(d as i128),
                        None => JsonValue::Null,
                    },
                );
                pm.insert(
                    "search_truncated".to_string(),
                    JsonValue::Bool(p.search_truncated),
                );
                pm.insert(
                    "nearest_flip".to_string(),
                    match &p.nearest_flip {
                        Some(f) => set_flip_candidate_json(f),
                        None => JsonValue::Null,
                    },
                );
                pm.insert(
                    "single_member_flips".to_string(),
                    JsonValue::Array(
                        p.single_member_flips
                            .iter()
                            .map(|mf| {
                                let mut fm = BTreeMap::new();
                                fm.insert("member".to_string(), JsonValue::Str(mf.member.clone()));
                                fm.insert("action".to_string(), JsonValue::Str(mf.action.clone()));
                                fm.insert(
                                    "label_flips".to_string(),
                                    label_flips_json(&mf.label_flips),
                                );
                                fm.insert("tag_flips".to_string(), tag_flips_json(&mf.tag_flips));
                                fm.insert(
                                    "value_jumps".to_string(),
                                    value_jumps_json(&mf.value_jumps),
                                );
                                JsonValue::Object(fm)
                            })
                            .collect(),
                    ),
                );
                JsonValue::Object(pm)
            }
        },
    );
    JsonValue::Object(root)
}

pub fn set_atlas_json(a: &SetAtlas) -> JsonValue {
    let mut root = BTreeMap::new();
    root.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    root.insert("graph_id".to_string(), JsonValue::Str(a.graph_id.clone()));
    root.insert("axis".to_string(), JsonValue::Str(a.axis.clone()));
    root.insert("axis_kind".to_string(), JsonValue::Str("set".to_string()));
    root.insert("outputs".to_string(), str_slice_json(&a.outputs));
    root.insert("universe".to_string(), str_slice_json(&a.universe));
    root.insert(
        "active_members".to_string(),
        str_slice_json(&a.active_members),
    );
    root.insert(
        "pruned_members".to_string(),
        str_slice_json(&a.pruned_members),
    );
    root.insert(
        "total_subsets".to_string(),
        JsonValue::Int(a.total_subsets as i128),
    );
    let mut circ_obj = BTreeMap::new();
    for (k, v) in &a.circumstances {
        circ_obj.insert(k.clone(), JsonValue::Str(v.clone()));
    }
    for (k, v) in &a.set_circumstances {
        circ_obj.insert(k.clone(), str_set_json(v));
    }
    for k in &a.missing_circumstances {
        circ_obj.insert(k.clone(), JsonValue::Null);
    }
    root.insert("circumstances".to_string(), JsonValue::Object(circ_obj));
    root.insert(
        "fixed_params".to_string(),
        JsonValue::Object(
            a.fixed_params
                .iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        match v {
                            Some(r) => JsonValue::Str(r.to_exact_string()),
                            None => JsonValue::Null,
                        },
                    )
                })
                .collect(),
        ),
    );
    root.insert("defaulted".to_string(), str_set_json(&a.defaulted));
    root.insert(
        "regimes".to_string(),
        JsonValue::Array(
            a.regimes
                .iter()
                .map(|r| {
                    let mut m = BTreeMap::new();
                    m.insert("index".to_string(), JsonValue::Int(r.index as i128));
                    m.insert(
                        "subset_count".to_string(),
                        JsonValue::Int(r.subset_count as i128),
                    );
                    m.insert(
                        "coverage_fraction".to_string(),
                        JsonValue::Str(r.coverage_fraction.to_exact_string()),
                    );
                    m.insert("must_include".to_string(), str_set_json(&r.must_include));
                    m.insert("must_exclude".to_string(), str_set_json(&r.must_exclude));
                    m.insert("witness".to_string(), str_set_json(&r.witness));
                    m.insert("outputs".to_string(), outputs_map_json(&r.outputs));
                    m.insert(
                        "active_branches".to_string(),
                        str_set_json(&r.active_branches),
                    );
                    m.insert("citations".to_string(), str_set_json(&r.citations));
                    JsonValue::Object(m)
                })
                .collect(),
        ),
    );
    root.insert(
        "transitions".to_string(),
        JsonValue::Array(
            a.transitions
                .iter()
                .map(|t| {
                    let mut m = BTreeMap::new();
                    m.insert(
                        "from_regime".to_string(),
                        JsonValue::Int(t.from_regime as i128),
                    );
                    m.insert("to_regime".to_string(), JsonValue::Int(t.to_regime as i128));
                    m.insert("member".to_string(), JsonValue::Str(t.member.clone()));
                    m.insert("action".to_string(), JsonValue::Str(t.action.clone()));
                    m.insert("witness_from".to_string(), str_set_json(&t.witness_from));
                    m.insert("witness_to".to_string(), str_set_json(&t.witness_to));
                    m.insert("value_jumps".to_string(), value_jumps_json(&t.value_jumps));
                    m.insert("label_flips".to_string(), label_flips_json(&t.label_flips));
                    m.insert("tag_flips".to_string(), tag_flips_json(&t.tag_flips));
                    m.insert(
                        "activated_branches".to_string(),
                        str_set_json(&t.activated_branches),
                    );
                    m.insert(
                        "deactivated_branches".to_string(),
                        str_set_json(&t.deactivated_branches),
                    );
                    JsonValue::Object(m)
                })
                .collect(),
        ),
    );
    JsonValue::Object(root)
}

pub fn set_transition_json(r: &SetTransitionReport) -> JsonValue {
    let mut root = BTreeMap::new();
    root.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    root.insert(
        "graph_a_id".to_string(),
        JsonValue::Str(r.graph_a_id.clone()),
    );
    root.insert(
        "graph_b_id".to_string(),
        JsonValue::Str(r.graph_b_id.clone()),
    );
    root.insert("axis".to_string(), JsonValue::Str(r.axis.clone()));
    root.insert("axis_kind".to_string(), JsonValue::Str("set".to_string()));
    root.insert("outputs".to_string(), str_slice_json(&r.outputs));
    root.insert("universe".to_string(), str_slice_json(&r.universe));
    root.insert(
        "active_members".to_string(),
        str_slice_json(&r.active_members),
    );
    root.insert(
        "pruned_members".to_string(),
        str_slice_json(&r.pruned_members),
    );
    root.insert(
        "total_subsets".to_string(),
        JsonValue::Int(r.total_subsets as i128),
    );
    root.insert(
        "changed_subsets".to_string(),
        JsonValue::Int(r.changed_subsets as i128),
    );
    root.insert(
        "changed_fraction".to_string(),
        JsonValue::Str(r.changed_fraction.to_exact_string()),
    );
    root.insert(
        "migrations".to_string(),
        JsonValue::Array(
            r.migrations
                .iter()
                .map(|mig| {
                    let mut m = BTreeMap::new();
                    m.insert(
                        "subset_count".to_string(),
                        JsonValue::Int(mig.subset_count as i128),
                    );
                    m.insert(
                        "fraction".to_string(),
                        JsonValue::Str(mig.fraction.to_exact_string()),
                    );
                    m.insert("witness".to_string(), str_set_json(&mig.witness));
                    m.insert("outputs_a".to_string(), outputs_map_json(&mig.outputs_a));
                    m.insert("outputs_b".to_string(), outputs_map_json(&mig.outputs_b));
                    m.insert(
                        "value_jumps".to_string(),
                        value_jumps_json(&mig.value_jumps),
                    );
                    m.insert(
                        "label_flips".to_string(),
                        label_flips_json(&mig.label_flips),
                    );
                    m.insert("tag_flips".to_string(), tag_flips_json(&mig.tag_flips));
                    JsonValue::Object(m)
                })
                .collect(),
        ),
    );
    JsonValue::Object(root)
}

pub fn flip_set_json(r: &FlipSetReport) -> JsonValue {
    let mut root = BTreeMap::new();
    root.insert("schema".to_string(), JsonValue::Str(SCHEMA_V1.to_string()));
    root.insert("graph_id".to_string(), JsonValue::Str(r.graph_id.clone()));
    root.insert("axis".to_string(), JsonValue::Str(r.axis.clone()));
    root.insert("axis_kind".to_string(), JsonValue::Str("set".to_string()));
    root.insert("start_set".to_string(), str_set_json(&r.start_set));
    root.insert(
        "start_outputs".to_string(),
        outputs_map_json(&r.start_outputs),
    );
    root.insert(
        "targets".to_string(),
        JsonValue::Array(
            r.targets
                .iter()
                .map(|t| JsonValue::Str(t.to_expr_string()))
                .collect(),
        ),
    );
    root.insert(
        "already_satisfied".to_string(),
        JsonValue::Bool(r.already_satisfied),
    );
    root.insert(
        "active_members".to_string(),
        str_slice_json(&r.active_members),
    );
    root.insert(
        "pruned_members".to_string(),
        str_slice_json(&r.pruned_members),
    );
    root.insert(
        "best".to_string(),
        match &r.best {
            Some(b) => set_flip_candidate_json(b),
            None => JsonValue::Null,
        },
    );
    root.insert(
        "candidates".to_string(),
        JsonValue::Array(r.candidates.iter().map(set_flip_candidate_json).collect()),
    );
    JsonValue::Object(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::{batch_eval, parse_batch_jsonl, rank_axes};
    use crate::omissions::{audit_omissions, OmissionConfig, OmissionProbeKind};

    fn control_selection_v1() -> FormulaGraph {
        FormulaGraph::from_json_str(
            r#"{
              "schema": "graphula/v1",
              "id": "controls-v1",
              "title": "Control Selection Policy v1",
              "circumstances": [
                {"name": "override", "values": ["none", "exempt"], "default": "none"},
                {
                  "name": "surface",
                  "kind": "set",
                  "values": ["web", "database", "payment", "personal", "batch", "internal_notes"],
                  "default": ["web"]
                }
              ],
              "nodes": [
                {
                  "id": "controls",
                  "expr": {
                    "op": "when",
                    "label": "exempt_gate",
                    "cond": {"op": "circumstance_eq", "name": "override", "value": "exempt"},
                    "then": {"op": "tags", "values": ["exempt_audit"]},
                    "else": {
                      "op": "set_union",
                      "args": [
                        {
                          "op": "tag_if",
                          "label": "sensitive_data",
                          "cond": {"op": "set_intersects", "name": "surface", "values": ["payment", "personal"]},
                          "tag": "encrypt_at_rest"
                        },
                        {
                          "op": "tag_if",
                          "label": "web_db_tier",
                          "cond": {"op": "set_contains", "name": "surface", "values": ["web", "database"]},
                          "tag": "network_segment"
                        },
                        {
                          "op": "tag_if",
                          "label": "strict_web",
                          "cond": {"op": "set_subset", "name": "surface", "values": ["web", "batch", "internal_notes"]},
                          "tag": "low_sensitivity"
                        }
                      ]
                    }
                  }
                }
              ]
            }"#,
        )
        .expect("valid v1")
    }

    fn control_selection_v2() -> FormulaGraph {
        // v2 tightens: "web" alone also requires "waf_enabled"
        FormulaGraph::from_json_str(
            r#"{
              "schema": "graphula/v1",
              "id": "controls-v2",
              "title": "Control Selection Policy v2",
              "circumstances": [
                {"name": "override", "values": ["none", "exempt"], "default": "none"},
                {
                  "name": "surface",
                  "kind": "set",
                  "values": ["web", "database", "payment", "personal", "batch", "internal_notes"],
                  "default": ["web"]
                }
              ],
              "nodes": [
                {
                  "id": "controls",
                  "expr": {
                    "op": "when",
                    "label": "exempt_gate",
                    "cond": {"op": "circumstance_eq", "name": "override", "value": "exempt"},
                    "then": {"op": "tags", "values": ["exempt_audit"]},
                    "else": {
                      "op": "set_union",
                      "args": [
                        {
                          "op": "tag_if",
                          "label": "sensitive_data",
                          "cond": {"op": "set_intersects", "name": "surface", "values": ["payment", "personal"]},
                          "tag": "encrypt_at_rest"
                        },
                        {
                          "op": "tag_if",
                          "label": "web_db_tier",
                          "cond": {"op": "set_contains", "name": "surface", "values": ["web", "database"]},
                          "tag": "network_segment"
                        },
                        {
                          "op": "tag_if",
                          "label": "waf_rule",
                          "cond": {"op": "set_contains", "name": "surface", "value": "web"},
                          "tag": "waf_enabled"
                        },
                        {
                          "op": "tag_if",
                          "label": "strict_web",
                          "cond": {"op": "set_subset", "name": "surface", "values": ["web", "batch", "internal_notes"]},
                          "tag": "low_sensitivity"
                        }
                      ]
                    }
                  }
                }
              ]
            }"#,
        )
        .expect("valid v2")
    }

    #[test]
    fn set_atlas_prunes_unread_and_override_masked_members() {
        let g = control_selection_v1();
        let atlas = discretize_set_axis(
            &g,
            "surface",
            &StateInput::default(),
            &["controls".into()],
            DEFAULT_MAX_SET_BITS,
        )
        .expect("set atlas");

        // "batch" and "internal_notes" are never read (and allowed by set_subset), so pruned!
        assert!(atlas.pruned_members.contains(&"batch".to_string()));
        assert!(atlas.pruned_members.contains(&"internal_notes".to_string()));
        assert_eq!(
            atlas.active_members,
            vec!["database", "payment", "personal", "web"]
        );
        assert_eq!(atlas.total_subsets, 16);
        let sum_cov = atlas.regimes.iter().fold(Rational::ZERO, |acc, r| {
            acc.checked_add(r.coverage_fraction).unwrap()
        });
        assert_eq!(sum_cov, Rational::ONE);
        assert!(!atlas.transitions.is_empty());

        // Under override=exempt, semantic pruning drops EVERY member -> 1 regime!
        let mut st_exempt = StateInput::default();
        st_exempt
            .circumstances
            .insert("override".into(), "exempt".into());
        let atlas_exempt = discretize_set_axis(
            &g,
            "surface",
            &st_exempt,
            &["controls".into()],
            DEFAULT_MAX_SET_BITS,
        )
        .expect("exempt atlas");
        assert!(atlas_exempt.active_members.is_empty());
        assert_eq!(atlas_exempt.pruned_members.len(), 6);
        assert_eq!(atlas_exempt.regimes.len(), 1);
        assert_eq!(atlas_exempt.regimes[0].coverage_fraction, Rational::ONE);
    }

    #[test]
    fn set_transition_and_batch_compare_migrate_v1_to_v2() {
        let v1 = control_selection_v1();
        let v2 = control_selection_v2();
        let tr = transition_set_axis(
            &v1,
            &v2,
            "surface",
            &StateInput::default(),
            &StateInput::default(),
            &["controls".into()],
            DEFAULT_MAX_SET_BITS,
        )
        .expect("set transition");
        // Exactly half of all subsets contain "web", and every one gains "waf_enabled".
        assert_eq!(tr.changed_fraction, Rational::new(1, 2).unwrap());
        assert!(tr.pruned_members.contains(&"batch".to_string()));
        assert!(tr.pruned_members.contains(&"internal_notes".to_string()));
        assert!(tr
            .migrations
            .iter()
            .all(|m| m.tag_flips["controls"].0.contains("waf_enabled")));

        // Batch --compare over JSONL records with array-valued circumstances
        let records = parse_batch_jsonl(
            r#"{"id":"svc-web","circumstances":{"surface":["web","payment"]}}
{"id":"svc-db","circumstances":{"surface":["database"]}}
"#,
        )
        .expect("parse batch");
        let rep = batch_eval(&v1, Some(&v2), &records, &["controls".into()]).expect("batch");
        assert_eq!(rep.drifted_records, 1);
        assert!(rep.items[0].drifted);
        assert!(rep.items[0].tag_changes["controls"]
            .0
            .contains("waf_enabled"));
        assert!(!rep.items[1].drifted);
    }

    #[test]
    fn set_flip_and_rank_axes_find_minimal_member_edits() {
        let g = control_selection_v1();
        let mut st = StateInput::default();
        st.set_circumstances
            .insert("surface".into(), BTreeSet::from(["web".to_string()]));

        // Flip to require network_segment: smallest edit is adding "database" (distance 1)!
        let target = Constraint::parse_for_graph("controls~network_segment", &g).unwrap();
        let flip = flip_set_axis(
            &g,
            "surface",
            &st,
            &[target],
            &["controls".into()],
            DEFAULT_MAX_SET_BITS,
        )
        .expect("flip set");
        assert!(!flip.already_satisfied);
        let best = flip.best.expect("best flip");
        assert_eq!(best.distance, 1);
        assert_eq!(best.add, vec!["database".to_string()]);
        assert!(best.remove.is_empty());

        // Flip to require BOTH encrypt_at_rest AND network_segment: distance 2 (add database + payment or personal)
        let t1 = Constraint::parse_for_graph("controls~encrypt_at_rest", &g).unwrap();
        let t2 = Constraint::parse_for_graph("controls~network_segment", &g).unwrap();
        let flip2 = flip_set_axis(
            &g,
            "surface",
            &st,
            &[t1, t2],
            &["controls".into()],
            DEFAULT_MAX_SET_BITS,
        )
        .expect("flip2");
        assert_eq!(flip2.best.as_ref().unwrap().distance, 2);
        assert_eq!(flip2.candidates.len(), 2);

        // rank_axes surfaces set_axes with min_flip_distance=1 and single-member flips
        let ranked = rank_axes(&g, &st, &["controls".into()]).expect("rank_axes");
        assert_eq!(ranked.set_axes.len(), 1);
        let sa = &ranked.set_axes[0];
        assert_eq!(sa.axis, "surface");
        assert_eq!(sa.min_flip_distance, Some(1));
        assert!(!sa.pruned_zero_influence);
        assert!(sa.pruned_members.contains(&"batch".to_string()));
        assert!(sa
            .single_member_flips
            .iter()
            .any(|f| f.member == "database" && f.action == "add"));
    }

    #[test]
    fn omissions_audits_set_circumstance_defaults_and_override_pruning() {
        let g = control_selection_v1();
        let records = parse_batch_jsonl(
            r#"{"id":"r-default","circumstances":{}}
{"id":"r-exempt","circumstances":{"override":"exempt"}}
"#,
        )
        .expect("parse");
        let rep = audit_omissions(
            &g,
            &records,
            &["controls".into()],
            OmissionConfig::default(),
        )
        .expect("omissions");
        assert_eq!(rep.records_with_changes, 1);
        let r1 = &rep.items[0];
        assert!(r1.sensitive_inputs.contains(&"surface".to_string()));
        let nf = r1
            .changes
            .iter()
            .find(|c| c.input == "surface" && c.probe == OmissionProbeKind::NearestFlip)
            .expect("nearest flip on set default");
        assert_eq!(nf.flip_distance, Some(Rational::ONE));
        assert_eq!(nf.attained, Some(true));

        // Under override=exempt, omitted set circumstance "surface" is proven single-input invariant!
        let r2 = &rep.items[1];
        assert!(r2.changes.is_empty());
        assert!(r2.safe_inputs.contains(&"surface".to_string()));
    }

    #[test]
    fn set_predicates_agree_across_point_1d_and_2d_with_order_independent_unresolved() {
        let g = FormulaGraph::from_json_str(
            r#"{
              "schema": "graphula/v1",
              "id": "set-3eval",
              "title": "3-Evaluator Set Parity",
              "params": [
                {"name": "x", "min": "0", "max": "100", "default": "50"},
                {"name": "y", "min": "0", "max": "100", "default": "50"}
              ],
              "circumstances": [
                {"name": "tags_in", "kind": "set", "values": ["a", "b", "c"], "default": ["a"]}
              ],
              "nodes": [
                {
                  "id": "out",
                  "expr": {
                    "op": "when",
                    "cond": {
                      "op": "and",
                      "args": [
                        {"op": "set_intersects", "name": "tags_in", "values": ["b", "c"]},
                        {"op": "cmp", "cmp": ">=", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "const", "value": "60"}}
                      ]
                    },
                    "then": {"op": "add", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "param", "name": "y"}},
                    "else": {"op": "const", "value": "0"}
                  }
                }
              ]
            }"#,
        )
        .expect("valid");

        // Missing set circumstance: x < 60 settles `and` to false (0), while x >= 60 is unresolved("tags_in")!
        let mut st_missing = StateInput::default();
        st_missing.missing_circumstances.insert("tags_in".into());
        let a1 = crate::engine::discretize_1d(
            &g,
            "x",
            Rational::ZERO,
            Rational::from_int(100),
            &st_missing,
            &["out".into()],
        )
        .expect("1d");
        let a2 = crate::poly2d::discretize_2d(
            &g,
            "x",
            Rational::ZERO,
            Rational::from_int(100),
            "y",
            Rational::ZERO,
            Rational::from_int(100),
            &st_missing,
            &["out".into()],
            64,
        )
        .expect("2d");
        assert_eq!(a1.regimes.len(), 2);
        assert_eq!(a2.regimes.len(), 2);

        // Verify point eval matches both 1D and 2D at x=20 (0) and x=80 (unresolved("tags_in"))
        for (xv, expected) in [
            (
                Rational::from_int(20),
                Outcome::Determined(ScalarValue::Num(Rational::ZERO)),
            ),
            (
                Rational::from_int(80),
                Outcome::Unresolved("tags_in".to_string()),
            ),
        ] {
            let mut st_pt = st_missing.clone();
            st_pt.params.insert("x".into(), Some(xv));
            let pt = eval_point(&g, &st_pt, None, &["out".into()]).expect("pt");
            assert_eq!(pt.outputs["out"], expected);
            let reg1 = a1.regimes.iter().find(|r| r.interval.contains(xv)).unwrap();
            let v1 = reg1.outputs["out"]
                .formula
                .clone()
                .try_map(|f| f.eval_at(xv))
                .unwrap();
            assert_eq!(v1, expected);
        }

        // Fail-closed max_bits cap
        let err = discretize_set_axis(&g, "tags_in", &StateInput::default(), &["out".into()], 1)
            .unwrap_err();
        assert!(
            matches!(err, CoreError::CellLimitExceeded(2)),
            "got {:?}",
            err
        );
    }

    #[test]
    fn set_axis_diff_overflow_fails_closed() {
        let big = (1i128 << 126).to_string();
        let neg_big = (-(1i128 << 126)).to_string();
        let mk_graph = |id: &str, when_then: &str, when_else: &str| {
            FormulaGraph::from_json_str(&format!(
                r#"{{
                  "schema": "graphula/v1",
                  "id": "{id}",
                  "title": "Overflow",
                  "params": [],
                  "circumstances": [
                    {{"name": "flags", "kind": "set", "values": ["a"], "default": []}}
                  ],
                  "nodes": [
                    {{
                      "id": "score",
                      "expr": {{
                        "op": "when",
                        "cond": {{"op": "set_contains", "name": "flags", "value": "a"}},
                        "then": {{"op": "const", "value": "{when_then}"}},
                        "else": {{"op": "const", "value": "{when_else}"}}
                      }}
                    }}
                  ]
                }}"#
            ))
            .expect("valid overflow graph")
        };

        let g_a = mk_graph("ov-a", &big, &neg_big);
        let g_b = mk_graph("ov-b", &neg_big, &big);

        let err_atlas = discretize_set_axis(
            &g_a,
            "flags",
            &StateInput::default(),
            &["score".into()],
            DEFAULT_MAX_SET_BITS,
        )
        .unwrap_err();
        assert!(
            matches!(
                err_atlas,
                CoreError::Rational(graphula_ir::RationalError::Overflow)
            ),
            "atlas expected overflow, got {:?}",
            err_atlas
        );

        let err_trans = transition_set_axis(
            &g_a,
            &g_b,
            "flags",
            &StateInput::default(),
            &StateInput::default(),
            &["score".into()],
            DEFAULT_MAX_SET_BITS,
        )
        .unwrap_err();
        assert!(
            matches!(
                err_trans,
                CoreError::Rational(graphula_ir::RationalError::Overflow)
            ),
            "transition expected overflow, got {:?}",
            err_trans
        );

        let err_rank = crate::analysis::rank_axes(&g_a, &StateInput::default(), &["score".into()])
            .unwrap_err();
        assert!(
            matches!(
                err_rank,
                CoreError::Rational(graphula_ir::RationalError::Overflow)
            ),
            "rank_axes expected overflow, got {:?}",
            err_rank
        );
    }

    #[test]
    fn flip_set_axis_ignores_extra_output_members_in_search_budget_and_preserves_pruned() {
        let members: Vec<String> = (0..18).map(|i| format!("\"m{}\"", i)).collect();
        let audit_members: Vec<String> = (1..18).map(|i| format!("\"m{}\"", i)).collect();
        let g = FormulaGraph::from_json_str(&format!(
            r#"{{
              "schema": "graphula/v1",
              "id": "flip-budget",
              "title": "Flip Budget Isolation",
              "params": [{{"name": "x", "min": "0", "max": "10", "default": "5"}}],
              "circumstances": [
                {{"name": "flags", "kind": "set", "values": [{members}], "default": ["m5"]}}
              ],
              "nodes": [
                {{
                  "id": "decision",
                  "expr": {{
                    "op": "when",
                    "cond": {{"op": "set_contains", "name": "flags", "value": "m0"}},
                    "then": {{"op": "sym", "value": "allow"}},
                    "else": {{"op": "sym", "value": "deny"}}
                  }}
                }},
                {{
                  "id": "audit_tags",
                  "expr": {{
                    "op": "when",
                    "cond": {{"op": "set_intersects", "name": "flags", "values": [{audit_members}]}},
                    "then": {{"op": "sym", "value": "audited"}},
                    "else": {{"op": "sym", "value": "plain"}}
                  }}
                }}
              ]
            }}"#,
            members = members.join(", "),
            audit_members = audit_members.join(", "),
        ))
        .expect("valid graph");

        let target = Constraint::parse_for_graph("decision==allow", &g).expect("constraint");
        let rep = flip_set_axis(
            &g,
            "flags",
            &StateInput::default(),
            std::slice::from_ref(&target),
            &["audit_tags".into()],
            DEFAULT_MAX_SET_BITS,
        )
        .expect("flip should ignore extra_outputs in search budget");
        assert_eq!(rep.active_members, vec!["m0".to_string()]);
        let best = rep.best.expect("best candidate");
        assert_eq!(best.distance, 1);
        assert_eq!(best.add, vec!["m0".to_string()]);
        assert!(best.remove.is_empty());
        // Pruned member "m5" from start_set is preserved, and extra_output is populated.
        assert!(best.target_set.contains("m5"));
        assert!(best.target_set.contains("m0"));
        assert_eq!(
            best.outputs_at_target.get("audit_tags"),
            Some(&Outcome::Determined(ScalarValue::Sym(
                "audited".to_string()
            )))
        );

        // Missing starting set must fail closed.
        let mut missing_st = StateInput::default();
        missing_st.missing_circumstances.insert("flags".into());
        let err = flip_set_axis(
            &g,
            "flags",
            &missing_st,
            &[target],
            &[],
            DEFAULT_MAX_SET_BITS,
        )
        .unwrap_err();
        assert!(
            matches!(err, CoreError::InvalidInput(_)),
            "expected invalid input for missing start set, got {:?}",
            err
        );

        // rank_axes finds distance-1 flips even above 16 read members, and truncates >=2 search
        // honestly when no distance-1 flip exists.
        let rank_d1 = crate::analysis::rank_axes(
            &g,
            &StateInput::default(),
            &["decision".into(), "audit_tags".into()],
        )
        .expect("rank_axes distance-1");
        assert_eq!(rank_d1.set_axes.len(), 1);
        assert!(!rank_d1.set_axes[0].search_truncated);
        assert!(rank_d1.set_axes[0].nearest_flip.is_some());

        let mut st_two = StateInput::default();
        st_two.set_circumstances.insert(
            "flags".into(),
            ["m5".to_string(), "m6".to_string()].into_iter().collect(),
        );
        let rank_trunc =
            crate::analysis::rank_axes(&g, &st_two, &["audit_tags".into()]).expect("rank_axes");
        assert_eq!(rank_trunc.set_axes.len(), 1);
        assert!(rank_trunc.set_axes[0].search_truncated);
        assert!(!rank_trunc.set_axes[0].pruned_zero_influence);
        assert!(rank_trunc.set_axes[0].nearest_flip.is_none());

        // omissions records set_domain_limit_exceeded above 16 members.
        let rec = crate::analysis::BatchRecord {
            id: "r1".into(),
            state: StateInput::default(),
        };
        let om = crate::omissions::audit_omissions(
            &g,
            &[rec],
            &["audit_tags".into()],
            crate::omissions::OmissionConfig::default(),
        )
        .expect("omissions");
        assert!(om.items[0]
            .unproven_inputs
            .iter()
            .any(|u| u.input == "flags" && u.reason == "set_domain_limit_exceeded"));

        // verify_against_oracle fails closed on graphs with set circumstances.
        let oracle_err = crate::oracle::verify_against_oracle(
            &g,
            "/nonexistent-oracle",
            "rule",
            "x",
            Rational::ZERO,
            Rational::from_int(10),
            &StateInput::default(),
            "decision",
            "score",
            &BTreeMap::new(),
            None,
        )
        .unwrap_err();
        assert!(
            matches!(oracle_err, CoreError::InvalidInput(ref msg) if msg.contains("set-valued circumstances")),
            "expected set-circumstance oracle error, got {:?}",
            oracle_err
        );
    }

    #[test]
    fn omissions_joint_unresolved_catches_mutually_pruning_set_defaults() {
        let g = FormulaGraph::from_json_str(
            r#"{
              "schema": "graphula/v1",
              "id": "joint-sets",
              "title": "Mutually Pruning Set Defaults",
              "params": [],
              "circumstances": [
                {"name": "s1", "kind": "set", "values": ["a"], "default": []},
                {"name": "s2", "kind": "set", "values": ["b"], "default": []}
              ],
              "nodes": [
                {
                  "id": "flag",
                  "expr": {
                    "op": "when",
                    "cond": {
                      "op": "and",
                      "args": [
                        {"op": "set_contains", "name": "s1", "value": "a"},
                        {"op": "set_contains", "name": "s2", "value": "b"}
                      ]
                    },
                    "then": {"op": "sym", "value": "hit"},
                    "else": {"op": "sym", "value": "miss"}
                  }
                }
              ]
            }"#,
        )
        .expect("valid");
        let rec = crate::analysis::BatchRecord {
            id: "r1".into(),
            state: StateInput::default(),
        };
        let om = crate::omissions::audit_omissions(
            &g,
            &[rec],
            &["flag".into()],
            crate::omissions::OmissionConfig::default(),
        )
        .expect("omissions");
        // Each single set default is masked by the other false default, so the joint-unresolved
        // check must catch them and move both into unproven_inputs (never falsely claiming safe).
        assert!(om.items[0].safe_inputs.is_empty());
        assert_eq!(om.items[0].unproven_inputs.len(), 2);
    }
}
