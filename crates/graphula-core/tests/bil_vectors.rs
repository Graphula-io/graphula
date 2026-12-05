//! Differential test vectors for the bil reference model (`spec/bil/kernel.bil`).
//!
//! Runs the Rust implementation on a fixed, deterministic, synthetic input set and
//! renders `spec/bil/vectors.bil`: the kernel model followed by `assert` lines that
//! compare the model's output to Rust's. The committed file must equal the generated
//! text. Regenerate with `GRAPHULA_BLESS=1 cargo test -p graphula-core --test bil_vectors`.
//! Check the vectors with `bil run spec/bil/vectors.bil` (bil is optional; see spec/bil/README.md).
//!
//! Rust-side errors (overflow, division by zero) cannot be asserted inside bil, which
//! aborts on a runtime error; they are checked here and rendered as `// rust-err` comments.

use graphula_core::pwa::{build_atoms, pwa_brackets};
use graphula_core::{eval_point, Affine, CellVal, Interval, Pwa, PwaNum, ScalarValue, StateInput};
use graphula_ir::{FormulaGraph, Outcome, Rational, RationalError};
use std::collections::BTreeSet;
use std::fmt::Write as _;

const KERNEL: &str = include_str!("../../../spec/bil/kernel.bil");
const VECTORS_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../spec/bil/vectors.bil");

fn q(n: i128, d: i128) -> Rational {
    Rational::new(n, d).unwrap()
}

fn fits64(x: i128) -> bool {
    x.unsigned_abs() <= i64::MAX as u128
}

/// Non-negative integer as a bil `Rat` expression built from 32-bit chunks.
fn big_unsigned(mut u: u128) -> String {
    if u <= i64::MAX as u128 {
        return format!("rat({}, 1)", u);
    }
    let mut chunks = Vec::new();
    while u > 0 {
        chunks.push((u & 0xFFFF_FFFF) as u64);
        u >>= 32;
    }
    chunks.reverse();
    let mut e = format!("rat({}, 1)", chunks[0]);
    for c in &chunks[1..] {
        e = format!("({} * rat(4294967296, 1) + rat({}, 1))", e, c);
    }
    e
}

fn int_expr(x: i128) -> String {
    if fits64(x) {
        format!("rat({}, 1)", x)
    } else if x < 0 {
        format!("(-{})", big_unsigned(x.unsigned_abs()))
    } else {
        big_unsigned(x as u128)
    }
}

/// A `Rational` as a bil `Rat` expression (exact; big parts are rebuilt from chunks).
fn rx(r: Rational) -> String {
    if fits64(r.num()) && fits64(r.den()) {
        format!("rat({}, {})", r.num(), r.den())
    } else if r.den() == 1 {
        int_expr(r.num())
    } else {
        format!("({} / {})", int_expr(r.num()), int_expr(r.den()))
    }
}

fn show(r: Rational) -> String {
    format!("{}/{}", r.num(), r.den())
}

fn err_name(e: &RationalError) -> &'static str {
    match e {
        RationalError::Overflow => "overflow",
        RationalError::ZeroDenominator => "zero-denominator",
        RationalError::InvalidFormat(_) => "invalid-format",
    }
}

struct Out {
    text: String,
    asserts: usize,
}

impl Out {
    fn line(&mut self, s: &str) {
        self.text.push_str(s);
        self.text.push('\n');
    }
    fn check(&mut self, s: &str) {
        self.asserts += 1;
        self.line(&format!("assert {}", s));
    }
}

fn base_values() -> Vec<Rational> {
    vec![
        q(0, 1),
        q(1, 1),
        q(-1, 1),
        q(1, 2),
        q(-1, 2),
        q(1, 3),
        q(-7, 3),
        q(22, 7),
        q(14600, 1),
        q(-245, 1000),
        q(9_007_199_254_740_993, 1_000_003),
        q(i64::MAX as i128, 1),
        q(1, i64::MAX as i128),
    ]
}

