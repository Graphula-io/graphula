//! Exact rationals that need not fit `i128`, and sums that cannot overflow on the way to their
//! total.
//!
//! `Rational` keeps its numerator and denominator in `i128` and fails closed when either would
//! leave it. A sum of many fractions with unrelated denominators can leave `i128` at a partial
//! sum although its total fits. `WideSum` adds with `Rational`'s checked addition while that
//! succeeds and goes on in integers of any size from the first addition that fails, so the total
//! is exact whatever the order of the terms. `WideRational` is that total: a `Rational` when it
//! fits, and an exact fraction of two big integers when it does not.

use std::cmp::Ordering;
use std::fmt::{self, Write};

use crate::rational::{gcd_u128, Rational, RationalError};

/// An unsigned integer of any size: 64-bit limbs, least significant first, with no zero limb at
/// the top. Zero has no limbs.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
struct BigUint {
    limbs: Vec<u64>,
}

impl BigUint {
    fn zero() -> Self {
        BigUint { limbs: Vec::new() }
    }

    fn one() -> Self {
        BigUint { limbs: vec![1] }
    }

    fn from_u128(v: u128) -> Self {
        let mut n = BigUint {
            limbs: vec![v as u64, (v >> 64) as u64],
        };
        n.trim();
        n
    }

    fn trim(&mut self) {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
    }

    fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    fn to_u128(&self) -> Option<u128> {
        match self.limbs.as_slice() {
            [] => Some(0),
            [lo] => Some(*lo as u128),
            [lo, hi] => Some(*lo as u128 | (*hi as u128) << 64),
            _ => None,
        }
    }

    fn bit_len(&self) -> usize {
        match self.limbs.last() {
            None => 0,
            Some(top) => 64 * self.limbs.len() - top.leading_zeros() as usize,
        }
    }

    fn bit(&self, i: usize) -> bool {
        self.limbs
            .get(i / 64)
            .is_some_and(|limb| limb >> (i % 64) & 1 == 1)
    }

    fn cmp_magnitude(&self, other: &BigUint) -> Ordering {
        self.limbs
            .len()
            .cmp(&other.limbs.len())
            .then_with(|| self.limbs.iter().rev().cmp(other.limbs.iter().rev()))
    }

    fn add(&self, other: &BigUint) -> BigUint {
        let (long, short) = if self.limbs.len() >= other.limbs.len() {
            (self, other)
        } else {
            (other, self)
        };
        let mut limbs = Vec::with_capacity(long.limbs.len() + 1);
        let mut carry = 0u128;
        for (i, &limb) in long.limbs.iter().enumerate() {
            let sum = limb as u128 + short.limbs.get(i).copied().unwrap_or(0) as u128 + carry;
            limbs.push(sum as u64);
            carry = sum >> 64;
        }
        if carry != 0 {
            limbs.push(carry as u64);
        }
        BigUint { limbs }
    }

    /// `self - other`, for `self >= other`.
    fn sub(&self, other: &BigUint) -> BigUint {
        debug_assert!(self.cmp_magnitude(other) != Ordering::Less);
        let mut limbs = Vec::with_capacity(self.limbs.len());
        let mut borrow = false;
        for (i, &limb) in self.limbs.iter().enumerate() {
            let (d1, b1) = limb.overflowing_sub(other.limbs.get(i).copied().unwrap_or(0));
            let (d2, b2) = d1.overflowing_sub(borrow as u64);
            limbs.push(d2);
            borrow = b1 || b2;
        }
        let mut n = BigUint { limbs };
        n.trim();
        n
    }

    fn mul(&self, other: &BigUint) -> BigUint {
        if self.is_zero() || other.is_zero() {
            return BigUint::zero();
        }
        let mut limbs = vec![0u64; self.limbs.len() + other.limbs.len()];
        for (i, &a) in self.limbs.iter().enumerate() {
            let mut carry = 0u128;
            for (j, &b) in other.limbs.iter().enumerate() {
                let cur = limbs[i + j] as u128 + a as u128 * b as u128 + carry;
                limbs[i + j] = cur as u64;
                carry = cur >> 64;
            }
            limbs[i + other.limbs.len()] = carry as u64;
        }
        let mut n = BigUint { limbs };
        n.trim();
        n
    }

    fn divrem_u64(&self, d: u64) -> (BigUint, u64) {
        let mut limbs = vec![0u64; self.limbs.len()];
        let mut rem = 0u128;
        for i in (0..self.limbs.len()).rev() {
            let cur = rem << 64 | self.limbs[i] as u128;
            limbs[i] = (cur / d as u128) as u64;
            rem = cur % d as u128;
        }
        let mut q = BigUint { limbs };
        q.trim();
        (q, rem as u64)
    }

    /// Quotient and remainder by long division, one bit at a time.
    fn divrem(&self, d: &BigUint) -> (BigUint, BigUint) {
        if self.cmp_magnitude(d) == Ordering::Less {
            return (BigUint::zero(), self.clone());
        }
        let bits = self.bit_len();
        let mut quotient = vec![0u64; self.limbs.len()];
        let mut rem = BigUint::zero();
        for i in (0..bits).rev() {
            rem.shl_bits(1);
            if self.bit(i) {
                if rem.limbs.is_empty() {
                    rem.limbs.push(1);
                } else {
                    rem.limbs[0] |= 1;
                }
            }
            if rem.cmp_magnitude(d) != Ordering::Less {
                rem = rem.sub(d);
                quotient[i / 64] |= 1 << (i % 64);
            }
        }
        let mut q = BigUint { limbs: quotient };
        q.trim();
        (q, rem)
    }

    fn rem_u128(&self, d: u128) -> u128 {
        if let Ok(small) = u64::try_from(d) {
            return self.divrem_u64(small).1 as u128;
        }
        self.divrem(&BigUint::from_u128(d))
            .1
            .to_u128()
            .expect("a remainder is below its divisor")
    }

    /// `self / d`, for a `d` that divides `self`.
    fn div_exact_u128(&self, d: u128) -> BigUint {
        if let Ok(small) = u64::try_from(d) {
            return self.divrem_u64(small).0;
        }
        self.divrem(&BigUint::from_u128(d)).0
    }

