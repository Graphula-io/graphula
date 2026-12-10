//! Seeded generator of `graphula/v1` formula graphs, sweep windows and states.
//!
//! A graph is produced as JSON text and then parsed and validated by the real IR code, so a
//! generated case also exercises the parser, and the text is the reproduction when a case fails.
//!
//! The generator tracks, for every numeric expression, whether it depends on a swept parameter.
//! It uses that to keep products affine along the sweep, which the regime engine requires, and to
//! add one deliberately non-affine node to a fixed share of cases.

use std::collections::BTreeMap;

use graphula_core::{ExpectedValue, LabeledRecord, StateInput, TuneConstraints, TuneObjective};
use graphula_ir::{FormulaGraph, Rational};

use super::rng::Rng;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ty {
    Num,
    Sym,
    Set,
}

/// A generated expression or condition: its JSON text, and whether it depends on a swept parameter.
struct Piece {
    json: String,
    dep: bool,
}

pub struct Case {
    pub seed: u64,
    /// The graph as `graphula/v1` JSON. This is what a failing run dumps.
    pub json: String,
    pub graph: FormulaGraph,
    pub axis: String,
    pub lo: Rational,
    pub hi: Rational,
    /// Every parameter and circumstance is explicit, so no default is ever consulted.
    pub state: StateInput,
    /// Every node of `graph`. All of them are affine along the sweep.
    pub outputs: Vec<String>,
    /// In a non-affine case: the same graph with one more node that multiplies the swept parameter
    /// by itself, as JSON and parsed. The regime engine evaluates every node of a graph, so this
    /// variant must be refused whichever outputs are requested.
    pub non_affine: Option<(String, FormulaGraph)>,
    /// How many times each operator was generated.
    pub ops: BTreeMap<&'static str, usize>,
}

const SYMS: [&str; 4] = ["low", "mid", "high", "none"];
const TAGS: [&str; 4] = ["t1", "t2", "t3", "t4"];
const CIRC_VALUES: [&str; 3] = ["a", "b", "c"];
const DENS: [i64; 6] = [1, 2, 4, 5, 10, 100];
const CMPS: [&str; 5] = ["<", "<=", "==", ">=", ">"];
const MAX_DEPTH: u32 = 4;

struct Builder<'r> {
    rng: &'r mut Rng,
    swept: Vec<String>,
    params: Vec<String>,
    circumstances: Vec<String>,
    /// Earlier nodes: id, type, depends on a swept parameter.
    nodes: Vec<(String, Ty, bool)>,
    ops: BTreeMap<&'static str, usize>,
    labels: usize,
    /// When set, the constant side of a comparison is drawn from this range, so that thresholds
    /// fall inside the swept box. The 1D generator leaves it unset.
    threshold_range: Option<(i64, i64)>,
    /// When set, a tuned verdict yields this label on about half of its branches, so that the
    /// thresholds separate the positive class from the rest. Only the 2D tuning generator sets it.
    positive_hint: Option<String>,
}

fn q(s: &str) -> String {
    format!("\"{}\"", s)
}

fn list(items: &[String]) -> String {
    format!("[{}]", items.join(","))
}

impl<'r> Builder<'r> {
    fn count(&mut self, op: &'static str) {
        *self.ops.entry(op).or_insert(0) += 1;
    }

    /// A small exact rational in `[lo, hi]` with a denominator from `DENS`.
    fn rational(&mut self, lo: i64, hi: i64) -> Rational {
        let den = *self.rng.pick(&DENS);
        let num = self.rng.range(lo * den, hi * den);
        Rational::new(num as i128, den as i128).expect("non-zero denominator")
    }

    fn rat(&mut self, lo: i64, hi: i64) -> String {
        q(&self.rational(lo, hi).to_exact_string())
    }

    fn label(&mut self) -> String {
        if self.rng.chance(1, 2) {
            self.labels += 1;
            format!("\"label\":\"L{}\",", self.labels)
        } else {
            String::new()
        }
    }

    fn refs_of(&self, ty: Ty) -> Vec<(String, bool)> {
        self.nodes
            .iter()
            .filter(|(_, t, _)| *t == ty)
            .map(|(id, _, dep)| (id.clone(), *dep))
            .collect()
    }

    fn reference(&mut self, ty: Ty) -> Option<Piece> {
        let candidates = self.refs_of(ty);
        if candidates.is_empty() {
            return None;
        }
        let (id, dep) = self.rng.pick(&candidates).clone();
        self.count("ref");
        Some(Piece {
            json: format!("{{\"op\":\"ref\",\"node\":{}}}", q(&id)),
            dep,
        })
    }

    fn constant(&mut self) -> Piece {
        self.count("const");
        Piece {
            json: format!("{{\"op\":\"const\",\"value\":{}}}", self.rat(-20, 120)),
            dep: false,
        }
    }

    /// The constant side of a comparison.
    fn threshold(&mut self) -> Piece {
        match self.threshold_range {
            None => self.constant(),
            Some((lo, hi)) => {
                self.count("const");
                Piece {
                    json: format!("{{\"op\":\"const\",\"value\":{}}}", self.rat(lo, hi)),
                    dep: false,
                }
            }
        }
    }

    fn param(&mut self) -> Piece {
        // The swept parameters are drawn more often than the fixed ones.
        let name = if self.rng.chance(2, 3) {
            self.rng.pick(&self.swept.clone()).clone()
        } else {
            self.rng.pick(&self.params.clone()).clone()
        };
        self.count("param");
        Piece {
            dep: self.swept.contains(&name),
            json: format!("{{\"op\":\"param\",\"name\":{}}}", q(&name)),
        }
    }

    fn num_leaf(&mut self) -> Piece {
        match self.rng.below(7) {
            0 | 1 => self.constant(),
            2..=4 => self.param(),
            _ => match self.reference(Ty::Num) {
                Some(p) => p,
                None => self.param(),
            },
        }
    }

    fn num(&mut self, depth: u32) -> Piece {
        if depth == 0 {
            return self.num_leaf();
        }
        let d = depth - 1;
        match self.rng.below(18) {
            0..=2 => self.num_leaf(),
            3 | 4 => self.binary("add", d),
            5 | 6 => self.binary("sub", d),
            7 | 8 => {
                let inner = self.num(d);
                self.count("scale");
                Piece {
                    json: format!(
                        "{{\"op\":\"scale\",\"factor\":{},\"expr\":{}}}",
                        self.rat(-3, 3),
                        inner.json
                    ),
                    dep: inner.dep,
                }
            }
            9 => {
                // A product stays affine along the sweep only if one side is constant in it.
                let l = self.num(d);
                let r = if l.dep { self.constant() } else { self.num(d) };
                self.count("mul");
                Piece {
                    json: format!("{{\"op\":\"mul\",\"lhs\":{},\"rhs\":{}}}", l.json, r.json),
                    dep: l.dep || r.dep,
                }
            }
            10 => self.nary("min", d),
            11 => self.nary("max", d),
            12 => {
                let inner = self.num(d);
                let a = self.rational(-20, 120);
                let b = self.rational(-20, 120);
                let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                self.count("clamp");
                Piece {
                    json: format!(
                        "{{\"op\":\"clamp\",\"expr\":{},\"min\":{},\"max\":{}}}",
                        inner.json,
                        q(&lo.to_exact_string()),
                        q(&hi.to_exact_string())
                    ),
                    dep: inner.dep,
                }
            }
            13 | 14 => self.when(Ty::Num, d),
            15 => self.first_match(Ty::Num, d),
            16 => self.brackets(d),
            _ => self.phaseout(d),
        }
    }

    fn binary(&mut self, op: &'static str, d: u32) -> Piece {
        let l = self.num(d);
        let r = self.num(d);
        self.count(op);
        Piece {
            json: format!("{{\"op\":{},\"lhs\":{},\"rhs\":{}}}", q(op), l.json, r.json),
            dep: l.dep || r.dep,
        }
    }

    fn nary(&mut self, op: &'static str, d: u32) -> Piece {
        let n = self.rng.range(2, 3);
        let args: Vec<Piece> = (0..n).map(|_| self.num(d)).collect();
        self.count(op);
        Piece {
            dep: args.iter().any(|a| a.dep),
            json: format!(
                "{{\"op\":{},\"args\":{}}}",
                q(op),
                list(&args.into_iter().map(|a| a.json).collect::<Vec<_>>())
            ),
        }
    }

