use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use graphula_core::{
    analyze_cliffs, discretize_1d, discretize_2d, eval_point, flip_2d, optimize_1d, BoundaryKind,
    Constraint, OptDirection, Point2D, ScalarValue, StateInput, DEFAULT_MAX_CELLS_2D,
};
use graphula_ir::{FormulaGraph, Outcome, Rational};

fn load_saas_fixture() -> FormulaGraph {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/saas-tiered-pricing.json");
    let raw = fs::read_to_string(&path).expect("read saas-tiered-pricing.json");
    let mut graph = FormulaGraph::from_json_str(&raw).expect("parse saas-tiered-pricing.json");
    graph.validate().expect("validate saas-tiered-pricing.json");
    graph
}

fn r(num: i128, den: i128) -> Rational {
    Rational::new(num, den).expect("valid rational")
}

#[test]
fn schema_validates_and_declares_expected_interface() {
    let graph = load_saas_fixture();
    assert_eq!(graph.id, "saas-tiered-pricing-synthetic");
    assert_eq!(graph.params.len(), 3);
    assert_eq!(graph.circumstances.len(), 3);
    assert_eq!(graph.nodes.len(), 13);
}

#[test]
fn discretize_1d_and_cliffs_on_seats_capture_hard_credit_cliff_and_scale_crossover() {
    let graph = load_saas_fixture();
    let outputs = vec![
        "effective_monthly_cost".to_string(),
        "recommended_plan".to_string(),
        "growth_seat_credit".to_string(),
    ];
    let report = analyze_cliffs(
        &graph,
        "seats",
        Rational::from_int(1),
        Rational::from_int(500),
        &StateInput::default(),
        Some(Rational::from_int(48)),
        &outputs,
    )
    .expect("analyze_cliffs on seats");

    let prox = report.proximity.expect("proximity at seats=48");
    assert!(prox.nearest_lower.is_none());
    let (upper_dist, upper_b) = prox.nearest_upper.expect("upper boundary at seats=50");
    assert_eq!(upper_dist, Rational::from_int(2));
    assert_eq!(upper_b.at, Rational::from_int(50));
    assert_eq!(upper_b.kind, BoundaryKind::Cliff);
    assert_eq!(
        upper_b.value_jumps.get("growth_seat_credit"),
        Some(&Rational::from_int(180))
    );
    assert_eq!(
        upper_b.value_jumps.get("effective_monthly_cost"),
        Some(&r(-355, 4))
    );
    assert_eq!(
        upper_b.label_flips.get("recommended_plan"),
        Some(&("starter".to_string(), "growth".to_string()))
    );

    let scale_flip = report
        .atlas
        .boundaries
        .iter()
        .find(|b| b.at == r(1905, 8) && b.label_flips.contains_key("recommended_plan"))
        .expect("growth -> scale crossover at seats = 238.125");
    assert_eq!(
        scale_flip.label_flips.get("recommended_plan"),
        Some(&("growth".to_string(), "scale".to_string()))
    );
}

#[test]
fn discretize_1d_on_api_calls_captures_progressive_kinks_plan_flip_and_flags() {
    let graph = load_saas_fixture();
    let outputs = vec![
        "effective_monthly_cost".to_string(),
        "recommended_plan".to_string(),
        "billing_flags".to_string(),
    ];
    let atlas = discretize_1d(
        &graph,
        "api_calls_k",
        Rational::from_int(0),
        Rational::from_int(5000),
        &StateInput::default(),
        &outputs,
    )
    .expect("discretize_1d on api_calls_k");

    let kink_positions: Vec<Rational> = atlas
        .boundaries
        .iter()
        .filter(|b| b.kind == BoundaryKind::Kink)
        .map(|b| b.at)
        .collect();
    assert!(kink_positions.contains(&Rational::from_int(100)));
    assert!(kink_positions.contains(&Rational::from_int(1000)));
    assert!(kink_positions.contains(&Rational::from_int(3000)));

    let plan_flip = atlas
        .boundaries
        .iter()
        .find(|b| b.label_flips.contains_key("recommended_plan"))
        .expect("starter -> growth flip");
    assert_eq!(plan_flip.at, Rational::from_int(2300));
    assert_eq!(
        plan_flip.label_flips.get("recommended_plan"),
        Some(&("starter".to_string(), "growth".to_string()))
    );

    let last_regime = atlas.regimes.last().expect("last regime");
    assert_eq!(
        last_regime.outputs["billing_flags"].at_hi,
        Outcome::Determined(ScalarValue::Set(BTreeSet::from([
            "exceeds_starter_cap".to_string(),
            "high_api_volume".to_string(),
        ])))
    );
}

