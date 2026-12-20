//! Where the copper of the pours is once the tracks are down.
//!
//! A pour is drawn as an outline and made as what is left of it: the outline
//! less a clearance round everything of another net. A track laid across it
//! cuts it, and a pad inside the outline can stand where no copper of the pour
//! reaches. Here the pour is the cells its copper covers, in the pieces it is
//! in, so that a pad the pour lost is an open connection like any other.
//!
//! A cell is copper of the pour when a disc of the pour's least width keeps
//! the clearance of the pour there, which is how a zone filler opens a fill.

use cypcb_core::{Nm, Point};
use cypcb_drc::rules::NetPad;
use cypcb_rules::constraints::DesignConstraints;
use cypcb_rules::RoutingRuleSet;
use cypcb_world::components::trace::Via;
use cypcb_world::components::{place_pad, PourFill, PourJoins, SpokesRun, Zone, ZoneOutline};
use cypcb_world::{BoardWorld, NetId};

use super::{Canvas, Cells, Net};
use crate::grid::index_to_layer;

/// One pour of a net the router joins.
struct Sheet {
    net: NetId,
    mark: u32,
    /// Which of the pour canvases says where its copper may be.
    canvas: usize,
}

/// A way from a terminal into a pour: copper when every cell of it is open,
/// and joined to the piece its last cell is in.
struct Touch {
    net: usize,
    terminal: usize,
    sheet: usize,
    nodes: Vec<u32>,
}

/// A pour before the board is drawn: what [`Poured::new`] makes sheets of.
pub(super) struct Plan {
    net: usize,
    zone: Zone,
    outline: Option<ZoneOutline>,
    fill: PourFill,
    given_up: cypcb_world::copper::GivenUp,
}

impl Plan {
    /// Half the least width of the pour, and what it keeps from other nets.
    pub(super) fn size(&self, nets: &[Net]) -> (i64, i64) {
        size_of(&self.fill, nets[self.net].clearance)
    }
}

fn size_of(fill: &PourFill, clearance: i64) -> (i64, i64) {
    (fill.min_width.0 / 2, fill.clearance.0.max(clearance))
}

/// How the pour is filled: as its file says, or by the figures of the house.
fn fill_of(world: &BoardWorld, pour: cypcb_world::Entity, house: &DesignConstraints) -> PourFill {
    world
        .ecs()
        .get::<PourFill>(pour)
        .copied()
        .unwrap_or(PourFill {
            clearance: house.min_copper_pour_clearance,
            min_width: house.min_trace_width,
            thermal_gap: house.thermal_relief_gap,
            spoke_width: house.thermal_relief_spoke_width,
            joins: PourJoins::Spokes,
            spokes: SpokesRun::ByTheBoard,
            islands: cypcb_world::components::Islands::Kept,
        })
}

/// How many canvases the pours of the board take at most.
pub(super) fn canvases(
    world: &mut BoardWorld,
    rules: &dyn RoutingRuleSet,
    house: &DesignConstraints,
) -> usize {
    let mut sizes: Vec<(i64, i64)> = Vec::new();
    for (entity, zone, _) in world.all_zones() {
        if let (true, Some(net)) = (zone.is_copper_pour(), zone.net) {
            let clearance = rules.constraints_for_net(net.id()).min_clearance.0;
            sizes.push(size_of(&fill_of(world, entity, house), clearance));
        }
    }
    sizes.sort_unstable();
    sizes.dedup();
    // And the two numbers kept for each cell, which are less than one.
    sizes.len() + usize::from(!sizes.is_empty())
}

/// The pours of the nets being routed.
pub(super) fn plans(world: &mut BoardWorld, nets: &[Net], house: &DesignConstraints) -> Vec<Plan> {
    let mut plans = Vec::new();
    for (entity, zone, outline) in world.all_zones() {
        if !zone.is_copper_pour() {
            continue;
        }
        let Some(net) = nets.iter().position(|net| Some(net.id) == zone.net) else {
            continue;
        };
        let fill = fill_of(world, entity, house);
        let given_up =
            cypcb_world::copper::given_up(world, &zone, outline.as_ref(), fill.clearance);
        plans.push(Plan {
            net,
            zone,
            outline,
            fill,
            given_up,
        });
    }
    plans
}

