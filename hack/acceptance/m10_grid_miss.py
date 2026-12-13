#!/usr/bin/env python3
"""Exact fixed-grid versus exact-atlas comparator.

Given a graphula pack, one swept parameter, a closed sweep, and a uniform
spacing, this compares point evaluations on that grid with ``graphula atlas``
using ``fractions.Fraction`` for every coordinate (no IEEE-754 comparison):

Modes:
- ``same-endpoints`` (default): proves adjacent grid points ``g_k``, ``g_{k+1}``
  have identical fingerprints while ``graphula atlas`` reports a real boundary
  strictly inside ``(g_k, g_{k+1})``, confirmed by differing side witnesses.
- ``skipped-regime``: proves an adjacent grid cell ``(g_k, g_{k+1})`` strictly
  contains two real boundaries ``b_1 < b_2`` enclosing an entire interior regime
  with zero grid samples, confirmed by an interior witness differing from both
  grid endpoints and both adjacent side witnesses.
- ``subgrid-boundary``: proves a real atlas boundary ``at`` lies strictly inside
  ``(g_k, g_{k+1})`` (not on any grid point), confirmed by differing side
  witnesses ``g_k < w_left < at < w_right < g_{k+1}``.

Python 3 standard library only.
"""

import argparse
import json
import subprocess
import sys
from fractions import Fraction

PROOF_SCHEMA = "graphula.grid_miss/v1"
REAL_KINDS = ("cliff", "kink", "label_flip")
# A full-range dollar sweep at a one-unit step is enough for a statutory pack.
# Finer grids are a caller error, not a silent hours-long fork storm.
MAX_GRID_POINTS = 20001


def die(message, proof=None, code=1):
    """Exit non-zero. A machine-readable proof, when present, is the stdout."""
    if proof is not None:
        json.dump(proof, sys.stdout, indent=2, sort_keys=True)
        sys.stdout.write("\n")
    print(f"grid-miss: {message}", file=sys.stderr)
    raise SystemExit(code)


def parse_exact(text, label):
    raw = text.strip()
    if not raw:
        die(f"{label} is empty", code=2)
    try:
        value = Fraction(raw)
    except (ValueError, ZeroDivisionError) as exc:
        die(f"{label} is not an exact rational ({raw!r}: {exc})", code=2)
    return value


def exact_str(value):
    """Canonical rational text that ``Fraction`` and graphula both accept."""
    if value.denominator == 1:
        return str(value.numerator)
    return f"{value.numerator}/{value.denominator}"


def floor_div_nonneg(numerator, denominator):
    """Largest integer q with q * denominator <= numerator. Both arguments are Fractions, denominator > 0, numerator >= 0."""
    num = numerator.numerator * denominator.denominator
    den = numerator.denominator * denominator.numerator
    return num // den


def uniform_grid(lo, hi, delta):
    if delta <= 0:
        die("--delta must be strictly positive", code=2)
    if hi < lo:
        die("--max is below --min", code=2)
    count = floor_div_nonneg(hi - lo, delta) + 1
    if count > MAX_GRID_POINTS:
        die(
            f"grid would contain {count} points, above the cap of {MAX_GRID_POINTS}",
            code=2,
        )
    points = []
    for k in range(count):
        points.append(lo + delta * k)
    if points[-1] > hi:
        die("internal grid endpoint exceeded --max", code=1)
    return points


def outcome_key(outcome, label):
    status = outcome.get("status")
    if status == "determined":
        kind = outcome.get("type")
        if kind == "num":
            return ("num", parse_exact(str(outcome["value"]), label))
        if kind == "sym":
            return ("sym", outcome["sym"])
        if kind == "set":
            return ("set", tuple(sorted(outcome["tags"])))
        die(f"{label} has unknown determined type {kind!r}")
    if status == "unresolved":
        return ("unresolved", outcome.get("missing"))
    if status == "outsideScope":
        return ("outsideScope", outcome.get("boundary"))
    die(f"{label} has unknown status {status!r}")


