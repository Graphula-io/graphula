# M12 Design: Throughput of Batches and Reports of Bounded Size

> Status: originally proposed 2026-12-02; **§3.1, §3.2, §3.3, §3.5, §3.6, and §3.7 are implemented on `main` (and measured in §7 via `hack/bench_m12.py` / `hack/bench.sh`)**. Only §3.4 (fixed-order condition short-circuiting, which changes `and`/`or` citation & refusal rules) remains an open proposal. Sections §1–§6 preserve the original design measurements and problem statements.

## 1. What was measured

All figures are from release builds on one laptop (arm64 macOS, 12 performance cores), taken on 2026-12-02. A megabyte is 1,048,576 bytes.

| What | Measured |
|---|---|
| One command on a fixture, 26 commands of the acceptance gates | medians of 1.90 to 4.10 ms, most of it the start of the process |
| `graphula batch --json`, 10,000 records, three outputs | 181.1 ms, about 55,000 records a second |
| The same on 1,000,000 records, one process | 17.57 s |
| Peak memory of that run | 9,982 MB for 285.6 MB of input, about 10 KB for every record |
| The same records as eight files of 125,000, eight processes at a time | 2.49 s |
| Where the time of a batch goes, from a profile of 100,000 records | 48.5% of the samples are in the allocator or in copying and comparing bytes |
| What order independence costs a batch (M6.5) | 4.7% over `v0.1.0` through the CLI, 4.0% through the Python binding |
| A listed `tune2d` report of 25,000 records on 381 cells | 92,030,465 bytes (87.8 MB), and 721 MB of heap at peak, where it was 0.3 MB and 141 MB before regions |
| The same report with at most 16 records named on a border, in a scratch build | 3,763,385 bytes (3.6 MB) and 158 MB |
| `tune2d` on 291,761 cells that are each a region (M7.5) | 3.08 s and 31.7 MB, against 2.99 s and 27.8 MB without regions |
| One record against a generated graph of `n` threshold rules and their count, every rule read by the output | 0.19 ms for 100 rules, 5.13 ms for 1,000, 378.8 ms for 10,000, and 40.9 s for 100,000 |
| One record against a graph of `n` match rules in one set-valued output, each rule a guard and two thresholds | 0.006 ms for 10 rules, 0.037 ms for 100, 0.379 ms for 1,000, 4.70 ms for 10,000: about 0.4 microseconds for a rule |
| The output of that batch for 1,000 rules | 20.1 KB for every record, which matched 17 rules in 1,000 on average: every record lists every rule as on or off |
| The threshold-rule graph in a scratch build that finds a node through an index | 1.63 ms for 1,000 rules, 22.5 ms for 10,000, 259 ms for 100,000, with equal output where both were run |

Three things follow. A decision on a small graph is fast: about 18 microseconds for a record, and a few milliseconds for a command with its start. A decision on a large graph is not: ten times the rules cost about 74 times the time between 1,000 and 10,000 rules, because a node is found by a search through all nodes every time it is read. What is slow or large is what surrounds the decision: a batch that reads its whole input, holds every result and builds one document from them, a report that lists without a bound, and memory that is allocated and freed for strings that never change.

## 2. What needs no work

- The single commands (`eval`, `explain`, `atlas`, `atlas2d`, `cliffs`, `optimize`, `flip`, `transition`, `diff`, `validate`). None takes more than 6.6% longer than in `v0.1.0`, on a few milliseconds.
- `calibrate` and `tune` on the benchmark, within about one percent of `v0.1.0`.
- `tune2d` on the labeled fixture, 4.95 ms where `v0.1.0` took 7.14 ms.

## 3. Proposals

### 3.1 A batch that streams

**The problem.** `batch` reads the whole input, evaluates every record into a list, builds one JSON document from the list and prints it. Memory grows with the input, about 10 KB a record, so 1,000,000 records need 10 GB and an input much larger does not run. Nothing in the answer for one record depends on another record.

**The proposal.** A second output form for `batch`, chosen by a flag, that writes one JSON object for each record as soon as it is decided, on a line of its own, and the counts over all records as a last line. The input is read a line at a time. The present form, one document, stays as it is and stays the default.

**For a user.** A batch of any length in memory that does not grow with it. The fields of a record are the ones the document has now. What differs is the envelope: lines instead of one array, and the counts at the end instead of at the top.

**Expected, not measured.** Constant memory. Some time back as well: the document is built, written and freed as a tree today, and that work is part of the half of the time spent in the allocator.

