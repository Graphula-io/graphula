#!/usr/bin/env python3
"""M10.1 acceptance: every cited figure, and every checked-in witness.

Reimplements the statutory arithmetic with fractions.Fraction. It does not
import hack/gen_cited_reference_pack.py. No binary floating point is used.
"""
from __future__ import annotations

import json
import subprocess
import sys
from collections import Counter
from fractions import Fraction
from pathlib import Path


ROOT = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else Path(__file__).resolve().parents[2]
BIN = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else None

PACK_REL = Path("fixtures") / "cited-reference-pack.json"
WITNESS_REL = Path("fixtures") / "cited-reference-pack-witnesses.json"

NOTICE = "Notice 2023-75, 2023-47 I.R.B. 1256"
REVPROC = "Rev. Proc. 2023-34, 2023-48 I.R.B. 1287"

C_LIMIT_7000 = "Notice 2023-75 (2024 section 219(b)(5)(A) deductible amount $7,000)"
C_CATCHUP_1000 = "Notice 2023-75 (2024 section 219(b)(5)(B)(ii) catch-up remains $1,000)"
C_AGE50_8000 = "IRS Publication 590-A (2024) (Roth contribution limit $8,000 if age 50 or older)"
C_APP_JOINT = "Notice 2023-75 (2024 section 408A(c)(3)(B)(ii)(I) joint return or qualifying widow(er) $230,000)"
C_APP_OTHER = "Notice 2023-75 (2024 section 408A(c)(3)(B)(ii)(II) other than married filing separately $146,000)"
C_APP_MFS = "Notice 2023-75 (2024 section 408A(c)(3)(B)(ii)(III) married filing separately remains $0)"
C_WIDTH_15000 = "26 USC 408A(c)(3)(A) ($15,000 denominator)"
C_WIDTH_10000 = "26 USC 408A(c)(3)(A) ($10,000 denominator for a joint return or married filing separately)"
C_FLOOR = "26 USC 219(g)(2)(B) (dollar limitation not reduced below $200 unless reduced to zero)"
C_ROTH_ZERO = "26 USC 408A(c)(3)(A) (no contribution once modified AGI reaches the phase-out end)"
C_ROUNDED_STEP = "26 USC 219(g)(2)(C)"
C_ROUNDED_AUTH = "26 USC 408A(c)(3)(A)"
C_ROUND_LONG = "26 USC 219(g)(2)(C) (round down to the next lowest multiple of $10)"
C_ROTH_STRUCT = "26 USC 408A(c)(3)(A)"
C_SAVERS_50 = "26 USC 25B(b)(1) (applicable percentage 50%)"
C_SAVERS_20 = "26 USC 25B(b)(1) (applicable percentage 20%)"
C_SAVERS_10 = "26 USC 25B(b)(1) (applicable percentage 10%)"
C_SAVERS_0 = "26 USC 25B(b)(1) (applicable percentage 0%)"

TAX_RATES = [
    ("1/10", Fraction(1, 10)),
    ("3/25", Fraction(3, 25)),
    ("11/50", Fraction(11, 50)),
    ("6/25", Fraction(6, 25)),
    ("8/25", Fraction(8, 25)),
    ("7/20", Fraction(7, 20)),
    ("37/100", Fraction(37, 100)),
]
TAX_TABLES = {
    "1": [23200, 94300, 201050, 383900, 487450, 731200],
    "2": [16550, 63100, 100500, 191950, 243700, 609350],
    "3": [11600, 47150, 100525, 191950, 243725, 609350],
    "4": [11600, 47150, 100525, 191950, 243725, 365600],
}
TAX_STATUTE = {
    "1": "26 USC 1(j)(2)(A)",
    "2": "26 USC 1(j)(2)(B)",
    "3": "26 USC 1(j)(2)(C)",
    "4": "26 USC 1(j)(2)(D)",
}
FILING_TABLE = {
    "joint": "1",
    "qualifying_surviving_spouse": "1",
    "head_of_household": "2",
    "unmarried": "3",
    "married_separate": "4",
}
SAVERS_BANDS = {
    "joint": (46000, 50000, 76500),
    "head_of_household": (34500, 37500, 57375),
    "other": (23000, 25000, 38250),
}
SAVERS_RATES = (
    (Fraction(1, 2), "fifty_percent", C_SAVERS_50),
    (Fraction(1, 5), "twenty_percent", C_SAVERS_20),
    (Fraction(1, 10), "ten_percent", C_SAVERS_10),
    (Fraction(0), "zero_percent", C_SAVERS_0),
)


