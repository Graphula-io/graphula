//! Properties P7 to P9 of `docs/design/m6-randomized-differential-harness.md` over two swept
//! parameters.
//!
//! A 2D regime describes the interior of its polygon. Boundaries and equality loci are not
//! represented, so the closed-form property is checked at points in general position: strictly
//! inside one regime, and with every comparison that ties at the point still tying at two nearby
//! points in different directions. A tie that persists is an identity; a tie that does not is a
//! locus the engine drops, and the point is set aside and counted.
//!
//! `GRAPHULA_CHECK_SEED` and `GRAPHULA_CHECK_CASES` work as in `differential_1d.rs`.

mod support;

use std::collections::BTreeMap;

use graphula_core::{
    discretize_2d, eval_point, Atlas2D, CoreError, Point2D, ScalarValue, StateInput,
    DEFAULT_MAX_CELLS_2D,
};
use graphula_ir::{FormulaGraph, Outcome, Rational};

use support::common::{
    dump_graph, env_u64, fail, guarded, ties_that_do_not_persist, to_scalar, Failure,
};
use support::generator::{generate_2d, Case2D};
use support::geometry::{nearby, on_boundary, points_for, strictly_inside};
use support::reference::{RefError, Reference};

/// A first seed of its own. The seed ranges of the tests overlap all the same; their cases differ
/// because each test has its own generator.
const DEFAULT_FIRST_SEED: u64 = 0x6772_6170_6875_6C61 ^ 0x2D;
const DEFAULT_CASES: u64 = 1500;

/// Seeds that once exposed a defect. They run on every invocation. A seed reproduces its defect
/// only while the generator is unchanged; the hand-written test for this one is in
/// `tests/condition_agreement.rs`.
///
/// - `0x6772_6170_6875_708E`: `discretize_2d` reported the outcome of a later boolean operand in cells where
///   an earlier operand had already decided the result (finding R12).
const PINNED_SEEDS: [u64; 1] = [0x6772_6170_6875_708E];

#[derive(Default)]
struct Stats {
    cases_checked: usize,
    /// Cases the engine refused because the sweep exceeded its cell budget.
    over_budget: usize,
    /// Cases the engine refused with an arithmetic overflow.
    overflow_cases: usize,
    regimes: usize,
    points_checked: usize,
    comparisons: usize,
    /// Points strictly inside a regime that lie on a locus the engine does not represent.
    on_locus: usize,
    /// Drawn points that were not strictly inside the regime they were drawn for.
    not_interior: usize,
    /// Points the reference or the point evaluator could not answer within `i128`.
    skipped_points: usize,
    area_sums_skipped: usize,
    /// Adjacency edge ends whose position on a polygon could not be decided within `i128`.
    edge_ends_skipped: usize,
}

fn state_at(case: &Case2D, p: Point2D) -> StateInput {
    let mut st = case.state.clone();
    st.params.insert("x".to_string(), Some(p.x));
    st.params.insert("y".to_string(), Some(p.y));
    st
}

/// The reference's answers for every output at `p`, and the comparisons that tied on the way.
#[allow(clippy::type_complexity)]
fn reference_at(
    graph: &FormulaGraph,
    circumstances: &BTreeMap<String, String>,
    case: &Case2D,
    p: Point2D,
) -> Result<(Vec<Outcome<ScalarValue>>, std::collections::BTreeSet<usize>), RefError> {
    let st = state_at(case, p);
    let mut reference = Reference::new(graph, circumstances, &st.params);
    let mut out = Vec::with_capacity(case.outputs.len());
    for oid in &case.outputs {
        out.push(reference.node(oid)?.map(to_scalar));
    }
    Ok((out, reference.ties().clone()))
}

fn check_adjacency(atlas: &Atlas2D, stats: &mut Stats) -> Result<(), Failure> {
    for adj in &atlas.adjacencies {
        if adj.left_regime == adj.right_regime {
            return fail(
                "P9",
                format!("regime {} is adjacent to itself", adj.left_regime),
            );
        }
        let (a, b) = adj.edge;
        if a == b {
            return fail(
                "P9",
                format!("adjacency edge at ({}, {}) has no length", a.x, a.y),
            );
        }
        for idx in [adj.left_regime, adj.right_regime] {
            let poly = &atlas.regimes[idx].polygon;
            for end in [a, b] {
                let on = on_boundary(poly, end);
                if on.is_none() {
                    stats.edge_ends_skipped += 1;
                }
                if on == Some(false) {
                    return fail(
                        "P9",
                        format!(
                            "edge end ({}, {}) is not on the boundary of regime {}",
                            end.x, end.y, idx
                        ),
                    );
                }
            }
        }
    }
    Ok(())
}

