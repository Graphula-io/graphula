#!/usr/bin/env python3
"""Synthetic reference oracle implementing graphula.witness/v1 over stdin/stdout.

Mirrors the exact 3-valued Outcome semantics of craneq-io/engine PropertyBasis.lean
and Section63.lean for M1.2 differential verification and adaptive probing tests.
Supports `--inject-bug` to verify Graphula fails loudly on a 1-unit discrepancy.
"""
from fractions import Fraction
import json
import sys


def parse_exact(v):
    if v is None:
        return None
    if isinstance(v, int) and not isinstance(v, bool):
        return Fraction(v)
    if isinstance(v, str):
        return Fraction(v)
    raise ValueError(f"unsupported non-exact numeric value: {v!r}")


def format_exact(r: Fraction) -> str:
    if r.denominator == 1:
        return str(r.numerator)
    d = r.denominator
    p2 = p5 = 0
    while d % 2 == 0:
        d //= 2
        p2 += 1
    while d % 5 == 0:
        d //= 5
        p5 += 1
    if d == 1 and max(p2, p5) <= 12:
        scale = 10 ** max(p2, p5)
        scaled = abs(r.numerator) * (scale // r.denominator)
        ip = scaled // scale
        fp = f"{scaled % scale:0{max(p2, p5)}d}".rstrip("0")
        sign = "-" if r.numerator < 0 and (ip > 0 or fp) else ""
        return f"{sign}{ip}.{fp}" if fp else f"{sign}{ip}"
    return f"{r.numerator}/{r.denominator}"


def eval_property_basis(req, inject_bug: bool):
    circ = req.get("circumstances", {})
    params = req.get("params", {})
    mode = circ.get("basis_mode", "outright_gift")
    if mode == "special_treatment":
        return {"status": "outsideScope", "boundary": "special basis or adjustment rule"}
    if mode == "unclassified":
        return {"status": "unresolved", "missing": "basis treatment"}

    proceeds = parse_exact(params.get("proceeds"))
    if proceeds is None:
        return {"status": "unresolved", "missing": "proceeds"}

    if mode == "ordinary_purchase":
        cost = parse_exact(params.get("purchase_cost"))
        additions = parse_exact(params.get("capital_additions"))
        if cost is None:
            return {"status": "unresolved", "missing": "purchase_cost"}
        if additions is None:
            return {"status": "unresolved", "missing": "capital_additions"}
        gain_b = loss_b = cost + additions
    else:
        carry = parse_exact(params.get("carryover_basis"))
        fmv = parse_exact(params.get("gift_fmv"))
        if carry is None:
            return {"status": "unresolved", "missing": "carryover_basis"}
        if fmv is None:
            return {"status": "unresolved", "missing": "gift_fmv"}
        gain_b = carry
        loss_b = min(carry, fmv)

    if proceeds > gain_b:
        res = proceeds - gain_b
    elif proceeds < loss_b:
        res = proceeds - loss_b
    else:
        res = Fraction(0)

    if inject_bug and proceeds > gain_b:
        res += Fraction(1)  # 1-cent discrepancy on gain side (usd_cents)

    return {"status": "determined", "value": format_exact(res)}


def eval_section63(req, inject_bug: bool):
    circ = req.get("circumstances", {})
    params = req.get("params", {})
    if circ.get("deduction_case") == "special_treatment":
        return {"status": "outsideScope", "boundary": "election, limitation, or special treatment"}
    cat = circ.get("filing_category", "other")
    if cat in ("joint_return", "qualifying_surviving_spouse"):
        basic = Fraction(29200)
    elif cat == "head_of_household":
        basic = Fraction(21900)
    else:
        basic = Fraction(14600)
    add = parse_exact(params.get("additional_deduction"))
    if add is None:
        return {"status": "unresolved", "missing": "additional_deduction"}
    res = basic + add + (Fraction(1) if inject_bug else Fraction(0))
    return {"status": "determined", "value": format_exact(res)}


def main():
    inject_bug = "--inject-bug" in sys.argv[1:]
    inject_unit_bug = "--inject-unit-bug" in sys.argv[1:]
    for raw in sys.stdin:
        line = raw.strip()
        if not line:
            continue
        req = json.loads(line)
        rule = req["rule"]
        if rule == "us.irc.property_basis.realized2024":
            expected_unit = "usd_cents"
            outcome = eval_property_basis(req, inject_bug)
            citations = ["26 USC 1001(a)", "26 USC 1015(a)"]
        elif rule == "us.irc.section63.standard2024":
            expected_unit = "usd"
            outcome = eval_section63(req, inject_bug)
            citations = ["26 USC 63(c)(1)", "Rev. Proc. 2023-34 s.3.15"]
        else:
            expected_unit = req.get("unit", "usd")
            outcome = {"status": "outsideScope", "boundary": f"unknown rule {rule}"}
            citations = []
        resp_unit = "usd" if (inject_unit_bug and expected_unit == "usd_cents") else expected_unit
        resp = {
            "schema": "graphula.witness/v1",
            "id": req["id"],
            "rule": rule,
            "unit": resp_unit,
            "outcome": outcome,
            "source_revision": "synthetic-stub",
            "citations": citations,
        }
        sys.stdout.write(json.dumps(resp, separators=(",", ":")) + "\n")
    sys.stdout.flush()


if __name__ == "__main__":
    main()
