//! Properties P1 to P6 of `docs/design/m6-randomized-differential-harness.md` over one swept
//! parameter.
//!
//! Each generated point is answered three ways: by the regime that holds it, by `eval_point`, and
//! by the reference interpreter in `support/reference.rs`. The three must agree exactly.
//!
//! `GRAPHULA_CHECK_SEED` sets the first seed and `GRAPHULA_CHECK_CASES` the number of cases. A
//! failing case names its seed; `GRAPHULA_CHECK_SEED=<seed> GRAPHULA_CHECK_CASES=1` reproduces it.
//!
//! `GRAPHULA_CHECK_MUTANT`, when set, makes the main test compare against the deliberately wrong
//! reference. `hack/acceptance/m6.sh` uses it to show that a failure is reproduced from the seed
//! it printed. It is not meant for anything else: with it set, the main test is expected to fail.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use graphula_core::{
    discretize_1d, eval_point, Atlas, BoundaryKind, CellFormula, CoreError, Regime,
};
use graphula_ir::{Outcome, Rational};

use support::common::{dump_graph, env_u64, fail, guarded, to_scalar, Failure};
use support::generator::{generate_1d, Case};
use support::reference::{RefError, Reference};

/// "graphula" in ASCII. Any fixed value would do; the gate needs one that never changes.
const DEFAULT_FIRST_SEED: u64 = 0x6772_6170_6875_6C61;
const DEFAULT_CASES: u64 = 2000;

/// Seeds that once exposed a defect. They run on every invocation, whatever the environment says.
/// This one also lies inside the default range, so a default run checks it twice and the totals
/// it prints count it twice.
/// A seed reproduces its defect only while the generator is unchanged, so each defect also has a
/// hand-written test; the one below is pinned in `tests/condition_agreement.rs`.
///
/// - `0x6772_6170_6875_7053`: the regime engine and the point evaluator gave an `and`/`or` different
///   outcomes where an operand was not determined (finding R12, fixed in M6.0). Since M6.4 both
///   follow one rule that does not depend on the order of the operands (`settle_step`).
const PINNED_SEEDS: [u64; 1] = [0x6772_6170_6875_7053];

#[derive(Default)]
struct Stats {
    points: usize,
    comparisons: usize,
    /// Points the reference could not answer because exact arithmetic left `i128`.
    skipped_points: usize,
    /// Cases the engine refused with an arithmetic overflow, which is its documented fail-closed path.
    overflow_cases: usize,
    non_affine_cases: usize,
}

fn two() -> Rational {
    Rational::from_int(2)
}

/// Breakpoints, midpoints, points just inside each end of every regime, and a spread across the window.
fn points_for(atlas: &Atlas, lo: Rational, hi: Rational) -> BTreeSet<Rational> {
    let mut pts = BTreeSet::new();
    pts.insert(lo);
    pts.insert(hi);
    let sixteenth = Rational::new(1, 16).unwrap();
    for reg in &atlas.regimes {
        let (a, b) = (reg.interval.lo, reg.interval.hi);
        pts.insert(a);
        pts.insert(b);
        let width = b.checked_sub(a).unwrap();
        pts.insert(a.checked_add(b).unwrap().checked_div(two()).unwrap());
        let step = width.checked_mul(sixteenth).unwrap();
        pts.insert(a.checked_add(step).unwrap());
        pts.insert(b.checked_sub(step).unwrap());
    }
    let span = hi.checked_sub(lo).unwrap();
    for k in 1..24 {
        let frac = Rational::new(k, 24).unwrap();
        pts.insert(lo.checked_add(span.checked_mul(frac).unwrap()).unwrap());
    }
    pts
}