    fn brackets(&mut self, d: u32) -> Piece {
        let input = self.num(d);
        let n = self.rng.range(1, 3);
        let mut cap = Rational::ZERO;
        let mut tiers = Vec::new();
        for i in 0..n {
            let rate = Rational::new(self.rng.range(0, 10) as i128, 20).expect("rate");
            let open = i == n - 1 && self.rng.chance(2, 3);
            let up_to = if open {
                "null".to_string()
            } else {
                let step = self.rational(1, 40);
                cap = cap.checked_add(step).expect("small cap");
                q(&cap.to_exact_string())
            };
            tiers.push(format!(
                "{{\"up_to\":{},\"rate\":{}}}",
                up_to,
                q(&rate.to_exact_string())
            ));
        }
        self.count("brackets");
        let label = self.label();
        Piece {
            json: format!(
                "{{\"op\":\"brackets\",{}\"input\":{},\"tiers\":{}}}",
                label,
                input.json,
                list(&tiers)
            ),
            dep: input.dep,
        }
    }

    fn phaseout(&mut self, d: u32) -> Piece {
        let metric = self.num(d);
        // base * fraction(metric) stays affine only if one of the two is constant along the sweep.
        let base = if metric.dep {
            self.constant()
        } else {
            self.num(d)
        };
        let start = self.rational(-20, 100);
        let end = start
            .checked_add(self.rational(1, 40))
            .expect("small phase-out end");
        self.count("linear_phaseout");
        let label = self.label();
        Piece {
            json: format!(
                "{{\"op\":\"linear_phaseout\",{}\"base\":{},\"metric\":{},\"start\":{},\"end\":{}}}",
                label,
                base.json,
                metric.json,
                q(&start.to_exact_string()),
                q(&end.to_exact_string())
            ),
            dep: base.dep || metric.dep,
        }
    }

    fn sym(&mut self, depth: u32) -> Piece {
        let leaf = depth == 0 || self.rng.chance(2, 7);
        if leaf {
            if self.rng.chance(1, 3) {
                if let Some(p) = self.reference(Ty::Sym) {
                    return p;
                }
            }
            self.count("sym");
            let value = *self.rng.pick(&SYMS);
            return Piece {
                json: format!("{{\"op\":\"sym\",\"value\":{}}}", q(value)),
                dep: false,
            };
        }
        if self.rng.chance(3, 5) {
            self.when(Ty::Sym, depth - 1)
        } else {
            self.first_match(Ty::Sym, depth - 1)
        }
    }

    fn subset(&mut self, universe: &[&str], allow_empty: bool) -> Vec<String> {
        let mut out: Vec<String> = universe
            .iter()
            .filter(|_| self.rng.chance(1, 2))
            .map(|s| q(s))
            .collect();
        if out.is_empty() && !allow_empty {
            out.push(q(self.rng.pick(universe)));
        }
        out
    }

    fn set(&mut self, depth: u32) -> Piece {
        let leaf = depth == 0 || self.rng.chance(2, 9);
        if leaf {
            if self.rng.chance(1, 3) {
                if let Some(p) = self.reference(Ty::Set) {
                    return p;
                }
            }
            self.count("tags");
            let values = self.subset(&TAGS, true);
            return Piece {
                json: format!("{{\"op\":\"tags\",\"values\":{}}}", list(&values)),
                dep: false,
            };
        }
        let d = depth - 1;
        match self.rng.below(9) {
            0..=2 => {
                let c = self.cond(d);
                self.count("tag_if");
                let tag = *self.rng.pick(&TAGS);
                let label = self.label();
                Piece {
                    json: format!(
                        "{{\"op\":\"tag_if\",{}\"cond\":{},\"tag\":{}}}",
                        label,
                        c.json,
                        q(tag)
                    ),
                    dep: c.dep,
                }
            }
            3 | 4 => {
                let n = self.rng.range(2, 3);
                let args: Vec<Piece> = (0..n).map(|_| self.set(d)).collect();
                self.count("set_union");
                Piece {
                    dep: args.iter().any(|a| a.dep),
                    json: format!(
                        "{{\"op\":\"set_union\",\"args\":{}}}",
                        list(&args.into_iter().map(|a| a.json).collect::<Vec<_>>())
                    ),
                }
            }
            5 => {
                let l = self.set(d);
                let r = self.set(d);
                self.count("set_diff");
                Piece {
                    json: format!(
                        "{{\"op\":\"set_diff\",\"lhs\":{},\"rhs\":{}}}",
                        l.json, r.json
                    ),
                    dep: l.dep || r.dep,
                }
            }
            6 | 7 => self.when(Ty::Set, d),
            _ => self.first_match(Ty::Set, d),
        }
    }

    fn typed(&mut self, ty: Ty, depth: u32) -> Piece {
        match ty {
            Ty::Num => self.num(depth),
            Ty::Sym => self.sym(depth),
            Ty::Set => self.set(depth),
        }
    }

    /// A branch of `when` or `first_match`. Now and then it is an explicit `unresolved` or
    /// `outside_scope` leaf, which takes the type of its sibling.
    fn branch(&mut self, ty: Ty, depth: u32) -> Piece {
        match self.rng.below(16) {
            0 => {
                self.count("unresolved");
                Piece {
                    json: "{\"op\":\"unresolved\",\"missing\":\"fact\"}".to_string(),
                    dep: false,
                }
            }
            1 => {
                self.count("outside_scope");
                Piece {
                    json: "{\"op\":\"outside_scope\",\"boundary\":\"limit\"}".to_string(),
                    dep: false,
                }
            }
            _ => self.typed(ty, depth),
        }
    }

    fn when(&mut self, ty: Ty, d: u32) -> Piece {
        let c = self.cond(d);
        let t = self.branch(ty, d);
        let e = self.typed(ty, d);
        self.count("when");
        let label = self.label();
        Piece {
            json: format!(
                "{{\"op\":\"when\",{}\"cond\":{},\"then\":{},\"else\":{}}}",
                label, c.json, t.json, e.json
            ),
            dep: c.dep || t.dep || e.dep,
        }
    }

    fn first_match(&mut self, ty: Ty, d: u32) -> Piece {
        let n = self.rng.range(1, 3);
        let mut dep = false;
        let mut cases = Vec::new();
        for _ in 0..n {
            let c = self.cond(d);
            let t = self.branch(ty, d);
            dep = dep || c.dep || t.dep;
            // Case names are unique across the graph. The engine records an unlabelled case by its
            // bare name, so a name reused in two nodes would make their provenance indistinguishable.
            self.labels += 1;
            cases.push(format!(
                "{{\"name\":\"k{}\",\"cond\":{},\"then\":{}}}",
                self.labels, c.json, t.json
            ));
        }
        let default = self.typed(ty, d);
        self.count("first_match");
        let label = self.label();
        Piece {
            json: format!(
                "{{\"op\":\"first_match\",{}\"cases\":{},\"default\":{}}}",
                label,
                list(&cases),
                default.json
            ),
            dep: dep || default.dep,
        }
    }

    /// A comparison between something a record supplies and the swept parameter, so that each
    /// record changes class at its own position along the sweep.
    fn threshold_cond(&mut self) -> Piece {
        let record_side = if self.rng.chance(3, 4) && self.params.len() > self.swept.len() {
            let fixed: Vec<String> = self
                .params
                .iter()
                .filter(|p| !self.swept.contains(p))
                .cloned()
                .collect();
            let name = self.rng.pick(&fixed).clone();
            self.count("param");
            format!("{{\"op\":\"param\",\"name\":{}}}", q(&name))
        } else {
            self.threshold().json
        };
        let swept = self.rng.pick(&self.swept.clone()).clone();
        self.count("param");
        let mut swept_side = format!("{{\"op\":\"param\",\"name\":{}}}", q(&swept));
        // With two swept parameters, half the thresholds are on a combination of both, so that
        // boundaries are slanted lines and not only axis-parallel ones. This draws nothing when
        // one parameter is swept.
        if self.swept.len() == 2 && self.rng.chance(1, 2) {
            let weights = ["1/2", "1", "2", "-1"];
            let (wa, wb) = (*self.rng.pick(&weights), *self.rng.pick(&weights));
            self.count("param");
            self.count("scale");
            self.count("scale");
            self.count("add");
            swept_side = format!(
                "{{\"op\":\"add\",\"lhs\":{{\"op\":\"scale\",\"factor\":{},\"expr\":{{\"op\":\"param\",\"name\":{}}}}},\"rhs\":{{\"op\":\"scale\",\"factor\":{},\"expr\":{{\"op\":\"param\",\"name\":{}}}}}}}",
                q(wa),
                q(&self.swept[0]),
                q(wb),
                q(&self.swept[1])
            );
        }
        // With two swept parameters an equality is a line of zero area, which the 2D engine does
        // not represent, so a threshold there is always an inequality.
        let cmp = if self.swept.len() == 2 {
            *self.rng.pick(&["<", "<=", ">=", ">"])
        } else {
            *self.rng.pick(&CMPS)
        };
        self.count("cmp");
        let (lhs, rhs) = if self.rng.chance(1, 2) {
            (record_side, swept_side)
        } else {
            (swept_side, record_side)
        };
        Piece {
            json: format!(
                "{{\"op\":\"cmp\",\"cmp\":{},\"lhs\":{},\"rhs\":{}}}",
                q(cmp),
                lhs,
                rhs
            ),
            dep: true,
        }
    }