    fn shl_bits(&mut self, n: usize) {
        if self.is_zero() || n == 0 {
            return;
        }
        let (words, bits) = (n / 64, n % 64);
        if bits != 0 {
            let mut carry = 0u64;
            for limb in &mut self.limbs {
                let next = *limb >> (64 - bits);
                *limb = *limb << bits | carry;
                carry = next;
            }
            if carry != 0 {
                self.limbs.push(carry);
            }
        }
        if words != 0 {
            let mut shifted = vec![0u64; words];
            shifted.append(&mut self.limbs);
            self.limbs = shifted;
        }
    }

    fn shr_bits(&mut self, n: usize) {
        let (words, bits) = (n / 64, n % 64);
        if words >= self.limbs.len() {
            self.limbs.clear();
            return;
        }
        self.limbs.drain(..words);
        if bits != 0 {
            let mut carry = 0u64;
            for limb in self.limbs.iter_mut().rev() {
                let next = *limb << (64 - bits);
                *limb = *limb >> bits | carry;
                carry = next;
            }
        }
        self.trim();
    }

    fn trailing_zeros(&self) -> usize {
        let mut zeros = 0;
        for &limb in &self.limbs {
            if limb == 0 {
                zeros += 64;
            } else {
                return zeros + limb.trailing_zeros() as usize;
            }
        }
        zeros
    }

    /// The greatest common divisor, by the binary algorithm: shifts and subtractions only.
    fn gcd(a: &BigUint, b: &BigUint) -> BigUint {
        if a.is_zero() {
            return b.clone();
        }
        if b.is_zero() {
            return a.clone();
        }
        let (mut a, mut b) = (a.clone(), b.clone());
        let (za, zb) = (a.trailing_zeros(), b.trailing_zeros());
        a.shr_bits(za);
        b.shr_bits(zb);
        loop {
            if a.cmp_magnitude(&b) == Ordering::Greater {
                std::mem::swap(&mut a, &mut b);
            }
            b = b.sub(&a);
            if b.is_zero() {
                break;
            }
            let z = b.trailing_zeros();
            b.shr_bits(z);
        }
        a.shl_bits(za.min(zb));
        a
    }

    fn to_decimal(&self) -> String {
        if self.is_zero() {
            return "0".to_string();
        }
        const CHUNK: u64 = 10_000_000_000_000_000_000;
        let mut rest = self.clone();
        let mut chunks: Vec<u64> = Vec::new();
        while !rest.is_zero() {
            let (q, r) = rest.divrem_u64(CHUNK);
            chunks.push(r);
            rest = q;
        }
        let mut out = chunks
            .pop()
            .expect("a non-zero number has a digit")
            .to_string();
        for chunk in chunks.iter().rev() {
            let _ = write!(out, "{:019}", chunk);
        }
        out
    }
}

fn try_to_rational(negative: bool, num: &BigUint, den: &BigUint) -> Option<Rational> {
    let magnitude = num.to_u128()?;
    let den = i128::try_from(den.to_u128()?).ok()?;
    let num = if negative {
        // The least i128 has a magnitude one above the greatest.
        0i128.checked_sub_unsigned(magnitude)?
    } else {
        i128::try_from(magnitude).ok()?
    };
    Rational::new(num, den).ok()
}

/// Canonical storage for `WideRational`: `Small` whenever the reduced fraction fits `Rational`,
/// and `Wide` only when its numerator or denominator exceeds `i128`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum WideInner {
    Small(Rational),
    Wide {
        negative: bool,
        num: BigUint,
        den: BigUint,
    },
}

/// An exact rational of any size, in lowest terms with a positive denominator.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WideRational {
    inner: WideInner,
}

impl WideRational {
    pub fn zero() -> Self {
        WideRational {
            inner: WideInner::Small(Rational::ZERO),
        }
    }

    pub fn one() -> Self {
        WideRational {
            inner: WideInner::Small(Rational::ONE),
        }
    }

    fn reduced(negative: bool, num: BigUint, den: BigUint) -> Self {
        if num.is_zero() {
            return WideRational::zero();
        }
        let g = BigUint::gcd(&num, &den);
        let (num, den) = if g == BigUint::one() {
            (num, den)
        } else {
            (num.divrem(&g).0, den.divrem(&g).0)
        };
        if let Some(r) = try_to_rational(negative, &num, &den) {
            return WideRational {
                inner: WideInner::Small(r),
            };
        }
        WideRational {
            inner: WideInner::Wide { negative, num, den },
        }
    }

    /// Exact Stern-Brocot simplest rational (smallest positive denominator, breaking ties by
    /// smallest magnitude) strictly inside the open interval `(lo, hi)`. Returns `None` when
    /// `lo >= hi`.
    pub fn simplest_in_open_interval(lo: &WideRational, hi: &WideRational) -> Option<WideRational> {
        if lo >= hi {
            return None;
        }
        if lo.is_negative() && hi.is_positive() {
            return Some(WideRational::zero());
        }
        if !hi.is_positive() {
            return WideRational::simplest_in_open_interval(&hi.neg(), &lo.neg()).map(|r| r.neg());
        }

        let (_, mut a_num, mut a_den) = lo.as_wide_parts();
        let (_, mut b_num, mut b_den) = hi.as_wide_parts();
        let one = BigUint::one();
        let mut terms: Vec<BigUint> = Vec::new();

        loop {
            let (q_a, r_a) = a_num.divrem(&a_den);
            let k = q_a.add(&one);
            if k.mul(&b_den).cmp_magnitude(&b_num) == Ordering::Less {
                terms.push(k);
                break;
            }
            terms.push(q_a.clone());
            let b_rem_num = b_num.sub(&q_a.mul(&b_den));
            if r_a.is_zero() {
                let (q_inv, _) = b_den.divrem(&b_rem_num);
                terms.push(q_inv.add(&one));
                break;
            }
            let old_a_den = a_den;
            a_num = b_den;
            a_den = b_rem_num;
            b_num = old_a_den;
            b_den = r_a;
        }

        let mut num = terms.pop()?;
        let mut den = one;
        while let Some(t) = terms.pop() {
            let next_num = t.mul(&num).add(&den);
            den = num;
            num = next_num;
        }
        Some(WideRational::reduced(false, num, den))
    }

    pub fn from_rational(r: Rational) -> Self {
        WideRational {
            inner: WideInner::Small(r),
        }
    }

    /// The same number as a `Rational`, when its numerator and denominator fit `i128`.
    pub fn to_rational(&self) -> Option<Rational> {
        match &self.inner {
            WideInner::Small(r) => Some(*r),
            WideInner::Wide { .. } => None,
        }
    }

