//! Properties P10 and P11 of `docs/design/m6-randomized-differential-harness.md`: exact tuning of
//! one parameter against a generated labeled corpus.
//!
//! For every interval `tune_1d` reports, the confusion counts are recomputed by brute force:
//! every labeled record is evaluated at the interval's witness, and at each closed end, by
//! `eval_point` and by the reference interpreter, which must agree with each other. The reported
//! optimum must be one of the reported intervals, and no reported interval and no drawn point of
//! the window may be feasible and strictly better than it.
//!
//! `GRAPHULA_CHECK_SEED` and `GRAPHULA_CHECK_CASES` work as in `differential_1d.rs`.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use graphula_core::{eval_point, tune_1d, CoreError};
use graphula_ir::Rational;

use support::common::{dump_graph, env_u64, fail, guarded, to_scalar, Failure};
use support::confusion::{class_of, metrics, same_metrics, strictly_better, Tuple};
use support::generator::{generate_tune_1d, TuneCase};
use support::reference::{RefError, Reference};

/// A first seed of its own. The seed ranges of the tests overlap all the same; their cases differ
/// because each test has its own generator.
const DEFAULT_FIRST_SEED: u64 = 0x6772_6170_6875_6C61 ^ 0x7E;
const DEFAULT_CASES: u64 = 300;

/// Seeds that once exposed a defect. They run on every invocation. A seed reproduces its defect
/// only while the generator is unchanged; the hand-written test for this one is in
/// `tests/condition_agreement.rs`. This seed also lies inside the default range, so a default run
/// checks it twice and the totals it prints count it twice.
///
/// - `0x6772_6170_6875_6C26`: finding R12. Observed on 2026-12-01 with `pwa.rs` and `poly2d.rs`
///   restored from the parent of the fix: `tune_1d` reported three records as unresolved in an
///   interval where direct evaluation determines all of them.
const PINNED_SEEDS: [u64; 1] = [0x6772_6170_6875_6C26];

#[derive(Default)]
struct Stats {
    cases_checked: usize,
    overflow_cases: usize,
    intervals: usize,
    tuples: usize,
    /// Interval points at which a tuple could not be recomputed within `i128`.
    tuples_skipped: usize,
    /// Drawn points of the optimum check at which a tuple could not be recomputed.
    optimum_points_skipped: usize,
    record_evaluations: usize,
    optimum_comparisons: usize,
    infeasible_cases: usize,
}

/// The confusion tuple at `x`, by evaluating every labeled record with `eval_point` and with the
/// reference interpreter. `None` when exact arithmetic left `i128` for some record.
fn brute_force(case: &TuneCase, x: Rational, stats: &mut Stats) -> Result<Option<Tuple>, Failure> {
    let outputs = vec![case.output.clone()];
    let mut t = Tuple::default();
    for rec in &case.records {
        let Some(expected) = rec.expected.get(&case.output) else {
            continue;
        };
        let mut state = rec.state.clone();
        state.params.insert("x".to_string(), Some(x));

        let direct = match eval_point(&case.graph, &state, None, &outputs) {
            Ok(ev) => ev.outputs[&case.output].clone(),
            Err(CoreError::Rational(_)) => return Ok(None),
            Err(e) => {
                return fail(
                    "engine",
                    format!(
                        "eval_point failed for record {} at x = {}: {}",
                        rec.id, x, e
                    ),
                )
            }
        };
        let mut reference = Reference::new(&case.graph, &state.circumstances, &state.params);
        let via_reference = match reference.node(&case.output) {
            Ok(v) => v.map(to_scalar),
            Err(RefError::Arithmetic) => return Ok(None),
            Err(RefError::Malformed(m)) => {
                return fail("harness", format!("reference could not evaluate: {}", m))
            }
        };
        stats.record_evaluations += 1;
        if direct != via_reference {
            return fail(
                "P3",
                format!(
                    "record {} at x = {}\n  eval_point: {:?}\n  reference: {:?}",
                    rec.id, x, direct, via_reference
                ),
            );
        }
        t.count(
            expected.is_positive(&case.positive),
            class_of(&direct, &case.positive)?,
        );
    }
    Ok(Some(t))
}

