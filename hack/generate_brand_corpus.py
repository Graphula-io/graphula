#!/usr/bin/env python3
"""Deterministic zero-float synthetic brand-impersonation corpus generator (M8.3).

Generates paired train and held-out JSONL corpora against
`fixtures/brand-impersonation.json` using pure exact integers (zero floats).
Every parameter value is emitted as an integer string so Graphula parses it
losslessly into exact `i128` rationals.
"""

import argparse
import json
import pathlib
import random
import sys
from fractions import Fraction


def composite_risk_exact(
    visual: int,
    lexical: int,
    login: int,
    domain_age: int,
    cert_age: int,
    hosting: int,
    tld_tier: str,
    visual_weight: int,
) -> Fraction:
    blend = Fraction(visual_weight * visual + (100 - visual_weight) * lexical, 100)
    fresh = 15 if domain_age < 30 else (6 if domain_age < 90 else 0)
    cert = 8 if cert_age < 14 else 0
    tld = 10 if tld_tier == "high_abuse" else 0
    raw = Fraction(11, 20) * blend + Fraction(1, 4) * login + fresh + cert + tld - Fraction(1, 5) * hosting
    if raw < 0:
        return Fraction(0)
    if raw > 100:
        return Fraction(100)
    return raw


def make_row(rng: random.Random, idx: int, prefix: str, archetype: str) -> dict:
    row_id = f"{prefix}-{idx:03d}"
    allowlist = "none"
    tld = "standard"
    avail = "rendered"

    if archetype == "unresolved":
        missing_vis = (idx % 2 == 0)
        params = {
            "visual_similarity": None if missing_vis else str(rng.randint(55, 85)),
            "lexical_similarity": str(rng.randint(55, 85)) if missing_vis else None,
            "login_form_score": str(rng.randint(25, 70)),
            "domain_age_days": str(rng.randint(15, 240)),
            "cert_age_days": str(rng.randint(5, 120)),
            "hosting_trust": str(rng.randint(20, 75)),
        }
        expected = "impersonation" if (idx % 3 == 0) else "benign"
    elif archetype == "outside_scope":
        avail = "unreachable"
        params = {
            "visual_similarity": str(rng.randint(30, 80)),
            "lexical_similarity": str(rng.randint(30, 80)),
            "login_form_score": str(rng.randint(10, 60)),
            "domain_age_days": str(rng.randint(10, 300)),
            "cert_age_days": str(rng.randint(5, 150)),
            "hosting_trust": str(rng.randint(20, 80)),
        }
        expected = "benign"
    elif archetype == "verified_owner":
        allowlist = "verified_owner"
        params = {
            "visual_similarity": str(rng.randint(90, 100)),
            "lexical_similarity": str(rng.randint(90, 100)),
            "login_form_score": str(rng.randint(70, 95)),
            "domain_age_days": str(rng.randint(365, 2400)),
            "cert_age_days": str(rng.randint(30, 240)),
            "hosting_trust": str(rng.randint(80, 100)),
        }
        expected = "benign"
    elif archetype == "partner_allowlist":
        allowlist = "partner_allowlist"
        params = {
            "visual_similarity": str(rng.randint(65, 88)),
            "lexical_similarity": str(rng.randint(70, 92)),
            "login_form_score": str(rng.randint(40, 75)),
            "domain_age_days": str(rng.randint(120, 1400)),
            "cert_age_days": str(rng.randint(20, 180)),
            "hosting_trust": str(rng.randint(60, 92)),
        }
        expected = "benign"
    elif archetype == "impersonation_core":
        # High visual mimicry, credential harvest surface, fresh infrastructure.
        tld = "high_abuse" if rng.randint(0, 2) == 0 else "standard"
        vis = rng.randint(84, 98)
        lex = rng.randint(52, 86)
        login = rng.randint(64, 94)
        age = rng.randint(3, 45)
        cert = rng.randint(1, 25)
        host = rng.randint(8, 38)
        params = {
            "visual_similarity": str(vis),
            "lexical_similarity": str(lex),
            "login_form_score": str(login),
            "domain_age_days": str(age),
            "cert_age_days": str(cert),
            "hosting_trust": str(host),
        }
        expected = "impersonation"
    elif archetype == "impersonation_stealth":
        # Visually cloned page on a non-lookalike domain (low lexical, high visual):
        # scores moderately at 50/50 weight (~60-64) so raising threshold alone drops recall!
        vis = rng.randint(86, 96)
        lex = rng.randint(28, 44)
        login = rng.randint(68, 84)
        age = rng.randint(20, 80)
        cert = rng.randint(10, 40)
        host = rng.randint(18, 36)
        # Ensure exact score at default (vw=50) stays in [58, 66] and at vw=85 stays >= 68
        while True:
            r50 = composite_risk_exact(vis, lex, login, age, cert, host, tld, 50)
            r85 = composite_risk_exact(vis, lex, login, age, cert, host, tld, 85)
            if Fraction(59) <= r50 <= Fraction(65) and r85 >= Fraction(69):
                break
            vis = rng.randint(86, 97)
            lex = rng.randint(24, 46)
            login = rng.randint(64, 86)
            age = rng.randint(18, 85)
            cert = rng.randint(8, 45)
            host = rng.randint(15, 38)
        params = {
            "visual_similarity": str(vis),
            "lexical_similarity": str(lex),
            "login_form_score": str(login),
            "domain_age_days": str(age),
            "cert_age_days": str(cert),
            "hosting_trust": str(host),
        }
        expected = "impersonation"
    elif archetype == "lexical_decoy":
        # Legitimate fan blog / news / partner subdomain: high lexical similarity,
        # low visual similarity. Scores >= 62 at default 50/50 weight (false positive
        # that overlaps impersonation_stealth!), but drops sharply when visual_weight >= 75.
        while True:
            vis = rng.randint(18, 42)
            lex = rng.randint(84, 98)
            login = rng.randint(42, 66)
            age = rng.randint(18, 85)
            cert = rng.randint(6, 40)
            host = rng.randint(12, 34)
            tld = "high_abuse" if rng.randint(0, 3) == 0 else "standard"
            r50 = composite_risk_exact(vis, lex, login, age, cert, host, tld, 50)
            r85 = composite_risk_exact(vis, lex, login, age, cert, host, tld, 85)
            if Fraction(62) <= r50 <= Fraction(70) and r85 <= Fraction(56):
                break
        params = {
            "visual_similarity": str(vis),
            "lexical_similarity": str(lex),
            "login_form_score": str(login),
            "domain_age_days": str(age),
            "cert_age_days": str(cert),
            "hosting_trust": str(host),
        }
        expected = "benign"
    elif archetype == "benign_borderline":
        # Moderately risky benign page staying below the optimal region.
        while True:
            vis = rng.randint(35, 58)
            lex = rng.randint(40, 68)
            login = rng.randint(25, 55)
            age = rng.randint(60, 400)
            cert = rng.randint(15, 180)
            host = rng.randint(35, 72)
            r50 = composite_risk_exact(vis, lex, login, age, cert, host, tld, 50)
            r85 = composite_risk_exact(vis, lex, login, age, cert, host, tld, 85)
            if r50 <= Fraction(55) and r85 <= Fraction(54):
                break
        params = {
            "visual_similarity": str(vis),
            "lexical_similarity": str(lex),
            "login_form_score": str(login),
            "domain_age_days": str(age),
            "cert_age_days": str(cert),
            "hosting_trust": str(host),
        }
        expected = "suspicious" if r50 >= Fraction(42) else "benign"
    else:
        # Clean benign traffic
        params = {
            "visual_similarity": str(rng.randint(5, 35)),
            "lexical_similarity": str(rng.randint(5, 38)),
            "login_form_score": str(rng.randint(0, 30)),
            "domain_age_days": str(rng.randint(200, 3000)),
            "cert_age_days": str(rng.randint(30, 320)),
            "hosting_trust": str(rng.randint(65, 98)),
        }
        expected = "benign"

    return {
        "id": row_id,
        "circumstances": {
            "allowlist_status": allowlist,
            "tld_tier": tld,
            "content_availability": avail,
        },
        "params": params,
        "expected": {"verdict": expected},
    }


