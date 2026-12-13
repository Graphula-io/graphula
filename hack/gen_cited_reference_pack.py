#!/usr/bin/env python3
"""Generate the M10.1 cited 2024 reference pack and its witness list.

See docs/design/m10-cited-reference-pack.md. Arithmetic is fractions.Fraction.
No binary float is written into either JSON file.
"""
from __future__ import annotations

import json
from fractions import Fraction
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PACK_PATH = ROOT / "fixtures" / "cited-reference-pack.json"
WITNESS_PATH = ROOT / "fixtures" / "cited-reference-pack-witnesses.json"

NOTICE = "Notice 2023-75, 2023-47 I.R.B. 1256"
REVPROC = "Rev. Proc. 2023-34, 2023-48 I.R.B. 1287"
PUB590 = "IRS Publication 590-A (2024)"

# Figure-specific citation strings. The acceptance checker requires these
# exact strings on the named nodes and on the witnesses that cite them.
C_LIMIT_7000 = (
    "Notice 2023-75 (2024 section 219(b)(5)(A) deductible amount $7,000)"
)
C_CATCHUP_1000 = (
    "Notice 2023-75 (2024 section 219(b)(5)(B)(ii) catch-up remains $1,000)"
)
C_AGE50_8000 = (
    "IRS Publication 590-A (2024) (Roth contribution limit $8,000 if age 50 or older)"
)
C_APP_JOINT = (
    "Notice 2023-75 (2024 section 408A(c)(3)(B)(ii)(I) joint return or qualifying widow(er) $230,000)"
)
C_APP_OTHER = (
    "Notice 2023-75 (2024 section 408A(c)(3)(B)(ii)(II) other than married filing separately $146,000)"
)
C_APP_MFS = (
    "Notice 2023-75 (2024 section 408A(c)(3)(B)(ii)(III) married filing separately remains $0)"
)
C_WIDTH_15000 = "26 USC 408A(c)(3)(A) ($15,000 denominator)"
C_WIDTH_10000 = (
    "26 USC 408A(c)(3)(A) ($10,000 denominator for a joint return or married filing separately)"
)
C_RANGE_JOINT = (
    "Notice 2023-75 (2024 section 408A(c)(3)(A) phase-out range joint or qualifying surviving spouse $230,000 to $240,000)"
)
C_RANGE_OTHER = (
    "Notice 2023-75 (2024 section 408A(c)(3)(A) phase-out range singles and heads of household $146,000 to $161,000)"
)
C_RANGE_MFS = (
    "Notice 2023-75 (2024 section 408A(c)(3)(A) phase-out range married filing separately $0 to $10,000)"
)
C_QSS_ROTH = (
    "IRS Publication 590-A (2024) Table 2-1 (qualifying surviving spouse shares the joint $230,000 to $240,000 Roth range)"
)
C_LIVED_APART = "26 USC 219(g)(4) (married filing separately and living apart all year is not treated as married)"
C_ROTH_STRUCT = "26 USC 408A(c)(3)(A)"
C_ROTH_MARITAL = "26 USC 408A(c)(3)(C)"
C_ROUND = "26 USC 219(g)(2)(C) (round down to the next lowest multiple of $10)"
C_FLOOR = "26 USC 219(g)(2)(B) (dollar limitation not reduced below $200 unless reduced to zero)"
C_ROTH_ZERO = "26 USC 408A(c)(3)(A) (no contribution once modified AGI reaches the phase-out end)"
C_ROUNDED_STEP = "26 USC 219(g)(2)(C)"
C_ROUNDED_AUTH = "26 USC 408A(c)(3)(A)"

C_SAVERS_CAP = "26 USC 25B(a) (qualified retirement savings contributions not exceeding $2,000)"
C_SAVERS_50 = "26 USC 25B(b)(1) (applicable percentage 50%)"
C_SAVERS_20 = "26 USC 25B(b)(1) (applicable percentage 20%)"
C_SAVERS_10 = "26 USC 25B(b)(1) (applicable percentage 10%)"
C_SAVERS_0 = "26 USC 25B(b)(1) (applicable percentage 0%)"

def savers_threshold(klass: str, which: str, dollars: str) -> str:
    return (
        f"Notice 2023-75 (2024 section 25B(b)(1) {klass}, {which} ${dollars})"
    )


C_TAX_RATE = {
    "1/10": "Rev. Proc. 2023-34 section 3.01 (10% rate)",
    "3/25": "Rev. Proc. 2023-34 section 3.01 (12% rate)",
    "11/50": "Rev. Proc. 2023-34 section 3.01 (22% rate)",
    "6/25": "Rev. Proc. 2023-34 section 3.01 (24% rate)",
    "8/25": "Rev. Proc. 2023-34 section 3.01 (32% rate)",
    "7/20": "Rev. Proc. 2023-34 section 3.01 (35% rate)",
    "37/100": "Rev. Proc. 2023-34 section 3.01 (37% rate)",
}

C_STD_JOINT = (
    "Rev. Proc. 2023-34 section 3.15(1) (married filing jointly or surviving spouse $29,200)"
)
C_STD_HOH = "Rev. Proc. 2023-34 section 3.15(1) (head of household $21,900)"
C_STD_SINGLE = (
    "Rev. Proc. 2023-34 section 3.15(1) (unmarried individuals other than surviving spouses and heads of household $14,600)"
)
C_STD_MFS = (
    "Rev. Proc. 2023-34 section 3.15(1) (married individuals filing separate returns $14,600)"
)
C_STD_STATUTE = "26 USC 63(c)(2)"


def rat(value) -> str:
    fraction = value if isinstance(value, Fraction) else Fraction(value)
    if fraction.denominator == 1:
        return str(fraction.numerator)
    return f"{fraction.numerator}/{fraction.denominator}"


