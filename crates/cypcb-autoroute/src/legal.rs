//! A router that never lays copper nearer another net than the rules allow.
//!
//! The other strategies let nets share copper at a price and take the overlap
//! out at the end. This one asks the clearance question before it lays a
//! piece: a connection that does not fit stays open, and is reported open.
//!
//! - **The grid holds real distances.** A cell is shut to a track when the
//!   copper beside it is nearer its centre than the clearance and half the
//!   track. The distance is grown so that no step between two open cells comes
//!   nearer either, see [`Canvas::track_reach`]. Vias have a grid of their own.
//! - **Rip-up and repair.** A connection with no way through is searched again
//!   with the copper laid so far passable at a price. What it crosses is taken
//!   up and goes back in the queue. The price of a place rises each time it is
//!   fought over, and the best board seen is the one kept.
//! - **The work is counted in cells, not seconds,** so a board routes the same
//!   on every machine.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};

use cypcb_core::{Nm, Point};
use cypcb_drc::rules::clearance::segment_distance;
use cypcb_drc::rules::NetPad;
use cypcb_drc::DesignRules;
use cypcb_router::types::{RouteSegment, RoutingResult, ViaPlacement};
use cypcb_rules::constraints::DesignConstraints;
use cypcb_rules::RoutingRuleSet;
use cypcb_world::components::BoardEdge;
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::{BoardWorld, Layer, NetId};

use crate::edge_guard::EdgeGuard;
use crate::grid::{drilled_spans, index_to_layer};
use crate::orchestrator::extract_every_pad;
use crate::pathfinder_v2::copper_of_the_board;
use crate::postprocess::{keeps_clear, Surroundings};
use crate::strategy::RoutingStrategy;
use crate::via_optimizer::BoardObstacles;
use crate::AutorouteConfig;

mod poured;

use poured::Poured;

/// Routes one connection at a time and never breaks a clearance.
pub struct LegalStrategy;

/// Asked for no net, a rule set answers with what the build asks of every net.
/// Net 0 is the first one of the design, with a class of its own.
const NO_NET: u32 = u32::MAX;

/// The cell of the search grid, when the configuration names none.
const CELL_NM: i64 = 100_000;
/// The most cells, layers counted, the search grid may have.
const NODE_BUDGET: i64 = 16_000_000;
/// And the most memory it may take, in bytes. Each width and clearance the
/// design uses has a canvas of its own.
const MEMORY_BUDGET: i128 = 2_000_000_000;
/// The most cells one routing may look at.
const WORK_BUDGET: u64 = 160_000_000;
/// How often the pours are filled again and what they lost is joined, and the
/// work after which that stops.
const MENDS: usize = 6;
const MEND_BUDGET: u64 = WORK_BUDGET + WORK_BUDGET / 2;
/// The cost of one straight step, and of one diagonal one.
const STRAIGHT: u32 = 10;
const DIAGONAL: u32 = 14;
/// The cost of an eighth of a turn.
const TURN: u32 = 4;
/// The length of track a via is worth, nm.
const VIA_WORTH_NM: i64 = 1_500_000;
/// The price of one cell of another net's copper, in straight steps.
const CROSSING: u32 = 6;

/// How often a connection is looked for before it is given up.
const LOOKS: usize = 4;

const FREE: u32 = u32::MAX;
const SHUT: u32 = u32::MAX - 1;
const NOWHERE: u32 = u32::MAX;
const WAYS: [(i32, i32); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];

/// The copper laid over a cell: how many pieces, and the sum of their nets'
/// marks. All are one net's when the sum is that many of its mark.
#[derive(Clone, Copy, Default)]
struct Laid {
    sum: u32,
    count: u32,
}

impl Laid {
    fn only(self, mark: u32) -> bool {
        self.sum == mark.wrapping_mul(self.count)
    }
}

/// A net's number in the sums of [`Laid`].
fn mark_of(net: u32) -> u32 {
    net.wrapping_add(1).wrapping_mul(0x9E37_79B1) | 1
}

/// Where a piece of one radius may lie: the copper that never moves, and what
/// was laid over it.
struct Canvas {
    /// Half the width of what is being placed, nm.
    half: i64,
    /// What its net keeps from every other, nm.
    clearance: i64,
    /// For each cell, who may use it: every net, one, or none.
    holder: Vec<u32>,
    laid: Vec<Laid>,
}

impl Canvas {
    fn new((half, clearance): (i64, i64), nodes: usize) -> Self {
        Canvas {
            half,
            clearance,
            holder: vec![FREE; nodes],
            laid: vec![Laid::default(); nodes],
        }
    }

    fn give(&mut self, node: usize, net: u32) {
        let holder = &mut self.holder[node];
        *holder = match *holder {
            // Copper on no net is another net's to every net.
            _ if net >= SHUT => SHUT,
            FREE => net,
            same if same == net => same,
            _ => SHUT,
        };
    }

    /// Whether copper of `net` may lie here whatever is taken up first.
    fn possible(&self, node: usize, net: u32) -> bool {
        self.holder[node] == FREE || self.holder[node] == net
    }
}

/// The cells of the board.
#[derive(Clone, Copy)]
struct Cells {
    step: i64,
    width: i32,
    height: i32,
    layers: usize,
}

impl Cells {
    fn plane(&self) -> usize {
        self.width as usize * self.height as usize
    }

    fn at(&self, cell: usize) -> [i64; 2] {
        let width = self.width as usize;
        [
            (cell % width) as i64 * self.step,
            (cell / width) as i64 * self.step,
        ]
    }

    /// The columns and rows whose centres are within `lo..=hi`.
    fn within(&self, lo: [i64; 2], hi: [i64; 2]) -> ([i32; 2], [i32; 2]) {
        let first = |v: i64| v.div_euclid(self.step) + i64::from(v.rem_euclid(self.step) != 0);
        let last = |v: i64| v.div_euclid(self.step);
        (
            [
                first(lo[0]).clamp(0, i64::from(self.width)) as i32,
                first(lo[1]).clamp(0, i64::from(self.height)) as i32,
            ],
            [
                last(hi[0]).clamp(-1, i64::from(self.width) - 1) as i32,
                last(hi[1]).clamp(-1, i64::from(self.height) - 1) as i32,
            ],
        )
    }

    /// Every cell nearer than `reach` to the line from `a` to `b`.
    fn near_line(&self, a: [i64; 2], b: [i64; 2], reach: i64, mut each: impl FnMut(usize)) {
        let (lo, hi) = self.within(
            [a[0].min(b[0]) - reach, a[1].min(b[1]) - reach],
            [a[0].max(b[0]) + reach, a[1].max(b[1]) + reach],
        );
        let (ax, ay) = (a[0] as f64, a[1] as f64);
        let (dx, dy) = ((b[0] - a[0]) as f64, (b[1] - a[1]) as f64);
        let (length, reach) = (dx.hypot(dy), reach as f64);
        for row in lo[1]..=hi[1] {
            let y = row as f64 * self.step as f64 - ay;
            // What the row cuts out of the two round ends and of the band
            // between them. The whole is convex, so it is one stretch.
            let (mut from, mut to) = (f64::MAX, f64::MIN);
            for (cx, cy) in [(0.0, 0.0), (dx, dy)] {
                let left = reach * reach - (y - cy) * (y - cy);
                if left > 0.0 {
                    from = from.min(cx - left.sqrt());
                    to = to.max(cx + left.sqrt());
                }
            }
            if length > 0.0 {
                let (ux, uy) = (dx / length, dy / length);
                let cut = |slope: f64, add: f64, low: f64, high: f64| {
                    if slope.abs() < 1e-12 {
                        return if add >= low && add <= high {
                            (f64::MIN, f64::MAX)
                        } else {
                            (f64::MAX, f64::MIN)
                        };
                    }
                    let ends = ((low - add) / slope, (high - add) / slope);
                    (ends.0.min(ends.1), ends.0.max(ends.1))
                };
                let along = cut(ux, y * uy, 0.0, length);
                let across = cut(-uy, y * ux, -reach, reach);
                let band = (along.0.max(across.0), along.1.min(across.1));
                if band.0 < band.1 {
                    from = from.min(band.0);
                    to = to.max(band.1);
                }
            }
            if from > to {
                continue;
            }
            let step = self.step as f64;
            let first = (((from + ax) / step).ceil() as i32).max(lo[0]);
            let last = (((to + ax) / step).floor() as i32).min(hi[0]);
            for column in first..=last {
                each((row * self.width + column) as usize);
            }
        }
    }
}

/// A laid connection: the cells it runs through, the straight pieces of it and
/// the places it changes layer.
#[derive(Clone)]
struct Path {
    /// Layer times the plane, plus the cell, in order. A via adds the cell on
    /// every layer its barrel has copper on.
    nodes: Vec<u32>,
    runs: Vec<Run>,
    vias: Vec<Drop>,
}