fn check_case(case: &TuneCase, stats: &mut Stats) -> Result<(), Failure> {
    let report = match tune_1d(
        &case.graph,
        "x",
        case.lo,
        case.hi,
        &case.records,
        &case.output,
        &case.positive,
        case.objective,
        case.fp_cost,
        case.fn_cost,
        &case.constraints,
    ) {
        Ok(r) => r,
        Err(CoreError::Rational(_)) => {
            stats.overflow_cases += 1;
            return Ok(());
        }
        Err(e) => return fail("engine", format!("tune_1d failed: {}", e)),
    };
    stats.cases_checked += 1;
    stats.intervals += report.intervals.len();

    let labeled = case
        .records
        .iter()
        .filter(|r| r.expected.contains_key(&case.output))
        .count();
    if report.evaluated_records != labeled
        || report.skipped_unlabeled != case.records.len() - labeled
        || report.total_records != case.records.len()
    {
        return fail(
            "P10",
            format!(
                "record accounting: reported {} evaluated, {} skipped of {}; the corpus has {} labeled of {}",
                report.evaluated_records,
                report.skipped_unlabeled,
                report.total_records,
                labeled,
                case.records.len()
            ),
        );
    }

    // The intervals tile the window, with exactly one closed side at every shared endpoint.
    let ivs = &report.intervals;
    if ivs.is_empty() {
        return fail("P10", "the report has no intervals".to_string());
    }
    let (first, last) = (&ivs[0].interval, &ivs[ivs.len() - 1].interval);
    if first.lo != case.lo || !first.lo_inc || last.hi != case.hi || !last.hi_inc {
        return fail(
            "P10",
            format!(
                "intervals run from {} to {}, not over [{}, {}]",
                first.to_notation(),
                last.to_notation(),
                case.lo,
                case.hi
            ),
        );
    }
    for pair in ivs.windows(2) {
        let (l, r) = (&pair[0].interval, &pair[1].interval);
        if l.hi != r.lo || l.hi_inc == r.lo_inc {
            return fail(
                "P10",
                format!(
                    "{} and {} do not meet cleanly",
                    l.to_notation(),
                    r.to_notation()
                ),
            );
        }
    }

    let metrics_of = |t: Tuple| metrics(t, case.fp_cost, case.fn_cost, &case.constraints);

    // P10: counts at the witness and at every closed end, and the metrics derived from them.
    let mut drawn: BTreeSet<Rational> = BTreeSet::new();
    for iv in ivs {
        let reported = Tuple::of_interval(iv);
        if !same_metrics(
            &metrics_of(reported),
            iv.precision,
            iv.recall,
            iv.fpr,
            iv.accuracy,
            iv.f1,
            iv.weighted_cost,
            iv.feasible,
        ) {
            return fail(
                "P10",
                format!(
                    "interval {}: a reported metric or its feasibility does not follow from its counts",
                    iv.interval.to_notation()
                ),
            );
        }
        let mut at = vec![iv.witness];
        if iv.interval.lo_inc {
            at.push(iv.interval.lo);
        }
        if iv.interval.hi_inc {
            at.push(iv.interval.hi);
        }
        for x in at {
            if !iv.interval.contains(x) {
                return fail(
                    "P10",
                    format!(
                        "point {} is outside its interval {}",
                        x,
                        iv.interval.to_notation()
                    ),
                );
            }
            drawn.insert(x);
            let Some(expected) = brute_force(case, x, stats)? else {
                stats.tuples_skipped += 1;
                continue;
            };
            stats.tuples += 1;
            if expected != reported {
                return fail(
                    "P10",
                    format!(
                        "interval {} at x = {}\n  reported: {:?}\n  brute force: {:?}",
                        iv.interval.to_notation(),
                        x,
                        reported,
                        expected
                    ),
                );
            }
        }
    }

    // P11. The reported optimum is one of the reported intervals and is feasible; no reported
    // interval, and no drawn point of the window, is feasible and strictly better.
    let best = match &report.best {
        Some(b) => {
            if !ivs.contains(b) {
                return fail(
                    "P11",
                    format!(
                        "the reported optimum {} is not one of the reported intervals",
                        b.interval.to_notation()
                    ),
                );
            }
            if !b.feasible {
                return fail("P11", "the reported optimum is not feasible".to_string());
            }
            Some(metrics_of(Tuple::of_interval(b)))
        }
        None => {
            stats.infeasible_cases += 1;
            None
        }
    };
    for iv in ivs {
        if !iv.feasible {
            continue;
        }
        let m = metrics_of(Tuple::of_interval(iv));
        let beaten = match &best {
            None => true,
            Some(bm) => strictly_better(&m, bm, case.objective),
        };
        if beaten {
            return fail(
                "P11",
                format!(
                    "the reported interval {} is feasible and better than the reported optimum {:?}",
                    iv.interval.to_notation(),
                    report.best.as_ref().map(|b| b.interval.to_notation())
                ),
            );
        }
    }
    let span = case.hi.checked_sub(case.lo).unwrap();
    for k in 0..=32 {
        let frac = Rational::new(k, 32).unwrap();
        drawn.insert(
            case.lo
                .checked_add(span.checked_mul(frac).unwrap())
                .unwrap(),
        );
    }
    for x in drawn {
        let Some(t) = brute_force(case, x, stats)? else {
            stats.optimum_points_skipped += 1;
            continue;
        };
        let m = metrics_of(t);
        if !m.feasible {
            continue;
        }
        stats.optimum_comparisons += 1;
        let beaten = match &best {
            None => true,
            Some(bm) => strictly_better(&m, bm, case.objective),
        };
        if beaten {
            return fail(
                "P11",
                format!(
                    "x = {} is feasible and better than the reported optimum {:?}: {:?}",
                    x,
                    report.best.as_ref().map(|b| b.interval.to_notation()),
                    t
                ),
            );
        }
    }
    Ok(())
}