def fingerprint(doc, outputs):
    """Point-evaluation identity: requested output values plus active branches."""
    missing = [name for name in outputs if name not in doc.get("outputs", {})]
    if missing:
        die(f"evaluation is missing outputs {missing}")
    if "active_branches" not in doc:
        die("evaluation is missing active_branches")
    values = tuple(
        outcome_key(doc["outputs"][name], f"output {name}") for name in outputs
    )
    branches = tuple(sorted(doc["active_branches"]))
    return (values, branches)


def fingerprint_json(fp):
    values, branches = fp
    rendered = []
    for item in values:
        kind = item[0]
        if kind == "num":
            rendered.append({"type": "num", "value": exact_str(item[1])})
        elif kind == "sym":
            rendered.append({"type": "sym", "sym": item[1]})
        elif kind == "set":
            rendered.append({"type": "set", "tags": list(item[1])})
        elif kind == "unresolved":
            rendered.append({"status": "unresolved", "missing": item[1]})
        else:
            rendered.append({"status": "outsideScope", "boundary": item[1]})
    return {"active_branches": list(branches), "outputs": rendered}


def split_kv(text, flag):
    if "=" not in text:
        die(f"{flag} expects k=v, got {text!r}", code=2)
    key, value = text.split("=", 1)
    if not key:
        die(f"{flag} has an empty key in {text!r}", code=2)
    return key, value


def run_graphula(binary, args):
    try:
        result = subprocess.run(
            [binary, *args],
            check=False,
            capture_output=True,
            text=True,
            timeout=120,
        )
    except FileNotFoundError:
        die(f"graphula binary not found: {binary}", code=2)
    except subprocess.TimeoutExpired:
        die("graphula timed out after 120s", code=1)
    if result.returncode != 0:
        detail = (result.stderr or result.stdout or "").strip()
        die(f"graphula {' '.join(args[:3])} failed ({result.returncode}): {detail}")
    try:
        return json.loads(result.stdout)
    except json.JSONDecodeError as exc:
        die(f"graphula stdout is not JSON: {exc}")


def common_flags(circumstances, fixed_params, outputs):
    flags = []
    for item in circumstances:
        flags.extend(["--circumstance", item])
    for key, value in fixed_params:
        flags.extend(["--param", f"{key}={value}"])
    for name in outputs:
        flags.extend(["--output", name])
    return flags


def eval_at(binary, pack, axis, value, circumstances, fixed_params, outputs):
    doc = run_graphula(
        binary,
        [
            "eval",
            pack,
            "--json",
            *common_flags(circumstances, fixed_params, outputs),
            "--param",
            f"{axis}={exact_str(value)}",
        ],
    )
    reported = doc.get("params", {}).get(axis)
    if reported is None:
        die(f"eval did not report param {axis}")
    got = parse_exact(str(reported), f"eval param {axis}")
    if got != value:
        die(f"eval moved {axis} from {exact_str(value)} to {exact_str(got)}")
    return doc


def load_atlas(binary, pack, axis, lo, hi, circumstances, fixed_params, outputs):
    return run_graphula(
        binary,
        [
            "atlas",
            pack,
            "--json",
            "--axis",
            axis,
            "--min",
            exact_str(lo),
            "--max",
            exact_str(hi),
            *common_flags(circumstances, fixed_params, outputs),
        ],
    )


def pick_witness(interval, side_lo, side_hi):
    """A rational strictly inside both the regime and the open side of the boundary."""
    lo = parse_exact(str(interval["lo"]), "regime lo")
    hi = parse_exact(str(interval["hi"]), "regime hi")
    window_lo = lo if lo > side_lo else side_lo
    window_hi = hi if hi < side_hi else side_hi
    if window_lo < window_hi:
        return (window_lo + window_hi) / 2
    return None


