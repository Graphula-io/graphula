//! Regions of the arrangement of separating lines: slice M7.3 of
//! `docs/design/m7-arrangement-dual-graph-tuning.md` §7.
//!
//! Extending every class boundary to a full line cuts cells that no record tells apart. An edge
//! between two cells is *real* when some record's class differs across it and *phantom* when none
//! does. A *region* is a set of cells joined through phantom edges: every record has one class
//! throughout it, and it cannot be made larger without mixing classes.
//!
//! The tracker follows the sweep. It joins two open cells when the sweep reports a phantom edge
//! between them, adds each cell to its region when the sweep line leaves the cell, and hands a
//! region over when the sweep line has left its last cell. A cell opens beside open cells only,
//! so no later cell can join a region that has none open. The tracker therefore keeps state for
//! **open cells only** (M12 §3.6): a cell is inserted when it opens and removed when it closes,
//! joined groups recycle slots from a freelist and store only their currently open members, and
//! a cell that closes without having been joined to another never allocates a group record at
//! all. While its caller still means to list the regions (`<= 2048` cells), finished cell keys
//! are kept in a flat vector that `forget_finished()` drops completely so nothing stays behind
//! the sweep line.

use std::collections::HashMap;

use graphula_ir::WideSum;

use crate::poly2d::Polygon;
use crate::pwa::CoreError;
use crate::tune2d::{TuneCell2D, Tuple};

/// One convex cell of a region.
#[derive(Debug, Clone)]
pub(crate) struct Piece {
    /// The number the sweep gave the cell.
    pub(crate) id: usize,
    /// The cell as the selection scored it when the sweep line left it. Every cell of a region
    /// has the same counts, so the largest cell of a region is the region scored already, and
    /// nothing is scored a second time when the region is handed over.
    pub(crate) cell: TuneCell2D,
    /// Whether `cell.witness` holds `cell.polygon.interior_witness()`. Unlisted cells defer
    /// witness computation until a tie-break or report finalization needs it.
    pub(crate) witness_ready: bool,
    /// Whether `cell.polygon` has been rotated to its least vertex and `cell.area_fraction`
    /// has been computed.
    pub(crate) finalized: bool,
}

impl Piece {
    pub(crate) fn ensure_witness(&mut self) -> Result<(), CoreError> {
        if !self.witness_ready {
            self.cell.witness = self.cell.polygon.interior_witness()?;
            self.witness_ready = true;
        }
        Ok(())
    }
}

/// A region the sweep line has left behind. It is complete: no later cell joins it.
#[derive(Debug, Clone)]
pub(crate) struct ClosedRegion {
    /// The least number among its cells. No two regions share one.
    pub(crate) key: usize,
    /// The confusion tuple every one of its cells has.
    pub(crate) tuple: Tuple,
    /// The areas of its cells, summed exactly.
    pub(crate) area: WideSum,
    /// How many convex cells it is made of.
    pub(crate) pieces: usize,
    /// Its largest cell, and of several the one with the least witness.
    pub(crate) largest: Piece,
    /// All constituent convex cells when `pieces > 1`; empty for single-cell regions (whose sole
    /// polygon is `largest.cell.polygon`, avoiding any extra allocation on single-cell sweeps).
    pub(crate) polygons: Vec<Polygon>,
}