fn check_case(case: &Case2D, stats: &mut Stats) -> Result<(), Failure> {
    let atlas = match discretize_2d(
        &case.graph,
        "x",
        case.x_lo,
        case.x_hi,
        "y",
        case.y_lo,
        case.y_hi,
        &case.state,
        &case.outputs,
        DEFAULT_MAX_CELLS_2D,
    ) {
        Ok(a) => a,
        Err(CoreError::CellLimitExceeded(_)) => {
            stats.over_budget += 1;
            return Ok(());
        }
        Err(CoreError::Rational(_)) => {
            stats.overflow_cases += 1;
            return Ok(());
        }
        Err(e) => {
            return fail(
                "engine",
                format!("discretize_2d failed on an affine case: {}", e),
            )
        }
    };
    stats.cases_checked += 1;
    stats.regimes += atlas.regimes.len();

    // P8: the regimes' areas sum exactly to the area of the box.
    let mut total = Some(Rational::ZERO);
    for reg in &atlas.regimes {
        total = total.and_then(|t| t.checked_add(reg.area).ok());
    }
    match total {
        Some(sum) => {
            let box_area = case
                .x_hi
                .checked_sub(case.x_lo)
                .unwrap()
                .checked_mul(case.y_hi.checked_sub(case.y_lo).unwrap())
                .unwrap();
            if sum != box_area || atlas.total_area != box_area {
                return fail(
                    "P8",
                    format!(
                        "regime areas sum to {}, the atlas reports {}, the box has {}",
                        sum, atlas.total_area, box_area
                    ),
                );
            }
        }
        None => stats.area_sums_skipped += 1,
    }

    check_adjacency(&atlas, stats)?;

    // P7: at points in general position, the regime's closed form, eval_point and the reference agree.
    for reg in &atlas.regimes {
        for p in points_for(&reg.polygon, reg.witness) {
            match strictly_inside(&reg.polygon, p) {
                Some(true) => {}
                Some(false) => {
                    stats.not_interior += 1;
                    continue;
                }
                None => {
                    stats.skipped_points += 1;
                    continue;
                }
            }
            let Some((q1, q2)) = nearby(&reg.polygon, p) else {
                stats.skipped_points += 1;
                continue;
            };
            let at_p = reference_at(&case.graph, &atlas.circumstances, case, p);
            let at_q1 = reference_at(&case.graph, &atlas.circumstances, case, q1);
            let at_q2 = reference_at(&case.graph, &atlas.circumstances, case, q2);
            let (answers, ties) = match (at_p, at_q1, at_q2) {
                (Ok((answers, ties)), Ok((_, t1)), Ok((_, t2))) => {
                    if ties_that_do_not_persist(&ties, &t1, &t2) {
                        stats.on_locus += 1;
                        continue;
                    }
                    (answers, ties)
                }
                (Err(RefError::Malformed(m)), _, _)
                | (_, Err(RefError::Malformed(m)), _)
                | (_, _, Err(RefError::Malformed(m))) => {
                    return fail("harness", format!("reference could not evaluate: {}", m))
                }
                _ => {
                    stats.skipped_points += 1;
                    continue;
                }
            };
            let _ = ties;

            let direct = match eval_point(&case.graph, &state_at(case, p), None, &case.outputs) {
                Ok(ev) => ev,
                Err(CoreError::Rational(_)) => {
                    stats.skipped_points += 1;
                    continue;
                }
                Err(e) => {
                    return fail(
                        "engine",
                        format!("eval_point failed at ({}, {}): {}", p.x, p.y, e),
                    )
                }
            };

            stats.points_checked += 1;
            for (oid, via_reference) in case.outputs.iter().zip(answers.iter()) {
                let via_regime = match reg.outputs[oid].formula.clone().try_map(|f| f.eval_at(p)) {
                    Ok(v) => v,
                    Err(CoreError::Rational(_)) => {
                        stats.skipped_points += 1;
                        continue;
                    }
                    Err(e) => {
                        return fail(
                            "engine",
                            format!(
                                "regime formula for {} failed at ({}, {}): {}",
                                oid, p.x, p.y, e
                            ),
                        )
                    }
                };
                let via_point = &direct.outputs[oid];
                stats.comparisons += 1;
                if &via_regime != via_point || via_point != via_reference {
                    return fail(
                        "P7",
                        format!(
                            "node {} at ({}, {}) in regime {}\n  regime:    {:?}\n  eval_point: {:?}\n  reference: {:?}",
                            oid, p.x, p.y, reg.index, via_regime, via_point, via_reference
                        ),
                    );
                }
            }
        }
    }
    Ok(())
}