/// P1 and P2 as structure: the regimes tile `[lo, hi]` in order, and at every shared endpoint
/// exactly one side is closed.
fn check_tiling(atlas: &Atlas, lo: Rational, hi: Rational) -> Result<(), Failure> {
    let regs = &atlas.regimes;
    if regs.is_empty() {
        return fail("P1", "the atlas has no regimes".to_string());
    }
    let first = &regs[0].interval;
    let last = &regs[regs.len() - 1].interval;
    if first.lo != lo || !first.lo_inc {
        return fail(
            "P1",
            format!(
                "first regime {} does not start at [{}",
                first.to_notation(),
                lo
            ),
        );
    }
    if last.hi != hi || !last.hi_inc {
        return fail(
            "P1",
            format!("last regime {} does not end at {}]", last.to_notation(), hi),
        );
    }
    for pair in regs.windows(2) {
        let (l, r) = (&pair[0].interval, &pair[1].interval);
        if l.hi != r.lo {
            return fail(
                "P1",
                format!(
                    "gap or overlap between {} and {}",
                    l.to_notation(),
                    r.to_notation()
                ),
            );
        }
        if l.hi_inc == r.lo_inc {
            return fail(
                "P2",
                format!(
                    "{} and {} both {} their shared endpoint",
                    l.to_notation(),
                    r.to_notation(),
                    if l.hi_inc { "include" } else { "exclude" }
                ),
            );
        }
    }
    Ok(())
}

/// P4: every boundary reports exactly the jumps its two regimes' closed forms have at that point,
/// and the kind those jumps imply.
fn check_boundaries(atlas: &Atlas, outputs: &[String]) -> Result<(), Failure> {
    if atlas.boundaries.len() + 1 != atlas.regimes.len() {
        return fail(
            "P4",
            format!(
                "{} regimes but {} boundaries",
                atlas.regimes.len(),
                atlas.boundaries.len()
            ),
        );
    }
    for b in &atlas.boundaries {
        let (left, right) = (
            &atlas.regimes[b.left_regime],
            &atlas.regimes[b.right_regime],
        );
        if b.at != left.interval.hi || b.at != right.interval.lo {
            return fail(
                "P4",
                format!("boundary at {} is not where its regimes meet", b.at),
            );
        }
        let mut status = false;
        let mut cliff = false;
        let mut flip = false;
        let mut kink = false;
        for oid in outputs {
            let (lf, rf) = (&left.outputs[oid].formula, &right.outputs[oid].formula);
            if lf.status_tag() != rf.status_tag() {
                status = true;
            }
            match (lf, rf) {
                (
                    Outcome::Determined(CellFormula::Num(l)),
                    Outcome::Determined(CellFormula::Num(r)),
                ) => {
                    let jump = r
                        .eval(b.at)
                        .unwrap()
                        .checked_sub(l.eval(b.at).unwrap())
                        .unwrap();
                    let reported = b.value_jumps.get(oid).copied().unwrap_or(Rational::ZERO);
                    if jump != reported {
                        return fail(
                            "P4",
                            format!(
                                "{} at {}: value jump {} reported as {}",
                                oid, b.at, jump, reported
                            ),
                        );
                    }
                    let slope = r.slope.checked_sub(l.slope).unwrap();
                    let reported = b.slope_jumps.get(oid).copied().unwrap_or(Rational::ZERO);
                    if slope != reported {
                        return fail(
                            "P4",
                            format!(
                                "{} at {}: slope jump {} reported as {}",
                                oid, b.at, slope, reported
                            ),
                        );
                    }
                    cliff |= !jump.is_zero();
                    kink |= !slope.is_zero();
                }
                (Outcome::Determined(l), Outcome::Determined(r)) => flip |= l != r,
                _ => {}
            }
        }
        let expected = if status {
            BoundaryKind::StatusChange
        } else if cliff {
            BoundaryKind::Cliff
        } else if flip {
            BoundaryKind::LabelFlip
        } else if kink {
            BoundaryKind::Kink
        } else {
            BoundaryKind::RuleChange
        };
        if b.kind != expected {
            return fail(
                "P4",
                format!(
                    "boundary at {} reported as {} but its regimes imply {}",
                    b.at,
                    b.kind.as_str(),
                    expected.as_str()
                ),
            );
        }
    }
    Ok(())
}