#[test]
fn discretize_2d_conserves_exact_unit_area_and_finds_all_three_plans() {
    let graph = load_saas_fixture();
    let outputs = vec![
        "recommended_plan".to_string(),
        "effective_monthly_cost".to_string(),
    ];
    let atlas = discretize_2d(
        &graph,
        "api_calls_k",
        Rational::from_int(0),
        Rational::from_int(5000),
        "storage_gb",
        Rational::from_int(0),
        Rational::from_int(10000),
        &StateInput::default(),
        &outputs,
        DEFAULT_MAX_CELLS_2D,
    )
    .expect("discretize_2d api_calls_k x storage_gb");

    assert_eq!(atlas.total_area, Rational::from_int(50_000_000));
    let mut area_sum = Rational::from_int(0);
    let mut frac_sum = Rational::from_int(0);
    let mut seen_plans = BTreeSet::new();
    for reg in &atlas.regimes {
        assert!(reg.area.is_positive());
        area_sum = area_sum.checked_add(reg.area).expect("sum area");
        frac_sum = frac_sum
            .checked_add(reg.area_fraction)
            .expect("sum area_fraction");
        if let Outcome::Determined(ScalarValue::Sym(plan)) =
            &reg.outputs["recommended_plan"].at_witness
        {
            seen_plans.insert(plan.clone());
        }
    }
    assert_eq!(area_sum, atlas.total_area);
    assert_eq!(frac_sum, Rational::from_int(1));
    assert_eq!(
        seen_plans,
        BTreeSet::from([
            "starter".to_string(),
            "growth".to_string(),
            "scale".to_string(),
        ])
    );
}

#[test]
fn optimize_1d_jumps_hard_credit_cliff_and_respects_annual_discount() {
    let graph = load_saas_fixture();
    let constraints = vec![Constraint::SymEq {
        node: "recommended_plan".to_string(),
        sym: "growth".to_string(),
    }];
    let extra = vec!["growth_seat_credit".to_string()];

    let monthly = optimize_1d(
        &graph,
        "seats",
        Rational::from_int(1),
        Rational::from_int(500),
        &StateInput::default(),
        "effective_monthly_cost",
        OptDirection::Minimize,
        &constraints,
        &extra,
    )
    .expect("optimize_1d monthly");

    let best_monthly = monthly.best.expect("feasible growth optimum");
    assert!(best_monthly.attained);
    assert_eq!(best_monthly.optimal_at, Rational::from_int(50));
    assert_eq!(best_monthly.objective_value, r(3021, 4));
    assert_eq!(
        best_monthly.outputs_at_optimum["growth_seat_credit"],
        Outcome::Determined(ScalarValue::Num(Rational::from_int(180)))
    );

    let mut annual_state = StateInput::default();
    annual_state
        .circumstances
        .insert("billing_cycle".to_string(), "annual".to_string());
    let annual = optimize_1d(
        &graph,
        "seats",
        Rational::from_int(1),
        Rational::from_int(500),
        &annual_state,
        "effective_monthly_cost",
        OptDirection::Minimize,
        &constraints,
        &extra,
    )
    .expect("optimize_1d annual");

    let best_annual = annual.best.expect("feasible annual growth optimum");
    assert!(best_annual.attained);
    assert_eq!(best_annual.optimal_at, Rational::from_int(50));
    assert_eq!(
        best_annual.objective_value,
        r(3021, 4).checked_mul(r(17, 20)).expect("exact 0.85 scale")
    );
}

