use std::collections::BTreeSet;

use graphula_core::{
    discretize_2d, eval_point, flip_2d, optimize_2d, Constraint, OptDirection, Point2D,
    ScalarValue, StateInput, DEFAULT_MAX_CELLS_2D,
};
use graphula_ir::{FormulaGraph, Outcome, Rational};

const FIXTURE_JSON: &str = include_str!("../../../fixtures/enclave-accelerator-budget.json");

fn load_fixture() -> FormulaGraph {
    FormulaGraph::from_json_str(FIXTURE_JSON)
        .expect("enclave-accelerator-budget fixture must satisfy graphula/v1 schema")
}

#[test]
fn enclave_budget_schema_validates_with_expected_structure() {
    let graph = load_fixture();
    assert_eq!(graph.id, "enclave-accelerator-budget-v1-synthetic");
    assert_eq!(graph.params.len(), 4);
    assert_eq!(graph.circumstances.len(), 3);
    assert_eq!(graph.nodes.len(), 6);
    assert!(graph.node_def("tile_cycle_cost").is_some());
    assert!(graph.node_def("sram_page_limit").is_some());
    assert!(graph.node_def("cycle_headroom").is_some());
    assert!(graph.node_def("ratification_verdict").is_some());
    assert!(graph.node_def("enclave_tags").is_some());
}

#[test]
fn capability_none_prunes_2d_sweep_into_single_outside_scope_regime() {
    let graph = load_fixture();
    let mut state = StateInput::default();
    state
        .circumstances
        .insert("capability_level".to_string(), "none".to_string());

    let atlas = discretize_2d(
        &graph,
        "inner_dim_k",
        Rational::from_int(1),
        Rational::from_int(64),
        "cycle_budget",
        Rational::from_int(100),
        Rational::from_int(4000),
        &state,
        &[
            "ratification_verdict".to_string(),
            "enclave_tags".to_string(),
        ],
        DEFAULT_MAX_CELLS_2D,
    )
    .expect("capability_level=none 2D sweep must succeed");

    assert_eq!(
        atlas.regimes.len(),
        1,
        "cone-of-influence pruning must collapse sweep to 1 regime"
    );
    assert!(atlas.adjacencies.is_empty());
    assert_eq!(atlas.regimes[0].area_fraction, Rational::ONE);
    assert!(matches!(
        atlas.regimes[0].outputs["ratification_verdict"].at_witness,
        Outcome::OutsideScope(_)
    ));
    assert!(matches!(
        atlas.regimes[0].outputs["enclave_tags"].at_witness,
        Outcome::OutsideScope(_)
    ));
}

#[test]
fn discretize_2d_conserves_exact_area_and_agrees_with_eval_point() {
    let graph = load_fixture();
    let state = StateInput::default();
    let outputs = vec![
        "tile_cycle_cost".to_string(),
        "cycle_headroom".to_string(),
        "ratification_verdict".to_string(),
        "enclave_tags".to_string(),
    ];

    let atlas = discretize_2d(
        &graph,
        "inner_dim_k",
        Rational::from_int(1),
        Rational::from_int(64),
        "cycle_budget",
        Rational::from_int(100),
        Rational::from_int(4000),
        &state,
        &outputs,
        DEFAULT_MAX_CELLS_2D,
    )
    .expect("2D discretization of inner_dim_k x cycle_budget must succeed");

    let mut total_fraction = Rational::ZERO;
    let mut seen_verdicts = BTreeSet::new();

    for reg in &atlas.regimes {
        total_fraction = total_fraction.checked_add(reg.area_fraction).unwrap();

        let mut pt_state = state.clone();
        pt_state
            .params
            .insert("inner_dim_k".to_string(), Some(reg.witness.x));
        pt_state
            .params
            .insert("cycle_budget".to_string(), Some(reg.witness.y));

        let direct = eval_point(&graph, &pt_state, None, &outputs)
            .expect("eval_point at regime witness must succeed");

        for oid in &outputs {
            let from_regime = &reg.outputs[oid].at_witness;
            let from_point = &direct.outputs[oid];
            assert_eq!(
                from_regime, from_point,
                "regime {} output '{}' at witness {:?} disagreed with eval_point",
                reg.index, oid, reg.witness
            );
        }

        if let Outcome::Determined(ScalarValue::Sym(verdict)) =
            &reg.outputs["ratification_verdict"].at_witness
        {
            seen_verdicts.insert(verdict.clone());
        } else {
            panic!("expected determined Sym verdict in io_bounded regime");
        }
    }

    assert_eq!(total_fraction, Rational::ONE);
    assert!(seen_verdicts.contains("ratified"));
    assert!(seen_verdicts.contains("budget_exceeded"));
}

