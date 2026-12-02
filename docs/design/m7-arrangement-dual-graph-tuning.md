# M7 Design: 2D Tuning over the Arrangement's Dual Graph

> Status: proposed 2026-12-01. M7.1 (§5), M7.2 (§6) and M7.4 (§8) implemented 2026-12-01 in `crates/graphula-core/src/tune2d.rs`, `sweep2d.rs` and `crates/graphula-ir/src/wide.rs`, and checked by `cargo test -p graphula-core --test tune2d_paths` and `sh hack/bench.sh`. M7.3 (§7) implemented 2026-12-02 in `crates/graphula-core/src/regions2d.rs` and `tune2d.rs`, and checked by the same test and by `hack/acceptance/m7.sh`; M7.4 was done ahead of it, for the reason §8 gives. Governs milestone M7 (`M7.1`–`M7.4`) in [docs/PHASES.md](../PHASES.md). Answers findings R5, R6 and R8 in [docs/DESIGN.md](../DESIGN.md) §3, and the tuning half of R13. Relative to [m5-joint-2d-tuning-and-benchmarks.md](m5-joint-2d-tuning-and-benchmarks.md) §2.2 it extends step 1, keeps step 2, replaces steps 3 and 4, and in M7.3 changes the selection of step 5 from cells to regions.

## 1. The problem

For a labeled record `r`, sweeping two parameters over a box `B` partitions `B` into convex regimes. Each regime has one prediction class for `r`: `Positive`, `Negative`, `Unresolved` or `OutsideScope`. The *confusion tuple* of a set of classes, one per record, counts the records in each bucket: `tp`, `fp`, `tn`, `fn`, `unresolved`, `outside_scope`.

The tuner must find the parts of `B` on which every record's class is fixed, give each its tuple, find the best under an objective and constraints, measure the area where the best value holds, and report the `(FPR, Recall)` frontier.

M5 enumerates cells on which the classes are fixed and evaluates the whole corpus at one point of each. This design classifies the corpus once. It then moves from a cell to its neighbor and changes only the counts of the records whose class changes at the edge between them.

## 2. Definitions

- **Class of a record at a cell.** The class of the regimes of `r`'s own 2D atlas that meet the cell. A cell can meet several regimes of `r`, and the last paragraph of this section shows that they all have one class. This is the regime engine's answer. It equals what `eval_point` returns at any point of the cell that lies on no boundary and no equality locus of `r`; finding R13 describes the points where the two differ.
- **Class boundary `S_r`.** The union of the positive-length edges shared by two adjacent regimes of record `r` that have different classes. `discretize_2d` already reports these edges as adjacencies. Edges are closed segments.
- **Separating line.** The supporting line of an edge in some `S_r`, in the canonical form `a*x + b*y + c = 0` that M5 uses. `L` is the set of distinct separating lines over all records.
- **Owner entry.** A tuple `(r, I, c_neg, c_pos)` attached to a line `l` in `L`: the class boundary of `r` covers the closed segment `I` of `l`, with class `c_neg` on the side where `a*x + b*y + c < 0` and class `c_pos` on the other. Adjacent entries of one record with the same class pair are merged, so an entry's segment is a maximal stretch of `l` with that pair.
- **Arrangement.** The subdivision of `B` by `L`. Its *cells* are open convex polygons. Its *edges* are the open segments of a line between two consecutive vertices on that line. Its *vertices* are the points where two lines meet, or where a line meets the boundary of `B`. With `n` lines there are at most `(n*n + n + 2) / 2` cells.
- **Dual graph `G`.** One node per cell. Two nodes are joined once for every arrangement edge the two cells share. `G` is connected.

A cell meets no line of `L`, and every `S_r` lies on lines of `L`. So no cell meets any `S_r`, and the class of every record is constant on every cell.

## 3. Why counts can be carried across an edge

**Lemma 1 (an arrangement edge is never half inside a class boundary).** For every arrangement edge `e` and every record `r`, either `e` lies inside `S_r` or `e` does not meet `S_r`.

*Proof.* Let `e` lie on line `l`. `S_r ∩ l` is a finite union of disjoint closed segments. Suppose an endpoint `p` of one of them, `s`, lay in the relative interior of `e`. No other line of `L` passes through `p`, so there is a disc `D` around `p`, inside `B`, that meets no other line of `L` and no segment of `S_r ∩ l` other than `s`. Every piece of `S_r` lies on a line of `L`, so inside `D` the boundary `S_r` is a slit: the part of `s` on one side of `p`, with `p` itself. `D` minus that slit is connected. Any two points of it are joined by a path that stays off `S_r`, and such a path only passes from one regime of `r` to another across edges that do not change class, or through vertices that are not on `S_r`. So the class of `r` is the same at both points, and in particular on the two sides of the slit. That contradicts the definition of `S_r`, whose edges separate different classes. Hence every endpoint of `S_r ∩ l` is an arrangement vertex, and `e` is wholly inside or wholly outside. ∎

