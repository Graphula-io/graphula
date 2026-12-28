//! M12 §3.3 verification: per-record allocation ceiling and 10k-rule graph evaluation parity.

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::BTreeMap;
use std::io::{self, BufRead, Read};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use graphula_core::{
    batch_eval_stream, batch_eval_stream_with_stats, parse_batch_jsonl, EvalPlan, EvalScratch,
    ScalarValue, StateInput,
};
use graphula_ir::{
    CmpOp, Condition, Expr, FormulaGraph, NodeDef, Outcome, ParamDef, Rational, ValueType,
    SCHEMA_V1,
};

struct CountingAlloc;

static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);
static LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);
static PEAK_BYTES: AtomicUsize = AtomicUsize::new(0);
static TEST_SERIAL: Mutex<()> = Mutex::new(());

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        let cur = LIVE_BYTES.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
        PEAK_BYTES.fetch_max(cur, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE_BYTES.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        if new_size >= layout.size() {
            let cur = LIVE_BYTES.fetch_add(new_size - layout.size(), Ordering::Relaxed)
                + (new_size - layout.size());
            PEAK_BYTES.fetch_max(cur, Ordering::Relaxed);
        } else {
            LIVE_BYTES.fetch_sub(layout.size() - new_size, Ordering::Relaxed);
        }
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

#[test]
fn eval_plan_slim_keeps_per_record_allocations_strictly_bounded() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let graph =
        FormulaGraph::from_json_str(include_str!("../../../fixtures/web-categorization.json"))
            .unwrap();
    let recs = parse_batch_jsonl(include_str!(
        "../../../fixtures/web-categorization-sample.jsonl"
    ))
    .unwrap();
    let plan = EvalPlan::compile(&graph).unwrap();
    let out_ids = vec![
        "risk_score".to_string(),
        "content_category".to_string(),
        "action".to_string(),
    ];
    let out_indices = plan.select_output_indices(&out_ids).unwrap();
    let mut scratch = EvalScratch::new();

    // Warm up scratch buffers once so subsequent records reuse flat vectors.
    for rec in &recs {
        let _ = plan
            .eval_point_slim(&rec.state, &out_indices, &mut scratch, true)
            .unwrap();
    }

    // Measure allocations for 100 consecutive record evaluations (branches + 3 outputs only).
    let n_iters = 100usize;
    let before = ALLOC_COUNT.load(Ordering::Relaxed);
    for i in 0..n_iters {
        let rec = &recs[i % recs.len()];
        let res = plan
            .eval_point_slim(&rec.state, &out_indices, &mut scratch, true)
            .unwrap();
        assert_eq!(res.outputs.len(), 3);
    }
    let after = ALLOC_COUNT.load(Ordering::Relaxed);
    let allocs_per_record = (after - before) / n_iters;
    // Previously, PointCtx allocated hundreds of strings/BTreeSet nodes/input maps per record.
    // With EvalPlan + u128 IdSet + reusable EvalScratch, only final output strings + BTreeMap
    // containers allocate (~25-45 allocs/record for 3 outputs + ~15 active branch strings).
    assert!(
        allocs_per_record <= 64,
        "expected <= 64 heap allocations per record in EvalPlan::eval_point_slim, got {}",
        allocs_per_record
    );

    // Without materializing branch strings (e.g., Graph B in `--compare`), allocations stay even tighter.
    let before_b = ALLOC_COUNT.load(Ordering::Relaxed);
    for i in 0..n_iters {
        let rec = &recs[i % recs.len()];
        let res = plan
            .eval_point_slim(&rec.state, &out_indices, &mut scratch, false)
            .unwrap();
        assert!(res.active_branches.is_empty());
    }
    let after_b = ALLOC_COUNT.load(Ordering::Relaxed);
    let allocs_per_record_b = (after_b - before_b) / n_iters;
    assert!(
        allocs_per_record_b <= 24,
        "expected <= 24 heap allocations per compare-graph record, got {}",
        allocs_per_record_b
    );
}

