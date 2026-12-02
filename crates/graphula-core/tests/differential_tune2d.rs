//! Properties P12 and P13 of `docs/design/m6-randomized-differential-harness.md`: exact tuning of
//! two parameters against a generated labeled corpus.
//!
//! For every cell `tune_2d` reports, the confusion counts are recomputed at the cell's points in
//! general position for the corpus, with `eval_point` and the reference interpreter in agreement.
//! Those points must all give the same counts, and the counts must equal the cell's.
//!
//! `tune_2d` counts a cell by evaluating every record at the cell's witness. When that witness is
//! not in general position, the count can be one that holds only on a line (finding R13). Such a
//! cell is *set aside* and counted. A cell whose counts differ from brute force while its witness
//! is in general position is a failure.
//!
//! The reported optimum must be one of the reported cells. A point in general position that is
//! feasible and strictly better than it is a failure, unless the cell that holds the point was
//! set aside. That is the one way a miscounted cell displaces the true optimum: its reported
//! counts understate it, or overstate the cell that was chosen in its place. A better point in a
//! cell whose counts are right means the tuner ranked its own cells wrongly, whatever else in the
//! report was miscounted.
//!
//! `GRAPHULA_CHECK_SEED` and `GRAPHULA_CHECK_CASES` work as in `differential_1d.rs`.

mod support;

use std::collections::BTreeSet;

use graphula_core::{
    eval_point, tune_2d, CoreError, LabeledRecord, Point2D, Polygon, ScalarValue, StateInput,
    DEFAULT_MAX_CELLS_2D,
};
use graphula_ir::{FormulaGraph, Outcome, Rational};

use support::common::{
    dump_graph, env_u64, fail, guarded, ties_that_do_not_persist, to_scalar, Failure,
};
use support::confusion::{class_of, metrics, same_metrics, strictly_better, Tuple};
use support::generator::{generate_tune_2d, TuneCase2D};
use support::geometry::{nearby, points_for, strictly_inside};
use support::reference::{RefError, Reference};

/// A first seed of its own. The seed ranges of the tests overlap all the same; their cases differ
/// because each test has its own generator.
const DEFAULT_FIRST_SEED: u64 = 0x6772_6170_6875_6C61 ^ 0x2D7E;
const DEFAULT_CASES: u64 = 200;

/// Seeds whose report has at least one cell that `tune_2d` counts from a witness on a locus
/// (finding R13). They run on every invocation, and until M7 takes counts from regime classes
/// each must set aside at least one cell: that is the defect, reproduced. M7 turns the
/// expectation into zero.
const R13_SEEDS: [u64; 2] = [0x6772_6170_6875_42A0, 0x6772_6170_6875_457A];

#[derive(Default)]
struct Stats {
    cases_checked: usize,
    over_budget: usize,
    overflow_cases: usize,
    cells: usize,
    /// Cells whose reported counts differ from brute force while their witness is not in general
    /// position for the corpus: finding R13. Zero once counts come from regime classes.
    cells_set_aside: usize,
    /// Cells with no drawn point in general position, about which the test says nothing.
    cells_unchecked: usize,
    /// Cells whose reported counts differ from brute force and whose witness could not be
    /// classified within `i128`, so that the test cannot say which of the two cases they are.
    cells_undecided: usize,
    /// Reports in which a general-position point of a set-aside cell beats the reported optimum.
    optima_set_aside: usize,
    points_checked: usize,
    points_on_locus: usize,
    skipped_points: usize,
    area_sums_skipped: usize,
    record_evaluations: usize,
}

fn record_state(rec: &LabeledRecord, p: Point2D) -> StateInput {
    let mut st = rec.state.clone();
    st.params.insert("x".to_string(), Some(p.x));
    st.params.insert("y".to_string(), Some(p.y));
    st
}

/// The reference's answer for the verdict of one record at `p`, with the comparisons that tied.
fn reference_verdict(
    graph: &FormulaGraph,
    output: &str,
    rec: &LabeledRecord,
    p: Point2D,
) -> Result<(Outcome<ScalarValue>, BTreeSet<usize>), RefError> {
    let st = record_state(rec, p);
    let mut reference = Reference::new(graph, &st.circumstances, &st.params);
    let v = reference.node(output)?.map(to_scalar);
    Ok((v, reference.ties().clone()))
}

/// What brute force says at one point of a cell.
enum At {
    /// The point is in general position for the corpus, and this is the confusion tuple there.
    General(Tuple),
    /// Some record has a comparison that ties at the point and not at both nearby points.
    OnLocus,
    /// Exact arithmetic left `i128`, or no nearby points fit inside the cell.
    Skipped,
}