/// A region the sweep line is crossing (allocated only when a phantom edge joins >= 2 cells).
struct Live {
    /// Currently open cell IDs belonging to this region.
    open_members: Vec<usize>,
    /// All cell IDs (open and closed) in this region, kept ONLY while `finished_keys` is `Some`.
    all_members: Vec<usize>,
    least: usize,
    tuple: Option<Tuple>,
    area: WideSum,
    pieces: usize,
    largest: Option<Piece>,
    polygons: Vec<Polygon>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct RegionCounts {
    /// Regions handed over.
    pub(crate) regions: usize,
    /// Edges on which no record changes class.
    pub(crate) phantom_edges: usize,
    /// Edges on which some record changes class.
    pub(crate) real_edges: usize,
    /// The most sets of joined cells held open at once. A cell that has just opened is a set of
    /// its own until an edge joins it to another.
    pub(crate) peak_open_regions: usize,
}

/// Sentinel group index for an open cell that no phantom edge has joined to another cell yet.
const NO_GROUP: u32 = u32::MAX;

/// Slot metadata for one currently open cell.
#[derive(Clone, Copy)]
struct OpenCell {
    /// Slot index in `groups`, or [`NO_GROUP`] if still a singleton.
    group: u32,
    /// Index of this cell inside `groups[group].open_members` when `group != NO_GROUP`.
    pos: u32,
}

pub(crate) struct RegionTracker {
    /// Next expected cell ID from the sweep (`0, 1, 2, ...`).
    next_id: usize,
    /// Currently open cells ONLY (`open.len() == open_cells`). Never iterated.
    open: HashMap<usize, OpenCell>,
    /// Reusable slot pool for joined open regions (each holds >= 1 open cell).
    groups: Vec<Option<Live>>,
    /// Recycled indices into `groups`.
    free_groups: Vec<u32>,
    /// Number of currently occupied slots in `groups`.
    active_groups: usize,
    /// How many sets of joined cells have at least one cell open.
    open_sets: usize,
    /// Final region key per finished cell while the caller still means to list regions
    /// (`<= 2048` cells); `None` once `forget_finished()` is called so zero state remains
    /// behind the sweep line.
    finished_keys: Option<Vec<Option<usize>>>,
    pub(crate) counts: RegionCounts,
}

fn internal<T>(message: &str) -> Result<T, CoreError> {
    Err(CoreError::Internal(message.to_string()))
}

impl RegionTracker {
    pub(crate) fn new() -> Self {
        RegionTracker {
            next_id: 0,
            open: HashMap::new(),
            groups: Vec::new(),
            free_groups: Vec::new(),
            active_groups: 0,
            open_sets: 0,
            finished_keys: Some(Vec::new()),
            counts: RegionCounts::default(),
        }
    }

    fn alloc_group(&mut self, live: Live) -> Result<u32, CoreError> {
        let slot = if let Some(idx) = self.free_groups.pop() {
            self.groups[idx as usize] = Some(live);
            idx
        } else {
            let idx = u32::try_from(self.groups.len()).map_err(|_| {
                CoreError::Internal("too many simultaneously open joined regions".to_string())
            })?;
            if idx == NO_GROUP {
                return internal("too many simultaneously open joined regions");
            }
            self.groups.push(Some(live));
            idx
        };
        self.active_groups += 1;
        Ok(slot)
    }

    fn free_group(&mut self, slot: u32) -> Result<Live, CoreError> {
        let Some(live) = self.groups.get_mut(slot as usize).and_then(Option::take) else {
            return internal("a region vanished while its last cell closed");
        };
        self.free_groups.push(slot);
        self.active_groups -= 1;
        Ok(live)
    }

    /// A cell opens. The sweep numbers its cells from zero in the order in which they open.
    pub(crate) fn open(&mut self, id: usize) -> Result<(), CoreError> {
        if id != self.next_id {
            return internal("the cells of the sweep do not open in the order of their numbers");
        }
        self.next_id += 1;
        self.open.insert(
            id,
            OpenCell {
                group: NO_GROUP,
                pos: 0,
            },
        );
        if let Some(keys) = &mut self.finished_keys {
            keys.push(None);
        }
        self.open_sets += 1;
        self.counts.peak_open_regions = self.counts.peak_open_regions.max(self.open_sets);
        Ok(())
    }

