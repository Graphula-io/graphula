# Lineage

This page separates techniques Graphula uses that were already established from what Graphula adds. It covers both discretization (how a formula graph is cut into exact regimes) and tuning (how a labeled corpus picks a threshold, a weight, a region, or a direction).

A **citation** below is an external primary source. Each one names the authors, the title, and the venue or the exact URL, and records where and when that record was checked. In-repo files (`spec/graphula-v1.md`, `crates/graphula-core`) are the specification of what Graphula itself does; they are not citations of prior art.

Checked on **2026-12-11** (the day these publisher and author pages were first opened). A maintainer read each citation against its source on **2026-12-12**; that read is `M11.1-a1` in `docs/PHASES.md`. The `Checked:` lines below stay on 2026-12-11.

## 1. Discretization

### Established

**Critical regions of a multiparametric linear program.** When the right-hand side or the objective of a linear program depends on a vector of parameters, the parameter space splits into polyhedra on which one optimal basis stays optimal. Gal and Nedoma give a method that enumerates those regions so that they cover the parameter set and do not overlap, by walking a finite connected graph of bases (S1).

**Piecewise-affine laws on polyhedral cells.** For a constrained linear-quadratic regulator, the same idea produces an explicit controller: the state space is partitioned into polyhedral critical regions, and the optimal input on each region is an affine function of the state. Bemporad, Morari, Dua, and Pistikopoulos obtain that partition by solving a multiparametric quadratic program offline (S2). The Multi-Parametric Toolbox 3.0 is a MATLAB library for building, analyzing, and exporting those explicit controllers, with a computational-geometry layer underneath (S3). Graphula's 1D intervals and 2D convex cells are the same geometric object — a polyhedron on which the active formula is affine — aimed at a formula DAG rather than at a control law.

**Clipping a polygon by half-planes.** Sutherland and Hodgman clip one polygon against each plane of a convex window in turn, emitting the vertices of the piece that remains (S4). Graphula's 2D regimes are built by that kind of successive half-plane cut (`crates/graphula-core/src/poly2d.rs`).

**Hyperplane arrangements.** A finite set of lines cuts the plane into a cell complex; a finite set of hyperplanes does the same in higher dimension. Edelsbrunner, O'Rourke, and Seidel construct that complex for $n$ hyperplanes in $d$ dimensions in optimal $O(n^d)$ time (S5). That bound is why Graphula enumerates arrangements only in one and two dimensions and refuses a silent global optimum in higher dimension (Assumption A3 in `docs/DESIGN.md`).

**A sweep that discovers crossings.** Bentley and Ottmann move a line across a set of segments, keep the segments it currently crosses in order, and report a crossing when two neighbors meet (S6). Graphula's 2D tuner builds its cells with a plane sweep of that family: the sweep holds only the cells the line is crossing and learns each new cell from a neighbor (`crates/graphula-core/src/sweep2d.rs`).

**Statutory default logic, as a different job.** Catala is a language for translating statutory text into an executable specification, using prioritized default logic so that exceptions override the general case, with a compiler whose core translation is proved in F\* (S7). It is a statutory truth language. Graphula does not formalize statutes; it cuts an already-written formula graph into regimes.

### What Graphula adds

These are specified in `spec/graphula-v1.md` and implemented in `crates/graphula-ir` and `crates/graphula-core`. They are not claims about the papers above.

- A domain-agnostic formula DAG (`graphula/v1`) whose numbers are exact rationals: reduced `i128` `Rational`, and `WideRational` / `WideSum` where a sum of cell areas leaves `i128`. No IEEE-754 comparison decides a threshold.
- A total order on three outcomes, `outsideScope` > `unresolved` > `determined`, propagated through every expression. A missing fact stays missing. It is not coerced to zero.
- Order-independent `and` and `or`. A `false` operand makes an `and` false, and a `true` operand makes an `or` true, wherever it is written. Otherwise the three-outcome order applies to every operand. A condition that an operand settles cites one settling operand, the one with the fewest active branches and citations. A condition that none settles cites every operand.
- Open and closed endpoints in one dimension, including point regimes, and an explicit contract in two dimensions: a 2D regime describes the interior of its polygon. Equality loci and shared edges are not owned by a cell.

