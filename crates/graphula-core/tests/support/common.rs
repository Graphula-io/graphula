//! Small pieces every differential test uses: reading the run size from the environment, naming
//! the seed when a case fails or panics, and comparing the reference's values with the engine's.

use std::collections::BTreeSet;

use graphula_core::ScalarValue;

use super::reference::RefValue;

/// An unsigned integer from the environment, or `default` when the variable is unset.
pub fn env_u64(name: &str, default: u64) -> u64 {
    match std::env::var(name) {
        Ok(v) => v
            .parse()
            .unwrap_or_else(|_| panic!("{} must be an unsigned integer, got '{}'", name, v)),
        Err(_) => default,
    }
}

/// A property that did not hold, with enough detail to see why.
#[derive(Debug)]
pub struct Failure {
    pub property: &'static str,
    pub detail: String,
}

pub fn fail<T>(property: &'static str, detail: String) -> Result<T, Failure> {
    Err(Failure { property, detail })
}

/// The reference's value in the engine's type, so that the two can be compared with `==`.
pub fn to_scalar(v: RefValue) -> ScalarValue {
    match v {
        RefValue::Num(r) => ScalarValue::Num(r),
        RefValue::Sym(s) => ScalarValue::Sym(s),
        RefValue::Set(s) => ScalarValue::Set(s),
    }
}

/// Writes a generated graph to the temporary directory and returns where it went.
pub fn dump_graph(kind: &str, seed: u64, json: &str) -> String {
    let path = std::env::temp_dir().join(format!("graphula-check-{}-{}.json", kind, seed));
    match std::fs::write(&path, json) {
        Ok(()) => path.display().to_string(),
        Err(e) => format!("(could not write the graph: {})", e),
    }
}

/// Runs the check of one case. If the check panics, for instance on an arithmetic `unwrap`, the
/// seed and the dumped graph are printed before the panic continues, so that a crash is as
/// reproducible as a failed property.
pub fn guarded<T>(seed: u64, dump: &dyn Fn() -> String, check: impl FnOnce() -> T) -> T {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(check)) {
        Ok(v) => v,
        Err(payload) => {
            eprintln!("panic while checking seed {}; graph: {}", seed, dump());
            std::panic::resume_unwind(payload)
        }
    }
}

/// True when some comparison that tied at a point does not tie at both nearby points. Such a tie
/// is an equality locus through the point; a tie that persists is an identity.
pub fn ties_that_do_not_persist(
    at_point: &BTreeSet<usize>,
    nearby_a: &BTreeSet<usize>,
    nearby_b: &BTreeSet<usize>,
) -> bool {
    !at_point
        .iter()
        .all(|c| nearby_a.contains(c) && nearby_b.contains(c))
}