    pub fn is_zero(&self) -> bool {
        match &self.inner {
            WideInner::Small(r) => r.is_zero(),
            WideInner::Wide { num, .. } => num.is_zero(),
        }
    }

    pub fn is_negative(&self) -> bool {
        match &self.inner {
            WideInner::Small(r) => r.is_negative(),
            WideInner::Wide { negative, .. } => *negative,
        }
    }

    pub fn is_positive(&self) -> bool {
        match &self.inner {
            WideInner::Small(r) => r.is_positive(),
            WideInner::Wide { negative, num, .. } => !*negative && !num.is_zero(),
        }
    }

    fn as_wide_parts(&self) -> (bool, BigUint, BigUint) {
        match &self.inner {
            WideInner::Small(r) => (
                r.is_negative(),
                BigUint::from_u128(r.num().unsigned_abs()),
                BigUint::from_u128(r.den().unsigned_abs()),
            ),
            WideInner::Wide { negative, num, den } => (*negative, num.clone(), den.clone()),
        }
    }

    /// This number negated, without overflow even at `i128::MIN`.
    pub fn neg(&self) -> WideRational {
        if let WideInner::Small(r) = self.inner {
            if let Ok(v) = r.checked_neg() {
                return WideRational::from_rational(v);
            }
        }
        let (negative, num, den) = self.as_wide_parts();
        if num.is_zero() {
            WideRational::zero()
        } else {
            WideRational::reduced(!negative, num, den)
        }
    }

    /// Exact absolute value, without overflow even at `i128::MIN`.
    pub fn abs(&self) -> WideRational {
        if self.is_negative() {
            self.neg()
        } else {
            self.clone()
        }
    }

    /// Exact sum of two wide rationals.
    pub fn add(&self, other: &WideRational) -> WideRational {
        if let (WideInner::Small(a), WideInner::Small(b)) = (&self.inner, &other.inner) {
            if let Ok(sum) = a.checked_add(*b) {
                return WideRational::from_rational(sum);
            }
        }
        let (neg_a, num_a, den_a) = self.as_wide_parts();
        let (neg_b, num_b, den_b) = other.as_wide_parts();
        if num_a.is_zero() {
            return other.clone();
        }
        if num_b.is_zero() {
            return self.clone();
        }
        let lhs = num_a.mul(&den_b);
        let rhs = num_b.mul(&den_a);
        let den = den_a.mul(&den_b);
        if neg_a == neg_b {
            WideRational::reduced(neg_a, lhs.add(&rhs), den)
        } else {
            match lhs.cmp_magnitude(&rhs) {
                Ordering::Equal => WideRational::zero(),
                Ordering::Greater => WideRational::reduced(neg_a, lhs.sub(&rhs), den),
                Ordering::Less => WideRational::reduced(neg_b, rhs.sub(&lhs), den),
            }
        }
    }

    /// Exact difference `self - other`.
    pub fn sub(&self, other: &WideRational) -> WideRational {
        if let (WideInner::Small(a), WideInner::Small(b)) = (&self.inner, &other.inner) {
            if let Ok(diff) = a.checked_sub(*b) {
                return WideRational::from_rational(diff);
            }
        }
        self.add(&other.neg())
    }

    /// Exact product of two wide rationals.
    pub fn mul(&self, other: &WideRational) -> WideRational {
        if let (WideInner::Small(a), WideInner::Small(b)) = (&self.inner, &other.inner) {
            if let Ok(prod) = a.checked_mul(*b) {
                return WideRational::from_rational(prod);
            }
        }
        let (neg_a, num_a, den_a) = self.as_wide_parts();
        let (neg_b, num_b, den_b) = other.as_wide_parts();
        if num_a.is_zero() || num_b.is_zero() {
            return WideRational::zero();
        }
        WideRational::reduced(neg_a != neg_b, num_a.mul(&num_b), den_a.mul(&den_b))
    }

    /// Exact quotient `self / other`, returning `ZeroDenominator` when `other` is zero.
    pub fn checked_div_wide(&self, other: &WideRational) -> Result<WideRational, RationalError> {
        if other.is_zero() {
            return Err(RationalError::ZeroDenominator);
        }
        if let (WideInner::Small(a), WideInner::Small(b)) = (&self.inner, &other.inner) {
            if let Ok(q) = a.checked_div(*b) {
                return Ok(WideRational::from_rational(q));
            }
        }
        let (neg_a, num_a, den_a) = self.as_wide_parts();
        let (neg_b, num_b, den_b) = other.as_wide_parts();
        if num_a.is_zero() {
            return Ok(WideRational::zero());
        }
        Ok(WideRational::reduced(
            neg_a != neg_b,
            num_a.mul(&den_b),
            den_a.mul(&num_b),
        ))
    }

    /// This number times `factor`.
    pub fn times(&self, factor: u64) -> WideRational {
        if let WideInner::Small(r) = self.inner {
            if let Ok(prod) = r.checked_mul(Rational::from_int(factor as i128)) {
                return WideRational::from_rational(prod);
            }
        }
        let (negative, num, den) = self.as_wide_parts();
        WideRational::reduced(negative, num.mul(&BigUint::from_u128(factor as u128)), den)
    }

    /// This number divided by `divisor`.
    pub fn checked_div(&self, divisor: Rational) -> Result<WideRational, RationalError> {
        if divisor.is_zero() {
            return Err(RationalError::ZeroDenominator);
        }
        if let WideInner::Small(r) = self.inner {
            if let Ok(q) = r.checked_div(divisor) {
                return Ok(WideRational::from_rational(q));
            }
        }
        let (negative, num, den) = self.as_wide_parts();
        Ok(WideRational::reduced(
            negative != divisor.is_negative(),
            num.mul(&BigUint::from_u128(divisor.den().unsigned_abs())),
            den.mul(&BigUint::from_u128(divisor.num().unsigned_abs())),
        ))
    }

    /// The number as `numerator/denominator` in lowest terms, with the denominator written even
    /// when it is one.
    pub fn to_fraction_string(&self) -> String {
        match &self.inner {
            WideInner::Small(r) => format!("{}/{}", r.num(), r.den()),
            WideInner::Wide { negative, num, den } => {
                let sign = if *negative { "-" } else { "" };
                format!("{}{}/{}", sign, num.to_decimal(), den.to_decimal())
            }
        }
    }