## 2. Tuning

### Established

**A threshold sweep over sorted scores.** Once examples are sorted by a score, each distinct score is a threshold, and the confusion counts stay constant between two consecutive scores. Fawcett's introduction to ROC analysis describes that construction: the examples are sorted by their scores, and each point of the curve is the threshold that produces it (S8). Graphula's 1D `tune` is that sweep, done with exact rational breakpoints instead of floating-point scores. The counts on each piece are constant, so the error surface along the threshold is piecewise constant.

**Exact line search as the minimization of a univariate restriction.** Nocedal and Wright define a line search as the choice of step length $\alpha$ along a direction $p_k$, ideally the minimizer of $\phi(\alpha) = f(x_k + \alpha p_k)$ (S9). They treat a general exact minimization of $\phi$ as too expensive and develop inexact conditions instead. When $f$ is the confusion objective of a formula graph and every swept parameter is an affine function of one scalar $t$, $\phi$ is piecewise constant between finitely many event points, so the exact minimizer is the best piece, not an approximate step. That is `tune --direction`: $p(t) = p_0 + t \cdot d$.

**A point of maximum depth in a polyhedron.** Boyd and Vandenberghe define the Chebyshev center of a set as a point of maximum depth, the center of the largest ball that fits inside, and they write the Euclidean case for a polyhedron as a linear program (S10). The idea Graphula shares is "pick the feasible point farthest from the boundary." The geometry Graphula computes is not that Euclidean ball. It is the infinity-norm depth after each axis is scaled to the tuning box (a normalized box margin), in exact wide rationals, with phantom edges cancelled before the depth is measured.

**k-fold cross-validation.** Kohavi compares cross-validation and bootstrap for estimating accuracy and for choosing among classifiers, and he distinguishes stratified folds from unstratified ones (S11). Holding out a fold and scoring the classifier that was fit on the rest is the established method. Graphula's folds use that split only as a partition of the corpus.

### What Graphula adds

- **Region merging on the arrangement's dual graph.** A separating line is extended across the whole box, so it also cuts cells where no record changes class. `tune2d` joins cells across those phantom edges into regions, reports the records that change class on each real boundary, and chooses among regions (`crates/graphula-core/src/regions2d.rs`). The cell complex itself is the established arrangement; the merge, keyed by whether any record changes class, is Graphula's.
- **Normalized max-margin witnesses.** Each 1D interval reports `width / (2 * span)`. Each 2D region reports an exact normalized box margin and a witness at that margin, computed in `WideRational`, including non-convex unions and holes (`crates/graphula-core/src/margin.rs`). Tied optima rank by margin, then by area. `--min-margin` drops anything shallower.
- **Geometric consensus of the per-fold optima.** `--folds k` assigns labeled record $i$, in corpus order, to fold $i \bmod k$, with no class stratification. The consensus is the exact intersection of the per-fold optimal sets (interval intersection in 1D, polygon intersection in 2D), not a vote over discrete hyperparameters and not a confidence interval (`crates/graphula-core/src/validation.rs`).
- **A directional optimality certificate, and an explicit refusal of a global optimum past two parameters.** `descent` repeats the exact line search from seeded rational starts over a fixed set of directions and stops with a certificate that no searched direction improves the objective at the final point. The certificate says it is optimal along the searched directions, not a global optimum over more than two parameters, because a full arrangement is $O(n^d)$ (S5, Assumption A3).

## 3. Sources

Each block is one citation. The `Checked:` line is the record of where and when it was compared with the source.

### S1. Multiparametric linear programming

Tomas Gal and Josef Nedoma, "Multiparametric Linear Programming," *Management Science*, volume 18, number 7, March 1972, pages 406–422. DOI: https://doi.org/10.1287/mnsc.18.7.406

Checked: 2026-12-11 against https://pubsonline.informs.org/doi/10.1287/mnsc.18.7.406 (INFORMS: Tomas Gal and Josef Nedoma; the abstract describes non-overlapping regions on which one optimal basis stays optimal, for both the right-hand side and the objective) and against https://doi.org/10.1287/mnsc.18.7.406.

