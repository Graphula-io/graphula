//! M8 verification suite: exact max-margin witnesses, `--min-margin` infeasibility, held-out
//! parity with `calibrate`, and deterministic k-fold exact consensus intersections.

mod support;

use std::cmp::Ordering;
use std::path::PathBuf;

use graphula_core::{
    calibrate_corpus, compare_objective_1d, compare_objective_2d, evaluate_held_out_1d,
    evaluate_held_out_2d, intersect_interval_sets, intersect_polygon_sets, kfold_tune_1d,
    kfold_tune_2d, parse_labeled_jsonl, point_margin_in_region, render_tune_2d_html, tune_1d,
    tune_2d, CoreError, Interval, Point2D, Polygon, TuneConstraints, TuneObjective,
    DEFAULT_MAX_CELLS_2D, DEFAULT_MAX_TUNE_CELLS_2D,
};
use graphula_ir::{FormulaGraph, Rational, WideRational};

use support::generator::{generate_tune_2d, TUNE_2D_FIRST_SEED};

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
        .join(name)
}

/// Checks every listed region of `report`:
/// 1. `point_margin_in_region(region.witness, &region_polys, ...) == region.margin`
/// 2. `region.margin >= point_margin_in_region(cell.witness, ...)` for every M5 cell witness in the region
/// 3. `region.margin >= point_margin_in_region(grid_pt, ...)` for every point of a `grid_n x grid_n`
///    grid over the region's bounding box.
fn assert_region_margins_dominate(
    report: &graphula_core::TuneReport2D,
    grid_n: i128,
) -> (usize, usize, usize) {
    assert!(report.cells_listed);
    let mut regions_checked = 0usize;
    let mut strict_over_m5 = 0usize;
    let mut grid_points_checked = 0usize;
    for region in &report.regions {
        let polys: Vec<Polygon> = region
            .cells
            .iter()
            .map(|&idx| report.cells[idx].polygon.clone())
            .collect();
        let at_w = point_margin_in_region(
            region.witness,
            &polys,
            report.x_lo,
            report.x_hi,
            report.y_lo,
            report.y_hi,
        )
        .unwrap();
        assert_eq!(
            at_w, region.margin,
            "region #R{} witness {} has margin {} != reported {}",
            region.index, region.witness, at_w, region.margin
        );
        // Must beat or tie every M5 cell witness inside this region.
        let mut best_m5 = WideRational::zero();
        for &cidx in &region.cells {
            let m5_w = report.cells[cidx].witness;
            let m5_m = point_margin_in_region(
                m5_w,
                &polys,
                report.x_lo,
                report.x_hi,
                report.y_lo,
                report.y_hi,
            )
            .unwrap();
            assert!(
                region.margin >= m5_m,
                "M5 witness {} beat M8 witness {} in #R{}: {} > {}",
                m5_w,
                region.witness,
                region.index,
                m5_m,
                region.margin
            );
            if m5_m > best_m5 {
                best_m5 = m5_m;
            }
        }
        if region.margin > best_m5 {
            strict_over_m5 += 1;
        }
        // Compute region bounding box and check a fixed `grid_n x grid_n` grid inside it.
        let (mut min_x, mut max_x, mut min_y, mut max_y) = polys[0].bounding_box();
        for p in &polys[1..] {
            let (a, b, c, d) = p.bounding_box();
            if a < min_x {
                min_x = a;
            }
            if b > max_x {
                max_x = b;
            }
            if c < min_y {
                min_y = c;
            }
            if d > max_y {
                max_y = d;
            }
        }
        let dx = max_x.checked_sub(min_x).unwrap();
        let dy = max_y.checked_sub(min_y).unwrap();
        let denom = Rational::from_int(grid_n);
        for gx in 1..grid_n {
            let x = min_x
                .checked_add(
                    dx.checked_mul(Rational::from_int(gx))
                        .unwrap()
                        .checked_div(denom)
                        .unwrap(),
                )
                .unwrap();
            for gy in 1..grid_n {
                let y = min_y
                    .checked_add(
                        dy.checked_mul(Rational::from_int(gy))
                            .unwrap()
                            .checked_div(denom)
                            .unwrap(),
                    )
                    .unwrap();
                let gm = point_margin_in_region(
                    Point2D { x, y },
                    &polys,
                    report.x_lo,
                    report.x_hi,
                    report.y_lo,
                    report.y_hi,
                )
                .unwrap();
                assert!(
                    region.margin >= gm,
                    "grid point ({}, {}) beat M8 witness {} in #R{}: {} > {}",
                    x,
                    y,
                    region.witness,
                    region.index,
                    gm,
                    region.margin
                );
                grid_points_checked += 1;
            }
        }
        regions_checked += 1;
    }
    (regions_checked, strict_over_m5, grid_points_checked)
}