def build_split(rng: random.Random, count: int, prefix: str) -> list:
    # Fixed proportional schedule shuffled deterministically so every k-fold slice sees all archetypes.
    archetypes = []
    n_unres = max(1, count // 40)
    n_oos = max(1, count // 40)
    n_owner = max(1, count // 20)
    n_partner = max(1, count // 20)
    n_imp_core = (count * 26) // 100
    n_imp_stealth = (count * 16) // 100
    n_decoy = (count * 16) // 100
    n_border = (count * 14) // 100
    used = n_unres + n_oos + n_owner + n_partner + n_imp_core + n_imp_stealth + n_decoy + n_border
    n_clean = max(0, count - used)

    archetypes.extend(["unresolved"] * n_unres)
    archetypes.extend(["outside_scope"] * n_oos)
    archetypes.extend(["verified_owner"] * n_owner)
    archetypes.extend(["partner_allowlist"] * n_partner)
    archetypes.extend(["impersonation_core"] * n_imp_core)
    archetypes.extend(["impersonation_stealth"] * n_imp_stealth)
    archetypes.extend(["lexical_decoy"] * n_decoy)
    archetypes.extend(["benign_borderline"] * n_border)
    archetypes.extend(["benign_clean"] * n_clean)
    archetypes = archetypes[:count]
    rng.shuffle(archetypes)

    return [make_row(rng, i + 1, prefix, arch) for i, arch in enumerate(archetypes)]


def write_jsonl(path: pathlib.Path, rows: list) -> None:
    lines = [json.dumps(r, separators=(",", ":")) for r in rows]
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Generate deterministic zero-float train/held-out corpora for brand-impersonation.json"
    )
    parser.add_argument("--seed", type=int, default=20261206, help="PRNG seed (default: 20261206)")
    parser.add_argument("--train", type=int, default=120, help="Training record count (default: 120)")
    parser.add_argument("--held-out", type=int, default=80, help="Held-out record count (default: 80)")
    parser.add_argument("--out-dir", required=True, help="Output directory for train.jsonl and heldout.jsonl")
    args = parser.parse_args()

    if args.train < 10 or args.held_out < 10:
        print("error: --train and --held-out must each be >= 10", file=sys.stderr)
        return 1

    out_dir = pathlib.Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    rng = random.Random(args.seed)
    train_rows = build_split(rng, args.train, "train")
    held_rows = build_split(rng, args.held_out, "held")

    write_jsonl(out_dir / "train.jsonl", train_rows)
    write_jsonl(out_dir / "heldout.jsonl", held_rows)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
