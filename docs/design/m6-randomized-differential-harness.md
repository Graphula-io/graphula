# M6 Design: Randomized Differential Harness

> Status: implemented and verified 2026-12-01 (`hack/acceptance/m6.sh`). Governs milestone M6 (`M6.0`–`M6.5`) in [docs/PHASES.md](../PHASES.md). M6.4, the rule for `and` and `or` that does not depend on operand order, was added and verified 2026-12-02 (§4.4), and M6.5, which stops the point evaluator copying the operands of a condition, the same day. Answers findings R9 and R12 in [docs/DESIGN.md](../DESIGN.md) §3 and writes down the 2D contract of R13.

## 1. What the harness establishes

Graphula claims that every regime it reports is exact: inside a regime, the reported closed form equals what the formula graph evaluates to, and the regimes cover the swept domain with no gap and no overlap. Through `v0.1.0` that claim is checked on fixed fixtures.

The harness checks it on graphs nobody wrote by hand. A seeded generator produces a formula graph and a set of rational points. Three evaluators answer for each point:

| Evaluator | Where it lives | What it is |
|---|---|---|
| Regime engine | `graphula-core` (`discretize_1d`, `discretize_2d`, `tune_1d`, `tune_2d`) | The code under test. Answers by locating the point in a regime and applying that regime's closed form. |
| Point evaluator | `graphula-core` (`eval_point` called without an axis window) | The direct scalar evaluator added in M5. A second production code path. With an axis window `eval_point` goes through the regime engine, so the harness never passes one. |
| Reference interpreter | The harness, test-only | Written from `spec/graphula-v1.md` and nothing else. No regimes, no pruning, no caching across points. Shares only `Rational`, `Outcome` and the IR types with the code under test. |

A case passes when all three agree exactly, outcome status and message included.

- With one swept parameter, a disagreement between the two production paths is a bug in one of them. Finding R12 is such a disagreement, and M6.0 fixes it before the harness lands.
- With two swept parameters the regime engine does not represent boundaries or equality loci (finding R13). The 2D properties are therefore stated for points in *general position*, defined in §3.3, and the harness counts the points it sets aside.
- An agreement between both production paths that the reference rejects is a bug in the shared reading of the specification, or in the reference. A human resolves it against the specification text.

The reference can only be written from the specification if the specification says what each operator yields when an operand is `unresolved` or `outside_scope`. Through `v0.1.0` it does not. M6.0 and M6.1 add those statements to `spec/graphula-v1.md`, taken from the behavior of the point evaluator. M6.4 then changes one of them on purpose: the outcome of `and` and `or` no longer depends on the order of their operands (§4.4).

The harness does not prove correctness. It makes the claim falsifiable on a population that grows with the case budget, and it turns every later change to the engine into a comparison against two other answers.

## 2. Determinism

- The generator draws from a SplitMix64 generator implemented in the harness. The workspace has no external crates, and the harness adds none.
- One `u64` seed fully determines a case: the graph, the window, the state, the points and the labeled records.
- `sh hack/ci.sh` runs a fixed first seed and a fixed case count, so the gate is reproducible on any machine.
- Two environment variables widen a run without changing code: `GRAPHULA_CHECK_SEED` (first seed) and `GRAPHULA_CHECK_CASES` (case count). `sh hack/soak.sh` sets a large count.
- A failing case prints its seed, the property that failed, the point, and all three answers, and writes the generated graph as `graphula/v1` JSON to a temporary file whose path it prints. Re-running with that seed and a case count of one reproduces it.
- A seed that exposes a defect is added to a pinned list that runs on every invocation. A pinned seed reproduces its defect only while the generator is unchanged, so every such defect also gets a hand-written test.

## 3. The generator

### 3.1 Graphs

A graph is generated as `graphula/v1` JSON text and then parsed and validated by `graphula-ir`, so every case also exercises the parser, and the text is the reproduction when a case fails.

