//! A plane sweep over the arrangement of separating lines inside a box: slice M7.2 of
//! `docs/design/m7-arrangement-dual-graph-tuning.md` §6.
//!
//! The sweep moves a line across the box and holds only what that line crosses: the segments it
//! meets, in order from bottom to top, and one *active cell* between each consecutive pair. A cell
//! is handed to the caller when the sweep line leaves it. The confusion tuple of a new cell comes
//! from the tuple of a neighboring cell and the owner entries of the segment between the two: the
//! cell below it, or the cell above it where there is none below.
//!
//! The sweep runs in sheared coordinates `x' = x + s*y`, in which no separating line and no side
//! of the box is vertical. Points are kept in the original coordinates; only the order in which
//! the sweep meets them uses `x'`.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use graphula_ir::{Rational, WideRational};

use crate::calibrate::PredClass;
use crate::engine::StateInput;
use crate::poly2d::{Point2D, Polygon};
use crate::pwa::CoreError;
use crate::tune2d::{
    bucket, class_at, owner_entries, CanonicalLine, Corpus, OwnerEntry, TuneCounters2D, Tuple,
};

/// The order in which the sweep meets points: by sheared abscissa, then by height.
type Key = (Rational, Rational);

/// A record whose class differs across an edge between two cells: its place in the corpus, and
/// its class in the cell below the edge and in the cell above it, in the sheared frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ClassChange {
    pub(crate) record: usize,
    pub(crate) below: PredClass,
    pub(crate) above: PredClass,
}

/// What the sweep hands over as its line moves across the box. Cells are numbered from zero in
/// the order in which they open.
pub(crate) trait SweepSink {
    /// The sweep line has reached a new cell.
    fn open(&mut self, id: usize) -> Result<(), CoreError>;

    /// Two open cells meet along an edge that starts at the point the sweep has reached and lies
    /// on a separating line. `changes` names every record whose class differs across the edge.
    /// It is empty for an edge on which no record changes class.
    fn edge(
        &mut self,
        below: usize,
        above: usize,
        changes: &[ClassChange],
    ) -> Result<(), CoreError>;

    /// Whether this sink inspects per-record `ClassChange` lists on edges. Returning `false` must
    /// be monotonic for the remainder of the sweep and lets the sweep call [`SweepSink::edge_flag`]
    /// instead of populating `ClassChange` vectors.
    fn needs_edge_changes(&self) -> bool {
        true
    }

    /// Like [`SweepSink::edge`], reporting only whether at least one record changes class across
    /// the edge when [`SweepSink::needs_edge_changes`] is `false`.
    fn edge_flag(&mut self, _below: usize, _above: usize, _real: bool) -> Result<(), CoreError> {
        Ok(())
    }

    /// The sweep line has left a cell. Every edge of the cell has been handed over by now.
    fn cell(&mut self, id: usize, polygon: Polygon, tuple: Tuple) -> Result<(), CoreError>;

    /// Like [`SweepSink::cell`], supplying the polygon's precomputed exact area so sinks do not
    /// recompute `signed_area2_wide`.
    fn cell_with_area(
        &mut self,
        id: usize,
        polygon: Polygon,
        _area: WideRational,
        tuple: Tuple,
    ) -> Result<(), CoreError> {
        self.cell(id, polygon, tuple)
    }
}

/// A sink that takes the cells and ignores how they meet. The tests of the sweep use it.
#[cfg(test)]
pub(crate) struct CellsOnly<F>(pub(crate) F);

#[cfg(test)]
impl<F: FnMut(Polygon, Tuple) -> Result<(), CoreError>> SweepSink for CellsOnly<F> {
    fn open(&mut self, _id: usize) -> Result<(), CoreError> {
        Ok(())
    }

    fn edge(
        &mut self,
        _below: usize,
        _above: usize,
        _changes: &[ClassChange],
    ) -> Result<(), CoreError> {
        Ok(())
    }

    fn cell(&mut self, _id: usize, polygon: Polygon, tuple: Tuple) -> Result<(), CoreError> {
        (self.0)(polygon, tuple)
    }
}