    /// A verdict that changes along the sweep: a priority chain of thresholds for a symbol, or a
    /// union of threshold-gated tags for a tag set. Some conditions are drawn from the general
    /// generator, so that the other operators still reach a tuned verdict.
    fn tuned_verdict(&mut self, is_set: bool) -> Piece {
        let n = self.rng.range(1, 3);
        let mut conds = Vec::new();
        for _ in 0..n {
            let c = if self.rng.chance(3, 4) {
                self.threshold_cond()
            } else {
                self.cond(2)
            };
            conds.push(c.json);
        }
        if is_set {
            let mut args = Vec::new();
            for c in conds {
                self.count("tag_if");
                let hinted = self.positive_hint.clone();
                let tag: String = match hinted {
                    Some(h) if self.rng.chance(1, 2) => h,
                    _ => self.rng.pick(&TAGS).to_string(),
                };
                let tag = tag.as_str();
                args.push(format!(
                    "{{\"op\":\"tag_if\",\"cond\":{},\"tag\":{}}}",
                    c,
                    q(tag)
                ));
            }
            self.count("set_union");
            Piece {
                json: format!("{{\"op\":\"set_union\",\"args\":{}}}", list(&args)),
                dep: true,
            }
        } else {
            let mut cases = Vec::new();
            for c in conds {
                self.labels += 1;
                let case_name = self.labels;
                let hinted = self.positive_hint.clone();
                let then = match hinted {
                    Some(h) if self.rng.chance(1, 2) => {
                        self.count("sym");
                        Piece {
                            json: format!("{{\"op\":\"sym\",\"value\":{}}}", q(&h)),
                            dep: false,
                        }
                    }
                    _ => self.branch(Ty::Sym, 1),
                };
                cases.push(format!(
                    "{{\"name\":\"k{}\",\"cond\":{},\"then\":{}}}",
                    case_name, c, then.json
                ));
            }
            let default = self.sym(1);
            self.count("first_match");
            Piece {
                json: format!(
                    "{{\"op\":\"first_match\",\"label\":\"verdict\",\"cases\":{},\"default\":{}}}",
                    list(&cases),
                    default.json
                ),
                dep: true,
            }
        }
    }

    fn cond(&mut self, depth: u32) -> Piece {
        let d = depth.saturating_sub(1);
        let has_circ = !self.circumstances.is_empty();
        loop {
            match self.rng.below(16) {
                0..=5 => {
                    let l = self.num(d);
                    // Compare against a constant most of the time, so that thresholds land in the window.
                    let r = if self.rng.chance(2, 3) {
                        self.threshold()
                    } else {
                        self.num(d)
                    };
                    let cmp = *self.rng.pick(&CMPS);
                    self.count("cmp");
                    return Piece {
                        json: format!(
                            "{{\"op\":\"cmp\",\"cmp\":{},\"lhs\":{},\"rhs\":{}}}",
                            q(cmp),
                            l.json,
                            r.json
                        ),
                        dep: l.dep || r.dep,
                    };
                }
                6 => {
                    let e = self.sym(d);
                    let value = *self.rng.pick(&SYMS);
                    self.count("sym_eq");
                    return Piece {
                        json: format!(
                            "{{\"op\":\"sym_eq\",\"expr\":{},\"value\":{}}}",
                            e.json,
                            q(value)
                        ),
                        dep: e.dep,
                    };
                }
                7 => {
                    let e = self.sym(d);
                    let values = self.subset(&SYMS, false);
                    self.count("sym_in");
                    return Piece {
                        json: format!(
                            "{{\"op\":\"sym_in\",\"expr\":{},\"values\":{}}}",
                            e.json,
                            list(&values)
                        ),
                        dep: e.dep,
                    };
                }
                8 => {
                    let e = self.set(d);
                    let tag = *self.rng.pick(&TAGS);
                    self.count("has_tag");
                    return Piece {
                        json: format!(
                            "{{\"op\":\"has_tag\",\"expr\":{},\"tag\":{}}}",
                            e.json,
                            q(tag)
                        ),
                        dep: e.dep,
                    };
                }
                9 if has_circ => {
                    let name = self.rng.pick(&self.circumstances.clone()).clone();
                    let value = *self.rng.pick(&CIRC_VALUES);
                    self.count("circumstance_eq");
                    return Piece {
                        json: format!(
                            "{{\"op\":\"circumstance_eq\",\"name\":{},\"value\":{}}}",
                            q(&name),
                            q(value)
                        ),
                        dep: false,
                    };
                }
                10 if has_circ => {
                    let name = self.rng.pick(&self.circumstances.clone()).clone();
                    let values = self.subset(&CIRC_VALUES, false);
                    self.count("circumstance_in");
                    return Piece {
                        json: format!(
                            "{{\"op\":\"circumstance_in\",\"name\":{},\"values\":{}}}",
                            q(&name),
                            list(&values)
                        ),
                        dep: false,
                    };
                }
                11 => {
                    let name = self.rng.pick(&self.params.clone()).clone();
                    self.count("param_missing");
                    return Piece {
                        json: format!("{{\"op\":\"param_missing\",\"name\":{}}}", q(&name)),
                        dep: false,
                    };
                }
                12 | 13 if depth > 0 => {
                    let op = if self.rng.chance(1, 2) { "and" } else { "or" };
                    let n = self.rng.range(2, 3);
                    let args: Vec<Piece> = (0..n).map(|_| self.cond(d)).collect();
                    self.count(op);
                    return Piece {
                        dep: args.iter().any(|a| a.dep),
                        json: format!(
                            "{{\"op\":{},\"args\":{}}}",
                            q(op),
                            list(&args.into_iter().map(|a| a.json).collect::<Vec<_>>())
                        ),
                    };
                }
                14 if depth > 0 => {
                    let inner = self.cond(d);
                    self.count("not");
                    return Piece {
                        json: format!("{{\"op\":\"not\",\"cond\":{}}}", inner.json),
                        dep: inner.dep,
                    };
                }
                // A draw that does not apply at this depth or to this graph: draw again.
                _ => {}
            }
        }
    }
}