    /// Two open cells meet along an edge. `real` says whether some record's class differs
    /// across it.
    pub(crate) fn edge(&mut self, a: usize, b: usize, real: bool) -> Result<(), CoreError> {
        if a == b {
            return internal("an edge of the arrangement does not lie between two open cells");
        }
        let (Some(&ca), Some(&cb)) = (self.open.get(&a), self.open.get(&b)) else {
            return internal("an edge of the arrangement does not lie between two open cells");
        };
        if real {
            self.counts.real_edges += 1;
            // Two cells of one region have every record in one class, so no class can change
            // between them. Cells joined later are checked by whoever lists the edges.
            if ca.group != NO_GROUP && ca.group == cb.group {
                return internal("a record changes class across an edge inside one region");
            }
            return Ok(());
        }
        self.counts.phantom_edges += 1;
        match (ca.group, cb.group) {
            (NO_GROUP, NO_GROUP) => {
                let all_members = if self.finished_keys.is_some() {
                    vec![a, b]
                } else {
                    Vec::new()
                };
                let slot = self.alloc_group(Live {
                    open_members: vec![a, b],
                    all_members,
                    least: a.min(b),
                    tuple: None,
                    area: WideSum::new(),
                    pieces: 0,
                    largest: None,
                    polygons: Vec::new(),
                })?;
                self.open.insert(
                    a,
                    OpenCell {
                        group: slot,
                        pos: 0,
                    },
                );
                self.open.insert(
                    b,
                    OpenCell {
                        group: slot,
                        pos: 1,
                    },
                );
                self.open_sets -= 1;
                Ok(())
            }
            (ga, NO_GROUP) => {
                let track_all = self.finished_keys.is_some();
                let Some(live) = self.groups[ga as usize].as_mut() else {
                    return internal("an open cell belongs to a region that was handed over");
                };
                let pos = live.open_members.len() as u32;
                live.open_members.push(b);
                if track_all {
                    live.all_members.push(b);
                }
                live.least = live.least.min(b);
                self.open.insert(b, OpenCell { group: ga, pos });
                self.open_sets -= 1;
                Ok(())
            }
            (NO_GROUP, gb) => {
                let track_all = self.finished_keys.is_some();
                let Some(live) = self.groups[gb as usize].as_mut() else {
                    return internal("an open cell belongs to a region that was handed over");
                };
                let pos = live.open_members.len() as u32;
                live.open_members.push(a);
                if track_all {
                    live.all_members.push(a);
                }
                live.least = live.least.min(a);
                self.open.insert(a, OpenCell { group: gb, pos });
                self.open_sets -= 1;
                Ok(())
            }
            (ga, gb) if ga == gb => Ok(()),
            (ga, gb) => {
                let len_a = self.groups[ga as usize]
                    .as_ref()
                    .map(|l| l.open_members.len())
                    .ok_or_else(|| {
                        CoreError::Internal(
                            "an open cell belongs to a region that was handed over".to_string(),
                        )
                    })?;
                let len_b = self.groups[gb as usize]
                    .as_ref()
                    .map(|l| l.open_members.len())
                    .ok_or_else(|| {
                        CoreError::Internal(
                            "an open cell belongs to a region that was handed over".to_string(),
                        )
                    })?;
                // Small-to-large merge keeps total open-member rewrites O(W log W).
                let (kept_slot, gone_slot) = if len_a >= len_b { (ga, gb) } else { (gb, ga) };
                let gone = self.free_group(gone_slot)?;
                let track_all = self.finished_keys.is_some();
                let Some(kept) = self.groups[kept_slot as usize].as_mut() else {
                    return internal("an open cell belongs to a region that was handed over");
                };
                let tuple = match (kept.tuple, gone.tuple) {
                    (Some(s), Some(t)) if s != t => {
                        return internal(
                            "no record changes class between two cells with different counts",
                        )
                    }
                    (s, t) => s.or(t),
                };
                kept.tuple = tuple;
                kept.least = kept.least.min(gone.least);
                kept.area.absorb(&gone.area);
                kept.pieces += gone.pieces;
                kept.polygons.extend(gone.polygons);
                kept.largest = match (kept.largest.take(), gone.largest) {
                    (Some(mut p), Some(mut q)) => {
                        Some(if larger_piece(&mut q, &mut p)? { q } else { p })
                    }
                    (p, q) => p.or(q),
                };
                if track_all {
                    kept.all_members.extend(gone.all_members);
                }
                for m in gone.open_members {
                    let pos = kept.open_members.len() as u32;
                    kept.open_members.push(m);
                    self.open.insert(
                        m,
                        OpenCell {
                            group: kept_slot,
                            pos,
                        },
                    );
                }
                self.open_sets -= 1;
                Ok(())
            }
        }
    }