**Checked by.** A test with a counting allocator in which the peak of live bytes for 100,000 records is no more than for 1,000, within a stated margin. The lines of the streamed form, parsed and put in one array, equal the `items` of the document form on every fixture and on generated corpora, and the last line equals its counts.

**Open.** The name of the flag, and whether the comparison of two graphs (`--compare`) streams in the first slice or later.

### 3.2 A batch on several cores

**The problem.** A batch uses one core. Run as eight processes over eight files, 1,000,000 records took 2.49 s where one process took 17.57 s, but the user had to split the file and join the outputs.

**The proposal.** `batch --jobs N` on the streamed form of §3.1: the lines are handed out in blocks to `N` threads of the standard library and written in the order of the input. No crate is added.

**For a user.** The same output as one core gives, byte for byte, sooner.

**Expected, not measured.** Near the 7 times of the eight processes for `N = 8`, less the cost of keeping the order.

**Checked by.** The output for `--jobs 1`, `2` and `8` is equal byte for byte on fixtures and on generated corpora, including records that are refused. A count of records decided on each thread shows that more than one thread worked.

**Open.** Whether `N` defaults to one or to the number of cores. One keeps a run reproducible in time as well as in output; the output is the same either way.

### 3.3 Less allocation for every record

**The problem.** Nearly half of the samples of a batch are in the allocator or in copying and comparing bytes. Three sources are visible in the code. The active branches and citations of a value are sets of owned strings, and a value is copied whenever a node is read, so the same few strings are allocated again for every record. The label of a branch is formatted when the branch is taken, though it never changes. And the graph is looked up by name for every record.

**The proposal.** An evaluation plan made once for a graph and used for every record: the nodes in an order in which each is evaluated after what it reads, the label of every branch made once, and branches and citations held as references into the plan instead of owned strings. The values a caller receives do not change.

**For a user.** Nothing but time. No output changes.

**Measured in a scratch build, for the lookup alone.** Finding a node through an index instead of a search took one record on 10,000 rules from 378.8 ms to 22.5 ms and one evaluation on 100,000 rules from 40.9 s to 1.06 s, with equal output. The index was built again for every record there, and the time still grows faster than the rules, 12 to 14 times for 10 times the rules, which is the sets of branches merged on the way up and a table of every parameter built for every record. A plan made once would remove both.

**Expected, not measured.** A large part of the half spent in the allocator. This is the proposal with the widest reach into the code, since the type of a value is used by every evaluator.

**Checked by.** Equal output, byte for byte, on fixtures and on 1,000,000 generated records, and the harness of M6 unchanged and passing. A test with a counting allocator that bounds the allocations for a record of a fixed graph, so that the cost cannot return unseen.

**Open.** Whether the public type of a value may change before `v0.2.0`, or the plan is kept inside the evaluators.

### 3.4 A condition that stops at the first operand that settles it

**The problem.** Since M6.4 every operand of an `and` or an `or` is evaluated unless one prunes, because the operand that is cited is the one that cites least, and that is known only when all have been evaluated. That is the 4.7% and 4.0% that M6.5 could not take back. It also means that a condition can be refused for an operand its outcome does not depend on, and that a sweep of two parameters can be cut into more cells on the way to its answer. A condition whose operands are all plain `true` or `false` pays this although its outcome is the one a rule that stopped early would give.

**The proposal.** Keep the outcome of the rule as it is, and change what is cited so that stopping early is allowed. The operands of a condition are taken in a fixed order that depends on what they are and never on where they were written: first those that cannot cite anything, then by how much they read, then by their text. Evaluation stops at the first operand that settles the condition, and that operand is the one cited. Where none settles, every operand has been evaluated and all are cited, as now.

**For a user.** The outcome of a condition is unchanged wherever it is answered today. A condition that an operand settles cites the first settling operand of the fixed order, where it now cites the one that cites least; the two differ only when several operands settle. A refusal in an operand that comes after the settling one no longer refuses the condition, so some inputs that are refused today are answered. A guard that cites nothing still prunes in any order, since it comes first.

**Expected, not measured.** At most the 4.7% and 4.0% on the batch of the benchmark, since `v0.1.0` stopped early. Fewer cells in some sweeps of two parameters.

**Checked by.** The properties O1 to O5 of M6 with the reference interpreter rewritten to the new statement, the three evaluators agreeing on generated graphs, and a count of operands evaluated that is below the count of operands written wherever one settles.

**Open.** This changes the specification a second time before `v0.2.0`, in the part that took three attempts to get right. The alternative is to keep the rule and its cost. A narrower alternative is a mode that reports no branches and no citations, in which stopping early needs no fixed order.