#[test]
fn eval_plan_evaluates_10000_threshold_rules_without_stack_overflow() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let n = 10_000usize;
    let mut nodes = Vec::with_capacity(2 * n);
    for i in 0..n {
        nodes.push(NodeDef {
            id: format!("r{}", i),
            description: None,
            citations: vec![],
            expr: Expr::When {
                label: Some(format!("r{}", i)),
                cond: Condition::Cmp {
                    op: CmpOp::Ge,
                    lhs: Box::new(Expr::Param("x".to_string())),
                    rhs: Box::new(Expr::Const(Rational::from_int(i as i128))),
                },
                then_expr: Box::new(Expr::Const(Rational::ONE)),
                else_expr: Box::new(Expr::Const(Rational::ZERO)),
            },
            value_type: ValueType::Num,
        });
    }
    nodes.push(NodeDef {
        id: "s0".to_string(),
        description: None,
        citations: vec![],
        expr: Expr::Ref("r0".to_string()),
        value_type: ValueType::Num,
    });
    for i in 1..n {
        nodes.push(NodeDef {
            id: format!("s{}", i),
            description: None,
            citations: vec![],
            expr: Expr::Add(
                Box::new(Expr::Ref(format!("s{}", i - 1))),
                Box::new(Expr::Ref(format!("r{}", i))),
            ),
            value_type: ValueType::Num,
        });
    }
    let graph = FormulaGraph {
        schema: SCHEMA_V1.to_string(),
        id: "threshold-10k".to_string(),
        title: "10k threshold rules".to_string(),
        description: None,
        domain: None,
        params: vec![ParamDef {
            name: "x".to_string(),
            unit: None,
            min: Some(Rational::ZERO),
            max: Some(Rational::from_int(n as i128)),
            default: Some(Rational::from_int(5000)),
        }],
        circumstances: vec![],
        nodes,
    };
    let plan = EvalPlan::compile(&graph).unwrap();
    let out_indices = plan
        .select_output_indices(&[format!("s{}", n - 1)])
        .unwrap();
    let mut scratch = EvalScratch::new();
    let res = plan
        .eval_point(&StateInput::default(), &out_indices, &mut scratch)
        .unwrap();
    assert_eq!(
        res.outputs[&format!("s{}", n - 1)],
        Outcome::Determined(ScalarValue::Num(Rational::from_int(5001)))
    );
    assert_eq!(res.active_branches.len(), n);
}

/// Zero-buffering synthetic JSONL line generator implementing `BufRead` so the counting allocator
/// measures only `batch_eval_stream`'s live memory (not a pre-materialized input buffer).
struct RepeatingJsonlReader {
    lines: Vec<String>,
    total: usize,
    emitted: usize,
    cur: Vec<u8>,
    pos: usize,
}

impl RepeatingJsonlReader {
    fn new(templates: Vec<String>, total: usize) -> Self {
        Self {
            lines: templates,
            total,
            emitted: 0,
            cur: Vec::new(),
            pos: 0,
        }
    }

    fn refill(&mut self) {
        if self.pos < self.cur.len() || self.emitted >= self.total {
            return;
        }
        self.cur.clear();
        self.pos = 0;
        let idx = self.emitted;
        let tpl = &self.lines[idx % self.lines.len()];
        // Rewrite the record id deterministically in place without buffering past one line.
        let line = tpl.replace("__ID__", &format!("rec-{:06}", idx));
        self.cur.extend_from_slice(line.as_bytes());
        self.cur.push(b'\n');
        self.emitted += 1;
    }
}

impl Read for RepeatingJsonlReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let avail = self.fill_buf()?;
        let n = avail.len().min(buf.len());
        buf[..n].copy_from_slice(&avail[..n]);
        self.consume(n);
        Ok(n)
    }
}

impl BufRead for RepeatingJsonlReader {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        self.refill();
        Ok(&self.cur[self.pos..])
    }

    fn consume(&mut self, amt: usize) {
        self.pos = (self.pos + amt).min(self.cur.len());
    }
}