    /// The exact canonical string: that of `Rational` when the number fits one, and
    /// `numerator/denominator` in full otherwise.
    pub fn to_exact_string(&self) -> String {
        match &self.inner {
            WideInner::Small(r) => r.to_exact_string(),
            WideInner::Wide { negative, num, den } => {
                let sign = if *negative { "-" } else { "" };
                if *den == BigUint::one() {
                    format!("{}{}", sign, num.to_decimal())
                } else {
                    format!("{}{}/{}", sign, num.to_decimal(), den.to_decimal())
                }
            }
        }
    }

    /// Maximum decimal places accepted by [`WideRational::to_fixed_decimal`].
    pub const MAX_FIXED_DECIMAL_PLACES: usize = 1024;

    /// Rounded half away from zero to `places` decimal places, for display.
    pub fn to_fixed_decimal(&self, places: usize) -> String {
        let places = places.min(Self::MAX_FIXED_DECIMAL_PLACES);
        if let WideInner::Small(r) = self.inner {
            if let Some(s) = Self::try_small_fixed_decimal(r, places) {
                return s;
            }
        }
        self.to_fixed_decimal_wide(places)
    }

    fn try_small_fixed_decimal(r: Rational, places: usize) -> Option<String> {
        let mult = 10u128.checked_pow(u32::try_from(places).ok()?)?;
        let abs_num = r.num().unsigned_abs();
        let den = r.den().unsigned_abs();
        let scaled = abs_num.checked_mul(mult)?;
        let mut q = scaled / den;
        let rem = scaled % den;
        let twice_rem = rem.checked_mul(2)?;
        if twice_rem >= den {
            q = q.checked_add(1)?;
        }
        let sign = if r.is_negative() && q > 0 { "-" } else { "" };
        if places == 0 {
            return Some(format!("{}{}", sign, q));
        }
        let int_part = q / mult;
        let frac_part = q % mult;
        Some(format!(
            "{}{}.{:0width$}",
            sign,
            int_part,
            frac_part,
            width = places
        ))
    }

    fn to_fixed_decimal_wide(&self, places: usize) -> String {
        let (negative, num, den) = self.as_wide_parts();
        let mut scale = BigUint::one();
        for _ in 0..places {
            scale = scale.mul(&BigUint::from_u128(10));
        }
        let (mut q, r) = num.mul(&scale).divrem(&den);
        let mut twice = r;
        twice.shl_bits(1);
        if twice.cmp_magnitude(&den) != Ordering::Less {
            q = q.add(&BigUint::one());
        }
        let sign = if negative && !q.is_zero() { "-" } else { "" };
        let digits = q.to_decimal();
        if places == 0 {
            return format!("{}{}", sign, digits);
        }
        let padded = format!("{:0>width$}", digits, width = places + 1);
        let (int_part, frac_part) = padded.split_at(padded.len() - places);
        format!("{}{}.{}", sign, int_part, frac_part)
    }
}

impl From<Rational> for WideRational {
    fn from(r: Rational) -> Self {
        WideRational::from_rational(r)
    }
}

impl Ord for WideRational {
    fn cmp(&self, other: &Self) -> Ordering {
        if let (WideInner::Small(a), WideInner::Small(b)) = (&self.inner, &other.inner) {
            return a.cmp(b);
        }
        let (neg_a, num_a, den_a) = self.as_wide_parts();
        let (neg_b, num_b, den_b) = other.as_wide_parts();
        match (neg_a, neg_b) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (negative, _) => {
                let lhs = num_a.mul(&den_b);
                let rhs = num_b.mul(&den_a);
                let magnitude = lhs.cmp_magnitude(&rhs);
                if negative {
                    magnitude.reverse()
                } else {
                    magnitude
                }
            }
        }
    }
}

impl PartialOrd for WideRational {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq<Rational> for WideRational {
    fn eq(&self, other: &Rational) -> bool {
        *self == WideRational::from_rational(*other)
    }
}

impl PartialOrd<Rational> for WideRational {
    fn partial_cmp(&self, other: &Rational) -> Option<Ordering> {
        Some(self.cmp(&WideRational::from_rational(*other)))
    }
}

impl fmt::Display for WideRational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_exact_string())
    }
}

#[derive(Debug, Clone)]
enum SumState {
    /// Every addition so far succeeded in `i128`.
    Small(Rational),
    /// The sum as `±num/den`, where `den` is a common denominator of the terms so far. The
    /// fraction need not be in lowest terms.
    Wide {
        negative: bool,
        num: BigUint,
        den: BigUint,
    },
}

/// A running exact sum of rationals that cannot overflow.
///
/// It adds with `Rational`'s checked addition while that succeeds, and goes on in integers of any
/// size from the first addition that fails. The total does not depend on the order of the terms.
#[derive(Debug, Clone)]
pub struct WideSum {
    state: SumState,
}

impl Default for WideSum {
    fn default() -> Self {
        WideSum::new()
    }
}

impl WideSum {
    pub fn new() -> Self {
        WideSum {
            state: SumState::Small(Rational::ZERO),
        }
    }

    /// Whether an addition has failed in `i128`, so that the sum is being kept in wide integers.
    pub fn is_wide(&self) -> bool {
        matches!(self.state, SumState::Wide { .. })
    }

    pub fn add(&mut self, term: Rational) {
        if let SumState::Small(sum) = &self.state {
            match sum.checked_add(term) {
                Ok(next) => {
                    self.state = SumState::Small(next);
                    return;
                }
                Err(_) => {
                    self.state = SumState::Wide {
                        negative: sum.is_negative(),
                        num: BigUint::from_u128(sum.num().unsigned_abs()),
                        den: BigUint::from_u128(sum.den().unsigned_abs()),
                    };
                }
            }
        }
        let SumState::Wide { negative, num, den } = &mut self.state else {
            unreachable!("the sum was made wide above");
        };
        // Bring the sum and the term to the least common denominator of the two.
        let d = term.den().unsigned_abs();
        let g = gcd_u128(den.rem_u128(d), d);
        let widen = BigUint::from_u128(d / g);
        let term_num = BigUint::from_u128(term.num().unsigned_abs()).mul(&den.div_exact_u128(g));
        let sum_num = num.mul(&widen);
        if *negative == term.is_negative() {
            *num = sum_num.add(&term_num);
        } else if sum_num.cmp_magnitude(&term_num) != Ordering::Less {
            *num = sum_num.sub(&term_num);
        } else {
            *num = term_num.sub(&sum_num);
            *negative = term.is_negative();
        }
        *den = den.mul(&widen);
        if num.is_zero() {
            *negative = false;
        }
    }