**Lemma 2 (only owners change).** Let cells `c` and `c'` share the edge `e` on line `l`. Record `r` has different classes in `c` and `c'` exactly when `e` lies inside `S_r`. In that case `l` carries an owner entry `(r, I, c_neg, c_pos)` with `e` inside `I`, and the two classes are `c_neg` and `c_pos`.

*Proof.* The class of `r` is constant on `c` and on `c'` (§2). A short path from `c` to `c'` through the interior of `e` crosses no line but `l`, and crosses `l` only at a point of `e`. If `e` does not meet `S_r` the path never meets `S_r`, so the class is unchanged. If `e` lies inside `S_r`, the path crosses an edge of `S_r`, whose two sides have different classes by definition, and by Lemma 1 that edge's owner entry covers all of `e`. ∎

**Consequence.** Write `delta(e)` for the change the owner entries covering `e` make to the tuple when `e` is crossed from its negative side to its positive side: each such record leaves the bucket of `(truth_r, c_neg)` and enters the bucket of `(truth_r, c_pos)`. Then

```text
tuple(c') = tuple(c) + delta(e)        crossing e from c on the negative side to c' on the positive side
tuple(c)  = tuple(c') - delta(e)       crossing the other way
```

The tuple of every cell follows from the tuple of one cell and the owner entries. After the corpus has been classified at one cell, no record is examined again except at an edge it owns.

**The deltas are conservative.** Because every cell has one tuple, the deltas summed around any cycle of `G`, each taken with the sign of the direction in which its edge is crossed, are zero. The implementation is to use this as a check it carries with it: wherever a cell can be reached by two routes, both must give the same tuple, and a mismatch is an internal error that fails the run.

## 4. The tuning contract

Two things that M5 left unstated are settled here.

**Candidates are cells (R8).** The candidates of 2D tuning are the cells of the arrangement, which are open and two-dimensional. Edges and vertices are not candidates. A point on an edge can have a tuple that neither neighboring cell has, when two records sit exactly on their boundaries there. Such a point has zero margin in at least one direction, so a value tuned to it can flip under a rounding of that parameter. 1D tuning keeps exact open and closed interval ends as it does today.

**Counts are regime classes (R13).** A cell's tuple is built from the class of each record at that cell, as defined in §2, and not from a point evaluation. M5 evaluates `eval_point` at the cell's vertex centroid. That agrees with the regime class unless the centroid lies on a boundary or an equality locus of some record, where it can return a value that holds only on a line, and M5 then counts the whole cell by it. Under this design a cell's witness is a point to report, and no count depends on it.

## 5. M7.1, the tracer bullet: walk an explicit dual graph

✅ Implemented 2026-12-01 as `tune_2d`. Since M7.2 `tune_2d` is the sweep of §6, and this walk is kept as `tune_2d_by_walk`, hidden from the documentation, as a reference for the comparison test. The thinnest change that exercises the lemmas in code. The cell construction of M5 stays.

1. For each record, run `discretize_2d` as M5 does. Besides the separating lines, record the owner entries: for each adjacency between regimes of different class, the segment and the class on each side of its line. The edge of an adjacency runs along the counter-clockwise boundary of its left regime, so that regime lies to the left of the edge's direction. Which side of the line that is follows from the sign of the coefficient by which the line was divided into canonical form. No side test is computed.
2. Build the cells by the M5 splitting loop.
3. Build `G`. Key every cell edge by its two endpoints in increasing order. Because every separating line crosses the whole box, two cells that touch along a segment have that segment as a common edge with the same endpoints. A key therefore holds one cell whose counter-clockwise boundary runs the edge in increasing order and one whose boundary runs it the other way, or a single cell when the edge is on the boundary of `B`. Two cells that run an edge the same way, and a single cell on an edge inside `B`, are internal errors.
4. Classify the corpus once, at one cell: for each record, take the class of the regimes of its atlas that contain that cell's witness. For this, step 1 keeps a *class map* for each record: the polygon and the class of every regime of its atlas. By §2 the regimes that contain the witness have one class, and anything else is an internal error. This is the only classification of the corpus, and it calls `eval_point` not at all.
5. Traverse `G` breadth-first from that cell. Crossing an edge applies `delta(e)`, taken from the owner entries of the edge's line whose segment covers the edge. The lookup scans the owner entries of that line. An entry that covers part of an edge contradicts Lemma 1 and is an internal error. The entries of one record do not overlap: those with the same pair of classes that overlap or touch are merged (§2), and building them fails with an internal error when a record has two different class changes on one stretch of a line. So at most one entry of a record covers an edge.
6. Every edge of `G` is crossed once. Where it leads to a cell the traversal has already reached, the tuple it gives must equal the tuple that cell has. This is the conservative check of §3, made on every edge the traversal did not need.

An internal error returns no report. Besides those named in the steps, the walk returns one when a shared cell edge lies on a line where no record changes class, when a count would leave its range, and when a cell cannot be reached across shared edges.