/// One case with a single swept parameter `x`.
pub fn generate_1d(seed: u64) -> Case {
    let mut rng = Rng::new(seed);

    let extra_params = rng.range(0, 2);
    let circ_count = rng.range(0, 2);
    let node_count = rng.range(2, 12);
    let non_affine = rng.chance(1, 8);

    let mut params = vec!["x".to_string()];
    params.extend((1..=extra_params).map(|i| format!("p{}", i)));
    let circumstances: Vec<String> = (1..=circ_count).map(|i| format!("c{}", i)).collect();

    let mut b = Builder {
        rng: &mut rng,
        swept: vec!["x".to_string()],
        params: params.clone(),
        circumstances: circumstances.clone(),
        nodes: Vec::new(),
        ops: BTreeMap::new(),
        labels: 0,
        threshold_range: None,
        positive_hint: None,
    };

    let mut node_json = Vec::new();
    let mut outputs = Vec::new();
    for i in 1..=node_count {
        let ty = match b.rng.below(4) {
            0 | 1 => Ty::Num,
            2 => Ty::Sym,
            _ => Ty::Set,
        };
        let depth = b.rng.range(1, MAX_DEPTH as i64) as u32;
        let piece = b.typed(ty, depth);
        let id = format!("n{}", i);
        node_json.push(format!("{{\"id\":{},\"expr\":{}}}", q(&id), piece.json));
        b.nodes.push((id.clone(), ty, piece.dep));
        outputs.push(id);
    }

    let ops = std::mem::take(&mut b.ops);

    // Window inside the declared range of x, with integer or half-integer ends.
    let lo2 = b.rng.range(0, 120);
    let hi2 = lo2 + b.rng.range(2, 80);
    let lo = Rational::new(lo2 as i128, 2).expect("lo");
    let hi = Rational::new(hi2 as i128, 2).expect("hi");

    let mut state = StateInput::default();
    state.params.insert("x".to_string(), Some(lo));
    for p in params.iter().skip(1) {
        let value = if b.rng.chance(1, 5) {
            None
        } else {
            Some(b.rational(-20, 120))
        };
        state.params.insert(p.clone(), value);
    }
    for c in &circumstances {
        state
            .circumstances
            .insert(c.clone(), b.rng.pick(&CIRC_VALUES).to_string());
    }

    let mut param_json =
        vec!["{\"name\":\"x\",\"min\":\"0\",\"max\":\"100\",\"default\":\"0\"}".to_string()];
    param_json.extend(
        params
            .iter()
            .skip(1)
            .map(|p| format!("{{\"name\":{}}}", q(p))),
    );
    let circ_json: Vec<String> = circumstances
        .iter()
        .map(|c| {
            format!(
                "{{\"name\":{},\"values\":[\"a\",\"b\",\"c\"],\"default\":\"a\"}}",
                q(c)
            )
        })
        .collect();

    let assemble = |nodes: &[String]| {
        format!(
            "{{\"schema\":\"graphula/v1\",\"id\":\"generated-{seed}\",\"title\":\"Generated case {seed}\",\"params\":{},\"circumstances\":{},\"nodes\":{}}}",
            list(&param_json),
            list(&circ_json),
            list(nodes),
            seed = seed
        )
    };
    let parse = |json: &str| {
        let mut graph = FormulaGraph::from_json_str(json).unwrap_or_else(|e| {
            panic!(
                "generator produced unparseable JSON for seed {}: {}",
                seed, e
            )
        });
        graph.validate().unwrap_or_else(|e| {
            panic!(
                "generator produced an invalid graph for seed {}: {}",
                seed, e
            )
        });
        graph
    };

    let json = assemble(&node_json);
    let graph = parse(&json);

    let non_affine = if non_affine {
        let mut with_bad = node_json.clone();
        with_bad.push(
            "{\"id\":\"nonaffine\",\"expr\":{\"op\":\"mul\",\"lhs\":{\"op\":\"param\",\"name\":\"x\"},\"rhs\":{\"op\":\"add\",\"lhs\":{\"op\":\"param\",\"name\":\"x\"},\"rhs\":{\"op\":\"const\",\"value\":\"1\"}}}}"
                .to_string(),
        );
        let bad_json = assemble(&with_bad);
        let bad_graph = parse(&bad_json);
        Some((bad_json, bad_graph))
    } else {
        None
    };

    Case {
        seed,
        json,
        graph,
        axis: "x".to_string(),
        lo,
        hi,
        state,
        outputs,
        non_affine,
        ops,
    }
}

/// One case with two swept parameters, `x` and `y`.
pub struct Case2D {
    pub seed: u64,
    pub json: String,
    pub graph: FormulaGraph,
    pub x_lo: Rational,
    pub x_hi: Rational,
    pub y_lo: Rational,
    pub y_hi: Rational,
    pub state: StateInput,
    pub outputs: Vec<String>,
    pub ops: BTreeMap<&'static str, usize>,
}

/// Graphs for 2D are smaller than for 1D: every comparison can split every cell, and the engine
/// refuses a sweep that exceeds its cell budget.
pub fn generate_2d(seed: u64) -> Case2D {
    let mut rng = Rng::new(seed);

    let extra_params = rng.range(0, 1);
    let circ_count = rng.range(0, 1);
    let node_count = rng.range(2, 8);

    let mut params = vec!["x".to_string(), "y".to_string()];
    params.extend((1..=extra_params).map(|i| format!("p{}", i)));
    let circumstances: Vec<String> = (1..=circ_count).map(|i| format!("c{}", i)).collect();

    // The box comes first, so that comparison thresholds can be drawn inside it.
    let mut window = || {
        let lo = rng.range(0, 60);
        let hi = lo + rng.range(4, 40);
        (lo, hi)
    };
    let (x_lo_i, x_hi_i) = window();
    let (y_lo_i, y_hi_i) = window();
    let (x_lo, x_hi) = (
        Rational::from_int(x_lo_i as i128),
        Rational::from_int(x_hi_i as i128),
    );
    let (y_lo, y_hi) = (
        Rational::from_int(y_lo_i as i128),
        Rational::from_int(y_hi_i as i128),
    );

    let mut b = Builder {
        rng: &mut rng,
        swept: vec!["x".to_string(), "y".to_string()],
        params: params.clone(),
        circumstances: circumstances.clone(),
        nodes: Vec::new(),
        ops: BTreeMap::new(),
        labels: 0,
        threshold_range: Some((x_lo_i.min(y_lo_i), x_hi_i.max(y_hi_i))),
        positive_hint: None,
    };

    let mut node_json = Vec::new();
    let mut outputs = Vec::new();
    for i in 1..=node_count {
        let ty = match b.rng.below(4) {
            0 | 1 => Ty::Num,
            2 => Ty::Sym,
            _ => Ty::Set,
        };
        let depth = b.rng.range(2, MAX_DEPTH as i64) as u32;
        let piece = b.typed(ty, depth);
        let id = format!("n{}", i);
        node_json.push(format!("{{\"id\":{},\"expr\":{}}}", q(&id), piece.json));
        b.nodes.push((id.clone(), ty, piece.dep));
        outputs.push(id);
    }
    let ops = std::mem::take(&mut b.ops);

    let mut state = StateInput::default();
    state.params.insert("x".to_string(), Some(x_lo));
    state.params.insert("y".to_string(), Some(y_lo));
    for p in params.iter().skip(2) {
        let value = if b.rng.chance(1, 5) {
            None
        } else {
            Some(b.rational(-20, 120))
        };
        state.params.insert(p.clone(), value);
    }
    for c in &circumstances {
        state
            .circumstances
            .insert(c.clone(), b.rng.pick(&CIRC_VALUES).to_string());
    }

    let mut param_json = vec![
        "{\"name\":\"x\",\"min\":\"0\",\"max\":\"100\",\"default\":\"0\"}".to_string(),
        "{\"name\":\"y\",\"min\":\"0\",\"max\":\"100\",\"default\":\"0\"}".to_string(),
    ];
    param_json.extend(
        params
            .iter()
            .skip(2)
            .map(|p| format!("{{\"name\":{}}}", q(p))),
    );
    let circ_json: Vec<String> = circumstances
        .iter()
        .map(|c| {
            format!(
                "{{\"name\":{},\"values\":[\"a\",\"b\",\"c\"],\"default\":\"a\"}}",
                q(c)
            )
        })
        .collect();

    let json = format!(
        "{{\"schema\":\"graphula/v1\",\"id\":\"generated-2d-{seed}\",\"title\":\"Generated 2D case {seed}\",\"params\":{},\"circumstances\":{},\"nodes\":{}}}",
        list(&param_json),
        list(&circ_json),
        list(&node_json),
        seed = seed
    );
    let mut graph = FormulaGraph::from_json_str(&json).unwrap_or_else(|e| {
        panic!(
            "generator produced unparseable JSON for seed {}: {}",
            seed, e
        )
    });
    graph.validate().unwrap_or_else(|e| {
        panic!(
            "generator produced an invalid graph for seed {}: {}",
            seed, e
        )
    });

    Case2D {
        seed,
        json,
        graph,
        x_lo,
        x_hi,
        y_lo,
        y_hi,
        state,
        outputs,
        ops,
    }
}

/// One tuning case: a graph whose last node, `verdict`, is categorical; a window for the swept
/// parameter `x`; and a labeled corpus.
pub struct TuneCase {
    pub seed: u64,
    pub json: String,
    pub graph: FormulaGraph,
    pub lo: Rational,
    pub hi: Rational,
    pub records: Vec<LabeledRecord>,
    pub output: String,
    pub positive: String,
    pub objective: TuneObjective,
    pub fp_cost: Rational,
    pub fn_cost: Rational,
    pub constraints: TuneConstraints,
    pub ops: BTreeMap<&'static str, usize>,
}

