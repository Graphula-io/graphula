# M7 Design: 2D Tuning over the Arrangement's Dual Graph

> Status: proposed 2026-12-01. M7.1 (§5) implemented 2026-12-01 in `crates/graphula-core/src/tune2d.rs` and checked by `cargo test -p graphula-core --test tune2d_paths`. M7.2 to M7.4 are not implemented. Governs milestone M7 (`M7.1`–`M7.4`) in [docs/PHASES.md](../PHASES.md). Answers findings R5, R6 and R8 in [docs/DESIGN.md](../DESIGN.md) §3, and the tuning half of R13. Relative to [m5-joint-2d-tuning-and-benchmarks.md](m5-joint-2d-tuning-and-benchmarks.md) §2.2 it extends step 1, keeps step 2, replaces steps 3 and 4, and in M7.3 changes the selection of step 5 from cells to regions.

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

✅ Implemented 2026-12-01 as `tune_2d`. The thinnest change that exercises the lemmas in code. The cell construction of M5 stays.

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

With `GRAPHULA_CHECK_CASES=20000` in the release profile: 98169 cells, 47 of them differing, 287 point evaluations off their regime class, every one on a locus and none undecided.

**The checks themselves.** `discretize_2d` and the cell construction do not produce input that makes an internal error fire, so the comparison test cannot show that the checks work. Eleven unit tests in `tune2d.rs` hand `count_by_walk`, `class_at` and `dual_graph` hand-built input. One is a consistent case. Each of the other ten breaks one guarantee and expects the error that names it.

**What the walk takes as given.** Each record's atlas is a partition of the box by its regimes, and every edge of positive length between two regimes of different class is reported as an adjacency. Property P8 of M6 checks on generated graphs that the regimes' areas sum to the box. No property checks directly that every class-changing edge is reported. The comparison test recomputes each record's class at every cell's witness from the regime polygons alone, so it shows a missing edge as a wrong count when that edge separates the witnesses of two cells. It does not show one that separates no two witnesses, as when the missing edge is a record's only boundary and no other line cuts the box.

**Arithmetic.** The walk computes the canonical line of every shared cell edge and tests the first witness against regime polygons, which M5 did not. M5 evaluated every record at every witness, which the walk does not. Either can leave `i128` where the other stays inside it, and both fail closed. In the 20000 generated cases neither path overflowed alone.

**Where the counters are.** In M7.1 the counters of §9 are on the library's report, `TuneReport2D.counters`. The CLI and the bindings print them from M7.2, where `hack/bench.sh` reads them.

**What M7.1 leaves as it was.** Every cell is still split by every line and held in memory, and `--max-cells` keeps its meaning and its default.

## 6. M7.2, the steel thread: build the arrangement by sweep

M7.1 still tests every cell against every line and holds every cell in memory. M7.2 replaces the construction with a plane sweep that holds only the cells the sweep line currently crosses.

**Coordinates.** A vertical line has no height order on a vertical sweep line. The sweep therefore runs in sheared coordinates `x' = x + s*y`, with `s` the smallest positive integer that makes no line of `L` vertical. A positive `s` already makes no side of `B` vertical. A shear preserves areas, incidence and which side of a line a point is on. Results are sheared back before they are reported.

**Segments.** Each line of `L` is clipped to `B`. The four sides of `B` are added as boundary segments with no owner entries. After the shear every segment has a left end and a right end.

**Status.** The segments that cross the sweep line, ordered bottom to top. The lowest and highest are always boundary segments. Each consecutive pair bounds one *active cell*, which carries its tuple, its identifier, and the vertices found so far on its lower and upper sides.

**Events.** The points where a segment starts, ends or crosses another, taken in order of `x'` and then `y`. The queue holds the ends of the segments and, for crossings, only those of segments that are currently neighbors in the status, so it never holds more than a fixed multiple of the number of segments. All segments through one point are handled together: those that end there leave the status, those that pass through reverse their order, those that start there are inserted by slope. This is the standard treatment for several lines through one point and needs no perturbation, because every comparison is exact.

**At an event point `p`.**
- The cells between segments that end or cross at `p` close. Each closed cell's area is computed from its two vertex chains, and the cell is emitted.
- The cell below the block of segments through `p` and the cell above it continue. Each gains `p` as a vertex.
- A new cell opens between each consecutive pair of segments leaving `p` to the right. Its tuple comes from the cell below it by applying the delta of the segment between them, evaluated just right of `p`. Carrying this one step further, across the top segment, must reproduce the tuple of the continuing cell above. That is the conservative check of §3, made at every event.

**The first cells.** The sweep starts at the leftmost corner of the sheared box, where two boundary segments start. If no separating segment starts at that corner they bound one cell, and the corpus is classified once at a point inside it. If separating segments also start there, the corner is handled as any other event point, and the classification is made in the lowest cell it opens.

**Cost.** With `n` lines and `k` vertices inside the box, the sweep handles `O(n + k)` events with a logarithmic factor for the event queue, and `k` is at most `n*(n-1)/2`. The work at an event is proportional to the number of segments through it and to the owner entries on the edges that start there. It no longer includes a pass over the corpus.