/// The copper of the pours on the grid.
#[derive(Default)]
pub(super) struct Poured {
    sheets: Vec<Sheet>,
    /// For each cell the pour it is the ground of, plus one, or 0.
    ground: Vec<u32>,
    /// Every cell that is ground of a pour, in order.
    all: Vec<u32>,
    touches: Vec<Touch>,
    /// Copper of the file with no pad joined to it, which joins the pieces it
    /// stands in: its net and its cells.
    bridges: Vec<(usize, Vec<u32>)>,
    /// For each cell the piece of copper it is in, plus one, or 0.
    piece: Vec<u32>,
    /// The cells of each piece.
    pub(super) pieces: Vec<Vec<u32>>,
}

impl Poured {
    /// `sizes` are those of the pour canvases, and `ends` the pads of each
    /// terminal of each net.
    pub(super) fn new(
        world: &mut BoardWorld,
        cells: &Cells,
        plans: Vec<Plan>,
        sizes: &[(i64, i64)],
        nets: &[Net],
        ends: &[Vec<Vec<&NetPad>>],
        before: &[(usize, Option<usize>, Vec<u32>)],
    ) -> Self {
        if plans.is_empty() {
            return Poured::default();
        }
        let plane = cells.plane();
        let mut poured = Poured {
            ground: vec![0; plane * cells.layers],
            piece: vec![0; plane * cells.layers],
            ..Poured::default()
        };
        for layer in 0..cells.layers {
            let cuts = cypcb_world::copper::pour_cuts(world, index_to_layer(layer));
            for (index, plan) in plans.iter().enumerate() {
                if plan.zone.layer_mask & (1 << layer) == 0 {
                    continue;
                }
                let lost: Vec<&Vec<Point>> = cuts
                    .iter()
                    .chain(plan.given_up.on(index_to_layer(layer)))
                    .collect();
                inside(cells, &plan.zone, plan.outline.as_ref(), |cell| {
                    let at = cells.at(cell);
                    let at = Point::new(Nm(at[0]), Nm(at[1]));
                    let ground = &mut poured.ground[layer * plane + cell];
                    if *ground == 0
                        && !lost
                            .iter()
                            .any(|area| cypcb_core::pour_shape::convex_contains(area, at))
                    {
                        *ground = index as u32 + 1;
                    }
                });
            }
        }
        for (index, plan) in plans.iter().enumerate() {
            let net = &nets[plan.net];
            let layers = (0..cells.layers).filter(|l| plan.zone.layer_mask & (1 << l) != 0);
            for layer in layers {
                for (terminal, pads) in ends[plan.net].iter().enumerate() {
                    for pad in pads.iter().filter(|pad| pad.mask & (1 << layer) != 0) {
                        for nodes in poured.joints(cells, plan, pad, layer) {
                            poured.touches.push(Touch {
                                net: plan.net,
                                terminal,
                                sheet: index,
                                nodes,
                            });
                        }
                    }
                }
            }
            poured.sheets.push(Sheet {
                net: net.id,
                mark: net.mark,
                canvas: sizes
                    .binary_search(&plan.size(nets))
                    .expect("the size of every pour is listed"),
            });
        }
        // A via of the file stands in the pour with its whole barrel.
        for (net, terminal, nodes) in before {
            let own = |node: &u32| {
                let sheet = (poured.ground[*node as usize] as usize).checked_sub(1)?;
                (plans[sheet].net == *net).then_some((sheet, *node))
            };
            let inside: Vec<(usize, u32)> = nodes.iter().filter_map(own).collect();
            match *terminal {
                Some(terminal) => poured
                    .touches
                    .extend(inside.into_iter().map(|(sheet, node)| Touch {
                        net: *net,
                        terminal,
                        sheet,
                        nodes: vec![node],
                    })),
                None => poured
                    .bridges
                    .push((*net, inside.into_iter().map(|(_, node)| node).collect())),
            }
        }
        poured.all = (0..poured.ground.len() as u32)
            .filter(|node| poured.ground[*node as usize] != 0)
            .collect();
        poured
    }