A generated graph has between 1 and 3 numeric parameters, between 0 and 2 circumstances with 3 values each, and between 2 and 12 nodes in topological order. Each node's expression is drawn from the operator table of `spec/graphula-v1.md` by value type:

| Type | Operators drawn |
|---|---|
| `Num` | `const`, `param`, `ref`, `add`, `sub`, `scale`, `mul`, `min`, `max`, `clamp`, `when`, `first_match`, `brackets`, `linear_phaseout` |
| `Sym` | `sym`, `ref`, `when`, `first_match` |
| `Set` | `tags`, `ref`, `tag_if`, `set_union`, `set_diff`, `when`, `first_match` |
| Any type | `unresolved` and `outside_scope`, drawn only as a branch of `when` or `first_match` beside a typed sibling |
| Condition | `cmp` with all five comparators, `sym_eq`, `sym_in`, `has_tag`, `circumstance_eq`, `circumstance_in`, `param_missing`, `and`, `or`, `not` |

Constants are small rationals with denominators drawn from `{1, 2, 4, 5, 10, 100}`, so that boundaries land on, between and next to the points drawn. Expression depth is capped at 4.

Two rules shape the generator:

- An unlabelled `first_match` records an active case by its bare name. The generator keeps case names unique across a graph, because the same name in two nodes would make their provenance indistinguishable. This engine behavior is recorded in `docs/user/limitations.md`.
- `brackets` tiers are generated in increasing order of `up_to` with an open-ended tier last or absent, which is what the validator requires.

### 3.2 Staying affine, and leaving it on purpose

The regime engine requires every expression it evaluates to be affine along the swept axes on each interval or cell, and returns `NonAffineSweep` when two factors of a product both vary there. The generator tracks, for every expression, whether it depends on a swept parameter.

- In every case, a `mul` or a `linear_phaseout` is generated with at most one side that depends on a swept parameter. This is stricter than the engine needs, since `mul(when(x < 5, 1, 2), x)` is piecewise affine and accepted, but it is sufficient: the engine must either discretize such a graph or refuse it with an arithmetic overflow or, in 2D, with its cell-budget error. The harness counts both refusals.
- In a fixed share of cases the harness also builds a second graph: the same nodes plus one node whose expression is `x * (x + 1)` for a swept `x`. The engine evaluates every node of a graph during a sweep, whichever outputs are requested, and both factors of that product vary on every interval. The engine must refuse the second graph with `NonAffineSweep`. Returning an atlas is a failure.

### 3.3 Points

For one swept parameter and a window `[lo, hi]`, the harness draws points of four kinds, because a regime engine can put a point on or next to a boundary on the wrong side:

1. every reported breakpoint itself, and both ends of the window;
2. the midpoint of every reported regime;
3. a point one step inside each end of every regime, the step being a fixed fraction of the regime's width;
4. a fixed spread of rationals across the window.

For two swept parameters, a point is in **general position** when both of these hold:

1. It lies strictly inside one reported cell, by an exact point-in-polygon test. This keeps it off every boundary the engine split on.
2. Every `cmp` that the reference interpreter consults at the point with two equal sides still has two equal sides at two nearby points of the same cell, taken in different directions. A tie that persists is an identity, such as a fixed parameter that sits on a threshold, and the engine is exact there. A tie that does not persist is an equality locus, which the 2D engine does not represent.

Only `cmp` is recorded. `min`, `max`, `clamp`, `brackets` and `linear_phaseout` are continuous where their branches meet, so a tie inside them changes no value.

For the closed-form property the reference evaluates every requested output of the graph. For the tuning properties the test is made per record, with that record's parameters, and the cell is a cell of the tuning report; a point is in general position for a corpus when it is so for every labeled record.

The harness draws each cell's reported witness and points between the witness and each edge and vertex of the cell. It checks the points in general position and counts the others.

### 3.4 Labeled records