fn same_regime_content(a: &Regime, b: &Regime) -> bool {
    a.active_branches == b.active_branches
        && a.citations == b.citations
        && a.outputs.len() == b.outputs.len()
        && a.outputs
            .iter()
            .all(|(k, v)| b.outputs.get(k).map(|w| w.formula == v.formula) == Some(true))
}

/// Which side of a split holds the split position itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Side {
    /// The regime on the left is closed at the position.
    Left,
    /// The regime on the right is closed at the position.
    Right,
    /// The position is a regime of its own.
    Point,
}

/// Every position where an atlas splits, with the side that holds it.
fn splits(atlas: &Atlas) -> BTreeMap<Rational, Side> {
    let mut out = BTreeMap::new();
    for pair in atlas.regimes.windows(2) {
        let (l, r) = (&pair[0].interval, &pair[1].interval);
        let side = if l.is_point() || r.is_point() {
            Side::Point
        } else if l.hi_inc {
            Side::Left
        } else {
            Side::Right
        };
        out.insert(l.hi, side);
    }
    out
}

/// P5: no split without a reason.
///
/// A regime records the union of its outputs' active branches, so two neighbouring regimes of a
/// joint atlas can look alike while one output's own provenance differs between them. The property
/// is therefore stated per output and then lifted.
///
/// Per output: in the atlas of a single output, neighbouring regimes differ in closed form,
/// branches or citations.
///
/// Lifted: the joint atlas splits exactly where some single-output atlas does. A position is a
/// regime of its own in the joint atlas exactly when it is one for some output, or when two
/// outputs put it on different sides. Otherwise it sits on the side its outputs agree on.
fn check_no_needless_splits(case: &Case, joint: &Atlas) -> Result<(), Failure> {
    let mut expected: BTreeMap<Rational, Side> = BTreeMap::new();
    for oid in &case.outputs {
        let single = match discretize_1d(
            &case.graph,
            &case.axis,
            case.lo,
            case.hi,
            &case.state,
            std::slice::from_ref(oid),
        ) {
            Ok(a) => a,
            Err(e) => {
                return fail(
                    "engine",
                    format!("discretize_1d failed for the single output {}: {}", oid, e),
                )
            }
        };
        for pair in single.regimes.windows(2) {
            if same_regime_content(&pair[0], &pair[1]) {
                return fail(
                    "P5",
                    format!(
                        "output {} alone: {} and {} carry identical closed forms, branches and citations",
                        oid,
                        pair[0].interval.to_notation(),
                        pair[1].interval.to_notation()
                    ),
                );
            }
        }
        for (at, side) in splits(&single) {
            expected
                .entry(at)
                .and_modify(|seen| {
                    if *seen != side {
                        *seen = Side::Point;
                    }
                })
                .or_insert(side);
        }
    }
    let actual = splits(joint);
    if actual != expected {
        return fail(
            "P5",
            format!(
                "the joint atlas splits as {:?} but its outputs imply {:?}",
                actual, expected
            ),
        );
    }
    Ok(())
}

