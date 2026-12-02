# M6 Design: Randomized Differential Harness

> Status: M6.0, M6.1 and M6.2 implemented and verified 2026-12-01 (`cargo test -p graphula-core --test condition_agreement --test differential_1d --test differential_2d --test differential_tune --test differential_tune2d`). M6.3 is proposed. Governs milestone M6 (`M6.0`–`M6.3`) in [docs/PHASES.md](../PHASES.md). Answers findings R9 and R12 in [docs/DESIGN.md](../DESIGN.md) §3 and writes down the 2D contract of R13.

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

The reference can only be written from the specification if the specification says what each operator yields when an operand is `unresolved` or `outside_scope`. Through `v0.1.0` it does not. M6.0 and M6.1 add those statements to `spec/graphula-v1.md`, taken from the behavior of the point evaluator.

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

P12 and P13 are not yet true of the shipped `tune_2d`. It counts a cell by evaluating every record at the cell's witness, and when that witness is not in general position the count can be one that holds only on a line (finding R13). Until M7 replaces that evaluation, the harness treats such a cell as follows: a cell whose counts differ from the brute-force counts at its points in general position is set aside and counted if its witness is not in general position for the corpus, and is a failure otherwise. A point that P13 finds better than the reported optimum is likewise set aside only when the cell that holds the point was set aside under P12. That is the one way a miscounted cell displaces the true optimum. A better point in a cell whose counts are right means the tuner ranked its own cells wrongly, and is a failure.

M7 takes counts from regime classes. Its acceptance requires the number of cells set aside to be zero, and it adds its own property: the new path and the retained M5 path return equal reports, with the exception its design states.

## 5. Discriminating failure

A harness that cannot fail proves nothing. Three checks show that this one can.

- **A wrong reference.** The gate runs the harness once against a *mutant reference*: the reference interpreter with one comparison changed, `<` read as `<=`. With the fixed seeds the harness must report a mismatch on P3. If the mutant passes, the gate fails. The mutant lives in the harness. No production code carries a fault-injection switch.
- **A run that checks nothing.** Every test asserts floors on the cases, points and comparisons it checked, and ceilings on the share it refused, skipped or set aside. A change that left the generator producing nothing checkable fails the test.
- **A known defect.** The R12 tests and the seeds pinned for R12 must fail against the engine as it stood in `v0.1.0`, and pass after M6.0. The acceptance gate of M6.3 shows the first half mechanically: it checks out the tag `v0.1.0` into a temporary directory, copies the harness into it, and expects those tests to fail there.

## 6. Where the code goes

| Path | Contents |
|---|---|
| `crates/graphula-core/tests/condition_agreement.rs` | The R12 reproduction, over both boolean operators, two windows, and the 1D and 2D engines (M6.0) |
| `crates/graphula-core/tests/support/rng.rs` | SplitMix64 and bounded draws |
| `crates/graphula-core/tests/support/common.rs` | Run size from the environment, the seed named on any failure or panic, value comparison |
| `crates/graphula-core/tests/support/confusion.rs` | Confusion counts and metrics computed apart from the tuner |
| `crates/graphula-core/tests/support/geometry.rs` | Exact point-in-polygon tests and the points drawn in a cell |
| `crates/graphula-core/tests/support/generator.rs` | Graph, window, state and corpus generators |
| `crates/graphula-core/tests/support/reference.rs` | Reference interpreter and its mutant switch |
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
- The harness compares values and outcome status. It does not compare active branches or citations. One difference is known: where the input of a labelled `brackets` is exactly zero on a sloped input, direct evaluation reports the `zero` branch and the regime that holds the point reports the first tier, while the values agree.
- There is no automatic shrinking of a failing case in M6. The printed seed and the dumped graph are the reproduction.