### 3.5 Borders of a bounded size

**The problem.** A listed `tune2d` report names, on every border of every region and from both sides, every record that changes class there. With many records on few lines that is most of the report: 711,000 entries for 25,000 records on 381 cells, 87.8 MB where the report was 0.3 MB.

**The proposal.** Every border carries the number of records that change class across it and at most `K` of them, the first by the order of the corpus. An option gives all of them. The text report already prints four and the number left out.

**For a user.** A listed report whose size is bounded by the number of borders times `K`. The count on a border is exact. The full list is one option away.

**Measured in a scratch build.** `K = 16` gave 3.6 MB and 158 MB of heap for the report above; `K = 4`, 1.5 MB; `K = 64`, 11.9 MB.

**Checked by.** `hack/acceptance/m7.sh` compares the count on every border with the records whose class differs, as it compares the list now, and requires the listed ones to be the first `K`. With the option, the report equals today's.

**Open.** `K`. Whether the selection may also stop holding the full lists in memory, which the scratch build did not do.

### 3.6 Regions that keep nothing behind the sweep line

**The problem.** After M7.5 the tracker of regions still keeps four bytes for every cell the sweep has left, and the sweep still makes, for every edge, the list of records that change on it, though a report that lists nothing only needs to know whether the list is empty. That is the 3% and the 3.9 MB that remain on 291,761 cells.

**The proposal.** The tracker keeps state for open cells only: a cell is given a slot when it opens and gives it back when it closes, and a set of joined cells keeps its members that are still open. The sweep hands over a list of records only while the cells are few enough to be listed, and a yes or no otherwise.

**For a user.** Nothing but time and memory. No report changes.

**Expected, not measured.** The memory of the sweep without regions, and part of the 3%.

**Checked by.** The comparison of three ways of finding regions in `tests/tune2d_paths.rs`, unchanged. A unit test in which the tracker's state after any number of cells that opened and closed is no more than its state at the most cells open at once.

### 3.7 A result that lists only what fired

**The problem.** A graph can hold many rules of which a record matches few: `n` rules that each add a tag to one set-valued output when a guard and its thresholds hold. Evaluation is then linear in the rules, about 0.4 microseconds for a rule and a record. But the result of every record names every rule, as `label:on` or `label:off` among its active branches. For 1,000 rules that is 20.1 KB for a record that matched 17 of them on average, and 100,000,000 such records would be about 1.9 TB of output that says mostly what did not happen.

**The proposal.** A form of the result, chosen by a flag, in which the active branches of a record hold only the branches that contributed to an output: the tag rules that fired and the branches on the way to a value. A rule that did not fire leaves nothing. The full form stays the default, since it is what says why a rule did not fire.

**For a user.** Results sized by what matched and not by how many rules there are. The outputs themselves are unchanged. To learn why one record did not match one rule, the full form or `explain` on that record still answers.

**Expected, not measured.** Output near the size of the matches. Some time as well, since the label of a rule that does not fire is made, kept in a set and printed today.

**Checked by.** The sparse form equals the full form with the branches of rules that did not fire removed, on fixtures and on generated graphs. A count of branch labels made for a record that matches nothing is zero.

**Open.** The exact statement of which branches contribute, for `when` and `first_match` as well as for `tag_if`. Whether a record that matches nothing may be left out of the output altogether.

## 4. What is not proposed

- Arithmetic in floating point for any comparison. Every decision stays exact.
- An external crate, for threads or for anything else.
- A sample of the records or of the cells in place of all of them.
- Joins across records, windows over time, or any state carried from one record to the next. A batch decides each record by itself.

## 5. An order

By what was measured, the gains for a user are of two kinds. For many records on a small graph they are in §3.1 and §3.2: a batch that fits in memory at any length, then one that uses the cores. For a large graph of nodes that read one another they are in §3.3, and nothing else here helps: the index alone is worth 17 times at 10,000 rules, and it is the smallest part of that proposal. For many rules of which few match, the time is already linear and the size of the result is what stops a large run, which is §3.7. §3.5 is small to build and removes the one report that grew by a factor of 300. §3.4 gives the least and touches the rule that was hardest to get right. §3.6 is the smallest gain.

Proposed order: §3.1, §3.7, the index of §3.3 as a slice of its own, §3.5, §3.2, the rest of §3.3, then §3.6, with §3.4 decided on its own.

## 6. Decisions the owner takes