#[test]
fn m8_1_max_margin_witness_dominates_m5_and_grid_on_brand_fixture_pairs() {
    let g_raw = std::fs::read_to_string(fixture_path("brand-impersonation.json")).unwrap();
    let graph = FormulaGraph::from_json_str(&g_raw).unwrap();
    let d_raw = std::fs::read_to_string(fixture_path("brand-impersonation-labeled.jsonl")).unwrap();
    let records = parse_labeled_jsonl(&d_raw).unwrap();

    let bounded: Vec<(String, Rational, Rational)> = graph
        .params
        .iter()
        .filter_map(|p| Some((p.name.clone(), p.min?, p.max?)))
        .collect();

    let mut pairs_checked = 0usize;
    let mut total_regions = 0usize;
    let mut total_strict_over_m5 = 0usize;

    for i in 0..bounded.len() {
        for j in (i + 1)..bounded.len() {
            let (ax, x_lo, x_hi) = &bounded[i];
            let (ay, y_lo, y_hi) = &bounded[j];
            let res = tune_2d(
                &graph,
                ax,
                *x_lo,
                *x_hi,
                ay,
                *y_lo,
                *y_hi,
                &records,
                "verdict",
                "impersonation",
                TuneObjective::F1,
                Rational::ONE,
                Rational::ONE,
                &TuneConstraints::default(),
                DEFAULT_MAX_TUNE_CELLS_2D,
            );
            let report = match res {
                Ok(r) => r,
                Err(CoreError::NonAffineSweep(_)) => continue,
                Err(e) => panic!("unexpected error on {} x {}: {}", ax, ay, e),
            };
            let (rc, sm, _) = assert_region_margins_dominate(&report, 8);
            pairs_checked += 1;
            total_regions += rc;
            total_strict_over_m5 += sm;

            // On flagship impersonation_threshold x visual_weight, verify max-margin witness
            // strictly beats the M5 centroid witness in box margin and min_margin rejects above it.
            if ax == "impersonation_threshold" && ay == "visual_weight" {
                let best_reg = report.best_region.as_ref().unwrap();
                let m5_w = best_reg.largest_cell.witness;
                let m5_m = point_margin_in_region(
                    m5_w,
                    std::slice::from_ref(&best_reg.largest_cell.polygon),
                    *x_lo,
                    *x_hi,
                    *y_lo,
                    *y_hi,
                )
                .unwrap();
                assert!(
                    best_reg.margin > m5_m,
                    "expected M8 margin {} > M5 centroid margin {}",
                    best_reg.margin,
                    m5_m
                );
                let exact_floor = best_reg.margin.to_rational().unwrap();
                let just_above = exact_floor
                    .checked_add(Rational::new(1, 10_000).unwrap())
                    .unwrap();
                let infeasible = tune_2d(
                    &graph,
                    ax,
                    *x_lo,
                    *x_hi,
                    ay,
                    *y_lo,
                    *y_hi,
                    &records,
                    "verdict",
                    "impersonation",
                    TuneObjective::F1,
                    Rational::ONE,
                    Rational::ONE,
                    &TuneConstraints {
                        min_margin: Some(just_above),
                        ..TuneConstraints::default()
                    },
                    DEFAULT_MAX_TUNE_CELLS_2D,
                )
                .unwrap();
                // Optimum F1=1 region no longer meets min_margin; another region or None wins.
                if let Some(alt) = &infeasible.best_region {
                    assert!(alt.margin >= just_above);
                }
                // Impossible margin > 1/2 always produces None.
                let none_rep = tune_2d(
                    &graph,
                    ax,
                    *x_lo,
                    *x_hi,
                    ay,
                    *y_lo,
                    *y_hi,
                    &records,
                    "verdict",
                    "impersonation",
                    TuneObjective::F1,
                    Rational::ONE,
                    Rational::ONE,
                    &TuneConstraints {
                        min_margin: Some(Rational::new(3, 5).unwrap()),
                        ..TuneConstraints::default()
                    },
                    DEFAULT_MAX_TUNE_CELLS_2D,
                )
                .unwrap();
                assert!(none_rep.best.is_none() && none_rep.best_region.is_none());
            }
        }
    }
    assert!(pairs_checked >= 30 && total_regions >= 400 && total_strict_over_m5 >= 50);
}