class CheckError(AssertionError):
    pass


def fail(message: str) -> None:
    raise CheckError(message)


def frac(value) -> Fraction:
    if value is None:
        fail("missing rational")
    return Fraction(str(value))


def roth_schedule(filing: str, lived_apart: str) -> tuple[int, int]:
    if filing in ("joint", "qualifying_surviving_spouse"):
        return 230000, 10000
    if filing == "married_separate" and lived_apart == "no":
        return 0, 10000
    return 146000, 15000


def statutory_roth(magi: Fraction, filing: str, age_50: str, lived_apart: str) -> int:
    start, width = roth_schedule(filing, lived_apart)
    limit = 8000 if age_50 == "yes" else 7000
    if magi >= start + width:
        return 0
    if magi <= start:
        return limit
    reduction = Fraction(limit) * (magi - start) / width
    if reduction < 0:
        fail("negative Roth reduction")
    rounded = (reduction.numerator // (10 * reduction.denominator)) * 10
    remaining = limit - rounded
    if 0 < remaining < 200:
        return 200
    return remaining


def savers_class(filing: str) -> str:
    if filing == "joint":
        return "joint"
    if filing == "head_of_household":
        return "head_of_household"
    return "other"


def statutory_savers(magi: Fraction, filing: str, contributions: Fraction) -> tuple[Fraction, str, str]:
    a, b, c = SAVERS_BANDS[savers_class(filing)]
    if magi <= a:
        rate, tier, cite = SAVERS_RATES[0]
    elif magi <= b:
        rate, tier, cite = SAVERS_RATES[1]
    elif magi <= c:
        rate, tier, cite = SAVERS_RATES[2]
    else:
        rate, tier, cite = SAVERS_RATES[3]
    base = contributions if contributions < 2000 else Fraction(2000)
    if base < 0:
        fail("negative saver's contributions are outside the checked scenarios")
    return rate * base, tier, cite


def tax_tiers(table: str) -> list[tuple[Fraction | None, Fraction]]:
    ceilings = TAX_TABLES[table]
    tiers: list[tuple[Fraction | None, Fraction]] = []
    for ceiling, (_text, rate) in zip(ceilings, TAX_RATES[:-1]):
        tiers.append((Fraction(ceiling), rate))
    tiers.append((None, TAX_RATES[-1][1]))
    return tiers


def statutory_tax(taxable_income: Fraction, filing: str) -> Fraction:
    u = taxable_income if taxable_income > 0 else Fraction(0)
    total = Fraction(0)
    floor = Fraction(0)
    for up, rate in tax_tiers(FILING_TABLE[filing]):
        if up is None:
            total += rate * (u - floor)
            break
        span = min(u, up) - floor
        if span > 0:
            total += rate * span
        if u <= up:
            break
        floor = up
    return total


def statutory_std(filing: str) -> int:
    return {
        "joint": 29200,
        "qualifying_surviving_spouse": 29200,
        "head_of_household": 21900,
        "unmarried": 14600,
        "married_separate": 14600,
    }[filing]


def assert_published_anchors() -> None:
    """Publication figures the formula must reproduce before any CLI call."""
    anchors = [
        (Fraction(0), "unmarried", "no", "no", 7000),
        (Fraction(146000), "unmarried", "no", "no", 7000),
        (Fraction(1022149, 7), "unmarried", "no", "no", 7000),
        (Fraction(1022150, 7), "unmarried", "no", "no", 6990),
        (Fraction(147000), "unmarried", "no", "no", 6540),
        (Fraction(160550), "unmarried", "no", "no", 210),
        (Fraction(1123999, 7), "unmarried", "no", "no", 210),
        (Fraction(1124000, 7), "unmarried", "no", "no", 200),
        (Fraction(160572), "unmarried", "no", "no", 200),
        (Fraction(161000), "unmarried", "no", "no", 0),
        (Fraction(160624), "unmarried", "yes", "no", 210),
        (Fraction(160625), "unmarried", "yes", "no", 200),
        (Fraction(100000), "unmarried", "yes", "no", 8000),
        (Fraction(1678000, 7), "joint", "no", "no", 200),
        (Fraction(240000), "joint", "no", "no", 0),
        (Fraction(0), "married_separate", "no", "no", 7000),
        (Fraction(100, 7), "married_separate", "no", "no", 6990),
        (Fraction(68000, 7), "married_separate", "no", "no", 200),
        (Fraction(10000), "married_separate", "no", "no", 0),
        (Fraction(100000), "married_separate", "no", "no", 0),
        (Fraction(100000), "married_separate", "no", "yes", 7000),
        (Fraction(200000), "qualifying_surviving_spouse", "no", "no", 7000),
    ]
    for magi, filing, age, apart, expected in anchors:
        got = statutory_roth(magi, filing, age, apart)
        if got != expected:
            fail(f"Roth anchor magi={magi} {filing} age_50={age} lived_apart={apart}: {got} != {expected}")
    tax_anchors = [
        (Fraction(47150), "unmarried", Fraction(5426)),
        (Fraction(50000), "unmarried", Fraction(6053)),
        (Fraction(609350), "unmarried", Fraction("183647.25")),
        (Fraction(100000), "joint", Fraction(12106)),
        (Fraction(731200), "joint", Fraction("196669.50")),
        (Fraction(16550), "head_of_household", Fraction(1655)),
        (Fraction(243725), "married_separate", Fraction("55678.50")),
        (Fraction(365600), "married_separate", Fraction("98334.75")),
        (Fraction(100000), "qualifying_surviving_spouse", Fraction(12106)),
    ]
    for ti, filing, expected in tax_anchors:
        got = statutory_tax(ti, filing)
        if got != expected:
            fail(f"tax anchor TI={ti} {filing}: {got} != {expected}")
    credit, tier, _cite = statutory_savers(Fraction(46001, 2), "unmarried", Fraction(2000))
    if credit != 400 or tier != "twenty_percent":
        fail(f"saver's 20% band anchor: {credit} {tier}")
    credit, tier, _cite = statutory_savers(Fraction(23000), "unmarried", Fraction(5000))
    if credit != 1000 or tier != "fifty_percent":
        fail(f"saver's cap anchor: {credit} {tier}")
    credit, tier, _cite = statutory_savers(Fraction(24000), "qualifying_surviving_spouse", Fraction(2000))
    if credit != 400 or tier != "twenty_percent":
        fail("qualifying surviving spouse saver's credit must use the all-other-filers band")
    credit, _tier, _cite = statutory_savers(Fraction(24000), "joint", Fraction(2000))
    if credit != 1000:
        fail("joint saver's credit at MAGI 24000 must still be the 50% band")


def expected_roth_cuts() -> list[Fraction]:
    families = (
        (7000, 146000, 15000),
        (8000, 146000, 15000),
        (7000, 230000, 10000),
        (8000, 230000, 10000),
        (7000, 0, 10000),
        (8000, 0, 10000),
    )
    cuts = []
    for limit, start, width in families:
        steps = (limit - 200) // 10
        for k in range(steps):
            cuts.append(Fraction(start) + Fraction(10 * (k + 1) * width, limit))
    return cuts


def walk_inline(expr, in_roth: bool, required: list[Fraction], derived: list[Fraction]) -> None:
    if isinstance(expr, list):
        for item in expr:
            walk_inline(item, in_roth, required, derived)
        return
    if not isinstance(expr, dict):
        return
    op = expr.get("op")
    if op == "linear_phaseout":
        fail("cited pack must not use linear_phaseout; it cannot state the Roth $10 rounding")
    if op == "cmp" and in_roth:
        lhs = expr.get("lhs")
        rhs = expr.get("rhs")
        if (
            isinstance(lhs, dict)
            and lhs.get("op") == "param"
            and lhs.get("name") == "magi"
            and isinstance(rhs, dict)
            and rhs.get("op") == "const"
        ):
            derived.append(frac(rhs["value"]))
            return
    if op == "const":
        required.append(frac(expr["value"]))
        return
    if op == "scale":
        required.append(frac(expr["factor"]))
    if op == "clamp":
        required.append(frac(expr["min"]))
        required.append(frac(expr["max"]))
    if op == "brackets":
        for tier in expr["tiers"]:
            if tier.get("up_to") is not None:
                required.append(frac(tier["up_to"]))
            required.append(frac(tier["rate"]))
    for value in expr.values():
        if isinstance(value, (dict, list)):
            walk_inline(value, in_roth, required, derived)


def check_citations(pack: dict) -> None:
    nodes = pack["nodes"]
    ids = [n["id"] for n in nodes]
    if len(ids) != len(set(ids)):
        fail("duplicate node id")
    by_id = {n["id"]: n for n in nodes}
    const_nodes = []
    for n in nodes:
        cites = n.get("citations")
        if not isinstance(cites, list) or not cites:
            fail(f"node {n['id']} has no citations")
        for cite in cites:
            if not isinstance(cite, str) or not cite.strip():
                fail(f"node {n['id']} has an empty citation")
            if "synthetic" in cite.lower():
                fail(f"node {n['id']} citation contains 'synthetic': {cite}")
        if n["expr"].get("op") == "const":
            const_nodes.append(n)

    required: list[tuple[str, Fraction]] = []
    derived: list[Fraction] = []
    for n in nodes:
        bag: list[Fraction] = []
        local_derived: list[Fraction] = []
        walk_inline(n["expr"], n["id"] == "roth_ira_contribution_limit", bag, local_derived)
        if n["id"] != "roth_ira_contribution_limit" and local_derived:
            fail("derived Roth cuts appeared outside the Roth node")
        derived.extend(local_derived)
        for value in bag:
            required.append((n["id"], value))

    if Counter(derived) != Counter(expected_roth_cuts()):
        fail(
            f"Roth inline cuts {len(derived)} do not match the statutory $10 schedule "
            f"({len(expected_roth_cuts())} expected)"
        )

    by_value: dict[Fraction, list[dict]] = {}
    for n in const_nodes:
        by_value.setdefault(frac(n["expr"]["value"]), []).append(n)

    for node_id, value in required:
        cite_set = set(by_id[node_id]["citations"])
        hits = [
            n["id"]
            for n in by_value.get(value, [])
            if set(n["citations"]) <= cite_set
        ]
        if len(hits) != 1:
            fail(
                f"inline {value} in node {node_id} matches {hits or 'no'} cited const "
                f"(need exactly one whose citations are a subset of that node)"
            )

    expected_ids = set()

    def expect_const(nid: str, value: Fraction, must_cite: list[str]) -> None:
        expected_ids.add(nid)
        n = by_id.get(nid)
        if n is None or n["expr"].get("op") != "const":
            fail(f"missing const node {nid}")
        if frac(n["expr"]["value"]) != value:
            fail(f"{nid} value {n['expr']['value']} != {value}")
        have = set(n["citations"])
        for cite in must_cite:
            if cite not in have:
                fail(f"{nid} missing citation {cite}")

    expect_const("roth_limit_7000", Fraction(7000), [C_LIMIT_7000, "26 USC 219(b)(5)(A)"])
    expect_const("roth_catch_up_1000", Fraction(1000), [C_CATCHUP_1000, "26 USC 219(b)(5)(B)"])
    expect_const("roth_floor_200", Fraction(200), [C_FLOOR])
    expect_const("roth_contribution_zero", Fraction(0), [C_ROTH_ZERO])
    expect_const("roth_applicable_joint", Fraction(230000), [C_APP_JOINT])
    expect_const("roth_applicable_other", Fraction(146000), [C_APP_OTHER])
    expect_const("roth_applicable_mfs", Fraction(0), [C_APP_MFS])
    expect_const("roth_width_15000", Fraction(15000), [C_WIDTH_15000])
    expect_const("roth_width_10000", Fraction(10000), [C_WIDTH_10000])
    expect_const("savers_contribution_cap", Fraction(2000), ["26 USC 25B(a) (qualified retirement savings contributions not exceeding $2,000)"])
    expect_const("savers_rate_50", Fraction(1, 2), [C_SAVERS_50])
    expect_const("savers_rate_20", Fraction(1, 5), [C_SAVERS_20])
    expect_const("savers_rate_10", Fraction(1, 10), [C_SAVERS_10])
    expect_const("savers_rate_0", Fraction(0), [C_SAVERS_0])
    expect_const("std_deduction_joint_qss", Fraction(29200), ["Rev. Proc. 2023-34 section 3.15(1) (married filing jointly or surviving spouse $29,200)", "26 USC 63(c)(2)"])
    expect_const("std_deduction_hoh", Fraction(21900), ["Rev. Proc. 2023-34 section 3.15(1) (head of household $21,900)"])
    expect_const("std_deduction_unmarried", Fraction(14600), ["Rev. Proc. 2023-34 section 3.15(1) (unmarried individuals other than surviving spouses and heads of household $14,600)"])
    expect_const("std_deduction_mfs", Fraction(14600), ["Rev. Proc. 2023-34 section 3.15(1) (married individuals filing separate returns $14,600)"])

    for text, rate in TAX_RATES:
        nid = "tax_rate_" + text.replace("/", "_")
        percent = (rate.numerator * 100) // rate.denominator
        expect_const(nid, rate, [f"Rev. Proc. 2023-34 section 3.01 ({percent}% rate)"])
    for table, ceilings in TAX_TABLES.items():
        for ceiling in ceilings:
            nid = f"tax_t{table}_{ceiling}"
            expect_const(
                nid,
                Fraction(ceiling),
                [f"{REVPROC} section 3.01 Table {table} (not over ${ceiling:,})"],
            )
    for klass, ceilings in (
        ("joint", (46000, 50000, 76500)),
        ("hoh", (34500, 37500, 57375)),
        ("other", (23000, 25000, 38250)),
    ):
        for ceiling in ceilings:
            nid = f"savers_{klass}_ceiling_{ceiling}"
            node = by_id.get(nid)
            if node is None:
                fail(f"missing {nid}")
            expect_const(nid, Fraction(ceiling), list(node["citations"]))
            if not any("Notice 2023-75" in c and f"${ceiling:,}" in c for c in node["citations"]):
                fail(f"{nid} does not cite Notice 2023-75 for ${ceiling:,}")

    for value in range(210, 8000, 10):
        nid = f"roth_rounded_{value}"
        expect_const(nid, Fraction(value), [C_ROUNDED_STEP, C_ROUNDED_AUTH])

    age50 = by_id["roth_limit_8000"]
    if age50["expr"].get("op") != "add":
        fail("roth_limit_8000 must be the sum of the $7,000 limit and the $1,000 catch-up")
    if C_AGE50_8000 not in age50["citations"] or C_CATCHUP_1000 not in age50["citations"]:
        fail("roth_limit_8000 citations do not name Publication 590-A and the catch-up")
    for end_id, left, right in (
        ("roth_end_joint", "roth_applicable_joint", "roth_width_10000"),
        ("roth_end_other", "roth_applicable_other", "roth_width_15000"),
        ("roth_end_mfs", "roth_applicable_mfs", "roth_width_10000"),
    ):
        expr = by_id[end_id]["expr"]
        if expr.get("op") != "add" or expr["lhs"] != {"op": "ref", "node": left} or expr["rhs"] != {"op": "ref", "node": right}:
            fail(f"{end_id} is not applicable + statutory width")

    roth = by_id["roth_ira_contribution_limit"]
    for cite in (C_ROTH_STRUCT, C_ROUND_LONG, NOTICE, "26 USC 408A(c)(3)(C)"):
        if cite not in roth["citations"]:
            fail(f"Roth node missing {cite}")

    extra = [n["id"] for n in const_nodes if n["id"] not in expected_ids]
    if extra:
        fail(f"const nodes without a published or rounded-step identity: {extra[:8]}")

    for nid, value in (
        ("savers_tier_50", "fifty_percent"),
        ("savers_tier_20", "twenty_percent"),
        ("savers_tier_10", "ten_percent"),
        ("savers_tier_0", "zero_percent"),
    ):
        n = by_id[nid]
        if n["expr"].get("op") != "sym" or n["expr"].get("value") != value:
            fail(f"{nid} is not sym {value}")


def resolve_bin() -> Path:
    if BIN is not None:
        return BIN
    target = Path(sys.argv[0])  # placate linters; real lookup follows
    del target
    import os
    target_dir = os.environ.get("CARGO_TARGET_DIR")
    candidates = []
    if target_dir:
        candidates.append(Path(target_dir) / "debug" / "graphula")
    candidates.append(ROOT / "target" / "debug" / "graphula")
    for candidate in candidates:
        if candidate.is_file():
            return candidate
    fail("graphula binary not found; pass it as argv[2]")
    raise AssertionError("unreachable")


def run_cli(bin_path: Path, args: list[str]) -> dict:
    proc = subprocess.run(
        [str(bin_path), *args],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        fail(
            f"graphula {' '.join(args[:4])} exited {proc.returncode}\n"
            f"{proc.stderr[-2000:]}"
        )
    return json.loads(proc.stdout)


def contains(interval: dict, point: Fraction) -> bool:
    lo = frac(interval["lo"])
    hi = frac(interval["hi"])
    if point < lo or point > hi:
        return False
    if point == lo and not interval["lo_inclusive"]:
        return False
    if point == hi and not interval["hi_inclusive"]:
        return False
    return True


def midpoint(interval: dict) -> Fraction:
    lo = frac(interval["lo"])
    hi = frac(interval["hi"])
    if lo == hi:
        return lo
    return (lo + hi) / 2


def formula_at(formula: dict, point: Fraction):
    if formula.get("status") != "determined":
        fail(f"formula status {formula.get('status')}")
    if formula.get("type") == "num":
        return frac(formula["slope"]) * point + frac(formula["intercept"])
    if formula.get("type") == "sym":
        return formula["sym"]
    fail(f"unsupported formula type {formula.get('type')}")
    raise AssertionError("unreachable")


def expected_output(output: str, circ: dict, params: dict, point_name: str, point: Fraction):
    filing = circ["filing_status"]
    if output == "roth_ira_contribution_limit":
        if point_name != "magi":
            point = frac(params["magi"])
        return statutory_roth(point, filing, circ["age_50"], circ["lived_apart_all_year"])
    if output == "savers_credit":
        magi = point if point_name == "magi" else frac(params["magi"])
        contrib = frac(params["qualified_savings_contributions"])
        credit, _tier, _cite = statutory_savers(magi, filing, contrib)
        return credit
    if output == "savers_credit_tier":
        magi = point if point_name == "magi" else frac(params["magi"])
        _credit, tier, _cite = statutory_savers(magi, filing, frac(params["qualified_savings_contributions"]))
        return tier
    if output == "ordinary_income_tax":
        ti = point if point_name == "taxable_income" else frac(params["taxable_income"])
        return statutory_tax(ti, filing)
    if output == "basic_standard_deduction":
        return Fraction(statutory_std(filing))
    fail(f"unknown output {output}")
    raise AssertionError("unreachable")


def value_cites(output: str, value, circ: dict) -> list[str]:
    if output != "roth_ira_contribution_limit":
        return []
    if value == 200:
        return [C_FLOOR]
    if value == 0:
        return [C_ROTH_ZERO]
    if value == 8000:
        return [C_AGE50_8000, C_LIMIT_7000, C_CATCHUP_1000]
    if value == 7000 and circ["age_50"] == "no":
        return [C_LIMIT_7000]
    if isinstance(value, int) and value % 10 == 0 and 210 <= value <= 7990:
        return [C_ROUNDED_STEP]
    fail(f"unexpected Roth regime value {value}")
    raise AssertionError("unreachable")


def absent_on_full_limit(value, circ: dict) -> list[str]:
    if value == 7000 and circ["age_50"] == "no":
        return [C_ROUNDED_STEP]
    if value == 8000:
        return [C_ROUNDED_STEP]
    return []


class AtlasCache:
    def __init__(self, bin_path: Path, pack: str):
        self.bin_path = bin_path
        self.pack = pack
        self.cache: dict[tuple, dict] = {}

    def get(self, circ: dict, params: dict, axis: str, lo: str, hi: str, output: str) -> dict:
        fixed = tuple(sorted((k, v) for k, v in params.items() if k != axis))
        circ_key = tuple(sorted(circ.items()))
        key = (circ_key, fixed, axis, lo, hi, output)
        if key not in self.cache:
            args = [
                "atlas", self.pack,
                "--axis", axis, "--min", lo, "--max", hi,
                "--output", output, "--json",
            ]
            for name, value in circ.items():
                args.extend(["--circumstance", f"{name}={value}"])
            for name, value in fixed:
                args.extend(["--param", f"{name}={value}"])
            self.cache[key] = run_cli(self.bin_path, args)
        return self.cache[key]


def regime_for(atlas: dict, point: Fraction) -> dict:
    hits = [r for r in atlas["regimes"] if contains(r["interval"], point)]
    if len(hits) != 1:
        fail(f"point {point} is in {len(hits)} regimes")
    return hits[0]


def check_witnesses(bin_path: Path, pack_name: str, witnesses: list[dict], cache: AtlasCache) -> None:
    for witness in witnesses:
        circ = witness["circumstances"]
        params = witness["params"]
        output = witness["output"]
        point = frac(params[witness["atlas"]["axis"]])
        statute = expected_output(output, circ, params, witness["atlas"]["axis"], point)
        expected = witness["expected"]
        if expected["status"] != "determined":
            fail(f"{witness['id']} is not determined")
        if "value" in expected:
            if frac(expected["value"]) != statute:
                fail(f"{witness['id']} witness {expected['value']} != statute {statute}")
        elif expected.get("sym") != statute:
            fail(f"{witness['id']} witness sym {expected.get('sym')} != statute {statute}")
        else:
            pass
        args = ["eval", pack_name, "--json", "--output", output]
        for name, value in circ.items():
            args.extend(["--circumstance", f"{name}={value}"])
        for name, value in params.items():
            args.extend(["--param", f"{name}={value}"])
        ev = run_cli(bin_path, args)
        if ev.get("defaulted"):
            fail(f"{witness['id']} defaulted {ev['defaulted']}")
        got = ev["outputs"][output]
        if "value" in expected:
            if got.get("status") != "determined" or frac(got["value"]) != frac(expected["value"]):
                fail(f"{witness['id']} eval {got} != {expected}")
        else:
            if got.get("sym") != expected["sym"]:
                fail(f"{witness['id']} eval sym {got} != {expected['sym']}")
        cites = set(ev["citations"])
        for source in witness["sources"]:
            if source not in cites:
                fail(f"{witness['id']} eval missing source {source}")
        atlas = cache.get(
            circ, params, witness["atlas"]["axis"],
            witness["atlas"]["min"], witness["atlas"]["max"], output,
        )
        if atlas.get("defaulted"):
            fail(f"{witness['id']} atlas defaulted {atlas['defaulted']}")
        regime = regime_for(atlas, point)
        closed = formula_at(regime["outputs"][output]["formula"], point)
        if closed != statute:
            fail(f"{witness['id']} atlas closed form {closed} != {statute}")
        regime_cites = set(regime["citations"])
        if not regime_cites:
            fail(f"{witness['id']} regime has no citations")
        for source in witness["sources"]:
            if source not in regime_cites:
                fail(f"{witness['id']} regime missing source {source}")


def audit_regimes(cache: AtlasCache) -> list[str]:
    """Recompute every regime midpoint on the discriminating sweeps."""
    lines = []
    base_params = {
        "magi": "0",
        "taxable_income": "0",
        "qualified_savings_contributions": "2000",
    }
    sweeps = [
        ("roth unmarried under 50", "roth_ira_contribution_limit", "magi", "0", "250000",
         {"filing_status": "unmarried", "age_50": "no", "lived_apart_all_year": "no"}, base_params),
        ("roth unmarried age 50", "roth_ira_contribution_limit", "magi", "0", "250000",
         {"filing_status": "unmarried", "age_50": "yes", "lived_apart_all_year": "no"}, base_params),
        ("roth joint under 50", "roth_ira_contribution_limit", "magi", "0", "250000",
         {"filing_status": "joint", "age_50": "no", "lived_apart_all_year": "no"}, base_params),
        ("roth mfs lived with spouse under 50", "roth_ira_contribution_limit", "magi", "0", "250000",
         {"filing_status": "married_separate", "age_50": "no", "lived_apart_all_year": "no"}, base_params),
        ("savers unmarried", "savers_credit", "magi", "0", "250000",
         {"filing_status": "unmarried", "age_50": "no", "lived_apart_all_year": "no"}, base_params),
        ("savers unmarried tier", "savers_credit_tier", "magi", "0", "250000",
         {"filing_status": "unmarried", "age_50": "no", "lived_apart_all_year": "no"}, base_params),
        ("savers joint", "savers_credit", "magi", "0", "250000",
         {"filing_status": "joint", "age_50": "no", "lived_apart_all_year": "no"}, base_params),
        ("savers head of household", "savers_credit", "magi", "0", "250000",
         {"filing_status": "head_of_household", "age_50": "no", "lived_apart_all_year": "no"}, base_params),
        ("tax unmarried", "ordinary_income_tax", "taxable_income", "0", "800000",
         {"filing_status": "unmarried", "age_50": "no", "lived_apart_all_year": "no"}, base_params),
        ("tax joint", "ordinary_income_tax", "taxable_income", "0", "800000",
         {"filing_status": "joint", "age_50": "no", "lived_apart_all_year": "no"}, base_params),
        ("tax head of household", "ordinary_income_tax", "taxable_income", "0", "800000",
         {"filing_status": "head_of_household", "age_50": "no", "lived_apart_all_year": "no"}, base_params),
        ("tax married filing separately", "ordinary_income_tax", "taxable_income", "0", "800000",
         {"filing_status": "married_separate", "age_50": "no", "lived_apart_all_year": "no"}, base_params),
        ("standard deduction unmarried", "basic_standard_deduction", "magi", "0", "250000",
         {"filing_status": "unmarried", "age_50": "no", "lived_apart_all_year": "no"}, base_params),
    ]
    for label, output, axis, lo, hi, circ, params in sweeps:
        atlas = cache.get(circ, params, axis, lo, hi, output)
        regimes = atlas["regimes"]
        if not regimes:
            fail(f"{label} produced no regimes")
        for regime in regimes:
            if not regime["citations"]:
                fail(f"{label} regime {regime['interval']['notation']} has no citations")
            mid = midpoint(regime["interval"])
            if not contains(regime["interval"], mid):
                fail(f"midpoint {mid} left {regime['interval']['notation']}")
            got = formula_at(regime["outputs"][output]["formula"], mid)
            want = expected_output(output, circ, params, axis, mid)
            if got != want:
                fail(
                    f"{label} {regime['interval']['notation']} midpoint {mid}: "
                    f"atlas {got} != statute {want}"
                )
            if output == "roth_ira_contribution_limit":
                have = set(regime["citations"])
                for cite in value_cites(output, want, circ):
                    if cite not in have:
                        fail(f"{label} value {want} missing {cite}")
                for cite in absent_on_full_limit(want, circ):
                    if cite in have:
                        fail(f"{label} full-limit regime incorrectly cites {cite}")
            if output == "savers_credit":
                _credit, _tier, cite = statutory_savers(
                    mid, circ["filing_status"], frac(params["qualified_savings_contributions"])
                )
                if cite not in regime["citations"]:
                    fail(f"{label} missing rate citation {cite}")
            if output == "savers_credit_tier":
                _credit, tier, cite = statutory_savers(
                    mid, circ["filing_status"], frac(params["qualified_savings_contributions"])
                )
                if tier != got:
                    fail(f"{label} tier {got} != {tier}")
                if cite not in regime["citations"]:
                    fail(f"{label} missing tier citation {cite}")
            if output == "ordinary_income_tax":
                table = FILING_TABLE[circ["filing_status"]]
                needle = f"{REVPROC} section 3.01 Table {table}"
                if needle not in regime["citations"] or TAX_STATUTE[table] not in regime["citations"]:
                    fail(f"{label} regime missing table citation")
        noun = "regime" if len(regimes) == 1 else "regimes"
        lines.append(f"{label}: {len(regimes)} {noun} on {axis} [{lo}, {hi}]")
    return lines


def main() -> None:
    assert_published_anchors()
    pack_path = ROOT / PACK_REL
    witness_path = ROOT / WITNESS_REL
    pack = json.loads(pack_path.read_text(encoding="utf-8"))
    witness_doc = json.loads(witness_path.read_text(encoding="utf-8"))
    if pack.get("schema") != "graphula/v1":
        fail("pack schema")
    if "linear_phaseout" in pack_path.read_text(encoding="utf-8"):
        fail("pack text contains linear_phaseout")
    check_citations(pack)
    bin_path = resolve_bin()
    validated = run_cli(bin_path, ["validate", str(PACK_REL), "--json"])
    if validated.get("valid") is not True or validated.get("id") != pack["id"]:
        fail(f"validate --json did not accept the pack: {validated}")
    witnesses = witness_doc["witnesses"]
    if len(witnesses) < 40:
        fail(f"expected a substantial witness list, found {len(witnesses)}")
    cache = AtlasCache(bin_path, str(PACK_REL))
    check_witnesses(bin_path, str(PACK_REL), witnesses, cache)
    lines = audit_regimes(cache)
    print(f"[m10.1] {len(pack['nodes'])} nodes, every node and constant cited")
    print(f"[m10.1] {len(witnesses)} witnesses reproduced by eval and atlas")
    for line in lines:
        print(f"[m10.1] {line}")
    print(f"[m10.1] atlas invocations: {len(cache.cache)}")


if __name__ == "__main__":
    try:
        main()
    except CheckError as exc:
        print(f"FAIL: {exc}", file=sys.stderr)
        sys.exit(1)