The M5 evaluation loop is kept as a reference implementation, `tune_2d_by_evaluation`, public but hidden from the documentation so that an integration test can call it. The two paths must return reports that are equal in every field but the counters, except in one stated case: where, for some record, `eval_point` at an M5 witness differs from that record's regime class at the same cell. The test asserts that every difference between the counts of the two reports that it can decide is explained by such a witness, and counts those cases. The slice exits when that holds on the labeled fixture corpus and on the generated corpora of M6, and the report's counter `record_classifications` equals the number of evaluated records.

**What the test does.** `crates/graphula-core/tests/tune2d_paths.rs` recomputes every cell at its witness by brute force, twice: from the class of the regimes of each record's own atlas that contain the witness, and from `eval_point`. `tune_2d` must report the first tuple and the M5 path the second. A record whose point evaluation is not its regime class must have the witness on a locus: a comparison ties at the witness and not at both of two nearby points. When the test cannot decide that within `i128`, it counts the record as undecided. None is allowed on the fixture corpus or on the pinned seeds, and at most one in ten on a generated range of 200 cases or more. The test also finds the shared edges from the cells alone, checks Euler's formula for the subdivision, and requires `owner_updates` to equal the number of class changes that lie across shared edges, which is Lemma 2 counted.

**What it found (2026-12-01).** On the default run, `cargo test -p graphula-core --test tune2d_paths`:

| Corpus | Cases compared | Cells | Cells that differ | Record classifications by `tune_2d` | Point evaluations by the M5 path |
|---|---|---|---|---|---|
| Fixture: 20 labeled records, 36 parameter pairs, 2 graphs, 2 labels | 136 of 144 (8 are non-affine and refused by both) | 3546 | 0 | 2720 | 70920 |
| Generated: the 200 cases of `differential_tune2d.rs` | 200 | 967 | 0 | 1652 | 8890 |
| The two seeds pinned for R13 | 2 | 8 | 8, each on a locus | | |

With `GRAPHULA_CHECK_CASES=20000` in the release profile: 98193 cells, 46 of them differing, 287 point evaluations off their regime class, every one on a locus and none undecided. Before M6.4 changed what a condition answers when one of its operands is not determined, the same run gave 98169 cells and 47.

**The checks themselves.** `discretize_2d` and the cell construction do not produce input that makes an internal error fire, so the comparison test cannot show that the checks work. Eleven unit tests in `tune2d.rs` hand `count_by_walk`, `class_at` and `dual_graph` hand-built input. One is a consistent case. Each of the other ten breaks one guarantee and expects the error that names it.

**What the walk takes as given.** Each record's atlas is a partition of the box by its regimes, and every edge of positive length between two regimes of different class is reported as an adjacency. Property P8 of M6 checks on generated graphs that the regimes' areas sum to the box. No property checks directly that every class-changing edge is reported. The comparison test recomputes each record's class at every cell's witness from the regime polygons alone, so it shows a missing edge as a wrong count when that edge separates the witnesses of two cells. It does not show one that separates no two witnesses, as when the missing edge is a record's only boundary and no other line cuts the box.

**Arithmetic.** The walk computes the canonical line of every shared cell edge and tests the first witness against regime polygons, which M5 did not. M5 evaluated every record at every witness, which the walk does not. Either can leave `i128` where the other stays inside it, and both fail closed. In the 20000 generated cases neither path overflowed alone.

**Where the counters are.** In M7.1 the counters of §9 are on the library's report, `TuneReport2D.counters`. The CLI and the bindings print them from M7.2, where `hack/bench.sh` reads them.

**What M7.1 leaves as it was.** Every cell is still split by every line and held in memory, and `--max-cells` keeps its meaning and its default.

## 6. M7.2, the steel thread: build the arrangement by sweep

✅ Implemented 2026-12-01 in `crates/graphula-core/src/sweep2d.rs`, as `tune_2d`. M7.1 still tests every cell against every line and holds every cell in memory. M7.2 replaces the construction with a plane sweep that holds only the cells the sweep line currently crosses.

**Coordinates.** A vertical line has no height order on a vertical sweep line. The sweep therefore runs in sheared coordinates `x' = x + s*y`, with `s` the smallest positive integer that makes no line of `L` vertical. A positive `s` already makes no side of `B` vertical. A shear preserves areas, incidence and which side of a line a point is on. Points are kept in the original coordinates throughout. Only the order in which the sweep meets them uses `x'`.

**Segments.** Each line of `L` is clipped to `B`. The four sides of `B` are added as boundary segments with no owner entries. After the shear every segment has a left end and a right end.

**Status.** The segments that cross the sweep line, ordered bottom to top. The lowest and highest are always boundary segments. Each consecutive pair bounds one *active cell*, which carries its tuple and the vertices found so far on its lower and upper sides. Cells get identifiers in M7.3, which needs them.