    fn add_wide_parts(&mut self, other_negative: bool, other_num: &BigUint, other_den: &BigUint) {
        if let SumState::Small(sum) = &self.state {
            self.state = SumState::Wide {
                negative: sum.is_negative(),
                num: BigUint::from_u128(sum.num().unsigned_abs()),
                den: BigUint::from_u128(sum.den().unsigned_abs()),
            };
        }
        let SumState::Wide { negative, num, den } = &mut self.state else {
            unreachable!("the sum was made wide above");
        };
        // Bring both sums to the least common denominator of the two.
        let g = BigUint::gcd(den, other_den);
        let (widen, _) = other_den.divrem(&g);
        let (other_widen, _) = den.divrem(&g);
        let sum_num = num.mul(&widen);
        let term_num = other_num.mul(&other_widen);
        if *negative == other_negative {
            *num = sum_num.add(&term_num);
        } else if sum_num.cmp_magnitude(&term_num) != Ordering::Less {
            *num = sum_num.sub(&term_num);
        } else {
            *num = term_num.sub(&sum_num);
            *negative = other_negative;
        }
        *den = den.mul(&widen);
        if num.is_zero() {
            *negative = false;
        }
    }

    /// Adds a `WideRational` term to this sum, staying in `i128` whenever the term and running
    /// total both fit.
    pub fn add_wide(&mut self, term: &WideRational) {
        match &term.inner {
            WideInner::Small(r) => self.add(*r),
            WideInner::Wide { negative, num, den } => self.add_wide_parts(*negative, num, den),
        }
    }

    /// Adds every term of `other` to this sum. The total is the one this sum would have had if
    /// each of those terms had been added to it one by one.
    pub fn absorb(&mut self, other: &WideSum) {
        match &other.state {
            SumState::Small(sum) => self.add(*sum),
            SumState::Wide { negative, num, den } => self.add_wide_parts(*negative, num, den),
        }
    }