For tuning properties the generator also draws a corpus, of 5 to 60 records when one parameter is swept and of 3 to 14 when two are: parameter values, circumstance values and an expected label for one categorical output. Some parameter values are omitted so that `unresolved` reaches the confusion counts.

## 4. Properties

Each property is a statement the harness checks on every generated case. `eval3(p)` means the three evaluators' answers at point `p`, all required to be equal.

### 4.1 One swept parameter

| | Property |
|---|---|
| P1 | **Coverage.** The first regime starts at `lo`, closed; the last ends at `hi`, closed; each regime ends where the next begins. Every drawn point lies in at least one regime. |
| P2 | **Disjointness.** At every shared endpoint exactly one of the two regimes is closed. Every drawn point, breakpoints included, lies in exactly one regime. |
| P3 | **Closed form.** For a point `p` in a regime with `Num` formula `slope * x + intercept`, that value at `p` equals `eval3(p)`. For `Sym` and `Set` outputs the regime's value equals `eval3(p)`. Outcome status (`determined`, `unresolved`, `outsideScope`) and its message are part of the comparison. |
| P4 | **Boundary bookkeeping.** Each boundary sits where its two regimes meet. Its reported value jump and slope jump for an output equal the differences of the two regimes' closed forms at that position, and its kind is the one those differences imply under the order status change, cliff, label flip, kink, rule change. |
| P5 | **No needless split.** In the atlas of a single output, two neighbouring regimes differ in closed form, active branches or citations. The atlas of several outputs splits exactly where the atlas of some single output does; a position is a regime of its own exactly when it is one for some output or when two outputs put it on different sides, and otherwise it sits on the side its outputs agree on. |
| P6 | **Fail-closed on a non-affine product.** The second graph of §3.2 is refused with `NonAffineSweep`. |

P5 asks for more than `docs/DESIGN.md` §5 promises. The invariant there says segments merge *only when* their closed forms and provenance are identical. P5 adds the converse, that they *do* merge then, which is what makes an atlas minimal. It is stated per output because a regime records the union of its outputs' active branches: two neighbouring regimes of a joint atlas can look alike while one output's own provenance differs between them.

When the engine itself returns an arithmetic overflow, the case is counted and no value is compared. The harness cannot check that an overflow never yields a value, because the reference uses the same `Rational`.

### 4.2 Two swept parameters

| | Property |
|---|---|
| P7 | **Closed form.** For a drawn point in general position, the formula of the cell that contains it equals `eval3(p)` at that point. |
| P8 | **Area.** The cells' areas sum exactly to the area of the box. |
| P9 | **Adjacency.** Each reported adjacency names two different regimes, its edge has positive length, and both ends of the edge lie on both polygons. |

### 4.3 Tuning

| | Property |
|---|---|
| P10 | **Counts, 1D.** For every reported interval, the confusion counts equal the counts obtained by evaluating every record with `eval3` at the interval's witness. For an interval with a closed end, the same holds at that end. |
| P11 | **Optimality, 1D.** No drawn point has a strictly better objective value than the reported optimum while satisfying the constraints. |
| P12 | **Counts, 2D.** For every reported cell and every drawn point of that cell in general position, the confusion counts equal the counts obtained by evaluating every record with `eval3` at that point. |
| P13 | **Optimality, 2D.** No drawn point in general position has a strictly better objective value than the reported optimum while satisfying the constraints. |

P12 and P13 were not true of `tune_2d` as M6 found it. It counted a cell by evaluating every record at the cell's witness, and when that witness was not in general position the count could be one that holds only on a line (finding R13). Until M7.1 the harness set such a cell aside and counted it, and treated a miscount at a witness in general position as a failure.

M7.1 takes counts from regime classes (2026-12-01). The harness now sets no cell aside: a cell whose counts differ from the brute-force counts at its points in general position is a failure, and so is a point in general position that is feasible and better than the reported optimum. The two seeds pinned for R13 must pass with a witness still on a locus. M7.1 adds its own property in `tests/tune2d_paths.rs`: the new path and the retained M5 path return reports equal in every field but the counters, with the exception its design states.