    /// The sweep line leaves a cell. Returns the cell's region if this was its last open cell.
    pub(crate) fn close(
        &mut self,
        piece: Piece,
        tuple: Tuple,
    ) -> Result<Option<ClosedRegion>, CoreError> {
        let id = piece.id;
        let Some(oc) = self.open.remove(&id) else {
            return internal("the sweep closed a cell that is not open");
        };
        if oc.group == NO_GROUP {
            // No edge joined the cell to another, so it is a region by itself, complete now.
            if let Some(keys) = &mut self.finished_keys {
                keys[id] = Some(id);
            }
            self.open_sets -= 1;
            self.counts.regions += 1;
            let mut area = WideSum::new();
            area.add_wide(&piece.cell.area);
            return Ok(Some(ClosedRegion {
                key: id,
                tuple,
                area,
                pieces: 1,
                largest: piece,
                polygons: Vec::new(),
            }));
        }
        let slot = oc.group as usize;
        let finished = {
            let Some(live) = self.groups[slot].as_mut() else {
                return internal("an open cell belongs to a region that was handed over");
            };
            let pos = oc.pos as usize;
            let removed = live.open_members.swap_remove(pos);
            debug_assert_eq!(removed, id);
            if pos < live.open_members.len() {
                let moved_id = live.open_members[pos];
                if let Some(moved_oc) = self.open.get_mut(&moved_id) {
                    moved_oc.pos = oc.pos;
                }
            }
            match live.tuple {
                Some(t) if t != tuple => {
                    return internal("two cells of one region have different counts")
                }
                _ => live.tuple = Some(tuple),
            }
            live.area.add_wide(&piece.cell.area);
            live.pieces += 1;
            live.polygons.push(piece.cell.polygon.clone());
            let mut piece = piece;
            live.largest = Some(match live.largest.take() {
                Some(mut held) => {
                    if larger_piece(&mut piece, &mut held)? {
                        piece
                    } else {
                        held
                    }
                }
                None => piece,
            });
            live.open_members.is_empty()
        };
        if !finished {
            return Ok(None);
        }
        let done = self.free_group(oc.group)?;
        let (Some(tuple), Some(largest)) = (done.tuple, done.largest) else {
            return internal("a region closed with no cell in it");
        };
        if let Some(keys) = &mut self.finished_keys {
            for m in done.all_members {
                keys[m] = Some(done.least);
            }
        }
        self.open_sets -= 1;
        self.counts.regions += 1;
        Ok(Some(ClosedRegion {
            key: done.least,
            tuple,
            area: done.area,
            pieces: done.pieces,
            largest,
            polygons: done.polygons,
        }))
    }

    /// The key of the region a cell ended in. Meaningful once the cell's region is handed over.
    pub(crate) fn region_key(&mut self, id: usize) -> Result<usize, CoreError> {
        if id >= self.next_id {
            return internal("a cell number the sweep never gave out");
        }
        let Some(keys) = &self.finished_keys else {
            return internal("the regions handed over were forgotten");
        };
        match keys.get(id).copied().flatten() {
            Some(key) => Ok(key),
            None => internal("a cell's region was not handed over"),
        }
    }

    /// Stops keeping which region each finished cell ended in. A caller that will not list the
    /// regions calls it, and `region_key` is an error from then on. From this point on, zero
    /// state stays behind the sweep line: memory is strictly bounded by the peak number of
    /// simultaneously open cells.
    pub(crate) fn forget_finished(&mut self) {
        self.finished_keys = None;
        for live in self.groups.iter_mut().flatten() {
            live.all_members = Vec::new();
        }
    }