def node(nid: str, expr: dict, citations: list[str], description: str) -> dict:
    if not citations or any(not c.strip() for c in citations):
        raise SystemExit(f"node {nid} has an empty citation")
    if any("synthetic" in c.lower() for c in citations):
        raise SystemExit(f"node {nid} citation contains 'synthetic'")
    return {
        "id": nid,
        "description": description,
        "citations": list(citations),
        "expr": expr,
    }


def const(nid: str, value, citations: list[str], description: str) -> dict:
    return node(
        nid,
        {"op": "const", "value": rat(value)},
        citations,
        description,
    )


def sym(nid: str, value: str, citations: list[str], description: str) -> dict:
    return node(nid, {"op": "sym", "value": value}, citations, description)


def ref(nid: str) -> dict:
    return {"op": "ref", "node": nid}


def cmp_lt_magi(rhs: dict) -> dict:
    return {
        "op": "cmp",
        "cmp": "<",
        "lhs": {"op": "param", "name": "magi"},
        "rhs": rhs,
    }


def cmp_le_magi(rhs: dict) -> dict:
    return {
        "op": "cmp",
        "cmp": "<=",
        "lhs": {"op": "param", "name": "magi"},
        "rhs": rhs,
    }


def circumstance_eq(name: str, value: str) -> dict:
    return {"op": "circumstance_eq", "name": name, "value": value}


def first_match(label: str, cases: list[dict], default: dict) -> dict:
    return {
        "op": "first_match",
        "label": label,
        "cases": cases,
        "default": default,
    }