#[derive(Clone, Copy)]
struct Run {
    layer: usize,
    from: [i64; 2],
    to: [i64; 2],
}

#[derive(Clone, Copy)]
struct Drop {
    at: [i64; 2],
    span: (Layer, Layer),
    mask: u32,
}

/// The copper of a net that was on the board before: one pad, or several
/// joined by tracks in the file.
struct Terminal {
    nodes: Vec<u32>,
    places: Vec<[i64; 2]>,
}

struct Net {
    id: NetId,
    /// Which terminals the pads, the edge and the copper of the file cut off
    /// from the rest: those with one number can reach each other and no other.
    sealed: Vec<usize>,
    mark: u32,
    /// Which track canvas it is laid on.
    class: usize,
    /// And which via canvas.
    via_class: usize,
    width: Nm,
    /// What it keeps from other nets. Two nets keep the larger of theirs.
    clearance: i64,
    terminals: Vec<Terminal>,
    paths: Vec<Path>,
    /// The pieces its pours are in, as [`Poured::refill`] found them last.
    fills: Vec<u32>,
    /// Which terminals stand in which of them.
    joined: Vec<(usize, u32)>,
    /// Pieces of its pours that copper of the file joins, a stitching via say.
    bridged: Vec<(u32, u32)>,
}

impl Net {
    /// The pieces the net is in: for each terminal, each path and each piece
    /// of its pours its piece, and how many pieces hold a terminal.
    fn pieces(&self, poured: &Poured) -> (Vec<usize>, usize) {
        let laid = self.terminals.len() + self.paths.len();
        let mut parent: Vec<usize> = (0..laid + self.fills.len()).collect();
        fn root(parent: &mut [usize], mut at: usize) -> usize {
            while parent[at] != at {
                parent[at] = parent[parent[at]];
                at = parent[at];
            }
            at
        }
        let mut owner: HashMap<u32, usize> = HashMap::new();
        let groups = self
            .terminals
            .iter()
            .map(|t| &t.nodes)
            .chain(self.paths.iter().map(|p| &p.nodes));
        for (index, nodes) in groups.enumerate() {
            for node in nodes {
                let other = *owner.entry(*node).or_insert(index);
                let (a, b) = (root(&mut parent, index), root(&mut parent, other));
                // The lower index stays the root, so a piece with a terminal
                // is named by one.
                parent[a.max(b)] = a.min(b);
                let Some(fill) = self.fill_at(poured, *node) else {
                    continue;
                };
                let (a, b) = (root(&mut parent, index), root(&mut parent, laid + fill));
                parent[a.max(b)] = a.min(b);
            }
        }
        let at = |fill: &u32| self.fills.binary_search(fill).ok().map(|f| laid + f);
        let joined = self
            .joined
            .iter()
            .map(|(terminal, f)| (Some(*terminal), at(f)));
        let bridged = self.bridged.iter().map(|(f, g)| (at(f), at(g)));
        for pair in joined.chain(bridged) {
            if let (Some(a), Some(b)) = pair {
                let (a, b) = (root(&mut parent, a), root(&mut parent, b));
                parent[a.max(b)] = a.min(b);
            }
        }
        let piece: Vec<usize> = (0..parent.len()).map(|i| root(&mut parent, i)).collect();
        let count = (0..self.terminals.len())
            .filter(|i| piece[*i] == *i)
            .count();
        (piece, count)
    }

    /// Which piece of the net's own pours a cell is in.
    fn fill_at(&self, poured: &Poured, node: u32) -> Option<usize> {
        if self.fills.is_empty() {
            return None;
        }
        self.fills.binary_search(&poured.piece_at(node)?).ok()
    }

    fn open(&self, poured: &Poured) -> usize {
        self.pieces(poured).1.saturating_sub(1)
    }

    /// How many connections no routing can close.
    fn hopeless(&self) -> usize {
        let mut groups = self.sealed.clone();
        groups.sort_unstable();
        groups.dedup();
        groups.len() - 1
    }
}

#[derive(Clone, Copy, Default)]
struct Node {
    /// The search that wrote it.
    search: u32,
    cost: u32,
    parent: u32,
    way: u8,
    done: bool,
}

struct Distances {
    via_half: i64,
    drill_half: i64,
    hole_to_hole: i64,
}

struct Board {
    cells: Cells,
    tracks: Vec<Canvas>,
    vias: Vec<Canvas>,
    /// Where the copper of the pours may be, one for each width and clearance.
    fills: Vec<Canvas>,
    /// Cells too near a hole that was drilled before, whatever its net.
    no_hole: Vec<bool>,
    /// Holes drilled by this routing.
    holes: Vec<Laid>,
    /// How often a cell was fought over.
    history: Vec<u16>,
    /// For each step from one layer to another, the via the build drills.
    spans: Vec<((Layer, Layer), u32)>,
    far: Distances,
    nodes: Vec<Node>,
    search: u32,
    /// The search that made a cell a goal.
    goal: Vec<u32>,
    /// The columns and rows the goals of this search are in.
    goals: ([i32; 2], [i32; 2]),
    work: u64,
    via_cost: u32,
    /// Where the search had a way drill first and refused it a second hole for
    /// being too near that one.
    refused: Vec<usize>,
    /// Cells no via may stand on until the connection at hand is settled.
    banned: HashSet<usize>,
}

impl Board {
    /// The distance a track's centre keeps from copper of half width `other`.
    ///
    /// Two cells that each keep `reach` from a point are a step apart, and the
    /// line between them passes it nearer than either. Grown to the side of a
    /// right triangle over half the longest step, the line keeps `reach` too.
    fn track_reach(&self, half: i64, other: i64, clearance: i64) -> i64 {
        grown(half + other + clearance, self.cells.step)
    }

    fn via_reach(&self, other: i64, clearance: i64) -> i64 {
        self.far.via_half + other + clearance + 1
    }

    fn hole_reach(&self) -> i64 {
        2 * self.far.drill_half + self.far.hole_to_hole + 1
    }

    /// Put `path` of a net down, or take it up again.
    fn stamp(&mut self, path: &Path, mark: u32, (half, clearance): (i64, i64), down: bool) {
        let cells = self.cells;
        let plane = cells.plane();
        let change = |laid: &mut Laid| {
            if down {
                laid.sum = laid.sum.wrapping_add(mark);
                laid.count += 1;
            } else {
                laid.sum = laid.sum.wrapping_sub(mark);
                laid.count -= 1;
            }
        };
        let (via_half, hole_reach, step) = (self.far.via_half, self.hole_reach(), cells.step);
        let tracks = self.tracks.iter_mut().chain(self.fills.iter_mut());
        let tracks = tracks.map(|canvas| (canvas, false));
        for (canvas, is_via) in tracks.chain(self.vias.iter_mut().map(|canvas| (canvas, true))) {
            let reach = |other: i64| {
                let reach = canvas.half + other + canvas.clearance.max(clearance);
                if is_via {
                    reach + 1
                } else {
                    grown(reach, step)
                }
            };
            let (of_track, of_via) = (reach(half), reach(via_half));
            let laid = &mut canvas.laid;
            for run in &path.runs {
                cells.near_line(run.from, run.to, of_track, |cell| {
                    change(&mut laid[run.layer * plane + cell])
                });
            }
            for via in &path.vias {
                for layer in (0..cells.layers).filter(|l| via.mask & (1 << l) != 0) {
                    cells.near_line(via.at, via.at, of_via, |cell| {
                        change(&mut laid[layer * plane + cell])
                    });
                }
            }
        }
        for via in &path.vias {
            cells.near_line(via.at, via.at, hole_reach, |cell| {
                change(&mut self.holes[cell])
            });
        }
    }

    /// What a via of the net costs here, from one layer to another: nothing
    /// more than its own price where it fits, the price of what it crosses
    /// where `crossing` is given, and `None` where it can never be.
    fn via_price(&self, cell: usize, mask: u32, net: &Net, crossing: Option<u32>) -> Option<u32> {
        if self.no_hole[cell] || self.banned.contains(&cell) {
            return None;
        }
        let (plane, mark, canvas) = (self.cells.plane(), net.mark, &self.vias[net.via_class]);
        let mut price = 0;
        let holes = self.holes[cell];
        if holes.count > 0 {
            // A hole of the net itself is in the way for good.
            if holes.only(mark) {
                return None;
            }
            price += 4 * crossing?;
        }
        for layer in (0..self.cells.layers).filter(|l| mask & (1 << l) != 0) {
            let node = layer * plane + cell;
            if !canvas.possible(node, net.id.id()) {
                return None;
            }
            if !canvas.laid[node].only(mark) {
                price += 4 * crossing? + STRAIGHT * u32::from(self.history[node]);
            }
        }
        Some(price)
    }

