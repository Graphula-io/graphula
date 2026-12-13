# M10: A cited 2024 statutory reference pack

> Status: design for milestone M10. M10.1 (cited 2024 statutory reference pack) and M10.3 (fixed-grid vs. exact-atlas proofs) are implemented and verified by `hack/acceptance/m10.sh`. M10.2 stays `blocked`.
> Bounds `docs/DESIGN.md` §7 (M10) and Assumption A2 (a cited pack, then a live external witness runner). No change to `crates/graphula-ir`, `crates/graphula-core`, or `crates/graphula-cli`.

## 1. What this slice is

M10.1 checks in one `graphula/v1` pack whose every node, and every numeric or symbolic constant, names the published source of that figure. The exact atlas of the pack has a citation on every regime. A checked-in witness list records, for synthetic inputs, the expected output and the source that must appear on both the point evaluation and the regime that contains the point.

The pack is a reference for the discretizer. It is not a return, not a worksheet, and not a record of any person. `AGENTS.md` rule 5 says the published figures are not personal records and that the scenarios evaluated against them stay synthetic.

Two later slices are named here so they are not redesigned:

- **M10.2** stays `blocked` until an external engine exposes a `graphula.witness/v1` runner. M1.2 already verifies the protocol against a stub. M10.2 does not hold the release (`docs/DESIGN.md` §8).
- **M10.3** compares fixed uniform grids with the exact atlas (`hack/acceptance/m10_grid_miss.py`). The coordinates it proves are in §6. `hack/acceptance/m10.sh` runs both the M10.1 checks and the M10.3 proofs (plus a negative control) and exits `0`; `hack/acceptance/phases.json` sets `M10.skeleton: false`.

## 2. The published domain

Calendar year 2024 only. Four bodies, each checked on 2026-12-11:

| Body | What the pack uses | Where it was read |
|---|---|---|
| Rev. Proc. 2023-34, 2023-48 I.R.B. 1287, §3.01 Tables 1–4 | Ordinary income tax rate tables under 26 USC 1(j)(2)(A)–(D) | IRS IRB HTML, `https://www.irs.gov/irb/2023-48_IRB` |
| Rev. Proc. 2023-34 §3.15(1) | Basic standard deduction under 26 USC 63(c)(2) | same IRB |
| Notice 2023-75, 2023-47 I.R.B. 1256 | 2024 dollar amounts for 26 USC 25B(b), 219(b)(5), and 408A(c)(3)(B) | IRS IRB HTML, `https://www.irs.gov/irb/2023-47_IRB` |
| 26 USC 408A(c)(3), 219(b)(5), 219(g)(2)(B), 219(g)(2)(C), 219(g)(4), 25B(a)–(b), 63(c)(2), 1(j) | The structural rules (ratio, rounding, floor, widths, credit cap, rates) | uscode.house.gov, page snapshot labeled Version 2022-12-29. The pre-inflation bases in that snapshot are not the 2024 dollars. The 2024 dollars are the notice and the revenue procedure. |
| IRS Publication 590-A (2024) | Cross-check of the Roth worksheet and of the joint / qualifying surviving spouse row | `https://www.irs.gov/pub/irs-prior/p590a--2024.pdf` |

The direct PDF of Notice 2023-75 (`https://www.irs.gov/pub/irs-drop/n-23-75.pdf`) returned HTTP 500 on that date. The IRB 2023-47 HTML is the text that was checked. An IRS HTML page titled “Amount of Roth IRA contributions that you can make for 2024” still subtracts $228,000 for a joint return. That is the 2023 figure. Notice 2023-75 and that page’s own table say $230,000. The pack uses $230,000.

### 2.1 Ordinary income tax (Rev. Proc. 2023-34 §3.01)

`brackets` on `max(0, taxable_income)` reproduces the published “the tax is” column. The base-tax dollars are not stored as constants. They are the check that the ceilings and rates were copied correctly.

Rates, the same seven in every individual table: 10%, 12%, 22%, 24%, 32%, 35%, 37%.

Table 1, married filing jointly and surviving spouses, 26 USC 1(j)(2)(A). Ceilings $23,200, $94,300, $201,050, $383,900, $487,450, $731,200, then 37%. Tax at the ceilings, from the revenue procedure: $2,320; $10,852; $34,337; $78,221; $111,357; $196,669.50.