    /// The ways from a pad into the pour, with the gap round it taken from the
    /// ground where the pour keeps one.
    fn joints(&mut self, cells: &Cells, plan: &Plan, pad: &NetPad, layer: usize) -> Vec<Vec<u32>> {
        let plane = cells.plane();
        let joins = plan.fill.spokes.joined_by(pad.stated, plan.fill.joins);
        let solid = match joins {
            PourJoins::Solid => true,
            PourJoins::SpokesToDrilled => !pad.drilled,
            PourJoins::Spokes | PourJoins::Nothing => false,
        };
        let apart = |cell: usize| {
            let at = cells.at(cell);
            let at = Point::new(Nm(at[0]), Nm(at[1]));
            pad.distance_to(at, at)
        };
        // The copper of the pour starts half its least width past the gap.
        let reach = plan.fill.thermal_gap.0 + plan.fill.min_width.0 / 2;
        let (lo, hi) = pad.bounds();
        let grown = if solid { 0 } else { reach };
        let (first, last) = cells.within(
            [lo.x.0 - grown, lo.y.0 - grown],
            [hi.x.0 + grown, hi.y.0 + grown],
        );
        let mut found = Vec::new();
        for row in first[1]..=last[1] {
            for column in first[0]..=last[0] {
                let cell = (row * cells.width + column) as usize;
                let apart = apart(cell);
                if solid && apart == 0 {
                    found.push(vec![(layer * plane + cell) as u32]);
                } else if !solid && apart < reach {
                    self.ground[layer * plane + cell] = 0;
                }
            }
        }
        if solid || joins == PourJoins::Nothing {
            return found;
        }
        // A spoke leaves each side of the pad and ends where the pour begins.
        let middle = [
            (pad.centre.x.0 + cells.step / 2) / cells.step,
            (pad.centre.y.0 + cells.step / 2) / cells.step,
        ];
        // One cell further along the longer of its two ways at each step.
        let turn = plan.fill.spokes.first_spoke(pad.turn, pad.round);
        let way = place_pad(Point::ORIGIN, Point::new(Nm::from_mm(1.0), Nm(0)), turn);
        let (x, y) = (way.x.0 as f64, way.y.0 as f64);
        let longer = x.abs().max(y.abs());
        let (right, up) = (x / longer, y / longer);
        for (dx, dy) in [(right, up), (-up, right), (-right, -up), (up, -right)] {
            let mut nodes = Vec::new();
            for steps in 0.. {
                let along = |way: f64| (way * f64::from(steps)).round() as i64;
                let (x, y) = (middle[0] + along(dx), middle[1] + along(dy));
                if x < 0 || y < 0 || x >= i64::from(cells.width) || y >= i64::from(cells.height) {
                    break;
                }
                let cell = (y * i64::from(cells.width) + x) as usize;
                let apart = apart(cell);
                if apart > 0 {
                    nodes.push((layer * plane + cell) as u32);
                }
                if apart >= reach {
                    found.push(nodes);
                    break;
                }
            }
        }
        found
    }

