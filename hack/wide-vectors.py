#!/usr/bin/env python3
"""Reference vectors for crates/graphula-ir/src/wide.rs, computed with Python's exact integers.

Usage, from the repository root:

    python3 hack/wide-vectors.py > crates/graphula-ir/tests/data/wide-vectors.txt

The output is the same on every run and on every Python 3: the draws use `random.random()`
alone, the one method whose sequence Python keeps fixed for a seed across versions. Each line
holds five fields separated by '|':

    1. the terms of a sum, as n/d separated by spaces, every n and d inside i128;
    2. the total as N/D in lowest terms, with D written even when it is 1;
    3. 1 when N and D both fit i128, else 0;
    4. the total rounded half away from zero to six decimal places;
    5. how the total compares with the total of the line before: <, = or >. The first line
       compares with zero.
"""

import random
from fractions import Fraction

I128_MAX = 2**127 - 1
I128_MIN = -(2**127)

rng = random.Random(20261201)


def fixed(value: Fraction, places: int) -> str:
    scale = 10**places
    q, r = divmod(abs(value.numerator) * scale, value.denominator)
    if 2 * r >= value.denominator:
        q += 1
    sign = "-" if value < 0 and q != 0 else ""
    digits = str(q).rjust(places + 1, "0")
    return f"{sign}{digits[:-places]}.{digits[-places:]}"


def below(n: int) -> int:
    """An integer in [0, n), from as many 53-bit draws as n needs."""
    value = 0
    for _ in range(n.bit_length() // 53 + 2):
        value = (value << 53) | int(rng.random() * 2**53)
    return value % n


def between(lo: int, hi: int) -> int:
    return lo + below(hi - lo + 1)


def signed(limit: int) -> int:
    return between(-limit, limit)


def pick(items):
    return items[below(len(items))]


def small_terms():
    return [(signed(10**6), between(1, 10**4)) for _ in range(between(2, 8))]


def mid_terms():
    primes = [4294967291, 4294967279, 2305843009213693951, 2305843009213693921, 18446744073709551557]
    return [(signed(2**64), pick(primes)) for _ in range(between(2, 6))]


def big_terms():
    return [(signed(2**126), between(2**100, 2**126)) for _ in range(between(2, 5))]


def cancelling_terms():
    terms = big_terms()
    return terms + [(-n, d) for n, d in reversed(terms)] + [(signed(1000), between(1, 99))]


def boundary_vectors():
    return [
        [(I128_MAX, 1), (0, 1)],
        [(I128_MAX, 1), (1, 1)],
        [(I128_MIN + 1, 1), (-1, 1)],
        [(I128_MIN, 1), (-1, 1)],
        [(I128_MAX, 1), (I128_MAX, 1), (-I128_MAX, 1)],
        [(1, 2**126), (1, 2**126)],
        [(1, 2**126), (-1, 2**126 - 1)],
        [(1, 18446744073709551557), (1, 18446744073709551533)],
        # Exactly halfway at six places, either side of zero, rounds away from zero.
        [(1, 2000000)],
        [(-1, 2000000)],
        # Two lines with one total, so that the order field holds an '='.
        [(1, 4), (1, 4)],
        [(1, 3), (1, 6)],
    ]


vectors = boundary_vectors()
for make in (small_terms, mid_terms, big_terms, cancelling_terms):
    vectors.extend(make() for _ in range(14))

previous = Fraction(0)
for terms in vectors:
    total = sum((Fraction(n, d) for n, d in terms), Fraction(0))
    fits = I128_MIN <= total.numerator <= I128_MAX and total.denominator <= I128_MAX
    order = "<" if total < previous else (">" if total > previous else "=")
    print(
        "|".join(
            [
                " ".join(f"{n}/{d}" for n, d in terms),
                f"{total.numerator}/{total.denominator}",
                "1" if fits else "0",
                fixed(total, 6),
                order,
            ]
        )
    )
    previous = total