fn huge_values() -> Vec<Rational> {
    let p100: i128 = 1 << 100;
    let p126: i128 = 1 << 126;
    vec![
        q(p100, 1),
        q(-p100, 1),
        q(p100 + 1, (1 << 64) + 13),
        q(p126, 3),
        q(i128::MAX, 1),
        q(-i128::MAX, 1),
        q(1, p100 + 7),
        q(10i128.pow(30) + 7, 10i128.pow(15) + 3),
        q(1, i128::MAX),
    ]
}

fn render_rational(out: &mut Out) {
    out.line("// ---- Rational: normalization (rational.rs Rational::new) ----");
    let news: Vec<(i128, i128)> = vec![
        (2, 4),
        (1, -2),
        (-6, -9),
        (0, 5),
        (0, -5),
        (14600, 100),
        (-245, 1000),
        (i64::MAX as i128, i64::MAX as i128),
        (i64::MAX as i128 - 1, 2),
        (1 << 40, 1 << 20),
        (-12345678901234, 98765),
        (3, 0),
    ];
    for (n, d) in news {
        match Rational::new(n, d) {
            Ok(r) => {
                out.check(&format!("q_new({}, {}) == {}", n, d, rx(r)));
                if n != 0 && n != i64::MIN as i128 {
                    out.check(&format!("q_new_num({}, {}) == {}", n, d, r.num()));
                    out.check(&format!("q_new_den({}, {}) == {}", n, d, r.den()));
                }
            }
            Err(e) => out.line(&format!(
                "// rust-err new({}, {}) -> {}",
                n,
                d,
                err_name(&e)
            )),
        }
    }
    // Overflow on the sign flip: den = i128::MIN with a negative-denominator flip.
    assert_eq!(Rational::new(1, i128::MIN), Err(RationalError::Overflow));
    out.line("// rust-err new(1, i128::MIN) -> overflow (negating the denominator)");

    out.line("// ---- Rational: checked + - * / and comparison ----");
    let mut groups: Vec<(&str, Vec<Rational>)> = vec![("base", base_values())];
    groups.push(("huge", huge_values()));
    for (gname, vals) in &groups {
        out.line(&format!("// group: {}", gname));
        for a in vals {
            for b in vals {
                let (ax, bx) = (rx(*a), rx(*b));
                let ops: [(&str, &str, Result<Rational, RationalError>); 4] = [
                    ("r_add", "+", a.checked_add(*b)),
                    ("r_sub", "-", a.checked_sub(*b)),
                    ("r_mul", "*", a.checked_mul(*b)),
                    ("r_div", "/", a.checked_div(*b)),
                ];
                for (f, sym, res) in ops {
                    match res {
                        Ok(r) => out.check(&format!("{}({}, {}) == {}", f, ax, bx, rx(r))),
                        Err(e) => out.line(&format!(
                            "// rust-err {} {} {} -> {} | {}({}, {})",
                            show(*a),
                            sym,
                            show(*b),
                            err_name(&e),
                            f,
                            ax,
                            bx
                        )),
                    }
                }
                let c = match a.cmp(b) {
                    std::cmp::Ordering::Less => -1,
                    std::cmp::Ordering::Equal => 0,
                    std::cmp::Ordering::Greater => 1,
                };
                out.check(&format!("r_cmp({}, {}) == {}", ax, bx, c));
            }
        }
    }
    // Pinned error cases (documented, asserted here).
    assert_eq!(
        Rational::from_int(i128::MAX).checked_add(Rational::ONE),
        Err(RationalError::Overflow)
    );
    assert_eq!(
        Rational::ONE.checked_div(Rational::ZERO),
        Err(RationalError::ZeroDenominator)
    );
    // Unary ops and the three-way sign.
    for a in base_values().into_iter().chain(huge_values()) {
        let ax = rx(a);
        out.check(&format!(
            "r_neg({}) == {}",
            ax,
            rx(a.checked_neg().unwrap())
        ));
        out.check(&format!(
            "r_abs({}) == {}",
            ax,
            rx(a.checked_abs().unwrap())
        ));
        let s = if a.is_zero() {
            0
        } else if a.is_positive() {
            1
        } else {
            -1
        };
        out.check(&format!("r_sign({}) == {}", ax, s));
    }
}