1. Which proposals are in the plan.
2. Whether M12 comes before M8, and whether `v0.2.0` waits for it.
3. For §3.1, the name of the flag and whether lines become the default form of `batch` at some release.
4. For §3.4, whether the rule for what a settled condition cites changes, stays, or gains a mode without citations.
5. For §3.5, the value of `K`.
6. For §3.7, which branches count as contributing, and whether records that match nothing are written.

## 7. Measured results (implemented slices)

Verified live via `python3 -B hack/bench_m12.py` (release build, median of 3 runs, arm64 macOS, 2026-12-28) covering §3.1 (`batch --jsonl`), §3.2 (`--jobs N`), §3.3 (`EvalPlan` + `EvalScratch` + iterative chain unwinding), §3.5 (`tune2d` border witness cap with full-set FNV-1a cross-edge consistency), and §3.7 (`--fired-only` sparse branch mode):

| Slice | Workload | Baseline | Implemented | Delta |
|---|---|---:|---:|---:|
| §3.3 | 10,000-rule (20,000-node) CLI `eval --json` | `378.8 ms` (eval-only, §1) | `67.34 ms` end-to-end (`108.77 MB` RSS) | `5.6×` faster end-to-end |
| §3.1 | 100,000-record `batch` (`web-categorization.json`, 1 core) | `623.33 ms`, `871.2 MB` RSS (`--json`) | `403.87 ms`, `3.56 MB` RSS (`--jsonl --jobs 1`) | `1.54×` faster, `244.7×` lower RSS |
| §3.2 | 100,000-record streaming `batch` (`--jsonl --jobs 8`) | `403.87 ms` (`247.6k rec/s`, `--jobs 1`) | `71.07 ms` (`1,407.1k rec/s`, `10.98 MB` RSS) | `5.68×` multi-core speedup, byte-identical |
| §3.7 | 1,000-rule sparse `tag_if` batch (10,000 records, mean `16.47` matches/rec, `--jsonl --jobs 4`) | `442.97 ms`, `162.81 MB` (`16,281 B/rec`), `51.11 MB` RSS | `104.05 ms`, `5.44 MB` (`544 B/rec`), `13.97 MB` RSS (`--fired-only`) | `4.26×` faster, `29.9×` smaller output, `3.66×` lower RSS |
| §3.5 | 25,000-record listed `tune2d` (400 cells, 362 regions, 1,442 directed borders) | `665.83 ms`, `119.75 MB` JSON, `1,127.31 MB` RSS (`--all-border-records`) | `324.06 ms`, `3.55 MB` JSON, `187.89 MB` RSS (default cap `16`) | `2.05×` faster, `33.7×` smaller JSON, `6.00×` lower RSS |
| §3.5 | Same `tune2d` run with `--max-border-records 4` | `665.83 ms`, `119.75 MB` JSON, `1,127.31 MB` RSS | `314.64 ms`, `1.51 MB` JSON, `167.81 MB` RSS | `2.12×` faster, `79.1×` smaller JSON, `6.72×` lower RSS |

Design choices resolved by the shipped slices:
- **§3.1 flag:** `batch --jsonl` (document `--json` stays the default).
- **§3.2 default:** `--jobs 1` stays the default (`1 <= N <= 256`).
- **§3.5 cap and sweep memory:** `K = 16` (`DEFAULT_MAX_BORDER_RECORDS`), with `--max-border-records <K>` (`0` = all) and `--all-border-records`. `RealEdge` hashes the complete sorted change vector in both directions before truncating to `K`, dropping peak sweep memory from `O(E * N)` to `O(E * K)` while preserving exact `changes_count` and full-set cross-edge consistency checks.
- **§3.6 open-cell-only tracker:** `RegionTracker` (`crates/graphula-core/src/regions2d.rs`) keeps state strictly for currently open cells (recycled group slots with small-to-large open-member merging; zero per-closed-cell entries once `forget_finished()` drops the `<= 2048` listing map), paired with `SweepSink::needs_edge_changes()` / `edge_flag()` in `sweep2d.rs`. Verified by `regions2d::tests::state_behind_the_sweep_line_stays_bounded_by_peak_open_cells` (20,000 cells across a 16-cell sliding window with zero capacity growth behind the sweep line), `tests/tune2d_paths.rs` (6/6), and `sh hack/bench.sh` (291,761 cells / 291,761 regions / 1,516 peak cells in `1,350.63 ms`).
- **§3.7 scope:** `--fired-only` omits non-firing `tag_if` `:off` branches and non-firing guard branches while keeping outputs, citations, and record emission unchanged (full mode stays default).

Only §3.4 (fixed-order condition short-circuiting) remains unimplemented by design pending an explicit owner decision on changing M6.4 `and`/`or` citation and refusal semantics.
