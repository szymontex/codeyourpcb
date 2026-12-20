//! The copper a net has in its pours, as the sheets it is in.
//!
//! A pour is drawn as an outline and made as what is left of it. A rule that
//! asks whether a pad is joined asks this, and not whether the pad stands
//! inside the outline.

use std::collections::BTreeMap;

use cypcb_core::pour::PourOptions;
use cypcb_core::pour_shape::{comes_within, shape_bounds, shapes_touch};
use cypcb_core::{Nm, Point};
use cypcb_world::components::{Hatch, PourFill, PourJoins, SpokesRun};
use cypcb_world::copper::{middle_of_fill, FilledPour};
use cypcb_world::{BoardWorld, Entity};
use rstar::AABB;

use super::clearance::{aabb_distance, Copper, Polygon};
use crate::presets::DesignRules;

/// One sheet of copper on one layer.
pub(crate) struct Sheet {
    pub layer_mask: u32,
    pub bounds: AABB<[i64; 2]>,
    pieces: Vec<Piece>,
}

/// One convex piece of a sheet: the middles of the discs of copper that fit in
/// it, and the radius of those discs.
struct Piece {
    bounds: AABB<[i64; 2]>,
    ring: Vec<Point>,
    reach: i64,
    /// Which pour it is of.
    pour: Entity,
}

/// How far a corner rounded to a nanometre, twice, leaves two pieces of one
/// fill apart that share an edge.
const ROUNDED: i64 = 2;

impl Piece {
    fn new(ring: Vec<Point>, reach: i64, pour: Entity) -> Self {
        let b = shape_bounds(&ring);
        Piece {
            bounds: AABB::from_corners(
                [b.min.x.0 - reach, b.min.y.0 - reach],
                [b.max.x.0 + reach, b.max.y.0 + reach],
            ),
            ring,
            reach,
            pour,
        }
    }

    fn touches(&self, other: &Piece) -> bool {
        if aabb_distance(&self.bounds, &other.bounds) > 0 {
            return false;
        }
        // Pieces of one fill share an edge, or the copper between them is
        // narrower than the pour allows. Two fills stand half a width each
        // inside their own outlines.
        let apart = if self.pour == other.pour {
            ROUNDED
        } else {
            self.reach + other.reach
        };
        shapes_touch(&self.ring, &other.ring)
            || Polygon::new(&self.ring)
                .to_polygon(&Polygon::new(&other.ring))
                .1
                <= apart
    }
}

impl Sheet {
    /// Whether a track from `a` to `b` touches the sheet.
    pub fn touches_segment(&self, a: Point, b: Point, half_width: i64) -> bool {
        let bounds = AABB::from_corners(
            [a.x.0.min(b.x.0) - half_width, a.y.0.min(b.y.0) - half_width],
            [a.x.0.max(b.x.0) + half_width, a.y.0.max(b.y.0) + half_width],
        );
        self.near(bounds)
            .any(|piece| comes_within(&piece.ring, a, b, Nm(piece.reach + half_width + 1)))
    }

    pub fn touches_copper(&self, copper: &Copper) -> bool {
        self.near(copper.bounds())
            .any(|piece| Polygon::new(&piece.ring).to_copper(copper).1 <= piece.reach)
    }

    pub fn touches_polygon(&self, polygon: &Polygon, bounds: AABB<[i64; 2]>) -> bool {
        self.near(bounds)
            .any(|piece| Polygon::new(&piece.ring).to_polygon(polygon).1 <= piece.reach)
    }

    fn near(&self, bounds: AABB<[i64; 2]>) -> impl Iterator<Item = &Piece> + '_ {
        self.pieces
            .iter()
            .filter(move |piece| aabb_distance(&piece.bounds, &bounds) == 0)
    }
}

/// How a pour is filled: as its file says, or by the figures of the house.
fn fill_of(world: &BoardWorld, pour: Entity, rules: &DesignRules) -> PourFill {
    world
        .ecs()
        .get::<PourFill>(pour)
        .copied()
        .unwrap_or(PourFill {
            clearance: rules.min_copper_pour_clearance,
            min_width: rules.min_trace_width,
            thermal_gap: rules.thermal_relief_gap,
            spoke_width: rules.thermal_relief_spoke_width,
            joins: PourJoins::Spokes,
            spokes: SpokesRun::ByTheBoard,
        })
}