    /// Every cell has closed and every region has been handed over.
    pub(crate) fn finish(&self) -> Result<(), CoreError> {
        if self.active_groups == 0 && self.open.is_empty() {
            Ok(())
        } else {
            internal("the sweep ended with a region still open")
        }
    }
}

/// Whether `a` is to be preferred to `b` as the largest cell of a region: the greater area, and
/// of two equal areas the lesser witness (resolved lazily if deferred on unlisted cells).
fn larger_piece(a: &mut Piece, b: &mut Piece) -> Result<bool, CoreError> {
    if a.cell.area != b.cell.area {
        return Ok(a.cell.area > b.cell.area);
    }
    a.ensure_witness()?;
    b.ensure_witness()?;
    Ok(a.cell.witness < b.cell.witness)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::poly2d::Polygon;
    use graphula_ir::Rational;

    fn int(n: i128) -> Rational {
        Rational::from_int(n)
    }

    /// The unit square whose lower left corner is `(x, y)`, scaled to `w` wide.
    fn slab(x: i128, y: i128, w: i128) -> Polygon {
        Polygon::rect(int(x), int(x + w), int(y), int(y + 1)).unwrap()
    }

    /// A cell as the selection would hand it over. The tracker reads its area and its witness.
    fn piece(id: usize, polygon: Polygon) -> Piece {
        let area = polygon.wide_area().unwrap();
        Piece {
            id,
            witness_ready: true,
            finalized: true,
            cell: TuneCell2D {
                index: id,
                witness: polygon.centroid().unwrap(),
                polygon,
                area: area.clone(),
                area_fraction: area,
                tp: 0,
                fp: 0,
                tn: 0,
                fn_count: 0,
                unresolved: 0,
                outside_scope: 0,
                precision: None,
                recall: None,
                fpr: None,
                fnr: None,
                accuracy: None,
                f1: None,
                weighted_cost: int(0),
                feasible: true,
            },
        }
    }

    fn tuple(tp: usize) -> Tuple {
        let mut t = Tuple::default();
        t.0[0] = tp;
        t
    }

    fn message<T: std::fmt::Debug>(result: Result<T, CoreError>) -> String {
        match result {
            Err(CoreError::Internal(m)) => m,
            other => panic!("expected an internal error, got {:?}", other.map(|_| ())),
        }
    }

    #[test]
    fn cells_joined_by_phantom_edges_are_one_region() {
        let mut t = RegionTracker::new();
        for id in 0..3 {
            t.open(id).unwrap();
        }
        t.edge(0, 1, false).unwrap();
        t.edge(1, 2, false).unwrap();
        // The region is handed over with its last cell, and not before.
        assert!(t
            .close(piece(0, slab(0, 0, 1)), tuple(4))
            .unwrap()
            .is_none());
        assert!(t
            .close(piece(2, slab(2, 0, 3)), tuple(4))
            .unwrap()
            .is_none());
        let region = t.close(piece(1, slab(1, 0, 1)), tuple(4)).unwrap().unwrap();
        assert_eq!(region.key, 0);
        assert_eq!(region.pieces, 3);
        assert_eq!(region.tuple, tuple(4));
        assert_eq!(region.area.total(), int(5));
        // The cell three wide is the largest.
        assert_eq!(region.largest.id, 2);
        assert_eq!(region.largest.cell.area, int(3));
        t.finish().unwrap();
        assert_eq!(t.counts.regions, 1);
        assert_eq!(t.counts.phantom_edges, 2);
        assert_eq!(t.counts.real_edges, 0);
        for id in 0..3 {
            assert_eq!(t.region_key(id).unwrap(), 0);
        }
    }

    #[test]
    fn a_cell_no_edge_joined_is_handed_over_and_leaves_no_record() {
        let mut t = RegionTracker::new();
        // One cell at a time, each closed before the next opens, with a real edge or none.
        for id in 0..5 {
            t.open(id).unwrap();
            assert_eq!(t.active_groups, 0);
            let region = t
                .close(piece(id, slab(id as i128, 0, 2)), tuple(id))
                .unwrap()
                .unwrap();
            assert_eq!((region.key, region.pieces), (id, 1));
            assert_eq!(region.tuple, tuple(id));
            assert_eq!(region.area.total(), int(2));
            assert_eq!(region.largest.id, id);
            assert_eq!(t.active_groups, 0);
            assert_eq!(t.region_key(id).unwrap(), id);
        }
        assert_eq!(t.counts.regions, 5);
        assert_eq!(t.counts.peak_open_regions, 1);
        // Two cells that a real edge keeps apart need no record either.
        t.open(5).unwrap();
        t.open(6).unwrap();
        t.edge(5, 6, true).unwrap();
        assert_eq!(t.active_groups, 0);
        assert_eq!(t.counts.peak_open_regions, 2);
        t.close(piece(6, slab(6, 0, 1)), tuple(0)).unwrap().unwrap();
        t.close(piece(5, slab(5, 0, 1)), tuple(0)).unwrap().unwrap();
        t.finish().unwrap();
        assert_eq!(t.counts.regions, 7);
    }

    #[test]
    fn the_most_sets_open_at_once_counts_a_join_and_a_handover_as_one_set_fewer() {
        let mut t = RegionTracker::new();
        for id in 0..3 {
            t.open(id).unwrap();
        }
        assert_eq!(t.counts.peak_open_regions, 3);
        // A join leaves two sets, so a fourth cell makes three again and a fifth makes four.
        t.edge(0, 1, false).unwrap();
        t.open(3).unwrap();
        assert_eq!(t.counts.peak_open_regions, 3);
        t.open(4).unwrap();
        assert_eq!(t.counts.peak_open_regions, 4);
        // A cell that is a region by itself is handed over: three sets, and a sixth cell makes
        // four. A joined region that is handed over counts the same way.
        t.close(piece(4, slab(4, 0, 1)), tuple(0)).unwrap().unwrap();
        t.open(5).unwrap();
        assert_eq!(t.counts.peak_open_regions, 4);
        assert!(t
            .close(piece(0, slab(0, 0, 1)), tuple(1))
            .unwrap()
            .is_none());
        t.close(piece(1, slab(1, 0, 1)), tuple(1)).unwrap().unwrap();
        t.open(6).unwrap();
        assert_eq!(t.counts.peak_open_regions, 4);
        t.open(7).unwrap();
        assert_eq!(t.counts.peak_open_regions, 5);
        // A sweep that stops here has cells open.
        assert_eq!(
            message(t.finish()),
            "the sweep ended with a region still open"
        );
    }

    #[test]
    fn a_closed_cell_stays_closed_when_its_path_in_the_forest_is_shortened() {
        // Cells 0 and 1 are joined, then 3 and 4, then the two pairs, so that cell 4 hangs two
        // steps below the representative. Closing it shortens its path, which rewrites its
        // entry, and the entry must still say that the cell is closed.
        let mut t = RegionTracker::new();
        for id in 0..5 {
            t.open(id).unwrap();
        }
        t.edge(0, 1, false).unwrap();
        t.edge(3, 4, false).unwrap();
        t.edge(1, 4, false).unwrap();
        assert!(t
            .close(piece(4, slab(4, 0, 1)), tuple(0))
            .unwrap()
            .is_none());
        assert_eq!(
            message(t.close(piece(4, slab(4, 0, 1)), tuple(0))),
            "the sweep closed a cell that is not open"
        );
        assert_eq!(
            message(t.edge(2, 4, true)),
            "an edge of the arrangement does not lie between two open cells"
        );
        for id in [0, 1, 3] {
            t.close(piece(id, slab(id as i128, 0, 1)), tuple(0))
                .unwrap();
        }
        t.close(piece(2, slab(2, 0, 1)), tuple(0)).unwrap().unwrap();
        t.finish().unwrap();
        assert_eq!(t.counts.regions, 2);
        for id in [0, 1, 3, 4] {
            assert_eq!(t.region_key(id).unwrap(), 0);
        }
    }

    #[test]
    fn a_real_edge_keeps_two_regions_apart() {
        let mut t = RegionTracker::new();
        t.open(0).unwrap();
        t.open(1).unwrap();
        t.edge(0, 1, true).unwrap();
        assert_eq!(t.counts.peak_open_regions, 2);
        let first = t.close(piece(1, slab(1, 0, 1)), tuple(1)).unwrap().unwrap();
        let second = t.close(piece(0, slab(0, 0, 1)), tuple(2)).unwrap().unwrap();
        assert_eq!((first.key, second.key), (1, 0));
        assert_eq!((first.pieces, second.pieces), (1, 1));
        t.finish().unwrap();
        assert_eq!(t.counts.regions, 2);
        assert_eq!(t.counts.real_edges, 1);
    }

    #[test]
    fn a_region_handed_over_is_not_reopened_by_later_cells() {
        let mut t = RegionTracker::new();
        t.open(0).unwrap();
        let first = t.close(piece(0, slab(0, 0, 1)), tuple(1)).unwrap().unwrap();
        assert_eq!(first.key, 0);
        t.open(1).unwrap();
        // An edge to a closed cell is not an edge between two open cells.
        assert_eq!(
            message(t.edge(0, 1, false)),
            "an edge of the arrangement does not lie between two open cells"
        );
    }

    #[test]
    fn of_two_cells_of_equal_area_the_lesser_witness_is_kept() {
        for order in [[0, 1], [1, 0]] {
            let mut t = RegionTracker::new();
            t.open(0).unwrap();
            t.open(1).unwrap();
            t.edge(0, 1, false).unwrap();
            let polygons = [slab(5, 0, 1), slab(2, 0, 1)];
            let mut done = None;
            for id in order {
                done = t.close(piece(id, polygons[id].clone()), tuple(0)).unwrap();
            }
            // Cell 1 lies to the left of cell 0, so its witness is the lesser.
            assert_eq!(done.unwrap().largest.id, 1, "closing order {:?}", order);
        }
        // Verify identical tie-breaking when unlisted cells defer witness computation.
        for order in [[0, 1], [1, 0]] {
            let mut t = RegionTracker::new();
            t.open(0).unwrap();
            t.open(1).unwrap();
            t.edge(0, 1, false).unwrap();
            let polygons = [slab(5, 0, 1), slab(2, 0, 1)];
            let mut done = None;
            for id in order {
                let mut p = piece(id, polygons[id].clone());
                p.cell.witness = crate::poly2d::Point2D {
                    x: int(0),
                    y: int(0),
                };
                p.witness_ready = false;
                done = t.close(p, tuple(0)).unwrap();
            }
            let largest = done.unwrap().largest;
            assert_eq!(largest.id, 1, "lazy closing order {:?}", order);
            assert!(largest.witness_ready);
            assert_eq!(largest.cell.witness, polygons[1].centroid().unwrap());
        }
    }

    #[test]
    fn regions_that_join_after_some_cells_closed_add_their_areas() {
        // Cells 0 and 1 are joined late, after a neighbor of each has closed, so two regions
        // that each hold an area and a largest cell become one. The edge is given both ways
        // round, so that the region whose record is kept is once the one with the larger cell
        // and once the other.
        for (a, b) in [(0, 1), (1, 0)] {
            let mut t = RegionTracker::new();
            for id in 0..4 {
                t.open(id).unwrap();
            }
            t.edge(0, 2, false).unwrap();
            t.edge(1, 3, false).unwrap();
            assert!(t
                .close(piece(2, slab(0, 0, 2)), tuple(7))
                .unwrap()
                .is_none());
            assert!(t
                .close(piece(3, slab(4, 0, 1)), tuple(7))
                .unwrap()
                .is_none());
            t.edge(a, b, false).unwrap();
            assert!(t
                .close(piece(0, slab(2, 0, 1)), tuple(7))
                .unwrap()
                .is_none());
            let region = t.close(piece(1, slab(3, 0, 1)), tuple(7)).unwrap().unwrap();
            assert_eq!(region.pieces, 4, "edge {} to {}", a, b);
            assert_eq!(region.area.total(), int(5), "edge {} to {}", a, b);
            // Cell 2 is two wide, and every other cell is one wide.
            assert_eq!(region.largest.id, 2, "edge {} to {}", a, b);
            assert_eq!(region.key, 0, "edge {} to {}", a, b);
            t.finish().unwrap();
        }
    }

    #[test]
    fn a_real_edge_inside_one_region_is_an_error() {
        let mut t = RegionTracker::new();
        t.open(0).unwrap();
        t.open(1).unwrap();
        t.edge(0, 1, false).unwrap();
        assert_eq!(
            message(t.edge(0, 1, true)),
            "a record changes class across an edge inside one region"
        );
    }

    #[test]
    fn two_cells_of_one_region_with_different_counts_are_an_error() {
        let mut t = RegionTracker::new();
        t.open(0).unwrap();
        t.open(1).unwrap();
        t.edge(0, 1, false).unwrap();
        t.close(piece(0, slab(0, 0, 1)), tuple(1)).unwrap();
        assert_eq!(
            message(t.close(piece(1, slab(1, 0, 1)), tuple(2))),
            "two cells of one region have different counts"
        );

        // The same, found when two regions that already hold a closed cell each are joined.
        let mut t = RegionTracker::new();
        for id in 0..4 {
            t.open(id).unwrap();
        }
        t.edge(0, 2, false).unwrap();
        t.edge(1, 3, false).unwrap();
        t.close(piece(2, slab(0, 0, 1)), tuple(1)).unwrap();
        t.close(piece(3, slab(1, 0, 1)), tuple(2)).unwrap();
        assert_eq!(
            message(t.edge(0, 1, false)),
            "no record changes class between two cells with different counts"
        );
    }

    #[test]
    fn cells_that_open_out_of_order_or_close_twice_are_an_error() {
        let mut t = RegionTracker::new();
        assert_eq!(
            message(t.open(1)),
            "the cells of the sweep do not open in the order of their numbers"
        );
        t.open(0).unwrap();
        t.close(piece(0, slab(0, 0, 1)), tuple(0)).unwrap();
        assert_eq!(
            message(t.close(piece(0, slab(0, 0, 1)), tuple(0))),
            "the sweep closed a cell that is not open"
        );
    }

    #[test]
    fn a_tracker_told_to_forget_no_longer_says_where_a_cell_ended() {
        let mut t = RegionTracker::new();
        t.open(0).unwrap();
        t.close(piece(0, slab(0, 0, 1)), tuple(0)).unwrap();
        assert_eq!(t.region_key(0).unwrap(), 0);
        t.forget_finished();
        assert_eq!(
            message(t.region_key(0)),
            "the regions handed over were forgotten"
        );
        // It goes on finding regions all the same.
        t.open(1).unwrap();
        assert_eq!(
            t.close(piece(1, slab(1, 0, 1)), tuple(0))
                .unwrap()
                .unwrap()
                .key,
            1
        );
        t.finish().unwrap();
    }

    #[test]
    fn a_sweep_that_ends_with_an_open_cell_is_an_error() {
        let mut t = RegionTracker::new();
        t.open(0).unwrap();
        assert_eq!(
            message(t.finish()),
            "the sweep ended with a region still open"
        );
    }

    #[test]
    fn state_behind_the_sweep_line_stays_bounded_by_peak_open_cells() {
        // M12 §3.6: after calling forget_finished(), open & close 20,000 cells in a sliding
        // window of width 16 (mixing singletons, phantom merges, and real edges). Total allocated
        // tracker slots must stay bounded by the peak open window — zero growth with total cells.
        const WINDOW: usize = 16;
        const TOTAL: usize = 20_000;
        let mut t = RegionTracker::new();
        t.forget_finished();
        let poly = slab(0, 0, 1);

        let mut cap_after_warmup: Option<(usize, usize, usize)> = None;
        let mut cap_before_drain: Option<(usize, usize, usize)> = None;
        for id in 0..TOTAL {
            t.open(id).unwrap();
            if id >= 1 && (id % 4 == 1 || id % 4 == 3) {
                t.edge(id - 1, id, false).unwrap();
            }
            // Also merge two already-joined 2-cell groups so small-to-large merging recycles slots.
            if id >= 3 && id % 4 == 3 {
                t.edge(id - 2, id - 1, false).unwrap();
            } else if id >= 4 && id % 4 == 0 {
                t.edge(id - 1, id, true).unwrap();
            }
            if id + 1 >= WINDOW {
                let closing = id + 1 - WINDOW;
                t.close(piece(closing, poly.clone()), tuple(closing / 4))
                    .unwrap();
            }
            if id == 200 {
                cap_after_warmup = Some((
                    t.open.capacity(),
                    t.groups.capacity(),
                    t.free_groups.capacity(),
                ));
            }
            if id + 1 == TOTAL {
                cap_before_drain = Some((
                    t.open.capacity(),
                    t.groups.capacity(),
                    t.free_groups.capacity(),
                ));
            }
        }
        for closing in (TOTAL + 1 - WINDOW)..TOTAL {
            t.close(piece(closing, poly.clone()), tuple(closing / 4))
                .unwrap();
        }
        t.finish().unwrap();

        let (open_w, groups_w, free_w) = cap_after_warmup.unwrap();
        let (open_end, groups_end, free_end) = cap_before_drain.unwrap();
        assert!(t.finished_keys.is_none());
        assert_eq!(t.open.len(), 0);
        assert_eq!(t.active_groups, 0);
        assert!(
            open_end <= open_w.max(4 * WINDOW) && t.open.capacity() <= 4 * WINDOW,
            "open map grew beyond O(peak_open_cells): warmup={}, end={}, final={}",
            open_w,
            open_end,
            t.open.capacity()
        );
        assert_eq!((groups_end, free_end), (groups_w, free_w));
        assert_eq!(t.groups.capacity(), groups_w);
        assert!(t.free_groups.capacity() <= groups_w);
        assert!(t.groups.len() <= WINDOW, "groups={}", t.groups.len());
    }
}