def boundary_record(boundary):
    return {
        "at": exact_str(parse_exact(str(boundary["at"]), "boundary")),
        "kind": boundary["kind"],
        "label_flips": boundary.get("label_flips", {}),
        "left_regime": boundary["left_regime"],
        "right_regime": boundary["right_regime"],
        "slope_jumps": boundary.get("slope_jumps", {}),
        "value_jumps": boundary.get("value_jumps", {}),
    }


def base_proof(mode, pack, axis, outputs, circumstances, fixed_params, lo, hi, delta, grid_n):
    return {
        "schema": PROOF_SCHEMA,
        "mode": mode,
        "pack": pack,
        "axis": axis,
        "outputs": list(outputs),
        "circumstances": list(circumstances),
        "fixed_params": [f"{key}={value}" for key, value in fixed_params],
        "min": exact_str(lo),
        "max": exact_str(hi),
        "delta": exact_str(delta),
        "grid_point_count": grid_n,
    }


def parse_real_boundaries(atlas, lo, hi):
    real = []
    for boundary in atlas.get("boundaries", []):
        kind = boundary.get("kind")
        if kind not in REAL_KINDS:
            continue
        at = parse_exact(str(boundary["at"]), "boundary at")
        if at < lo or at > hi:
            continue
        real.append((at, boundary))
    real.sort(key=lambda item: (item[0], item[1].get("kind", "")))
    return real


def emit_confirmed(proof, message):
    json.dump(proof, sys.stdout, indent=2, sort_keys=True)
    sys.stdout.write("\n")
    print(f"grid-miss: {message}", file=sys.stderr)
    return 0


def run_same_endpoints(args, points, shared, regimes, real, lo, delta, proof):
    samples = [
        fingerprint(
            eval_at(args.graphula, args.pack, args.axis, point, *shared),
            args.outputs,
        )
        for point in points
    ]
    on_grid = 0
    cells_differ = 0
    cells_agree_with_boundary = 0
    witness_misses = 0
    grid_set = set(points)

    for index in range(len(points) - 1):
        left_pt = points[index]
        right_pt = points[index + 1]
        if samples[index] != samples[index + 1]:
            continue
        inside = [(at, boundary) for at, boundary in real if left_pt < at < right_pt]
        if not inside:
            continue
        cells_agree_with_boundary += 1
        for at, boundary in inside:
            try:
                left_regime = regimes[boundary["left_regime"]]
                right_regime = regimes[boundary["right_regime"]]
            except KeyError:
                die("atlas boundary names a regime that is not in the atlas")
            witness_left = pick_witness(left_regime["interval"], left_pt, at)
            witness_right = pick_witness(right_regime["interval"], at, right_pt)
            if witness_left is None or witness_right is None:
                witness_misses += 1
                continue
            if not (left_pt < witness_left < at < witness_right < right_pt):
                die("internal witness fell outside its open side of the boundary")
            left_fp = fingerprint(
                eval_at(args.graphula, args.pack, args.axis, witness_left, *shared),
                args.outputs,
            )
            right_fp = fingerprint(
                eval_at(args.graphula, args.pack, args.axis, witness_right, *shared),
                args.outputs,
            )
            if left_fp == right_fp:
                witness_misses += 1
                continue
            proof.update(
                {
                    "ok": True,
                    "reason": "grid_miss_confirmed",
                    "grid_reports_no_change": True,
                    "endpoints_agree": True,
                    "witnesses_differ": True,
                    "cell": {"left": exact_str(left_pt), "right": exact_str(right_pt)},
                    "endpoint_fingerprint": fingerprint_json(samples[index]),
                    "boundary": boundary_record(boundary),
                    "witness_left": exact_str(witness_left),
                    "witness_right": exact_str(witness_right),
                    "witness_left_fingerprint": fingerprint_json(left_fp),
                    "witness_right_fingerprint": fingerprint_json(right_fp),
                }
            )
            return emit_confirmed(
                proof,
                f"CONFIRMED {boundary['kind']} at {exact_str(at)} inside "
                f"({exact_str(left_pt)}, {exact_str(right_pt)}) delta {exact_str(delta)}",
            )

    for at, _boundary in real:
        if at in grid_set:
            on_grid += 1
            continue
        k = floor_div_nonneg(at - lo, delta)
        if k < 0 or k + 1 >= len(points):
            continue
        if points[k] < at < points[k + 1] and samples[k] != samples[k + 1]:
            cells_differ += 1

    if not real:
        reason = "atlas_has_no_real_boundary"
        message = "atlas reports no cliff, kink, or label flip on this sweep"
    elif cells_agree_with_boundary and witness_misses:
        reason = "witnesses_do_not_confirm"
        message = "side evaluations do not confirm an interior atlas boundary"
    else:
        reason = "grid_caught_boundary"
        message = "grid catches every cliff, kink, and label flip on this sweep"
    proof.update(
        {
            "ok": False,
            "reason": reason,
            "real_boundary_count": len(real),
            "boundaries_on_grid_point": on_grid,
            "boundaries_between_differing_endpoints": cells_differ,
            "agreeing_cells_with_interior_boundary": cells_agree_with_boundary,
            "unconfirmed_witness_attempts": witness_misses,
        }
    )
    die(message, proof)