### S2. Explicit linear-quadratic regulator

Alberto Bemporad, Manfred Morari, Vivek Dua, and Efstratios N. Pistikopoulos, "The explicit linear quadratic regulator for constrained systems," *Automatica*, volume 38, number 1, 2002, pages 3–20. DOI: https://doi.org/10.1016/S0005-1098(01)00174-1

Checked: 2026-12-11 against https://doi.org/10.1016/S0005-1098(01)00174-1, against the ETH control-laboratory record https://old.control.ee.ethz.ch/publications/2002/12.html (volume 38, number 1, pages 3–20; piecewise-linear state feedback from a multiparametric quadratic program), and against the author PDF at https://cse.lab.imtlucca.it/~bemporad/publications/papers/automatica-mpqp.pdf (header: Automatica 38 (2002) 3–20; the same four authors).

### S3. Multi-Parametric Toolbox 3.0

Martin Herceg, Michal Kvasnica, Colin N. Jones, and Manfred Morari, "Multi-Parametric Toolbox 3.0," *Proceedings of the 2013 European Control Conference (ECC)*, Zürich, Switzerland, 17–19 July 2013, pages 502–510. DOI: https://doi.org/10.23919/ECC.2013.6669862

Checked: 2026-12-11 against https://doi.org/10.23919/ECC.2013.6669862, against the ETH record https://old.control.ee.ethz.ch/publications/2013/4438.html (European Control Conference, Zürich, pages 502–510, 2013), and against the author PDF at https://www.epfl.ch/labs/la/wp-content/uploads/2018/08/mpt3_ecc2013_final.pdf (title page names Martin Herceg, Michal Kvasnica, Colin N. Jones, and Manfred Morari; MATLAB toolbox for explicit MPC and computational geometry).

### S4. Reentrant polygon clipping

Ivan E. Sutherland and Gary W. Hodgman, "Reentrant Polygon Clipping," *Communications of the ACM*, volume 17, number 1, January 1974, pages 32–42. DOI: https://doi.org/10.1145/360767.360802

Checked: 2026-12-11 against https://dl.acm.org/doi/10.1145/360767.360802 and against https://cacm.acm.org/research/reentrant-polygon-clipping/ (both: January 1974, pages 32–42; clip a polygon against each boundary of a convex window, one boundary at a time).

### S5. Arrangements of lines and hyperplanes

Herbert Edelsbrunner, Joseph O'Rourke, and Raimund Seidel, "Constructing Arrangements of Lines and Hyperplanes with Applications," *SIAM Journal on Computing*, volume 15, number 2, May 1986, pages 341–363. DOI: https://doi.org/10.1137/0215024

Checked: 2026-12-11 against https://epubs.siam.org/doi/10.1137/0215024 (H. Edelsbrunner, J. O'Rourke, R. Seidel; volume 15, issue 2, May 1986, pages 341–363; the abstract states an $O(n^d)$ construction of the cell complex of $n$ hyperplanes in $d$ dimensions) and against https://doi.org/10.1137/0215024.

### S6. Reporting geometric intersections by a sweep

Jon L. Bentley and Thomas A. Ottmann, "Algorithms for Reporting and Counting Geometric Intersections," *IEEE Transactions on Computers*, volume C-28, number 9, September 1979, pages 643–647. DOI: https://doi.org/10.1109/TC.1979.1675432

Checked: 2026-12-11 against https://doi.org/10.1109/TC.1979.1675432 and against https://ieeexplore.ieee.org/document/1675432 (volume C-28, issue 9, September 1979, pages 643–647) and against the scanned article at http://www.itseng.org/research/papers/topics/VLSI_Physical_Design_Automation/Physical_Verification/DRC/Geometric_Intersection_Problems/1979-Bentley.pdf (header: IEEE Transactions on Computers, Vol. C-28, No. 9, September 1979; Jon L. Bentley and Thomas A. Ottmann; a sweep that keeps the segments crossed by the scan line and reports intersections of neighbors).

### S7. Catala