fn render_interval(out: &mut Out) {
    out.line("// ---- Interval::contains (pwa.rs Interval) ----");
    let ends = [q(-5, 1), q(0, 1), q(1, 3), q(7, 2), q(1 << 100, 1)];
    for (i, lo) in ends.iter().enumerate() {
        for hi in &ends[i..] {
            let mut probes: BTreeSet<Rational> = BTreeSet::new();
            for p in [*lo, *hi] {
                probes.insert(p);
                probes.insert(p.checked_add(q(-1, 7)).unwrap());
                probes.insert(p.checked_add(q(1, 7)).unwrap());
            }
            probes.insert(lo.checked_add(*hi).unwrap().checked_div(q(2, 1)).unwrap());
            for (li, hi_i) in [(true, true), (true, false), (false, true), (false, false)] {
                let iv = Interval {
                    lo: *lo,
                    lo_inc: li,
                    hi: *hi,
                    hi_inc: hi_i,
                };
                for x in &probes {
                    out.check(&format!(
                        "iv_contains({}, {}, {}, {}, {}) == {}",
                        rx(*lo),
                        li,
                        rx(*hi),
                        hi_i,
                        rx(*x),
                        iv.contains(*x)
                    ));
                }
            }
        }
    }
    let m = Interval::closed(q(-3, 1), q(8, 1))
        .unwrap()
        .midpoint()
        .unwrap();
    out.check(&format!(
        "midpoint({}, {}) == {}",
        rx(q(-3, 1)),
        rx(q(8, 1)),
        rx(m)
    ));
    let m = Interval::closed(q(1, 3), q(1, 2))
        .unwrap()
        .midpoint()
        .unwrap();
    out.check(&format!(
        "midpoint({}, {}) == {}",
        rx(q(1, 3)),
        rx(q(1, 2)),
        rx(m)
    ));
}

fn render_affine(out: &mut Out) {
    out.line("// ---- Affine::eval (pwa.rs Affine) ----");
    let slopes = [q(0, 1), q(1, 1), q(-2, 1), q(3, 7), q(1 << 60, 1)];
    let ints = [q(0, 1), q(-5, 1), q(1, 2), q(1 << 100, 1)];
    let xs = [q(0, 1), q(-3, 1), q(5, 3), q(1 << 50, 1), q(1 << 70, 1)];
    for s in slopes {
        for i in ints {
            for x in xs {
                let a = Affine {
                    slope: s,
                    intercept: i,
                };
                match a.eval(x) {
                    Ok(v) => out.check(&format!(
                        "aff_eval({}, {}, {}) == {}",
                        rx(s),
                        rx(i),
                        rx(x),
                        rx(v)
                    )),
                    Err(_) => out.line(&format!(
                        "// rust-err affine {} * {} + {} -> overflow",
                        show(s),
                        show(x),
                        show(i)
                    )),
                }
            }
        }
    }
    // Error pin: slope * x overflows.
    assert!(Affine {
        slope: q(1 << 100, 1),
        intercept: q(0, 1)
    }
    .eval(q(1 << 100, 1))
    .is_err());
    out.line("// rust-err affine 2^100 * 2^100 + 0 -> overflow (slope * x)");
}