**Events.** The points where a segment starts, ends or crosses another, taken in order of `x'` and then `y`. The queue holds the ends of the segments and, for crossings, only those of segments that are currently neighbors in the status. A crossing is taken out of the queue when its two segments stop being neighbors before they cross. With `n` lines there are `n + 4` segments, so the queue never holds more than `2*(n + 4)` ends and `n + 3` crossings, which is less than `3*(n + 4)` points. The sweep counts the crossings it has queued and returns an internal error if there are ever more of them than pairs of neighbors. All segments through one point are handled together: those that end there leave the status, those that pass through reverse their order, those that start there are inserted by slope. This is the standard treatment for several lines through one point and needs no perturbation, because every comparison is exact.

**At an event point `p`.**
- The cells between segments that end or cross at `p` close. Each closed cell is handed to the caller as a polygon built from its two vertex chains, with its tuple.
- The cell below the block of segments through `p` and the cell above it continue. Each gains `p` as a vertex.
- A new cell opens between each consecutive pair of segments leaving `p` to the right. Its tuple comes from the cell below it by applying the delta of the segment between them, taken on the edge that starts at `p`. Carrying this one step further, across the top segment, must reproduce the tuple of the continuing cell above. That is the conservative check of §3, made at every event that has a cell on both sides. Where the block is at the bottom of the status and there is no cell below, the new cells take their tuples from the cell above, going down.

**Owner entries along a line.** Each separating segment keeps its line's owner entries in order of where they start and of where they end, with a cursor in each order, and the delta of the entries that cover the current edge. When an edge starts at `p`, the entries that end at `p` leave the delta and those that start at `p` enter it. So a new edge costs the entries that start or end at its first point, and the delta of an edge is at hand when a cell is opened across it. An entry that starts or ends strictly between two consecutive event points of its line contradicts Lemma 1 and is an internal error.

**The first cells.** The sweep starts at the leftmost corner of the sheared box, where two boundary segments start, and separating segments too when a line passes through that corner. The corpus is classified once, at a point of the lowest cell that opens there: halfway to the next event in `x'`, and halfway between the two lowest segments at that `x'`. The other cells that open at the corner take their tuples from that one, going up.

**Cost.** With `n` lines and `k` vertices inside the box, the sweep handles `O(n + k)` events, and `k` is at most `n*(n-1)/2`. At an event it takes the point off the queue, finds the block of segments through the point by a binary search of the status, sorts the segments that leave the point by slope, and makes at most four other changes to the queue. The rest of its work is proportional to the number of segments through the point, to the owner entries that start or end there, and to the vertices of the cells that close there. When as many segments leave the point as arrive, which is the case at every crossing inside the box, the status and the active cells are replaced in place. Where a segment starts or ends, at most `2*(n + 4)` times in all, the status and the active cells are vectors that shift, which costs up to `n` moves. None of this includes a pass over the corpus.

**Memory.** The status holds at most `n + 1` active cells. The vertices held for the active cells are on the boundaries of the cells crossed by one line, and by the zone theorem the total size of those boundaries is linear in `n`. The event queue is linear in `n` as described above. So the sweep's own state is linear in the number of lines. Four things are outside that bound and are stated here so that nothing is implied about them: the class maps of step 4, which hold one polygon per regime of every record's atlas and are needed to classify the corpus at the first cell; the owner entries, whose number is the number of class-changing edges over the whole corpus; what the selection keeps, which is at most `MAX_LISTED_TUNE_CELLS_2D` listed cells, the best cell, the exact area of the plateau found so far, which since M7.4 is one number, and one cell for every `(FPR, Recall)` point that no point seen so far dominates; and from M7.3 a union-find array with one entry per cell.

**What is returned.** Totals, the best candidate, the frontier and the plateau area are always returned. In M7.2 they were chosen as the cells arrived: the best cell by the ordering of M5; the cells that share its objective value, whose areas are added, since M7.4, to a sum that cannot overflow (§8); and the largest cell at every `(FPR, Recall)` point that no other point dominates. Since M7.3 the best candidate and the frontier are chosen among regions as the sweep completes them (§7.1), and the plateau is summed over cells as before. The cells themselves are listed when there are at most `MAX_LISTED_TUNE_CELLS_2D`, which is 2048, the default budget of `v0.1.0`. So a run that `v0.1.0` accepted under its default budget lists every cell, in increasing order of witness as before. A report with more cells lists none and says so in `cells_listed`, and `cells_count` gives their number. In that case the index of a chosen cell was, in M7.2, its place in the order in which the sweep left the cells; since M7.3 it is the number the sweep gave the cell when it opened (§7.1). One thing changes for a small problem: every cell's vertex list now starts at its least vertex, by `x` and then `y`, so that two constructions of one cell give equal lists.

**The budget.** `--max-cells` remains a fail-closed budget on the number of cells. Its default for 2D tuning rises from 2048 to 1048576 (`DEFAULT_MAX_TUNE_CELLS_2D`), because a cell no longer costs a pass over the corpus, and beyond the listing limit a cell is kept only while the sweep line crosses it or the selection needs it. It was chosen against the largest corpus of `hack/bench.sh`, which makes 291761 cells. The default of `atlas2d` and of the other 2D commands stays at 2048.