    /// The cell where the way to `node` changed layer, when that is too near to
    /// drill again.
    fn drilled_just_before(&self, node: u32) -> Option<usize> {
        let plane = self.cells.plane();
        let here = self.cells.at(node as usize % plane);
        let reach = self.hole_reach();
        let mut at = node;
        // A step covers at least half a cell of every reach, so this many
        // steps back no via can be near enough along a way that only turns
        // by a right angle at most.
        for _ in 0..4 * (reach / self.cells.step + 1) {
            let parent = self.nodes[at as usize].parent;
            if parent == NOWHERE {
                return None;
            }
            if parent as usize / plane != at as usize / plane {
                let there = self.cells.at(at as usize % plane);
                let near = segment_distance(here, here, there, there) < reach;
                return near.then_some(at as usize % plane);
            }
            at = parent;
        }
        None
    }

    /// The cheapest way from any of `from` to a cell marked as a goal of this
    /// search. With `crossing`, other nets' laid copper is passable at that
    /// price a cell.
    fn find(&mut self, net: &Net, from: &[u32], crossing: Option<u32>) -> Option<Vec<u32>> {
        let (id, mark, class) = (net.id.id(), net.mark, net.class);
        self.refused.clear();
        let cells = self.cells;
        let (plane, width) = (cells.plane(), cells.width);
        let search = self.search;
        // The box round the goals, for the estimate of what is left.
        let (lo, hi) = self.goals;
        if lo[0] > hi[0] {
            // No cell a track may end on is left at any of the other pads.
            return None;
        }
        let left = |x: i32, y: i32| {
            let dx = (lo[0] - x).max(x - hi[0]).max(0) as u32;
            let dy = (lo[1] - y).max(y - hi[1]).max(0) as u32;
            STRAIGHT * dx.max(dy) + (DIAGONAL - STRAIGHT) * dx.min(dy)
        };

        let mut open: BinaryHeap<Reverse<u64>> = BinaryHeap::new();
        let entry = |estimate: u32, node: u32| Reverse(u64::from(estimate) << 32 | u64::from(node));
        for &node in from {
            let canvas = &self.tracks[class];
            let at = node as usize;
            if !canvas.possible(at, id) || (crossing.is_none() && !canvas.laid[at].only(mark)) {
                continue;
            }
            let cell = (at % plane) as i32;
            self.nodes[at] = Node {
                search,
                cost: 0,
                parent: NOWHERE,
                way: 8,
                done: false,
            };
            open.push(entry(left(cell % width, cell / width), node));
        }

        while let Some(Reverse(next)) = open.pop() {
            let node = next as u32;
            let at = node as usize;
            if self.nodes[at].done {
                continue;
            }
            self.nodes[at].done = true;
            self.work += 1;
            if self.goal[at] == search {
                let mut way = vec![node];
                let mut back = self.nodes[at].parent;
                while back != NOWHERE {
                    way.push(back);
                    back = self.nodes[back as usize].parent;
                }
                way.reverse();
                return Some(way);
            }
            let here = self.nodes[at];
            let (layer, cell) = (at / plane, at % plane);
            let (x, y) = (cell as i32 % width, cell as i32 / width);
            for (way, (dx, dy)) in WAYS.iter().enumerate() {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= width || ny >= cells.height {
                    continue;
                }
                let turn = if here.way < 8 {
                    let apart = (way as i32 - i32::from(here.way)).rem_euclid(8);
                    apart.min(8 - apart) as u32
                } else {
                    0
                };
                if turn > 2 {
                    continue;
                }
                let to = layer * plane + (ny * width + nx) as usize;
                if self.nodes[to].search == search && self.nodes[to].done {
                    continue;
                }
                let canvas = &self.tracks[class];
                if !canvas.possible(to, id) {
                    continue;
                }
                let mut cost =
                    here.cost + if way % 2 == 0 { STRAIGHT } else { DIAGONAL } + TURN * turn;
                if !canvas.laid[to].only(mark) {
                    let Some(price) = crossing else { continue };
                    cost += price + STRAIGHT * u32::from(self.history[to]);
                }
                if self.nodes[to].search != search || cost < self.nodes[to].cost {
                    self.nodes[to] = Node {
                        search,
                        cost,
                        parent: node,
                        way: way as u8,
                        done: false,
                    };
                    open.push(entry(cost + left(nx, ny), to as u32));
                }
            }
            // Most builds drill one span, so its price is asked once.
            let mut asked: Option<(u32, Option<u32>)> = None;
            for other in (0..cells.layers).filter(|l| *l != layer) {
                let to = other * plane + cell;
                if self.nodes[to].search == search && self.nodes[to].done {
                    continue;
                }
                if !self.tracks[class].possible(to, id) {
                    continue;
                }
                let mask = self.spans[layer * cells.layers + other].1;
                let price = match asked {
                    Some((of, price)) if of == mask => price,
                    _ => {
                        let mut price = self.via_price(cell, mask, net, crossing);
                        if price.is_some() {
                            if let Some(first) = self.drilled_just_before(node) {
                                self.refused.push(first);
                                price = None;
                            }
                        }
                        asked = Some((mask, price));
                        price
                    }
                };
                let Some(price) = price else { continue };
                let cost = here.cost + self.via_cost + price;
                if self.nodes[to].search != search || cost < self.nodes[to].cost {
                    self.nodes[to] = Node {
                        search,
                        cost,
                        parent: node,
                        way: 8,
                        done: false,
                    };
                    open.push(entry(cost + left(x, y), to as u32));
                }
            }
        }
        None
    }

    /// The straight pieces and the vias of a way through the cells.
    fn path(&self, way: &[u32]) -> Path {
        let plane = self.cells.plane();
        let split = |node: u32| (node as usize / plane, node as usize % plane);
        let mut path = Path {
            nodes: way.to_vec(),
            runs: Vec::new(),
            vias: Vec::new(),
        };
        let mut heading = None;
        for pair in way.windows(2) {
            let ((layer, cell), (next_layer, next)) = (split(pair[0]), split(pair[1]));
            if layer != next_layer {
                let (span, mask) = self.spans[layer * self.cells.layers + next_layer];
                path.vias.push(Drop {
                    at: self.cells.at(cell),
                    span,
                    mask,
                });
                path.nodes.extend(
                    (0..self.cells.layers)
                        .filter(|l| mask & (1 << l) != 0)
                        .map(|l| (l * plane + cell) as u32),
                );
                heading = None;
                continue;
            }
            let step = next as i64 - cell as i64;
            match path.runs.last_mut() {
                Some(run) if heading == Some(step) => run.to = self.cells.at(next),
                _ => path.runs.push(Run {
                    layer,
                    from: self.cells.at(cell),
                    to: self.cells.at(next),
                }),
            }
            heading = Some(step);
        }
        path
    }

    /// Whether `a` of one net and `b` of another cannot both lie.
    fn collide(&self, a: &Path, of_a: (i64, i64), b: &Path, of_b: (i64, i64)) -> bool {
        let ((half_a, half_b), clearance) = ((of_a.0, of_b.0), of_a.1.max(of_b.1));
        let track = self.track_reach(half_a, half_b, clearance);
        // A track's reach is grown by its own step, a via's has none.
        let a_by_via = self.track_reach(half_a, self.far.via_half, clearance);
        let via_by_b = self.via_reach(half_b, clearance);
        let both = self
            .via_reach(self.far.via_half, clearance)
            .max(self.hole_reach());
        a.runs.iter().any(|r| {
            b.runs
                .iter()
                .any(|s| r.layer == s.layer && segment_distance(r.from, r.to, s.from, s.to) < track)
                || b.vias.iter().any(|v| {
                    v.mask & (1 << r.layer) != 0
                        && segment_distance(r.from, r.to, v.at, v.at) < a_by_via
                })
        }) || a.vias.iter().any(|v| {
            b.runs.iter().any(|s| {
                v.mask & (1 << s.layer) != 0
                    && segment_distance(v.at, v.at, s.from, s.to) < via_by_b
            }) || b
                .vias
                .iter()
                .any(|w| segment_distance(v.at, v.at, w.at, w.at) < both)
        })
    }
}

/// The width of the via this router drills: twice its drill, and no less than
/// the rules ask of a via.
fn via_width(constraints: &DesignConstraints) -> Nm {
    let least = DesignRules::from_constraints(constraints).min_via_diameter;
    Nm(2 * constraints.min_via_drill.0).max(least)
}

/// See [`Board::track_reach`].
fn grown(reach: i64, step: i64) -> i64 {
    let (reach, half_diagonal_squared) = (reach as f64, (step as f64).powi(2) / 2.0);
    (reach * reach + half_diagonal_squared).sqrt().ceil() as i64 + 1
}

/// What a routing is judged by: connections open, then what was laid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Merit {
    open: usize,
    cost: u64,
}

struct Router {
    board: Board,
    nets: Vec<Net>,
    poured: Poured,
}