pub fn generate_tune_1d(seed: u64) -> TuneCase {
    let mut rng = Rng::new(seed);

    let extra_params = rng.range(1, 3);
    let circ_count = rng.range(0, 2);
    let node_count = rng.range(1, 6);
    let lo_i = rng.range(0, 60);
    let hi_i = lo_i + rng.range(4, 40);
    let (lo, hi) = (
        Rational::from_int(lo_i as i128),
        Rational::from_int(hi_i as i128),
    );

    let mut params = vec!["x".to_string()];
    params.extend((1..=extra_params).map(|i| format!("p{}", i)));
    let circumstances: Vec<String> = (1..=circ_count).map(|i| format!("c{}", i)).collect();

    let mut b = Builder {
        rng: &mut rng,
        swept: vec!["x".to_string()],
        params: params.clone(),
        circumstances: circumstances.clone(),
        nodes: Vec::new(),
        ops: BTreeMap::new(),
        labels: 0,
        threshold_range: Some((lo_i, hi_i)),
        positive_hint: None,
    };

    let mut node_json = Vec::new();
    for i in 1..=node_count {
        let ty = match b.rng.below(4) {
            0 | 1 => Ty::Num,
            2 => Ty::Sym,
            _ => Ty::Set,
        };
        let depth = b.rng.range(1, 3) as u32;
        let piece = b.typed(ty, depth);
        let id = format!("n{}", i);
        node_json.push(format!("{{\"id\":{},\"expr\":{}}}", q(&id), piece.json));
        b.nodes.push((id, ty, piece.dep));
    }

    // The verdict: a symbol three times in four, a tag set otherwise.
    let verdict_is_set = b.rng.chance(1, 4);
    // Three verdicts in four are built to change along the sweep; the rest are unconstrained.
    let verdict = if b.rng.chance(3, 4) {
        b.tuned_verdict(verdict_is_set)
    } else {
        let depth = b.rng.range(2, MAX_DEPTH as i64) as u32;
        if verdict_is_set {
            b.set(depth)
        } else {
            b.sym(depth)
        }
    };
    node_json.push(format!("{{\"id\":\"verdict\",\"expr\":{}}}", verdict.json));
    let ops = std::mem::take(&mut b.ops);

    let positive = if verdict_is_set {
        b.rng.pick(&TAGS).to_string()
    } else {
        b.rng.pick(&SYMS).to_string()
    };

    let record_count = b.rng.range(5, 60);
    let mut records = Vec::new();
    for i in 0..record_count {
        let mut state = StateInput::default();
        for p in params.iter().skip(1) {
            let value = if b.rng.chance(1, 8) {
                None
            } else {
                Some(b.rational(lo_i - 10, hi_i + 10))
            };
            state.params.insert(p.clone(), value);
        }
        for c in &circumstances {
            state
                .circumstances
                .insert(c.clone(), b.rng.pick(&CIRC_VALUES).to_string());
        }
        let mut expected = BTreeMap::new();
        // One record in twelve carries no label for the verdict and must be skipped by the tuner.
        if !b.rng.chance(1, 12) {
            let value = if verdict_is_set {
                let tags: std::collections::BTreeSet<String> = TAGS
                    .iter()
                    .filter(|_| b.rng.chance(1, 2))
                    .map(|s| s.to_string())
                    .collect();
                ExpectedValue::Set(tags)
            } else {
                ExpectedValue::Sym(b.rng.pick(&SYMS).to_string())
            };
            expected.insert("verdict".to_string(), value);
        }
        records.push(LabeledRecord {
            id: format!("r{}", i + 1),
            state,
            expected,
        });
    }

    let objective = *b.rng.pick(&[
        TuneObjective::F1,
        TuneObjective::Cost,
        TuneObjective::Recall,
        TuneObjective::Precision,
        TuneObjective::Accuracy,
    ]);
    let fp_cost = Rational::from_int(b.rng.range(0, 5) as i128);
    let fn_cost = Rational::from_int(b.rng.range(0, 5) as i128);
    let fraction = |b: &mut Builder| -> Option<Rational> {
        if b.rng.chance(1, 8) {
            Some(Rational::new(b.rng.range(0, 10) as i128, 10).expect("fraction"))
        } else {
            None
        }
    };
    // Assign fields onto Default::default() so hack/acceptance/m6.sh can also compile this
    // generator against tag v0.1.0, where TuneConstraints predates min_margin.
    #[allow(clippy::field_reassign_with_default)]
    let constraints = {
        let mut c = TuneConstraints::default();
        c.max_fpr = fraction(&mut b);
        c.min_precision = fraction(&mut b);
        c.min_recall = fraction(&mut b);
        c
    };

    let mut param_json =
        vec!["{\"name\":\"x\",\"min\":\"0\",\"max\":\"100\",\"default\":\"0\"}".to_string()];
    param_json.extend(
        params
            .iter()
            .skip(1)
            .map(|p| format!("{{\"name\":{}}}", q(p))),
    );
    let circ_json: Vec<String> = circumstances
        .iter()
        .map(|c| {
            format!(
                "{{\"name\":{},\"values\":[\"a\",\"b\",\"c\"],\"default\":\"a\"}}",
                q(c)
            )
        })
        .collect();
    let json = format!(
        "{{\"schema\":\"graphula/v1\",\"id\":\"generated-tune-{seed}\",\"title\":\"Generated tuning case {seed}\",\"params\":{},\"circumstances\":{},\"nodes\":{}}}",
        list(&param_json),
        list(&circ_json),
        list(&node_json),
        seed = seed
    );
    let mut graph = FormulaGraph::from_json_str(&json).unwrap_or_else(|e| {
        panic!(
            "generator produced unparseable JSON for seed {}: {}",
            seed, e
        )
    });
    graph.validate().unwrap_or_else(|e| {
        panic!(
            "generator produced an invalid graph for seed {}: {}",
            seed, e
        )
    });

    TuneCase {
        seed,
        json,
        graph,
        lo,
        hi,
        records,
        output: "verdict".to_string(),
        positive,
        objective,
        fp_cost,
        fn_cost,
        constraints,
        ops,
    }
}

/// One 2D tuning case: a graph whose last node, `verdict`, is categorical; a box for the swept
/// parameters `x` and `y`; and a small labeled corpus, small because every record can add
/// separating lines and the tuner refuses a sweep that exceeds its cell budget.
pub struct TuneCase2D {
    pub seed: u64,
    pub json: String,
    pub graph: FormulaGraph,
    pub x_lo: Rational,
    pub x_hi: Rational,
    pub y_lo: Rational,
    pub y_hi: Rational,
    pub records: Vec<LabeledRecord>,
    pub output: String,
    pub positive: String,
    pub objective: TuneObjective,
    pub fp_cost: Rational,
    pub fn_cost: Rational,
    pub constraints: TuneConstraints,
    pub ops: BTreeMap<&'static str, usize>,
}

/// The first seed and the case count of the tests that read 2D tuning cases. The seed ranges of
/// the differential tests overlap; their cases differ because each kind of case has its own
/// generator.
pub const TUNE_2D_FIRST_SEED: u64 = 0x6772_6170_6875_6C61 ^ 0x2D7E;
pub const TUNE_2D_CASES: u64 = 200;

/// Seeds whose 2D tuning case has at least one cell with its witness on a locus where the count
/// taken at that witness is not the count of the cell (finding R13).
pub const TUNE_2D_R13_SEEDS: [u64; 2] = [0x6772_6170_6875_42A0, 0x6772_6170_6875_457A];