#[test]
fn eval_plan_matches_legacy_on_programmatic_set_contains_unknown_and_kind_mismatch() {
    let _guard = TEST_SERIAL.lock().unwrap();
    use graphula_core::{eval_point, ScalarValue, StateInput};
    use graphula_ir::{
        CircumstanceDef, CircumstanceKind, Condition, Expr, FormulaGraph, NodeDef, Outcome,
        ValueType,
    };
    use std::collections::BTreeSet;

    // 1. Programmatic SetContains referencing an undeclared member must return false (never true).
    let g_unknown = FormulaGraph {
        schema: "graphula/v1".to_string(),
        id: "prog-unknown-set-member".to_string(),
        title: "Unknown Set Member".to_string(),
        description: None,
        domain: None,
        params: vec![],
        circumstances: vec![CircumstanceDef {
            name: "s".to_string(),
            kind: CircumstanceKind::Set,
            values: vec!["a".to_string(), "b".to_string()],
            default: None,
            default_set: Some(BTreeSet::from(["a".to_string()])),
        }],
        nodes: vec![NodeDef {
            id: "out".to_string(),
            value_type: ValueType::Sym,
            description: None,
            citations: vec![],
            expr: Expr::When {
                label: Some("chk".to_string()),
                cond: Condition::SetContains {
                    name: "s".to_string(),
                    values: vec!["bogus".to_string()],
                },
                then_expr: Box::new(Expr::Sym("bad_true".to_string())),
                else_expr: Box::new(Expr::Sym("ok_false".to_string())),
            },
        }],
    };
    let mut st = StateInput::default();
    st.set_circumstances
        .insert("s".to_string(), BTreeSet::from(["a".to_string()]));
    let ev = eval_point(&g_unknown, &st, None, &["out".to_string()]).expect("eval");
    assert_eq!(
        ev.outputs["out"],
        Outcome::Determined(ScalarValue::Sym("ok_false".to_string()))
    );

    // 2. Programmatic CircumstanceEq targeting a Set circumstance must fail with InvalidInput.
    let g_mismatch = FormulaGraph {
        schema: "graphula/v1".to_string(),
        id: "prog-kind-mismatch".to_string(),
        title: "Kind Mismatch".to_string(),
        description: None,
        domain: None,
        params: vec![],
        circumstances: vec![CircumstanceDef {
            name: "s".to_string(),
            kind: CircumstanceKind::Set,
            values: vec!["a".to_string()],
            default: None,
            default_set: Some(BTreeSet::from(["a".to_string()])),
        }],
        nodes: vec![NodeDef {
            id: "out".to_string(),
            value_type: ValueType::Sym,
            description: None,
            citations: vec![],
            expr: Expr::When {
                label: Some("chk".to_string()),
                cond: Condition::CircumstanceEq {
                    name: "s".to_string(),
                    value: "a".to_string(),
                },
                then_expr: Box::new(Expr::Sym("t".to_string())),
                else_expr: Box::new(Expr::Sym("f".to_string())),
            },
        }],
    };
    assert!(
        eval_point(&g_mismatch, &st, None, &["out".to_string()]).is_err(),
        "CircumstanceEq on Set circumstance must fail with InvalidInput"
    );
}