fn dump(case: &Case2D) -> String {
    dump_graph("2d", case.seed, &case.json)
}

#[test]
fn cells_agree_with_direct_and_reference_evaluation_on_generated_graphs() {
    let first = env_u64("GRAPHULA_CHECK_SEED", DEFAULT_FIRST_SEED);
    let cases = env_u64("GRAPHULA_CHECK_CASES", DEFAULT_CASES);

    let mut stats = Stats::default();
    let mut ops: BTreeMap<&'static str, usize> = BTreeMap::new();
    for i in 0..cases {
        let seed = first.wrapping_add(i);
        let case = guarded(seed, &|| "(not generated)".to_string(), || {
            generate_2d(seed)
        });
        for (op, n) in &case.ops {
            *ops.entry(op).or_insert(0) += n;
        }
        let checked = guarded(seed, &|| dump(&case), || check_case(&case, &mut stats));
        if let Err(f) = checked {
            panic!(
                "property {} failed for seed {}\n{}\nbox: x in [{}, {}], y in [{}, {}]\nstate: {:?}\ngraph: {}\nreproduce: GRAPHULA_CHECK_SEED={} GRAPHULA_CHECK_CASES=1 cargo test -p graphula-core --test differential_2d",
                f.property,
                seed,
                f.detail,
                case.x_lo,
                case.x_hi,
                case.y_lo,
                case.y_hi,
                case.state,
                dump(&case),
                seed
            );
        }
    }

    for seed in PINNED_SEEDS {
        let case = guarded(seed, &|| "(not generated)".to_string(), || {
            generate_2d(seed)
        });
        let checked = guarded(seed, &|| dump(&case), || check_case(&case, &mut stats));
        if let Err(f) = checked {
            panic!(
                "property {} failed for pinned seed {}\n{}\ngraph: {}",
                f.property,
                seed,
                f.detail,
                dump(&case)
            );
        }
    }

    println!(
        "differential_2d: {} cases from seed {}: {} checked, {} over the cell budget, {} refused on overflow; {} regimes, {} points checked, {} comparisons, {} points on a locus, {} not interior, {} skipped, {} area sums skipped",
        cases,
        first,
        stats.cases_checked,
        stats.over_budget,
        stats.overflow_cases,
        stats.regimes,
        stats.points_checked,
        stats.comparisons,
        stats.on_locus,
        stats.not_interior,
        stats.skipped_points,
        stats.area_sums_skipped
    );
    for (op, n) in &ops {
        println!("differential_2d: operator {:<18} {}", op, n);
    }
    println!(
        "differential_2d: {} adjacency edge ends skipped on overflow",
        stats.edge_ends_skipped
    );

    // A run that checks nothing must not pass.
    let runs = cases as usize + PINNED_SEEDS.len();
    let refused = stats.over_budget + stats.overflow_cases;
    assert_eq!(
        stats.cases_checked + refused,
        runs,
        "every case is checked or counted as refused"
    );
    assert!(
        stats.regimes >= stats.cases_checked
            && stats.points_checked + stats.on_locus + stats.skipped_points >= stats.regimes,
        "too little was checked: {} regimes and {} points over {} cases",
        stats.regimes,
        stats.points_checked,
        stats.cases_checked
    );
    // The ratios below are asserted only for runs large enough for a ratio to mean something. A
    // run of a few cases, made to reproduce one seed, can legitimately set every point aside.
    if runs >= 200 {
        assert!(
            stats.comparisons >= stats.points_checked,
            "{} comparisons over {} points",
            stats.comparisons,
            stats.points_checked
        );
        assert!(
            20 * stats.edge_ends_skipped <= stats.regimes,
            "{} adjacency edge ends could not be placed, over {} regimes",
            stats.edge_ends_skipped,
            stats.regimes
        );
        assert!(
            20 * refused <= runs,
            "{} of {} cases were refused",
            refused,
            runs
        );
        let drawn =
            stats.points_checked + stats.on_locus + stats.skipped_points + stats.not_interior;
        assert!(
            10 * (stats.on_locus + stats.skipped_points + stats.not_interior) <= drawn,
            "{} of {} drawn points were set aside or skipped",
            drawn - stats.points_checked,
            drawn
        );
        assert!(
            20 * stats.area_sums_skipped <= stats.cases_checked,
            "{} of {} area sums were skipped",
            stats.area_sums_skipped,
            stats.cases_checked
        );
        assert_eq!(
            ops.len(),
            31,
            "the generator must draw all 21 expression operators and all 10 condition predicates; drew {:?}",
            ops.keys().collect::<Vec<_>>()
        );
    }
}