fn first_match_graph(c: [&str; 3], v: [&str; 3], d: &str) -> FormulaGraph {
    let json = format!(
        r#"{{
        "schema": "graphula/v1", "id": "bil-first-match", "title": "synthetic first_match",
        "params": [{{"name": "x", "min": "-1000", "max": "1000", "default": "0"}}],
        "nodes": [{{
            "id": "fm",
            "expr": {{
                "op": "first_match",
                "cases": [
                    {{"name": "c0", "cond": {{"op": "cmp", "cmp": "<",  "lhs": {{"op": "param", "name": "x"}}, "rhs": {{"op": "const", "value": "{}"}}}}, "then": {{"op": "const", "value": "{}"}}}},
                    {{"name": "c1", "cond": {{"op": "cmp", "cmp": "==", "lhs": {{"op": "param", "name": "x"}}, "rhs": {{"op": "const", "value": "{}"}}}}, "then": {{"op": "const", "value": "{}"}}}},
                    {{"name": "c2", "cond": {{"op": "cmp", "cmp": ">=", "lhs": {{"op": "param", "name": "x"}}, "rhs": {{"op": "const", "value": "{}"}}}}, "then": {{"op": "const", "value": "{}"}}}}
                ],
                "default": {{"op": "const", "value": "{}"}}
            }}
        }}]
    }}"#,
        c[0], v[0], c[1], v[1], c[2], v[2], d
    );
    FormulaGraph::from_json_str(&json).unwrap()
}

fn render_first_match(out: &mut Out) {
    out.line("// ---- first_match (engine.rs eval_first_match): cases x<c0, x==c1, x>=c2 ----");
    let configs: [([&str; 3], [&str; 3], &str); 3] = [
        (["-10", "5", "20"], ["1", "2", "3"], "9"),
        (["0", "0", "0"], ["-1/2", "7/3", "100"], "-9"),
        (["-5/3", "7/2", "7/2"], ["10", "20", "30"], "0"),
    ];
    let xs = [
        "-1000", "-11", "-10", "-9", "-5/3", "-1", "0", "1/2", "5", "7/2", "19", "20", "21", "1000",
    ];
    for (c, v, d) in configs {
        let graph = first_match_graph(c, v, d);
        let (cs, vs, dd) = (
            c.map(|s| Rational::parse_exact(s).unwrap()),
            v.map(|s| Rational::parse_exact(s).unwrap()),
            Rational::parse_exact(d).unwrap(),
        );
        for xs_ in xs {
            let x = Rational::parse_exact(xs_).unwrap();
            let mut st = StateInput::default();
            st.params.insert("x".to_string(), Some(x));
            let outs = ["fm".to_string()];
            let pe = eval_point(&graph, &st, None, &outs).unwrap();
            let sweep =
                eval_point(&graph, &st, Some(("x", q(-1000, 1), q(1000, 1))), &outs).unwrap();
            let got = match &pe.outputs["fm"] {
                Outcome::Determined(ScalarValue::Num(r)) => *r,
                other => panic!("unexpected outcome {:?}", other),
            };
            // The 1D sweep (interval splitting) must agree with pointwise evaluation.
            assert_eq!(pe.outputs, sweep.outputs, "sweep vs point at x={}", xs_);
            let g = format!(
                "{} < {}, {}, {} == {}, {}, {} >= {}, {}, {}",
                rx(x),
                rx(cs[0]),
                rx(vs[0]),
                rx(x),
                rx(cs[1]),
                rx(vs[1]),
                rx(x),
                rx(cs[2]),
                rx(vs[2]),
                rx(dd)
            );
            out.check(&format!("fm3({}) == {}", g, rx(got)));
            out.check(&format!("fm3_loop({}) == {}", g, rx(got)));
        }
    }
}