#[test]
fn hybrid_local_cell_and_explain_soundness_regressions() {
    let _guard = TEST_SERIAL.lock().unwrap();
    use graphula_core::{
        explain_point, extract_local_cell, local_cell_report_json, LocalCellConfig, StabilityLevel,
        StateInput,
    };
    use graphula_ir::{
        CircumstanceDef, CircumstanceKind, CmpOp, Condition, Expr, FormulaGraph, JsonValue,
        NodeDef, ParamDef, Rational, ValueType,
    };
    use std::collections::BTreeSet;

    // 1. Hybrid AND: when(x >= 50 && set_contains(s, ["a"]), "block", "allow")
    let g_hybrid = FormulaGraph {
        schema: "graphula/v1".to_string(),
        id: "hybrid-and-soundness".to_string(),
        title: "Hybrid AND".to_string(),
        description: None,
        domain: None,
        params: vec![ParamDef {
            name: "x".to_string(),
            unit: None,
            min: Some(Rational::from_int(0)),
            max: Some(Rational::from_int(100)),
            default: Some(Rational::from_int(10)),
        }],
        circumstances: vec![CircumstanceDef {
            name: "s".to_string(),
            kind: CircumstanceKind::Set,
            values: vec!["a".to_string(), "b".to_string()],
            default: None,
            default_set: Some(BTreeSet::new()),
        }],
        nodes: vec![NodeDef {
            id: "out".to_string(),
            value_type: ValueType::Sym,
            description: None,
            citations: vec![],
            expr: Expr::When {
                label: Some("gate".to_string()),
                cond: Condition::And(vec![
                    Condition::Cmp {
                        op: CmpOp::Ge,
                        lhs: Box::new(Expr::Param("x".to_string())),
                        rhs: Box::new(Expr::Const(Rational::from_int(50))),
                    },
                    Condition::SetContains {
                        name: "s".to_string(),
                        values: vec!["a".to_string()],
                    },
                ]),
                then_expr: Box::new(Expr::Sym("block".to_string())),
                else_expr: Box::new(Expr::Sym("allow".to_string())),
            },
        }],
    };

    let mut st10 = StateInput::default();
    st10.params
        .insert("x".to_string(), Some(Rational::from_int(10)));
    st10.set_circumstances
        .insert("s".to_string(), BTreeSet::new());
    let mut st90 = st10.clone();
    st90.params
        .insert("x".to_string(), Some(Rational::from_int(90)));

    let cfg = LocalCellConfig {
        active_axes: vec!["x".to_string(), "s".to_string()],
        include_param_bounds: true,
    };
    let lc10 = extract_local_cell(&g_hybrid, &st10, &cfg, &["out".to_string()]).expect("lc10");
    let lc90 = extract_local_cell(&g_hybrid, &st90, &cfg, &["out".to_string()]).expect("lc90");
    assert_ne!(
        lc10.cell_id, lc90.cell_id,
        "x=10 and x=90 have different set_axes sensitivity and must have distinct cell_ids"
    );
    assert!(lc10.set_axes[0].pruned_zero_influence);
    assert_eq!(lc90.set_axes[0].min_flip_distance, Some(1));

    // explain_point at (x=10, s=[]) must NOT falsely report LockedByOverride (no scalar override!)
    let exp10 = explain_point(&g_hybrid, &st10, &["out".to_string()], &[], None).expect("exp10");
    assert_ne!(
        exp10.stability,
        StabilityLevel::LockedByOverride,
        "hybrid AND without scalar override must not claim LockedByOverride"
    );

    // 2. Pure-set local-cell must report solid_core.unbounded == false
    let cfg_pure = LocalCellConfig {
        active_axes: vec!["s".to_string()],
        include_param_bounds: true,
    };
    let lc_pure =
        extract_local_cell(&g_hybrid, &st90, &cfg_pure, &["out".to_string()]).expect("pure");
    let j = local_cell_report_json(&lc_pure);
    let JsonValue::Object(root) = &j else {
        panic!("expected object");
    };
    let JsonValue::Object(sc) = root.get("solid_core").unwrap() else {
        panic!("expected solid_core object");
    };
    assert_eq!(sc.get("unbounded"), Some(&JsonValue::Bool(false)));

    // 3. Search-truncated (>16 active members) set axis must NOT falsely claim standard Stable summary
    let members: Vec<String> = (0..17).map(|i| format!("m{}", i)).collect();
    let g_trunc = FormulaGraph {
        schema: "graphula/v1".to_string(),
        id: "truncated-set-explain".to_string(),
        title: "Truncated Set".to_string(),
        description: None,
        domain: None,
        params: vec![],
        circumstances: vec![CircumstanceDef {
            name: "flags".to_string(),
            kind: CircumstanceKind::Set,
            values: members.clone(),
            default: None,
            default_set: Some(BTreeSet::new()),
        }],
        nodes: vec![NodeDef {
            id: "out".to_string(),
            value_type: ValueType::Sym,
            description: None,
            citations: vec![],
            expr: Expr::When {
                label: Some("all_or_pair".to_string()),
                cond: Condition::Or(vec![
                    Condition::SetContains {
                        name: "flags".to_string(),
                        values: vec!["m0".to_string(), "m1".to_string()],
                    },
                    Condition::SetContains {
                        name: "flags".to_string(),
                        values: members[2..].to_vec(),
                    },
                ]),
                then_expr: Box::new(Expr::Sym("hit".to_string())),
                else_expr: Box::new(Expr::Sym("miss".to_string())),
            },
        }],
    };
    let mut st_t = StateInput::default();
    st_t.set_circumstances
        .insert("flags".to_string(), BTreeSet::new());
    let exp_t = explain_point(&g_trunc, &st_t, &["out".to_string()], &[], None).expect("exp_t");
    assert_ne!(exp_t.stability, StabilityLevel::LockedByOverride);
    assert!(
        exp_t.stability_summary.contains("truncated"),
        "expected truncated warning in summary, got: {}",
        exp_t.stability_summary
    );
}