**What the tests do.** `crates/graphula-core/tests/tune2d_paths.rs` runs three paths on every case: the sweep, the walk of M7.1 and the counting of M5. To what §5 lists it adds that the reports of the sweep and of the walk are equal in every field but the counters, that both count the same cells, shared edges, owner entries applied and records read, that `tune_2d` with more than 2048 cells lists none and chooses the same optimum, plateau and frontier as the sweep with every cell listed, and that the two counters of the sweep stay within their bounds. A third set of cases is generated arrangements of 6 to 128 lines, a share of them through one of three common points or through a corner of the box, vertical, horizontal, parallel to an earlier line or the same as one. Fourteen unit tests in `tune2d.rs` hand the sweep and the selection hand-built input. For the sweep: a consistent case, six that each break one guarantee and expect the error that names it, and two at the cell budget, one cell over it and exactly on it. For the selection: the listing limit met exactly and passed by one, two equal cells at one frontier point, a dominated point arriving in every order, a plateau whose area does not fit `i128`, and a plateau whose balanced sum in the order of M5 overflows. The last two changed with M7.4, before which the first of them failed closed.

**What they found (2026-12-01).** On the default run, `cargo test -p graphula-core --test tune2d_paths`:

| Corpus | Cases | Compared with the walk | Compared with M5 | Cells | Cells where the sweep and the walk differ |
|---|---|---|---|---|---|
| Fixture | 144 | 136 (8 are non-affine; the sweep and the counting of M5 refuse them and the walk is not run on them) | 136 | 3546 | 0 |
| Generated: the 200 cases of `differential_tune2d.rs` | 200 | 200 | 200 | 967 | 0 |
| Dense arrangements | 39 | 39 | 38 | 8739 | 0 |

Of the dense cases, 19 have a point where three or more lines meet, 30 have a line through a corner of the box, and 1 has more cells than a report lists. Over all the dense cases the sweep line crossed at most 76 cells at once and the queue held at most 195 points. The largest case draws 128 lines, for which the bounds are 129 and 396.

With `GRAPHULA_CHECK_CASES=20000` in the release profile, all 20000 generated cases were compared with the walk and with M5. The sweep and the walk agreed on every one of the 98193 cells, 98169 before M6.4, and no path overflowed where another did not.

**Arithmetic.** The sweep computes crossings of segments and tests points against segments, which the walk does not. The walk splits polygons, which the sweep does not. Either can leave `i128` where the other stays inside it, and both fail closed.

**What a second reader found (2026-12-01).** Before this slice was published, a second reader ran a stress of its own through the public interface, reported as about 94000 cases and 2.1 million cells: boxes away from the origin and with fractional bounds, lines through corners and common points, forced shears, and coefficients with large numerators and denominators. It found no wrong tuple or polygon from the sweep. It found that the selection, as first written, summed the areas of every plateau it passed, including those a better cell replaced, and so refused with an overflow some input that the walk answers. The selection was changed to keep the witness and area of the cells of the plateau and to sum them once, in the order of M5. M7.4 has since replaced that list by a sum that cannot overflow. On 4000 cases of that stress with large coefficients, the sweep alone overflowed in 223 before the change and in none after it, and the walk alone in 103. Those three counts come from the second reader's harness, which is not in this repository. In the repository the case is pinned by the unit test `a_plateau_whose_area_does_not_fit_i128_is_reported_exactly`.

`sh hack/bench.sh` runs `tune2d` through the CLI on generated corpora, asserts the same two bounds and that every record is read once and no point evaluated, and for two of the corpora requires the C ABI to give the counters the CLI gives:

| Records | Lines | Cells | Listed | Shared edges | Owner entries applied | Most cells crossed at once | Most points queued |
|---|---|---|---|---|---|---|---|
| 50 | 49 | 381 | yes | 711 | 711 | 50 | 101 |
| 200 | 102 | 1356 | yes | 2601 | 2601 | 100 | 196 |
| 800 | 404 | 20395 | no | 40005 | 40464 | 384 | 645 |
| 3200 | 1606 | 291761 | no | 566582 | 577813 | 1516 | 1584 |

Under its default budget `v0.1.0` refused the last two for their cell count. Evaluating every record in every cell, as it did, would have taken 16316000 and 933635200 point evaluations.

The slice exits when the sweep and the M7.1 path return equal reports wherever both run, and two counters stay within their bounds on every run: `peak_active_cells` at most the number of lines plus one, and `peak_queued_events` at most three times the number of lines plus twelve.

## 7. M7.3: regions and labeled boundaries

Extending every class-changing edge to a full line cuts cells that no record distinguishes (finding R6). The dual graph records exactly which cuts are real.

- An edge `e` is **real** when at least one owner entry covers it, and **phantom** otherwise. An edge across which two records change class in opposite directions is real even though the tuple is unchanged, because the classes differ.
- A **region** is a connected component of `G` after the real edges are removed. It is computed with a union-find structure over cell identifiers while the edges stream out of the sweep.