/// The owner entries of one separating line, followed along the line as the sweep advances.
struct EdgeOwners {
    entries: Vec<OwnerEntry>,
    /// Indices into `entries` by increasing start, and by increasing end.
    by_start: Vec<usize>,
    by_end: Vec<usize>,
    next_start: usize,
    next_end: usize,
    added: Vec<bool>,
    /// The change the entries covering the current edge make to a tuple, from the negative side
    /// of the line to its positive side.
    delta: [i64; 6],
    /// How many entries cover the current edge.
    covering: usize,
    /// Which entries cover the current edge, as indices into `entries`.
    current: BTreeSet<usize>,
}

impl EdgeOwners {
    fn new(mut entries: Vec<OwnerEntry>) -> Self {
        entries.sort_by_key(|e| (e.lo, e.hi, e.record));
        let by_start: Vec<usize> = (0..entries.len()).collect();
        let mut by_end = by_start.clone();
        by_end.sort_by_key(|&i| (entries[i].hi, entries[i].lo, entries[i].record));
        let added = vec![false; entries.len()];
        EdgeOwners {
            entries,
            by_start,
            by_end,
            next_start: 0,
            next_end: 0,
            added,
            delta: [0; 6],
            covering: 0,
            current: BTreeSet::new(),
        }
    }

    /// The records whose class changes across the current edge. `up_is_positive` says whether
    /// the cell above the edge is on the positive side of the line.
    fn changes(&self, up_is_positive: bool, out: &mut Vec<ClassChange>) {
        out.clear();
        for &index in &self.current {
            let entry = &self.entries[index];
            let (below, above) = if up_is_positive {
                (entry.neg, entry.pos)
            } else {
                (entry.pos, entry.neg)
            };
            out.push(ClassChange {
                record: entry.record,
                below,
                above,
            });
        }
    }

    fn apply(&mut self, index: usize, sign: i64, truth: &[(StateInput, bool)]) {
        let entry = &self.entries[index];
        let truth_pos = truth[entry.record].1;
        self.delta[bucket(truth_pos, entry.neg)] -= sign;
        self.delta[bucket(truth_pos, entry.pos)] += sign;
    }

    /// Moves to the edge that starts at sheared abscissa `at`. An entry that starts or ends
    /// before `at` and after the start of the edge just finished contradicts Lemma 1.
    fn advance(
        &mut self,
        at: Rational,
        truth: &[(StateInput, bool)],
        track_current: bool,
    ) -> Result<(), CoreError> {
        while self.next_end < self.by_end.len() {
            let index = self.by_end[self.next_end];
            let end = self.entries[index].hi;
            if end > at {
                break;
            }
            if !self.added[index] {
                // It was not met at the start of the edge just finished, so it starts inside it.
                return Err(CoreError::Internal(format!(
                    "the class boundary of record #{} starts inside an edge of the arrangement",
                    self.entries[index].record
                )));
            }
            if end < at {
                return Err(CoreError::Internal(format!(
                    "the class boundary of record #{} ends inside an edge of the arrangement",
                    self.entries[index].record
                )));
            }
            self.apply(index, -1, truth);
            self.covering -= 1;
            if track_current {
                self.current.remove(&index);
            }
            self.next_end += 1;
        }
        while self.next_start < self.by_start.len() {
            let index = self.by_start[self.next_start];
            let start = self.entries[index].lo;
            if start > at {
                break;
            }
            if start < at {
                return Err(CoreError::Internal(format!(
                    "the class boundary of record #{} starts inside an edge of the arrangement",
                    self.entries[index].record
                )));
            }
            self.added[index] = true;
            self.apply(index, 1, truth);
            self.covering += 1;
            if track_current {
                self.current.insert(index);
            }
            self.next_start += 1;
        }
        Ok(())
    }

    /// Whether every entry has been met and left behind, as it must be where the line leaves
    /// the box.
    fn finished(&self) -> bool {
        self.covering == 0 && self.next_start == self.by_start.len()
    }
}

/// One separating line clipped to the box, or one side of the box.
struct Segment {
    /// The line `a*x + b*y + c = 0` it lies on, in the original coordinates.
    a: Rational,
    b: Rational,
    c: Rational,
    /// Whether the points above the segment, in the sheared frame, are those where
    /// `a*x + b*y + c > 0`.
    up_is_positive: bool,
    /// Its slope in the sheared frame.
    slope: Rational,
    /// Where the sweep leaves it.
    right_key: Key,
    /// `None` for a side of the box.
    owners: Option<EdgeOwners>,
}