impl Router {
    fn merit(&self) -> Merit {
        let step = self.board.cells.step as f64;
        let cost = |path: &Path| {
            let length: f64 = path
                .runs
                .iter()
                .map(|r| ((r.to[0] - r.from[0]) as f64).hypot((r.to[1] - r.from[1]) as f64))
                .sum();
            (length / step) as u64 * u64::from(STRAIGHT)
                + path.vias.len() as u64 * u64::from(self.board.via_cost)
        };
        Merit {
            open: self.nets.iter().map(|n| n.open(&self.poured)).sum(),
            cost: self.nets.iter().flat_map(|n| &n.paths).map(cost).sum(),
        }
    }

    /// Half the width of a net's tracks, and its clearance.
    fn size(&self, net: usize) -> (i64, i64) {
        (self.nets[net].width.0 / 2, self.nets[net].clearance)
    }

    fn lay(&mut self, net: usize, path: Path) {
        let (mark, half) = (self.nets[net].mark, self.size(net));
        self.board.stamp(&path, mark, half, true);
        self.nets[net].paths.push(path);
    }

    fn take_up(&mut self, net: usize, path: usize) {
        let (mark, half) = (self.nets[net].mark, self.size(net));
        let path = self.nets[net].paths.remove(path);
        self.board.stamp(&path, mark, half, false);
    }

    /// Take up the paths no pad is joined to.
    fn drop_loose(&mut self, net: usize) {
        let (piece, _) = self.nets[net].pieces(&self.poured);
        let terminals = self.nets[net].terminals.len();
        for path in (0..self.nets[net].paths.len()).rev() {
            if piece[terminals + path] >= terminals {
                self.take_up(net, path);
            }
        }
    }

    /// Put back a board seen before.
    fn restore(&mut self, paths: &[Vec<Path>]) {
        for (net, paths) in paths.iter().enumerate() {
            while !self.nets[net].paths.is_empty() {
                self.take_up(net, self.nets[net].paths.len() - 1);
            }
            for path in paths {
                self.lay(net, path.clone());
            }
        }
    }

    fn snapshot(&self) -> Vec<Vec<Path>> {
        self.nets.iter().map(|n| n.paths.clone()).collect()
    }

    /// Mark the goals of the next connection of a net, and name the cells it
    /// starts from, with the piece they are of: the one nearest another one,
    /// towards all the others.
    fn aim(&mut self, net: usize) -> Option<(usize, Vec<u32>)> {
        let (piece, count) = self.nets[net].pieces(&self.poured);
        if count < 2 {
            return None;
        }
        let this = &self.nets[net];
        // Of two terminals in two pieces one at least is outside the largest,
        // which on a poured net holds nearly all of them.
        let mut held = vec![0usize; this.terminals.len()];
        for terminal in 0..this.terminals.len() {
            held[piece[terminal]] += 1;
        }
        let largest = (0..held.len()).max_by_key(|p| held[*p]);
        let mut nearest: Option<(i64, usize)> = None;
        for (one, from) in this.terminals.iter().enumerate() {
            if Some(piece[one]) == largest {
                continue;
            }
            for (other, to) in this.terminals.iter().enumerate() {
                if piece[one] == piece[other] || this.sealed[one] != this.sealed[other] {
                    continue;
                }
                let b = one.max(other);
                for p in &from.places {
                    for q in &to.places {
                        let apart = segment_distance(*p, *p, *q, *q);
                        let found = (apart, piece[b]);
                        nearest = Some(nearest.map_or(found, |n| n.min(found)));
                    }
                }
            }
        }
        let (_, start) = nearest?;
        let fills = this.fills.iter().map(|f| &self.poured.pieces[*f as usize]);
        let groups = this
            .terminals
            .iter()
            .map(|t| &t.nodes)
            .chain(this.paths.iter().map(|p| &p.nodes))
            .chain(fills);
        let (mut from, mut to) = (Vec::new(), Vec::new());
        for (index, nodes) in groups.enumerate() {
            if piece[index] == start {
                from.push(nodes);
            } else if piece[index] < this.terminals.len()
                && this.sealed[piece[index]] == this.sealed[start]
            {
                to.push(nodes);
            }
        }
        // A way is the same from either end, and a search from a whole plane
        // starts with every cell of it.
        let size = |groups: &[&Vec<u32>]| groups.iter().map(|g| g.len()).sum::<usize>();
        if !this.fills.is_empty() && size(&from) > size(&to) {
            std::mem::swap(&mut from, &mut to);
        }
        let from: Vec<u32> = from.into_iter().flatten().copied().collect();
        self.board.search += 1;
        let (plane, width) = (self.board.cells.plane(), self.board.cells.width);
        let (mut lo, mut hi) = ([i32::MAX; 2], [i32::MIN; 2]);
        for node in to.into_iter().flatten() {
            self.board.goal[*node as usize] = self.board.search;
            let cell = (*node as usize % plane) as i32;
            for (axis, at) in [cell % width, cell / width].into_iter().enumerate() {
                lo[axis] = lo[axis].min(at);
                hi[axis] = hi[axis].max(at);
            }
        }
        self.board.goals = (lo, hi);
        Some((start, from))
    }

    /// Note that piece `start` of a net cannot reach the others of its group,
    /// whatever is taken up.
    fn seal(&mut self, net: usize, start: usize) {
        let (piece, _) = self.nets[net].pieces(&self.poured);
        let sealed = &mut self.nets[net].sealed;
        let number = sealed.iter().max().map_or(1, |n| n + 1);
        for (sealed, piece) in sealed.iter_mut().zip(piece) {
            if piece == start {
                *sealed = number;
            }
        }
    }

    fn open(&self, net: usize) -> usize {
        self.nets[net].open(&self.poured)
    }

    /// Which terminals of each net are joined to which.
    fn held(&self) -> Vec<Vec<usize>> {
        let of = |net: &Net| {
            let (mut piece, _) = net.pieces(&self.poured);
            piece.truncate(net.terminals.len());
            piece
        };
        self.nets.iter().map(of).collect()
    }

    /// Fill the pours round the copper that is down. A net whose pads stand in
    /// other pieces than before is asked again which of them can be joined.
    fn refill(&mut self) {
        let before = self.held();
        let Board { cells, fills, .. } = &self.board;
        self.poured.refill(cells, fills, &mut self.nets);
        for (net, (before, now)) in before.iter().zip(self.held()).enumerate() {
            if *before != now {
                self.nets[net].sealed.fill(0);
            }
        }
    }

    fn hopeless(&self) -> usize {
        self.nets.iter().map(Net::hopeless).sum()
    }

    /// Work through the connections in `queue`, taking up what is in the way.
    fn run(&mut self, mut queue: VecDeque<usize>, budget: u64, best: &mut Best) {
        let stop = self.board.work + budget;
        let mut since_best = 0;
        while let Some(net) = queue.pop_front() {
            if self.board.work >= stop || best.merit.open <= self.hopeless() {
                break;
            }
            let Some((_, from)) = self.aim(net) else {
                continue;
            };
            if let Some(way) = self.board.find(&self.nets[net], &from, None) {
                let path = self.board.path(&way);
                self.lay(net, path);
            } else {
                let Some((start, from)) = self.aim(net) else {
                    continue;
                };
                let Some(way) = self.force(net, &from) else {
                    // Not even with the rest of the routing gone.
                    self.seal(net, start);
                    queue.push_back(net);
                    continue;
                };
                let path = self.board.path(&way);
                for node in &way {
                    let mine = self.nets[net].mark;
                    if !self.board.tracks[self.nets[net].class].laid[*node as usize].only(mine) {
                        let history = &mut self.board.history[*node as usize];
                        *history = (*history + 1).min(60);
                    }
                }
                let half = self.size(net);
                for other in 0..self.nets.len() {
                    if other == net {
                        continue;
                    }
                    let mut hit = false;
                    for at in (0..self.nets[other].paths.len()).rev() {
                        let theirs = &self.nets[other].paths[at];
                        if self.board.collide(&path, half, theirs, self.size(other)) {
                            self.take_up(other, at);
                            hit = true;
                        }
                    }
                    if hit {
                        self.drop_loose(other);
                        queue.extend(std::iter::repeat_n(other, self.open(other)));
                    }
                }
                if !self.fits(net, &path) {
                    queue.push_back(net);
                    since_best += 1;
                    continue;
                }
                self.lay(net, path);
            }
            if best.offer(self) {
                since_best = 0;
            } else {
                since_best += 1;
            }
            if since_best > 60 + 8 * self.nets.len() {
                break;
            }
        }
    }