#[test]
fn flip_2d_solves_plan_transition_counterfactuals() {
    let graph = load_saas_fixture();
    let start = Point2D {
        x: Rational::from_int(250),
        y: Rational::from_int(500),
    };
    let extra = vec![
        "effective_monthly_cost".to_string(),
        "recommended_plan".to_string(),
    ];

    let to_growth = flip_2d(
        &graph,
        "api_calls_k",
        Rational::from_int(0),
        Rational::from_int(5000),
        "storage_gb",
        Rational::from_int(0),
        Rational::from_int(10000),
        start,
        Rational::from_int(1),
        Rational::from_int(1),
        &StateInput::default(),
        &[Constraint::SymEq {
            node: "recommended_plan".to_string(),
            sym: "growth".to_string(),
        }],
        &extra,
        DEFAULT_MAX_CELLS_2D,
        Some(Rational::from_int(1)),
    )
    .expect("flip_2d to growth");

    let best_growth = to_growth.best.expect("growth counterfactual");
    assert!(!to_growth.already_satisfied);
    assert!(best_growth.attained);
    assert_eq!(
        best_growth.target_at,
        Point2D {
            x: Rational::from_int(2300),
            y: Rational::from_int(500),
        }
    );
    assert_eq!(best_growth.weighted_l1_distance, Rational::from_int(2050));
    assert_eq!(
        best_growth
            .actionable
            .as_ref()
            .expect("step=1 actionable")
            .target_at,
        best_growth.target_at
    );

    let to_scale = flip_2d(
        &graph,
        "api_calls_k",
        Rational::from_int(0),
        Rational::from_int(5000),
        "storage_gb",
        Rational::from_int(0),
        Rational::from_int(10000),
        start,
        Rational::from_int(1),
        Rational::from_int(1),
        &StateInput::default(),
        &[Constraint::SymEq {
            node: "recommended_plan".to_string(),
            sym: "scale".to_string(),
        }],
        &extra,
        DEFAULT_MAX_CELLS_2D,
        Some(Rational::from_int(1)),
    )
    .expect("flip_2d to scale");

    let best_scale = to_scale.best.expect("scale counterfactual");
    assert!(best_scale.attained);
    assert_eq!(
        best_scale.target_at,
        Point2D {
            x: Rational::from_int(5000),
            y: Rational::from_int(3000),
        }
    );
    assert_eq!(best_scale.weighted_l1_distance, Rational::from_int(7250));
}

#[test]
fn starter_tier_gates_outside_scope_above_4500k_api_calls() {
    let graph = load_saas_fixture();
    let mut state = StateInput::default();
    state
        .circumstances
        .insert("contract_tier".to_string(), "starter".to_string());
    let outputs = vec![
        "effective_monthly_cost".to_string(),
        "recommended_plan".to_string(),
    ];

    let atlas = discretize_1d(
        &graph,
        "api_calls_k",
        Rational::from_int(0),
        Rational::from_int(5000),
        &state,
        &outputs,
    )
    .expect("discretize_1d starter");

    let status_boundary = atlas
        .boundaries
        .iter()
        .find(|b| b.kind == BoundaryKind::StatusChange)
        .expect("status change at 4500");
    assert_eq!(status_boundary.at, Rational::from_int(4500));

    let expected_boundary_msg = "starter plan capped at 4500k monthly API calls".to_string();
    let last = atlas.regimes.last().expect("outside_scope regime");
    assert_eq!(
        last.outputs["recommended_plan"].at_hi,
        Outcome::OutsideScope(expected_boundary_msg.clone())
    );
    assert_eq!(
        last.outputs["effective_monthly_cost"].at_hi,
        Outcome::OutsideScope(expected_boundary_msg.clone())
    );

    let mut point_state = state.clone();
    point_state
        .params
        .insert("api_calls_k".to_string(), Some(Rational::from_int(4501)));
    let ev = eval_point(&graph, &point_state, None, &outputs).expect("eval_point at 4501");
    assert_eq!(
        ev.outputs["recommended_plan"],
        Outcome::OutsideScope(expected_boundary_msg.clone())
    );
    assert_eq!(
        ev.outputs["effective_monthly_cost"],
        Outcome::OutsideScope(expected_boundary_msg)
    );
}