### 4.4 Order of operands

M6.0 wrote down the rule the point evaluator had: `and` and `or` take their operands from left to right and stop at the first that settles the result or is not determined. Under it, `and(y > 0, x < 5)` with `y` missing is `unresolved` everywhere, and `and(x < 5, y > 0)` is `false` wherever `x >= 5`. The order in which an author wrote two conditions changed the answer. M6.4 replaces that rule with one in which it cannot: a `false` operand makes an `and` false and a `true` operand makes an `or` true whatever the others are, and otherwise the precedence of the specification applies across all operands. `spec/graphula-v1.md` states it under "Outcomes in conditions".

**What a condition cites.** Left to right also decided what a condition cited: every operand up to the one that stopped it. Without an order, three readings were tried, each on a build of its own.

| Reading | What it does | Why it was kept or dropped |
|---|---|---|
| Every operand is cited | A regime cites what was read, as it does for `cmp`, `min` and `max` | Dropped. A guard that is false no longer prunes the operands beside it: with `and(mode == "on", a > 0, b > 0)` and `mode` off, a sweep of a parameter that only `a` reads has two regimes where it had one, and `explain` names a tipping point at which no output changes. `v0.1.0` did the same when the guard was written last |
| Every settling operand is cited | Only what decides the outcome is cited | Dropped. A regime ends wherever an operand goes from settling to not settling beside another that settles throughout. It gave the sweep of `derived_tags` over `anomaly_score` in `fixtures/derived-categorization.json` three regimes where it has two, the third starting at a point where no output changes |
| One settling operand is cited, the one that cites least | The simplest sufficient reason | Kept. An operand that settles and cites nothing prunes all the others, wherever it was written, which is what a guard is for. Both cases above keep the regimes they had |

Where no operand settles, every operand is cited under all three readings, since each was needed. The reading kept is not free of regimes that end where no output changes: where two operands that both cite something settle on overlapping stretches, the one that cites less takes over where it starts to settle. No reading that cites a settling operand avoids that.

**Refusals.** Left to right never evaluated an operand written after one that stopped it. With no order, every operand is evaluated, unless one of them prunes over the whole sweep or at the point evaluated. In that case the others are not needed, and a refusal met in one of them is dropped, whatever the order. In a sweep that covers the operand's own expression only, since a sweep evaluates every node of the graph before any condition. Otherwise a refusal in any operand refuses the condition, and of several refusals a fixed one is reported. So a sweep can be refused, or cut into more cells on the way to its answer, where `v0.1.0` was not; `docs/user/limitations.md` says so.

`tests/condition_order.rs` gives every generated graph a citation on each node and a text of its own on each `unresolved` and `outside_scope` leaf, since the generator draws neither. It then answers the graph as it stands and again with the operands of each `and` and `or` reversed, and again with them moved round by one place. Each node is asked for on its own: a sweep of several outputs reports the union of their active branches and citations, in which what one condition lost can be hidden by another node. A node is compared only if it reads a reordered `and` or `or`, in its own expression or through the nodes it refers to, since no other node can change. Two different texts rarely meet in one condition at the default size, so the choice among texts is pinned by the hand-written tests and not here.

| | Property |
|---|---|
| O1 | **One parameter, whole atlas.** The two orders give the same atlas: the same regimes with the same closed forms, active branches and citations, and the same boundaries. |
| O2 | **Point evaluation.** `eval_point` gives the same outputs, active branches and citations for the two orders at every end and midpoint of a regime. |
| O3 | **Provenance, 1D.** At every end and midpoint of a regime, the regime that holds the point and `eval_point` report the same active branches and citations. One difference at an end is tolerated and counted; §7 describes it. |
| O4 | **Two parameters, area by class.** The two orders give the same area to every combination of closed forms, active branches and citations. The cells are not compared: they are one convex decomposition of the same regions, and the engine cuts a region differently for the two orders. A pair in which either order is refused is counted and not compared. |
| O5 | **Provenance, 2D.** At the witness of a cell in general position, the cell and `eval_point` report the same active branches and citations. |