Denis Merigoux, Nicolas Chataing, and Jonathan Protzenko, "Catala: A Programming Language for the Law," *Proceedings of the ACM on Programming Languages*, volume 5, issue ICFP, article 77, August 2021, pages 77:1–77:29. DOI: https://doi.org/10.1145/3473582

Checked: 2026-12-11 against https://doi.org/10.1145/3473582, against the ICFP 2021 program entry https://icfp21.sigplan.org/details/icfp-2021-papers/16/Catala-A-Programming-Language-for-the-Law (Denis Merigoux, Nicolas Chataing, Jonathan Protzenko), and against the author PDF at https://inria.hal.science/hal-03159939/file/paper.pdf (HAL record: volume 5, ICFP, pages 77:1–29, DOI 10.1145/3473582; prioritized default logic for statutory text).

### S8. Threshold sweep and ROC curves

Tom Fawcett, "An introduction to ROC analysis," *Pattern Recognition Letters*, volume 27, number 8, 2006, pages 861–874. DOI: https://doi.org/10.1016/j.patrec.2005.10.010

Checked: 2026-12-11 against https://doi.org/10.1016/j.patrec.2005.10.010 and against the article text (journal header: Pattern Recognition Letters 27 (2006) 861–874; Tom Fawcett). The section on ROC graphs states that instances are sorted by their scores and that each point of the curve is labeled by the score threshold that produces it.

### S9. Line search

Jorge Nocedal and Stephen J. Wright, *Numerical Optimization*, second edition, Springer Series in Operations Research and Financial Engineering, Springer, New York, 2006. ISBN 978-0-387-30303-1. DOI: https://doi.org/10.1007/978-0-387-40065-5. Chapter "Line Search Methods," pages 30–65.

Checked: 2026-12-11 against https://link.springer.com/book/10.1007/978-0-387-40065-5 (Springer Nature: second edition, 2006, hardcover ISBN 978-0-387-30303-1; the table of contents lists "Line Search Methods" on pages 30–65 as chapter 4) and against the second-edition PDF table of contents at https://deeplearningpku.github.io/literature/Nocedal_Wright_Numerical_optimization_v2.pdf (the same pages 30–65, numbered there as chapter 3). The chapter defines the univariate restriction $\phi(\alpha) = f(x_k + \alpha p_k)$ and treats its exact minimization, for a general $f$, as more expensive than an inexact line search. The chapter number differs by one between those two tables of contents; the title, the page range, the edition, and the authors agree, and this page cites those rather than picking a chapter number.

### S10. Chebyshev center

Stephen Boyd and Lieven Vandenberghe, *Convex Optimization*, Cambridge University Press, 2004. ISBN 978-0-521-83378-3. Chebyshev center of a polyhedron in section 4.3.1, and the definition of a Chebyshev center as a point of maximum depth in section 8.5.1.

Checked: 2026-12-11 against the PDF at https://web.stanford.edu/~boyd/cvxbook/bv_cvxbook.pdf (title page: Stephen Boyd and Lieven Vandenberghe, Cambridge University Press, first published 2004, ISBN 978-0-521-83378-3; the copy states "Seventh printing with corrections 2009"). Section 4.3.1 writes the largest Euclidean ball inside a polyhedron as a linear program. Section 8.5.1 defines depth as the distance to the complement and a Chebyshev center as any point of maximum depth. The Euclidean ball in section 4.3.1 is not Graphula's normalized box margin; see section 2 above.

### S11. Cross-validation

Ron Kohavi, "A Study of Cross-Validation and Bootstrap for Accuracy Estimation and Model Selection," *Proceedings of the Fourteenth International Joint Conference on Artificial Intelligence (IJCAI-95)*, Montréal, 20–25 August 1995, pages 1137–1144. URL: https://www.ijcai.org/proceedings/1995/147

Checked: 2026-12-11 against https://www.ijcai.org/proceedings/1995/147 (IJCAI proceedings page: Ron Kohavi; pages 1137–1144; the abstract compares cross-validation, including whether folds are stratified, with bootstrap) and against the ACM record https://dl.acm.org/doi/10.5555/1643031.1643047, which lists pages 1137–1143 for the same paper. This page follows the IJCAI proceedings page for the page range and records the ACM difference rather than collapsing it.