def run_skipped_regime(args, points, shared, regimes, real, delta, proof):
    cells_with_pair = 0
    witness_misses = 0

    for index in range(len(points) - 1):
        left_pt = points[index]
        right_pt = points[index + 1]
        inside = [(at, boundary) for at, boundary in real if left_pt < at < right_pt]
        if len(inside) < 2:
            continue
        cell_fps = None
        for (at_1, bnd_1), (at_2, bnd_2) in zip(inside, inside[1:]):
            if at_1 >= at_2 or bnd_1["right_regime"] != bnd_2["left_regime"]:
                continue
            cells_with_pair += 1
            try:
                left_regime = regimes[bnd_1["left_regime"]]
                mid_regime = regimes[bnd_1["right_regime"]]
                right_regime = regimes[bnd_2["right_regime"]]
            except KeyError:
                die("atlas boundary names a regime that is not in the atlas")
            witness_left = pick_witness(left_regime["interval"], left_pt, at_1)
            witness_mid = pick_witness(mid_regime["interval"], at_1, at_2)
            witness_right = pick_witness(right_regime["interval"], at_2, right_pt)
            if witness_left is None or witness_mid is None or witness_right is None:
                witness_misses += 1
                continue
            if not (left_pt < witness_left < at_1 < witness_mid < at_2 < witness_right < right_pt):
                die("internal witness fell outside its open interval")
            if cell_fps is None:
                cell_fps = (
                    fingerprint(
                        eval_at(args.graphula, args.pack, args.axis, left_pt, *shared),
                        args.outputs,
                    ),
                    fingerprint(
                        eval_at(args.graphula, args.pack, args.axis, right_pt, *shared),
                        args.outputs,
                    ),
                )
            gk_fp, gk1_fp = cell_fps
            left_fp = fingerprint(
                eval_at(args.graphula, args.pack, args.axis, witness_left, *shared),
                args.outputs,
            )
            mid_fp = fingerprint(
                eval_at(args.graphula, args.pack, args.axis, witness_mid, *shared),
                args.outputs,
            )
            right_fp = fingerprint(
                eval_at(args.graphula, args.pack, args.axis, witness_right, *shared),
                args.outputs,
            )
            if not (
                mid_fp != gk_fp
                and mid_fp != gk1_fp
                and left_fp != mid_fp
                and mid_fp != right_fp
            ):
                witness_misses += 1
                continue
            proof.update(
                {
                    "ok": True,
                    "reason": "skipped_regime_confirmed",
                    "cell": {"left": exact_str(left_pt), "right": exact_str(right_pt)},
                    "left_endpoint_fingerprint": fingerprint_json(gk_fp),
                    "right_endpoint_fingerprint": fingerprint_json(gk1_fp),
                    "boundaries": [boundary_record(bnd_1), boundary_record(bnd_2)],
                    "skipped_regime_index": mid_regime["index"],
                    "skipped_regime_interval": mid_regime["interval"],
                    "witness_left": exact_str(witness_left),
                    "witness": exact_str(witness_mid),
                    "witness_right": exact_str(witness_right),
                    "witness_left_fingerprint": fingerprint_json(left_fp),
                    "witness_fingerprint": fingerprint_json(mid_fp),
                    "witness_right_fingerprint": fingerprint_json(right_fp),
                }
            )
            return emit_confirmed(
                proof,
                f"CONFIRMED skipped regime {mid_regime['index']} between "
                f"{exact_str(at_1)} and {exact_str(at_2)} inside "
                f"({exact_str(left_pt)}, {exact_str(right_pt)}) delta {exact_str(delta)}",
            )

    if not real:
        reason = "atlas_has_no_real_boundary"
        message = "atlas reports no cliff, kink, or label flip on this sweep"
    elif cells_with_pair and witness_misses:
        reason = "witnesses_do_not_confirm"
        message = "witness evaluations do not confirm a skipped interior regime"
    else:
        reason = "no_skipped_regime"
        message = "every interior regime is hit by a grid point"
    proof.update(
        {
            "ok": False,
            "reason": reason,
            "real_boundary_count": len(real),
            "cells_with_enclosed_regime": cells_with_pair,
            "unconfirmed_witness_attempts": witness_misses,
        }
    )
    die(message, proof)