pub fn generate_tune_2d(seed: u64) -> TuneCase2D {
    let mut rng = Rng::new(seed);

    let extra_params = rng.range(1, 3);
    let circ_count = rng.range(0, 1);
    let node_count = rng.range(0, 3);
    // Both parameters are swept over the same window, and each record's values are drawn inside
    // it, so that a threshold on either parameter cuts the box.
    let range_lo = rng.range(0, 60);
    let range_hi = range_lo + rng.range(8, 40);
    let (x_lo_i, x_hi_i) = (range_lo, range_hi);
    let (y_lo_i, y_hi_i) = (range_lo, range_hi);

    let mut params = vec!["x".to_string(), "y".to_string()];
    params.extend((1..=extra_params).map(|i| format!("p{}", i)));
    let circumstances: Vec<String> = (1..=circ_count).map(|i| format!("c{}", i)).collect();

    let mut b = Builder {
        rng: &mut rng,
        swept: vec!["x".to_string(), "y".to_string()],
        params: params.clone(),
        circumstances: circumstances.clone(),
        nodes: Vec::new(),
        ops: BTreeMap::new(),
        labels: 0,
        threshold_range: Some((range_lo, range_hi)),
        positive_hint: None,
    };

    let mut node_json = Vec::new();
    for i in 1..=node_count {
        let ty = match b.rng.below(4) {
            0 | 1 => Ty::Num,
            2 => Ty::Sym,
            _ => Ty::Set,
        };
        let depth = b.rng.range(1, 2) as u32;
        let piece = b.typed(ty, depth);
        let id = format!("n{}", i);
        node_json.push(format!("{{\"id\":{},\"expr\":{}}}", q(&id), piece.json));
        b.nodes.push((id, ty, piece.dep));
    }

    let verdict_is_set = b.rng.chance(1, 4);
    let positive = if verdict_is_set {
        b.rng.pick(&TAGS).to_string()
    } else {
        b.rng.pick(&SYMS).to_string()
    };
    b.positive_hint = Some(positive.clone());
    let verdict = if b.rng.chance(4, 5) {
        b.tuned_verdict(verdict_is_set)
    } else if verdict_is_set {
        b.set(2)
    } else {
        b.sym(2)
    };
    node_json.push(format!("{{\"id\":\"verdict\",\"expr\":{}}}", verdict.json));
    let ops = std::mem::take(&mut b.ops);

    let record_count = b.rng.range(3, 14);
    let mut records = Vec::new();
    for i in 0..record_count {
        let mut state = StateInput::default();
        for p in params.iter().skip(2) {
            let value = if b.rng.chance(1, 8) {
                None
            } else {
                Some(b.rational(range_lo, range_hi))
            };
            state.params.insert(p.clone(), value);
        }
        for c in &circumstances {
            state
                .circumstances
                .insert(c.clone(), b.rng.pick(&CIRC_VALUES).to_string());
        }
        let mut expected = BTreeMap::new();
        if !b.rng.chance(1, 12) {
            let value = if verdict_is_set {
                let tags: std::collections::BTreeSet<String> = TAGS
                    .iter()
                    .filter(|_| b.rng.chance(1, 2))
                    .map(|s| s.to_string())
                    .collect();
                ExpectedValue::Set(tags)
            } else {
                ExpectedValue::Sym(b.rng.pick(&SYMS).to_string())
            };
            expected.insert("verdict".to_string(), value);
        }
        records.push(LabeledRecord {
            id: format!("r{}", i + 1),
            state,
            expected,
        });
    }

    let objective = *b.rng.pick(&[
        TuneObjective::F1,
        TuneObjective::Cost,
        TuneObjective::Recall,
        TuneObjective::Precision,
        TuneObjective::Accuracy,
    ]);
    let fp_cost = Rational::from_int(b.rng.range(0, 5) as i128);
    let fn_cost = Rational::from_int(b.rng.range(0, 5) as i128);
    let fraction = |b: &mut Builder| -> Option<Rational> {
        if b.rng.chance(1, 8) {
            Some(Rational::new(b.rng.range(0, 10) as i128, 10).expect("fraction"))
        } else {
            None
        }
    };
    // Assign fields onto Default::default() so hack/acceptance/m6.sh can also compile this
    // generator against tag v0.1.0, where TuneConstraints predates min_margin.
    #[allow(clippy::field_reassign_with_default)]
    let constraints = {
        let mut c = TuneConstraints::default();
        c.max_fpr = fraction(&mut b);
        c.min_precision = fraction(&mut b);
        c.min_recall = fraction(&mut b);
        c
    };

    let mut param_json = vec![
        "{\"name\":\"x\",\"min\":\"0\",\"max\":\"100\",\"default\":\"0\"}".to_string(),
        "{\"name\":\"y\",\"min\":\"0\",\"max\":\"100\",\"default\":\"0\"}".to_string(),
    ];
    param_json.extend(
        params
            .iter()
            .skip(2)
            .map(|p| format!("{{\"name\":{}}}", q(p))),
    );
    let circ_json: Vec<String> = circumstances
        .iter()
        .map(|c| {
            format!(
                "{{\"name\":{},\"values\":[\"a\",\"b\",\"c\"],\"default\":\"a\"}}",
                q(c)
            )
        })
        .collect();
    let json = format!(
        "{{\"schema\":\"graphula/v1\",\"id\":\"generated-tune-2d-{seed}\",\"title\":\"Generated 2D tuning case {seed}\",\"params\":{},\"circumstances\":{},\"nodes\":{}}}",
        list(&param_json),
        list(&circ_json),
        list(&node_json),
        seed = seed
    );
    let mut graph = FormulaGraph::from_json_str(&json).unwrap_or_else(|e| {
        panic!(
            "generator produced unparseable JSON for seed {}: {}",
            seed, e
        )
    });
    graph.validate().unwrap_or_else(|e| {
        panic!(
            "generator produced an invalid graph for seed {}: {}",
            seed, e
        )
    });

    TuneCase2D {
        seed,
        json,
        graph,
        x_lo: Rational::from_int(x_lo_i as i128),
        x_hi: Rational::from_int(x_hi_i as i128),
        y_lo: Rational::from_int(y_lo_i as i128),
        y_hi: Rational::from_int(y_hi_i as i128),
        records,
        output: "verdict".to_string(),
        positive,
        objective,
        fp_cost,
        fn_cost,
        constraints,
        ops,
    }
}

/// A 2D tuning case made to stress the arrangement itself: `lines` records, each with one class
/// boundary, the straight line `u*x + v*y = t` across the box `[0, 64] x [0, 64]`. A share of the
/// lines pass through a few common points or through a corner of the box, are vertical,
/// horizontal, parallel to an earlier line or the same as an earlier line. Every line passes
/// through the inside of the box.
pub fn generate_line_arrangement(seed: u64, lines: usize) -> TuneCase2D {
    let mut rng = Rng::new(seed);
    let json = concat!(
        "{\"schema\":\"graphula/v1\",\"id\":\"generated-lines\",\"title\":\"Generated line arrangement\",",
        "\"params\":[{\"name\":\"x\",\"min\":\"0\",\"max\":\"64\"},{\"name\":\"y\",\"min\":\"0\",\"max\":\"64\"},",
        "{\"name\":\"u\"},{\"name\":\"v\"},{\"name\":\"t\"}],\"circumstances\":[],",
        "\"nodes\":[{\"id\":\"verdict\",\"expr\":{\"op\":\"when\",\"cond\":{\"op\":\"cmp\",\"cmp\":\">=\",",
        "\"lhs\":{\"op\":\"add\",\"lhs\":{\"op\":\"mul\",\"lhs\":{\"op\":\"param\",\"name\":\"x\"},\"rhs\":{\"op\":\"param\",\"name\":\"u\"}},",
        "\"rhs\":{\"op\":\"mul\",\"lhs\":{\"op\":\"param\",\"name\":\"y\"},\"rhs\":{\"op\":\"param\",\"name\":\"v\"}}},",
        "\"rhs\":{\"op\":\"param\",\"name\":\"t\"}},",
        "\"then\":{\"op\":\"sym\",\"value\":\"pos\"},\"else\":{\"op\":\"sym\",\"value\":\"neg\"}}}]}"
    )
    .to_string();
    let graph = FormulaGraph::from_json_str(&json)
        .unwrap_or_else(|e| panic!("the line-arrangement graph did not parse: {}", e));

    let int = |n: i64| Rational::from_int(n as i128);
    let half = |n: i64| Rational::new(n as i128, 2).expect("non-zero denominator");
    // A point strictly inside the box, on the half-integer grid.
    let inside = |rng: &mut Rng| (half(rng.range(1, 127)), half(rng.range(1, 127)));
    let pencils = [(int(16), int(16)), (int(32), int(24)), (half(81), half(97))];
    let corners = [
        (int(0), int(0)),
        (int(64), int(0)),
        (int(0), int(64)),
        (int(64), int(64)),
    ];

    // Each line as (u, v, t).
    let mut drawn: Vec<(Rational, Rational, Rational)> = Vec::with_capacity(lines);
    let through = |u: Rational, v: Rational, p: (Rational, Rational)| {
        let t = u
            .checked_mul(p.0)
            .and_then(|a| v.checked_mul(p.1).and_then(|b| a.checked_add(b)))
            .expect("small numbers");
        (u, v, t)
    };
    for _ in 0..lines {
        let slope = |rng: &mut Rng| loop {
            let (u, v) = (rng.range(-5, 5), rng.range(-5, 5));
            if u != 0 || v != 0 {
                return (int(u), int(v));
            }
        };
        let line = match rng.below(10) {
            0..=2 => {
                let (u, v) = slope(&mut rng);
                through(u, v, pencils[rng.below(pencils.len() as u64) as usize])
            }
            3 => {
                // Through a corner and a point inside, so that it enters the box.
                let corner = corners[rng.below(4) as usize];
                let p = inside(&mut rng);
                let dx = p.0.checked_sub(corner.0).expect("small numbers");
                let dy = p.1.checked_sub(corner.1).expect("small numbers");
                through(dy, dx.checked_neg().expect("small numbers"), corner)
            }
            4 => through(int(1), int(0), inside(&mut rng)),
            5 => through(int(0), int(1), inside(&mut rng)),
            6 if !drawn.is_empty() => drawn[rng.below(drawn.len() as u64) as usize],
            7 if !drawn.is_empty() => {
                let (u, v, _) = drawn[rng.below(drawn.len() as u64) as usize];
                through(u, v, inside(&mut rng))
            }
            // x + k*y = t for k = 1, 2, 3: the shears the sweep has to step over.
            8 => through(int(1), int(rng.range(1, 3)), inside(&mut rng)),
            _ => {
                let (u, v) = slope(&mut rng);
                through(u, v, inside(&mut rng))
            }
        };
        drawn.push(line);
    }

    let records: Vec<LabeledRecord> = drawn
        .iter()
        .enumerate()
        .map(|(i, (u, v, t))| {
            let mut state = StateInput::default();
            state.params.insert("u".to_string(), Some(*u));
            state.params.insert("v".to_string(), Some(*v));
            state.params.insert("t".to_string(), Some(*t));
            let label = if rng.chance(1, 2) { "pos" } else { "neg" };
            let mut expected = BTreeMap::new();
            expected.insert("verdict".to_string(), ExpectedValue::Sym(label.to_string()));
            LabeledRecord {
                id: format!("line-{}", i),
                state,
                expected,
            }
        })
        .collect();

    let objective = [
        TuneObjective::F1,
        TuneObjective::Recall,
        TuneObjective::Precision,
        TuneObjective::Accuracy,
        TuneObjective::Cost,
    ][rng.below(5) as usize];
    TuneCase2D {
        seed,
        json,
        graph,
        x_lo: int(0),
        x_hi: int(64),
        y_lo: int(0),
        y_hi: int(64),
        records,
        output: "verdict".to_string(),
        positive: "pos".to_string(),
        objective,
        fp_cost: Rational::ONE,
        fn_cost: Rational::ONE,
        constraints: TuneConstraints::default(),
        ops: BTreeMap::new(),
    }
}