/// Where a point is relative to a segment, in the sheared frame.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    PointAbove,
    On,
    PointBelow,
}

impl Segment {
    fn value_at(&self, p: Point2D) -> Result<Rational, CoreError> {
        Ok(self
            .a
            .checked_mul(p.x)?
            .checked_add(self.b.checked_mul(p.y)?)?
            .checked_add(self.c)?)
    }

    fn side_of(&self, p: Point2D) -> Result<Side, CoreError> {
        let v = self.value_at(p)?;
        Ok(if v.is_zero() {
            Side::On
        } else if v.is_positive() == self.up_is_positive {
            Side::PointAbove
        } else {
            Side::PointBelow
        })
    }

    /// The change to a tuple when the current edge of this segment is crossed upward.
    fn upward(&self) -> ([i64; 6], i64) {
        match &self.owners {
            None => ([0; 6], 1),
            Some(o) => (o.delta, if self.up_is_positive { 1 } else { -1 }),
        }
    }
}

/// A cell the sweep line is crossing: its number, its tuple, the vertices met so far on its
/// lower and upper sides (each from left to right), and the queued crossing of its bounding
/// segments (if any).
struct ActiveCell {
    id: usize,
    tuple: Tuple,
    lower: Vec<Point2D>,
    upper: Vec<Point2D>,
    crossing: Option<Key>,
}

/// A point at which segments start, end or cross.
struct Event {
    point: Point2D,
    starts: Vec<usize>,
    /// Segments that start or end here, and pairs of neighboring segments that cross here.
    reasons: usize,
    /// Of those, the pairs of neighboring segments that cross here.
    crossings: usize,
}

struct Sweep<'a> {
    shear: Rational,
    segments: Vec<Segment>,
    queue: BTreeMap<Key, Event>,
    /// Segments the sweep line crosses, from bottom to top.
    status: Vec<usize>,
    /// The cell between `status[i]` and `status[i + 1]`.
    cells: Vec<ActiveCell>,
    /// Crossings in the queue. Each is the crossing of two segments that are neighbors now, so
    /// there are never more of them than pairs of neighbors.
    scheduled: usize,
    truth: &'a [(StateInput, bool)],
}

fn internal<T>(message: &str) -> Result<T, CoreError> {
    Err(CoreError::Internal(message.to_string()))
}

impl Sweep<'_> {
    fn key(&self, p: Point2D) -> Result<Key, CoreError> {
        Ok((p.x.checked_add(self.shear.checked_mul(p.y)?)?, p.y))
    }

    fn register(&mut self, key: Key, point: Point2D) -> &mut Event {
        let event = self.queue.entry(key).or_insert(Event {
            point,
            starts: Vec::new(),
            reasons: 0,
            crossings: 0,
        });
        event.reasons += 1;
        event
    }

    /// Where the segment `below` and its upper neighbor `above` cross to the right of `now`,
    /// inside both segments, if they do.
    fn crossing(
        &self,
        below: usize,
        above: usize,
        now: Key,
    ) -> Result<Option<(Key, Point2D)>, CoreError> {
        let (u, v) = (&self.segments[below], &self.segments[above]);
        if u.slope <= v.slope {
            return Ok(None);
        }
        let det = u.a.checked_mul(v.b)?.checked_sub(v.a.checked_mul(u.b)?)?;
        if det.is_zero() {
            return internal("two segments of different slope are parallel");
        }
        let x =
            u.b.checked_mul(v.c)?
                .checked_sub(v.b.checked_mul(u.c)?)?
                .checked_div(det)?;
        let y =
            v.a.checked_mul(u.c)?
                .checked_sub(u.a.checked_mul(v.c)?)?
                .checked_div(det)?;
        let point = Point2D { x, y };
        let key = self.key(point)?;
        if key > now && key <= u.right_key && key <= v.right_key {
            Ok(Some((key, point)))
        } else {
            Ok(None)
        }
    }

    /// Queues the crossing of two segments that have become neighbors, if they cross further on,
    /// returning the scheduled key so the adjacent cell can unschedule in O(1).
    fn schedule(&mut self, below: usize, above: usize, now: Key) -> Result<Option<Key>, CoreError> {
        if let Some((key, point)) = self.crossing(below, above, now)? {
            self.register(key, point).crossings += 1;
            self.scheduled += 1;
            Ok(Some(key))
        } else {
            Ok(None)
        }
    }

    /// Takes a previously scheduled crossing key out of the queue when two segments stop being
    /// neighbors before they cross. The point stays queued while something else happens there.
    fn unschedule_key(&mut self, key: Key) -> Result<(), CoreError> {
        let Some(event) = self.queue.get_mut(&key) else {
            return internal("a crossing that was scheduled is not in the event queue");
        };
        if event.crossings == 0 || self.scheduled == 0 {
            return internal("a crossing of two neighbors was not scheduled");
        }
        event.crossings -= 1;
        event.reasons -= 1;
        self.scheduled -= 1;
        if event.reasons == 0 {
            self.queue.remove(&key);
        }
        Ok(())
    }

    /// The first index of the status whose segment is not strictly below `p`.
    fn first_not_below(&self, p: Point2D) -> Result<usize, CoreError> {
        let (mut lo, mut hi) = (0usize, self.status.len());
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.segments[self.status[mid]].side_of(p)? == Side::PointAbove {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        Ok(lo)
    }

    /// The height of a segment's line at sheared abscissa `at`.
    fn height_at(&self, segment: usize, at: Rational) -> Result<Rational, CoreError> {
        let g = &self.segments[segment];
        // a*x + b*y + c = 0 with x = at - s*y gives y = -(a*at + c) / (b - a*s).
        let denominator = g.b.checked_sub(g.a.checked_mul(self.shear)?)?;
        Ok(g.a
            .checked_mul(at)?
            .checked_add(g.c)?
            .checked_neg()?
            .checked_div(denominator)?)
    }
}