Table 2, heads of household, 26 USC 1(j)(2)(B). Ceilings $16,550, $63,100, $100,500, $191,950, $243,700, $609,350, then 37%. Bases: $1,655; $7,241; $15,469; $37,417; $53,977; $181,954.50.

Table 3, unmarried individuals other than surviving spouses and heads of household, 26 USC 1(j)(2)(C). Ceilings $11,600, $47,150, $100,525, $191,950, $243,725, $609,350, then 37%. Bases: $1,160; $5,426; $17,168.50; $39,110.50; $55,678.50; $183,647.25.

Table 4, married filing separately, 26 USC 1(j)(2)(D). Same ceilings as Table 3 through $243,725, then 35% only to $365,600, then 37% with base $98,334.75. The width of that 35% band is $365,600 − $243,725 = $121,875, and $55,678.50 + 0.35 × $121,875 = $98,334.75.

Table 5 (estates and trusts) is not in the pack. Neither is the kiddie tax, nor the capital-gain maximum-rate schedule in §3.03.

### 2.2 Basic standard deduction (Rev. Proc. 2023-34 §3.15(1))

| Filing status in the revenue procedure | Amount |
|---|---|
| Married filing jointly, and surviving spouses | $29,200 |
| Heads of household | $21,900 |
| Unmarried (other than surviving spouses and heads of household) | $14,600 |
| Married filing separately | $14,600 |

Out of the pack: §3.15(2) (dependent: greater of $1,300 or $450 plus earned income) and §3.15(3) (additional $1,550 if aged or blind, or $1,950 if unmarried and not a surviving spouse). The output is only the basic amount.

### 2.3 Saver’s credit (26 USC 25B, dollars from Notice 2023-75)

26 USC 25B(a): the credit is the applicable percentage of qualified retirement savings contributions that do not exceed $2,000. The $2,000 cap is statutory. It is not an inflation-adjusted figure in the notice.

26 USC 25B(b)(1) percentages, unchanged by the notice: 50%, 20%, 10%, and 0%. The notice adjusts the AGI limitations. “Not over” includes the endpoint. The IRS whole-dollar shorthand “$23,001–$25,000” means “over $23,000 but not over $25,000”.

| Class | 50% (not over) | 20% (over the previous, not over) | 10% (over the previous, not over) | 0% (over) |
|---|---:|---:|---:|---:|
| Joint return only | $46,000 | $50,000 | $76,500 | over $76,500 |
| Head of household | $34,500 | $37,500 | $57,375 | over $57,375 |
| All other filers | $23,000 | $25,000 | $38,250 | over $38,250 |

“All other filers” includes unmarried individuals, married filing separately, and a qualifying surviving spouse. A qualifying surviving spouse is not a joint return for 26 USC 25B(b). Head-of-household dollars are 75% of the joint dollars and the other-filers dollars are 50%, which is 26 USC 25B(b)(2); the pack stores the notice’s already-adjusted dollars and does not re-derive them. 26 USC 25B(c) eligibility is assumed: the scenario is an eligible individual. The credit node does not test student status, dependency, or the distribution rules.

The other-filers 20% band is the open-closed interval ($23,000, $25,000]. At the statutory cap of $2,000 the credit on that band is $400. That band is two thousand dollars wide and its edges are integers. It is the second crisp boundary in §6. The non-grid boundary is the Roth floor in §2.4.

### 2.4 Roth IRA MAGI limit (26 USC 408A(c)(3), dollars from Notice 2023-75)

The output is the MAGI-limited maximum of 26 USC 408A(c)(3)(A), taking the 26 USC 219(b) dollar amount computed without 26 USC 219(g). It assumes taxable compensation is at least that dollar amount and that contributions to other individual retirement plans are zero. 26 USC 408A(c)(2) (the compensation cap) and 408A(c)(2)(B) (the other-IRA offset) are outside the pack. So is the traditional-IRA deduction phase-out, which uses different applicable amounts and rounds the reduction the other way.

Notice 2023-75:

- 26 USC 219(b)(5)(A) deductible amount: $7,000 (was $6,500).
- 26 USC 219(b)(5)(B)(ii) catch-up for a person who is age 50 before the close of the year: remains $1,000. The sum is $8,000. Publication 590-A (2024) states that $8,000 figure. The pack adds the two notice figures; it does not invent a third notice dollar.
- 26 USC 408A(c)(3)(B)(ii)(I), joint return or qualifying widow(er): $230,000 (was $218,000). The pack’s circumstance value is `qualifying_surviving_spouse`, which is the current name of that status.
- 26 USC 408A(c)(3)(B)(ii)(II), any other taxpayer other than married filing separately: $146,000 (was $138,000).
- 26 USC 408A(c)(3)(B)(ii)(III), married filing separately: remains $0. Not inflation-adjusted.