    /// The sum of the terms added so far, in lowest terms.
    pub fn total(&self) -> WideRational {
        match &self.state {
            SumState::Small(sum) => WideRational::from_rational(*sum),
            SumState::Wide { negative, num, den } => {
                WideRational::reduced(*negative, num.clone(), den.clone())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(n: i128, d: i128) -> Rational {
        Rational::new(n, d).unwrap()
    }

    /// A small deterministic generator, so that the tests draw the same numbers on every run.
    struct Draw(u64);

    impl Draw {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }
    }

    #[test]
    fn big_integers_agree_with_u128_where_both_fit() {
        let mut draw = Draw(7);
        for _ in 0..2000 {
            let a = draw.next() as u128;
            let b = (draw.next() >> (draw.next() % 64)) as u128 + 1;
            let (ba, bb) = (BigUint::from_u128(a), BigUint::from_u128(b));
            assert_eq!(ba.add(&bb).to_u128(), Some(a + b));
            assert_eq!(ba.mul(&bb).to_u128(), Some(a * b));
            let (q, rem) = ba.mul(&bb).add(&ba).divrem(&bb);
            assert_eq!((q.to_u128(), rem.to_u128()), (Some(a + a / b), Some(a % b)));
            let (hi, lo) = if a >= b { (a, b) } else { (b, a) };
            assert_eq!(
                BigUint::from_u128(hi)
                    .sub(&BigUint::from_u128(lo))
                    .to_u128(),
                Some(hi - lo)
            );
            assert_eq!(BigUint::gcd(&ba, &bb).to_u128(), Some(gcd_u128(a, b)));
            assert_eq!(ba.mul(&bb).rem_u128(b + 1), (a * b) % (b + 1));
            assert_eq!(ba.mul(&bb).to_decimal(), (a * b).to_string());
        }
    }

    #[test]
    fn big_integers_divide_and_print_beyond_u128() {
        // (2^200 + 12345) * (2^130 + 7), divided back by each factor.
        let mut a = BigUint::one();
        a.shl_bits(200);
        let a = a.add(&BigUint::from_u128(12345));
        let mut b = BigUint::one();
        b.shl_bits(130);
        let b = b.add(&BigUint::from_u128(7));
        let product = a.mul(&b);
        assert_eq!(product.divrem(&a), (b.clone(), BigUint::zero()));
        assert_eq!(product.divrem(&b), (a.clone(), BigUint::zero()));
        assert_eq!(product.add(&BigUint::one()).divrem(&a).1, BigUint::one());
        assert_eq!(BigUint::gcd(&product, &a), a);
        // 2^200 + 12345 in decimal.
        assert_eq!(
            a.to_decimal(),
            "1606938044258990275541962092341162602522202993782792835313721"
        );
        // A divisor above 64 bits takes the long division path.
        let wide_divisor = (1u128 << 100) + 3;
        assert_eq!(
            product
                .mul(&BigUint::from_u128(wide_divisor))
                .div_exact_u128(wide_divisor),
            product
        );
        assert_eq!(
            product
                .mul(&BigUint::from_u128(wide_divisor))
                .add(&BigUint::from_u128(5))
                .rem_u128(wide_divisor),
            5
        );
    }

    #[test]
    fn a_sum_that_fits_at_every_step_is_the_checked_sum() {
        let mut draw = Draw(11);
        for _ in 0..500 {
            let mut sum = WideSum::new();
            let mut checked = Rational::ZERO;
            for _ in 0..12 {
                let n = (draw.next() % 2001) as i128 - 1000;
                let d = (draw.next() % 60) as i128 + 1;
                sum.add(r(n, d));
                checked = checked.checked_add(r(n, d)).unwrap();
            }
            assert!(!sum.is_wide());
            assert_eq!(sum.total().to_rational(), Some(checked));
            assert_eq!(sum.total(), checked);
        }
    }

    #[test]
    fn a_partial_sum_that_overflows_does_not_lose_the_total() {
        // 1/p + 1/q leaves i128, and the four terms together make exactly 2.
        let (p, q) = (
            18_446_744_073_709_551_557i128,
            18_446_744_073_709_551_533i128,
        );
        assert!(r(1, p).checked_add(r(1, q)).is_err());
        let terms = [r(1, p), r(1, q), r(p - 1, p), r(q - 1, q)];
        let orders = [[0, 1, 2, 3], [3, 2, 1, 0], [0, 2, 1, 3], [1, 3, 0, 2]];
        for order in orders {
            let mut sum = WideSum::new();
            for i in order {
                sum.add(terms[i]);
            }
            assert_eq!(
                sum.total().to_rational(),
                Some(r(2, 1)),
                "order {:?}",
                order
            );
        }

        // The two small terms alone have a total that does not fit, and it is still exact.
        let mut sum = WideSum::new();
        sum.add(terms[0]);
        sum.add(terms[1]);
        assert!(sum.is_wide());
        let total = sum.total();
        assert_eq!(total.to_rational(), None);
        assert_eq!(
            total.to_exact_string(),
            "36893488147419103090/340282366920938460843936948965011886881"
        );
        // p + q and p * q, computed apart.
        assert_eq!((p + q).to_string(), "36893488147419103090");
        assert_eq!(
            BigUint::from_u128(p as u128)
                .mul(&BigUint::from_u128(q as u128))
                .to_decimal(),
            "340282366920938460843936948965011886881"
        );
    }

    #[test]
    fn a_sum_with_a_huge_common_denominator_is_exact() {
        // 1 + 1/2 + ... + 1/120 in lowest terms has a denominator of 162 bits, so the sum goes
        // wide on the way up. Taking 1/2 to 1/120 away again leaves exactly 1.
        let mut sum = WideSum::new();
        for k in 1..=120i128 {
            sum.add(r(1, k));
        }
        assert!(sum.is_wide());
        assert_eq!(sum.total().to_rational(), None);
        for k in 2..=120i128 {
            sum.add(r(-1, k));
        }
        assert_eq!(sum.total().to_rational(), Some(r(1, 1)));
        // A wide sum can pass through zero and change sign.
        sum.add(r(-1, 1));
        assert!(sum.total().is_zero());
        sum.add(r(-7, 3));
        assert_eq!(sum.total().to_rational(), Some(r(-7, 3)));
        sum.add(r(8, 3));
        assert_eq!(sum.total().to_rational(), Some(r(1, 3)));

        // The same terms in another order give the same total.
        let mut other = WideSum::new();
        for k in (2..=120i128).rev() {
            other.add(r(-1, k));
        }
        for k in (1..=120i128).rev() {
            other.add(r(1, k));
        }
        assert_eq!(other.total().to_rational(), Some(r(1, 1)));
    }

    #[test]
    fn big_integers_borrow_shift_and_count_across_whole_limbs() {
        let power = |bits: usize| {
            let mut n = BigUint::one();
            n.shl_bits(bits);
            n
        };
        // 2^128 - 1: the borrow passes through a limb whose difference is zero.
        assert_eq!(power(128).sub(&BigUint::one()).to_u128(), Some(u128::MAX));
        assert_eq!(
            power(192).sub(&power(64)).limbs,
            vec![0, u64::MAX, u64::MAX]
        );
        assert_eq!(power(192).sub(&power(192)), BigUint::zero());

        // Shifts by whole limbs, by more, and back.
        let mut x = BigUint::from_u128(0xDEAD_BEEF);
        x.shl_bits(200);
        assert_eq!(x.trailing_zeros(), 200);
        assert_eq!(x.bit_len(), 232);
        x.shr_bits(130);
        x.shr_bits(70);
        assert_eq!(x.to_u128(), Some(0xDEAD_BEEF));
        let mut y = power(128);
        y.shr_bits(128);
        assert_eq!(y, BigUint::one());
        let mut z = BigUint::from_u128(5);
        z.shr_bits(64);
        assert!(z.is_zero());
        assert_eq!(power(64).trailing_zeros(), 64);
        assert_eq!(power(127).add(&power(127)), power(128));

        // Common divisors with more than a limb of trailing zero bits.
        let scaled = |k: u128, bits: usize| BigUint::from_u128(k).mul(&power(bits));
        assert_eq!(BigUint::gcd(&scaled(3, 70), &scaled(5, 65)), power(65));
        assert_eq!(
            BigUint::gcd(&scaled(21, 130), &scaled(35, 200)),
            scaled(7, 130)
        );
        assert_eq!(
            BigUint::gcd(&scaled(35, 200), &scaled(21, 130)),
            scaled(7, 130)
        );
    }

    #[test]
    fn conversion_to_rational_is_exact_at_the_ends_of_i128() {
        let least = Rational::from_int(i128::MIN);
        assert_eq!(
            WideRational::from_rational(r(i128::MAX, 1)).to_rational(),
            Some(r(i128::MAX, 1))
        );
        assert_eq!(
            WideRational::from_rational(least).to_rational(),
            Some(least)
        );
        // A sum that never went wide can end on the least i128.
        let mut sum = WideSum::new();
        sum.add(r(i128::MIN + 1, 1));
        sum.add(r(-1, 1));
        assert!(!sum.is_wide());
        assert_eq!(sum.total().to_rational(), Some(least));

        // One beyond either end does not fit, and prints in full.
        let mut above = WideSum::new();
        above.add(r(i128::MAX, 1));
        above.add(r(1, 1));
        assert!(above.is_wide());
        assert_eq!(above.total().to_rational(), None);
        assert_eq!(
            above.total().to_exact_string(),
            "170141183460469231731687303715884105728"
        );
        let mut below = WideSum::new();
        below.add(least);
        below.add(r(-1, 1));
        assert_eq!(below.total().to_rational(), None);
        assert_eq!(
            below.total().to_exact_string(),
            "-170141183460469231731687303715884105729"
        );
        // Neither does a denominator of 2^127.
        let tiny = WideRational::from_rational(r(1, 1i128 << 126))
            .checked_div(r(2, 1))
            .unwrap();
        assert_eq!(tiny.to_rational(), None);
        assert_eq!(
            tiny.to_exact_string(),
            "1/170141183460469231731687303715884105728"
        );
    }

    #[test]
    fn wide_values_keep_their_sign_and_zero_has_none() {
        // 2 * (2^127 - 1) is an integer beyond i128: no denominator is printed.
        let mut big = WideSum::new();
        big.add(r(i128::MAX, 1));
        big.add(r(i128::MAX, 1));
        assert_eq!(
            big.total().to_exact_string(),
            "340282366920938463463374607431768211454"
        );
        assert_eq!(
            big.total().to_fraction_string(),
            "340282366920938463463374607431768211454/1"
        );
        assert!(big.total().is_positive() && !big.total().is_negative());
        // Its negative, less a third.
        let mut negative = WideSum::new();
        negative.add(r(-i128::MAX, 1));
        negative.add(r(-i128::MAX, 1));
        negative.add(r(-1, 3));
        assert_eq!(
            negative.total().to_exact_string(),
            "-1020847100762815390390123822295304634363/3"
        );
        assert!(negative.total().is_negative() && !negative.total().is_positive());
        assert!(negative.total() < big.total());

        // Zero is neither positive nor negative, however it is reached.
        let zero = WideRational::zero();
        assert!(zero.is_zero() && !zero.is_positive() && !zero.is_negative());
        let divided = zero.checked_div(r(-5, 1)).unwrap();
        assert_eq!(divided, zero);
        assert!(!divided.is_negative());
        assert_eq!(divided.to_fraction_string(), "0/1");

        // A negative value that rounds to zero prints without a sign.
        assert_eq!(
            WideRational::from_rational(r(-1, 400)).to_fixed_decimal(2),
            "0.00"
        );
        assert_eq!(
            WideRational::from_rational(r(-1, 3)).to_fixed_decimal(2),
            "-0.33"
        );

        // Equality with a Rational tells values apart.
        assert_ne!(WideRational::from_rational(r(1, 3)), r(1, 2));
        assert_ne!(big.total(), r(1, 1));
        assert_ne!(WideRational::from_rational(r(1, 3)), r(-1, 3));

        // Multiplying by an integer.
        assert_eq!(WideRational::from_rational(r(-1, 6)).times(3), r(-1, 2));
        assert_eq!(
            WideRational::from_rational(r(1, 3))
                .times(100)
                .to_fixed_decimal(2),
            "33.33"
        );
        assert_eq!(big.total().times(0), Rational::ZERO);
    }

    #[test]
    fn wide_rationals_compare_divide_and_print() {
        let (p, q) = (
            18_446_744_073_709_551_557i128,
            18_446_744_073_709_551_533i128,
        );
        let mut small = WideSum::new();
        small.add(r(1, p));
        small.add(r(1, q));
        let tiny = small.total();
        let mut big = WideSum::new();
        big.add(r(1, p));
        big.add(r(1, q));
        big.add(r(1, 3));
        let third_and_a_bit = big.total();

        assert!(tiny < third_and_a_bit);
        assert!(tiny > Rational::ZERO);
        assert!(third_and_a_bit > r(1, 3));
        assert!(third_and_a_bit < r(1, 2));
        assert!(WideRational::from_rational(r(-1, 2)) < tiny);
        assert!(WideRational::from_rational(r(-1, 2)) < WideRational::from_rational(r(-1, 3)));
        assert_eq!(WideRational::from_rational(r(6, 8)), r(3, 4));

        // Dividing by the sum's own value gives one, and by zero is refused.
        assert_eq!(
            WideRational::from_rational(r(3, 4))
                .checked_div(r(3, 4))
                .unwrap(),
            r(1, 1)
        );
        assert_eq!(
            WideRational::from_rational(r(3, 4))
                .checked_div(r(-3, 8))
                .unwrap(),
            r(-2, 1)
        );
        assert_eq!(
            tiny.checked_div(Rational::ZERO),
            Err(RationalError::ZeroDenominator)
        );

        // A value that fits prints as Rational prints it; one that does not prints in full.
        assert_eq!(
            WideRational::from_rational(r(1, 4)).to_exact_string(),
            "0.25"
        );
        assert_eq!(
            WideRational::from_rational(r(1, 3)).to_exact_string(),
            "1/3"
        );
        assert_eq!(
            WideRational::from_rational(r(2, 3)).to_fixed_decimal(2),
            "0.67"
        );
        assert_eq!(
            WideRational::from_rational(r(-5, 2)).to_fixed_decimal(0),
            "-3"
        );
        assert_eq!(
            WideRational::from_rational(r(1, 400)).to_fixed_decimal(2),
            "0.00"
        );
        // 1/3 + 1/p + 1/q is just above a third.
        assert_eq!(third_and_a_bit.to_fixed_decimal(6), "0.333333");
        assert_eq!(tiny.to_fixed_decimal(3), "0.000");
    }

    #[test]
    fn wide_sum_add_wide_matches_absorb_and_canonicalizes_small() {
        let (p, q) = (
            18_446_744_073_709_551_557i128,
            18_446_744_073_709_551_533i128,
        );
        // Dividing a Small rational by a large denominator crosses into Wide without overflowing.
        let wide_a = WideRational::from_rational(r(1, p))
            .checked_div(r(q, 1))
            .unwrap();
        assert_eq!(wide_a.to_rational(), None);

        // Multiplying a Wide value back into i128 range canonicalizes to Small via try_to_rational.
        let reduced_back = wide_a.times(q as u64);
        assert_eq!(reduced_back.to_rational(), Some(r(1, p)));
        assert_eq!(reduced_back, r(1, p));

        // Cancelling opposite Wide terms in a WideSum canonicalizes back to Small zero.
        let wide_neg = WideRational::from_rational(r(-1, p))
            .checked_div(r(q, 1))
            .unwrap();
        let mut cancel = WideSum::new();
        cancel.add_wide(&wide_a);
        cancel.add_wide(&wide_neg);
        assert!(cancel.is_wide());
        assert_eq!(cancel.total(), Rational::ZERO);
        assert_eq!(cancel.total().to_rational(), Some(Rational::ZERO));

        // Adding Small terms through add_wide keeps the fast i128 path (!is_wide).
        let mut small_only = WideSum::new();
        small_only.add_wide(&WideRational::from_rational(r(1, 2)));
        small_only.add_wide(&WideRational::from_rational(r(1, 3)));
        assert!(!small_only.is_wide());
        assert_eq!(small_only.total(), r(5, 6));

        // i128::MIN boundary divisions preserve canonical Small/Wide storage.
        let min_r = Rational::from_int(i128::MIN);
        assert_eq!(
            WideRational::zero().checked_div(min_r).unwrap(),
            Rational::ZERO
        );
        assert_eq!(
            WideRational::from_rational(min_r)
                .checked_div(min_r)
                .unwrap(),
            Rational::ONE
        );
        let pos_min = WideRational::from_rational(min_r)
            .checked_div(Rational::from_int(-1))
            .unwrap();
        assert_eq!(pos_min.to_rational(), None);
        assert_eq!(
            pos_min.to_exact_string(),
            "170141183460469231731687303715884105728"
        );

        // Adding a mix of Small and Wide terms via add_wide equals absorbing equivalent sums.
        let mut via_add_wide = WideSum::new();
        via_add_wide.add_wide(&WideRational::from_rational(r(1, 2)));
        via_add_wide.add_wide(&wide_a);
        via_add_wide.add_wide(&WideRational::from_rational(r(1, 3)));

        let mut s1 = WideSum::new();
        s1.add(r(1, 2));
        let mut s2 = WideSum::new();
        s2.add_wide(&wide_a);
        let mut s3 = WideSum::new();
        s3.add(r(1, 3));
        s1.absorb(&s2);
        s1.absorb(&s3);

        assert_eq!(via_add_wide.total(), s1.total());
        assert!(via_add_wide.total() > r(5, 6));
    }

    #[test]
    fn to_fixed_decimal_clamps_places_to_max_bound() {
        let half = WideRational::from_rational(Rational::new(1, 2).unwrap());
        let s = half.to_fixed_decimal(usize::MAX);
        assert!(s.starts_with("0.5000"));
        assert_eq!(s.len(), 2 + WideRational::MAX_FIXED_DECIMAL_PLACES);
    }

    #[test]
    fn small_to_fixed_decimal_matches_wide_path() {
        let cases = [
            Rational::ZERO,
            Rational::new(1, 2).unwrap(),
            Rational::new(-1, 2).unwrap(),
            Rational::new(-1, 4).unwrap(),
            Rational::new(1, 3).unwrap(),
            Rational::new(2, 3).unwrap(),
            Rational::new(-1, 200).unwrap(),
            Rational::new(999, 1000).unwrap(),
            Rational::from_int(i128::MIN),
            Rational::new(i128::MIN, 3).unwrap(),
            Rational::new(i128::MAX, 3).unwrap(),
            Rational::new(i128::MAX - 1, i128::MAX).unwrap(),
        ];
        for r in cases {
            let w = WideRational::from_rational(r);
            for places in 0..=39 {
                assert_eq!(
                    w.to_fixed_decimal(places),
                    w.to_fixed_decimal_wide(places),
                    "mismatch for {} at places={}",
                    r,
                    places
                );
            }
        }
    }

    #[test]
    fn wide_field_arithmetic_preserves_exactness_past_i128() {
        let max_r = WideRational::from_rational(Rational::from_int(i128::MAX));
        let min_r = WideRational::from_rational(Rational::from_int(i128::MIN));
        let big = max_r.mul(&max_r);
        assert!(big.to_rational().is_none());
        // (max^2) / max == max, canonicalized back to Small.
        assert_eq!(
            big.checked_div_wide(&max_r).unwrap(),
            Rational::from_int(i128::MAX)
        );
        assert_eq!(big.sub(&big), Rational::ZERO);
        assert_eq!(min_r.abs(), min_r.neg());
        assert!(min_r.abs().is_positive());
        assert_eq!(min_r.add(&min_r.abs()), Rational::ZERO);
        assert_eq!(
            max_r.checked_div_wide(&WideRational::zero()),
            Err(RationalError::ZeroDenominator)
        );
    }

    #[test]
    fn simplest_in_open_interval_matches_brute_force_and_handles_70bit_endpoints() {
        assert_eq!(
            WideRational::simplest_in_open_interval(&WideRational::one(), &WideRational::one()),
            None
        );
        assert_eq!(
            WideRational::simplest_in_open_interval(
                &WideRational::from_rational(Rational::new(-3, 2).unwrap()),
                &WideRational::from_rational(Rational::new(2, 3).unwrap()),
            )
            .unwrap(),
            Rational::ZERO
        );
        assert_eq!(
            WideRational::simplest_in_open_interval(
                &WideRational::from_rational(Rational::new(-5, 2).unwrap()),
                &WideRational::from_rational(Rational::new(-1, 2).unwrap()),
            )
            .unwrap(),
            Rational::from_int(-1)
        );
        assert_eq!(
            WideRational::simplest_in_open_interval(
                &WideRational::from_rational(Rational::new(-7, 4).unwrap()),
                &WideRational::from_rational(Rational::new(-5, 4).unwrap()),
            )
            .unwrap(),
            Rational::new(-3, 2).unwrap()
        );

        // Brute-force verify minimality over small denominators.
        let mut pts = Vec::new();
        for d in 1..=8i128 {
            for n in 0..=16i128 {
                let r = Rational::new(n, d).unwrap();
                if !pts.contains(&r) {
                    pts.push(r);
                }
            }
        }
        pts.sort();
        for (i, &lo) in pts.iter().enumerate().take(25) {
            for &hi in pts.iter().skip(i + 1).take(12) {
                let lo_w = WideRational::from_rational(lo);
                let hi_w = WideRational::from_rational(hi);
                let got = WideRational::simplest_in_open_interval(&lo_w, &hi_w)
                    .unwrap()
                    .to_rational()
                    .unwrap();
                assert!(lo < got && got < hi, "expected {} < {} < {}", lo, got, hi);
                // No strictly smaller positive denominator exists inside (lo, hi).
                for d in 1..got.den() {
                    let lo_n = lo.num() * d;
                    let n_min = lo_n.div_euclid(lo.den()) + 1;
                    let cand = Rational::new(n_min, d).unwrap();
                    assert!(
                        !(lo < cand && cand < hi),
                        "found simpler {} (den {}) than {} for ({}, {})",
                        cand,
                        d,
                        got,
                        lo,
                        hi
                    );
                }
            }
        }

        // 70-bit endpoints around 37/100 separated by 1/1000 yield denominator <= 1000.
        let base_den = 1i128 << 70;
        let base_num = ((37i128 * (1i128 << 70)) / 100) + 1;
        let lo_70 = WideRational::from_rational(Rational::new(base_num, base_den).unwrap());
        let step = WideRational::from_rational(Rational::new(1, 1000).unwrap());
        let hi_70 = lo_70.add(&step);
        let simple = WideRational::simplest_in_open_interval(&lo_70, &hi_70)
            .unwrap()
            .to_rational()
            .unwrap();
        assert!(lo_70 < simple && WideRational::from_rational(simple) < hi_70);
        assert!(
            simple.den() <= 1000,
            "expected compact denominator <= 1000, got {}",
            simple
        );
    }
}
