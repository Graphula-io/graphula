use std::collections::{BTreeMap, BTreeSet};

use graphula_core::{
    discretize_2d, eval_point, flip_2d, Constraint, Point2D, ScalarValue, StateInput,
    DEFAULT_MAX_CELLS_2D,
};
use graphula_ir::{FormulaGraph, Outcome, Rational};

const RELU_FIXTURE: &str = include_str!("../../../fixtures/relu-2d-safety.json");
const TROPICAL_FIXTURE: &str = include_str!("../../../fixtures/tropical-grobner-fan.json");

fn r(s: &str) -> Rational {
    Rational::parse_exact(s).expect("valid rational literal")
}

#[test]
fn relu_2d_safety_validates_conserves_area_and_flips_to_safe() {
    let graph = FormulaGraph::from_json_str(RELU_FIXTURE).expect("relu fixture should validate");
    let state = StateInput::default();
    let outputs = vec!["verdict".to_string(), "active_neurons".to_string()];

    let atlas = discretize_2d(
        &graph,
        "x1",
        r("-10"),
        r("10"),
        "x2",
        r("-10"),
        r("10"),
        &state,
        &outputs,
        DEFAULT_MAX_CELLS_2D,
    )
    .expect("discretize_2d should succeed for relu-2d-safety");

    assert_eq!(atlas.total_area, r("400"));

    let mut total_area = Rational::ZERO;
    let mut total_fraction = Rational::ZERO;
    let mut verdicts = BTreeSet::new();
    let mut neuron_signatures: BTreeSet<BTreeSet<String>> = BTreeSet::new();

    for reg in &atlas.regimes {
        assert!(
            reg.area.is_positive(),
            "regime {} has non-positive area",
            reg.index
        );
        total_area = total_area.checked_add(reg.area).expect("area sum");
        total_fraction = total_fraction
            .checked_add(reg.area_fraction)
            .expect("area_fraction sum");

        if let Some(v) = reg.outputs.get("verdict") {
            if let Outcome::Determined(ScalarValue::Sym(sym)) = &v.at_witness {
                verdicts.insert(sym.clone());
            }
        }
        if let Some(n) = reg.outputs.get("active_neurons") {
            if let Outcome::Determined(ScalarValue::Set(tags)) = &n.at_witness {
                neuron_signatures.insert(tags.clone());
            }
        }
    }

    assert_eq!(total_area, atlas.total_area);
    assert_eq!(total_fraction, Rational::ONE);
    assert!(verdicts.contains("safe"), "expected safe regime");
    assert!(verdicts.contains("unsafe"), "expected unsafe regime");
    assert!(
        neuron_signatures.len() >= 4,
        "expected multiple ReLU activation signatures, got {:?}",
        neuron_signatures
    );

    // Circumstance override: shield_mode=bypass collapses verdict to "bypassed".
    let mut bypass_state = StateInput::default();
    bypass_state
        .circumstances
        .insert("shield_mode".to_string(), "bypass".to_string());
    let bypass_atlas = discretize_2d(
        &graph,
        "x1",
        r("-10"),
        r("10"),
        "x2",
        r("-10"),
        r("10"),
        &bypass_state,
        &["verdict".to_string()],
        DEFAULT_MAX_CELLS_2D,
    )
    .expect("bypass discretize_2d");
    assert_eq!(bypass_atlas.regimes.len(), 1);
    assert_eq!(
        bypass_atlas.regimes[0].outputs["verdict"].at_witness,
        Outcome::Determined(ScalarValue::Sym("bypassed".to_string()))
    );

    // Exact L1 counterfactual from unsafe point (4, 0) to verdict == "safe".
    let target = Constraint::parse_for_graph("verdict==safe", &graph).expect("valid constraint");
    let flip = flip_2d(
        &graph,
        "x1",
        r("-10"),
        r("10"),
        "x2",
        r("-10"),
        r("10"),
        Point2D {
            x: r("4"),
            y: r("0"),
        },
        Rational::ONE,
        Rational::ONE,
        &state,
        &[target],
        &["unsafe_logit".to_string(), "active_neurons".to_string()],
        DEFAULT_MAX_CELLS_2D,
        None,
    )
    .expect("flip_2d should succeed");

    assert!(!flip.already_satisfied);
    let best = flip.best.expect("expected a valid flip candidate to safe");
    assert_eq!(best.weighted_l1_distance, r("16/7"));
    assert_eq!(
        best.target_at,
        Point2D {
            x: r("4"),
            y: r("16/7")
        }
    );

    let mut target_state = StateInput::default();
    target_state
        .params
        .insert("x1".to_string(), Some(best.target_at.x));
    target_state
        .params
        .insert("x2".to_string(), Some(best.target_at.y));
    let ev = eval_point(&graph, &target_state, None, &outputs).expect("eval at flip target");
    assert_eq!(
        ev.outputs.get("verdict"),
        Some(&Outcome::Determined(ScalarValue::Sym("safe".to_string())))
    );
}