def run_subgrid_boundary(args, points, shared, regimes, real, lo, delta, proof):
    grid_set = set(points)
    on_grid = 0
    subgrid_candidates = 0
    witness_misses = 0

    for at, boundary in real:
        if at in grid_set:
            on_grid += 1
            continue
        k = floor_div_nonneg(at - lo, delta)
        if k < 0 or k + 1 >= len(points):
            continue
        left_pt = points[k]
        right_pt = points[k + 1]
        if not (left_pt < at < right_pt):
            continue
        subgrid_candidates += 1
        try:
            left_regime = regimes[boundary["left_regime"]]
            right_regime = regimes[boundary["right_regime"]]
        except KeyError:
            die("atlas boundary names a regime that is not in the atlas")
        witness_left = pick_witness(left_regime["interval"], left_pt, at)
        witness_right = pick_witness(right_regime["interval"], at, right_pt)
        if witness_left is None or witness_right is None:
            witness_misses += 1
            continue
        if not (left_pt < witness_left < at < witness_right < right_pt):
            die("internal witness fell outside its open side of the boundary")
        left_fp = fingerprint(
            eval_at(args.graphula, args.pack, args.axis, witness_left, *shared),
            args.outputs,
        )
        right_fp = fingerprint(
            eval_at(args.graphula, args.pack, args.axis, witness_right, *shared),
            args.outputs,
        )
        if left_fp == right_fp:
            witness_misses += 1
            continue
        proof.update(
            {
                "ok": True,
                "reason": "subgrid_boundary_confirmed",
                "witnesses_differ": True,
                "cell": {"left": exact_str(left_pt), "right": exact_str(right_pt)},
                "boundary": boundary_record(boundary),
                "witness_left": exact_str(witness_left),
                "witness_right": exact_str(witness_right),
                "witness_left_fingerprint": fingerprint_json(left_fp),
                "witness_right_fingerprint": fingerprint_json(right_fp),
            }
        )
        return emit_confirmed(
            proof,
            f"CONFIRMED subgrid {boundary['kind']} at {exact_str(at)} strictly inside "
            f"({exact_str(left_pt)}, {exact_str(right_pt)}) delta {exact_str(delta)}",
        )

    if not real:
        reason = "atlas_has_no_real_boundary"
        message = "atlas reports no cliff, kink, or label flip on this sweep"
    elif subgrid_candidates and witness_misses:
        reason = "witnesses_do_not_confirm"
        message = "side evaluations do not confirm a subgrid atlas boundary"
    else:
        reason = "all_boundaries_on_grid"
        message = "every real boundary lands on a grid point"
    proof.update(
        {
            "ok": False,
            "reason": reason,
            "real_boundary_count": len(real),
            "boundaries_on_grid_point": on_grid,
            "subgrid_candidates": subgrid_candidates,
            "unconfirmed_witness_attempts": witness_misses,
        }
    )
    die(message, proof)