fn check_case(case: &Case, mutant: bool, stats: &mut Stats) -> Result<(), Failure> {
    let (graph, axis, lo, hi) = (&case.graph, case.axis.as_str(), case.lo, case.hi);

    let atlas = match discretize_1d(graph, axis, lo, hi, &case.state, &case.outputs) {
        Ok(a) => a,
        Err(CoreError::Rational(_)) => {
            stats.overflow_cases += 1;
            return Ok(());
        }
        Err(e) => {
            return fail(
                "engine",
                format!("discretize_1d failed on an affine case: {}", e),
            )
        }
    };

    // P6: the same graph with one product of two expressions that vary along the sweep must be
    // refused. It is checked only once the graph itself has discretized, so that an overflow in
    // the graph is not mistaken for a wrong refusal.
    if let Some((_, bad_graph)) = &case.non_affine {
        stats.non_affine_cases += 1;
        match discretize_1d(bad_graph, axis, lo, hi, &case.state, &case.outputs) {
            Err(CoreError::NonAffineSweep(_)) => {}
            Err(other) => {
                return fail(
                    "P6",
                    format!("non-affine graph refused with the wrong error: {}", other),
                )
            }
            Ok(_) => {
                return fail(
                    "P6",
                    "a graph with a non-affine node was discretized without error".to_string(),
                )
            }
        }
    }

    check_tiling(&atlas, lo, hi)?;
    check_boundaries(&atlas, &case.outputs)?;
    check_no_needless_splits(case, &atlas)?;

    let circumstances: BTreeMap<String, String> = atlas.circumstances.clone();
    for p in points_for(&atlas, lo, hi) {
        if p < lo || p > hi {
            continue;
        }
        stats.points += 1;

        // P1, P2: exactly one regime holds the point.
        let holders: Vec<&Regime> = atlas
            .regimes
            .iter()
            .filter(|r| r.interval.contains(p))
            .collect();
        if holders.is_empty() {
            return fail("P1", format!("no regime holds x = {}", p));
        }
        if holders.len() > 1 {
            return fail("P2", format!("{} regimes hold x = {}", holders.len(), p));
        }
        let regime = holders[0];

        let mut state = case.state.clone();
        state.params.insert(case.axis.clone(), Some(p));
        let direct = match eval_point(graph, &state, None, &case.outputs) {
            Ok(ev) => ev,
            Err(CoreError::Rational(_)) => {
                stats.skipped_points += 1;
                continue;
            }
            Err(e) => return fail("engine", format!("eval_point failed at x = {}: {}", p, e)),
        };

        let mut reference = Reference::new(graph, &circumstances, &state.params);
        if mutant {
            reference = reference.mutant();
        }

        // P3: the regime's closed form, the direct evaluator and the reference agree.
        for oid in &case.outputs {
            let via_regime = regime.outputs[oid]
                .formula
                .clone()
                .try_map(|f| f.eval_at(p))
                .map_err(|e| Failure {
                    property: "engine",
                    detail: format!("regime formula for {} failed at x = {}: {}", oid, p, e),
                })?;
            let via_point = &direct.outputs[oid];
            let via_reference = match reference.node(oid) {
                Ok(v) => v.map(to_scalar),
                Err(RefError::Arithmetic) => {
                    stats.skipped_points += 1;
                    continue;
                }
                Err(RefError::Malformed(m)) => {
                    return fail(
                        "harness",
                        format!("reference could not evaluate {}: {}", oid, m),
                    )
                }
            };
            stats.comparisons += 1;
            if &via_regime != via_point || via_point != &via_reference {
                return fail(
                    "P3",
                    format!(
                        "node {} at x = {} in regime {}\n  regime:    {:?}\n  eval_point: {:?}\n  reference: {:?}",
                        oid,
                        p,
                        regime.interval.to_notation(),
                        via_regime,
                        via_point,
                        via_reference
                    ),
                );
            }
        }
    }
    Ok(())
}

fn dump(case: &Case) -> String {
    dump_graph("1d", case.seed, &case.json)
}