#[test]
fn optimize_2d_and_flip_2d_solve_ratification_boundaries() {
    let graph = load_fixture();
    let k_lo = Rational::from_int(1);
    let k_hi = Rational::from_int(64);
    let b_lo = Rational::from_int(100);
    let b_hi = Rational::from_int(4000);

    let ratified_constraint = vec![Constraint::SymEq {
        node: "ratification_verdict".to_string(),
        sym: "ratified".to_string(),
    }];

    // Default 8x8 tile_shape reaches full k=64 within 4000 cycles (cost=3280).
    let opt_8x8 = optimize_2d(
        &graph,
        "inner_dim_k",
        k_lo,
        k_hi,
        "cycle_budget",
        b_lo,
        b_hi,
        &StateInput::default(),
        "inner_dim_k",
        OptDirection::Maximize,
        &ratified_constraint,
        &["ratification_verdict".to_string()],
        DEFAULT_MAX_CELLS_2D,
    )
    .expect("optimize_2d under 8x8 must succeed");
    let best_8x8 = opt_8x8
        .best
        .expect("8x8 must have feasible ratified optimum");
    assert_eq!(best_8x8.objective_value, Rational::from_int(64));

    // 16x16 tile_shape hits the 4000-cycle cap at exact rational k = 2018/37.
    let mut state_16 = StateInput::default();
    state_16
        .circumstances
        .insert("tile_shape".to_string(), "16x16".to_string());
    let opt_16x16 = optimize_2d(
        &graph,
        "inner_dim_k",
        k_lo,
        k_hi,
        "cycle_budget",
        b_lo,
        b_hi,
        &state_16,
        "inner_dim_k",
        OptDirection::Maximize,
        &ratified_constraint,
        &["ratification_verdict".to_string()],
        DEFAULT_MAX_CELLS_2D,
    )
    .expect("optimize_2d under 16x16 must succeed");
    let best_16x16 = opt_16x16
        .best
        .expect("16x16 must have feasible ratified optimum");
    assert_eq!(best_16x16.objective_value, Rational::new(2018, 37).unwrap());

    // Counterfactual flip from budget_exceeded point (k=48, cycle_budget=600) to ratified.
    let flip = flip_2d(
        &graph,
        "inner_dim_k",
        k_lo,
        k_hi,
        "cycle_budget",
        b_lo,
        b_hi,
        Point2D {
            x: Rational::from_int(48),
            y: Rational::from_int(600),
        },
        Rational::ONE,
        Rational::ONE,
        &StateInput::default(),
        &ratified_constraint,
        &["tile_cycle_cost".to_string(), "cycle_headroom".to_string()],
        DEFAULT_MAX_CELLS_2D,
        Some(Rational::ONE),
    )
    .expect("flip_2d must succeed");

    assert!(!flip.already_satisfied);
    let exact_best = flip.best.expect("flip_2d must find exact boundary");
    assert_eq!(exact_best.target_at.x, Rational::new(95, 9).unwrap());
    assert_eq!(exact_best.target_at.y, Rational::from_int(600));

    let step_best = exact_best
        .actionable
        .expect("flip_2d with step=1 must find integer recovery point");
    assert_eq!(step_best.target_at.x, Rational::from_int(10));
    assert_eq!(step_best.target_at.y, Rational::from_int(600));
    assert_eq!(
        step_best.outputs_at_target["ratification_verdict"],
        Outcome::Determined(ScalarValue::Sym("ratified".to_string()))
    );
    assert_eq!(
        step_best.outputs_at_target["cycle_headroom"],
        Outcome::Determined(ScalarValue::Num(Rational::from_int(20)))
    );
}