By Lemma 2 every record has one class throughout a region, and any two regions that share an edge differ in the class of at least one record. Regions are therefore the maximal edge-connected sets of constant classification: merging two regions that share an edge would mix classes.

The report gains `regions`: for each, its tuple, its exact area, the number of convex pieces, and for each neighboring region the identifiers of the records that change class at the shared boundary together with the direction of the change. Selection moves from cells to regions: the best region replaces the best cell, and each frontier point keeps its largest region. `optimal_area_fraction` keeps its value, since it already sums every optimal cell.

Because selection changes, M7.3 cannot exit on equality with the M5 report. It exits on properties checked by brute force: region areas sum exactly to the area of the box, each region's tuple equals the tuple built from regime classes at a point inside it, and no two regions that share an edge have the same class for every record.

### 7.1 As built (2026-12-02)

**The sweep hands over edges.** The sweep numbers its cells from zero in the order in which they open, and hands three things to its caller: a cell opening, an edge between two open cells with the records whose class differs across it, and a cell closing. Every edge of the arrangement inside the box starts at an event on a separating segment, where the cell below the segment and the cell above it are both open, so each edge is handed over once. The owner entries that cover an edge were already followed along each line to carry the counts (§6); they are also kept as a set, which gives the records of the edge. At an event the cells that close are handed over before the new ones open, so the caller never holds more open cells than the sweep line crosses.

**The tracker.** `regions2d.rs` keeps a union-find forest over the numbers of the cells and, for every set that an edge has joined and that still has an open cell, its count of open cells, its tuple, the exact sum of the areas of its closed cells and its largest closed cell. A cell that no edge has joined to another has no such record: when it closes it is a region by itself and is handed over at once (M7.5). A phantom edge joins two sets, adding the sums with `WideSum::absorb` (§8). A closing cell is added to its set, and when the count of open cells of a set reaches zero the set is a finished region and is handed to the selection. That is sound because a cell opens beside open cells only: no later cell can share an edge with a region that has none open. The tracker therefore holds the sums and the largest cell of the regions the sweep line is crossing only. Behind the line it keeps one 32-bit number per cell, the cell's parent in the forest with one bit that says the cell is closed, and, while the cells are still few enough to list, an entry of a map for every finished region; it lets go of those entries, as the selection lets go of the real edges, once there are too many cells to list.

**Selection.** A region is preferred by its objective value, then by its area, then by fewer false positives, more true positives and the lesser witness of its largest cell. `best_region` is the first in that order among the feasible regions, and `best` is its largest cell, which need not be the largest cell with the best objective value. A frontier point keeps the largest cell of its largest region. `optimal_area_fraction` and `optimal_cells_count` are unchanged, and `optimal_regions_count` is new. Where no edge is phantom every cell is a region and the choice is what M7.2 made.

**What is listed.** The regions are listed when the cells are, with at most `MAX_LISTED_TUNE_CELLS_2D` of them: each with its exact area, the number of its cells, its largest cell, the indices of its cells and its boundaries. A boundary names a neighboring region and every record whose class differs between the two, with the class on each side; it is the same on every edge the two regions share, because a record has one class throughout a region. With more cells than a report lists, the real edges are not kept, and the regions are counted and chosen among without being listed: `best_region` then gives its area, the number of its cells and its largest cell, and no boundaries.

**Checks at run time.** Each is an internal error: a record changing class across an edge between two cells already in one region; two cells of one region with different counts; two edges between the same two regions that name different records; a region whose listed cells do not number its pieces; a sweep that ends with a cell or a region still open. The first is checked as each edge arrives and again, completely, when the regions are listed.

**Three ways of finding regions.** The two retained paths find them independently, so that the reports can be compared whole: the walk of M7.1 from the owner entries on its explicit dual graph, and the counting of M5 from the class its own point evaluation gives every record at the witness of every cell, joining two cells that share an edge when no class differs. Where a witness of M5 lies on a locus of R13, its counts and its regions follow that point and can both differ from those of `tune_2d`; the comparison is of whole reports only where no point evaluation is off its regime class. `tests/tune2d_paths.rs` also recomputes the classes from each record's own atlas and finds the shared edges from the vertices of the cells, and checks the regions of the sweep against those.

**Cost.** On the largest corpus of `hack/bench.sh`, 3,200 records and 291,761 cells with no phantom edge, three runs of the release build on one laptop took 3.58 to 3.78 seconds and 35.4 to 37.2 MB at peak, where the build before M7.3 took 3.02 to 3.24 seconds and 27.8 to 28.1 MB. As M7.3 left it, finding the regions cost about a fifth more time and a third more memory there, on an input where every cell turns out to be a region.

