//! Confusion counts and the metrics derived from them, computed independently of the tuner.
//!
//! The rate definitions and the treatment of constraints are those of
//! `docs/design/m4-calibration-tuning-and-explain.md`. The order in which a defined rate beats an
//! undefined one is the tuner's own (`compare_tune_candidates`), restated here.

use graphula_core::{ScalarValue, TuneCell2D, TuneConstraints, TuneInterval, TuneObjective};
use graphula_ir::{Outcome, Rational};

use super::common::{fail, Failure};

/// The six confusion counts, in the order the tuner reports them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tuple {
    pub tp: usize,
    pub fp: usize,
    pub tn: usize,
    pub fn_count: usize,
    pub unresolved: usize,
    pub outside_scope: usize,
}

impl Tuple {
    pub fn of_interval(iv: &TuneInterval) -> Self {
        Tuple {
            tp: iv.tp,
            fp: iv.fp,
            tn: iv.tn,
            fn_count: iv.fn_count,
            unresolved: iv.unresolved,
            outside_scope: iv.outside_scope,
        }
    }

    pub fn of_cell(c: &TuneCell2D) -> Self {
        Tuple {
            tp: c.tp,
            fp: c.fp,
            tn: c.tn,
            fn_count: c.fn_count,
            unresolved: c.unresolved,
            outside_scope: c.outside_scope,
        }
    }

    /// Adds one record with the given truth and predicted class.
    pub fn count(&mut self, truth: bool, class: Class) {
        match (truth, class) {
            (true, Class::Positive) => self.tp += 1,
            (false, Class::Positive) => self.fp += 1,
            (false, Class::Negative) => self.tn += 1,
            (true, Class::Negative) => self.fn_count += 1,
            (_, Class::Unresolved) => self.unresolved += 1,
            (_, Class::OutsideScope) => self.outside_scope += 1,
        }
    }
}

/// The predicted class of one record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Positive,
    Negative,
    Unresolved,
    OutsideScope,
}

/// The class a verdict value stands for: a symbol equal to the positive label, or a tag set that
/// contains it, is positive.
pub fn class_of(value: &Outcome<ScalarValue>, positive: &str) -> Result<Class, Failure> {
    match value {
        Outcome::Determined(ScalarValue::Sym(s)) => Ok(if s == positive {
            Class::Positive
        } else {
            Class::Negative
        }),
        Outcome::Determined(ScalarValue::Set(set)) => Ok(if set.contains(positive) {
            Class::Positive
        } else {
            Class::Negative
        }),
        Outcome::Determined(ScalarValue::Num(_)) => {
            fail("harness", "the verdict evaluated to a number".to_string())
        }
        Outcome::Unresolved(_) => Ok(Class::Unresolved),
        Outcome::OutsideScope(_) => Ok(Class::OutsideScope),
    }
}

fn ratio(num: usize, den: usize) -> Option<Rational> {
    if den == 0 {
        None
    } else {
        Some(Rational::new(num as i128, den as i128).unwrap())
    }
}

/// The metrics of a tuple. A rate whose denominator is zero is undefined.
pub struct Metrics {
    pub precision: Option<Rational>,
    pub recall: Option<Rational>,
    pub fpr: Option<Rational>,
    pub accuracy: Option<Rational>,
    pub f1: Option<Rational>,
    pub cost: Rational,
    pub feasible: bool,
}

pub fn metrics(
    t: Tuple,
    fp_cost: Rational,
    fn_cost: Rational,
    constraints: &TuneConstraints,
) -> Metrics {
    let precision = ratio(t.tp, t.tp + t.fp);
    let recall = ratio(t.tp, t.tp + t.fn_count);
    let fpr = ratio(t.fp, t.fp + t.tn);
    let accuracy = ratio(t.tp + t.tn, t.tp + t.fp + t.tn + t.fn_count);
    let f1 = ratio(2 * t.tp, 2 * t.tp + t.fp + t.fn_count);
    let cost = fp_cost
        .checked_mul(Rational::from_int(t.fp as i128))
        .unwrap()
        .checked_add(
            fn_cost
                .checked_mul(Rational::from_int(t.fn_count as i128))
                .unwrap(),
        )
        .unwrap();
    // An undefined rate meets a cap and fails a floor.
    let feasible = constraints
        .max_fpr
        .map_or(true, |cap| fpr.map_or(true, |v| v <= cap))
        && constraints
            .min_precision
            .map_or(true, |floor| precision.map_or(false, |v| v >= floor))
        && constraints
            .min_recall
            .map_or(true, |floor| recall.map_or(false, |v| v >= floor));
    Metrics {
        precision,
        recall,
        fpr,
        accuracy,
        f1,
        cost,
        feasible,
    }
}

/// True when `a` is strictly better than `b` under the objective. A defined rate beats an
/// undefined one, and a lower cost beats a higher one.
pub fn strictly_better(a: &Metrics, b: &Metrics, objective: TuneObjective) -> bool {
    let higher = |x: Option<Rational>, y: Option<Rational>| match (x, y) {
        (Some(vx), Some(vy)) => vx > vy,
        (Some(_), None) => true,
        _ => false,
    };
    match objective {
        TuneObjective::F1 => higher(a.f1, b.f1),
        TuneObjective::Recall => higher(a.recall, b.recall),
        TuneObjective::Precision => higher(a.precision, b.precision),
        TuneObjective::Accuracy => higher(a.accuracy, b.accuracy),
        TuneObjective::Cost => a.cost < b.cost,
    }
}

/// Whether a reported metric set equals the one its counts imply.
#[allow(clippy::too_many_arguments)]
pub fn same_metrics(
    m: &Metrics,
    precision: Option<Rational>,
    recall: Option<Rational>,
    fpr: Option<Rational>,
    accuracy: Option<Rational>,
    f1: Option<Rational>,
    cost: Rational,
    feasible: bool,
) -> bool {
    m.precision == precision
        && m.recall == recall
        && m.fpr == fpr
        && m.accuracy == accuracy
        && m.f1 == f1
        && m.cost == cost
        && m.feasible == feasible
}