fn dump(case: &TuneCase) -> String {
    dump_graph("tune", case.seed, &case.json)
}

#[test]
fn tuned_intervals_agree_with_brute_force_on_generated_corpora() {
    let first = env_u64("GRAPHULA_CHECK_SEED", DEFAULT_FIRST_SEED);
    let cases = env_u64("GRAPHULA_CHECK_CASES", DEFAULT_CASES);

    let mut stats = Stats::default();
    let mut ops: BTreeMap<&'static str, usize> = BTreeMap::new();
    for i in 0..cases {
        let seed = first.wrapping_add(i);
        let case = guarded(seed, &|| "(not generated)".to_string(), || {
            generate_tune_1d(seed)
        });
        for (op, n) in &case.ops {
            *ops.entry(op).or_insert(0) += n;
        }
        let checked = guarded(seed, &|| dump(&case), || check_case(&case, &mut stats));
        if let Err(f) = checked {
            panic!(
                "property {} failed for seed {}\n{}\nwindow: x in [{}, {}], positive label {}, objective {:?}, constraints {:?}, {} records\ngraph: {}\nreproduce: GRAPHULA_CHECK_SEED={} GRAPHULA_CHECK_CASES=1 cargo test -p graphula-core --test differential_tune",
                f.property,
                seed,
                f.detail,
                case.lo,
                case.hi,
                case.positive,
                case.objective,
                case.constraints,
                case.records.len(),
                dump(&case),
                seed
            );
        }
    }
    for seed in PINNED_SEEDS {
        let case = guarded(seed, &|| "(not generated)".to_string(), || {
            generate_tune_1d(seed)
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
        "differential_tune: {} cases from seed {}: {} checked, {} refused on overflow, {} with no feasible interval; {} intervals, {} tuples recomputed, {} skipped, {} record evaluations, {} optimum comparisons, {} optimum points skipped",
        cases,
        first,
        stats.cases_checked,
        stats.overflow_cases,
        stats.infeasible_cases,
        stats.intervals,
        stats.tuples,
        stats.tuples_skipped,
        stats.record_evaluations,
        stats.optimum_comparisons,
        stats.optimum_points_skipped
    );
    for (op, n) in &ops {
        println!("differential_tune: operator {:<18} {}", op, n);
    }

    // A run that checks nothing must not pass.
    let runs = cases as usize + PINNED_SEEDS.len();
    assert_eq!(
        stats.cases_checked + stats.overflow_cases,
        runs,
        "every case is checked or counted as refused"
    );
    assert!(
        stats.intervals >= stats.cases_checked
            && stats.tuples + stats.tuples_skipped >= stats.intervals,
        "too little was checked: {} intervals and {} tuples over {} cases",
        stats.intervals,
        stats.tuples,
        stats.cases_checked
    );
    // The ratios below are asserted only for runs large enough for a ratio to mean something. A
    // single case can legitimately hold a corpus with no labeled record.
    if runs >= 200 {
        assert!(
            stats.record_evaluations >= stats.tuples,
            "{} record evaluations over {} tuples",
            stats.record_evaluations,
            stats.tuples
        );
        assert!(
            20 * stats.optimum_points_skipped
                <= stats.optimum_comparisons + stats.optimum_points_skipped,
            "{} optimum points were skipped against {} compared",
            stats.optimum_points_skipped,
            stats.optimum_comparisons
        );
        assert!(
            20 * stats.overflow_cases <= runs,
            "{} of {} cases were refused on overflow",
            stats.overflow_cases,
            runs
        );
        assert!(
            20 * stats.tuples_skipped <= stats.tuples,
            "{} tuples were skipped against {} recomputed",
            stats.tuples_skipped,
            stats.tuples
        );
        assert!(
            2 * stats.intervals >= 3 * stats.cases_checked,
            "verdicts rarely change along the sweep: {} intervals over {} cases",
            stats.intervals,
            stats.cases_checked
        );
        assert!(
            2 * stats.infeasible_cases <= stats.cases_checked,
            "{} of {} cases have no feasible interval",
            stats.infeasible_cases,
            stats.cases_checked
        );
    }
}

#[allow(unexpected_cfgs)]
#[cfg(feature = "line-search")]
mod line_search {
    use super::*;
    use graphula_core::{line_point_at, tune_line};
    use support::generator::{generate_tune_line, TuneLineCase};

    const DEFAULT_LINE_FIRST_SEED: u64 = 0x6772_6170_6875_6C61 ^ 0x91;
    const DEFAULT_LINE_CASES: u64 = 200;

    fn brute_force_line(
        case: &TuneLineCase,
        t: Rational,
        stats: &mut Stats,
    ) -> Result<Option<Tuple>, Failure> {
        let point = match line_point_at(&case.origin, &case.direction, t) {
            Ok(p) => p,
            Err(CoreError::Rational(_)) => return Ok(None),
            Err(e) => return fail("engine", format!("line_point_at failed at t={}: {}", t, e)),
        };
        let outputs = vec![case.output.clone()];
        let mut tuple = Tuple::default();
        for rec in &case.records {
            let Some(expected) = rec.expected.get(&case.output) else {
                continue;
            };
            let mut state = rec.state.clone();
            for (k, &v) in &point {
                state.params.insert(k.clone(), Some(v));
            }

            let direct = match eval_point(&case.graph, &state, None, &outputs) {
                Ok(ev) => ev.outputs[&case.output].clone(),
                Err(CoreError::Rational(_)) => return Ok(None),
                Err(e) => {
                    return fail(
                        "engine",
                        format!(
                            "eval_point failed for record {} at t = {}: {}",
                            rec.id, t, e
                        ),
                    )
                }
            };
            let mut reference = Reference::new(&case.graph, &state.circumstances, &state.params);
            let via_reference = match reference.node(&case.output) {
                Ok(v) => v.map(to_scalar),
                Err(RefError::Arithmetic) => return Ok(None),
                Err(RefError::Malformed(m)) => {
                    return fail("harness", format!("reference could not evaluate: {}", m))
                }
            };
            stats.record_evaluations += 1;
            if direct != via_reference {
                return fail(
                    "P3",
                    format!(
                        "record {} at t = {}\n  eval_point: {:?}\n  reference: {:?}",
                        rec.id, t, direct, via_reference
                    ),
                );
            }
            tuple.count(
                expected.is_positive(&case.positive),
                class_of(&direct, &case.positive)?,
            );
        }
        Ok(Some(tuple))
    }

    fn check_line_case(
        case: &TuneLineCase,
        stats: &mut Stats,
        non_affine_refused: &mut usize,
    ) -> Result<(), Failure> {
        let line_report = match tune_line(
            &case.graph,
            &case.origin,
            &case.direction,
            case.t_lo,
            case.t_hi,
            &case.records,
            &case.output,
            &case.positive,
            case.objective,
            case.fp_cost,
            case.fn_cost,
            &case.constraints,
        ) {
            Ok(r) => r,
            Err(CoreError::Rational(_)) => {
                stats.overflow_cases += 1;
                return Ok(());
            }
            Err(e) => return fail("engine", format!("tune_line failed: {}", e)),
        };

        if let Some((_, bad_graph)) = &case.non_affine {
            // Only assert refusal when at least one labeled record triggers discretization.
            let has_labeled = case
                .records
                .iter()
                .any(|r| r.expected.contains_key(&case.output));
            if has_labeled {
                match tune_line(
                    bad_graph,
                    &case.origin,
                    &case.direction,
                    case.t_lo,
                    case.t_hi,
                    &case.records,
                    &case.output,
                    &case.positive,
                    case.objective,
                    case.fp_cost,
                    case.fn_cost,
                    &case.constraints,
                ) {
                    Err(CoreError::NonAffineSweep(_)) => *non_affine_refused += 1,
                    Err(CoreError::Rational(_)) => {}
                    other => {
                        return fail(
                            "M9.1",
                            format!(
                                "expected NonAffineSweep on bilinear x0*x1 line sweep, got {:?}",
                                other.map(|_| "Ok")
                            ),
                        )
                    }
                }
            }
        }

        let report = &line_report.report;
        stats.cases_checked += 1;
        stats.intervals += report.intervals.len();

        let ivs = &report.intervals;
        if ivs.is_empty() {
            return fail("P10", "line report has no intervals".to_string());
        }
        let (first, last) = (&ivs[0].interval, &ivs[ivs.len() - 1].interval);
        if first.lo != case.t_lo || !first.lo_inc || last.hi != case.t_hi || !last.hi_inc {
            return fail(
                "P10",
                format!(
                    "line intervals run from {} to {}, not [{}, {}]",
                    first.to_notation(),
                    last.to_notation(),
                    case.t_lo,
                    case.t_hi
                ),
            );
        }
        for pair in ivs.windows(2) {
            let (l, r) = (&pair[0].interval, &pair[1].interval);
            if l.hi != r.lo || l.hi_inc == r.lo_inc {
                return fail(
                    "P10",
                    format!(
                        "{} and {} do not meet cleanly",
                        l.to_notation(),
                        r.to_notation()
                    ),
                );
            }
        }

        let metrics_of = |t: Tuple| metrics(t, case.fp_cost, case.fn_cost, &case.constraints);
        let mut drawn: BTreeSet<Rational> = BTreeSet::new();
        for iv in ivs {
            let reported = Tuple::of_interval(iv);
            if !same_metrics(
                &metrics_of(reported),
                iv.precision,
                iv.recall,
                iv.fpr,
                iv.accuracy,
                iv.f1,
                iv.weighted_cost,
                iv.feasible,
            ) {
                return fail(
                    "P10",
                    format!(
                        "line interval {}: reported metric or feasibility disagrees with counts",
                        iv.interval.to_notation()
                    ),
                );
            }
            let mut at = vec![iv.witness];
            if iv.interval.lo_inc {
                at.push(iv.interval.lo);
            }
            if iv.interval.hi_inc {
                at.push(iv.interval.hi);
            }
            for t in at {
                if !iv.interval.contains(t) {
                    return fail(
                        "P10",
                        format!("t = {} outside interval {}", t, iv.interval.to_notation()),
                    );
                }
                drawn.insert(t);
                let Some(expected) = brute_force_line(case, t, stats)? else {
                    stats.tuples_skipped += 1;
                    continue;
                };
                stats.tuples += 1;
                if expected != reported {
                    return fail(
                        "P10",
                        format!(
                            "line interval {} at t = {}\n  reported: {:?}\n  brute force: {:?}",
                            iv.interval.to_notation(),
                            t,
                            reported,
                            expected
                        ),
                    );
                }
            }
        }

        let best = match (&report.best, &line_report.best_point) {
            (Some(b), Some(pt)) => {
                if !ivs.contains(b) || !b.feasible {
                    return fail(
                        "P11",
                        "reported line optimum is missing or infeasible".to_string(),
                    );
                }
                let expected_pt =
                    line_point_at(&line_report.origin, &line_report.direction, b.witness).map_err(
                        |e| Failure {
                            property: "P11",
                            detail: format!("line_point_at failed at best witness: {}", e),
                        },
                    )?;
                if pt != &expected_pt {
                    return fail("P11", format!("best_point {:?} != {:?}", pt, expected_pt));
                }
                Some(metrics_of(Tuple::of_interval(b)))
            }
            (None, None) => {
                stats.infeasible_cases += 1;
                None
            }
            _ => return fail("P11", "best and best_point presence disagree".to_string()),
        };

        for iv in ivs {
            if !iv.feasible {
                continue;
            }
            let m = metrics_of(Tuple::of_interval(iv));
            let beaten = match &best {
                None => true,
                Some(bm) => strictly_better(&m, bm, case.objective),
            };
            if beaten {
                return fail(
                    "P11",
                    format!(
                        "line interval {} is feasible and strictly better than reported optimum",
                        iv.interval.to_notation()
                    ),
                );
            }
        }

        let span = case.t_hi.checked_sub(case.t_lo).unwrap();
        for k in 0..=32 {
            let frac = Rational::new(k, 32).unwrap();
            drawn.insert(
                case.t_lo
                    .checked_add(span.checked_mul(frac).unwrap())
                    .unwrap(),
            );
        }
        for t in drawn {
            let Some(tuple) = brute_force_line(case, t, stats)? else {
                stats.optimum_points_skipped += 1;
                continue;
            };
            let m = metrics_of(tuple);
            if !m.feasible {
                continue;
            }
            stats.optimum_comparisons += 1;
            let beaten = match &best {
                None => true,
                Some(bm) => strictly_better(&m, bm, case.objective),
            };
            if beaten {
                return fail(
                    "P11",
                    format!(
                        "t = {} is feasible and strictly better than reported optimum: {:?}",
                        t, tuple
                    ),
                );
            }
        }
        Ok(())
    }

    #[test]
    fn coordinate_direction_sweep_matches_tune_1d() {
        let first = env_u64("GRAPHULA_CHECK_SEED", DEFAULT_FIRST_SEED);
        let cases = env_u64("GRAPHULA_CHECK_CASES", 100);
        let mut checked = 0usize;

        for i in 0..cases {
            let seed = first.wrapping_add(i);
            let case = generate_tune_1d(seed);
            let Ok(rep_1d) = tune_1d(
                &case.graph,
                "x",
                case.lo,
                case.hi,
                &case.records,
                &case.output,
                &case.positive,
                case.objective,
                case.fp_cost,
                case.fn_cost,
                &case.constraints,
            ) else {
                continue;
            };

            // 1. Origin at 0, direction +1 over [lo, hi]: intervals, best, and frontier must match verbatim.
            let origin = BTreeMap::from([("x".to_string(), Rational::ZERO)]);
            let direction = BTreeMap::from([("x".to_string(), Rational::ONE)]);
            let line = tune_line(
                &case.graph,
                &origin,
                &direction,
                case.lo,
                case.hi,
                &case.records,
                &case.output,
                &case.positive,
                case.objective,
                case.fp_cost,
                case.fn_cost,
                &case.constraints,
            )
            .unwrap_or_else(|e| panic!("coordinate tune_line failed for seed {}: {}", seed, e));
            assert_eq!(line.report.intervals, rep_1d.intervals, "seed {}", seed);
            assert_eq!(line.report.best, rep_1d.best, "seed {}", seed);
            assert_eq!(
                line.report.pareto_frontier, rep_1d.pareto_frontier,
                "seed {}",
                seed
            );
            assert_eq!(
                line.best_point,
                rep_1d
                    .best
                    .as_ref()
                    .map(|b| BTreeMap::from([("x".to_string(), b.witness)])),
                "seed {}",
                seed
            );

            // 2. Shifted origin x0 = midpoint(lo, hi), direction +1 over [lo - x0, hi - x0]:
            // every interval shifts by +x0 and best_point matches rep_1d.best.witness exactly.
            let x0 = case
                .lo
                .checked_add(case.hi)
                .unwrap()
                .checked_div(Rational::from_int(2))
                .unwrap();
            let shifted_origin = BTreeMap::from([("x".to_string(), x0)]);
            let shifted_lo = case.lo.checked_sub(x0).unwrap();
            let shifted_hi = case.hi.checked_sub(x0).unwrap();
            let shifted = match tune_line(
                &case.graph,
                &shifted_origin,
                &direction,
                shifted_lo,
                shifted_hi,
                &case.records,
                &case.output,
                &case.positive,
                case.objective,
                case.fp_cost,
                case.fn_cost,
                &case.constraints,
            ) {
                Ok(r) => r,
                Err(CoreError::Rational(_)) => continue,
                Err(e) => panic!("shifted tune_line failed for seed {}: {}", seed, e),
            };
            assert_eq!(
                shifted.report.intervals.len(),
                rep_1d.intervals.len(),
                "shifted interval count mismatch for seed {}",
                seed
            );
            for (s_iv, r_iv) in shifted.report.intervals.iter().zip(rep_1d.intervals.iter()) {
                assert_eq!(s_iv.interval.lo.checked_add(x0).unwrap(), r_iv.interval.lo);
                assert_eq!(s_iv.interval.hi.checked_add(x0).unwrap(), r_iv.interval.hi);
                assert_eq!(s_iv.interval.lo_inc, r_iv.interval.lo_inc);
                assert_eq!(s_iv.interval.hi_inc, r_iv.interval.hi_inc);
                assert_eq!(s_iv.width, r_iv.width);
                assert_eq!(s_iv.margin, r_iv.margin);
                assert_eq!(s_iv.witness.checked_add(x0).unwrap(), r_iv.witness);
                assert_eq!(
                    (
                        s_iv.tp,
                        s_iv.fp,
                        s_iv.tn,
                        s_iv.fn_count,
                        s_iv.unresolved,
                        s_iv.outside_scope
                    ),
                    (
                        r_iv.tp,
                        r_iv.fp,
                        r_iv.tn,
                        r_iv.fn_count,
                        r_iv.unresolved,
                        r_iv.outside_scope
                    )
                );
                assert_eq!(s_iv.left_flip_ids, r_iv.left_flip_ids);
                assert_eq!(s_iv.right_flip_ids, r_iv.right_flip_ids);
            }
            assert_eq!(
                shifted.best_point,
                rep_1d
                    .best
                    .as_ref()
                    .map(|b| BTreeMap::from([("x".to_string(), b.witness)])),
                "shifted best_point mismatch for seed {}",
                seed
            );
            checked += 1;
        }
        if cases > 0 {
            assert!(checked > 0, "expected at least one coordinate-parity case");
        }
        println!(
            "differential_tune_line_coord: {} coordinate-direction parity cases verified (origin=0 and shifted)",
            checked
        );
    }

    #[test]
    fn directional_sweeps_agree_with_brute_force_on_generated_directions() {
        let first = env_u64("GRAPHULA_CHECK_SEED", DEFAULT_LINE_FIRST_SEED);
        let cases = env_u64("GRAPHULA_CHECK_CASES", DEFAULT_LINE_CASES);

        let mut stats = Stats::default();
        let mut non_affine_refused = 0usize;
        for i in 0..cases {
            let seed = first.wrapping_add(i);
            let case = guarded(seed, &|| "(not generated)".to_string(), || {
                generate_tune_line(seed)
            });
            let checked = guarded(seed, &|| dump_graph("tune-line", seed, &case.json), || {
                check_line_case(&case, &mut stats, &mut non_affine_refused)
            });
            if let Err(f) = checked {
                panic!(
                    "property {} failed for line seed {}\n{}\norigin={:?} dir={:?} t in [{}, {}]\ngraph: {}",
                    f.property,
                    seed,
                    f.detail,
                    case.origin,
                    case.direction,
                    case.t_lo,
                    case.t_hi,
                    dump_graph("tune-line", seed, &case.json)
                );
            }
        }
        println!(
            "differential_tune_line: {} cases from seed {}: {} checked, {} overflow, {} non-affine refused, {} intervals, {} tuples recomputed, {} record evals",
            cases,
            first,
            stats.cases_checked,
            stats.overflow_cases,
            non_affine_refused,
            stats.intervals,
            stats.tuples,
            stats.record_evaluations
        );
        assert_eq!(stats.cases_checked + stats.overflow_cases, cases as usize);
        if cases >= 50 {
            assert!(
                non_affine_refused > 0,
                "expected bilinear non-affine line sweeps to be refused"
            );
            assert!(
                2 * stats.intervals >= 3 * stats.cases_checked,
                "directional verdicts rarely changed: {} intervals over {} cases",
                stats.intervals,
                stats.cases_checked
            );
        }
    }
}
