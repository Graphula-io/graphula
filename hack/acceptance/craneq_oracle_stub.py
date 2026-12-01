#!/usr/bin/env python3
"""Synthetic reference oracle implementing graphula.witness/v1 over stdin/stdout.

Mirrors the exact 3-valued Outcome semantics, Framework.lean context gating,
unit strictness, evaluation order, and statutory unresolved strings of
craneq-io/engine PropertyBasis.lean and Section63.lean for M1.2 differential
verification and adaptive probing tests.

Flags:
  --inject-bug       introduce a 1-unit discrepancy on gain / standard deduction
  --inject-unit-bug  emit wrong response unit ("usd" for a "usd_cents" rule)
  --strict-nat       reject non-integer or negative numeric inputs as outsideScope
                     (matching Lean's exact `Option Nat` cent/dollar inputs)
"""
from fractions import Fraction
import json
import sys


def parse_exact(v, strict_nat: bool):
    if v is None:
        return None
    if isinstance(v, int) and not isinstance(v, bool):
        r = Fraction(v)
    elif isinstance(v, str):
        r = Fraction(v)
    else:
        raise ValueError(f"unsupported non-exact numeric value: {v!r}")
    if strict_nat and (r.denominator != 1 or r.numerator < 0):
        raise ValueError(f"non-integer or negative Nat input: {v!r}")
    return r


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


def check_scope_2024(req):
    ctx = req.get("context") or {}
    jur = ctx.get("jurisdiction")
    period = ctx.get("period")
    if not jur or not period:
        return {"status": "unresolved", "missing": "jurisdiction and taxable period"}
    if jur != "usFederal":
        return {"status": "outsideScope", "boundary": "non-federal jurisdiction"}
    if period != "calendarYear:2024":
        return {"status": "outsideScope", "boundary": "taxable period outside 2024"}
    return None


def eval_property_basis(req, inject_bug: bool, strict_nat: bool):
    scope_err = check_scope_2024(req)
    if scope_err is not None:
        return scope_err

    circ = req.get("circumstances", {})
    params = req.get("params", {})
    mode = circ.get("basis_mode", "outright_gift")
    if mode == "special_treatment":
        return {"status": "outsideScope", "boundary": "special basis or adjustment rule"}
    if mode == "unclassified":
        return {"status": "unresolved", "missing": "basis treatment"}

    try:
        if mode == "ordinary_purchase":
            cost = parse_exact(params.get("purchase_cost"), strict_nat)
            additions = parse_exact(params.get("capital_additions"), strict_nat)
            if cost is None:
                return {"status": "unresolved", "missing": "purchase cost"}
            if additions is None:
                return {"status": "unresolved", "missing": "capital additions"}
            gain_b = loss_b = cost + additions
        else:
            carry = parse_exact(params.get("carryover_basis"), strict_nat)
            fmv = parse_exact(params.get("gift_fmv"), strict_nat)
            if carry is None:
                return {"status": "unresolved", "missing": "carryover basis"}
            if fmv is None:
                return {"status": "unresolved", "missing": "gift-date fair market value"}
            gain_b = carry
            loss_b = min(carry, fmv)

        proceeds = parse_exact(params.get("proceeds"), strict_nat)
        if proceeds is None:
            return {"status": "unresolved", "missing": "amount realized"}
    except ValueError as exc:
        return {"status": "outsideScope", "boundary": str(exc)}

    if proceeds > gain_b:
        res = proceeds - gain_b
    elif proceeds < loss_b:
        res = proceeds - loss_b
    else:
        res = Fraction(0)

    if inject_bug and proceeds > gain_b:
        res += Fraction(1)  # 1-cent discrepancy on gain side (usd_cents)

    return {"status": "determined", "value": format_exact(res)}


def eval_section63(req, inject_bug: bool, strict_nat: bool):
    scope_err = check_scope_2024(req)
    if scope_err is not None:
        return scope_err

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
    try:
        add = parse_exact(params.get("additional_deduction"), strict_nat)
    except ValueError as exc:
        return {"status": "outsideScope", "boundary": str(exc)}
    if add is None:
        return {"status": "unresolved", "missing": "additional deduction amount"}
    res = basic + add + (Fraction(1) if inject_bug else Fraction(0))
    return {"status": "determined", "value": format_exact(res)}


def main():
    inject_bug = "--inject-bug" in sys.argv[1:]
    inject_unit_bug = "--inject-unit-bug" in sys.argv[1:]
    strict_nat = "--strict-nat" in sys.argv[1:]
    for raw in sys.stdin:
        line = raw.strip()
        if not line:
            continue
        req = json.loads(line)
        rule = req["rule"]
        req_unit = req.get("unit", "")
        if rule == "us.irc.property_basis.realized2024":
            expected_unit = "usd_cents"
            if req_unit != expected_unit and not inject_unit_bug:
                outcome = {"status": "outsideScope", "boundary": "unit mismatch"}
            else:
                outcome = eval_property_basis(req, inject_bug, strict_nat)
            citations = ["26 USC 1001(a)", "26 USC 1015(a)"]
        elif rule == "us.irc.section63.standard2024":
            expected_unit = "usd"
            if req_unit != expected_unit and not inject_unit_bug:
                outcome = {"status": "outsideScope", "boundary": "unit mismatch"}
            else:
                outcome = eval_section63(req, inject_bug, strict_nat)
            citations = ["26 USC 63(c)(1)", "Rev. Proc. 2023-34 s.3.15"]
        else:
            expected_unit = req_unit or "usd"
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
            "engine_revision": "synthetic-stub",
            "citations": citations,
        }
        sys.stdout.write(json.dumps(resp, separators=(",", ":")) + "\n")
    sys.stdout.flush()


if __name__ == "__main__":
    main()