fn brute_force(
    case: &TuneCase2D,
    poly: &Polygon,
    p: Point2D,
    stats: &mut Stats,
) -> Result<At, Failure> {
    let Some((q1, q2)) = nearby(poly, p) else {
        return Ok(At::Skipped);
    };
    let outputs = vec![case.output.clone()];
    let mut t = Tuple::default();
    let mut general = true;
    for rec in &case.records {
        let Some(expected) = rec.expected.get(&case.output) else {
            continue;
        };
        let at_p = reference_verdict(&case.graph, &case.output, rec, p);
        let at_q1 = reference_verdict(&case.graph, &case.output, rec, q1);
        let at_q2 = reference_verdict(&case.graph, &case.output, rec, q2);
        let (via_reference, ties, t1, t2) = match (at_p, at_q1, at_q2) {
            (Ok((v, ties)), Ok((_, t1)), Ok((_, t2))) => (v, ties, t1, t2),
            (Err(RefError::Malformed(m)), _, _)
            | (_, Err(RefError::Malformed(m)), _)
            | (_, _, Err(RefError::Malformed(m))) => {
                return fail("harness", format!("reference could not evaluate: {}", m))
            }
            _ => return Ok(At::Skipped),
        };
        if ties_that_do_not_persist(&ties, &t1, &t2) {
            general = false;
        }

        // The two point evaluators agree at every point, on a locus or not.
        let direct = match eval_point(&case.graph, &record_state(rec, p), None, &outputs) {
            Ok(ev) => ev.outputs[&case.output].clone(),
            Err(CoreError::Rational(_)) => return Ok(At::Skipped),
            Err(e) => {
                return fail(
                    "engine",
                    format!(
                        "eval_point failed for record {} at ({}, {}): {}",
                        rec.id, p.x, p.y, e
                    ),
                )
            }
        };
        stats.record_evaluations += 1;
        if direct != via_reference {
            return fail(
                "P3",
                format!(
                    "record {} at ({}, {})\n  eval_point: {:?}\n  reference: {:?}",
                    rec.id, p.x, p.y, direct, via_reference
                ),
            );
        }
        t.count(
            expected.is_positive(&case.positive),
            class_of(&direct, &case.positive)?,
        );
    }
    Ok(if general { At::General(t) } else { At::OnLocus })
}