#[test]
fn m8_1_max_margin_witness_dominates_m5_and_grid_on_m6_generated_cases() {
    let mut checked_cases = 0usize;
    let mut checked_regions = 0usize;
    let mut checked_grid = 0usize;
    for offset in 0..60u64 {
        let seed = TUNE_2D_FIRST_SEED.wrapping_add(offset);
        let case = generate_tune_2d(seed);
        let res = tune_2d(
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
        );
        let report = match res {
            Ok(r) if r.cells_listed => r,
            Ok(_) | Err(CoreError::NonAffineSweep(_)) | Err(CoreError::CellLimitExceeded(_)) => {
                continue
            }
            Err(e) => panic!("unexpected error on seed {}: {}", seed, e),
        };
        let (rc, _, gc) = assert_region_margins_dominate(&report, 6);
        checked_cases += 1;
        checked_regions += rc;
        checked_grid += gc;
    }
    assert!(checked_cases >= 40 && checked_regions >= 150 && checked_grid >= 3000);
}

#[test]
fn m8_2_held_out_matches_calibrate_and_kfold_consensus_matches_separate_intersections() {
    let g_raw = std::fs::read_to_string(fixture_path("brand-impersonation.json")).unwrap();
    let graph = FormulaGraph::from_json_str(&g_raw).unwrap();
    let d_raw = std::fs::read_to_string(fixture_path("brand-impersonation-labeled.jsonl")).unwrap();
    let records = parse_labeled_jsonl(&d_raw).unwrap();

    let (train, held_out) = records.split_at(14);
    let constraints = TuneConstraints::default();

    // 1D held-out vs calibrate parity.
    let rep1 = tune_1d(
        &graph,
        "visual_weight",
        Rational::ZERO,
        Rational::from_int(100),
        train,
        "verdict",
        "impersonation",
        TuneObjective::F1,
        Rational::ONE,
        Rational::ONE,
        &constraints,
    )
    .unwrap();
    let w1 = rep1.best.as_ref().unwrap().witness;
    let ho1 = evaluate_held_out_1d(
        &graph,
        "visual_weight",
        w1,
        held_out,
        "verdict",
        "impersonation",
        Rational::ONE,
        Rational::ONE,
    )
    .unwrap();
    let mut cal_recs_1 = held_out.to_vec();
    for r in &mut cal_recs_1 {
        r.state.params.insert("visual_weight".to_string(), Some(w1));
    }
    let cal1 =
        calibrate_corpus(&graph, None, &cal_recs_1, "verdict", Some("impersonation")).unwrap();
    let b1 = cal1.primary.binary.as_ref().unwrap();
    assert_eq!(
        (
            ho1.tp,
            ho1.fp,
            ho1.tn,
            ho1.fn_count,
            ho1.unresolved,
            ho1.outside_scope
        ),
        (
            b1.tp,
            b1.fp,
            b1.tn,
            b1.fn_count,
            cal1.primary.unresolved_records,
            cal1.primary.outside_scope_records,
        )
    );

    // 2D held-out vs calibrate parity.
    let rep2 = tune_2d(
        &graph,
        "impersonation_threshold",
        Rational::from_int(20),
        Rational::from_int(95),
        "visual_weight",
        Rational::ZERO,
        Rational::from_int(100),
        train,
        "verdict",
        "impersonation",
        TuneObjective::F1,
        Rational::ONE,
        Rational::ONE,
        &constraints,
        DEFAULT_MAX_TUNE_CELLS_2D,
    )
    .unwrap();
    let w2 = rep2.best_region.as_ref().unwrap().witness;
    let ho2 = evaluate_held_out_2d(
        &graph,
        "impersonation_threshold",
        "visual_weight",
        w2,
        held_out,
        "verdict",
        "impersonation",
        Rational::ONE,
        Rational::ONE,
    )
    .unwrap();
    let mut cal_recs_2 = held_out.to_vec();
    for r in &mut cal_recs_2 {
        r.state
            .params
            .insert("impersonation_threshold".to_string(), Some(w2.x));
        r.state
            .params
            .insert("visual_weight".to_string(), Some(w2.y));
    }
    let cal2 =
        calibrate_corpus(&graph, None, &cal_recs_2, "verdict", Some("impersonation")).unwrap();
    let b2 = cal2.primary.binary.as_ref().unwrap();
    assert_eq!(
        (
            ho2.tp,
            ho2.fp,
            ho2.tn,
            ho2.fn_count,
            ho2.unresolved,
            ho2.outside_scope
        ),
        (
            b2.tp,
            b2.fp,
            b2.tn,
            b2.fn_count,
            cal2.primary.unresolved_records,
            cal2.primary.outside_scope_records,
        )
    );

    // 1D 4-fold consensus equals independent intersection of per-fold optimal intervals.
    let kf1 = kfold_tune_1d(
        &graph,
        "visual_weight",
        Rational::ZERO,
        Rational::from_int(100),
        &records,
        "verdict",
        "impersonation",
        TuneObjective::F1,
        Rational::ONE,
        Rational::ONE,
        &constraints,
        4,
    )
    .unwrap();
    assert_eq!(kf1.folds.len(), 4);
    assert_eq!(kf1.evaluated_folds, 4);
    assert!(!kf1.consensus.empty);
    let mut manual_1d = Vec::new();
    for f in 0..4 {
        let tr: Vec<_> = records
            .iter()
            .enumerate()
            .filter(|(i, _)| i % 4 != f)
            .map(|(_, r)| r.clone())
            .collect();
        let fr = tune_1d(
            &graph,
            "visual_weight",
            Rational::ZERO,
            Rational::from_int(100),
            &tr,
            "verdict",
            "impersonation",
            TuneObjective::F1,
            Rational::ONE,
            Rational::ONE,
            &constraints,
        )
        .unwrap();
        let best = fr.best.as_ref().unwrap();
        manual_1d.push(
            fr.intervals
                .iter()
                .filter(|iv| {
                    iv.feasible
                        && compare_objective_1d(iv, best, TuneObjective::F1) == Ordering::Equal
                })
                .map(|iv| iv.interval)
                .collect(),
        );
    }
    assert_eq!(kf1.consensus.intervals, intersect_interval_sets(&manual_1d));

    // 2D 4-fold consensus equals independent intersection of per-fold optimal polygons.
    let kf2 = kfold_tune_2d(
        &graph,
        "impersonation_threshold",
        Rational::from_int(20),
        Rational::from_int(95),
        "visual_weight",
        Rational::ZERO,
        Rational::from_int(100),
        &records,
        "verdict",
        "impersonation",
        TuneObjective::F1,
        Rational::ONE,
        Rational::ONE,
        &constraints,
        DEFAULT_MAX_TUNE_CELLS_2D,
        4,
    )
    .unwrap();
    assert_eq!(kf2.folds.len(), 4);
    assert_eq!(kf2.evaluated_folds, 4);
    assert!(!kf2.consensus.empty);
    let mut manual_2d = Vec::new();
    for f in 0..4 {
        let tr: Vec<_> = records
            .iter()
            .enumerate()
            .filter(|(i, _)| i % 4 != f)
            .map(|(_, r)| r.clone())
            .collect();
        let fr = tune_2d(
            &graph,
            "impersonation_threshold",
            Rational::from_int(20),
            Rational::from_int(95),
            "visual_weight",
            Rational::ZERO,
            Rational::from_int(100),
            &tr,
            "verdict",
            "impersonation",
            TuneObjective::F1,
            Rational::ONE,
            Rational::ONE,
            &constraints,
            DEFAULT_MAX_TUNE_CELLS_2D,
        )
        .unwrap();
        let best = fr.best_region.as_ref().unwrap();
        let mut polys = Vec::new();
        for reg in &fr.regions {
            if reg.feasible
                && compare_objective_2d(&reg.largest_cell, &best.largest_cell, TuneObjective::F1)
                    == Ordering::Equal
            {
                for &cidx in &reg.cells {
                    polys.push(fr.cells[cidx].polygon.clone());
                }
            }
        }
        manual_2d.push(polys);
    }
    assert_eq!(
        kf2.consensus.cells,
        intersect_polygon_sets(&manual_2d, DEFAULT_MAX_TUNE_CELLS_2D).unwrap()
    );
}