def main(argv):
    parser = argparse.ArgumentParser(
        description="Prove a fixed uniform grid misses a boundary or regime the exact atlas reports."
    )
    parser.add_argument("pack", help="path to a graphula/v1 pack JSON")
    parser.add_argument(
        "--mode",
        choices=("same-endpoints", "skipped-regime", "subgrid-boundary"),
        default="same-endpoints",
        help="comparison mode (default: same-endpoints)",
    )
    parser.add_argument("--axis", required=True, help="swept parameter name")
    parser.add_argument("--min", required=True, dest="lo", help="sweep minimum, exact rational")
    parser.add_argument("--max", required=True, dest="hi", help="sweep maximum, exact rational")
    parser.add_argument("--delta", required=True, help="uniform grid spacing, exact rational")
    parser.add_argument(
        "--output",
        action="append",
        required=True,
        dest="outputs",
        help="output node (repeatable)",
    )
    parser.add_argument(
        "--param",
        action="append",
        default=[],
        help="fixed parameter k=v (repeatable); not the swept axis",
    )
    parser.add_argument(
        "--circumstance",
        action="append",
        default=[],
        dest="circumstances",
        help="circumstance k=v or k=missing (repeatable)",
    )
    parser.add_argument(
        "--graphula",
        default="graphula",
        help="graphula binary (default: graphula on PATH)",
    )
    args = parser.parse_args(argv)

    if args.pack.startswith("-"):
        die("pack path must not look like a flag", code=2)
    lo = parse_exact(args.lo, "--min")
    hi = parse_exact(args.hi, "--max")
    delta = parse_exact(args.delta, "--delta")
    fixed_params = []
    for item in args.param:
        key, value = split_kv(item, "--param")
        if key == args.axis:
            die("--param must not set the swept axis", code=2)
        # Accept the same missing tokens as crates/graphula-cli/src/main.rs.
        if value.lower() not in ("missing", "null", "none"):
            parse_exact(value, f"--param {key}")
        fixed_params.append((key, value))
    for item in args.circumstances:
        split_kv(item, "--circumstance")

    points = uniform_grid(lo, hi, delta)
    shared = (args.circumstances, fixed_params, args.outputs)
    atlas = load_atlas(args.graphula, args.pack, args.axis, lo, hi, *shared)
    if atlas.get("axis") != args.axis:
        die(f"atlas axis is {atlas.get('axis')!r}, expected {args.axis!r}")

    regimes = {regime["index"]: regime for regime in atlas.get("regimes", [])}
    real = parse_real_boundaries(atlas, lo, hi)

    proof = base_proof(
        args.mode,
        args.pack,
        args.axis,
        args.outputs,
        args.circumstances,
        fixed_params,
        lo,
        hi,
        delta,
        len(points),
    )

    if len(points) < 2:
        proof["ok"] = False
        proof["reason"] = "grid_has_no_adjacent_pair"
        die("grid has no adjacent pair", proof)

    if args.mode == "same-endpoints":
        return run_same_endpoints(args, points, shared, regimes, real, lo, delta, proof)
    if args.mode == "skipped-regime":
        return run_skipped_regime(args, points, shared, regimes, real, delta, proof)
    return run_subgrid_boundary(args, points, shared, regimes, real, lo, delta, proof)


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