fn check_case(case: &TuneCase2D, stats: &mut Stats) -> Result<(), Failure> {
    let report = match tune_2d(
        &case.graph,
        "x",
        case.x_lo,
        case.x_hi,
        "y",
        case.y_lo,
        case.y_hi,
        &case.records,
        &case.output,
        &case.positive,
        case.objective,
        case.fp_cost,
        case.fn_cost,
        &case.constraints,
        DEFAULT_MAX_CELLS_2D,
    ) {
        Ok(r) => r,
        Err(CoreError::CellLimitExceeded(_)) => {
            stats.over_budget += 1;
            return Ok(());
        }
        Err(CoreError::Rational(_)) => {
            stats.overflow_cases += 1;
            return Ok(());
        }
        Err(e) => return fail("engine", format!("tune_2d failed: {}", e)),
    };
    stats.cases_checked += 1;
    stats.cells += report.cells.len();

    let labeled = case
        .records
        .iter()
        .filter(|r| r.expected.contains_key(&case.output))
        .count();
    if report.evaluated_records != labeled
        || report.skipped_unlabeled != case.records.len() - labeled
    {
        return fail(
            "P12",
            format!(
                "record accounting: reported {} evaluated and {} skipped; the corpus has {} labeled of {}",
                report.evaluated_records,
                report.skipped_unlabeled,
                labeled,
                case.records.len()
            ),
        );
    }

    // The cells' areas sum exactly to the area of the box.
    let box_area = case
        .x_hi
        .checked_sub(case.x_lo)
        .unwrap()
        .checked_mul(case.y_hi.checked_sub(case.y_lo).unwrap())
        .unwrap();
    let mut total = Some(Rational::ZERO);
    for c in &report.cells {
        total = total.and_then(|t| t.checked_add(c.area).ok());
    }
    match total {
        Some(sum) => {
            if sum != box_area || report.total_area != box_area {
                return fail(
                    "P12",
                    format!(
                        "cell areas sum to {}, the report says {}, the box has {}",
                        sum, report.total_area, box_area
                    ),
                );
            }
        }
        None => stats.area_sums_skipped += 1,
    }

    let metrics_of = |t: Tuple| metrics(t, case.fp_cost, case.fn_cost, &case.constraints);

    // P12: counts at every drawn point in general position.
    let mut set_aside: BTreeSet<usize> = BTreeSet::new();
    // Every checked point with the index of its cell and the brute-force tuple there.
    let mut general_points: Vec<(usize, Point2D, Tuple)> = Vec::new();
    for cell in &report.cells {
        let reported = Tuple::of_cell(cell);
        if !same_metrics(
            &metrics_of(reported),
            cell.precision,
            cell.recall,
            cell.fpr,
            cell.accuracy,
            cell.f1,
            cell.weighted_cost,
            cell.feasible,
        ) {
            return fail(
                "P12",
                format!(
                    "cell {}: a reported metric or its feasibility does not follow from its counts",
                    cell.index
                ),
            );
        }

        // The witness is the first drawn point.
        let mut witness_general = None;
        let mut here: Vec<(Point2D, Tuple)> = Vec::new();
        for (i, p) in points_for(&cell.polygon, cell.witness)
            .into_iter()
            .enumerate()
        {
            if strictly_inside(&cell.polygon, p) != Some(true) {
                stats.skipped_points += 1;
                continue;
            }
            match brute_force(case, &cell.polygon, p, stats)? {
                At::General(t) => {
                    stats.points_checked += 1;
                    if i == 0 {
                        witness_general = Some(true);
                    }
                    here.push((p, t));
                }
                At::OnLocus => {
                    stats.points_on_locus += 1;
                    if i == 0 {
                        witness_general = Some(false);
                    }
                }
                At::Skipped => stats.skipped_points += 1,
            }
        }

        let Some((p0, t0)) = here.first().copied() else {
            stats.cells_unchecked += 1;
            continue;
        };
        // Every record has one class throughout a cell, so every point in general position
        // gives the same counts.
        if let Some((p, t)) = here.iter().find(|(_, t)| *t != t0) {
            return fail(
                "P12",
                format!(
                    "cell {} is not constant: {:?} at ({}, {}) but {:?} at ({}, {})",
                    cell.index, t0, p0.x, p0.y, t, p.x, p.y
                ),
            );
        }
        if t0 != reported {
            match witness_general {
                Some(false) => {
                    set_aside.insert(cell.index);
                }
                None => {
                    stats.cells_undecided += 1;
                    continue;
                }
                Some(true) => {
                    return fail(
                        "P12",
                        format!(
                            "cell {} with witness ({}, {})\n  reported: {:?}\n  brute force at ({}, {}): {:?}",
                            cell.index, cell.witness.x, cell.witness.y, reported, p0.x, p0.y, t0
                        ),
                    );
                }
            }
        }
        general_points.extend(here.into_iter().map(|(p, t)| (cell.index, p, t)));
    }
    stats.cells_set_aside += set_aside.len();

    // P13. The reported optimum is one of the reported cells and is feasible. No point in general
    // position is feasible and strictly better, unless the cell holding that point was set aside.
    let best = match &report.best {
        Some(b) => {
            if !report.cells.contains(b) {
                return fail(
                    "P13",
                    format!(
                        "the reported optimum, cell {}, is not one of the reported cells",
                        b.index
                    ),
                );
            }
            if !b.feasible {
                return fail("P13", "the reported optimum is not feasible".to_string());
            }
            Some((b.index, metrics_of(Tuple::of_cell(b))))
        }
        None => None,
    };
    let mut excused = false;
    for (cell_index, p, t) in general_points {
        let m = metrics_of(t);
        if !m.feasible {
            continue;
        }
        let beaten = match &best {
            None => true,
            Some((_, bm)) => strictly_better(&m, bm, case.objective),
        };
        if !beaten {
            continue;
        }
        if set_aside.contains(&cell_index) {
            excused = true;
            continue;
        }
        return fail(
            "P13",
            format!(
                "({}, {}) in cell {} is feasible and better than the reported optimum: {:?}",
                p.x, p.y, cell_index, t
            ),
        );
    }
    if excused {
        stats.optima_set_aside += 1;
    }
    Ok(())
}

fn dump(case: &TuneCase2D) -> String {
    dump_graph("tune2d", case.seed, &case.json)
}