#[test]
fn kfold_1d_coalesces_touching_optimal_intervals_and_matches_2d_margin() {
    let g_raw = std::fs::read_to_string(fixture_path("brand-impersonation.json")).unwrap();
    let graph = FormulaGraph::from_json_str(&g_raw).unwrap();

    let recall_jsonl = r#"{"id":"p1","params":{"visual_similarity":"90","lexical_similarity":"90","login_form_score":"0","domain_age_days":"200","cert_age_days":"100","hosting_trust":"25"},"expected":{"verdict":"impersonation"}}
{"id":"p2","params":{"visual_similarity":"90","lexical_similarity":"90","login_form_score":"0","domain_age_days":"200","cert_age_days":"100","hosting_trust":"25"},"expected":{"verdict":"impersonation"}}
{"id":"n1","params":{"visual_similarity":"50","lexical_similarity":"50","login_form_score":"0","domain_age_days":"200","cert_age_days":"100","hosting_trust":"25"},"expected":{"verdict":"benign"}}
{"id":"n2","params":{"visual_similarity":"70","lexical_similarity":"70","login_form_score":"0","domain_age_days":"200","cert_age_days":"100","hosting_trust":"25"},"expected":{"verdict":"benign"}}"#;
    let recall_recs = parse_labeled_jsonl(recall_jsonl).unwrap();
    let constraints = TuneConstraints::default();

    let kf1 = kfold_tune_1d(
        &graph,
        "impersonation_threshold",
        Rational::from_int(20),
        Rational::from_int(95),
        &recall_recs,
        "verdict",
        "impersonation",
        TuneObjective::Recall,
        Rational::ONE,
        Rational::ONE,
        &constraints,
        2,
    )
    .unwrap();
    let kf2 = kfold_tune_2d(
        &graph,
        "impersonation_threshold",
        Rational::from_int(20),
        Rational::from_int(95),
        "visual_weight",
        Rational::ZERO,
        Rational::from_int(100),
        &recall_recs,
        "verdict",
        "impersonation",
        TuneObjective::Recall,
        Rational::ONE,
        Rational::ONE,
        &constraints,
        DEFAULT_MAX_TUNE_CELLS_2D,
        2,
    )
    .unwrap();

    let expected_iv =
        Interval::closed(Rational::from_int(20), Rational::new(89, 2).unwrap()).unwrap();
    assert_eq!(kf1.consensus.intervals, vec![expected_iv]);
    assert_eq!(kf1.consensus.witness, Some(Rational::new(129, 4).unwrap()));
    assert_eq!(kf1.consensus.margin, Some(Rational::new(49, 300).unwrap()));
    assert_eq!(
        WideRational::from_rational(kf1.consensus.margin.unwrap()),
        kf2.consensus.margin.clone().unwrap()
    );

    let acc_jsonl = r#"{"id":"p1","params":{"visual_similarity":"60","lexical_similarity":"60","login_form_score":"0","domain_age_days":"200","cert_age_days":"100","hosting_trust":"25"},"expected":{"verdict":"impersonation"}}
{"id":"p2","params":{"visual_similarity":"60","lexical_similarity":"60","login_form_score":"0","domain_age_days":"200","cert_age_days":"100","hosting_trust":"25"},"expected":{"verdict":"impersonation"}}
{"id":"n1","params":{"visual_similarity":"60","lexical_similarity":"60","login_form_score":"0","domain_age_days":"200","cert_age_days":"100","hosting_trust":"25"},"expected":{"verdict":"benign"}}
{"id":"n2","params":{"visual_similarity":"60","lexical_similarity":"60","login_form_score":"0","domain_age_days":"200","cert_age_days":"100","hosting_trust":"25"},"expected":{"verdict":"benign"}}"#;
    let acc_recs = parse_labeled_jsonl(acc_jsonl).unwrap();
    let kf_acc = kfold_tune_1d(
        &graph,
        "impersonation_threshold",
        Rational::from_int(20),
        Rational::from_int(95),
        &acc_recs,
        "verdict",
        "impersonation",
        TuneObjective::Accuracy,
        Rational::ONE,
        Rational::ONE,
        &constraints,
        2,
    )
    .unwrap();
    assert_eq!(
        kf_acc.consensus.intervals,
        vec![Interval::closed(Rational::from_int(20), Rational::from_int(95)).unwrap()]
    );
    assert_eq!(
        kf_acc.consensus.witness,
        Some(Rational::new(115, 2).unwrap())
    );
    assert_eq!(kf_acc.consensus.margin, Some(Rational::new(1, 2).unwrap()));
}