26 USC 408A(c)(3)(A) denominator: $15,000, or $10,000 in the case of a joint return or a married individual filing a separate return. The notice’s phase-out ranges follow:

| Class | Applicable amount | Width | Phase-out end |
|---|---:|---:|---:|
| Joint, and qualifying surviving spouse | $230,000 | $10,000 | $240,000 |
| Unmarried, head of household, and married filing separately who lived apart all year | $146,000 | $15,000 | $161,000 |
| Married filing separately who did not live apart all year | $0 | $10,000 | $10,000 |

Qualifying surviving spouse is grouped with joint. The denominator sentence names “a joint return”, and a surviving spouse does not file jointly, so a purely literal width would be $15,000 and the end would be $245,000. Publication 590-A (2024) Table 2-1 states the range $230,000 to $240,000 for “married filing jointly or qualifying surviving spouse”. The pack follows that published table.

26 USC 408A(c)(3)(C) applies 26 USC 219(g)(4). A married individual who files separately and lives apart at all times during the taxable year is not treated as married. In the pack that is `filing_status = married_separate` and `lived_apart_all_year = yes`, which selects the $146,000 / $15,000 schedule. `lived_apart_all_year` changes nothing for any other filing status.

The reduction itself, 26 USC 408A(c)(3)(A), incorporating 26 USC 219(g)(2)(C) and (B):

- Modified AGI at or below the applicable dollar amount: no reduction. The full dollar limit remains. The excess over the applicable amount is not positive, including at modified AGI $0 for married filing separately.
- Modified AGI at or above the phase-out end: the limit is $0. 26 USC 408A(c)(3)(A) says the reduction is not below zero, and 26 USC 219(g)(2)(B) does not lift a limitation that is reduced to zero without regard to that subparagraph.
- In between, the unrounded reduction is `limit × (MAGI − applicable) / width`. 26 USC 219(g)(2)(C) rounds any amount that is not a multiple of $10 down to the next lowest $10. That is the reduction. The remaining contribution is the limit minus that multiple of $10, which is the same as rounding the remaining contribution up to the next $10. Publication 590-A (2024) Worksheet 2-2 and Treas. Reg. §1.408A-3, Q&A-3, round the remaining Roth contribution up. The traditional-IRA worksheet rounds the reduction up. The pack follows the Roth statute, not the traditional worksheet.
- 26 USC 219(g)(2)(B): the limitation is not reduced below $200 unless, without that subparagraph, it is reduced to zero. A remaining contribution in ($0, $200) becomes $200. A result of $0 stays $0. Worksheet 2-2’s line that says to enter $200 whenever the result is less than $200 is not followed for the zero case. The statute, and the publication’s own tip that the $200 rule is for more than $0 but less than $200, control.

Publication 590-A’s illustrated Roth reduction (excess $1,000, limit $7,000, width $15,000) is modified AGI $147,000 on the unmarried schedule: unrounded reduction `7000 × 1000 / 15000 = 1400/3`, which rounds down to $460, and the remaining contribution is $6,540. The pack’s witness at that point is $6,540.

`linear_phaseout` cannot state this. It would draw a straight line from the full limit to zero and would miss both the $10 steps and the $200 floor. The pack does not use it. The schedule is a `first_match` of exact cuts. There is no `floor` operator in `graphula/v1`. Each cut is a comparison, and the value on that piece is a reference to a cited constant.

The geometry that M10.3 needs, unmarried, under age 50, limit $7,000, applicable $146,000, width $15,000:

- The first $10 cut is at `146000 + 10 × 15000 / 7000 = 1022150/7` ($146,021 and 3/7). Below it the limit is $7,000. At it the limit is $6,990.
- The $200 floor starts at `146000 + 6800 × 15000 / 7000 = 1124000/7` ($160,571 and 3/7). That point is not an integer, not a cent, and not on a $100 grid. The open interval ($160,571, $160,572) lies strictly after the cut and strictly before the next integer. A grid of spacing $1 has no sample in that interval.
- The piece just below the floor, value $210, is `[$160,550, 1124000/7)`. $160,550 is `146000 + 6790 × 15000 / 7000`, an integer, because 6,790 is divisible by 7.
- The $200 piece is `[1124000/7, 161000)`. Its width is `3000/7` ($428 and 4/7). At $161,000 the limit is $0.