#[test]
fn tropical_grobner_fan_covers_all_six_chambers_and_agrees_with_eval_point() {
    let graph =
        FormulaGraph::from_json_str(TROPICAL_FIXTURE).expect("tropical fixture should validate");
    let state = StateInput::default();
    let outputs = vec!["trop_val".to_string(), "initial_monomial".to_string()];

    let atlas = discretize_2d(
        &graph,
        "wx",
        r("-6"),
        r("6"),
        "wy",
        r("-6"),
        r("6"),
        &state,
        &outputs,
        DEFAULT_MAX_CELLS_2D,
    )
    .expect("discretize_2d should succeed for tropical-grobner-fan");

    assert_eq!(atlas.total_area, r("144"));

    let mut total_area = Rational::ZERO;
    let mut total_fraction = Rational::ZERO;
    let mut chamber_areas: BTreeMap<String, Rational> = BTreeMap::new();

    for reg in &atlas.regimes {
        assert!(
            reg.area.is_positive(),
            "regime {} has non-positive area",
            reg.index
        );
        total_area = total_area.checked_add(reg.area).expect("area sum");
        total_fraction = total_fraction
            .checked_add(reg.area_fraction)
            .expect("area_fraction sum");

        let mono = match &reg.outputs["initial_monomial"].at_witness {
            Outcome::Determined(ScalarValue::Sym(s)) => s.clone(),
            other => panic!("expected determined initial_monomial, got {:?}", other),
        };
        let entry = chamber_areas.entry(mono).or_insert(Rational::ZERO);
        *entry = entry.checked_add(reg.area).expect("chamber area sum");

        // Verify regime closed-form witness agrees with direct point evaluation.
        let mut pt_state = StateInput::default();
        pt_state
            .params
            .insert("wx".to_string(), Some(reg.witness.x));
        pt_state
            .params
            .insert("wy".to_string(), Some(reg.witness.y));
        let ev = eval_point(&graph, &pt_state, None, &outputs).expect("eval_point at witness");
        assert_eq!(
            ev.outputs.get("initial_monomial"),
            Some(&reg.outputs["initial_monomial"].at_witness),
            "initial_monomial mismatch at witness ({}, {})",
            reg.witness.x,
            reg.witness.y
        );
        assert_eq!(
            ev.outputs.get("trop_val"),
            Some(&reg.outputs["trop_val"].at_witness),
            "trop_val mismatch at witness ({}, {})",
            reg.witness.x,
            reg.witness.y
        );
    }

    assert_eq!(total_area, atlas.total_area);
    assert_eq!(total_fraction, Rational::ONE);

    let expected_chambers = ["m_1", "m_x", "m_y", "m_xy", "m_x2", "m_y2"];
    assert_eq!(chamber_areas.len(), expected_chambers.len());
    for name in expected_chambers {
        let area = chamber_areas
            .get(name)
            .copied()
            .unwrap_or_else(|| panic!("missing Grobner chamber '{}'", name));
        assert!(
            area.is_positive(),
            "chamber '{}' must have positive area",
            name
        );
    }
}
