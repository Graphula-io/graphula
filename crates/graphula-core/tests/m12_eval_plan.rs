//! M12 §3.3 verification: per-record allocation ceiling and 10k-rule graph evaluation parity.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use graphula_core::{parse_batch_jsonl, EvalPlan, EvalScratch, ScalarValue, StateInput};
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