Age 50 on the same schedule, limit $8,000: the floor starts at exactly $160,625. $160,624 is $210 and $160,625 is $200. The floor width is $375.

Joint, under age 50: the floor starts at `230000 + 6800 × 10000 / 7000 = 1678000/7` ($239,714 and 2/7). The end is $240,000. The floor width is `2000/7`.

Married filing separately and not living apart, under age 50: the floor starts at `68000/7` ($9,714 and 2/7) and the end is $10,000. The full $7,000 lasts only while modified AGI is strictly below `100/7` ($14 and 2/7). A summary table that says any modified AGI under $10,000 is “reduced” is coarser than the $10 rounding. The pack follows the rounding.

## 3. How a citation sits on a node and on a constant

`spec/graphula-v1.md` gives a node a `citations` array of strings. It gives a numeric constant no field of its own. An inline rational (a `const` value, a `scale` factor, a `brackets` tier `up_to` or `rate`) carries no citation unless a node says it. Unknown JSON keys are ignored by the parser, so a `meta` object would not be checked. The pack does not use one.

The machine check in `hack/acceptance/m10_1_check.py` is:

1. Every node has a non-empty `citations` array of non-empty strings. None of those strings contains “synthetic”. The graph’s description may say that the evaluated scenarios are synthetic. The citations may not.
2. Every published figure is a `const` or `sym` node, or an `add` of two such nodes (the age-50 limit, and each phase-out end). Parameter `min`, `max`, and `default` are sweep metadata for synthetic inputs. They are not statutory figures and are not required to match a cited constant. The default contribution of $2,000 is a synthetic choice so a sweep of modified AGI at the default input sits on the statutory cap. The cited $2,000 is the separate constant for 26 USC 25B(a).
3. An inline rational that the schema forces (a bracket ceiling, a bracket rate, a scale factor) must equal exactly one `const` node whose citation strings are a subset of the enclosing node’s citations. The same fraction may be two constants when the law is different. The tax 10% rate and the saver’s 10% rate are both `1/10`, and the three legal zeros (married-filing-separately applicable amount, Roth limit reduced to zero, saver’s 0% rate) are different nodes. The enclosing node cites only the authority that applies to it, so the subset test picks one constant.
4. The Roth $10 cuts are inline rationals. They are not published dollar amounts, and the pack does not pretend that each of them is a line of the notice. The checker recomputes every cut from the cited applicable amount, width, and limit (`start + 10 × k × width / limit`) and requires the inline cuts to be exactly that multiset. The Roth node cites 26 USC 408A(c)(3)(A), 26 USC 219(g)(2)(C), and Notice 2023-75. The $200 constant cites 26 USC 219(g)(2)(B). Each remaining multiple of $10 from $210 through $7,990 cites 26 USC 219(g)(2)(C) and 26 USC 408A(c)(3)(A). The full $7,000 piece cites the notice’s $7,000, not the rounded-step node that happens to equal $7,000 on the age-50 schedule.

Regime citations are the node’s citations plus the citations of the nodes the taken piece actually references (`crates/graphula-core` already does this; this milestone does not change it). A witness’s `sources` must be a subset of the point evaluation’s citations and of the atlas regime that contains the point. A regime with an empty citation list fails the check.

Filing status is not collapsed. Qualifying surviving spouse shares the joint tax table, the joint standard deduction, and the joint Roth schedule, and shares the “all other filers” saver’s schedule. Those are four different statutes. The circumstance has its own value.

## 4. The pack

`fixtures/cited-reference-pack.json`, produced by `hack/gen_cited_reference_pack.py`.

Synthetic inputs (not cited figures):

| Name | Kind | Range and default |
|---|---|---|
| `magi` | parameter, usd | 0 to 250,000, default 0. The window includes the joint Roth end at $240,000. |
| `taxable_income` | parameter, usd | 0 to 800,000, default 0. The window includes the joint 37% threshold at $731,200. |
| `qualified_savings_contributions` | parameter, usd | 0 to 10,000, default 2,000. |
| `filing_status` | circumstance | `joint`, `qualifying_surviving_spouse`, `head_of_household`, `unmarried`, `married_separate`. Default `unmarried`. |
| `age_50` | circumstance | `no`, `yes`. Default `no`. |
| `lived_apart_all_year` | circumstance | `no`, `yes`. Default `no`. |