/// The sheets of copper each net has in its pours.
///
/// What no plane is in is left out: the stubs of spokes that end in nothing
/// join no pad to a pour.
pub(crate) fn sheets(world: &mut BoardWorld, rules: &DesignRules) -> BTreeMap<u32, Vec<Sheet>> {
    let library = world.footprints().clone();
    let layers = world.copper_layers();
    // The pieces of each net on each layer, and which of them are plane.
    let mut copper: BTreeMap<(u32, u32), Vec<(Piece, bool)>> = BTreeMap::new();
    for (entity, zone, outline) in world.all_zones() {
        let (true, Some(net)) = (zone.is_copper_pour(), zone.net) else {
            continue;
        };
        let fill = fill_of(world, entity, rules);
        let hatch = world.ecs().get::<Hatch>(entity).copied();
        let options = PourOptions {
            clearance: fill.clearance,
            edge_clearance: rules.min_edge_clearance,
            thermal_gap: fill.thermal_gap,
            spoke_width: fill.spoke_width,
        };
        let reach = if hatch.is_some() {
            0
        } else {
            fill.min_width.0 / 2
        };
        for &layer in &layers {
            let mask = layer.to_copper_mask();
            if zone.layer_mask & mask == 0 {
                continue;
            }
            let filled = middle_of_fill(
                world,
                &library,
                layer,
                (&zone, outline.as_ref(), hatch),
                &options,
                ((fill.joins, fill.spokes), fill.min_width),
            );
            let (plane, spokes) = as_shapes(&filled);
            let own = copper.entry((net.id(), mask)).or_default();
            own.extend(
                plane
                    .into_iter()
                    .map(|ring| (Piece::new(ring, reach, entity), true)),
            );
            own.extend(
                spokes
                    .into_iter()
                    .map(|ring| (Piece::new(ring, reach, entity), false)),
            );
        }
    }

    let mut sheets: BTreeMap<u32, Vec<Sheet>> = BTreeMap::new();
    for ((net, layer_mask), pieces) in copper {
        let group = joined(
            pieces.len(),
            |i| pieces[i].0.bounds,
            |i, j| pieces[i].0.touches(&pieces[j].0),
        );
        let mut of_group: BTreeMap<usize, (Vec<Piece>, bool)> = BTreeMap::new();
        for ((piece, plane), group) in pieces.into_iter().zip(group) {
            let sheet = of_group.entry(group).or_default();
            sheet.0.push(piece);
            sheet.1 |= plane;
        }
        let whole = of_group.into_values().filter(|(_, plane)| *plane);
        sheets
            .entry(net)
            .or_default()
            .extend(whole.map(|(pieces, _)| {
                let mut bounds = pieces[0].bounds;
                for piece in &pieces[1..] {
                    rstar::Envelope::merge(&mut bounds, &piece.bounds);
                }
                Sheet {
                    layer_mask,
                    bounds,
                    pieces,
                }
            }));
    }
    sheets
}

/// For each of `count` pieces the lowest index of a piece it is joined to.
///
/// A fill of a large board is thousands of pieces and each of them touches a
/// few. They are asked in the order of their left sides, each against those
/// that are not yet behind it.
pub(crate) fn joined(
    count: usize,
    bounds: impl Fn(usize) -> AABB<[i64; 2]>,
    touches: impl Fn(usize, usize) -> bool,
) -> Vec<usize> {
    fn root(parent: &mut [usize], mut at: usize) -> usize {
        while parent[at] != at {
            parent[at] = parent[parent[at]];
            at = parent[at];
        }
        at
    }
    let boxes: Vec<AABB<[i64; 2]>> = (0..count).map(bounds).collect();
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by_key(|i| boxes[*i].lower()[0]);
    let mut parent: Vec<usize> = (0..count).collect();
    let mut open: Vec<usize> = Vec::new();
    for i in order {
        open.retain(|j| boxes[*j].upper()[0] >= boxes[i].lower()[0]);
        for &j in &open {
            let apart = boxes[i].lower()[1] > boxes[j].upper()[1]
                || boxes[j].lower()[1] > boxes[i].upper()[1];
            if apart {
                continue;
            }
            let (a, b) = (root(&mut parent, i), root(&mut parent, j));
            if a != b && touches(i, j) {
                parent[a.max(b)] = a.min(b);
            }
        }
        open.push(i);
    }
    (0..count).map(|i| root(&mut parent, i)).collect()
}

/// A fill as convex pieces and spokes alone: its rectangles as the rings of
/// their corners, then the convex pieces it already has.
pub(crate) fn as_shapes(filled: &FilledPour) -> (Vec<Vec<Point>>, Vec<Vec<Point>>) {
    let ring = |rect: &cypcb_core::Rect| {
        vec![
            rect.min,
            Point::new(rect.max.x, rect.min.y),
            rect.max,
            Point::new(rect.min.x, rect.max.y),
        ]
    };
    let join = |rects: &[cypcb_core::Rect], shapes: &[Vec<Point>]| -> Vec<Vec<Point>> {
        rects
            .iter()
            .map(ring)
            .chain(shapes.iter().cloned())
            .collect()
    };
    (
        join(&filled.pieces, &filled.shapes),
        join(&filled.spokes, &filled.spoke_shapes),
    )
}