    /// Join what the tracks cut the pours into.
    ///
    /// The pours were filled round the copper of the file, and the tracks laid
    /// since took their part of them. Filled again, a pour may have left pads
    /// behind; those are connections like any other, and the copper that joins
    /// them may cut a pour in its turn. The board kept is the one with the
    /// fewest connections open when its own pours are filled round it.
    fn mend(&mut self) {
        let mut known = self.merit().open;
        self.refill();
        let mut kept = (self.merit(), self.snapshot());
        for _ in 0..MENDS {
            let mut best = Best {
                merit: self.merit(),
                paths: self.snapshot(),
            };
            // Where the pours lost nothing, every connection still open was
            // tried before.
            if best.merit.open <= known || self.board.work >= MEND_BUDGET {
                break;
            }
            let queue = (0..self.nets.len())
                .flat_map(|net| std::iter::repeat_n(net, self.open(net)))
                .collect();
            self.run(queue, WORK_BUDGET / 8, &mut best);
            self.restore(&best.paths);
            known = best.merit.open;
            self.refill();
            let merit = self.merit();
            if merit < kept.0 {
                kept = (merit, self.snapshot());
            }
        }
        self.restore(&kept.1);
        self.refill();
    }

    /// The cheapest way across other nets' laid copper.
    ///
    /// The search keeps one way to each cell, the cheapest, so where that way
    /// drilled too near to drill again a dearer one is never seen. Before it
    /// gives up it looks again without the places the first hole was in.
    fn force(&mut self, net: usize, from: &[u32]) -> Option<Vec<u32>> {
        let crossing = Some(CROSSING * STRAIGHT);
        let mut way = None;
        for _ in 0..LOOKS {
            way = self.board.find(&self.nets[net], from, crossing);
            if way.is_some() || self.board.refused.is_empty() {
                break;
            }
            let refused = std::mem::take(&mut self.board.refused);
            self.board.banned.extend(refused);
            self.aim(net);
        }
        self.board.banned.clear();
        way
    }

    /// Whether a path found across other copper can lie now that it is gone.
    fn fits(&self, net: usize, path: &Path) -> bool {
        let this = &self.nets[net];
        let canvas = &self.board.tracks[this.class];
        let cell_of = |at: [i64; 2]| {
            let step = self.board.cells.step;
            (at[1] / step * i64::from(self.board.cells.width) + at[0] / step) as usize
        };
        path.nodes
            .iter()
            .all(|n| canvas.laid[*n as usize].only(this.mark))
            && path.vias.iter().all(|v| {
                self.board
                    .via_price(cell_of(v.at), v.mask, this, None)
                    .is_some()
            })
    }

    /// Lay each path again with the rest of the board down, and keep the way
    /// that costs less.
    fn polish(&mut self, budget: u64) {
        let stop = self.board.work + budget;
        for net in 0..self.nets.len() {
            for _ in 0..self.nets[net].paths.len() {
                if self.board.work >= stop {
                    return;
                }
                let before = self.merit();
                let old = self.nets[net].paths.clone();
                self.take_up(net, 0);
                while let Some((_, from)) = self.aim(net) {
                    let Some(way) = self.board.find(&self.nets[net], &from, None) else {
                        break;
                    };
                    let path = self.board.path(&way);
                    self.lay(net, path);
                }
                if self.merit() > before {
                    while !self.nets[net].paths.is_empty() {
                        self.take_up(net, 0);
                    }
                    for path in old {
                        self.lay(net, path);
                    }
                }
            }
        }
    }
}

struct Best {
    merit: Merit,
    paths: Vec<Vec<Path>>,
}

impl Best {
    fn offer(&mut self, router: &Router) -> bool {
        let merit = router.merit();
        if merit.open < self.merit.open {
            self.merit = merit;
            self.paths = router.snapshot();
            return true;
        }
        false
    }
}

impl RoutingStrategy for LegalStrategy {
    fn name(&self) -> &str {
        "legal"
    }

    fn route(
        &self,
        world: &mut BoardWorld,
        library: &FootprintLibrary,
        rules: &dyn RoutingRuleSet,
        config: &AutorouteConfig,
    ) -> RoutingResult {
        let _span = tracing::info_span!("legal_strategy").entered();
        if world.board_info().is_none() {
            return RoutingResult::failed("No board to route");
        }
        let Some(mut router) = router_of(world, library, rules, config.grid_resolution_nm) else {
            return RoutingResult::complete(Vec::new(), Vec::new());
        };
        let step = router.board.cells.step;
        router.board.via_cost = ((VIA_WORTH_NM / step) as f64
            * f64::from(STRAIGHT)
            * config.via_cost_multiplier) as u32;

        let mut best = Best {
            merit: router.merit(),
            paths: router.snapshot(),
        };
        let total = best.merit.open;
        let order = connections(&router.nets);
        router.run(order.iter().copied().collect(), WORK_BUDGET / 4, &mut best);
        for _ in 0..8 {
            if best.merit.open <= router.hopeless() || router.board.work >= WORK_BUDGET {
                break;
            }
            // From the best board, the connections it left open first.
            let paths = best.paths.clone();
            router.restore(&paths);
            let queue = router
                .nets
                .iter()
                .enumerate()
                .flat_map(|(i, n)| std::iter::repeat_n(i, n.open(&router.poured)))
                .collect();
            router.run(queue, WORK_BUDGET / 8, &mut best);
        }
        let paths = std::mem::take(&mut best.paths);
        router.restore(&paths);
        router.polish(WORK_BUDGET / 8);
        if router.poured.pour_count() > 0 {
            router.mend();
        }

        let (routes, vias, dropped) = router.output(world, library, rules);
        let open = router.merit().open + dropped;
        tracing::info!(
            connections = total,
            open,
            dropped,
            work = router.board.work,
            cell_um = step / 1000,
            "legal routing done"
        );
        if open == 0 {
            tracing::info!(
                iterations = router.board.search,
                "All nets routed successfully"
            );
            RoutingResult::complete(routes, vias)
        } else {
            RoutingResult::partial(routes, vias, open)
        }
    }
}

/// The board on the grid, its pours filled round the copper that is there, or
/// `None` when there is no net to join.
fn router_of(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    rules: &dyn RoutingRuleSet,
    grid_resolution_nm: Option<i64>,
) -> Option<Router> {
    let (size, stack) = world.board_info()?;
    let constraints = rules.constraints_for_net(NO_NET).clone();
    let layers = stack.count.clamp(1, 32) as usize;
    let area = size.width.0 as i128 * size.height.0 as i128 * layers as i128;
    let canvases = canvases(world, rules) + poured::canvases(world, rules, &constraints);
    let step = cell_size(grid_resolution_nm.unwrap_or(CELL_NM), area, canvases);
    let cells = Cells {
        step,
        width: (size.width.0 / step + 1) as i32,
        height: (size.height.0 / step + 1) as i32,
        layers,
    };
    let mut router = build(world, library, rules, cells, &constraints)?;
    router.refill();
    Some(router)
}

/// How many connections the copper on the board leaves open when its pours are
/// filled round it, or `None` for a board with no pour.
///
/// A router that takes a pour for its outline says nothing of the pads its own
/// tracks cut off from it, so a board it left is asked here.
pub(crate) fn open_round_the_pours(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    rules: &dyn RoutingRuleSet,
) -> Option<usize> {
    let poured = |(_, zone, _): &(_, cypcb_world::components::Zone, _)| zone.is_copper_pour();
    if !world.all_zones().iter().any(poured) {
        return None;
    }
    Some(router_of(world, library, rules, None).map_or(0, |router| router.merit().open))
}

/// The nets in the order their connections are tried, one entry for each: the
/// shortest first.
fn connections(nets: &[Net]) -> Vec<usize> {
    let mut all: Vec<(i64, usize)> = Vec::new();
    for (index, net) in nets.iter().enumerate() {
        // Grown from the first terminal, nearest next: the tree of least
        // length, one entry for each of its branches.
        let apart = |a: &Terminal, b: &Terminal| {
            a.places
                .iter()
                .flat_map(|p| b.places.iter().map(|q| segment_distance(*p, *p, *q, *q)))
                .min()
                .unwrap_or(i64::MAX)
        };
        let count = net.terminals.len();
        let mut reached = vec![false; count];
        let mut near = vec![i64::MAX; count];
        near[0] = 0;
        for round in 0..count {
            let next = (0..count)
                .filter(|i| !reached[*i])
                .min_by_key(|i| near[*i])
                .expect("one is left");
            reached[next] = true;
            if round > 0 {
                all.push((near[next], index));
            }
            for other in (0..count).filter(|i| !reached[*i]) {
                near[other] = near[other].min(apart(&net.terminals[next], &net.terminals[other]));
            }
        }
    }
    all.sort();
    all.into_iter().map(|(_, net)| net).collect()
}