/// An arrangement in which every line separates two classes along part of its length only.
///
/// The lines are those of [`generate_line_arrangement`] for the same seed. Record `i` is positive
/// where it lies on the positive side of line `i` and of line `i + 1`, the last record wrapping
/// round to the first line. Its class boundary is therefore two rays that meet where the two
/// lines cross, and beyond that point each line cuts cells that this record does not tell apart.
/// Such cells belong to one region unless another record changes class between them.
pub fn generate_wedge_arrangement(seed: u64, lines: usize) -> TuneCase2D {
    let base = generate_line_arrangement(seed, lines);
    let half_plane = |u: &str, v: &str, t: &str| {
        format!(
            concat!(
                "{{\"op\":\"cmp\",\"cmp\":\">=\",",
                "\"lhs\":{{\"op\":\"add\",\"lhs\":{{\"op\":\"mul\",\"lhs\":{{\"op\":\"param\",\"name\":\"x\"}},\"rhs\":{{\"op\":\"param\",\"name\":\"{u}\"}}}},",
                "\"rhs\":{{\"op\":\"mul\",\"lhs\":{{\"op\":\"param\",\"name\":\"y\"}},\"rhs\":{{\"op\":\"param\",\"name\":\"{v}\"}}}}}},",
                "\"rhs\":{{\"op\":\"param\",\"name\":\"{t}\"}}}}"
            ),
            u = u,
            v = v,
            t = t
        )
    };
    let json = format!(
        concat!(
            "{{\"schema\":\"graphula/v1\",\"id\":\"generated-wedges\",\"title\":\"Generated wedge arrangement\",",
            "\"params\":[{{\"name\":\"x\",\"min\":\"0\",\"max\":\"64\"}},{{\"name\":\"y\",\"min\":\"0\",\"max\":\"64\"}},",
            "{{\"name\":\"u\"}},{{\"name\":\"v\"}},{{\"name\":\"t\"}},{{\"name\":\"u2\"}},{{\"name\":\"v2\"}},{{\"name\":\"t2\"}}],",
            "\"circumstances\":[],",
            "\"nodes\":[{{\"id\":\"verdict\",\"expr\":{{\"op\":\"when\",\"cond\":{{\"op\":\"and\",\"args\":[{first},{second}]}},",
            "\"then\":{{\"op\":\"sym\",\"value\":\"pos\"}},\"else\":{{\"op\":\"sym\",\"value\":\"neg\"}}}}}}]}}"
        ),
        first = half_plane("u", "v", "t"),
        second = half_plane("u2", "v2", "t2")
    );
    let graph = FormulaGraph::from_json_str(&json)
        .unwrap_or_else(|e| panic!("the wedge-arrangement graph did not parse: {}", e));

    let n = base.records.len();
    let line_of = |i: usize, name: &str| base.records[i % n].state.params[name];
    let records: Vec<LabeledRecord> = base
        .records
        .iter()
        .enumerate()
        .map(|(i, rec)| {
            let mut state = rec.state.clone();
            state.params.insert("u2".to_string(), line_of(i + 1, "u"));
            state.params.insert("v2".to_string(), line_of(i + 1, "v"));
            state.params.insert("t2".to_string(), line_of(i + 1, "t"));
            LabeledRecord {
                id: format!("wedge-{}", i),
                state,
                expected: rec.expected.clone(),
            }
        })
        .collect();

    TuneCase2D {
        json,
        graph,
        records,
        ..base
    }
}

/// A 2D tuning case made so that sums of cell areas are hard: `lines` records whose class
/// boundaries are lines `u*x + v*y = t` with prime coefficients, through points whose coordinates
/// have prime denominators, across the box `[0, 3] x [0, 2]`. The areas of the cells then have
/// large denominators with little in common. Costs are zero and the objective is cost, so every
/// cell is optimal and the plateau is the whole box.
pub fn generate_fine_arrangement(seed: u64, lines: usize) -> TuneCase2D {
    let mut case = generate_line_arrangement(seed, 0);
    let mut rng = Rng::new(seed ^ 0x5EED_F1AE);
    let primes = [2i64, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31];
    let denominators = [7i128, 11, 13, 17, 19, 23];
    let int = |n: i64| Rational::from_int(n as i128);
    case.x_lo = int(0);
    case.x_hi = int(3);
    case.y_lo = int(0);
    case.y_hi = int(2);
    case.records = (0..lines)
        .map(|i| {
            let prime = |rng: &mut Rng| {
                let p = primes[rng.below(primes.len() as u64) as usize];
                if rng.chance(1, 2) {
                    int(p)
                } else {
                    int(-p)
                }
            };
            let (u, v) = (prime(&mut rng), prime(&mut rng));
            // A point strictly inside the box.
            let dx = denominators[rng.below(denominators.len() as u64) as usize];
            let dy = denominators[rng.below(denominators.len() as u64) as usize];
            let px = Rational::new(rng.range(1, 3 * dx as i64 - 1) as i128, dx).expect("non-zero");
            let py = Rational::new(rng.range(1, 2 * dy as i64 - 1) as i128, dy).expect("non-zero");
            let t = u
                .checked_mul(px)
                .and_then(|a| v.checked_mul(py).and_then(|b| a.checked_add(b)))
                .expect("small numbers");
            let mut state = StateInput::default();
            state.params.insert("u".to_string(), Some(u));
            state.params.insert("v".to_string(), Some(v));
            state.params.insert("t".to_string(), Some(t));
            let label = if rng.chance(1, 2) { "pos" } else { "neg" };
            let mut expected = BTreeMap::new();
            expected.insert("verdict".to_string(), ExpectedValue::Sym(label.to_string()));
            LabeledRecord {
                id: format!("line-{}", i),
                state,
                expected,
            }
        })
        .collect();
    case.objective = TuneObjective::Cost;
    case.fp_cost = Rational::ZERO;
    case.fn_cost = Rational::ZERO;
    case
}

