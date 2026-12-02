//! `WideSum` and `WideRational` against reference vectors that `hack/wide-vectors.py` computed
//! with Python's exact integers. Nothing in that script shares code with `src/wide.rs`.

use std::cmp::Ordering;

use graphula_ir::{Rational, WideRational, WideSum};

fn term(text: &str) -> Rational {
    let (n, d) = text.split_once('/').expect("a term is n/d");
    Rational::new(
        n.parse().expect("a numerator inside i128"),
        d.parse().expect("a denominator inside i128"),
    )
    .expect("a non-zero denominator")
}

#[test]
fn wide_sums_match_the_reference_vectors() {
    let mut previous = WideRational::zero();
    let (mut vectors, mut wide, mut beyond_i128) = (0usize, 0usize, 0usize);
    for (index, line) in include_str!("data/wide-vectors.txt").lines().enumerate() {
        let fields: Vec<&str> = line.split('|').collect();
        let [terms, total, fits, fixed, order] = fields.as_slice() else {
            panic!("line {}: expected five fields", index + 1);
        };
        let terms: Vec<Rational> = terms.split(' ').map(term).collect();

        let mut sum = WideSum::new();
        for t in &terms {
            sum.add(*t);
        }
        let got = sum.total();
        assert_eq!(
            got.to_fraction_string(),
            *total,
            "line {}: total",
            index + 1
        );

        // The same terms from the other end give the same total.
        let mut reversed = WideSum::new();
        for t in terms.iter().rev() {
            reversed.add(*t);
        }
        assert_eq!(reversed.total(), got, "line {}: reversed", index + 1);

        assert_eq!(
            got.to_rational().is_some(),
            *fits == "1",
            "line {}: whether the total fits i128",
            index + 1
        );
        if let Some(r) = got.to_rational() {
            assert_eq!(
                got.to_exact_string(),
                r.to_exact_string(),
                "line {}",
                index + 1
            );
            assert_eq!(got, r, "line {}", index + 1);
        } else {
            // A total beyond i128 prints in full, and an integer without a denominator.
            assert_eq!(
                got.to_exact_string(),
                total.strip_suffix("/1").unwrap_or(total),
                "line {}: exact string",
                index + 1
            );
            beyond_i128 += 1;
        }
        assert_eq!(
            got.to_fixed_decimal(6),
            *fixed,
            "line {}: six places",
            index + 1
        );
        let expected = match *order {
            "<" => Ordering::Less,
            "=" => Ordering::Equal,
            ">" => Ordering::Greater,
            other => panic!("line {}: unknown order '{}'", index + 1, other),
        };
        assert_eq!(got.cmp(&previous), expected, "line {}: order", index + 1);

        vectors += 1;
        wide += sum.is_wide() as usize;
        previous = got;
    }
    // A file that lost its hard cases must not pass.
    assert!(
        vectors >= 60 && wide >= 30 && beyond_i128 >= 20,
        "{} vectors, {} that went wide, {} with a total beyond i128",
        vectors,
        wide,
        beyond_i128
    );
}

/// The sum of `terms`, added one by one.
fn sum_of(terms: &[Rational]) -> WideSum {
    let mut sum = WideSum::new();
    for t in terms {
        sum.add(*t);
    }
    sum
}

#[test]
fn two_sums_absorbed_match_the_reference_vectors() {
    // Every vector is cut at every place into a first part and a rest. Each part is summed on its
    // own, one absorbs the other, and the total must be the one Python computed for the whole.
    let (mut checks, mut wide_into_small, mut small_into_wide, mut wide_into_wide) =
        (0usize, 0usize, 0usize, 0usize);
    for (index, line) in include_str!("data/wide-vectors.txt").lines().enumerate() {
        let fields: Vec<&str> = line.split('|').collect();
        let terms: Vec<Rational> = fields[0].split(' ').map(term).collect();
        let total = fields[1];
        for cut in 0..=terms.len() {
            let (first, rest) = (sum_of(&terms[..cut]), sum_of(&terms[cut..]));
            for (into, from) in [(&first, &rest), (&rest, &first)] {
                let mut sum = into.clone();
                sum.absorb(from);
                assert_eq!(
                    sum.total().to_fraction_string(),
                    total,
                    "line {}, cut at {}",
                    index + 1,
                    cut
                );
                checks += 1;
                match (into.is_wide(), from.is_wide()) {
                    (false, true) => wide_into_small += 1,
                    (true, false) => small_into_wide += 1,
                    (true, true) => wide_into_wide += 1,
                    (false, false) => {}
                }
            }
        }
    }
    // Each way of meeting a sum that went wide must be met.
    assert!(
        checks >= 500 && wide_into_small >= 20 && small_into_wide >= 20 && wide_into_wide >= 20,
        "{} checks: {} wide into small, {} small into wide, {} wide into wide",
        checks,
        wide_into_small,
        small_into_wide,
        wide_into_wide
    );
    println!(
        "wide_vectors absorb: {} checks, {} wide into small, {} small into wide, {} wide into wide",
        checks, wide_into_small, small_into_wide, wide_into_wide
    );
}