def statutory_roth(magi: Fraction, limit: int, start: int, width: int) -> int:
    """26 USC 408A(c)(3)(A) with 219(g)(2)(C) and (B). Integer result."""
    end = start + width
    if magi >= end:
        return 0
    if magi <= start:
        return limit
    reduction = Fraction(limit) * (magi - start) / width
    # floor(reduction / 10) * 10, reduction >= 0.
    rounded = (reduction.numerator // (10 * reduction.denominator)) * 10
    remaining = limit - rounded
    if 0 < remaining < 200:
        return 200
    return remaining


def staircase_cases(label: str, limit: int, start: int, width: int, end_id: str, full_id: str) -> list[dict]:
    steps = (limit - 200) // 10
    cases = []
    for k in range(steps):
        upper = Fraction(start) + Fraction(10 * (k + 1) * width, limit)
        value = limit - 10 * k
        if k == 0:
            then = ref(full_id)
            piece = "full"
        elif value == 7000 and limit != 7000:
            then = ref("roth_rounded_7000")
            piece = "7000"
        else:
            then = ref(f"roth_rounded_{value}")
            piece = str(value)
        cases.append(
            {
                "name": f"{label}_{piece}",
                "cond": cmp_lt_magi({"op": "const", "value": rat(upper)}),
                "then": then,
            }
        )
    cases.append(
        {
            "name": f"{label}_floor",
            "cond": cmp_lt_magi(ref(end_id)),
            "then": ref("roth_floor_200"),
        }
    )
    return cases


def age_when(label: str, limit_u50: int, limit_a50: int, start: int, width: int, end_id: str, full_u50: str, full_a50: str) -> dict:
    under = first_match(
        f"{label}_u50",
        staircase_cases(f"{label}_u50", limit_u50, start, width, end_id, full_u50),
        ref("roth_contribution_zero"),
    )
    over = first_match(
        f"{label}_a50",
        staircase_cases(f"{label}_a50", limit_a50, start, width, end_id, full_a50),
        ref("roth_contribution_zero"),
    )
    return {
        "op": "when",
        "label": f"{label}_age",
        "cond": circumstance_eq("age_50", "yes"),
        "then": over,
        "else": under,
    }


def check_staircase(limit: int, start: int, width: int) -> None:
    """Sample every piece, including both sides of each cut, against the statute."""
    steps = (limit - 200) // 10
    points = [Fraction(start) - 1, Fraction(start), Fraction(0)]
    for k in range(steps):
        upper = Fraction(start) + Fraction(10 * (k + 1) * width, limit)
        points.append(upper)
        points.append(upper - Fraction(1, 10**6))
    end = Fraction(start + width)
    points.extend([end, end - Fraction(1, 10**6), end + 1, Fraction(start + width + 50000)])
    # Walk the same cuts the JSON will contain.
    for magi in points:
        walked = None
        for k in range(steps):
            upper = Fraction(start) + Fraction(10 * (k + 1) * width, limit)
            if magi < upper:
                walked = limit - 10 * k
                break
        if walked is None:
            walked = 200 if magi < end else 0
        got = statutory_roth(magi, limit, start, width)
        if walked != got:
            raise SystemExit(
                f"staircase disagrees at magi={magi} limit={limit} start={start}: "
                f"walked {walked} statute {got}"
            )


def tax_table_node(table: str, statute: str, tiers: list[tuple[str | None, str]]) -> dict:
    """tiers: (ceiling dollars or None, rate rational string)."""
    citations = [
        statute,
        f"{REVPROC} section 3.01 Table {table}",
    ]
    json_tiers = []
    for ceiling, rate in tiers:
        citations.append(C_TAX_RATE[rate])
        if ceiling is not None:
            citations.append(
                f"{REVPROC} section 3.01 Table {table} (not over ${int(ceiling):,})"
            )
            json_tiers.append({"up_to": ceiling, "rate": rate, "label": f"rate_{rate}"})
        else:
            json_tiers.append({"up_to": None, "rate": rate, "label": f"rate_{rate}"})
    # De-duplicate while keeping order. Each ceiling const carries one of these strings.
    deduped = list(dict.fromkeys(citations))
    return node(
        f"ordinary_income_tax_table_{table}",
        {
            "op": "brackets",
            "label": f"section_1_table_{table}",
            "input": {"op": "param", "name": "taxable_income"},
            "tiers": json_tiers,
        },
        deduped,
        f"2024 ordinary income tax under Rev. Proc. 2023-34 section 3.01 Table {table}",
    )


def ceiling_consts(table: str, ceilings: list[str]) -> list[dict]:
    nodes = []
    for ceiling in ceilings:
        citation = f"{REVPROC} section 3.01 Table {table} (not over ${int(ceiling):,})"
        nodes.append(
            const(
                f"tax_t{table}_{ceiling}",
                ceiling,
                [citation],
                f"Table {table} taxable-income ceiling ${int(ceiling):,}",
            )
        )
    return nodes


def savers_class(
    klass: str,
    notice_class: str,
    thresholds: list[tuple[str, str, str, str]],
) -> list[dict]:
    """thresholds: (band, dollars, rate_citation, rate_id) for the three finite bands, plus the zero band uses the last dollars.

    Each entry is the top of a band. Order: 50%, 20%, 10%.
    """
    nodes = []
    bands = [
        ("50", C_SAVERS_50, "savers_rate_50", "fifty_percent", "savers_tier_50"),
        ("20", C_SAVERS_20, "savers_rate_20", "twenty_percent", "savers_tier_20"),
        ("10", C_SAVERS_10, "savers_rate_10", "ten_percent", "savers_tier_10"),
        ("0", C_SAVERS_0, "savers_rate_0", "zero_percent", "savers_tier_0"),
    ]
    # Threshold citation strings, one per finite ceiling.
    ceiling_cites = []
    for which, dollars in zip(("(A) not over", "(B) not over", "(C) and (D) not over"), [t[1] for t in thresholds]):
        ceiling_cites.append(savers_threshold(notice_class, which, f"{int(dollars):,}"))

    for index, (band, rate_cite, _rate_id, _sym_name, _tier_id) in enumerate(bands):
        cites = [rate_cite, C_SAVERS_CAP, "26 USC 25B(b)"]
        if band == "50":
            cites.append(ceiling_cites[0])
        elif band == "20":
            cites.extend(ceiling_cites[0:2])
        elif band == "10":
            cites.extend(ceiling_cites[1:3])
        else:
            cites.append(ceiling_cites[2])
        factor = {"50": "1/2", "20": "1/5", "10": "1/10", "0": "0"}[band]
        nodes.append(
            node(
                f"savers_{klass}_{band}",
                {
                    "op": "scale",
                    "factor": factor,
                    "expr": ref("savers_eligible_contributions"),
                },
                cites,
                f"Saver's credit, {notice_class}, applicable percentage {band}%",
            )
        )
    cases = []
    for index, dollars in enumerate(d[1] for d in thresholds):
        band = ("50", "20", "10")[index]
        cases.append(
            {
                "name": f"{klass}_{band}",
                "cond": cmp_le_magi(ref(f"savers_{klass}_ceiling_{dollars}")),
                "then": ref(f"savers_{klass}_{band}"),
            }
        )
    credit = node(
        f"savers_{klass}_credit",
        first_match(f"savers_{klass}", cases, ref(f"savers_{klass}_0")),
        [NOTICE, "26 USC 25B(b)", *ceiling_cites],
        f"Saver's credit by modified AGI, {notice_class}",
    )
    tier_cases = []
    for index, dollars in enumerate(d[1] for d in thresholds):
        band = ("50", "20", "10")[index]
        tier_node = {"50": "savers_tier_50", "20": "savers_tier_20", "10": "savers_tier_10"}[band]
        tier_cases.append(
            {
                "name": f"{klass}_tier_{band}",
                "cond": cmp_le_magi(ref(f"savers_{klass}_ceiling_{dollars}")),
                "then": ref(tier_node),
            }
        )
    tier = node(
        f"savers_{klass}_tier",
        first_match(f"savers_{klass}_tier", tier_cases, ref("savers_tier_0")),
        [NOTICE, "26 USC 25B(b)", *ceiling_cites],
        f"Saver's credit tier symbol, {notice_class}",
    )
    ceiling_nodes = []
    for cite, dollars in zip(ceiling_cites, (t[1] for t in thresholds)):
        ceiling_nodes.append(
            const(
                f"savers_{klass}_ceiling_{dollars}",
                dollars,
                [cite],
                f"Saver's credit AGI limitation, {notice_class}, ${int(dollars):,}",
            )
        )
    return ceiling_nodes + nodes + [credit, tier]


def build_pack() -> dict:
    for limit, start, width in (
        (7000, 146000, 15000),
        (8000, 146000, 15000),
        (7000, 230000, 10000),
        (8000, 230000, 10000),
        (7000, 0, 10000),
        (8000, 0, 10000),
    ):
        check_staircase(limit, start, width)

    nodes: list[dict] = []

    # --- Roth published anchors ---
    nodes.append(const(
        "roth_limit_7000", 7000,
        [C_LIMIT_7000, "26 USC 219(b)(5)(A)", "26 USC 408A(c)(3)(A)"],
        "2024 Roth IRA dollar limit before the age-50 catch-up, $7,000",
    ))
    nodes.append(const(
        "roth_catch_up_1000", 1000,
        [C_CATCHUP_1000, "26 USC 219(b)(5)(B)"],
        "Age-50 Roth IRA catch-up, $1,000",
    ))
    nodes.append(node(
        "roth_limit_8000",
        {"op": "add", "lhs": ref("roth_limit_7000"), "rhs": ref("roth_catch_up_1000")},
        [C_LIMIT_7000, C_CATCHUP_1000, C_AGE50_8000, "26 USC 219(b)(5)(A)", "26 USC 219(b)(5)(B)", "26 USC 408A(c)(3)(A)"],
        "2024 Roth IRA dollar limit at age 50, $7,000 plus $1,000",
    ))
    nodes.append(const(
        "roth_floor_200", 200,
        [C_FLOOR],
        "Roth IRA limitation is not reduced below $200 unless it is reduced to zero",
    ))
    nodes.append(const(
        "roth_contribution_zero", 0,
        [C_ROTH_ZERO],
        "Roth IRA contribution limit once modified AGI reaches the phase-out end",
    ))
    nodes.append(const(
        "roth_applicable_joint", 230000,
        [C_APP_JOINT, "26 USC 408A(c)(3)(B)"],
        "2024 Roth applicable dollar amount, joint return or qualifying surviving spouse",
    ))
    nodes.append(const(
        "roth_applicable_other", 146000,
        [C_APP_OTHER, "26 USC 408A(c)(3)(B)"],
        "2024 Roth applicable dollar amount, other than married filing separately",
    ))
    nodes.append(const(
        "roth_applicable_mfs", 0,
        [C_APP_MFS, "26 USC 408A(c)(3)(B)"],
        "Roth applicable dollar amount, married filing separately, remains $0",
    ))
    nodes.append(const(
        "roth_width_15000", 15000,
        [C_WIDTH_15000],
        "Roth phase-out denominator, $15,000",
    ))
    nodes.append(const(
        "roth_width_10000", 10000,
        [C_WIDTH_10000],
        "Roth phase-out denominator, $10,000 for a joint return or married filing separately",
    ))
    nodes.append(node(
        "roth_end_joint",
        {"op": "add", "lhs": ref("roth_applicable_joint"), "rhs": ref("roth_width_10000")},
        [C_APP_JOINT, C_WIDTH_10000, C_RANGE_JOINT, C_QSS_ROTH],
        "2024 Roth phase-out end, joint return or qualifying surviving spouse, $240,000",
    ))
    nodes.append(node(
        "roth_end_other",
        {"op": "add", "lhs": ref("roth_applicable_other"), "rhs": ref("roth_width_15000")},
        [C_APP_OTHER, C_WIDTH_15000, C_RANGE_OTHER, C_LIVED_APART],
        "2024 Roth phase-out end, unmarried, head of household, or married filing separately and living apart, $161,000",
    ))
    nodes.append(node(
        "roth_end_mfs",
        {"op": "add", "lhs": ref("roth_applicable_mfs"), "rhs": ref("roth_width_10000")},
        [C_APP_MFS, C_WIDTH_10000, C_RANGE_MFS],
        "2024 Roth phase-out end, married filing separately and not living apart, $10,000",
    ))

    rounded_cites = [C_ROUNDED_STEP, C_ROUNDED_AUTH]
    for value in range(210, 8000, 10):
        nodes.append(const(
            f"roth_rounded_{value}",
            value,
            rounded_cites,
            f"Roth IRA remaining contribution ${value} after the $10 rounding of section 219(g)(2)(C)",
        ))

    roth_expr = {
        "op": "when",
        "label": "roth_filing",
        "cond": {
            "op": "circumstance_in",
            "name": "filing_status",
            "values": ["joint", "qualifying_surviving_spouse"],
        },
        "then": age_when(
            "roth_joint", 7000, 8000, 230000, 10000,
            "roth_end_joint", "roth_limit_7000", "roth_limit_8000",
        ),
        "else": {
            "op": "when",
            "label": "roth_mfs_lived_with",
            "cond": {
                "op": "and",
                "args": [
                    circumstance_eq("filing_status", "married_separate"),
                    circumstance_eq("lived_apart_all_year", "no"),
                ],
            },
            "then": age_when(
                "roth_mfs", 7000, 8000, 0, 10000,
                "roth_end_mfs", "roth_limit_7000", "roth_limit_8000",
            ),
            "else": age_when(
                "roth_other", 7000, 8000, 146000, 15000,
                "roth_end_other", "roth_limit_7000", "roth_limit_8000",
            ),
        },
    }
    nodes.append(node(
        "roth_ira_contribution_limit",
        roth_expr,
        [C_ROTH_STRUCT, C_ROTH_MARITAL, C_ROUND, NOTICE, C_LIVED_APART, C_QSS_ROTH],
        "MAGI-limited Roth IRA contribution maximum for 2024. Compensation is assumed to be at least the dollar limit, and other IRA contributions are assumed to be zero.",
    ))

    # --- Saver's credit ---
    nodes.append(const(
        "savers_contribution_cap", 2000,
        [C_SAVERS_CAP],
        "Statutory cap on contributions taken into account for the saver's credit",
    ))
    nodes.append(node(
        "savers_eligible_contributions",
        {"op": "min", "args": [
            {"op": "param", "name": "qualified_savings_contributions"},
            ref("savers_contribution_cap"),
        ]},
        [C_SAVERS_CAP],
        "Qualified retirement savings contributions taken into account, not over $2,000",
    ))
    nodes.append(const("savers_rate_50", Fraction(1, 2), [C_SAVERS_50], "Saver's credit applicable percentage 50%"))
    nodes.append(const("savers_rate_20", Fraction(1, 5), [C_SAVERS_20], "Saver's credit applicable percentage 20%"))
    nodes.append(const("savers_rate_10", Fraction(1, 10), [C_SAVERS_10], "Saver's credit applicable percentage 10%"))
    nodes.append(const("savers_rate_0", 0, [C_SAVERS_0], "Saver's credit applicable percentage 0%"))
    nodes.append(sym("savers_tier_50", "fifty_percent", [C_SAVERS_50], "Saver's credit 50% tier"))
    nodes.append(sym("savers_tier_20", "twenty_percent", [C_SAVERS_20], "Saver's credit 20% tier"))
    nodes.append(sym("savers_tier_10", "ten_percent", [C_SAVERS_10], "Saver's credit 10% tier"))
    nodes.append(sym("savers_tier_0", "zero_percent", [C_SAVERS_0], "Saver's credit 0% tier"))

    def class_rows(dollars: tuple[str, str, str]):
        return [(band, amount, "", "") for band, amount in zip(("50", "20", "10"), dollars)]

    nodes.extend(savers_class("joint", "joint return", class_rows(("46000", "50000", "76500"))))
    nodes.extend(savers_class("hoh", "head of household", class_rows(("34500", "37500", "57375"))))
    nodes.extend(savers_class("other", "all other taxpayers", class_rows(("23000", "25000", "38250"))))

    nodes.append(node(
        "savers_credit",
        {
            "op": "when",
            "label": "savers_filing",
            "cond": circumstance_eq("filing_status", "joint"),
            "then": ref("savers_joint_credit"),
            "else": {
                "op": "when",
                "label": "savers_hoh",
                "cond": circumstance_eq("filing_status", "head_of_household"),
                "then": ref("savers_hoh_credit"),
                "else": ref("savers_other_credit"),
            },
        },
        [NOTICE, "26 USC 25B(a)", "26 USC 25B(b)", "26 USC 25B(b)(2)"],
        "2024 saver's credit. Joint return uses the joint AGI limitations; head of household uses the head-of-household limitations; every other filing status, including qualifying surviving spouse and married filing separately, uses the all-other-taxpayers limitations. Eligibility under section 25B(c) is assumed.",
    ))
    nodes.append(node(
        "savers_credit_tier",
        {
            "op": "when",
            "label": "savers_tier_filing",
            "cond": circumstance_eq("filing_status", "joint"),
            "then": ref("savers_joint_tier"),
            "else": {
                "op": "when",
                "label": "savers_tier_hoh",
                "cond": circumstance_eq("filing_status", "head_of_household"),
                "then": ref("savers_hoh_tier"),
                "else": ref("savers_other_tier"),
            },
        },
        [NOTICE, "26 USC 25B(b)", "26 USC 25B(b)(2)"],
        "Saver's credit applicable-percentage tier for the same filing-status split as savers_credit",
    ))

    # --- Standard deduction ---
    nodes.append(const(
        "std_deduction_joint_qss", 29200,
        [C_STD_JOINT, C_STD_STATUTE, "26 USC 1(j)(2)(A)"],
        "2024 basic standard deduction, joint return or surviving spouse",
    ))
    nodes.append(const(
        "std_deduction_hoh", 21900,
        [C_STD_HOH, C_STD_STATUTE, "26 USC 1(j)(2)(B)"],
        "2024 basic standard deduction, head of household",
    ))
    nodes.append(const(
        "std_deduction_unmarried", 14600,
        [C_STD_SINGLE, C_STD_STATUTE, "26 USC 1(j)(2)(C)"],
        "2024 basic standard deduction, unmarried individuals other than surviving spouses and heads of household",
    ))
    nodes.append(const(
        "std_deduction_mfs", 14600,
        [C_STD_MFS, C_STD_STATUTE, "26 USC 1(j)(2)(D)"],
        "2024 basic standard deduction, married filing separately",
    ))
    nodes.append(node(
        "basic_standard_deduction",
        first_match(
            "std_deduction",
            [
                {
                    "name": "joint_or_qss",
                    "cond": {
                        "op": "circumstance_in",
                        "name": "filing_status",
                        "values": ["joint", "qualifying_surviving_spouse"],
                    },
                    "then": ref("std_deduction_joint_qss"),
                },
                {
                    "name": "head_of_household",
                    "cond": circumstance_eq("filing_status", "head_of_household"),
                    "then": ref("std_deduction_hoh"),
                },
                {
                    "name": "unmarried",
                    "cond": circumstance_eq("filing_status", "unmarried"),
                    "then": ref("std_deduction_unmarried"),
                },
                {
                    "name": "married_separate",
                    "cond": circumstance_eq("filing_status", "married_separate"),
                    "then": ref("std_deduction_mfs"),
                },
            ],
            {"op": "outside_scope", "boundary": "basic standard deduction is modeled only for the five individual filing statuses in Rev. Proc. 2023-34 section 3.15(1)"},
        ),
        [C_STD_STATUTE, f"{REVPROC} section 3.15(1)"],
        "2024 basic standard deduction under section 63(c)(2). The dependent limitation and the aged or blind additional amounts are outside this pack.",
    ))

    # --- Tax tables ---
    rate_order = ["1/10", "3/25", "11/50", "6/25", "8/25", "7/20", "37/100"]
    for rate in rate_order:
        nodes.append(const(
            f"tax_rate_{rate.replace('/', '_')}",
            Fraction(rate),
            [C_TAX_RATE[rate]],
            f"Ordinary income tax rate {C_TAX_RATE[rate].split('(')[1][:-1]}",
        ))

    tables = {
        "1": (
            "26 USC 1(j)(2)(A)",
            ["23200", "94300", "201050", "383900", "487450", "731200"],
        ),
        "2": (
            "26 USC 1(j)(2)(B)",
            ["16550", "63100", "100500", "191950", "243700", "609350"],
        ),
        "3": (
            "26 USC 1(j)(2)(C)",
            ["11600", "47150", "100525", "191950", "243725", "609350"],
        ),
        "4": (
            "26 USC 1(j)(2)(D)",
            ["11600", "47150", "100525", "191950", "243725", "365600"],
        ),
    }
    for table, (statute, ceilings) in tables.items():
        nodes.extend(ceiling_consts(table, ceilings))
        tiers = [(ceiling, rate) for ceiling, rate in zip(ceilings, rate_order[:-1])]
        tiers.append((None, rate_order[-1]))
        nodes.append(tax_table_node(table, statute, tiers))

    nodes.append(node(
        "ordinary_income_tax",
        first_match(
            "ordinary_tax_filing",
            [
                {
                    "name": "table_1_joint_or_qss",
                    "cond": {
                        "op": "circumstance_in",
                        "name": "filing_status",
                        "values": ["joint", "qualifying_surviving_spouse"],
                    },
                    "then": ref("ordinary_income_tax_table_1"),
                },
                {
                    "name": "table_2_hoh",
                    "cond": circumstance_eq("filing_status", "head_of_household"),
                    "then": ref("ordinary_income_tax_table_2"),
                },
                {
                    "name": "table_3_unmarried",
                    "cond": circumstance_eq("filing_status", "unmarried"),
                    "then": ref("ordinary_income_tax_table_3"),
                },
                {
                    "name": "table_4_mfs",
                    "cond": circumstance_eq("filing_status", "married_separate"),
                    "then": ref("ordinary_income_tax_table_4"),
                },
            ],
            {"op": "outside_scope", "boundary": "ordinary income tax is modeled only for Rev. Proc. 2023-34 section 3.01 Tables 1 through 4; Table 5 estates and trusts are outside this pack"},
        ),
        [f"{REVPROC} section 3.01", "26 USC 1(j)"],
        "2024 ordinary income tax under section 1(j) Tables 1 through 4. Taxable income is an independent input, not modified AGI minus the standard deduction. Preferential capital-gain rates are outside this pack.",
    ))

    return {
        "schema": "graphula/v1",
        "id": "cited-reference-pack-2024",
        "title": "Cited 2024 statutory reference pack",
        "description": (
            "Published calendar-year 2024 figures for the basic standard deduction, "
            "ordinary income tax, the saver's credit, and the Roth IRA modified-AGI limit. "
            "Every node cites a statute, revenue procedure, notice, or IRS publication. "
            "The parameters and circumstances are synthetic scenario inputs, not personal records. "
            "Out of scope: the dependent and aged-or-blind standard deduction additions, "
            "estate and trust tax Table 5, the kiddie tax, preferential capital-gain rates, "
            "the traditional IRA deduction phase-out, saver's credit eligibility under section 25B(c), "
            "and the Roth compensation cap and other-IRA offset. "
            "See docs/design/m10-cited-reference-pack.md."
        ),
        "domain": "us-federal-tax-2024-cited",
        "params": [
            {"name": "magi", "unit": "usd", "min": "0", "max": "250000", "default": "0"},
            {"name": "taxable_income", "unit": "usd", "min": "0", "max": "800000", "default": "0"},
            {
                "name": "qualified_savings_contributions",
                "unit": "usd",
                "min": "0",
                "max": "10000",
                "default": "2000",
            },
        ],
        "circumstances": [
            {
                "name": "filing_status",
                "values": [
                    "joint",
                    "qualifying_surviving_spouse",
                    "head_of_household",
                    "unmarried",
                    "married_separate",
                ],
                "default": "unmarried",
            },
            {"name": "age_50", "values": ["no", "yes"], "default": "no"},
            {"name": "lived_apart_all_year", "values": ["no", "yes"], "default": "no"},
        ],
        "nodes": nodes,
    }


def base_circ(**overrides) -> dict:
    circ = {
        "filing_status": "unmarried",
        "age_50": "no",
        "lived_apart_all_year": "no",
    }
    circ.update(overrides)
    return circ


def base_params(**overrides) -> dict:
    params = {
        "magi": "0",
        "taxable_income": "0",
        "qualified_savings_contributions": "2000",
    }
    params.update(overrides)
    return params


def witness(wid: str, output: str, expected: dict, sources: list[str], circ: dict, params: dict, axis: str, lo: str, hi: str) -> dict:
    return {
        "id": wid,
        "circumstances": circ,
        "params": params,
        "output": output,
        "expected": expected,
        "sources": sources,
        "atlas": {"axis": axis, "min": lo, "max": hi},
    }


def num(value: str) -> dict:
    return {"status": "determined", "value": value}


def symbol(value: str) -> dict:
    return {"status": "determined", "sym": value}


def build_witnesses() -> dict:
    magi_axis = ("magi", "0", "250000")
    tax_axis = ("taxable_income", "0", "800000")
    roth_sources_full = [C_LIMIT_7000, C_ROTH_STRUCT, NOTICE]
    roth_sources_step = [C_ROUND, C_ROTH_STRUCT]
    roth_sources_floor = [C_FLOOR, C_ROUND, C_ROTH_STRUCT]
    roth_sources_zero = [C_ROTH_ZERO, C_ROTH_STRUCT]
    roth_sources_8000 = [C_AGE50_8000, C_CATCHUP_1000, C_LIMIT_7000]
    other_50 = [C_SAVERS_50, savers_threshold("all other taxpayers", "(A) not over", "23,000")]
    other_20 = [C_SAVERS_20, savers_threshold("all other taxpayers", "(B) not over", "25,000")]
    other_10 = [C_SAVERS_10, savers_threshold("all other taxpayers", "(C) and (D) not over", "38,250")]
    other_0 = [C_SAVERS_0, savers_threshold("all other taxpayers", "(C) and (D) not over", "38,250")]
    witnesses = []

    def add_roth(wid, magi, value, sources, **circ):
        # Anchors are checked against the statutory function before they are written.
        filing = circ.get("filing_status", "unmarried")
        age = circ.get("age_50", "no")
        apart = circ.get("lived_apart_all_year", "no")
        if filing in ("joint", "qualifying_surviving_spouse"):
            start, width = 230000, 10000
        elif filing == "married_separate" and apart == "no":
            start, width = 0, 10000
        else:
            start, width = 146000, 15000
        limit = 8000 if age == "yes" else 7000
        got = statutory_roth(Fraction(magi), limit, start, width)
        if str(got) != value and rat(got) != value:
            raise SystemExit(f"witness {wid}: statute {got} != declared {value}")
        witnesses.append(witness(
            wid, "roth_ira_contribution_limit", num(value), sources,
            base_circ(**circ), base_params(magi=magi), *magi_axis,
        ))

    add_roth("roth-unmarried-u50-zero-magi", "0", "7000", roth_sources_full)
    add_roth("roth-unmarried-u50-below", "140000", "7000", roth_sources_full)
    add_roth("roth-unmarried-u50-at-applicable", "146000", "7000", roth_sources_full)
    add_roth("roth-unmarried-u50-just-below-first-cut", "1022149/7", "7000", roth_sources_full)
    add_roth("roth-unmarried-u50-first-cut", "1022150/7", "6990", roth_sources_step)
    add_roth("roth-unmarried-u50-pub590-example", "147000", "6540", roth_sources_step)
    add_roth("roth-unmarried-u50-start-of-210", "160550", "210", roth_sources_step)
    add_roth("roth-unmarried-u50-just-below-floor", "1123999/7", "210", roth_sources_step)
    add_roth("roth-unmarried-u50-floor-entry", "1124000/7", "200", roth_sources_floor)
    add_roth("roth-unmarried-u50-integer-inside-floor", "160572", "200", roth_sources_floor)
    add_roth("roth-unmarried-u50-just-below-end", "160999", "200", roth_sources_floor)
    add_roth("roth-unmarried-u50-at-end", "161000", "0", roth_sources_zero)
    add_roth("roth-unmarried-u50-above-end", "200000", "0", roth_sources_zero)
    add_roth("roth-unmarried-a50-below", "100000", "8000", roth_sources_8000, age_50="yes")
    add_roth("roth-unmarried-a50-just-below-floor", "160624", "210", roth_sources_step, age_50="yes")
    add_roth("roth-unmarried-a50-floor-entry", "160625", "200", roth_sources_floor, age_50="yes")
    add_roth("roth-unmarried-a50-at-end", "161000", "0", roth_sources_zero, age_50="yes")
    add_roth("roth-joint-u50-at-applicable", "230000", "7000", roth_sources_full, filing_status="joint")
    add_roth("roth-joint-u50-floor-entry", "1678000/7", "200", roth_sources_floor, filing_status="joint")
    add_roth("roth-joint-u50-at-end", "240000", "0", roth_sources_zero, filing_status="joint")
    add_roth(
        "roth-mfs-together-above-end", "100000", "0", roth_sources_zero,
        filing_status="married_separate", lived_apart_all_year="no",
    )
    add_roth(
        "roth-mfs-together-at-zero", "0", "7000", roth_sources_full,
        filing_status="married_separate", lived_apart_all_year="no",
    )
    add_roth(
        "roth-mfs-together-first-cut", "100/7", "6990", roth_sources_step,
        filing_status="married_separate", lived_apart_all_year="no",
    )
    add_roth(
        "roth-mfs-together-floor", "68000/7", "200", roth_sources_floor,
        filing_status="married_separate", lived_apart_all_year="no",
    )
    add_roth(
        "roth-mfs-together-at-end", "10000", "0", roth_sources_zero,
        filing_status="married_separate", lived_apart_all_year="no",
    )
    add_roth(
        "roth-mfs-apart-below", "100000", "7000", roth_sources_full + [C_LIVED_APART],
        filing_status="married_separate", lived_apart_all_year="yes",
    )
    add_roth(
        "roth-qss-below", "200000", "7000", roth_sources_full + [C_QSS_ROTH],
        filing_status="qualifying_surviving_spouse",
    )

    def add_credit(wid, magi, contrib, value, tier, sources, filing="unmarried"):
        witnesses.append(witness(
            wid, "savers_credit", num(value), sources,
            base_circ(filing_status=filing),
            base_params(magi=magi, qualified_savings_contributions=contrib),
            *magi_axis,
        ))
        witnesses.append(witness(
            wid + "-tier", "savers_credit_tier", symbol(tier), sources,
            base_circ(filing_status=filing),
            base_params(magi=magi, qualified_savings_contributions=contrib),
            *magi_axis,
        ))

    add_credit("savers-other-50-at-23000", "23000", "2000", "1000", "fifty_percent", other_50)
    add_credit("savers-other-20-just-over", "46001/2", "2000", "400", "twenty_percent", other_20)
    add_credit("savers-other-20-mid", "24000", "2000", "400", "twenty_percent", other_20)
    add_credit("savers-other-20-at-25000", "25000", "2000", "400", "twenty_percent", other_20)
    add_credit("savers-other-10-just-over", "25001", "2000", "200", "ten_percent", other_10)
    add_credit("savers-other-10-at-38250", "38250", "2000", "200", "ten_percent", other_10)
    add_credit("savers-other-0-just-over", "38251", "2000", "0", "zero_percent", other_0)
    add_credit("savers-other-50-capped-contribution", "20000", "5000", "1000", "fifty_percent", other_50)
    add_credit("savers-other-50-zero-contribution", "20000", "0", "0", "fifty_percent", other_50)
    add_credit(
        "savers-joint-50-at-24000", "24000", "2000", "1000", "fifty_percent",
        [C_SAVERS_50, savers_threshold("joint return", "(A) not over", "46,000")],
        filing="joint",
    )
    add_credit(
        "savers-hoh-50-at-34500", "34500", "2000", "1000", "fifty_percent",
        [C_SAVERS_50, savers_threshold("head of household", "(A) not over", "34,500")],
        filing="head_of_household",
    )
    add_credit(
        "savers-hoh-20-at-35000", "35000", "2000", "400", "twenty_percent",
        [C_SAVERS_20, savers_threshold("head of household", "(B) not over", "37,500")],
        filing="head_of_household",
    )
    add_credit(
        "savers-qss-20-at-24000", "24000", "2000", "400", "twenty_percent",
        other_20, filing="qualifying_surviving_spouse",
    )

    tax_sources = {
        "unmarried": [f"{REVPROC} section 3.01 Table 3", "26 USC 1(j)(2)(C)"],
        "joint": [f"{REVPROC} section 3.01 Table 1", "26 USC 1(j)(2)(A)"],
        "head_of_household": [f"{REVPROC} section 3.01 Table 2", "26 USC 1(j)(2)(B)"],
        "married_separate": [f"{REVPROC} section 3.01 Table 4", "26 USC 1(j)(2)(D)"],
        "qualifying_surviving_spouse": [f"{REVPROC} section 3.01 Table 1", "26 USC 1(j)(2)(A)"],
    }
    tax_points = [
        ("tax-unmarried-zero", "unmarried", "0", "0"),
        ("tax-unmarried-at-47150", "unmarried", "47150", "5426"),
        ("tax-unmarried-50000", "unmarried", "50000", "6053"),
        ("tax-unmarried-at-609350", "unmarried", "609350", "183647.25"),
        ("tax-joint-100000", "joint", "100000", "12106"),
        ("tax-joint-at-731200", "joint", "731200", "196669.50"),
        ("tax-hoh-at-16550", "head_of_household", "16550", "1655"),
        ("tax-mfs-at-243725", "married_separate", "243725", "55678.50"),
        ("tax-mfs-at-365600", "married_separate", "365600", "98334.75"),
        ("tax-qss-100000", "qualifying_surviving_spouse", "100000", "12106"),
    ]
    for wid, filing, ti, value in tax_points:
        witnesses.append(witness(
            wid, "ordinary_income_tax", num(value), tax_sources[filing],
            base_circ(filing_status=filing),
            base_params(taxable_income=ti),
            *tax_axis,
        ))

    std = [
        ("std-joint", "joint", "29200", [C_STD_JOINT, C_STD_STATUTE]),
        ("std-qss", "qualifying_surviving_spouse", "29200", [C_STD_JOINT, C_STD_STATUTE]),
        ("std-hoh", "head_of_household", "21900", [C_STD_HOH, C_STD_STATUTE]),
        ("std-unmarried", "unmarried", "14600", [C_STD_SINGLE, C_STD_STATUTE]),
        ("std-mfs", "married_separate", "14600", [C_STD_MFS, C_STD_STATUTE]),
    ]
    for wid, filing, value, sources in std:
        witnesses.append(witness(
            wid, "basic_standard_deduction", num(value), sources,
            base_circ(filing_status=filing), base_params(),
            *magi_axis,
        ))

    return {
        "schema": "graphula.cited-witnesses/v1",
        "pack": "fixtures/cited-reference-pack.json",
        "note": (
            "Every params object is a synthetic scenario. "
            "Published figures live in the pack and are not personal records."
        ),
        "witnesses": witnesses,
    }


def dumps_pack_hybrid(pack: dict) -> str:
    """Serialize pack deterministically with compact 1-line const nodes and Roth cases."""

    def render(val, level: int, in_nodes: bool = False, in_roth: bool = False, compact_list_items: bool = False) -> str:
        if isinstance(val, dict):
            if in_nodes and isinstance(val.get("expr"), dict) and val["expr"].get("op") == "const":
                return json.dumps(val, separators=(",", ":"))
            if not val:
                return "{}"
            pad = "  " * level
            child_pad = "  " * (level + 1)
            next_roth = in_roth or (in_nodes and val.get("id") == "roth_ira_contribution_limit")
            is_first_match = next_roth and val.get("op") == "first_match"
            lines = []
            for k, v in val.items():
                rendered_v = render(
                    v,
                    level + 1,
                    in_nodes=(level == 0 and k == "nodes"),
                    in_roth=next_roth,
                    compact_list_items=(is_first_match and k == "cases"),
                )
                lines.append(f"{child_pad}{json.dumps(k)}: {rendered_v}")
            return "{\n" + ",\n".join(lines) + f"\n{pad}}}"
        if isinstance(val, list):
            if not val:
                return "[]"
            pad = "  " * level
            child_pad = "  " * (level + 1)
            if compact_list_items:
                lines = [f"{child_pad}{json.dumps(item, separators=(',', ':'))}" for item in val]
            else:
                lines = [
                    f"{child_pad}{render(item, level + 1, in_nodes=in_nodes, in_roth=in_roth)}"
                    for item in val
                ]
            return "[\n" + ",\n".join(lines) + f"\n{pad}]"
        return json.dumps(val)

    return render(pack, 0) + "\n"


def main() -> None:
    pack = build_pack()
    witnesses = build_witnesses()
    PACK_PATH.write_text(dumps_pack_hybrid(pack), encoding="utf-8")
    WITNESS_PATH.write_text(json.dumps(witnesses, indent=2) + "\n", encoding="utf-8")
    n_nodes = len(pack["nodes"])
    n_wit = len(witnesses["witnesses"])
    print(f"wrote {PACK_PATH} ({n_nodes} nodes, {PACK_PATH.stat().st_size} bytes)")
    print(f"wrote {WITNESS_PATH} ({n_wit} witnesses)")


if __name__ == "__main__":
    main()
