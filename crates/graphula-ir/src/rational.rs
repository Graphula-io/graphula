use std::cmp::Ordering;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RationalError {
    ZeroDenominator,
    Overflow,
    InvalidFormat(String),
}

impl fmt::Display for RationalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RationalError::ZeroDenominator => write!(f, "division by zero in rational arithmetic"),
            RationalError::Overflow => {
                write!(f, "i128 arithmetic overflow in rational calculation")
            }
            RationalError::InvalidFormat(s) => write!(f, "invalid exact rational literal: '{}'", s),
        }
    }
}

impl std::error::Error for RationalError {}

/// Exact reduced rational number over `i128` (`den > 0`, `gcd(|num|, den) == 1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rational {
    num: i128,
    den: i128,
}

#[inline]
fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

#[inline]
pub fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    if (a | b) <= u64::MAX as u128 {
        return gcd_u64(a as u64, b as u64) as u128;
    }
    while b != 0 {
        if (a | b) <= u64::MAX as u128 {
            return gcd_u64(a as u64, b as u64) as u128;
        }
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

impl Rational {
    pub const ZERO: Rational = Rational { num: 0, den: 1 };
    pub const ONE: Rational = Rational { num: 1, den: 1 };

    pub fn from_int(n: i128) -> Self {
        Self { num: n, den: 1 }
    }

    pub fn new(num: i128, den: i128) -> Result<Self, RationalError> {
        if den == 0 {
            return Err(RationalError::ZeroDenominator);
        }
        if num == 0 {
            return Ok(Self::ZERO);
        }
        let (n, d) = if den < 0 {
            (
                num.checked_neg().ok_or(RationalError::Overflow)?,
                den.checked_neg().ok_or(RationalError::Overflow)?,
            )
        } else {
            (num, den)
        };
        let g = gcd_u128(n.unsigned_abs(), d.unsigned_abs()) as i128;
        Ok(Self {
            num: n / g,
            den: d / g,
        })
    }

    pub fn num(self) -> i128 {
        self.num
    }

    pub fn den(self) -> i128 {
        self.den
    }

    pub fn is_zero(self) -> bool {
        self.num == 0
    }

    pub fn is_positive(self) -> bool {
        self.num > 0
    }

    pub fn is_negative(self) -> bool {
        self.num < 0
    }

    pub fn checked_neg(self) -> Result<Self, RationalError> {
        Ok(Self {
            num: self.num.checked_neg().ok_or(RationalError::Overflow)?,
            den: self.den,
        })
    }

    pub fn checked_abs(self) -> Result<Self, RationalError> {
        if self.num < 0 {
            self.checked_neg()
        } else {
            Ok(self)
        }
    }

    pub fn checked_add(self, rhs: Self) -> Result<Self, RationalError> {
        if self.num == 0 {
            return Ok(rhs);
        }
        if rhs.num == 0 {
            return Ok(self);
        }
        if self.den == 1 && rhs.den == 1 {
            return Ok(Self::from_int(
                self.num
                    .checked_add(rhs.num)
                    .ok_or(RationalError::Overflow)?,
            ));
        }
        if self.den == rhs.den {
            let num = self
                .num
                .checked_add(rhs.num)
                .ok_or(RationalError::Overflow)?;
            if num == 0 {
                return Ok(Self::ZERO);
            }
            let g = gcd_u128(num.unsigned_abs(), self.den.unsigned_abs()) as i128;
            return Ok(Self {
                num: num / g,
                den: self.den / g,
            });
        }
        let g = gcd_u128(self.den.unsigned_abs(), rhs.den.unsigned_abs()) as i128;
        if g == 1 {
            let lhs_term = self
                .num
                .checked_mul(rhs.den)
                .ok_or(RationalError::Overflow)?;
            let rhs_term = rhs
                .num
                .checked_mul(self.den)
                .ok_or(RationalError::Overflow)?;
            let num = lhs_term
                .checked_add(rhs_term)
                .ok_or(RationalError::Overflow)?;
            if num == 0 {
                return Ok(Self::ZERO);
            }
            let den = self
                .den
                .checked_mul(rhs.den)
                .ok_or(RationalError::Overflow)?;
            // gcd(self.den, rhs.den) == 1 and each input is reduced, so gcd(|num|, den) == 1.
            return Ok(Self { num, den });
        }
        let a_den_g = self.den / g;
        let b_den_g = rhs.den / g;
        let lhs_term = self
            .num
            .checked_mul(b_den_g)
            .ok_or(RationalError::Overflow)?;
        let rhs_term = rhs
            .num
            .checked_mul(a_den_g)
            .ok_or(RationalError::Overflow)?;
        let num = lhs_term
            .checked_add(rhs_term)
            .ok_or(RationalError::Overflow)?;
        if num == 0 {
            return Ok(Self::ZERO);
        }
        // Any common factor of |num| and a_den_g * rhs.den must divide g = gcd(self.den, rhs.den).
        let g2 = gcd_u128(num.unsigned_abs(), g as u128) as i128;
        let den = a_den_g
            .checked_mul(rhs.den / g2)
            .ok_or(RationalError::Overflow)?;
        Ok(Self { num: num / g2, den })
    }

    pub fn checked_sub(self, rhs: Self) -> Result<Self, RationalError> {
        self.checked_add(rhs.checked_neg()?)
    }

    pub fn checked_mul(self, rhs: Self) -> Result<Self, RationalError> {
        if self.num == 0 || rhs.num == 0 {
            return Ok(Self::ZERO);
        }
        if self.den == 1 && rhs.den == 1 {
            return Ok(Self::from_int(
                self.num
                    .checked_mul(rhs.num)
                    .ok_or(RationalError::Overflow)?,
            ));
        }
        let g1 = if rhs.den == 1 {
            1
        } else {
            gcd_u128(self.num.unsigned_abs(), rhs.den.unsigned_abs()) as i128
        };
        let g2 = if self.den == 1 {
            1
        } else {
            gcd_u128(rhs.num.unsigned_abs(), self.den.unsigned_abs()) as i128
        };
        let num = (self.num / g1)
            .checked_mul(rhs.num / g2)
            .ok_or(RationalError::Overflow)?;
        let den = (self.den / g2)
            .checked_mul(rhs.den / g1)
            .ok_or(RationalError::Overflow)?;
        // Cross-reduction of two reduced fractions with non-zero numerators is already reduced.
        Ok(Self { num, den })
    }

    pub fn checked_div(self, rhs: Self) -> Result<Self, RationalError> {
        if rhs.num == 0 {
            return Err(RationalError::ZeroDenominator);
        }
        if self.num == 0 {
            return Ok(Self::ZERO);
        }
        // Reciprocal of an already-reduced non-zero Rational needs only sign normalization.
        let recip = if rhs.num < 0 {
            Self {
                num: rhs.den.checked_neg().ok_or(RationalError::Overflow)?,
                den: rhs.num.checked_neg().ok_or(RationalError::Overflow)?,
            }
        } else {
            Self {
                num: rhs.den,
                den: rhs.num,
            }
        };
        self.checked_mul(recip)
    }

    /// Parses exact integers ("14600"), decimals ("-0.245"), or fractions ("3/25").
    pub fn parse_exact(input: &str) -> Result<Self, RationalError> {
        let s = input.trim();
        if s.is_empty() {
            return Err(RationalError::InvalidFormat(input.to_string()));
        }
        if let Some((n_str, d_str)) = s.split_once('/') {
            let n = n_str
                .trim()
                .parse::<i128>()
                .map_err(|_| RationalError::InvalidFormat(input.to_string()))?;
            let d = d_str
                .trim()
                .parse::<i128>()
                .map_err(|_| RationalError::InvalidFormat(input.to_string()))?;
            return Self::new(n, d);
        }
        let (neg, unsigned) = if let Some(rest) = s.strip_prefix('-') {
            (true, rest)
        } else if let Some(rest) = s.strip_prefix('+') {
            (false, rest)
        } else {
            (false, s)
        };
        if unsigned.is_empty() {
            return Err(RationalError::InvalidFormat(input.to_string()));
        }
        if let Some((int_part, frac_part)) = unsigned.split_once('.') {
            if int_part.is_empty() && frac_part.is_empty() {
                return Err(RationalError::InvalidFormat(input.to_string()));
            }
            if !int_part.bytes().all(|b| b.is_ascii_digit())
                || !frac_part.bytes().all(|b| b.is_ascii_digit())
            {
                return Err(RationalError::InvalidFormat(input.to_string()));
            }
            let mut num: i128 = 0;
            for &b in int_part.as_bytes().iter().chain(frac_part.as_bytes()) {
                num = num
                    .checked_mul(10)
                    .and_then(|v| v.checked_add((b - b'0') as i128))
                    .ok_or(RationalError::Overflow)?;
            }
            if neg {
                num = num.checked_neg().ok_or(RationalError::Overflow)?;
            }
            let mut den: i128 = 1;
            for _ in 0..frac_part.len() {
                den = den.checked_mul(10).ok_or(RationalError::Overflow)?;
            }
            Self::new(num, den)
        } else {
            if !unsigned.chars().all(|c| c.is_ascii_digit()) {
                return Err(RationalError::InvalidFormat(input.to_string()));
            }
            let mut num = unsigned
                .parse::<i128>()
                .map_err(|_| RationalError::Overflow)?;
            if neg {
                num = num.checked_neg().ok_or(RationalError::Overflow)?;
            }
            Ok(Self::from_int(num))
        }
    }

    /// Exact canonical string: integer when `den == 1`, exact terminating decimal when denominator
    /// has only factors 2 and 5 (up to 12 places), otherwise exact `num/den`.
    pub fn to_exact_string(self) -> String {
        if self.den == 1 {
            return self.num.to_string();
        }
        let mut d = self.den;
        let mut pow2 = 0u32;
        let mut pow5 = 0u32;
        while d % 2 == 0 {
            d /= 2;
            pow2 += 1;
        }
        while d % 5 == 0 {
            d /= 5;
            pow5 += 1;
        }
        let scale_digits = pow2.max(pow5);
        if d == 1 && scale_digits <= 12 {
            if let Some(s) = self.try_format_terminating(scale_digits) {
                return s;
            }
        }
        format!("{}/{}", self.num, self.den)
    }

    fn try_format_terminating(self, scale_digits: u32) -> Option<String> {
        let mut pow10: u128 = 1;
        for _ in 0..scale_digits {
            pow10 = pow10.checked_mul(10)?;
        }
        let neg = self.num < 0;
        let scaled = self
            .num
            .unsigned_abs()
            .checked_mul(pow10 / self.den.unsigned_abs())?;
        let int_part = scaled / pow10;
        let frac_part = scaled % pow10;
        let mut frac = format!("{:0width$}", frac_part, width = scale_digits as usize);
        while frac.ends_with('0') {
            frac.pop();
        }
        let sign = if neg && (int_part > 0 || !frac.is_empty()) {
            "-"
        } else {
            ""
        };
        if frac.is_empty() {
            Some(format!("{}{}", sign, int_part))
        } else {
            Some(format!("{}{}.{}", sign, int_part, frac))
        }
    }

    /// Formats rounded half-away-from-zero to `places` decimal places for human display tables.
    pub fn to_fixed_decimal(self, places: usize) -> String {
        let neg = self.num < 0;
        let abs_num = self.num.unsigned_abs();
        let den = self.den.unsigned_abs();
        let mut mult: u128 = 1;
        for _ in 0..places {
            mult = mult.saturating_mul(10);
        }
        // Fallback to exact string if scaling would overflow u128.
        let Some(scaled_num) = abs_num.checked_mul(mult) else {
            return self.to_exact_string();
        };
        let q = scaled_num / den;
        let r = scaled_num % den;
        let rounded = if r.saturating_mul(2) >= den { q + 1 } else { q };
        let sign = if neg && rounded > 0 { "-" } else { "" };
        if places == 0 {
            return format!("{}{}", sign, rounded);
        }
        let int_part = rounded / mult;
        let frac_part = rounded % mult;
        format!("{}{}.{:0width$}", sign, int_part, frac_part, width = places)
    }
}

impl Ord for Rational {
    fn cmp(&self, other: &Self) -> Ordering {
        if self.den == other.den {
            return self.num.cmp(&other.num);
        }
        // Exact cross-multiplication without overflow using 256-bit comparison fallback.
        if let (Some(l), Some(r)) = (
            self.num.checked_mul(other.den),
            other.num.checked_mul(self.den),
        ) {
            return l.cmp(&r);
        }
        // Sign fast path
        match (self.num.cmp(&0), other.num.cmp(&0)) {
            (Ordering::Less, Ordering::Equal | Ordering::Greater) => return Ordering::Less,
            (Ordering::Equal | Ordering::Greater, Ordering::Less) => return Ordering::Greater,
            (Ordering::Equal, Ordering::Greater) => return Ordering::Less,
            (Ordering::Greater, Ordering::Equal) => return Ordering::Greater,
            _ => {}
        }
        // Compare via exact continued-fraction Euclidean steps for huge i128 values.
        let neg = self.num < 0;
        let mut a = self.num.unsigned_abs();
        let mut b = self.den.unsigned_abs();
        let mut c = other.num.unsigned_abs();
        let mut d = other.den.unsigned_abs();
        let mut flip = neg;
        loop {
            let qa = a / b;
            let qc = c / d;
            if qa != qc {
                let ord = qa.cmp(&qc);
                return if flip { ord.reverse() } else { ord };
            }
            let ra = a % b;
            let rc = c % d;
            if ra == 0 && rc == 0 {
                return Ordering::Equal;
            }
            if ra == 0 {
                return if flip {
                    Ordering::Greater
                } else {
                    Ordering::Less
                };
            }
            if rc == 0 {
                return if flip {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
            a = b;
            b = ra;
            c = d;
            d = rc;
            flip = !flip;
        }
    }
}

impl PartialOrd for Rational {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Rational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_exact_string())
    }
}