/// The smallest positive integer shear under which no line is vertical.
fn choose_shear(lines: &[CanonicalLine]) -> Result<Rational, CoreError> {
    // A line is vertical in the sheared frame when b - a*s = 0. In canonical form a is 0 or 1,
    // so that happens only for a = 1 and s = b.
    let mut s = 1i128;
    loop {
        let candidate = Rational::from_int(s);
        if !lines.iter().any(|l| !l.a.is_zero() && l.b == candidate) {
            return Ok(candidate);
        }
        s = s
            .checked_add(1)
            .ok_or_else(|| CoreError::Internal("no shear makes every line slanted".to_string()))?;
    }
}

/// The two points where a separating line meets the boundary of the box.
fn clip_to_box(
    a: Rational,
    b: Rational,
    c: Rational,
    x_lo: Rational,
    x_hi: Rational,
    y_lo: Rational,
    y_hi: Rational,
) -> Result<(Point2D, Point2D), CoreError> {
    let mut found: Vec<Point2D> = Vec::with_capacity(4);
    let mut keep = |p: Point2D| {
        if p.x >= x_lo && p.x <= x_hi && p.y >= y_lo && p.y <= y_hi && !found.contains(&p) {
            found.push(p);
        }
    };
    if !b.is_zero() {
        for x in [x_lo, x_hi] {
            let y = a
                .checked_mul(x)?
                .checked_add(c)?
                .checked_neg()?
                .checked_div(b)?;
            keep(Point2D { x, y });
        }
    }
    if !a.is_zero() {
        for y in [y_lo, y_hi] {
            let x = b
                .checked_mul(y)?
                .checked_add(c)?
                .checked_neg()?
                .checked_div(a)?;
            keep(Point2D { x, y });
        }
    }
    match found.as_slice() {
        [p, q] => Ok((*p, *q)),
        _ => internal("a separating line does not cross the box in a segment"),
    }
}

