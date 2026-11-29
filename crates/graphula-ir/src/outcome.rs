use std::fmt;

/// Three-valued epistemic and scope outcome matching formal rule engines.
///
/// Precedence: `OutsideScope` > `Unresolved` > `Determined`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome<T> {
    Determined(T),
    Unresolved(String),
    OutsideScope(String),
}

impl<T> Outcome<T> {
    pub fn is_determined(&self) -> bool {
        matches!(self, Outcome::Determined(_))
    }

    pub fn map<U, F: FnOnce(T) -> U>(self, f: F) -> Outcome<U> {
        match self {
            Outcome::Determined(v) => Outcome::Determined(f(v)),
            Outcome::Unresolved(m) => Outcome::Unresolved(m),
            Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
        }
    }

    pub fn try_map<U, E, F: FnOnce(T) -> Result<U, E>>(self, f: F) -> Result<Outcome<U>, E> {
        match self {
            Outcome::Determined(v) => Ok(Outcome::Determined(f(v)?)),
            Outcome::Unresolved(m) => Ok(Outcome::Unresolved(m)),
            Outcome::OutsideScope(b) => Ok(Outcome::OutsideScope(b)),
        }
    }

    /// Combines two outcomes with strict precedence: `OutsideScope` > `Unresolved` > `Determined`.
    pub fn combine<U, V, E, F>(a: Outcome<T>, b: Outcome<U>, f: F) -> Result<Outcome<V>, E>
    where
        F: FnOnce(T, U) -> Result<V, E>,
    {
        match (a, b) {
            (Outcome::OutsideScope(s), _) => Ok(Outcome::OutsideScope(s)),
            (_, Outcome::OutsideScope(s)) => Ok(Outcome::OutsideScope(s)),
            (Outcome::Unresolved(m), _) => Ok(Outcome::Unresolved(m)),
            (_, Outcome::Unresolved(m)) => Ok(Outcome::Unresolved(m)),
            (Outcome::Determined(x), Outcome::Determined(y)) => Ok(Outcome::Determined(f(x, y)?)),
        }
    }

    pub fn status_tag(&self) -> &'static str {
        match self {
            Outcome::Determined(_) => "determined",
            Outcome::Unresolved(_) => "unresolved",
            Outcome::OutsideScope(_) => "outsideScope",
        }
    }
}

impl<T: fmt::Display> fmt::Display for Outcome<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Outcome::Determined(v) => write!(f, "{}", v),
            Outcome::Unresolved(m) => write!(f, "unresolved({})", m),
            Outcome::OutsideScope(b) => write!(f, "outsideScope({})", b),
        }
    }
}