Outputs:

- `basic_standard_deduction` — the §3.15(1) amount for the filing status.
- `ordinary_income_tax` — Tables 1–4 selected by filing status. Qualifying surviving spouse uses Table 1. `taxable_income` is an input, not “modified AGI minus the standard deduction”. The two outputs are independent so each witness states one fact.
- `savers_credit` — rate times `min(contributions, 2000)`.
- `savers_credit_tier` — the symbols `fifty_percent`, `twenty_percent`, `ten_percent`, `zero_percent`.
- `roth_ira_contribution_limit` — the staircase of §2.4.

The Roth expression is one node. A `when` on filing status, then a `when` on `lived_apart_all_year` for married filing separately, then a `when` on `age_50`, selects one `first_match`. The engine evaluates a `when` branch only where that branch can be true, so a sweep at a fixed filing status and age evaluates one staircase. Each staircase is on the order of 680 or 780 cases. The 1D engine already evaluates a `first_match` iteratively, and it already tests a chain of 200,000 cases. Six staircases are inlined so the five that the circumstance rules out are not built as nodes the sweep would have to evaluate anyway.

On a sweep of modified AGI over `[0, 250000]` the unmarried under-50 staircase is 682 regimes: 680 steps from $7,000 down to $210, the $200 floor, and $0. The age-50 staircase is 782 regimes: 780 steps from $8,000 down to $210, the floor, and $0. The saver’s credit at a fixed contribution is 4 regimes. Each tax table on `[0, 800000]` is 7 regimes.

`fixtures/us-tax-2024.json` is a different file. Its saver’s credit is a synthetic cliff and its Roth phase-out is a smooth `linear_phaseout`. Those approximations are not copied here.

## 5. Witnesses

`fixtures/cited-reference-pack-witnesses.json`. Each witness names a synthetic circumstance, synthetic parameter values, one output, the expected determined value or symbol, the source strings that must appear, and the atlas window that must contain the point.

The acceptance check (`hack/acceptance/m10_1_check.py`) does all of the following:

- `graphula validate` on the pack.
- The citation rules in §3, including the recomputed Roth cuts.
- `graphula eval --json` equals every witness, and the witness sources are a subset of that evaluation’s citations.
- `graphula atlas --json` has exactly one regime containing the witness point, the regime’s closed form equals the witness at that point, and the witness sources are a subset of the regime’s citations.
- An independent statutory recomputation (integer floor division, `fractions.Fraction`, no binary floating point) of every witness and of the midpoint of every regime on the atlases in the next paragraph. The witness file, the formula, and the CLI must agree.

Atlases whose every regime midpoint is recomputed:

- `roth_ira_contribution_limit` on `magi` in `[0, 250000]`, contribution $2,000, taxable income $0, for unmarried under 50, unmarried age 50, joint under 50, and married filing separately under 50 who did not live apart.
- `savers_credit` and `savers_credit_tier` on the same window for unmarried, joint, and head of household, contribution $2,000.
- `ordinary_income_tax` on `taxable_income` in `[0, 800000]` for unmarried, joint, head of household, and married filing separately.
- `basic_standard_deduction` on one `magi` sweep, plus a point evaluation for every filing status.

Spot witnesses that pin the published arithmetic: unmarried under 50 at modified AGI $140,000 → $7,000; at $147,000 → $6,540; at `1022149/7` → $7,000 and at `1022150/7` → $6,990; at $160,550 → $210; at `1123999/7` → $210; at `1124000/7` → $200; at $160,572 → $200; at $160,999 → $200; at $161,000 → $0. Age 50: below the phase-out → $8,000; at $160,624 → $210; at $160,625 → $200. Married filing separately, lived apart `no`, at $100,000 → $0; lived apart `yes`, at $100,000 → $7,000. Qualifying surviving spouse: Roth matches joint, saver’s credit matches all-other-filers, standard deduction $29,200, tax table Table 1. Saver’s credit, unmarried, contribution $2,000: $23,000 → $1,000; `46001/2` → $400; $24,000 → $400; $25,000 → $400; $25,001 → $200; $38,250 → $200; $38,251 → $0. Contribution $5,000 on the 50% band → $1,000, not $2,500. Contribution $0 on that band → credit $0 and tier `fifty_percent`. Tax: unmarried taxable income $47,150 → $5,426 and $50,000 → $6,053; joint taxable income $100,000 → $12,106; married filing separately at $365,600 → $98,334.75.