**Memory.** The status holds at most `n + 1` active cells. The vertices held for the active cells are on the boundaries of the cells crossed by one line, and by the zone theorem the total size of those boundaries is linear in `n`. The event queue is linear in `n` as described above. So the sweep's own state is linear in the number of lines. Three things are outside that bound and are stated here so that nothing is implied about them: the class maps of step 4, which hold one polygon per regime of every record's atlas and are needed to classify the corpus at the first cell; the owner entries, whose number is the number of class-changing edges over the whole corpus; and from M7.3 a union-find array with one entry per cell.

**What is returned.** Totals, the best candidate, the frontier and the plateau area are always returned. Cells with their polygons are listed only while their number stays within a listing limit, so the report and the HTML heatmap for a small problem do not change. `--max-cells` remains a fail-closed budget on the number of cells visited. Its default rises, because a cell no longer costs a pass over the corpus. The new default and the listing limit are fixed in M7.2 from the counted benchmark and recorded here.

The slice exits when the sweep and the M7.1 path return equal reports wherever both run, and two counters stay within their bounds on every run: `peak_active_cells` at most the number of lines plus one, and `peak_queued_events` at most a fixed multiple of the number of lines that M7.2 records here.

## 7. M7.3: regions and labeled boundaries

Extending every class-changing edge to a full line cuts cells that no record distinguishes (finding R6). The dual graph records exactly which cuts are real.

- An edge `e` is **real** when at least one owner entry covers it, and **phantom** otherwise. An edge across which two records change class in opposite directions is real even though the tuple is unchanged, because the classes differ.
- A **region** is a connected component of `G` after the real edges are removed. It is computed with a union-find structure over cell identifiers while the edges stream out of the sweep.

By Lemma 2 every record has one class throughout a region, and any two regions that share an edge differ in the class of at least one record. Regions are therefore the maximal edge-connected sets of constant classification: merging two regions that share an edge would mix classes.

The report gains `regions`: for each, its tuple, its exact area, the number of convex pieces, and for each neighboring region the identifiers of the records that change class at the shared boundary together with the direction of the change. Selection moves from cells to regions: the best region replaces the best cell, and each frontier point keeps its largest region. `optimal_area_fraction` keeps its value, since it already sums every optimal cell.

Because selection changes, M7.3 cannot exit on equality with the M5 report. It exits on properties checked by brute force: region areas sum exactly to the area of the box, each region's tuple equals the tuple built from regime classes at a point inside it, and no two regions that share an edge have the same class for every record.

## 8. M7.4: sums that cannot overflow

A region's area is a sum over its pieces, and the pieces' areas have unrelated denominators. The total can be small while a partial sum is not: assumption A1 in `docs/DESIGN.md` §3 records a sum over 30 cells that overflowed `i128` on the way to a total that fits. M5 mitigates this by summing in a balanced order.

M7.4 adds a wide accumulator to `graphula-ir`: an exact fraction whose numerator and denominator are unsigned integers of several machine words, with addition, comparison and reduction. It is used for sums over cells and for comparing those sums. A result that fits is returned as a `Rational`. A result that does not is reported as an exact rational string, the encoding `graphula/v1` already uses for every number. Coordinates and per-cell arithmetic stay in `i128` and keep failing closed with `RationalError::Overflow`.

## 9. Counters and exit

The report gains a `counters` object:

- `record_classifications`: records whose class was read from their own atlas. `tune_2d` reads each labeled record once.
- `point_evaluations`: calls of the point evaluator. `tune_2d` makes none.
- `cells`: cells of the arrangement.
- `dual_edges`: edges of `G`.
- `owner_updates`: times an owner entry moved a record from one bucket to another, each edge of `G` taken once.
- From M7.2, `peak_active_cells` and `peak_queued_events`.

Acceptance asserts on these counts, on equality between paths, and for M7.3 on properties checked by brute force. All of them hold on any machine:

| Check | Slice | Status |
|---|---|---|
| Every difference between the counts of the new report and of the retained M5 report that the test can decide is explained by an M5 witness on a locus of R13; on every other case the reports are equal apart from the counters | M7.1 | ✅ `cargo test -p graphula-core --test tune2d_paths` |
| `record_classifications` equals `evaluated_records`, and `point_evaluations` is zero | M7.1 | ✅ same test |
| The conservative check passes on every edge not used by the traversal | M7.1 | ✅ same test: a failed check is an internal error, which the test does not accept. A unit test in `tune2d.rs` makes the check fail |
| Sweep and M7.1 path return equal reports wherever both run | M7.2 | ⬜ |
| `peak_active_cells` is at most the number of lines plus one, and `peak_queued_events` stays within its recorded bound | M7.2 | ⬜ |
| Region areas sum exactly to the area of the box; each region's tuple equals the tuple built from regime classes at a point inside it | M7.3 | ⬜ |
| A stress case in which a partial sum of cell areas overflows `i128` under the M5 summation returns the exact total | M7.4 | ⬜ |

`hack/bench.sh` already generates its corpora with a fixed seed. M7.2 extends that generator to corpora of increasing size and prints the counters for each. It prints wall-clock time for information and asserts nothing about it.

## 10. Not in M7

- Arrangements in three or more parameters. Cell count grows as the number of surfaces to the power of the dimension. M9 offers exact lines and 2D slices through higher-dimensional parameter spaces instead.
- Edges and vertices as tuning candidates (§4).
- Choosing among optimal regions by margin. M7.3 still prefers the largest area; M8.1 replaces that.
- Parallel execution.