/// A generated multi-parameter directional line-search case (`p(t) = origin + t * direction`).
pub struct TuneLineCase {
    pub seed: u64,
    pub json: String,
    pub graph: FormulaGraph,
    pub origin: BTreeMap<String, Rational>,
    pub direction: BTreeMap<String, Rational>,
    pub t_lo: Rational,
    pub t_hi: Rational,
    pub records: Vec<LabeledRecord>,
    pub output: String,
    pub positive: String,
    pub objective: TuneObjective,
    pub fp_cost: Rational,
    pub fn_cost: Rational,
    pub constraints: TuneConstraints,
    /// Optional non-affine variant multiplying two parameters that both have non-zero direction.
    pub non_affine: Option<(String, FormulaGraph)>,
}

/// Generates a jointly affine 2D–4D formula graph, a rational origin `p0`, a non-zero rational
/// direction `d` (with at least two non-zero components when `dim >= 2`), a scalar sweep window
/// `[t_lo, t_hi]`, and a labeled corpus. Also generates a bilinear `non_affine` variant
/// multiplying two simultaneously swept parameters so tests can assert `NonAffineSweep`.
pub fn generate_tune_line(seed: u64) -> TuneLineCase {
    let mut rng = Rng::new(seed ^ 0x4C49_4E45);

    let dim = rng.range(2, 4) as usize;
    let extra_params = rng.range(1, 2) as usize;
    let circ_count = rng.range(0, 1) as usize;
    let node_count = rng.range(0, 3) as usize;

    let range_lo = rng.range(0, 50);
    let range_hi = range_lo + rng.range(10, 40);

    let swept: Vec<String> = (0..dim).map(|i| format!("x{}", i)).collect();
    let mut params = swept.clone();
    params.extend((1..=extra_params).map(|i| format!("p{}", i)));
    let circumstances: Vec<String> = (1..=circ_count).map(|i| format!("c{}", i)).collect();

    let mut b = Builder {
        rng: &mut rng,
        swept: swept.clone(),
        params: params.clone(),
        circumstances: circumstances.clone(),
        nodes: Vec::new(),
        ops: BTreeMap::new(),
        labels: 0,
        threshold_range: Some((range_lo, range_hi)),
        positive_hint: None,
    };

    let mut node_json = Vec::new();
    for i in 1..=node_count {
        let ty = match b.rng.below(4) {
            0 | 1 => Ty::Num,
            2 => Ty::Sym,
            _ => Ty::Set,
        };
        let depth = b.rng.range(1, 2) as u32;
        let piece = b.typed(ty, depth);
        let id = format!("n{}", i);
        node_json.push(format!("{{\"id\":{},\"expr\":{}}}", q(&id), piece.json));
        b.nodes.push((id, ty, piece.dep));
    }

    let verdict_is_set = b.rng.chance(1, 4);
    let positive = if verdict_is_set {
        b.rng.pick(&TAGS).to_string()
    } else {
        b.rng.pick(&SYMS).to_string()
    };
    b.positive_hint = Some(positive.clone());
    let verdict = if b.rng.chance(4, 5) {
        b.tuned_verdict(verdict_is_set)
    } else if verdict_is_set {
        b.set(2)
    } else {
        b.sym(2)
    };
    node_json.push(format!("{{\"id\":\"verdict\",\"expr\":{}}}", verdict.json));

    let record_count = b.rng.range(3, 14);
    let mut records = Vec::new();
    for i in 0..record_count {
        let mut state = StateInput::default();
        for p in params.iter().skip(dim) {
            let value = if b.rng.chance(1, 8) {
                None
            } else {
                Some(b.rational(range_lo, range_hi))
            };
            state.params.insert(p.clone(), value);
        }
        for c in &circumstances {
            state
                .circumstances
                .insert(c.clone(), b.rng.pick(&CIRC_VALUES).to_string());
        }
        let mut expected = BTreeMap::new();
        if !b.rng.chance(1, 12) {
            let value = if verdict_is_set {
                let tags: std::collections::BTreeSet<String> = TAGS
                    .iter()
                    .filter(|_| b.rng.chance(1, 2))
                    .map(|s| s.to_string())
                    .collect();
                ExpectedValue::Set(tags)
            } else {
                ExpectedValue::Sym(b.rng.pick(&SYMS).to_string())
            };
            expected.insert("verdict".to_string(), value);
        }
        records.push(LabeledRecord {
            id: format!("r{}", i + 1),
            state,
            expected,
        });
    }

    let mut origin = BTreeMap::new();
    let mut direction = BTreeMap::new();
    let dir_nums: [i128; 8] = [-3, -2, -1, 1, 2, 3, -5, 5];
    let dir_dens: [i128; 3] = [1, 2, 4];
    for (idx, name) in swept.iter().enumerate() {
        origin.insert(name.clone(), b.rational(range_lo, range_hi));
        // Ensure at least x0 and x1 are active (non-zero), while higher coordinates may be 0 or non-zero.
        let coeff = if idx < 2 || b.rng.chance(2, 3) {
            let n = *b.rng.pick(&dir_nums);
            let d = *b.rng.pick(&dir_dens);
            Rational::new(n, d).expect("non-zero denominator")
        } else {
            Rational::ZERO
        };
        direction.insert(name.clone(), coeff);
    }

    let t_lo_i = b.rng.range(-25, 5);
    let t_hi_i = t_lo_i + b.rng.range(5, 35);
    let t_lo = Rational::from_int(t_lo_i as i128);
    let t_hi = Rational::from_int(t_hi_i as i128);

    let objective = *b.rng.pick(&[
        TuneObjective::F1,
        TuneObjective::Cost,
        TuneObjective::Recall,
        TuneObjective::Precision,
        TuneObjective::Accuracy,
    ]);
    let fp_cost = Rational::from_int(b.rng.range(0, 5) as i128);
    let fn_cost = Rational::from_int(b.rng.range(0, 5) as i128);
    let fraction = |b: &mut Builder| -> Option<Rational> {
        if b.rng.chance(1, 8) {
            Some(Rational::new(b.rng.range(0, 10) as i128, 10).expect("fraction"))
        } else {
            None
        }
    };
    #[allow(clippy::field_reassign_with_default)]
    let constraints = {
        let mut c = TuneConstraints::default();
        c.max_fpr = fraction(&mut b);
        c.min_precision = fraction(&mut b);
        c.min_recall = fraction(&mut b);
        c
    };

    let param_json: Vec<String> = params
        .iter()
        .map(|p| {
            format!(
                "{{\"name\":{},\"min\":\"0\",\"max\":\"100\",\"default\":\"0\"}}",
                q(p)
            )
        })
        .collect();
    let circ_json: Vec<String> = circumstances
        .iter()
        .map(|c| {
            format!(
                "{{\"name\":{},\"values\":[\"a\",\"b\",\"c\"],\"default\":\"a\"}}",
                q(c)
            )
        })
        .collect();
    let build_json = |nodes: &[String]| {
        format!(
            "{{\"schema\":\"graphula/v1\",\"id\":\"gen-line-{}\",\"title\":\"Generated line {}\",\"params\":{},\"circumstances\":{},\"nodes\":{}}}",
            seed,
            seed,
            list(&param_json),
            list(&circ_json),
            list(nodes)
        )
    };
    let json = build_json(&node_json);
    let graph = FormulaGraph::from_json_str(&json).unwrap_or_else(|e| {
        panic!(
            "generated invalid line graph for seed {}: {}\n{}",
            seed, e, json
        )
    });

    // In 1/3 of cases, also build a bilinear variant multiplying x0 * x1 (both active on the line).
    let non_affine = if b.rng.chance(1, 3) {
        let mut bad_nodes = node_json;
        bad_nodes.push(
            "{\"id\":\"bilinear_dead\",\"expr\":{\"op\":\"mul\",\"lhs\":{\"op\":\"param\",\"name\":\"x0\"},\"rhs\":{\"op\":\"param\",\"name\":\"x1\"}}}"
                .to_string(),
        );
        let bad_json = build_json(&bad_nodes);
        let bad_graph = FormulaGraph::from_json_str(&bad_json)
            .unwrap_or_else(|e| panic!("invalid non-affine line graph for seed {}: {}", seed, e));
        Some((bad_json, bad_graph))
    } else {
        None
    };

    TuneLineCase {
        seed,
        json,
        graph,
        origin,
        direction,
        t_lo,
        t_hi,
        records,
        output: "verdict".to_string(),
        positive,
        objective,
        fp_cost,
        fn_cost,
        constraints,
        non_affine,
    }
}