## 6. What M10.3 compares

Implemented in `hack/acceptance/m10_grid_miss.py` and wired into `hack/acceptance/m10.sh` (using `fractions.Fraction`, zero IEEE-754 float comparisons).

Two `--mode skipped-regime` proofs (an adjacent grid cell `(g_k, g_{k+1})` strictly encloses `>= 2` real atlas boundaries `b_1 < b_2` and skips an entire interior regime with zero grid samples):

- **Saver’s credit skipped-regime miss:** `fixtures/cited-reference-pack.json`, `savers_credit` and `savers_credit_tier`, `filing_status=unmarried`, `qualified_savings_contributions=2000`, grid spacing `$10,000` on `[0, 40000]`. The samples at `$20,000` (`$1,000`, `fifty_percent`) and `$30,000` (`$200`, `ten_percent`) enclose the cliffs at `$23,000` and `$25,000` and skip the entire `($23,000, $25,000]` 20% regime (`$400` at modified AGI `$24,000`).
- **Roth IRA skipped-regime miss:** `roth_ira_contribution_limit`, `filing_status=unmarried`, `age_50=no`, `lived_apart_all_year=no`, grid spacing `$1,000` on `[160000, 161000]`. The samples at `$160,000` (`$470`) and `$161,000` (`$0`) skip 26 interior `$10`-step regimes strictly inside `(160000, 161000)` (e.g., `[1120100/7, 1120250/7)` at `$460`) as well as the `$200` floor `[1124000/7, 161000)`.

One `--mode subgrid-boundary` proof (a real atlas boundary lies strictly inside `(g_k, g_{k+1})` where a fixed grid has zero samples):

- **Roth IRA sub-grid rational cliff miss:** `roth_ira_contribution_limit`, `filing_status=unmarried`, `age_50=no`, `lived_apart_all_year=no`, grid spacing `$1` on `[160570, 160573]`. The atlas cliff at modified AGI `1124000/7` (`$160,571` and `3/7`) lies strictly inside the open cell `($160,571, $160,572)`: a `$1` grid has zero samples inside `($160,571, $160,572)` and cannot locate `1124000/7`. Point evaluation on each side confirms the atlas: `2247997/14` (`$210`) vs. `1124002/7` (`$200`), matching spot witnesses `1123999/7 -> $210` and `1124001/7 -> $200`.

Negative control: running `--mode skipped-regime` on Saver’s `[20000, 30000]` with `--delta 1000` hits `($23,000, $25,000]` at `$24,000` and exits non-zero.

## 7. M10.2

M10.2 stays `blocked`. Its `blocked_on` is an external engine that exposes a `graphula.witness/v1` runner. M1.2 verifies `graphula verify` and `graphula probe` against a stub. This pack does not call an oracle. When a runner exists, the witness file of §5 is the list `graphula verify --oracle` should pass, and a one-dollar change to any witness should fail. That command is not an acceptance check of M10.1.

## 8. What does not change

No domain identifier, tax table, or citation string is added under `crates/`. Arithmetic stays exact rational. The pack uses no JSON float. `hack/ci.sh` is not edited. With both M10.1 and M10.3 implemented, `hack/acceptance/phases.json` sets `M10.skeleton` to `false` and `sh hack/acceptance/m10.sh` exits `0`, while M10.2 remains `blocked` on an external `graphula.witness/v1` runner.

## 9. Verification

```sh
python3 hack/gen_cited_reference_pack.py
python3 -I -B hack/acceptance/m10_1_check.py
sh hack/acceptance/m10.sh
sh hack/ci.sh
```

`m10.sh` builds `graphula-cli`, runs `hack/acceptance/m10_1_check.py`, runs the M10.3 skipped-regime, sub-grid rational threshold, and negative-control proofs via `hack/acceptance/m10_grid_miss.py`, and exits `0` with `[m10] PASS`. `sh hack/ci.sh` exits `0` with `[M10] PASS (hack/acceptance/m10.sh)`.