#[test]
fn render_tune_2d_html_marks_margin_disqualified_cells_infeasible() {
    let g_raw = std::fs::read_to_string(fixture_path("brand-impersonation.json")).unwrap();
    let graph = FormulaGraph::from_json_str(&g_raw).unwrap();
    let d_raw = std::fs::read_to_string(fixture_path("brand-impersonation-labeled.jsonl")).unwrap();
    let records = parse_labeled_jsonl(&d_raw).unwrap();

    let constraints = TuneConstraints {
        min_margin: Some(Rational::new(1, 10).unwrap()),
        ..TuneConstraints::default()
    };
    let report = tune_2d(
        &graph,
        "impersonation_threshold",
        Rational::from_int(20),
        Rational::from_int(95),
        "visual_weight",
        Rational::ZERO,
        Rational::from_int(100),
        &records,
        "verdict",
        "impersonation",
        TuneObjective::F1,
        Rational::ONE,
        Rational::ONE,
        &constraints,
        DEFAULT_MAX_TUNE_CELLS_2D,
    )
    .unwrap();
    assert_eq!(report.best_region.as_ref().unwrap().index, 2);

    let html = render_tune_2d_html(&report);
    assert!(
        html.contains(r#"data-idx="5" points="#)
            && html.contains(r#"{"index":5,"status":"INFEASIBLE""#),
        "cell 5 should be marked INFEASIBLE in HTML inspector data"
    );
    assert!(
        html.contains(
            r#"data-idx="5"><td><span class="swatch" style="background:#7f1d1d"></span>C5 <span style="color:#fca5a5">(infeasible)</span></td>"#
        ),
        "cell 5 table row must display infeasible swatch and badge"
    );
    assert!(
        !html.contains(r#"{"index":5,"status":"FEASIBLE""#),
        "margin-disqualified cell 5 must not be labeled FEASIBLE"
    );
}