/// The board as the search sees it, or `None` when no net is open.
fn build(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    rules: &dyn RoutingRuleSet,
    cells: Cells,
    constraints: &DesignConstraints,
) -> Option<Router> {
    let layers = cells.layers;
    let plane = cells.plane();
    let ratsnest = extract_every_pad(world, library);
    let widths: Vec<Nm> = ratsnest
        .iter()
        .map(|net| {
            world
                .net_constraints(net.net_id)
                .and_then(|c| c.width)
                .map_or(constraints.min_trace_width, |w| {
                    w.max(constraints.min_trace_width)
                })
        })
        .collect();
    let clearance_of = |net: NetId| rules.constraints_for_net(net.id()).min_clearance.0;
    let listed = |mut sizes: Vec<(i64, i64)>| {
        sizes.sort_unstable();
        sizes.dedup();
        sizes
    };
    let via_half = via_width(constraints).0 / 2;
    let sizes = || ratsnest.iter().zip(&widths);
    let tracks = listed(
        sizes()
            .map(|(net, width)| (width.0 / 2, clearance_of(net.net_id)))
            .collect(),
    );
    let vias = listed(
        sizes()
            .map(|(net, _)| (via_half, clearance_of(net.net_id)))
            .collect(),
    );

    let all_layers = if layers == 32 {
        u32::MAX
    } else {
        (1u32 << layers) - 1
    };
    let mut pads = cypcb_drc::rules::net_pads(world, library);
    pads.extend(cypcb_drc::rules::pads_on_no_net(world, library));
    let (segments, placed) = copper_of_the_board(world);

    // The copper of each net that is there already, joined as the checker
    // joins it.
    let pieces = cypcb_drc::rules::copper_pieces_without_pours(world);
    let mut nets = Vec::new();
    // The pads of each terminal. Which of their cells a track may end on is
    // asked once the board is drawn.
    let mut ends: Vec<Vec<Vec<&NetPad>>> = Vec::new();
    // The copper of the file that may stand in a pour: its net, the terminal it
    // belongs to when a pad is joined to it, and its cells.
    let mut copper_before: Vec<(usize, Option<usize>, Vec<u32>)> = Vec::new();
    for (net, width) in ratsnest.iter().zip(&widths) {
        let of_net = pieces.iter().find(|p| p.net == net.net_id);
        let mut groups: Vec<(Option<usize>, Terminal, Vec<&NetPad>)> = Vec::new();
        for pad in &net.pads {
            let piece = of_net.and_then(|of_net| {
                of_net
                    .pieces
                    .iter()
                    .position(|piece| piece.pins.iter().any(|pin| pin.at == pad.position))
            });
            let shape = pads
                .iter()
                .find(|p| p.net == net.net_id && p.centre == pad.position);
            let place = [pad.position.x.0, pad.position.y.0];
            match groups
                .iter_mut()
                .find(|(of, ..)| piece.is_some() && *of == piece)
            {
                Some((_, terminal, of_pads)) => {
                    of_pads.extend(shape);
                    terminal.places.push(place);
                }
                None => {
                    let mut terminal = Terminal {
                        nodes: Vec::new(),
                        places: vec![place],
                    };
                    if let (Some(of_net), Some(index)) = (of_net, piece) {
                        for s in &of_net.pieces[index].segments {
                            let Some(layer) = crate::grid::layer_to_index(s.layer) else {
                                continue;
                            };
                            let ends = ([s.start.x.0, s.start.y.0], [s.end.x.0, s.end.y.0]);
                            cells.near_line(ends.0, ends.1, s.half_width, |cell| {
                                terminal.nodes.push((layer * plane + cell) as u32)
                            });
                        }
                    }
                    groups.push((piece, terminal, shape.into_iter().collect()));
                }
            }
        }
        if groups.len() < 2 {
            continue;
        }
        if let Some(of_net) = of_net {
            for (index, piece) in of_net.pieces.iter().enumerate() {
                let terminal = groups.iter().position(|(of, ..)| *of == Some(index));
                let mut nodes = poured::cells_of_vias(&cells, &piece.vias);
                // A track of a terminal is among its cells already.
                for s in piece.segments.iter().filter(|_| terminal.is_none()) {
                    if let Some(layer) = crate::grid::layer_to_index(s.layer) {
                        let ends = ([s.start.x.0, s.start.y.0], [s.end.x.0, s.end.y.0]);
                        cells.near_line(ends.0, ends.1, s.half_width, |cell| {
                            nodes.push((layer * plane + cell) as u32)
                        });
                    }
                }
                copper_before.push((nets.len(), terminal, nodes));
            }
        }
        let clearance = clearance_of(net.net_id);
        let class = |sizes: &[(i64, i64)], half: i64| {
            sizes
                .binary_search(&(half, clearance))
                .expect("the size of every net is listed")
        };
        nets.push(Net {
            id: net.net_id,
            sealed: vec![0; groups.len()],
            mark: mark_of(net.net_id.id()),
            class: class(&tracks, width.0 / 2),
            via_class: class(&vias, via_half),
            width: *width,
            clearance,
            terminals: Vec::new(),
            paths: Vec::new(),
            fills: Vec::new(),
            joined: Vec::new(),
            bridged: Vec::new(),
        });
        let (terminals, of_net) = groups.into_iter().map(|(_, t, pads)| (t, pads)).unzip();
        nets.last_mut().expect("just added").terminals = terminals;
        ends.push(of_net);
    }
    if nets.is_empty() {
        return None;
    }

    let plans = poured::plans(world, &nets, constraints);
    let fills = listed(plans.iter().map(|plan| plan.size(&nets)).collect());
    let poured = Poured::new(world, &cells, plans, &fills, &nets, &ends, &copper_before);

    let drilled = drilled_spans(world, rules, layers as u8);
    let spans = (0..layers * layers)
        .map(|step| {
            let span = drilled
                .get(step)
                .copied()
                .unwrap_or((Layer::TopCopper, Layer::BottomCopper));
            let mask = crate::postprocess::copper_of(&ViaPlacement::new(
                NetId::new(0),
                Point::ORIGIN,
                constraints.min_via_drill,
                span.0,
                span.1,
            ));
            (span, mask & all_layers)
        })
        .collect();

    let nodes = plane * layers;
    let mut board = Board {
        cells,
        tracks: tracks.iter().map(|s| Canvas::new(*s, nodes)).collect(),
        vias: vias.iter().map(|s| Canvas::new(*s, nodes)).collect(),
        fills: fills.iter().map(|s| Canvas::new(*s, nodes)).collect(),
        no_hole: vec![false; plane],
        holes: vec![Laid::default(); plane],
        history: vec![0; nodes],
        spans,
        far: Distances {
            via_half,
            drill_half: constraints.min_via_drill.0 / 2,
            hole_to_hole: constraints.min_hole_to_hole.0,
        },
        nodes: vec![Node::default(); nodes],
        search: 0,
        goal: vec![0; nodes],
        goals: ([i32::MAX; 2], [i32::MIN; 2]),
        work: 0,
        via_cost: 0,
        refused: Vec::new(),
        banned: HashSet::new(),
    };

    let obstacles = BoardObstacles::from_board(world, library);
    let edge = BoardEdge::of_or_size(world);
    let pours = board.fills.len();
    let vias = board.vias.iter_mut().map(|canvas| (canvas, true));
    let tracks = board.fills.iter_mut().chain(board.tracks.iter_mut());
    let tracks = tracks.map(|canvas| (canvas, false));
    for (index, (canvas, is_via)) in tracks.chain(vias).enumerate() {
        let half = canvas.half;
        let reach = |other: i64| {
            if is_via {
                half + other + 1
            } else {
                grown(half + other, cells.step)
            }
        };
        let own = canvas.clearance;
        let from_net = |net: NetId, other: i64| reach(other + clearance_of(net).max(own));
        let of_edge = reach(constraints.min_edge_clearance.0);
        let of_keepout = reach(0);

        for pad in &pads {
            let of_pad = from_net(pad.net, 0);
            let (lo, hi) = pad.bounds();
            let (lo, hi) = cells.within(
                [lo.x.0 - of_pad, lo.y.0 - of_pad],
                [hi.x.0 + of_pad, hi.y.0 + of_pad],
            );
            for row in lo[1]..=hi[1] {
                for column in lo[0]..=hi[0] {
                    let cell = (row * cells.width + column) as usize;
                    let at = cells.at(cell);
                    let at = Point::new(Nm(at[0]), Nm(at[1]));
                    let apart = pad.distance_to(at, at);
                    if apart >= of_pad {
                        continue;
                    }
                    for layer in (0..layers).filter(|l| pad.mask & (1 << l) != 0) {
                        // A via does not stand on a pad, its own net's
                        // either: the hole drinks the solder.
                        if is_via && apart < canvas.half {
                            canvas.holder[layer * plane + cell] = SHUT;
                        } else {
                            canvas.give(layer * plane + cell, pad.net.id());
                        }
                    }
                }
            }
        }
        for s in &segments {
            let Some(layer) = crate::grid::layer_to_index(s.layer).filter(|l| *l < layers) else {
                continue;
            };
            let ends = ([s.start.x.0, s.start.y.0], [s.end.x.0, s.end.y.0]);
            cells.near_line(ends.0, ends.1, from_net(s.net_id, s.width.0 / 2), |cell| {
                canvas.give(layer * plane + cell, s.net_id.id())
            });
        }
        for v in &placed {
            let at = [v.position.x.0, v.position.y.0];
            let mask = crate::postprocess::copper_of(v);
            for layer in (0..layers).filter(|l| mask & (1 << l) != 0) {
                cells.near_line(at, at, from_net(v.net_id, v.outer_diameter.0 / 2), |cell| {
                    canvas.give(layer * plane + cell, v.net_id.id())
                });
            }
        }
        if let Some(edge) = &edge {
            for (a, b) in edge.edges() {
                cells.near_line([a.x.0, a.y.0], [b.x.0, b.y.0], of_edge, |cell| {
                    for layer in 0..layers {
                        canvas.holder[layer * plane + cell] = SHUT;
                    }
                });
            }
            for row in 0..cells.height {
                let on_board = edge.spans_at(i64::from(row) * cells.step);
                for column in 0..cells.width {
                    let x = (i64::from(column) * cells.step) as f64;
                    if !on_board.iter().any(|(from, to)| *from <= x && x < *to) {
                        for layer in 0..layers {
                            let cell = (row * cells.width + column) as usize;
                            canvas.holder[layer * plane + cell] = SHUT;
                        }
                    }
                }
            }
        }
        // What keeps tracks out keeps no pour out: `Poured` asks for those.
        if obstacles.has_keepouts() && index >= pours {
            for layer in 0..layers {
                for cell in 0..plane {
                    let at = cells.at(cell);
                    if !obstacles.out_of_keepouts(
                        index_to_layer(layer),
                        at,
                        Nm(2 * of_keepout),
                        is_via,
                    ) {
                        canvas.holder[layer * plane + cell] = SHUT;
                    }
                }
            }
        }
    }
    for (start, end, radius) in obstacles.holes() {
        let reach = radius + board.far.drill_half + board.far.hole_to_hole + 1;
        cells.near_line(start, end, reach, |cell| board.no_hole[cell] = true);
    }
    for (net, ends) in nets.iter_mut().zip(ends) {
        let canvas = &board.tracks[net.class];
        for (terminal, pads) in net.terminals.iter_mut().zip(ends) {
            for pad in pads {
                let usable = |node: usize| canvas.possible(node, net.id.id());
                terminal.nodes.extend(pad_nodes(&cells, pad, usable));
            }
        }
    }
    Some(Router {
        board,
        nets,
        poured,
    })
}