#[test]
fn tuned_cells_agree_with_brute_force_on_generated_corpora() {
    let first = env_u64("GRAPHULA_CHECK_SEED", DEFAULT_FIRST_SEED);
    let cases = env_u64("GRAPHULA_CHECK_CASES", DEFAULT_CASES);
    let list_set_aside = std::env::var("GRAPHULA_CHECK_LIST_SET_ASIDE").is_ok();

    let mut stats = Stats::default();
    for i in 0..cases {
        let seed = first.wrapping_add(i);
        let case = guarded(seed, &|| "(not generated)".to_string(), || {
            generate_tune_2d(seed)
        });
        let before = stats.cells_set_aside;
        let checked = guarded(seed, &|| dump(&case), || check_case(&case, &mut stats));
        if let Err(f) = checked {
            panic!(
                "property {} failed for seed {}\n{}\nbox: x in [{}, {}], y in [{}, {}], positive label {}, objective {:?}, constraints {:?}, {} records\ngraph: {}\nreproduce: GRAPHULA_CHECK_SEED={} GRAPHULA_CHECK_CASES=1 cargo test -p graphula-core --test differential_tune2d",
                f.property,
                seed,
                f.detail,
                case.x_lo,
                case.x_hi,
                case.y_lo,
                case.y_hi,
                case.positive,
                case.objective,
                case.constraints,
                case.records.len(),
                dump(&case),
                seed
            );
        }
        if list_set_aside && stats.cells_set_aside > before {
            println!(
                "differential_tune2d: seed {} set aside {} cell(s)",
                seed,
                stats.cells_set_aside - before
            );
        }
    }

    // The pinned seeds are counted apart, so that the totals above describe the drawn range.
    for seed in R13_SEEDS {
        let case = guarded(seed, &|| "(not generated)".to_string(), || {
            generate_tune_2d(seed)
        });
        let mut pinned = Stats::default();
        let checked = guarded(seed, &|| dump(&case), || check_case(&case, &mut pinned));
        if let Err(f) = checked {
            panic!(
                "property {} failed for pinned seed {}\n{}\ngraph: {}",
                f.property,
                seed,
                f.detail,
                dump(&case)
            );
        }
        assert!(
            pinned.cells_set_aside > 0,
            "seed {} no longer reproduces finding R13: no cell was counted from a witness on a locus",
            seed
        );
        println!(
            "differential_tune2d: pinned seed {} reproduces R13 in {} of {} cells",
            seed, pinned.cells_set_aside, pinned.cells
        );
    }

    println!(
        "differential_tune2d: {} cases from seed {}: {} checked, {} over the cell budget, {} refused on overflow; {} cells, {} set aside for a witness on a locus, {} unchecked, {} undecided, {} optima set aside; {} points checked, {} on a locus, {} skipped, {} area sums skipped, {} record evaluations",
        cases,
        first,
        stats.cases_checked,
        stats.over_budget,
        stats.overflow_cases,
        stats.cells,
        stats.cells_set_aside,
        stats.cells_unchecked,
        stats.cells_undecided,
        stats.optima_set_aside,
        stats.points_checked,
        stats.points_on_locus,
        stats.skipped_points,
        stats.area_sums_skipped,
        stats.record_evaluations
    );

    // A run that checks nothing must not pass.
    let runs = cases as usize;
    let refused = stats.over_budget + stats.overflow_cases;
    assert_eq!(
        stats.cases_checked + refused,
        runs,
        "every case is checked or counted as refused"
    );
    assert!(
        stats.cells >= stats.cases_checked
            && stats.points_checked + stats.cells_unchecked >= stats.cells,
        "too little was checked: {} cells and {} points over {} cases",
        stats.cells,
        stats.points_checked,
        stats.cases_checked
    );
    // The ratios below are asserted only for runs large enough for a ratio to mean something. A
    // single case can legitimately hold a corpus with no labeled record.
    if runs >= 200 {
        assert!(
            stats.record_evaluations >= stats.points_checked,
            "{} record evaluations over {} points",
            stats.record_evaluations,
            stats.points_checked
        );
        assert!(
            20 * stats.cells_undecided <= stats.cells,
            "{} of {} cells could not be decided",
            stats.cells_undecided,
            stats.cells
        );
        assert!(
            20 * refused <= runs,
            "{} of {} cases were refused",
            refused,
            runs
        );
        assert!(
            20 * stats.cells_unchecked <= stats.cells,
            "{} of {} cells had no point in general position",
            stats.cells_unchecked,
            stats.cells
        );
        assert!(
            20 * stats.cells_set_aside <= stats.cells,
            "{} of {} cells were set aside",
            stats.cells_set_aside,
            stats.cells
        );
        assert!(
            stats.cells >= 3 * stats.cases_checked,
            "boundaries rarely cut the box: {} cells over {} cases",
            stats.cells,
            stats.cases_checked
        );
        assert!(
            20 * stats.area_sums_skipped <= stats.cases_checked,
            "{} of {} area sums were skipped",
            stats.area_sums_skipped,
            stats.cases_checked
        );
    }
}