fn render_atoms(out: &mut Out) {
    out.line("// ---- build_atoms / 1D interval splitting (pwa.rs build_atoms) ----");
    // (lo, hi, extra breakpoints incl. ones outside the domain that must be dropped)
    let cases: [(Rational, Rational, Vec<Rational>); 4] = [
        (q(0, 1), q(10, 1), vec![q(4, 1)]),
        (q(-3, 2), q(7, 3), vec![q(0, 1), q(-9, 1), q(100, 1)]),
        (q(0, 1), q(1, 1), vec![q(1, 3), q(1, 3), q(0, 1), q(1, 1)]),
        (q(-(1 << 90), 1), q(1 << 90, 1), vec![q(0, 1)]),
    ];
    for (lo, hi, extra) in cases {
        let mut pts: BTreeSet<Rational> = extra.into_iter().collect();
        pts.insert(lo);
        pts.insert(hi);
        let atoms = build_atoms(pts.clone(), lo, hi);
        let inner: Vec<Rational> = pts
            .iter()
            .copied()
            .filter(|p| *p >= lo && *p <= hi)
            .collect();
        assert_eq!(atoms.len(), 2 * inner.len() - 1, "atom count");
        // Probes: every breakpoint, midpoints, and points outside the domain.
        let mut probes: BTreeSet<Rational> = inner.iter().copied().collect();
        for w in inner.windows(2) {
            probes.insert(
                w[0].checked_add(w[1])
                    .unwrap()
                    .checked_div(q(2, 1))
                    .unwrap(),
            );
        }
        probes.insert(lo.checked_sub(q(1, 5)).unwrap());
        probes.insert(hi.checked_add(q(1, 5)).unwrap());
        for x in &probes {
            let hits = atoms.iter().filter(|a| a.contains(*x)).count();
            let in_dom = *x >= lo && *x <= hi;
            assert_eq!(hits, usize::from(in_dom), "exactly one atom iff in domain");
            for a in &atoms {
                out.check(&format!(
                    "iv_contains({}, {}, {}, {}, {}) == {}",
                    rx(a.lo),
                    a.lo_inc,
                    rx(a.hi),
                    a.hi_inc,
                    rx(*x),
                    a.contains(*x)
                ));
            }
            if inner.len() == 3 {
                out.check(&format!(
                    "atoms_partition3({}, {}, {}, {}) == {}",
                    rx(inner[0]),
                    rx(inner[1]),
                    rx(inner[2]),
                    rx(*x),
                    hits == 1
                ));
            }
        }
        if inner.len() == 2 {
            out.line("// (two breakpoints: one point, one open interval, one point)");
        }
        out.check(&format!(
            "keep_point({}, {}, {}) == true",
            rx(inner[0]),
            rx(lo),
            rx(hi)
        ));
    }
}

fn bracket_tiers(c1: Rational, c2: Rational) -> Vec<(Option<Rational>, Rational, Option<String>)> {
    vec![
        (Some(c1), q(1, 10), None),
        (Some(c2), q(1, 5), None),
        (None, q(3, 10), None),
    ]
}