    /// Fill the pours again round the copper that is down now, and tell each
    /// net which pieces are its own and which of its terminals they hold.
    pub(super) fn refill(&mut self, cells: &Cells, fills: &[Canvas], nets: &mut [Net]) {
        if self.sheets.is_empty() {
            return;
        }
        let (plane, width) = (cells.plane(), cells.width);
        let sheets = &self.sheets;
        let open = |sheet: usize, node: usize| {
            let sheet = &sheets[sheet];
            let canvas = &fills[sheet.canvas];
            canvas.possible(node, sheet.net.id()) && canvas.laid[node].only(sheet.mark)
        };
        self.piece.fill(0);
        self.pieces.clear();
        for net in nets.iter_mut() {
            net.fills.clear();
            net.joined.clear();
            net.bridged.clear();
        }
        for &start in &self.all {
            let sheet = self.ground[start as usize] as usize - 1;
            if self.piece[start as usize] != 0 || !open(sheet, start as usize) {
                continue;
            }
            let of = sheets[sheet].net;
            let number = self.pieces.len() as u32 + 1;
            self.piece[start as usize] = number;
            let mut found = vec![start];
            let mut next = 0;
            while next < found.len() {
                let at = found[next] as usize;
                next += 1;
                let cell = (at % plane) as i32;
                let (x, y) = (cell % width, cell / width);
                for (dx, dy) in super::WAYS {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < 0 || ny < 0 || nx >= width || ny >= cells.height {
                        continue;
                    }
                    let to = at - at % plane + (ny * width + nx) as usize;
                    let Some(there) = (self.ground[to] as usize).checked_sub(1) else {
                        continue;
                    };
                    if self.piece[to] == 0 && sheets[there].net == of && open(there, to) {
                        self.piece[to] = number;
                        found.push(to as u32);
                    }
                }
            }
            if let Some(net) = nets.iter_mut().find(|net| net.id == of) {
                net.fills.push(number - 1);
            }
            self.pieces.push(found);
        }
        for touch in &self.touches {
            let end = *touch.nodes.last().expect("a touch has an end") as usize;
            let (Some(piece), Some(there)) = (
                self.piece[end].checked_sub(1),
                (self.ground[end] as usize).checked_sub(1),
            ) else {
                continue;
            };
            let clear = || touch.nodes.iter().all(|n| open(touch.sheet, *n as usize));
            if sheets[there].net == nets[touch.net].id && clear() {
                nets[touch.net].joined.push((touch.terminal, piece));
            }
        }
        for (net, nodes) in &self.bridges {
            let mut pieces = nodes
                .iter()
                .filter_map(|node| self.piece[*node as usize].checked_sub(1));
            if let Some(first) = pieces.next() {
                let others = pieces.filter(|piece| *piece != first);
                nets[*net]
                    .bridged
                    .extend(others.map(|piece| (first, piece)));
            }
        }
    }

    /// How many pours there are.
    pub(super) fn pour_count(&self) -> usize {
        self.sheets.len()
    }

    /// The piece of copper of a pour this cell is in.
    pub(super) fn piece_at(&self, node: u32) -> Option<u32> {
        self.piece.get(node as usize)?.checked_sub(1)
    }
}

/// The cells these vias stand on, on every layer their barrels have copper on.
pub(super) fn cells_of_vias(cells: &Cells, vias: &[Via]) -> Vec<u32> {
    let mut nodes = Vec::new();
    for via in vias {
        let half = cells.step / 2;
        let (x, y) = (
            (via.position.x.0 + half) / cells.step,
            (via.position.y.0 + half) / cells.step,
        );
        if x < 0 || y < 0 || x >= cells.width.into() || y >= cells.height.into() {
            continue;
        }
        let cell = (y * i64::from(cells.width) + x) as usize;
        let mask = via.copper_mask();
        let layers = (0..cells.layers).filter(|l| mask & (1 << l) != 0);
        nodes.extend(layers.map(|l| (l * cells.plane() + cell) as u32));
    }
    nodes
}

/// Every cell of the plane whose centre is in the zone.
fn inside(cells: &Cells, zone: &Zone, outline: Option<&ZoneOutline>, mut each: impl FnMut(usize)) {
    let (lo, hi) = cells.within(
        [zone.bounds.min.x.0, zone.bounds.min.y.0],
        [zone.bounds.max.x.0, zone.bounds.max.y.0],
    );
    for row in lo[1]..=hi[1] {
        let Some(outline) = outline else {
            for column in lo[0]..=hi[0] {
                each((row * cells.width + column) as usize);
            }
            continue;
        };
        // Where the row goes in and out of the ring.
        let y = i64::from(row) * cells.step;
        let corners = outline.corners();
        let mut crossings: Vec<f64> = Vec::new();
        for (i, a) in corners.iter().enumerate() {
            let b = corners[(i + 1) % corners.len()];
            if (a.y.0 <= y) != (b.y.0 <= y) {
                let along = (y - a.y.0) as f64 / (b.y.0 - a.y.0) as f64;
                crossings.push(a.x.0 as f64 + along * (b.x.0 - a.x.0) as f64);
            }
        }
        crossings.sort_by(f64::total_cmp);
        for pair in crossings.chunks_exact(2) {
            let first = (pair[0] / cells.step as f64).ceil() as i32;
            let last = (pair[1] / cells.step as f64).floor() as i32;
            for column in first.max(lo[0])..=last.min(hi[0]) {
                each((row * cells.width + column) as usize);
            }
        }
    }
}