/// Sweeps the arrangement of the corpus's separating lines inside the box and hands every cell to
/// `emit` with its confusion tuple, in the order the sweep line leaves them.
///
/// The corpus is classified once, at a point of the first cell the sweep opens. `max_cells` is a
/// budget on the number of cells; exceeding it fails closed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sweep_cells(
    corpus: &Corpus,
    x_lo: Rational,
    x_hi: Rational,
    y_lo: Rational,
    y_hi: Rational,
    max_cells: usize,
    counters: &mut TuneCounters2D,
    sink: &mut dyn SweepSink,
) -> Result<(), CoreError> {
    let lines: Vec<CanonicalLine> = corpus.lines.iter().copied().collect();
    let shear = choose_shear(&lines)?;
    let sheared = |p: Point2D| -> Result<Rational, CoreError> {
        Ok(p.x.checked_add(shear.checked_mul(p.y)?)?)
    };
    let mut owners = owner_entries(&corpus.class_edges, &|_, p| sheared(p))?;

    let mut sweep = Sweep {
        shear,
        segments: Vec::with_capacity(lines.len() + 4),
        queue: BTreeMap::new(),
        status: Vec::new(),
        cells: Vec::new(),
        scheduled: 0,
        truth: &corpus.records,
    };

    let add_segment = |sweep: &mut Sweep,
                       a: Rational,
                       b: Rational,
                       c: Rational,
                       ends: (Point2D, Point2D),
                       owners: Option<EdgeOwners>|
     -> Result<(), CoreError> {
        let sheared_b = b.checked_sub(a.checked_mul(shear)?)?;
        if sheared_b.is_zero() {
            return internal("a segment is vertical in the sheared frame");
        }
        let (k0, k1) = (sweep.key(ends.0)?, sweep.key(ends.1)?);
        let (left, right, left_key, right_key) = match k0.cmp(&k1) {
            Ordering::Less => (ends.0, ends.1, k0, k1),
            Ordering::Greater => (ends.1, ends.0, k1, k0),
            Ordering::Equal => return internal("a segment has no length"),
        };
        let id = sweep.segments.len();
        sweep.segments.push(Segment {
            a,
            b,
            c,
            up_is_positive: sheared_b.is_positive(),
            slope: a.checked_neg()?.checked_div(sheared_b)?,
            right_key,
            owners,
        });
        sweep.register(left_key, left).starts.push(id);
        sweep.register(right_key, right);
        Ok(())
    };

    // The four sides of the box.
    let corner = |x: Rational, y: Rational| Point2D { x, y };
    let (zero, one) = (Rational::ZERO, Rational::ONE);
    add_segment(
        &mut sweep,
        zero,
        one,
        y_lo.checked_neg()?,
        (corner(x_lo, y_lo), corner(x_hi, y_lo)),
        None,
    )?;
    add_segment(
        &mut sweep,
        zero,
        one,
        y_hi.checked_neg()?,
        (corner(x_lo, y_hi), corner(x_hi, y_hi)),
        None,
    )?;
    add_segment(
        &mut sweep,
        one,
        zero,
        x_lo.checked_neg()?,
        (corner(x_lo, y_lo), corner(x_lo, y_hi)),
        None,
    )?;
    add_segment(
        &mut sweep,
        one,
        zero,
        x_hi.checked_neg()?,
        (corner(x_hi, y_lo), corner(x_hi, y_hi)),
        None,
    )?;
    // The separating lines.
    for line in &lines {
        let (a, b, c) = line.to_split_coeffs();
        let ends = clip_to_box(a, b, c, x_lo, x_hi, y_lo, y_hi)?;
        let entries = owners.remove(line).ok_or_else(|| {
            CoreError::Internal("a separating line has no owner entry".to_string())
        })?;
        add_segment(&mut sweep, a, b, c, ends, Some(EdgeOwners::new(entries)))?;
    }
    counters.peak_queued_events = counters.peak_queued_events.max(sweep.queue.len());

    let mut opened = 0usize;
    let mut first = true;
    let mut changes: Vec<ClassChange> = Vec::new();
    let mut leaving: Vec<usize> = Vec::new();
    let mut tuples: Vec<Tuple> = Vec::new();
    let mut closed: Vec<ActiveCell> = Vec::new();
    let mut raw_verts: Vec<Point2D> = Vec::new();
    let mut vec_pool: Vec<Vec<Point2D>> = Vec::new();
    let take_pt_vec = |pool: &mut Vec<Vec<Point2D>>, pt: Point2D| -> Vec<Point2D> {
        let mut v = pool.pop().unwrap_or_else(|| Vec::with_capacity(4));
        v.clear();
        v.push(pt);
        v
    };

    while let Some((key, event)) = sweep.queue.pop_first() {
        let p = event.point;
        let track_changes = sink.needs_edge_changes();
        // The crossings queued for this point happen now.
        sweep.scheduled -= event.crossings;

        // The segments through p form one block of the status.
        let lo = sweep.first_not_below(p)?;
        let mut hi = lo;
        while hi < sweep.status.len() && sweep.segments[sweep.status[hi]].side_of(p)? == Side::On {
            hi += 1;
        }
        let count = sweep.status.len();
        let has_below = lo > 0;
        let has_above = hi < count;
        if lo == hi && !first {
            return internal("an event point lies on no segment the sweep line crosses");
        }

        // Neighbors that stop being neighbors here lose the crossing scheduled for them.
        if lo < hi {
            if has_below {
                if let Some(ckey) = sweep.cells[lo - 1].crossing.take() {
                    sweep.unschedule_key(ckey)?;
                }
            }
            if has_above {
                if let Some(ckey) = sweep.cells[hi - 1].crossing.take() {
                    sweep.unschedule_key(ckey)?;
                }
            }
        }

        // Segments that leave p to the right, from bottom to top.
        leaving.clear();
        for &g in &sweep.status[lo..hi] {
            match sweep.segments[g].right_key.cmp(&key) {
                Ordering::Greater => leaving.push(g),
                Ordering::Equal => {
                    if let Some(o) = &mut sweep.segments[g].owners {
                        o.advance(key.0, sweep.truth, track_changes)?;
                        if !o.finished() {
                            return internal("a class boundary runs past the end of its line");
                        }
                    }
                }
                Ordering::Less => return internal("a segment outlived its right end"),
            }
        }
        leaving.extend(event.starts.iter().copied());
        leaving.sort_by(|&u, &v| sweep.segments[u].slope.cmp(&sweep.segments[v].slope));
        let r = leaving.len();
        if r == 0 && (has_below || has_above) {
            return internal("every segment through a point ends there, inside the box");
        }
        if r > 0 && !has_below && sweep.segments[leaving[0]].owners.is_some() {
            return internal("a separating line is the lowest segment");
        }
        if r > 0 && !has_above && sweep.segments[leaving[r - 1]].owners.is_some() {
            return internal("a separating line is the highest segment");
        }

        // Each separating segment that leaves p starts a new edge of the arrangement there.
        for &g in &leaving {
            if let Some(o) = &mut sweep.segments[g].owners {
                o.advance(key.0, sweep.truth, track_changes)?;
                counters.dual_edges += 1;
                counters.owner_updates += o.covering;
            }
        }

        // The cells between segments of the block close at p. They stay where they are until the
        // new cells are known, and are then replaced in place.
        let closing = (hi - lo).saturating_sub(1);
        let above_at = lo + closing;
        // The cell below the block and the cell above it go on, each with p as a vertex.
        if has_below {
            sweep.cells[lo - 1].upper.push(p);
        }
        if has_above {
            sweep.cells[above_at].lower.push(p);
        }

        // New cells open between consecutive leaving segments.
        if hi - lo == r {
            sweep.status[lo..hi].copy_from_slice(&leaving);
        } else {
            sweep.status.splice(lo..hi, leaving.iter().copied());
        }
        tuples.clear();
        let step =
            |from: Tuple, g: usize, direction: i64, sweep: &Sweep| -> Result<Tuple, CoreError> {
                let (delta, sign) = sweep.segments[g].upward();
                from.shifted(&delta, sign * direction).ok_or_else(|| {
                    CoreError::Internal(
                        "a count leaves its range at an event of the sweep".to_string(),
                    )
                })
            };
        if first {
            first = false;
            if r < 2 {
                return internal("the sweep does not open a cell at its first point");
            }
            // The one classification of the corpus, at a point of the lowest cell: halfway to
            // the next event in sheared abscissa, halfway between the two lowest segments.
            let Some((next, _)) = sweep.queue.first_key_value() else {
                return internal("the sweep has one event only");
            };
            let two = Rational::from_int(2);
            let at = key.0.checked_add(next.0)?.checked_div(two)?;
            let y = sweep
                .height_at(leaving[0], at)?
                .checked_add(sweep.height_at(leaving[1], at)?)?
                .checked_div(two)?;
            let inside = Point2D {
                x: at.checked_sub(shear.checked_mul(y)?)?,
                y,
            };
            let mut tuple = Tuple::default();
            for (ri, (_, truth_pos)) in corpus.records.iter().enumerate() {
                let class: PredClass = class_at(&corpus.class_maps[ri], inside, ri)?;
                tuple.0[bucket(*truth_pos, class)] += 1;
                counters.record_classifications += 1;
            }
            tuples.push(tuple);
            for j in 1..r - 1 {
                let next_tuple = step(tuples[j - 1], leaving[j], 1, &sweep)?;
                tuples.push(next_tuple);
            }
        } else if has_below {
            let mut tuple = sweep.cells[lo - 1].tuple;
            for (j, &g) in leaving.iter().enumerate() {
                tuple = step(tuple, g, 1, &sweep)?;
                if j + 1 < r {
                    tuples.push(tuple);
                }
            }
            // Carried across the top segment, the counts must be those of the cell above.
            if r > 0 && has_above && tuple != sweep.cells[above_at].tuple {
                return internal("two routes give different counts at an event of the sweep");
            }
        } else if has_above {
            let mut tuple = sweep.cells[above_at].tuple;
            for &g in leaving.iter().skip(1).rev() {
                tuple = step(tuple, g, -1, &sweep)?;
                tuples.push(tuple);
            }
            tuples.reverse();
        } else if r > 1 {
            return internal("cells open with no neighbor to take their counts from");
        }
        let first_new = opened;
        opened += tuples.len();
        if opened > max_cells {
            return Err(CoreError::CellLimitExceeded(max_cells));
        }
        closed.clear();
        if above_at - lo == tuples.len() {
            for (j, &tuple) in tuples.iter().enumerate() {
                let new_cell = ActiveCell {
                    id: first_new + j,
                    tuple,
                    lower: take_pt_vec(&mut vec_pool, p),
                    upper: take_pt_vec(&mut vec_pool, p),
                    crossing: None,
                };
                closed.push(std::mem::replace(&mut sweep.cells[lo + j], new_cell));
            }
        } else {
            let new_cells = tuples.iter().enumerate().map(|(j, &tuple)| ActiveCell {
                id: first_new + j,
                tuple,
                lower: take_pt_vec(&mut vec_pool, p),
                upper: take_pt_vec(&mut vec_pool, p),
                crossing: None,
            });
            closed.extend(sweep.cells.splice(lo..above_at, new_cells));
        }
        // The cells that close are handed over before the new ones open, so that the sink never
        // holds more open cells than the sweep line crosses.
        for cell in closed.drain(..) {
            raw_verts.clear();
            raw_verts.extend_from_slice(&cell.lower);
            raw_verts.push(p);
            raw_verts.extend(cell.upper.iter().rev().copied());
            vec_pool.push(cell.lower);
            vec_pool.push(cell.upper);
            let (polygon, area) =
                Polygon::from_ccw_slice_with_area(&raw_verts)?.ok_or_else(|| {
                    CoreError::Internal("the sweep closed a cell of no area".to_string())
                })?;
            counters.cells += 1;
            sink.cell_with_area(cell.id, polygon, area, cell.tuple)?;
        }
        for id in first_new..opened {
            sink.open(id)?;
        }
        // Each separating segment that leaves p lies between two open cells from here on.
        let report_changes = sink.needs_edge_changes();
        for (j, &g) in leaving.iter().enumerate() {
            let segment = &sweep.segments[g];
            let Some(o) = &segment.owners else {
                continue;
            };
            let at = lo + j;
            if at == 0 || at >= sweep.cells.len() {
                return internal("a separating segment has no cell on one side");
            }
            if report_changes {
                o.changes(segment.up_is_positive, &mut changes);
                sink.edge(sweep.cells[at - 1].id, sweep.cells[at].id, &changes)?;
            } else {
                sink.edge_flag(sweep.cells[at - 1].id, sweep.cells[at].id, o.covering > 0)?;
            }
        }

        // New neighbors may cross further on.
        if r > 0 {
            if has_below {
                let ckey = sweep.schedule(sweep.status[lo - 1], sweep.status[lo], key)?;
                sweep.cells[lo - 1].crossing = ckey;
            }
            if has_above {
                let ckey = sweep.schedule(sweep.status[lo + r - 1], sweep.status[lo + r], key)?;
                sweep.cells[lo + r - 1].crossing = ckey;
            }
        }
        if sweep.scheduled > sweep.status.len().saturating_sub(1) {
            return internal("a crossing is queued for two segments that are not neighbors");
        }
        counters.peak_active_cells = counters.peak_active_cells.max(sweep.cells.len());
        counters.peak_queued_events = counters.peak_queued_events.max(sweep.queue.len());
    }

    if !sweep.status.is_empty() || !sweep.cells.is_empty() {
        return internal("the sweep ended with segments or cells still open");
    }
    Ok(())
}