The reference interpreter follows the new rule for outcomes, so P3, P7 and the tuning properties check the outcomes against it. It tracks no provenance, which is why O3 and O5 compare the two production paths with each other. P5 compares active branches and citations between neighbouring regimes of one atlas; O3 and O5 are the first properties to compare them between the two evaluators.

The reference also keeps a left-to-right switch, used for one thing: the 1D test counts the comparisons in which left to right answers differently for the two orders, and requires a floor on that count. Without it a generator that never drew an operand that is not determined beside one that settles would pass O1 and O2 on nothing. The generator draws few of them, and the floor is one comparison in two hundred.

In two dimensions the engine overlays the cells of the operands. A cut made by one operand often separates nothing, because another operand has settled the result on both sides. The overlay keeps a cell of either operand whole when all its pieces received one value, and uses whichever side leaves fewer cells. Its cell budget is on the pieces, which are all held at once, and not on the cells that remain. Clipping one cell by another does different arithmetic from clipping the other by the one, so where one leaves `i128` the overlay tries the other. The hand-written tests in `tests/condition_agreement.rs` include a box that must stay one cell in either order, the budget, and a pair of half-planes that overflows one way round.

**What the rule costs at a point (M6.5).** Left to right, the point evaluator stopped at the first operand that settled a condition. Under the rule above it evaluates every operand unless one prunes, because a later operand can settle the condition and cite less. That is work `v0.1.0` did not do, on the path `batch`, `calibrate` and the C interface take for every record. As M6.4 left it, the evaluator also kept the operands in a list and combined them by copying the one it kept, with its sets of branches and citations. M6.5 folds the operands as they are evaluated and moves the one it keeps, so no operand is copied; `settle_owned` in `pwa.rs` is checked against `settle_step` on 1800 pairs of operands. The 10,000-record batch of `hack/bench.sh`, each binary started once before it is timed, medians of fifteen runs on one laptop:

| Path | `v0.1.0` | M6.4 | M6.5 |
|---|---|---|---|
| `graphula batch --json`, three outputs | 172.9 ms | 199.6 ms, 15.4% more | 181.1 ms, 4.7% more |
| `ffi.batch` through the Python binding | 173.8 ms | 198.3 ms, 14.1% more | 180.8 ms, 4.0% more |

The output of `batch` on 1,000,000 generated records is equal byte for byte before and after M6.5. What is left over `v0.1.0` is the operands that evaluation from left to right skipped. It is the price of an answer that does not depend on the order in which a condition was written, and it is paid only by a condition whose first settling operand cites something.

Until M6.5 `hack/bench.sh` timed its first workload, the CLI batch, from the first start of a binary it had just built, which costs 200 to 300 ms on the laptop these were measured on. It printed about 25,000 records a second for a path that runs at about 55,000. The script now starts the binary once before it times anything.

## 5. Discriminating failure

A harness that cannot fail proves nothing. Three checks show that this one can.