M7.5 took most of that back without changing a report. A profile showed where it went. The selection scored the largest cell of every region a second time when the region was handed over, its area and every metric computed again in exact arithmetic, and on this input every cell is the largest cell of a region. A handed-over region now carries the cell as it was scored when the sweep line left it. The tracker also put a record into an ordered map for every cell that opened and took it out at a join or when the cell's region was handed over; it now keeps a record only for a set that an edge has joined. And it kept a number as wide as a pointer and a flag for every cell behind the line, nine bytes on a 64-bit machine, now four. Over nine runs each on the same laptop the medians are 2.99 seconds and 27.8 MB before M7.3, 3.52 seconds and 35.5 MB at M7.3, and 3.08 seconds and 31.7 MB now: three percent more time than before regions, where it was eighteen. Scoring once brought the time to 3.20 seconds, the missing record to 3.04, and the narrower entry took the memory from 34.0 MB to 31.7. The reports of the two builds are equal byte for byte on this corpus and on the 25,000-record corpus below. What remains is the four bytes per cell, the list of records the sweep makes for every edge, and the selection among regions. A listed report also grows with the records named on its boundaries: every boundary names every record that changes class across it, from both sides, and nothing caps that list. The 50-record corpus of the benchmark repeated 500 times, 25,000 records on 381 cells, gave a JSON report of 87.77 MB and, over three runs, 838.3 to 852.6 MB at peak, where the build before M7.3 gave 0.30 MB and 164.7 to 165.3 MB.

**Counters.** `regions`, the regions of the arrangement; `phantom_edges`, the edges of `G` on which no record changes class; `peak_open_regions`, the most sets of joined cells the tracker held open at once, which counts a cell that has just opened as a set of its own until an edge joins it to another and never exceeds `peak_active_cells`. `wide_sums` now also counts the areas of regions that left `i128`.

## 8. M7.4: sums that cannot overflow

✅ Implemented 2026-12-01 in `crates/graphula-ir/src/wide.rs`, ahead of M7.3.

A region's area is a sum over its pieces, and the pieces' areas have unrelated denominators. The total can be small while a partial sum is not: assumption A1 in `docs/DESIGN.md` §3 records a sum over 30 cells that overflowed `i128` on the way to a total that fits. M5 mitigates this by summing in a balanced order.

**Why before M7.3.** The area of a plateau is the same kind of sum. In M7.2 a second reader's stress showed it leaving `i128` on input the walk answers, and summing in the order of M5 only moved the overflow to where M5 has it. Regions add one such sum for every region, and selection among regions compares them. Built on `i128` sums, M7.3 would have made `tune2d` fail on input it answers today.

**What was built.** `graphula-ir` gains two public types and no dependency:

- `WideSum` is a running sum of `Rational`s. It adds with `Rational`'s checked addition while that succeeds. From the first addition that fails, it keeps the sum as a numerator and a denominator of any size and brings each new term to the least common denominator of the two. The total does not depend on the order of the terms. An addition can fail in `i128` although its result would fit, because of the products on the way; the sum then goes on in wide integers and its total is the same.
- `WideRational` is an exact rational in lowest terms that need not fit `i128`: the total of a `WideSum`. It converts back to a `Rational` when it fits, compares with another, divides by a `Rational`, and prints exactly. A value that fits prints as `Rational` prints it. One that does not prints as `numerator/denominator` in full, which is the encoding `graphula/v1` already uses for every number.

Underneath is a private unsigned integer on 64-bit limbs with addition, subtraction, multiplication, long division one bit at a time, the greatest common divisor by shifts and subtractions, and decimal printing. Reduction to lowest terms happens once, when a total is read. In wide form each addition costs time in proportion to the size of the common denominator, so a plateau of very many cells with unrelated denominators is slower to sum than to sweep.

**How the arithmetic is checked.** `hack/wide-vectors.py` computes 68 sums with Python's exact integers and writes them, with their totals, to `crates/graphula-ir/tests/data/wide-vectors.txt`. Nothing in the script shares code with `wide.rs`. `crates/graphula-ir/tests/wide_vectors.rs` requires `WideSum` to reproduce every total in both orders of the terms, with whether it fits `i128`, its value to six decimal places and its order against the line before. 30 of the totals do not fit `i128`. The script draws with `random.random()` alone, whose sequence Python keeps fixed across versions, so the file can be made again and compared. `hack/acceptance/m7.sh` does that, since M7.3. Nine unit tests in `wide.rs` cover the big integers across whole limbs, the two ends of `i128`, signs and zero.

**Where it is used.** The selection of the sweep adds the area of each cell of the plateau to a `WideSum` as the cell arrives, and `TuneReport2D.optimal_area_fraction` is a `WideRational`. That was the one sum over cells a report took until M7.3, which sums the area of every region the same way and compares regions by those sums. The walk and the counting of M5, kept for the comparison test, still sum the plateau in `i128` in the order of M5 and fail closed there; they sum the areas of their regions in a `WideSum`.

Coordinates and per-cell arithmetic stay in `i128` and keep failing closed with `RationalError::Overflow`.