/// How many canvases the design takes at most: for tracks one for each width and
/// clearance its nets use, and as many again for vias.
fn canvases(world: &BoardWorld, rules: &dyn RoutingRuleSet) -> usize {
    let mut sizes: Vec<(Option<Nm>, Nm)> = world
        .nets()
        .map(|(net, _)| {
            let width = world.net_constraints(net).and_then(|c| c.width);
            (width, rules.constraints_for_net(net.id()).min_clearance)
        })
        .collect();
    sizes.sort_unstable();
    sizes.dedup();
    2 * sizes.len()
}

/// The step of the grid: `wanted`, or the least above it that keeps a board of
/// that area, layers counted, within the budgets.
fn cell_size(wanted: i64, area: i128, canvases: usize) -> i64 {
    let most = i128::from(NODE_BUDGET).min(MEMORY_BUDGET / bytes_of_a_cell(canvases));
    let mut step = wanted.max(10_000);
    while area / (i128::from(step) * i128::from(step)) > most {
        step += 10_000;
    }
    step
}

/// What one cell of the grid takes with that many canvases.
fn bytes_of_a_cell(canvases: usize) -> i128 {
    let canvas = std::mem::size_of::<u32>() + std::mem::size_of::<Laid>();
    let shared = std::mem::size_of::<Node>() + std::mem::size_of::<(u16, u32)>();
    (shared + canvases * canvas) as i128
}

/// The cells a track may end on to join a pad: the `usable` ones in its copper
/// beside its centre, so that the track crosses a side of the pad and does not
/// graze a corner, or the nearest to the centre where none beside it is.
fn pad_nodes(cells: &Cells, pad: &NetPad, usable: impl Fn(usize) -> bool) -> Vec<u32> {
    let plane = cells.plane();
    let (lo, hi) = pad.bounds();
    let narrow = (hi.x.0 - lo.x.0).min(hi.y.0 - lo.y.0);
    let centre = [pad.centre.x.0, pad.centre.y.0];
    let (lo, hi) = cells.within([lo.x.0, lo.y.0], [hi.x.0, hi.y.0]);
    let mut nodes = Vec::new();
    for layer in (0..cells.layers).filter(|l| pad.mask & (1 << l) != 0) {
        let mut inside: Vec<(i64, usize)> = Vec::new();
        for row in lo[1]..=hi[1] {
            for column in lo[0]..=hi[0] {
                let cell = (row * cells.width + column) as usize;
                let at = cells.at(cell);
                let point = Point::new(Nm(at[0]), Nm(at[1]));
                if usable(layer * plane + cell) && pad.distance_to(point, point) == 0 {
                    inside.push((segment_distance(at, at, centre, centre), cell));
                }
            }
        }
        let nearest = inside.iter().map(|(apart, _)| *apart).min().unwrap_or(0);
        let reach = nearest.max(narrow / 4);
        nodes.extend(
            inside
                .into_iter()
                .filter(|(apart, _)| *apart <= reach)
                .map(|(_, cell)| (layer * plane + cell) as u32),
        );
    }
    nodes
}