- **A wrong reference.** The gate runs the harness once against a *mutant reference*: the reference interpreter with one comparison changed, `<` read as `<=`. With the fixed seeds the harness must report a mismatch on P3. If the mutant passes, the gate fails. The mutant lives in the harness. No production code carries a fault-injection switch.
- **A run that checks nothing.** Every test asserts floors on the cases, points and comparisons it checked, and ceilings on the share it refused, skipped or set aside. A change that left the generator producing nothing checkable fails the test. `tests/condition_order.rs` asserts its floors and ceilings on any run of 200 cases or more, the soak run included, among them that half the points and witnesses at which provenance is compared carry an active branch.
- **A known defect.** The R12 tests and the seeds pinned for R12 must fail against the engine as it stood in `v0.1.0`, and pass after M6.0. The acceptance gate of M6.3 shows the first half mechanically: it exports the sources of the tag `v0.1.0` into a temporary directory, copies the harness into them, and expects those tests to fail there. Since M6.4 the hand-written tests state the rule that does not depend on operand order, and the gate also expects O1 and O4 to fail there. Both compare two sweeps of the regime engine, and the regime engine of `v0.1.0` depended on the order of the operands: it stopped combining them once the operands so far left the result open nowhere in the window, and of two outcomes of one precedence it reported the left one.

## 6. Where the code goes

| Path | Contents |
|---|---|
| `crates/graphula-core/tests/condition_agreement.rs` | The R12 reproduction, over both boolean operators, two windows, and the 1D and 2D engines (M6.0), restated in M6.4 for every order of the operands, with the precedence, the reported text, what a condition cites and which of two settling operands, pruning by a guard that cites nothing, when a refusal is dropped and when it is not, the cell that must stay whole and the budget of the overlay |
| `crates/graphula-core/tests/condition_order.rs` | O1 to O5 (M6.4) |
| `crates/graphula-core/tests/support/rng.rs` | SplitMix64 and bounded draws |
| `crates/graphula-core/tests/support/common.rs` | Run size from the environment, the seed named on any failure or panic, value comparison |
| `crates/graphula-core/tests/support/confusion.rs` | Confusion counts and metrics computed apart from the tuner |
| `crates/graphula-core/tests/support/geometry.rs` | Exact point-in-polygon tests and the points drawn in a cell |
| `crates/graphula-core/tests/support/generator.rs` | Graph, window, state and corpus generators |
| `crates/graphula-core/tests/support/reference.rs` | Reference interpreter, its mutant switch and its left-to-right switch |
| `crates/graphula-core/tests/differential_1d.rs` | P1 to P6 |
| `crates/graphula-core/tests/differential_2d.rs` | P7 to P9 |
| `crates/graphula-core/tests/differential_tune.rs` | P10 and P11 |
| `crates/graphula-core/tests/differential_tune2d.rs` | P12 and P13 |
| `hack/soak.sh` | Long run with a large case count |
| `hack/acceptance/m6.sh` | Fixed-seed run, mutant check, reproduction of one case from its printed seed, a count of cases per operator, the run against the `v0.1.0` sources, and `hack/soak.sh` at the case count that script fixes |

The tests are integration tests of `graphula-core`. They add no dependency and no public API.

## 7. Limits

- The generator covers the operator table of `graphula/v1`. A construct the generator cannot draw is not checked; the acceptance gate prints the count of cases per operator so that a silent gap is visible.
- Depth is capped at 4 and node count at 12. Deeper graphs are checked only by raising the caps in a soak run.
- The reference interpreter evaluates one point at a time. A regime the engine reports is checked at its ends, its midpoint and one step inside each end, however narrow it is. A regime the engine failed to report is seen only if a drawn point falls in it and the answers differ there.
- In 2D the harness says nothing about boundaries and equality loci, because the engine does not represent them (R13).
- P1 to P13 compare values and outcome status between the evaluators, and P5 compares active branches and citations between neighbouring regimes of one atlas. O3 and O5 compare active branches and citations between the regime engine and direct evaluation, at the ends and midpoints of regimes in 1D and at a cell's witness in 2D, and only on the graphs `tests/condition_order.rs` draws. One difference is known. Where the input of a labelled `brackets` is exactly zero on a sloped input, direct evaluation reports the `zero` branch and the regime that holds the point reports the first tier, while the values agree. O3 tolerates exactly that difference at an end of a regime and counts it; any other is a failure.
- There is no automatic shrinking of a failing case in M6. The printed seed and the dumped graph are the reproduction.