fn render_brackets(out: &mut Out) {
    out.line("// ---- pwa_brackets (pwa.rs pwa_brackets) vs bracket3 (rates 1/10, 1/5, 3/10) ----");
    let caps: [(Rational, Rational); 3] = [
        (q(1000, 1), q(5000, 1)),
        (q(7, 3), q(11, 2)),
        (q(1 << 60, 1), q(1 << 62, 1)),
    ];
    // Input affine u = s*x + i over the sweep domain [lo, hi].
    let inputs: [(Rational, Rational, Rational, Rational); 4] = [
        (q(1, 1), q(0, 1), q(-100, 1), q(10_000, 1)),
        (q(2, 1), q(-5, 1), q(-10, 1), q(4000, 1)),
        (q(-1, 1), q(300, 1), q(0, 1), q(900, 1)),
        (q(0, 1), q(1500, 1), q(0, 1), q(10, 1)),
    ];
    for (c1, c2) in caps {
        for (s, i, lo, hi) in inputs {
            let aff = Affine {
                slope: s,
                intercept: i,
            };
            let input: PwaNum =
                Pwa::constant_over(lo, hi, CellVal::new(Outcome::Determined(aff))).unwrap();
            let res = pwa_brackets(None, &input, &bracket_tiers(c1, c2));
            let res = match res {
                Ok(p) => p,
                Err(e) => {
                    out.line(&format!(
                        "// rust-err brackets caps {}, {} input {}x+{} -> {}",
                        show(c1),
                        show(c2),
                        show(s),
                        show(i),
                        e
                    ));
                    continue;
                }
            };
            // Coverage: the output segments partition [lo, hi] (no gaps, no overlaps).
            for w in res.segments.windows(2) {
                assert_eq!(w[0].interval.hi, w[1].interval.lo);
                assert!(w[0].interval.hi_inc != w[1].interval.lo_inc);
            }
            assert_eq!(res.segments.first().unwrap().interval.lo, lo);
            assert_eq!(res.segments.last().unwrap().interval.hi, hi);
            for seg in &res.segments {
                let out_aff = match &seg.value.outcome {
                    Outcome::Determined(a) => *a,
                    other => panic!("unexpected outcome {:?}", other),
                };
                let mut probes: Vec<Rational> = Vec::new();
                if seg.interval.lo_inc {
                    probes.push(seg.interval.lo);
                }
                if seg.interval.hi_inc {
                    probes.push(seg.interval.hi);
                }
                if !seg.interval.is_point() {
                    probes.push(seg.interval.midpoint().unwrap());
                }
                for x in probes {
                    assert!(seg.interval.contains(x));
                    let want = out_aff.eval(x).unwrap();
                    // The model maps the input affine to u, then the bracket function.
                    out.check(&format!(
                        "bracket3(aff_eval({}, {}, {}), {}, {}) == {}",
                        rx(s),
                        rx(i),
                        rx(x),
                        rx(c1),
                        rx(c2),
                        rx(want)
                    ));
                }
            }
        }
    }
    // Near-overflow pin: a cap so large that tier accumulation overflows is an error.
    let big = Some(Rational::from_int(i128::MAX / 2));
    let input: PwaNum = Pwa::constant_over(
        q(0, 1),
        q(10, 1),
        CellVal::new(Outcome::Determined(Affine::identity())),
    )
    .unwrap();
    let tiers = vec![
        (big, q(i128::MAX / 4, 1), None),
        (Some(Rational::from_int(i128::MAX)), q(3, 1), None),
        (None, q(1, 1), None),
    ];
    assert!(pwa_brackets(None, &input, &tiers).is_err());
    out.line("// rust-err brackets with caps near i128::MAX and a huge rate -> overflow");
}

fn generate() -> String {
    let mut out = Out {
        text: String::new(),
        asserts: 0,
    };
    render_rational(&mut out);
    render_interval(&mut out);
    render_affine(&mut out);
    render_first_match(&mut out);
    render_atoms(&mut out);
    render_brackets(&mut out);
    let mut doc = String::new();
    doc.push_str("// GENERATED by crates/graphula-core/tests/bil_vectors.rs; do not edit.\n");
    doc.push_str(
        "// Regenerate: GRAPHULA_BLESS=1 cargo test -p graphula-core --test bil_vectors\n",
    );
    doc.push_str("// Run:        bil run spec/bil/vectors.bil\n");
    let _ = writeln!(doc, "// Assertions: {}", out.asserts);
    doc.push_str(
        "// Synthetic inputs only. Lines starting `// rust-err` are cases where the Rust\n",
    );
    doc.push_str("// implementation returns an error; they are asserted in the Rust test.\n");
    doc.push_str("//\n// ===== kernel (verbatim spec/bil/kernel.bil) =====\n");
    doc.push_str(KERNEL);
    if !KERNEL.ends_with('\n') {
        doc.push('\n');
    }
    doc.push_str("// ===== vectors =====\n");
    doc.push_str(&out.text);
    doc
}

#[test]
fn bil_vectors_match_committed_file() {
    let generated = generate();
    if std::env::var("GRAPHULA_BLESS").as_deref() == Ok("1") {
        std::fs::write(VECTORS_PATH, &generated).expect("write spec/bil/vectors.bil");
        return;
    }
    let committed = std::fs::read_to_string(VECTORS_PATH).unwrap_or_default();
    if committed != generated {
        let first = committed
            .lines()
            .zip(generated.lines())
            .position(|(a, b)| a != b)
            .map(|i| i + 1)
            .unwrap_or_else(|| committed.lines().count().min(generated.lines().count()) + 1);
        panic!(
            "spec/bil/vectors.bil is out of date (first difference at line {}). \
             Regenerate with: GRAPHULA_BLESS=1 cargo test -p graphula-core --test bil_vectors",
            first
        );
    }
}