**What the tests found (2026-12-01).** The fourth test of `tests/tune2d_paths.rs` generates arrangements of 14 and of 22 lines with prime coefficients through points with prime denominators, with zero costs, so that every cell is optimal and the plateau is the whole box. `tune_2d` must report a share of exactly one. The test then takes the balanced sum of the cell areas in `i128` itself: where it overflows, the walk and the counting of M5 must fail with an overflow, and where it does not they must report the same plateau. It also checks the total without any big integer, by summing the areas modulo each of the five largest primes below 2^61. On the default run of 40 cases, the sum of M5 leaves `i128` in 25 and `tune_2d` returns the whole box in each; in 15 every path sums the plateau; and the residues agree in all 40. The sum of `tune_2d` itself went on in wide integers in 22 cases, which the test reads from the counter `wide_sums` and requires to be at least 10. They are 20 of the 25 cases where M5 overflows, and 2 where M5 does not, in which the wide total is compared with the `i128` total of the walk. In the other 5 cases where M5 overflows, the order in which the sweep hands over its cells happened to stay inside `i128`.

On the 800-record corpus of `hack/bench.sh` with zero costs, every one of the 20395 cells is optimal: `tune2d` reports a share of one, where the code before M7.4 stops with an overflow. With 3200 records and 291761 cells it reports the same.

## 9. Counters and exit

The report gains a `counters` object:

- `record_classifications`: records whose class was read from their own atlas. `tune_2d` reads each labeled record once.
- `point_evaluations`: calls of the point evaluator. `tune_2d` makes none.
- `cells`: cells of the arrangement.
- `dual_edges`: edges of `G`.
- `owner_updates`: times an owner entry moved a record from one bucket to another, each edge of `G` taken once.
- `peak_active_cells`: the most cells the sweep line crossed at once. Zero when the cells were not built by sweep.
- `peak_queued_events`: the most points the sweep had queued at once. Zero when the cells were not built by sweep.
- `wide_sums`, from M7.4: sums over cells that failed in `i128` and went on in integers of any size. `tune_2d` sums the area of the plateau and, since M7.3, the area of every region.
- `regions`, `phantom_edges` and `peak_open_regions`, from M7.3: §7.1 defines them.

Acceptance asserts on these counts, on equality between paths, and for M7.3 on properties checked by brute force. All of them hold on any machine:

| Check | Slice | Status |
|---|---|---|
| Every difference between the counts of the new report and of the retained M5 report that the test can decide is explained by an M5 witness on a locus of R13; on every other case the reports are equal apart from the counters | M7.1 | ✅ `cargo test -p graphula-core --test tune2d_paths` |
| `record_classifications` equals `evaluated_records`, and `point_evaluations` is zero | M7.1 | ✅ same test |
| The conservative check passes on every edge not used by the traversal | M7.1 | ✅ same test: a failed check is an internal error, which the test does not accept. A unit test in `tune2d.rs` makes the check fail |
| Sweep and M7.1 path return equal reports wherever both run, apart from the counters | M7.2 | ✅ `cargo test -p graphula-core --test tune2d_paths` |
| `peak_active_cells` is at most the number of lines plus one, and `peak_queued_events` at most three times the number of lines plus twelve | M7.2 | ✅ same test, and `sh hack/bench.sh` on its generated corpora |
| Region areas sum exactly to the area of the box; each region's tuple equals the tuple built from regime classes at a point inside it; no two regions that share an edge have the same class for every record | M7.3 | ✅ `cargo test -p graphula-core --test tune2d_paths` against classes it recomputes, and `hack/acceptance/m7.sh` from the CLI's JSON with exact fractions |
| `peak_open_regions` is at most `peak_active_cells`, and the regions counted are the regions reported | M7.3 | ✅ same test, and `sh hack/bench.sh` on its generated corpora |
| A stress case in which a partial sum of cell areas overflows `i128` under the M5 summation returns the exact total | M7.4 | ✅ `cargo test -p graphula-core --test tune2d_paths`, in 25 generated cases, of which `tune_2d` itself needed wide integers in 20 |

`hack/bench.sh` generates its corpora with a fixed seed. Since M7.2 it runs 2D tuning on corpora of 50, 200, 800 and 3200 records and prints the counters for each. It prints wall-clock time for information and asserts nothing about it. `hack/acceptance/m7.sh` runs it, the comparison test, a check of the regions of the labeled fixture read from the CLI, the parity of the C interface and the HTML export, and the regeneration of the reference sums of M7.4.

## 10. Not in M7

- Arrangements in three or more parameters. Cell count grows as the number of surfaces to the power of the dimension. M9 offers exact lines and 2D slices through higher-dimensional parameter spaces instead.
- Edges and vertices as tuning candidates (§4).
- Choosing among optimal regions by margin. M7.3 still prefers the largest area; M8.1 replaces that.
- Regions for `atlas2d`. The cells of a two-parameter atlas are still reported one by one; the regions of M7.3 are those of 2D tuning.
- Listing the regions of an arrangement with more cells than a report lists. They are counted and chosen among.
- Parallel execution.