impl Router {
    /// The copper of the paths, each measured once more against everything
    /// else on the board, and how many did not keep their distance and are
    /// left out.
    fn output(
        &self,
        world: &mut BoardWorld,
        library: &FootprintLibrary,
        rules: &dyn RoutingRuleSet,
    ) -> (Vec<RouteSegment>, Vec<ViaPlacement>, usize) {
        let constraints = rules.constraints_for_net(NO_NET);
        let mut pads = cypcb_drc::rules::net_pads(world, library);
        pads.extend(cypcb_drc::rules::pads_on_no_net(world, library));
        let (mut segments, mut vias) = copper_of_the_board(world);
        let (drawn, placed) = (segments.len(), vias.len());
        let edge = EdgeGuard::of_board(world, constraints.min_edge_clearance);
        let holes: Vec<_> = BoardObstacles::from_board(world, library).holes().collect();
        let clearance_of = |net: NetId| rules.constraints_for_net(net.id()).min_clearance.0;
        let mut levels: Vec<i64> = world.nets().map(|(net, _)| clearance_of(net)).collect();
        levels.push(constraints.min_clearance.0);
        levels.sort_unstable();
        levels.dedup();
        let mut dropped = 0;
        let point = |p: [i64; 2]| Point::new(Nm(p[0]), Nm(p[1]));
        for net in &self.nets {
            for path in &net.paths {
                let new: Vec<RouteSegment> = path
                    .runs
                    .iter()
                    .map(|r| {
                        RouteSegment::new(
                            net.id,
                            index_to_layer(r.layer),
                            net.width,
                            point(r.from),
                            point(r.to),
                        )
                    })
                    .collect();
                let drilled: Vec<ViaPlacement> = path
                    .vias
                    .iter()
                    .map(|v| {
                        ViaPlacement::from_file(
                            net.id,
                            point(v.at),
                            constraints.min_via_drill,
                            via_width(constraints),
                            v.span.0,
                            v.span.1,
                        )
                    })
                    .collect();
                // Two nets keep the larger of their clearances, so the copper
                // is asked about once for each clearance the board has.
                let clear = levels.iter().all(|level| {
                    let of_level = |net: NetId| levels.len() == 1 || clearance_of(net) == *level;
                    let near: Vec<RouteSegment> = segments
                        .iter()
                        .filter(|s| of_level(s.net_id))
                        .cloned()
                        .collect();
                    let (file_vias, new_vias) = vias.split_at(placed);
                    let of = |vias: &[ViaPlacement]| -> Vec<ViaPlacement> {
                        let kept = vias.iter().filter(|v| of_level(v.net_id));
                        kept.cloned().collect()
                    };
                    let pads: Vec<NetPad> = pads
                        .iter()
                        .filter(|pad| of_level(pad.net))
                        .cloned()
                        .collect();
                    let needed = Nm(net.clearance.max(*level));
                    let board = Surroundings {
                        segments: &near,
                        vias: &of(new_vias),
                        pads: &pads,
                        edge: edge.as_ref(),
                        holes: &holes,
                        hole_to_hole: constraints.min_hole_to_hole,
                    };
                    // The vias of the file are among `holes` already.
                    let from_the_file = Surroundings {
                        segments: &[],
                        vias: &of(file_vias),
                        pads: &[],
                        edge: None,
                        holes: &[],
                        hole_to_hole: Nm(i64::MIN / 2),
                    };
                    keeps_clear(&new, &drilled, &board, needed)
                        && keeps_clear(&new, &drilled, &from_the_file, needed)
                });
                if clear {
                    segments.extend(new);
                    vias.extend(drilled);
                } else {
                    tracing::warn!(
                        net = net.id.id(),
                        "a path that does not keep clear, left out"
                    );
                    dropped += 1;
                }
            }
        }
        (segments.split_off(drawn), vias.split_off(placed), dropped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELLS: Cells = Cells {
        step: 100_000,
        width: 60,
        height: 50,
        layers: 2,
    };

    #[test]
    fn the_cells_near_a_line_are_the_ones_a_ruler_finds() {
        for (a, b, reach) in [
            ([1_000_000, 1_000_000], [1_000_000, 1_000_000], 330_000),
            ([1_000_000, 1_000_000], [3_000_000, 1_000_000], 250_100),
            ([2_000_000, 500_000], [2_000_000, 4_000_000], 410_000),
            ([1_000_000, 1_000_000], [3_000_000, 3_000_000], 203_456),
            ([3_100_000, 900_000], [1_200_000, 2_800_000], 333_333),
            ([130_000, 70_000], [4_210_000, 1_930_000], 299_999),
            ([0, 0], [0, 0], 150_000),
        ] {
            let mut found = Vec::new();
            CELLS.near_line(a, b, reach, |cell| found.push(cell));
            let measured: Vec<usize> = (0..CELLS.plane())
                .filter(|cell| {
                    let at = CELLS.at(*cell);
                    segment_distance(at, at, a, b) < reach
                })
                .collect();
            assert!(!measured.is_empty());
            assert_eq!(found, measured, "{a:?} to {b:?} within {reach}");
        }
    }

    /// The whole promise of the grid: two open cells a step apart, and no
    /// copper nearer the line between them than the rules allow.
    #[test]
    fn no_step_between_two_open_cells_comes_nearer_than_either() {
        let (needed, step) = (190_500, CELLS.step);
        let reach = grown(needed, step);
        let mut nearest = i64::MAX;
        let around = (-400_000..=400_000).step_by(3_100);
        let anywhere = (0..=step)
            .step_by(3_700)
            .flat_map(|x| around.clone().map(move |y| [x, y]));
        // Straight out from the middle of a diagonal step, where it is worst.
        let worst = (0..300_000)
            .step_by(500)
            .map(|out| [step / 2 + out, step / 2 - out]);
        for copper in anywhere.chain(worst) {
            for end in [[step, 0], [step, step]] {
                let apart = |p: [i64; 2]| segment_distance(p, p, copper, copper);
                if apart([0, 0]) >= reach && apart(end) >= reach {
                    let line = segment_distance([0, 0], end, copper, copper);
                    assert!(line >= needed, "{copper:?} is {line} from the step");
                    nearest = nearest.min(line);
                }
            }
        }
        // And no more is given away than the grid needs.
        assert!(nearest < needed + 2_000, "{nearest}");
    }

    #[test]
    fn copper_of_one_net_is_told_from_copper_of_two() {
        let (a, b) = (mark_of(7), mark_of(8));
        let laid = |marks: &[u32]| Laid {
            sum: marks.iter().fold(0, |sum, m| sum.wrapping_add(*m)),
            count: marks.len() as u32,
        };
        assert!(laid(&[]).only(a));
        assert!(laid(&[a, a, a]).only(a));
        assert!(!laid(&[b]).only(a));
        assert!(!laid(&[a, b]).only(a));
        assert!(!laid(&[a, b]).only(b));
    }

    #[test]
    fn a_cell_belongs_to_one_net_or_to_nobody() {
        let mut canvas = Canvas::new((63_500, 127_000), 4);
        canvas.give(1, 5);
        canvas.give(2, 5);
        canvas.give(2, 6);
        canvas.give(3, u32::MAX);
        let open = |net| [0, 1, 2, 3].map(|cell| canvas.possible(cell, net));
        assert_eq!(open(5), [true, true, false, false]);
        assert_eq!(open(6), [true, false, false, false]);
    }

    fn terminal(node: u32) -> Terminal {
        Terminal {
            nodes: vec![node],
            places: vec![[i64::from(node) * 100_000, 0]],
        }
    }

    fn joining(nodes: &[u32]) -> Path {
        Path {
            nodes: nodes.to_vec(),
            runs: Vec::new(),
            vias: Vec::new(),
        }
    }

    fn net(terminals: u32) -> Net {
        Net {
            id: NetId::new(1),
            sealed: vec![0; terminals as usize],
            mark: mark_of(1),
            class: 0,
            via_class: 0,
            width: Nm(127_000),
            clearance: 127_000,
            terminals: (0..terminals).map(|t| terminal(10 * t)).collect(),
            paths: Vec::new(),
            fills: Vec::new(),
            joined: Vec::new(),
            bridged: Vec::new(),
        }
    }

    /// Forty classes on the largest grid would take 16 GB.
    #[test]
    fn the_grid_of_a_design_with_many_classes_stays_in_memory() {
        let mut world = BoardWorld::new();
        for net in 0..40 {
            let id = world.intern_net(&format!("N{net}"));
            world.set_net_constraints(
                id,
                cypcb_world::registry::NetConstraints {
                    width: Some(Nm(200_000 + 10_000 * net)),
                    ..Default::default()
                },
            );
        }
        let preset = cypcb_rules::presets::RulesPreset::JlcpcbStandard2Layer;
        let rules = cypcb_rules::presets::PresetRuleSet::new(preset);
        assert_eq!(canvases(&world, &rules), 80);
        // 400 x 200 mm on two layers: 16 million cells of 0.1 mm.
        let area = 2 * 400_000_000 * 200_000_000;
        assert_eq!(cell_size(CELL_NM, area, 4), CELL_NM);
        let step = i128::from(cell_size(CELL_NM, area, 80));
        assert!(area / (step * step) * bytes_of_a_cell(80) <= MEMORY_BUDGET);
        assert!(step < 400_000, "{step}");
    }

    #[test]
    fn a_path_that_ends_on_another_path_joins_what_that_one_joins() {
        let mut net = net(4);
        assert_eq!(net.open(&Poured::default()), 3);
        net.paths.push(joining(&[0, 1, 2, 10]));
        assert_eq!(net.open(&Poured::default()), 2);
        net.paths.push(joining(&[2, 12, 20]));
        assert_eq!(net.open(&Poured::default()), 1);
        // Joined to nothing: it closes nothing.
        net.paths.push(joining(&[41, 42]));
        assert_eq!(net.open(&Poured::default()), 1);
        assert_eq!(net.pieces(&Poured::default()).0, [0, 0, 0, 3, 0, 0, 6]);
    }

    #[test]
    fn a_connection_is_hopeless_once_for_each_side_of_a_wall() {
        let mut net = net(4);
        assert_eq!(net.hopeless(), 0);
        net.sealed = vec![0, 1, 0, 0];
        assert_eq!(net.hopeless(), 1);
        net.sealed = vec![2, 1, 2, 2];
        assert_eq!(net.hopeless(), 1);
        net.sealed = vec![0, 1, 2, 2];
        assert_eq!(net.hopeless(), 2);
    }

    /// The grid is trusted to lay nothing too near, and the copper is measured
    /// all the same before it leaves.
    #[test]
    fn a_path_over_another_nets_pad_does_not_leave_the_router() {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/benchmark/led_blink.kicad_pcb");
        let board = cypcb_kicad::parse_kicad_pcb(&file).expect("the fixture reads");
        let (mut world, library) = (board.world, board.library);
        let preset = cypcb_rules::presets::RulesPreset::JlcpcbStandard2Layer;
        let rules = cypcb_rules::presets::PresetRuleSet::new(preset);
        let constraints = preset.constraints();
        let (size, _) = world.board_info().expect("a board");
        let cells = Cells {
            step: CELL_NM,
            width: (size.width.0 / CELL_NM + 1) as i32,
            height: (size.height.0 / CELL_NM + 1) as i32,
            layers: 2,
        };
        let mut router = build(&mut world, &library, &rules, cells, &constraints).expect("nets");
        // What one connection could not use is open to the next.
        let (_, from) = router.aim(0).expect("a connection is open");
        router.board.banned.insert(0);
        assert!(router.force(0, &from).is_some());
        assert!(router.board.banned.is_empty());

        let short = |at: [i64; 2]| Path {
            nodes: Vec::new(),
            runs: vec![Run {
                layer: 0,
                from: at,
                to: [at[0] + 50_000, at[1]],
            }],
            vias: Vec::new(),
        };
        let (own, foreign) = (
            router.nets[0].terminals[0].places[0],
            router.nets[1].terminals[0].places[0],
        );
        router.nets[0].paths = vec![short(own)];
        let (laid, _, dropped) = router.output(&mut world, &library, &rules);
        assert_eq!((laid.len(), dropped), (1, 0));
        router.nets[0].paths = vec![short(foreign), short(own)];
        let (laid, _, dropped) = router.output(&mut world, &library, &rules);
        assert_eq!((laid.len(), dropped), (1, 1));
    }
}