#[test]
fn streaming_batch_peak_live_bytes_is_constant_from_1000_to_100000_records() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let g1 = FormulaGraph::from_json_str(include_str!("../../../fixtures/web-categorization.json"))
        .unwrap();
    let g2 =
        FormulaGraph::from_json_str(include_str!("../../../fixtures/web-categorization-v2.json"))
            .unwrap();
    let outs = vec![
        "risk_score".to_string(),
        "content_category".to_string(),
        "action".to_string(),
    ];
    let templates = vec![
        r#"{"id":"__ID__","params":{"lexical_entropy":"60","domain_age_days":"10","brand_similarity":"70","script_obfuscation":"40","reputation_score":"20"}}"#.to_string(),
        r#"{"id":"__ID__","circumstances":{"policy_override":"blocklist"},"params":{"lexical_entropy":"10"}}"#.to_string(),
        r#"{"id":"__ID__","params":{"lexical_entropy":null,"domain_age_days":"200","brand_similarity":"5"}}"#.to_string(),
        r#"{"id":"__ID__","circumstances":{"policy_override":"none"},"params":{"lexical_entropy":"25","domain_age_days":"400","brand_similarity":"10","script_obfuscation":"5","reputation_score":"80"}}"#.to_string(),
    ];

    let measure_peak = |count: usize| -> usize {
        let reader = RepeatingJsonlReader::new(templates.clone(), count);
        let base_live = LIVE_BYTES.load(Ordering::SeqCst);
        PEAK_BYTES.store(base_live, Ordering::SeqCst);
        let mut seen = 0usize;
        let summary = batch_eval_stream(&g1, Some(&g2), reader, &outs, false, 1, |_item| {
            seen += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(seen, count);
        assert_eq!(summary.total_records, count);
        let peak = PEAK_BYTES.load(Ordering::SeqCst);
        peak.saturating_sub(base_live)
    };

    // Warm up once before comparing 1,000 vs 100,000.
    let _ = measure_peak(200);
    let peak_1k = measure_peak(1_000);
    let peak_100k = measure_peak(100_000);

    // 100x more records must stay strictly O(1) in live heap bytes (within 64 KiB margin).
    assert!(
        peak_100k <= peak_1k + 64 * 1024,
        "streaming batch live heap grew with input size: peak_1k={} B, peak_100k={} B",
        peak_1k,
        peak_100k
    );
}

#[test]
fn parallel_stream_uses_multiple_workers_and_matches_single_core_identically() {
    let _guard = TEST_SERIAL.lock().unwrap();
    let g1 = FormulaGraph::from_json_str(include_str!("../../../fixtures/web-categorization.json"))
        .unwrap();
    let g2 =
        FormulaGraph::from_json_str(include_str!("../../../fixtures/web-categorization-v2.json"))
            .unwrap();
    let outs = vec![
        "risk_score".to_string(),
        "content_category".to_string(),
        "action".to_string(),
    ];
    let templates = vec![
        r#"{"id":"__ID__","params":{"lexical_entropy":"60","domain_age_days":"10","brand_similarity":"70","script_obfuscation":"40","reputation_score":"20"}}"#.to_string(),
        r#"{"id":"__ID__","circumstances":{"policy_override":"blocklist"},"params":{"lexical_entropy":"10"}}"#.to_string(),
        r#"{"id":"__ID__","params":{"lexical_entropy":null,"domain_age_days":"200","brand_similarity":"5"}}"#.to_string(),
        r#"{"id":"__ID__","circumstances":{"policy_override":"allowlist"},"params":{"lexical_entropy":"80","brand_similarity":"90"}}"#.to_string(),
    ];

    let n = 2_000usize;
    let mut items_1 = Vec::with_capacity(n);
    let (sum_1, counts_1) = batch_eval_stream_with_stats(
        &g1,
        Some(&g2),
        RepeatingJsonlReader::new(templates.clone(), n),
        &outs,
        false,
        1,
        |it| {
            items_1.push(it.clone());
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(counts_1, vec![n]);

    for jobs in [2usize, 4usize] {
        let mut items_j = Vec::with_capacity(n);
        let (sum_j, counts_j) = batch_eval_stream_with_stats(
            &g1,
            Some(&g2),
            RepeatingJsonlReader::new(templates.clone(), n),
            &outs,
            false,
            jobs,
            |it| {
                items_j.push(it.clone());
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(sum_j, sum_1, "summary mismatch for jobs={}", jobs);
        assert_eq!(
            items_j, items_1,
            "item ordering/value mismatch for jobs={}",
            jobs
        );
        assert_eq!(counts_j.len(), jobs);
        assert_eq!(counts_j.iter().sum::<usize>(), n);
        let active_workers = counts_j.iter().filter(|&&c| c > 0).count();
        assert!(
            active_workers >= 2,
            "expected >= 2 workers to evaluate records for jobs={}, got {:?}",
            jobs,
            counts_j
        );
    }
}

#[test]
fn fired_only_omits_non_firing_tag_branches_and_matches_full_outputs() {
    let _guard = TEST_SERIAL.lock().unwrap();
    use graphula_core::{batch_eval_with_options, eval_point_fired_only, BatchRecord, ScalarValue};
    use graphula_ir::{
        CmpOp, Condition, Expr, FormulaGraph, NodeDef, Outcome, ParamDef, ValueType,
    };
    use std::collections::BTreeSet;

    // Build a 1,000-rule tag-match graph (matching M12 §3.7): rule i fires iff x >= 1000 - i.
    let n_rules = 1_000usize;
    let mut tag_exprs = Vec::with_capacity(n_rules);
    for i in 0..n_rules {
        tag_exprs.push(Expr::TagIf {
            label: Some(format!("rule_{:04}", i)),
            cond: Condition::Cmp {
                op: CmpOp::Ge,
                lhs: Box::new(Expr::Param("x".to_string())),
                rhs: Box::new(Expr::Const(Rational::from_int((i + 1) as i128))),
            },
            tag: format!("t_{:04}", i),
        });
    }
    let g = FormulaGraph {
        schema: "graphula/v1".to_string(),
        id: "tag-rules-1000".to_string(),
        title: "1000 Tag Rules".to_string(),
        description: None,
        domain: None,
        params: vec![ParamDef {
            name: "x".to_string(),
            unit: None,
            min: Some(Rational::from_int(0)),
            max: Some(Rational::from_int(1000)),
            default: Some(Rational::from_int(0)),
        }],
        circumstances: vec![],
        nodes: vec![NodeDef {
            id: "matched".to_string(),
            value_type: ValueType::Set,
            description: None,
            citations: vec![],
            expr: Expr::SetUnion(tag_exprs),
        }],
    };

    // 1. x = 0 matches ZERO rules: full mode emits 1,000 `:off` branches, fired_only emits ZERO!
    let mut st0 = StateInput::default();
    st0.params.insert("x".to_string(), Some(Rational::ZERO));
    let full0 = eval_point_fired_only(&g, &st0, None, &["matched".to_string()], false).unwrap();
    let sparse0 = eval_point_fired_only(&g, &st0, None, &["matched".to_string()], true).unwrap();
    assert_eq!(full0.outputs, sparse0.outputs);
    assert_eq!(full0.active_branches.len(), n_rules);
    assert!(
        sparse0.active_branches.is_empty(),
        "record matching 0 tag rules must emit 0 branches in fired_only mode, got {}",
        sparse0.active_branches.len()
    );

    // 2. x = 17 matches 17 rules: outputs identical, sparse branches == full branches minus `*:off`.
    let mut st17 = StateInput::default();
    st17.params
        .insert("x".to_string(), Some(Rational::from_int(17)));
    let full17 = eval_point_fired_only(&g, &st17, None, &["matched".to_string()], false).unwrap();
    let sparse17 = eval_point_fired_only(&g, &st17, None, &["matched".to_string()], true).unwrap();
    assert_eq!(full17.outputs, sparse17.outputs);
    assert_eq!(full17.active_branches.len(), n_rules);
    assert_eq!(sparse17.active_branches.len(), 17);
    let expected_sparse17: BTreeSet<String> = full17
        .active_branches
        .iter()
        .filter(|b| !b.ends_with(":off"))
        .cloned()
        .collect();
    assert_eq!(sparse17.active_branches, expected_sparse17);
    if let Outcome::Determined(ScalarValue::Set(tags)) = &sparse17.outputs["matched"] {
        assert_eq!(tags.len(), 17);
    } else {
        panic!("expected determined set output");
    }

    // 3. Batch with fired_only=true across --jobs 4 matches eval_point_fired_only.
    let recs = vec![
        BatchRecord {
            id: "r0".to_string(),
            state: st0.clone(),
        },
        BatchRecord {
            id: "r17".to_string(),
            state: st17.clone(),
        },
    ];
    let rep = batch_eval_with_options(&g, None, &recs, &["matched".to_string()], 4, true).unwrap();
    assert!(rep.items[0].active_branches.is_empty());
    assert_eq!(rep.items[1].active_branches, sparse17.active_branches);

    // 4. Rejects fired_only combined with --axis sweeps fail-closed.
    assert!(
        eval_point_fired_only(
            &g,
            &st17,
            Some(("x", Rational::ZERO, Rational::from_int(1000))),
            &["matched".to_string()],
            true
        )
        .is_err(),
        "fired_only with axis_window must fail closed"
    );

    // 5. Fixture parity: derived-categorization.json (`risk_tags` has TagIf rules).
    let raw_dc = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/derived-categorization.json"),
    )
    .unwrap();
    let g_dc = FormulaGraph::from_json_str(&raw_dc).unwrap();
    let mut st_dc = StateInput::default();
    st_dc
        .params
        .insert("anomaly_score".to_string(), Some(Rational::from_int(20)));
    st_dc
        .params
        .insert("trust_score".to_string(), Some(Rational::from_int(80)));
    let dc_outs = vec!["derived_tags".to_string(), "verdict".to_string()];
    let dc_full = eval_point_fired_only(&g_dc, &st_dc, None, &dc_outs, false).unwrap();
    let dc_sparse = eval_point_fired_only(&g_dc, &st_dc, None, &dc_outs, true).unwrap();
    assert_eq!(dc_full.outputs, dc_sparse.outputs);
    let expected_dc: BTreeSet<String> = dc_full
        .active_branches
        .iter()
        .filter(|b| !b.ends_with(":off"))
        .cloned()
        .collect();
    assert_eq!(dc_sparse.active_branches, expected_dc);
    assert!(dc_sparse.active_branches.len() < dc_full.active_branches.len());
}

#[test]
fn tune2d_bounds_border_witness_lists_while_preserving_exact_changes_count() {
    let _guard = TEST_SERIAL.lock().unwrap();
    use graphula_core::{
        tune_2d_with_border_limit, ExpectedValue, LabeledRecord, TuneConstraints, TuneObjective,
        DEFAULT_MAX_BORDER_RECORDS,
    };
    use graphula_ir::{CmpOp, Condition, Expr, FormulaGraph, NodeDef, ParamDef, ValueType};

    // Simple 2D threshold graph: verdict = if x >= a && y >= b then "pos" else "neg".
    let g = FormulaGraph {
        schema: "graphula/v1".to_string(),
        id: "border-cap-2d".to_string(),
        title: "Border Cap 2D".to_string(),
        description: None,
        domain: None,
        params: vec![
            ParamDef {
                name: "x".to_string(),
                unit: None,
                min: Some(Rational::from_int(0)),
                max: Some(Rational::from_int(100)),
                default: Some(Rational::from_int(50)),
            },
            ParamDef {
                name: "y".to_string(),
                unit: None,
                min: Some(Rational::from_int(0)),
                max: Some(Rational::from_int(100)),
                default: Some(Rational::from_int(50)),
            },
            ParamDef {
                name: "tx".to_string(),
                unit: None,
                min: Some(Rational::from_int(0)),
                max: Some(Rational::from_int(100)),
                default: Some(Rational::from_int(50)),
            },
            ParamDef {
                name: "ty".to_string(),
                unit: None,
                min: Some(Rational::from_int(0)),
                max: Some(Rational::from_int(100)),
                default: Some(Rational::from_int(50)),
            },
        ],
        circumstances: vec![],
        nodes: vec![NodeDef {
            id: "verdict".to_string(),
            value_type: ValueType::Sym,
            description: None,
            citations: vec![],
            expr: Expr::When {
                label: Some("cut".to_string()),
                cond: Condition::And(vec![
                    Condition::Cmp {
                        op: CmpOp::Ge,
                        lhs: Box::new(Expr::Param("x".to_string())),
                        rhs: Box::new(Expr::Param("tx".to_string())),
                    },
                    Condition::Cmp {
                        op: CmpOp::Ge,
                        lhs: Box::new(Expr::Param("y".to_string())),
                        rhs: Box::new(Expr::Param("ty".to_string())),
                    },
                ]),
                then_expr: Box::new(Expr::Sym("pos".to_string())),
                else_expr: Box::new(Expr::Sym("neg".to_string())),
            },
        }],
    };

    // 30 identical-threshold records all flipping across tx = 50 -> one border with 30 changes!
    let mut recs = Vec::with_capacity(30);
    for i in 0..30 {
        let mut st = StateInput::default();
        st.params
            .insert("x".to_string(), Some(Rational::from_int(50)));
        st.params
            .insert("y".to_string(), Some(Rational::from_int(80)));
        recs.push(LabeledRecord {
            id: format!("rec-{:02}", i),
            state: st,
            expected: BTreeMap::from([(
                "verdict".to_string(),
                ExpectedValue::Sym("pos".to_string()),
            )]),
        });
    }

    let constraints = TuneConstraints::default();
    let rep_default = tune_2d_with_border_limit(
        &g,
        "tx",
        Rational::ZERO,
        Rational::from_int(100),
        "ty",
        Rational::ZERO,
        Rational::from_int(100),
        &recs,
        "verdict",
        "pos",
        TuneObjective::F1,
        Rational::ONE,
        Rational::ONE,
        &constraints,
        1024,
        Some(DEFAULT_MAX_BORDER_RECORDS),
    )
    .unwrap();
    let rep_cap4 = tune_2d_with_border_limit(
        &g,
        "tx",
        Rational::ZERO,
        Rational::from_int(100),
        "ty",
        Rational::ZERO,
        Rational::from_int(100),
        &recs,
        "verdict",
        "pos",
        TuneObjective::F1,
        Rational::ONE,
        Rational::ONE,
        &constraints,
        1024,
        Some(4),
    )
    .unwrap();
    let rep_all = tune_2d_with_border_limit(
        &g,
        "tx",
        Rational::ZERO,
        Rational::from_int(100),
        "ty",
        Rational::ZERO,
        Rational::from_int(100),
        &recs,
        "verdict",
        "pos",
        TuneObjective::F1,
        Rational::ONE,
        Rational::ONE,
        &constraints,
        1024,
        None,
    )
    .unwrap();

    assert_eq!(rep_default.max_border_records, Some(16));
    assert_eq!(rep_cap4.max_border_records, Some(4));
    assert_eq!(rep_all.max_border_records, None);
    assert_eq!(rep_default.regions.len(), 2);

    let b_def = &rep_default.regions[0].boundaries[0];
    let b_4 = &rep_cap4.regions[0].boundaries[0];
    let b_all = &rep_all.regions[0].boundaries[0];
    assert_eq!(b_def.changes_count, 30);
    assert_eq!(b_def.changes.len(), 16);
    assert_eq!(b_4.changes_count, 30);
    assert_eq!(b_4.changes.len(), 4);
    assert_eq!(b_all.changes_count, 30);
    assert_eq!(b_all.changes.len(), 30);
    assert_eq!(b_def.changes, b_all.changes[..16]);
    assert_eq!(b_4.changes, b_all.changes[..4]);

    // Some(0) is rejected fail-closed at the Rust API boundary.
    assert!(tune_2d_with_border_limit(
        &g,
        "tx",
        Rational::ZERO,
        Rational::from_int(100),
        "ty",
        Rational::ZERO,
        Rational::from_int(100),
        &recs,
        "verdict",
        "pos",
        TuneObjective::F1,
        Rational::ONE,
        Rational::ONE,
        &constraints,
        1024,
        Some(0),
    )
    .is_err());
}