#[test]
fn regimes_agree_with_direct_and_reference_evaluation_on_generated_graphs() {
    let first = env_u64("GRAPHULA_CHECK_SEED", DEFAULT_FIRST_SEED);
    let cases = env_u64("GRAPHULA_CHECK_CASES", DEFAULT_CASES);
    let mutant = std::env::var("GRAPHULA_CHECK_MUTANT").is_ok();

    let mut stats = Stats::default();
    let mut ops: BTreeMap<&'static str, usize> = BTreeMap::new();
    for i in 0..cases {
        let seed = first.wrapping_add(i);
        let case = guarded(seed, &|| "(not generated)".to_string(), || {
            generate_1d(seed)
        });
        for (op, n) in &case.ops {
            *ops.entry(op).or_insert(0) += n;
        }
        let checked = guarded(seed, &|| dump(&case), || {
            check_case(&case, mutant, &mut stats)
        });
        if let Err(f) = checked {
            panic!(
                "property {} failed for seed {}\n{}\nwindow: {} in [{}, {}]\nstate: {:?}\ngraph: {}\nreproduce: GRAPHULA_CHECK_SEED={} GRAPHULA_CHECK_CASES=1 cargo test -p graphula-core --test differential_1d",
                f.property,
                seed,
                f.detail,
                case.axis,
                case.lo,
                case.hi,
                case.state,
                dump(&case),
                seed
            );
        }
    }

    for seed in PINNED_SEEDS {
        let case = guarded(seed, &|| "(not generated)".to_string(), || {
            generate_1d(seed)
        });
        let checked = guarded(seed, &|| dump(&case), || {
            check_case(&case, false, &mut stats)
        });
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
        "differential_1d: {} cases from seed {}, {} points, {} comparisons, {} points skipped on overflow, {} cases refused on overflow, {} non-affine cases",
        cases, first, stats.points, stats.comparisons, stats.skipped_points, stats.overflow_cases, stats.non_affine_cases
    );
    for (op, n) in &ops {
        println!("differential_1d: operator {:<18} {}", op, n);
    }

    // A run that checks nothing must not pass. These floors hold for any seed with wide margins;
    // the ratios are asserted only for runs large enough for a ratio to mean something.
    let runs = cases as usize + PINNED_SEEDS.len();
    let checked = runs - stats.overflow_cases;
    assert!(
        stats.points >= 10 * checked,
        "too little was checked: {} points over {} cases",
        stats.points,
        checked
    );
    if runs >= 200 {
        assert!(
            stats.comparisons >= stats.points,
            "{} comparisons over {} points",
            stats.comparisons,
            stats.points
        );
        assert!(
            20 * stats.overflow_cases <= runs,
            "{} of {} cases were refused on overflow",
            stats.overflow_cases,
            runs
        );
        assert!(
            20 * stats.skipped_points <= stats.points,
            "{} of {} points were skipped on overflow",
            stats.skipped_points,
            stats.points
        );
        assert!(
            stats.non_affine_cases > 0,
            "no case carried a non-affine node"
        );
        assert_eq!(
            ops.len(),
            31,
            "the generator must draw all 21 expression operators and all 10 condition predicates; drew {:?}",
            ops.keys().collect::<Vec<_>>()
        );
    }
}

/// A harness that cannot fail proves nothing. With one comparison flipped in the reference
/// (`<` read as `<=`), the same seeds must produce a disagreement on P3, at a point where the two
/// sides of a comparison are equal.
#[test]
fn a_wrong_reference_is_caught() {
    let mut stats = Stats::default();
    for i in 0..DEFAULT_CASES {
        let seed = DEFAULT_FIRST_SEED.wrapping_add(i);
        let case = guarded(seed, &|| "(not generated)".to_string(), || {
            generate_1d(seed)
        });
        match guarded(seed, &|| dump(&case), || {
            check_case(&case, true, &mut stats)
        }) {
            Ok(()) => {}
            Err(f) => {
                assert_eq!(
                    f.property, "P3",
                    "the mutant was caught by the wrong property for seed {}: {}",
                    seed, f.detail
                );
                println!(
                    "differential_1d: mutant reference caught at case {} (seed {})",
                    i + 1,
                    seed
                );
                return;
            }
        }
    }
    panic!(
        "a reference that reads '<' as '<=' passed {} cases; the harness cannot see boundary errors",
        DEFAULT_CASES
    );
}
