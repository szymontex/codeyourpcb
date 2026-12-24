//! What a copper pour becomes, once the board it sits on is taken into account.
//!
//! A zone as written is a rectangle and a net. The copper it turns into is that
//! rectangle minus every other piece of copper on the layer, each grown by the
//! clearance the fabricator demands - and minus a smaller gap around the pads
//! it is meant to reach, bridged by thermal spokes so those pads can still be
//! soldered.
//!
//! This lives beside the world rather than in the exporter because two places
//! need the same answer. The exporter writes those rectangles into Gerber, and
//! the viewer draws them on screen. When the two computed it separately, the
//! screen showed a plain rectangle and the fabricator got copper cut around
//! every pad - the same board, disagreeing with itself.

use crate::components::{place_pad, PadShape, Rotation};
use cypcb_core::pour::{self, PourOptions};
use cypcb_core::{Nm, Point, Rect};

use crate::components::trace::{Trace, Via};
use crate::components::zone::{
    Hatch, Islands, PadsJoinedBy, PourFill, PourJoins, PourPriority, PourStated, SpokesRun, Zone,
    ZoneOutline,
};
use crate::components::{same_net, BoardEdge, KeepoutKind, Layer, NetId};
use crate::footprint::{FootprintLibrary, PadDef};
use crate::world::BoardWorld;
use bevy_ecs::entity::Entity;

/// The copper one pour becomes, as the rectangles that get made.
///
/// Split so a caller can tell the plane from the bridges into it: the exporter
/// emits both as regions, and a viewer may want to draw them differently.
#[derive(Debug, Clone, Default)]
pub struct FilledPour {
    /// The plane itself, cut around foreign copper and around its own pads.
    pub pieces: Vec<Rect>,
    /// Thermal spokes, clipped to the zone and to the copper they may occupy.
    pub spokes: Vec<Rect>,
    /// The plane of a pour drawn as a polygon: convex pieces, a ring of corners
    /// each. Empty for a rectangle, whose plane is `pieces`.
    pub shapes: Vec<Vec<Point>>,
    /// The spokes of a pour drawn as a polygon, cut to its ring.
    pub spoke_shapes: Vec<Vec<Point>>,
}

impl FilledPour {
    /// Every rectangle in this pour, plane and spokes alike.
    pub fn all(&self) -> impl Iterator<Item = &Rect> {
        self.pieces.iter().chain(self.spokes.iter())
    }

    /// Every convex piece of a polygon pour, plane and spokes alike.
    pub fn all_shapes(&self) -> impl Iterator<Item = &Vec<Point>> {
        self.shapes.iter().chain(self.spoke_shapes.iter())
    }
}

/// The copper pours on a layer that are drawn as a polygon, in the order the
/// board holds them.
///
/// A pour that carries a [`Hatch`] is left out: a mesh is cut from rectangles
/// and nothing here cuts one from a ring, and filling it solid would put copper
/// where a mesh was asked for. The importer never gives an outlined zone a
/// hatch and the language has no polygon, so no board reaches this today; the
/// refusal is here so that one that does is not drawn as a sheet.
///
/// A pour whose outline crosses itself is left out too, for the reason the
/// importer refuses one: it has no one area to cut copper from.
pub fn outlined_pours(
    world: &mut BoardWorld,
    layer: Layer,
) -> Vec<(bevy_ecs::entity::Entity, Zone, ZoneOutline)> {
    let mask = layer.to_copper_mask();
    let rows: Vec<_> = world
        .outlined_zones()
        .into_iter()
        .filter(|(_, zone, outline)| {
            zone.is_copper_pour() && zone.layer_mask & mask != 0 && outline.is_simple()
        })
        .collect();
    rows.into_iter()
        .filter(|(entity, _, _)| world.ecs().get::<Hatch>(*entity).is_none())
        .collect()
}

/// The areas that keep a pour out of this layer: every keepout that forbids
/// copper pour, as convex pieces. The five-kind keepout is one of them, as it
/// is for KiCad.
///
/// The fill is cut away from the area's outline with no gap, as KiCad's zone
/// filler cuts it (`zone_filler.cpp`, "Keepouts use outline with no
/// clearance"): the clearance a pour keeps is from copper, and a rule area is
/// not copper.
pub fn pour_cuts(world: &mut BoardWorld, layer: Layer) -> Vec<Vec<Point>> {
    use cypcb_core::pour_shape;

    let mask = layer.to_copper_mask();
    let mut cuts = Vec::new();
    for (entity, zone, outline) in world.all_zones() {
        if zone.layer_mask & mask == 0 || !world.forbids(entity, &zone, KeepoutKind::Pour) {
            continue;
        }
        match outline {
            Some(outline) => cuts.extend(pour_shape::convex_pieces(outline.corners())),
            None => cuts.push(vec![
                zone.bounds.min,
                Point::new(zone.bounds.max.x, zone.bounds.min.y),
                zone.bounds.max,
                Point::new(zone.bounds.min.x, zone.bounds.max.y),
            ]),
        }
    }
    cuts
}

/// The ground a pour gives up to pours of other nets with a higher priority.
#[derive(Debug, Clone, Default)]
pub struct GivenUp {
    /// Convex areas, each with the copper layers it is given up on.
    areas: Vec<(u32, Vec<Point>)>,
    /// The copper layers the board has.
    board: u32,
}

impl GivenUp {
    /// The areas given up on a layer.
    pub fn on(&self, layer: Layer) -> impl Iterator<Item = &Vec<Point>> {
        let mask = layer.to_copper_mask();
        self.areas
            .iter()
            .filter(move |(layers, _)| layers & mask != 0)
            .map(|(_, area)| area)
    }

    /// Whether the pour keeps the point on one of these layers at least. A
    /// layer the board does not have keeps nothing: a drilled pad and a pour
    /// on `all` both name every layer there could be.
    pub fn keeps(&self, layers: u32, at: Point) -> bool {
        if self.areas.is_empty() {
            return true;
        }
        let lost = self
            .areas
            .iter()
            .filter(|(_, area)| cypcb_core::pour_shape::convex_contains(area, at))
            .fold(0, |lost, (layers, _)| lost | layers);
        layers & self.board & !lost != 0
    }
}

/// The ground this pour gives up: the outline of every pour of another net
/// that shares a layer with it and has a higher [`PourPriority`], grown by
/// `clearance`.
///
/// The higher pour's outline and not its copper, so where the higher pour is
/// itself cut away nothing is poured: less copper than KiCad leaves, never a
/// short.
pub fn given_up(
    world: &mut BoardWorld,
    zone: &Zone,
    outline: Option<&ZoneOutline>,
    clearance: Nm,
) -> GivenUp {
    use cypcb_core::pour_shape;

    let pours: Vec<(u32, Zone, Option<ZoneOutline>)> = world
        .all_zones()
        .into_iter()
        .filter(|(_, other, _)| other.is_copper_pour())
        .map(|(entity, other, ring)| {
            let priority = world.ecs().get::<PourPriority>(entity);
            (priority.map_or(0, |p| p.0), other, ring)
        })
        .collect();
    let own = pours
        .iter()
        .find(|(_, other, ring)| {
            other.net == zone.net
                && other.layer_mask == zone.layer_mask
                && other.bounds == zone.bounds
                && ring.as_ref() == outline
        })
        .map_or(0, |(priority, _, _)| *priority);

    let inner = world
        .board_info()
        .map_or(0, |(_, stack)| stack.count.saturating_sub(2));
    let board = (0..inner).fold(
        Layer::TopCopper.to_copper_mask() | Layer::BottomCopper.to_copper_mask(),
        |mask, n| mask | Layer::Inner(n).to_copper_mask(),
    );

    let mut areas = Vec::new();
    for (priority, other, ring) in &pours {
        let shared = other.layer_mask & zone.layer_mask;
        if *priority <= own || other.net == zone.net || shared == 0 {
            continue;
        }
        match ring {
            // A box grown is a box, and a rectangle cut by it stays rectangles.
            None => areas.push((shared, ring_of(pour::grown(other.bounds, clearance)))),
            Some(ring) => areas.extend(
                pour_shape::convex_pieces(ring.corners())
                    .iter()
                    .map(|piece| (shared, pour_shape::grown_piece(piece, clearance))),
            ),
        }
    }
    GivenUp { areas, board }
}

/// The rectangle a convex piece is, when it is one that sits square to the axes.
fn as_rect(piece: &[Point]) -> Option<Rect> {
    let bounds = cypcb_core::pour_shape::shape_bounds(piece);
    let box_twice_area = 2
        * i128::from(bounds.max.x.0 - bounds.min.x.0)
        * i128::from(bounds.max.y.0 - bounds.min.y.0);
    (piece.len() == 4 && cypcb_core::pour_shape::twice_area(piece).abs() == box_twice_area)
        .then_some(bounds)
}

/// A rectangle as the ring of its corners, counter-clockwise.
fn ring_of(rect: Rect) -> Vec<Point> {
    vec![
        rect.min,
        Point::new(rect.max.x, rect.min.y),
        rect.max,
        Point::new(rect.min.x, rect.max.y),
    ]
}

/// Where a pour is held: inside the board, outside every cutout, and the
/// fab's edge distance from every edge there is.
///
/// KiCad clips the fill to the board outline with its holes
/// (`zone_filler.cpp:409-410`, `zone.cpp:1558-1564`) and knocks every
/// Edge.Cuts shape out of it - the outline and each cutout alike - by the edge
/// clearance (`zone_filler.cpp:2172-2180`). This is the same, on the edge the
/// checks and the files already read: [`BoardEdge`].
struct BoardHold {
    edge: BoardEdge,
    gap: Nm,
    /// The board's own rectangle shrunk by the gap, when the board is one
    /// rectangle with nothing cut out of it. Every cut is then a rectangle cut
    /// and a pour made of rectangles stays made of them.
    inset: Option<Option<Rect>>,
    outer: Vec<Vec<Point>>,
    cutouts: Vec<Vec<Vec<Point>>>,
    /// Every edge of every ring, and the corners where a disc is needed.
    edges: Vec<(Point, Point)>,
    corners: Vec<Point>,
}

impl BoardHold {
    /// The hold of this board, or `None` where the board has no size: a file
    /// whose outline never closed is a board with no edge to hold a pour to.
    fn of(world: &BoardWorld, gap: Nm) -> Option<BoardHold> {
        use cypcb_core::pour_shape;

        let (size, _) = world.board_info()?;
        if size.width.0 <= 0 || size.height.0 <= 0 {
            return None;
        }
        let edge = BoardEdge::of(world).unwrap_or_else(|| {
            BoardEdge::new(
                ring_of(Rect::new(
                    Point::ORIGIN,
                    Point::new(size.width, size.height),
                )),
                Vec::new(),
            )
        });
        let inset = if edge.cutouts().is_empty() {
            as_rect(edge.outer()).map(|bounds| {
                let (lo, hi) = (
                    Point::new(Nm(bounds.min.x.0 + gap.0), Nm(bounds.min.y.0 + gap.0)),
                    Point::new(Nm(bounds.max.x.0 - gap.0), Nm(bounds.max.y.0 - gap.0)),
                );
                (lo.x.0 < hi.x.0 && lo.y.0 < hi.y.0).then(|| Rect::new(lo, hi))
            })
        } else {
            None
        };
        let outer = pour_shape::convex_pieces(edge.outer());
        let cutouts = edge
            .cutouts()
            .iter()
            .map(|ring| pour_shape::convex_pieces(ring))
            .collect();
        let edges: Vec<(Point, Point)> = edge.edges().collect();

        // A disc is needed where the board turns away from the copper: the
        // band round each side leaves a wedge there that is nearer than the
        // gap. With the board on the left of every ring, that is a right turn.
        let mut corners = Vec::new();
        for (index, ring) in edge.rings().enumerate() {
            let board_on_left = (pour_shape::twice_area(ring) > 0) == (index == 0);
            for i in 0..ring.len() {
                let (before, at, after) = (
                    ring[(i + ring.len() - 1) % ring.len()],
                    ring[i],
                    ring[(i + 1) % ring.len()],
                );
                let turn = (i128::from(at.x.0) - i128::from(before.x.0))
                    * (i128::from(after.y.0) - i128::from(at.y.0))
                    - (i128::from(at.y.0) - i128::from(before.y.0))
                        * (i128::from(after.x.0) - i128::from(at.x.0));
                if (turn < 0) == board_on_left && turn != 0 {
                    corners.push(at);
                }
            }
        }
        Some(BoardHold {
            edge,
            gap,
            inset,
            outer,
            cutouts,
            edges,
            corners,
        })
    }

    /// One convex piece of a pour, held to the board.
    ///
    /// A piece that lies wholly inside and no nearer than the gap to any edge
    /// comes back as it is; one wholly outside, or inside a cutout, is gone.
    fn hold_piece(&self, piece: &[Point]) -> Vec<Vec<Point>> {
        use cypcb_core::pour_shape;

        let near: Vec<(Point, Point)> = self
            .edges
            .iter()
            .copied()
            .filter(|(a, b)| pour_shape::comes_within(piece, *a, *b, self.gap))
            .collect();
        if near.is_empty() {
            return if self.edge.contains(piece[0]) {
                vec![piece.to_vec()]
            } else {
                Vec::new()
            };
        }

        let mut pieces: Vec<Vec<Point>> = self
            .outer
            .iter()
            .filter_map(|part| pour_shape::intersect_convex(piece, part))
            .collect();
        for cutout in self.cutouts.iter().flatten() {
            pieces = pour_shape::cut_pieces_by(pieces, cutout);
        }
        for (a, b) in &near {
            if let Some(band) = pour_shape::segment_band(*a, *b, self.gap) {
                pieces = pour_shape::cut_pieces_by(pieces, &band);
            }
        }
        for corner in &self.corners {
            if near.iter().any(|(a, b)| a == corner || b == corner) {
                pieces =
                    pour_shape::cut_pieces_by(pieces, &pour_shape::disc_around(*corner, self.gap));
            }
        }
        pieces
    }

    /// A pour made of rectangles, held to the board: the rectangles that are
    /// still rectangles, and the convex pieces of the ones that are not.
    fn hold_rects(&self, rects: Vec<Rect>) -> (Vec<Rect>, Vec<Vec<Point>>) {
        if let Some(inset) = self.inset {
            let kept = inset
                .map(|inset| {
                    rects
                        .iter()
                        .filter_map(|r| pour::intersect(*r, inset))
                        .collect()
                })
                .unwrap_or_default();
            return (kept, Vec::new());
        }
        let mut kept = Vec::new();
        let mut shapes = Vec::new();
        for rect in rects {
            let ring = ring_of(rect);
            let held = self.hold_piece(&ring);
            if held.len() == 1 && held[0] == ring {
                kept.push(rect);
            } else {
                shapes.extend(held);
            }
        }
        (kept, shapes)
    }

    /// A pour made of convex pieces, held to the board.
    fn hold_shapes(&self, shapes: Vec<Vec<Point>>) -> Vec<Vec<Point>> {
        if let Some(inset) = self.inset {
            return shapes
                .into_iter()
                .filter_map(|piece| {
                    let bounds = cypcb_core::pour_shape::shape_bounds(&piece);
                    let inset = inset?;
                    if bounds.min.x.0 >= inset.min.x.0
                        && bounds.min.y.0 >= inset.min.y.0
                        && bounds.max.x.0 <= inset.max.x.0
                        && bounds.max.y.0 <= inset.max.y.0
                    {
                        Some(piece)
                    } else {
                        cypcb_core::pour_shape::clip_to_rect(&piece, inset)
                    }
                })
                .collect();
        }
        shapes
            .into_iter()
            .flat_map(|piece| self.hold_piece(&piece))
            .collect()
    }
}

/// Fill one pour that is drawn as a polygon against the board it sits on.
///
/// The same pour as [`fill_zone`] makes of a rectangle, cut from the ring and
/// not from its box: the ring minus every foreign piece of copper grown by the
/// clearance, minus the thermal gap round the pads of its own net, bridged by
/// spokes cut to the ring.
pub fn fill_outlined_zone(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    layer: Layer,
    zone: &Zone,
    outline: &ZoneOutline,
    options: &PourOptions,
) -> FilledPour {
    let joins = (PourJoins::Spokes, SpokesRun::ByTheBoard);
    fill_ring_joined(world, library, layer, (zone, outline), options, joins)
}

/// The centres of the discs of `least_width` that fit in the copper a pour has
/// on a layer: two places of the pour are joined by copper no narrower than
/// that when one sheet of these holds both.
///
/// A pour is not copper wherever its fill is wider than nothing. KiCad takes
/// out what is narrower than the least width of the zone, and a fab cannot etch
/// it, so a plane that hangs on a sliver is two planes. Spokes are in
/// `spokes` and `spoke_shapes`, as in any fill.
pub fn middle_of_fill(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    layer: Layer,
    (zone, outline, hatch): (&Zone, Option<&ZoneOutline>, Option<Hatch>),
    options: &PourOptions,
    (joins, least_width): (PadJoins, Nm),
) -> FilledPour {
    use cypcb_core::pour_shape;

    // A mesh is lines of its own width, and stays whole.
    let half = match hatch {
        Some(_) => 0,
        None => least_width.0 / 2,
    };
    let more = |figure: Nm| Nm(figure.0 + half);
    let options = PourOptions {
        clearance: more(options.clearance),
        edge_clearance: more(options.edge_clearance),
        thermal_gap: more(options.thermal_gap),
        spoke_width: Nm((options.spoke_width.0 - 2 * half).max(2)),
    };
    let mut filled = match outline {
        Some(outline) => fill_ring_joined(world, library, layer, (zone, outline), &options, joins),
        None => fill_box_joined(world, library, layer, (zone, hatch), &options, joins),
    };
    if half == 0 {
        return filled;
    }
    let corners = outline.map_or_else(|| ring_of(zone.bounds), |o| o.corners().to_vec());
    for (index, from) in corners.iter().enumerate() {
        let to = corners[(index + 1) % corners.len()];
        if from.x == to.x || from.y == to.y {
            let strip = pour::grown(Rect::from_points(*from, to), Nm(half));
            let cut = |rects: Vec<Rect>| -> Vec<Rect> {
                let left = |rect| pour::fill(rect, &[strip], Nm::ZERO);
                rects.into_iter().flat_map(left).collect()
            };
            filled.pieces = cut(filled.pieces);
            filled.spokes = cut(filled.spokes);
            filled.shapes = pour_shape::cut_pieces(filled.shapes, strip);
            filled.spoke_shapes = pour_shape::cut_pieces(filled.spoke_shapes, strip);
            continue;
        }
        let strip = pour_shape::cut_round(&[*from, to], Nm(half));
        filled.shapes = pour_shape::cut_pieces_by(filled.shapes, &strip);
        filled.spoke_shapes = pour_shape::cut_pieces_by(filled.spoke_shapes, &strip);
    }
    filled
}

fn fill_ring_joined(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    layer: Layer,
    (zone, outline): (&Zone, &ZoneOutline),
    options: &PourOptions,
    (joins, run): PadJoins,
) -> FilledPour {
    use cypcb_core::pour_shape;

    let (foreign, own_pads) = copper_in_the_way(world, library, layer, zone.net);
    let own_pads: Vec<OwnPad> = own_pads
        .into_iter()
        .filter(|pad| !pad.is_solid((joins, run)))
        .collect();
    let ring = pour_shape::convex_pieces(outline.corners());
    let gaps: Vec<Vec<Point>> = own_pads
        .iter()
        .map(|pad| pad.copper.grown(options.thermal_gap))
        .collect();
    let mut shapes = pour_shape::cut_pieces_by_each(ring.clone(), &gaps);

    let mut spoke_shapes = Vec::new();
    for pad in own_pads
        .iter()
        .filter(|pad| pad.joined_by((joins, run)) != PourJoins::Nothing)
    {
        if let Some(bars) = pad.slanted_spokes(run, options) {
            let of_ring = |bar: &Vec<Point>| {
                let inside = ring.iter();
                let inside = inside.filter_map(|piece| pour_shape::intersect_convex(piece, bar));
                inside.collect::<Vec<_>>()
            };
            spoke_shapes.extend(bars.iter().flat_map(of_ring));
            continue;
        }
        for spoke in pour::thermal_spokes(pad.copper.bounds(), options) {
            let inside = ring
                .iter()
                .filter_map(|piece| pour_shape::clip_to_rect(piece, spoke));
            spoke_shapes.extend(inside);
        }
    }

    // The rule areas that keep a pour out, and the ground of pours that come
    // before it, taken out of the plane and its bridges alike.
    let given_up = given_up(world, zone, Some(outline), options.clearance);
    let mut cuts = pour_cuts(world, layer);
    cuts.extend(foreign.grown(options.clearance));
    cuts.extend(given_up.on(layer).cloned());
    shapes = pour_shape::cut_pieces_by_each(shapes, &cuts);
    spoke_shapes = pour_shape::cut_pieces_by_each(spoke_shapes, &cuts);

    // And the board's own edge, and its cutouts.
    if let Some(hold) = BoardHold::of(world, options.edge_clearance) {
        shapes = hold.hold_shapes(shapes);
        spoke_shapes = hold.hold_shapes(spoke_shapes);
    }

    FilledPour {
        shapes,
        spoke_shapes,
        ..FilledPour::default()
    }
}

/// Fill one pour by the figures its own file states, where it states them, and
/// by `house` where it does not. The Gerber, the handoff document, `pour-island`
/// and the screen make the copper of a pour by this; the least width is not
/// taken out here.
/// How a pour is filled: as its KiCad zone says, as its `.cypcb` says over the
/// figures of `house`, or by `house`.
pub fn fill_of(world: &BoardWorld, pour: Entity, house: PourFill) -> PourFill {
    let ecs = world.ecs();
    if let Some(fill) = ecs.get::<PourFill>(pour) {
        return *fill;
    }
    ecs.get::<PourStated>(pour)
        .map_or(house, |stated| stated.over(house))
}

pub fn fill_pour(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    layer: Layer,
    pour: Entity,
    (zone, outline, hatch): (&Zone, Option<&ZoneOutline>, Option<Hatch>),
    house: &PourOptions,
) -> FilledPour {
    let fill = fill_of(
        world,
        pour,
        PourFill {
            clearance: house.clearance,
            min_width: Nm::ZERO,
            thermal_gap: house.thermal_gap,
            spoke_width: house.spoke_width,
            joins: PourJoins::Spokes,
            spokes: SpokesRun::ByTheBoard,
            islands: Islands::Kept,
        },
    );
    let options = PourOptions {
        clearance: fill.clearance,
        thermal_gap: fill.thermal_gap,
        spoke_width: fill.spoke_width,
        ..*house
    };
    let joins = (fill.joins, fill.spokes);
    let filled = match outline {
        Some(outline) => fill_ring_joined(world, library, layer, (zone, outline), &options, joins),
        None => fill_box_joined(world, library, layer, (zone, hatch), &options, joins),
    };
    let least = match fill.islands {
        Islands::Kept => return filled,
        Islands::Removed => None,
        Islands::RemovedBelow(area) => Some(i128::from(area) * 1_000_000),
    };
    without_islands(world, library, layer, zone.net, filled, least)
}

/// `filled` less every island in it smaller than `least` square nanometres, or
/// every island at all.
fn without_islands(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    layer: Layer,
    net: Option<NetId>,
    mut filled: FilledPour,
    least: Option<i128>,
) -> FilledPour {
    let rings: Vec<Vec<Point>> = filled
        .pieces
        .iter()
        .map(|piece| ring_of(*piece))
        .chain(filled.shapes.iter().cloned())
        .collect();
    let mut joins: Vec<Vec<Point>> = filled
        .spokes
        .iter()
        .map(|spoke| ring_of(*spoke))
        .chain(filled.spoke_shapes.iter().cloned())
        .collect();
    joins.extend(own_copper(world, library, layer, net));
    let mut gone = vec![false; rings.len()];
    for island in islands_among(&rings, &joins) {
        let area: i128 = island.iter().map(|at| area_of(&rings[*at])).sum();
        if least.is_none_or(|least| area < least) {
            for at in island {
                gone[at] = true;
            }
        }
    }
    let count = filled.pieces.len();
    let mut at = 0..;
    filled.pieces.retain(|_| !gone[at.next().unwrap_or(0)]);
    let mut at = count..;
    filled.shapes.retain(|_| !gone[at.next().unwrap_or(0)]);
    filled
}

/// The area a ring of corners closes, in square nanometres.
fn area_of(ring: &[Point]) -> i128 {
    let twice: i128 = ring
        .iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(a, b)| i128::from(a.x.0) * i128::from(b.y.0) - i128::from(b.x.0) * i128::from(a.y.0))
        .sum();
    twice.abs() / 2
}

/// The sheets of touching copper among `pieces` that none of `joins` touches,
/// each as the indices of its pieces with the lowest first.
pub fn islands_among(pieces: &[Vec<Point>], joins: &[Vec<Point>]) -> Vec<Vec<usize>> {
    use cypcb_core::pour_shape::{shape_bounds, shapes_touch};
    // A join stands after the pieces, so the lowest index of a sheet is a
    // piece wherever the sheet has one.
    let shape = |index: usize| {
        pieces
            .get(index)
            .unwrap_or_else(|| &joins[index - pieces.len()])
    };
    let sheet_of = joined(
        pieces.len() + joins.len(),
        |index| {
            let b = shape_bounds(shape(index));
            rstar::AABB::from_corners([b.min.x.0, b.min.y.0], [b.max.x.0, b.max.y.0])
        },
        |i, j| shapes_touch(shape(i), shape(j)),
    );
    let mut reached = vec![false; pieces.len() + joins.len()];
    for sheet in &sheet_of[pieces.len()..] {
        reached[*sheet] = true;
    }
    let mut islands: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for (index, sheet) in sheet_of.iter().enumerate().take(pieces.len()) {
        if !reached[*sheet] {
            islands.entry(*sheet).or_default().push(index);
        }
    }
    islands.into_values().collect()
}

/// The copper of `net` on `layer` that a pour of it stands on: its pads, its
/// vias and its tracks, each as a ring of corners.
pub fn own_copper(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    layer: Layer,
    net: Option<NetId>,
) -> Vec<Vec<Point>> {
    if net.is_none() {
        return Vec::new();
    }
    let (_, pads) = copper_in_the_way(world, library, layer, net);
    let mut own: Vec<Vec<Point>> = pads.iter().map(|pad| pad.copper.grown(Nm::ZERO)).collect();
    let traces: Vec<Trace> = crate::in_build_order::<&Trace>(world.ecs_mut())
        .into_iter()
        .cloned()
        .collect();
    for trace in traces {
        if trace.layer != layer || !same_net(trace.net_id, net) {
            continue;
        }
        for (segment, width) in trace.strokes() {
            let half = Nm(width.0 / 2);
            own.extend(cypcb_core::pour_shape::segment_band(
                segment.start,
                segment.end,
                half,
            ));
            for end in [segment.start, segment.end] {
                own.push(Land::disc(end, half).grown(Nm::ZERO));
            }
        }
    }
    let vias: Vec<Via> = crate::in_build_order::<&Via>(world.ecs_mut())
        .into_iter()
        .copied()
        .collect();
    for via in vias.iter().filter(|via| same_net(via.net_id, net)) {
        let radius = Nm(via.outer_diameter.0 / 2);
        own.push(Land::disc(via.position, radius).grown(Nm::ZERO));
    }
    own
}

/// For each of `count` pieces the lowest index of a piece it is joined to.
///
/// A fill of a large board is thousands of pieces and each of them touches a
/// few. They are asked in the order of their left sides, each against those
/// that are not yet behind it.
pub fn joined(
    count: usize,
    bounds: impl Fn(usize) -> rstar::AABB<[i64; 2]>,
    touches: impl Fn(usize, usize) -> bool,
) -> Vec<usize> {
    fn root(parent: &mut [usize], mut at: usize) -> usize {
        while parent[at] != at {
            parent[at] = parent[parent[at]];
            at = parent[at];
        }
        at
    }
    let boxes: Vec<rstar::AABB<[i64; 2]>> = (0..count).map(bounds).collect();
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

/// Fill one zone against the board it sits on.
///
/// `layer` is the copper layer being filled; a zone spanning several layers is
/// filled once per layer, because what obstructs it differs on each.
pub fn fill_zone(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    layer: Layer,
    zone: &Zone,
    hatch: Option<Hatch>,
    options: &PourOptions,
) -> FilledPour {
    let joins = (PourJoins::Spokes, SpokesRun::ByTheBoard);
    fill_box_joined(world, library, layer, (zone, hatch), options, joins)
}

fn fill_box_joined(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    layer: Layer,
    (zone, hatch): (&Zone, Option<Hatch>),
    options: &PourOptions,
    (joins, run): PadJoins,
) -> FilledPour {
    let (foreign, own_pads) = copper_in_the_way(world, library, layer, zone.net);
    // The clearance applies to the foreign copper only. A pad on the pour's own
    // net is cut with the thermal gap instead and then bridged, so the joint
    // can be soldered: solid copper carries heat away from a pin faster than an
    // iron can put it in.
    let own_pads: Vec<OwnPad> = own_pads
        .into_iter()
        .filter(|pad| !pad.is_solid((joins, run)))
        .collect();
    let gaps: Vec<Vec<Point>> = own_pads
        .iter()
        .map(|pad| pad.copper.grown(options.thermal_gap))
        .collect();
    let mut pieces = vec![zone.bounds];

    // Put the spokes back, cut to the copper they are allowed to occupy.
    //
    // A spoke reaches a quarter of a millimetre past its pad, which on a dense
    // board is far enough to cross into a neighbour's clearance - measured on
    // two 0402s a millimetre apart, where the horizontal bar ran from 6.946mm
    // to 8.054mm and the foreign keepout started at 7.9mm. Subtracting the same
    // obstacles the pour was cut against keeps the bridge inside the plane it
    // bridges to.
    let mut spokes = Vec::new();
    let mut slanted_spokes: Vec<Vec<Point>> = Vec::new();
    for pad in own_pads
        .iter()
        .filter(|pad| pad.joined_by((joins, run)) != PourJoins::Nothing)
    {
        if let Some(bars) = pad.slanted_spokes(run, options) {
            let inside = bars
                .iter()
                .filter_map(|bar| cypcb_core::pour_shape::clip_to_rect(bar, zone.bounds));
            slanted_spokes.extend(inside);
            continue;
        }
        let bars = pour::thermal_spokes(pad.copper.bounds(), options);
        spokes.extend(
            bars.into_iter()
                .map(|bar| hatch.map_or(bar, |hatch| to_the_mesh(bar, hatch)))
                .filter_map(|bar| pour::intersect(bar, zone.bounds)),
        );
    }

    // The rule areas that keep a pour out, and the ground of pours that come
    // before it. One that sits square to the axes is taken out of the
    // rectangles as another obstacle would be, with no further gap.
    let given_up = given_up(world, zone, None, options.clearance);
    let (square, slanted): (Vec<Vec<Point>>, Vec<Vec<Point>>) = pour_cuts(world, layer)
        .into_iter()
        .chain(given_up.on(layer).cloned())
        .chain(foreign.grown(options.clearance))
        .partition(|cut| as_rect(cut).is_some());
    for hole in square.iter().filter_map(|cut| as_rect(cut)) {
        pieces = pieces
            .into_iter()
            .flat_map(|piece| pour::fill(piece, &[hole], Nm::ZERO))
            .collect();
        spokes = spokes
            .into_iter()
            .flat_map(|spoke| pour::fill(spoke, &[hole], Nm::ZERO))
            .collect();
        slanted_spokes = cypcb_core::pour_shape::cut_pieces(slanted_spokes, hole);
    }

    // A mesh rather than a sheet, when the pour asked for one.
    //
    // Cut last, against the copper the plane already became: hatching first
    // and then subtracting obstacles would give the same answer more slowly,
    // and hatching the spokes would cut the bridges a pad is soldered through.
    // A spoke is 0.25mm of copper reaching a pin; there is nothing in it to
    // relieve.
    if let Some(hatch) = hatch {
        pieces = hatched(&pieces, hatch);
    }

    // The board's own edge and its cutouts. A rectangle that meets none of
    // them stays a rectangle; one that does and is cut at a slant comes back
    // as the convex pieces a polygon pour is made of.
    let (mut held_shapes, mut held_spoke_shapes) = (Vec::new(), Vec::new());
    if let Some(hold) = BoardHold::of(world, options.edge_clearance) {
        (pieces, held_shapes) = hold.hold_rects(pieces);
        (spokes, held_spoke_shapes) = hold.hold_rects(spokes);
        slanted_spokes = hold.hold_shapes(slanted_spokes);
    }

    // A rule area that is not square to the axes leaves copper that is not a
    // rectangle. The plane and its bridges then come back as the convex pieces
    // a polygon pour is made of, and the rectangles are empty.
    if !(slanted.is_empty() && gaps.is_empty()) {
        let mut shapes: Vec<Vec<Point>> = pieces.iter().copied().map(ring_of).collect();
        let mut spoke_shapes: Vec<Vec<Point>> = spokes.iter().copied().map(ring_of).collect();
        shapes.extend(held_shapes);
        spoke_shapes.extend(held_spoke_shapes);
        spoke_shapes.extend(slanted_spokes);
        let gaps_then_cuts: Vec<Vec<Point>> = gaps.iter().chain(&slanted).cloned().collect();
        shapes = cypcb_core::pour_shape::cut_pieces_by_each(shapes, &gaps_then_cuts);
        spoke_shapes = cypcb_core::pour_shape::cut_pieces_by_each(spoke_shapes, &slanted);
        return FilledPour {
            shapes,
            spoke_shapes,
            ..FilledPour::default()
        };
    }

    FilledPour {
        pieces,
        spokes,
        shapes: held_shapes,
        spoke_shapes: held_spoke_shapes,
    }
}

/// A spoke run on to the far side of the next line of the mesh at each end.
///
/// The gap round a pad ends where it ends, and in a mesh that is as often a
/// hole as a line: four spokes that stop there join the pad to nothing.
fn to_the_mesh(bar: Rect, hatch: Hatch) -> Rect {
    let (width, pitch) = (hatch.width.0, hatch.pitch.0);
    if width <= 0 || pitch <= width {
        return bar;
    }
    let back = |at: Nm| Nm(at.0.div_euclid(pitch) * pitch);
    let on = |at: Nm| Nm(-((width - at.0).div_euclid(pitch)) * pitch + width);
    if bar.max.x.0 - bar.min.x.0 >= bar.max.y.0 - bar.min.y.0 {
        Rect::new(
            Point::new(back(bar.min.x), bar.min.y),
            Point::new(on(bar.max.x), bar.max.y),
        )
    } else {
        Rect::new(
            Point::new(bar.min.x, back(bar.min.y)),
            Point::new(bar.max.x, on(bar.max.y)),
        )
    }
}

/// The copper a hatch leaves of a solid fill: lines of `width`, centre to
/// centre at `pitch`, running both ways.
///
/// Measured from the origin rather than from each piece, so two pieces of one
/// plane are cut by the same mesh and the lines line up across a pad that
/// splits the pour in two.
///
/// A pitch no larger than the width is a mesh with no gaps in it, which is a
/// sheet: the pieces come back untouched rather than as a plane cut into
/// lines that touch each other. The checker is where a design that states such
/// a hatch gets told, not here.
fn hatched(pieces: &[Rect], hatch: Hatch) -> Vec<Rect> {
    if hatch.width.0 <= 0 || hatch.pitch.0 <= hatch.width.0 {
        return pieces.to_vec();
    }

    let mut out = Vec::new();
    for piece in pieces {
        // Every line of the mesh that reaches this piece, in both directions.
        // The first line at or before the piece's own edge, so the mesh is the
        // board's rather than the piece's.
        for (horizontal, low, high) in [
            (true, piece.min.y.0, piece.max.y.0),
            (false, piece.min.x.0, piece.max.x.0),
        ] {
            let first = low.div_euclid(hatch.pitch.0) * hatch.pitch.0;
            let mut at = first;
            while at <= high {
                let start = at.max(low);
                let end = (at + hatch.width.0).min(high);
                at += hatch.pitch.0;
                if end <= start {
                    continue;
                }
                let line = if horizontal {
                    Rect::new(
                        Point::new(piece.min.x, Nm(start)),
                        Point::new(piece.max.x, Nm(end)),
                    )
                } else {
                    Rect::new(
                        Point::new(Nm(start), piece.min.y),
                        Point::new(Nm(end), piece.max.y),
                    )
                };
                out.push(line);
            }
        }
    }
    out
}

/// Copper of another net that a pour goes round.
#[derive(Default)]
struct Foreign {
    /// The lands and the vias.
    lands: Vec<Land>,
    tracks: Vec<Track>,
    /// The round ends of the tracks, one where two segments meet.
    ends: Vec<Land>,
}

impl Foreign {
    /// What a pour keeping `gap` loses to it.
    fn grown(&self, gap: Nm) -> Vec<Vec<Point>> {
        let tracks = self.tracks.iter().filter_map(|track| track.grown(gap));
        let round = self.lands.iter().chain(&self.ends);
        tracks.chain(round.map(|land| land.grown(gap))).collect()
    }
}

/// Everything within a radius of the polygon its corners span: a disc has one
/// corner and a slot two, and a rectangle has four and no radius.
struct Land {
    corners: Vec<Point>,
    radius: Nm,
}

impl Land {
    fn disc(centre: Point, radius: Nm) -> Self {
        Land {
            corners: vec![centre],
            radius,
        }
    }

    /// A land of `size` and `shape` round `centre`, turned by `turn`.
    fn of_pad(size: (Nm, Nm), shape: PadShape, centre: Point, turn: Rotation) -> Self {
        let (half_w, half_h) = (size.0 .0 / 2, size.1 .0 / 2);
        let short = half_w.min(half_h);
        let radius = match shape {
            PadShape::Circle | PadShape::Oblong => short,
            PadShape::RoundRect { corner_ratio } => {
                (2 * short * i64::from(corner_ratio) / 100).min(short)
            }
            _ => 0,
        };
        let (x, y) = (half_w - radius, half_h - radius);
        let mut corners: Vec<Point> = [(-x, -y), (x, -y), (x, y), (-x, y)]
            .map(|(x, y)| place_pad(centre, Point::new(Nm(x), Nm(y)), turn))
            .to_vec();
        corners.dedup();
        if corners.len() > 1 && corners.first() == corners.last() {
            corners.pop();
        }
        Land {
            corners,
            radius: Nm(radius),
        }
    }

    /// Whether it is the same from every side.
    fn is_round(&self) -> bool {
        self.corners.len() == 1
    }

    fn grown(&self, gap: Nm) -> Vec<Point> {
        cypcb_core::pour_shape::cut_round(&self.corners, Nm(self.radius.0 + gap.0))
    }

    fn bounds(&self) -> Rect {
        pour::grown(
            cypcb_core::pour_shape::shape_bounds(&self.corners),
            self.radius,
        )
    }
}

/// Whether a pad is the same from every side, which is what its spokes run by.
pub fn pad_is_round(pad: &PadDef) -> bool {
    Land::of_pad(pad.size, pad.shape, Point::ORIGIN, Rotation(0)).is_round()
}

/// A segment of a track between its round ends: a gap round it is at its sides
/// alone. The box of one at a slant is a square as long as the track is, and
/// cut by that a pour loses copper no track is near.
struct Track {
    from: Point,
    to: Point,
    half_width: Nm,
}

impl Track {
    /// The strip with `gap` more at each side, or `None` when it has no length.
    fn grown(&self, gap: Nm) -> Option<Vec<Point>> {
        let half = Nm(self.half_width.0 + gap.0);
        cypcb_core::pour_shape::segment_band(self.from, self.to, half)
    }

    /// The box of the segment with its round ends.
    fn bounds(&self) -> Rect {
        pour::grown(Rect::from_points(self.from, self.to), self.half_width)
    }
}

/// Every piece of copper on this layer that a pour on `pour_net` must keep away
/// from, and separately the pads it is meant to reach, each as its box.
///
/// Copper on the pour's own net is left out of the first list: the pour is that
/// net, and keeping clear of it would leave the plane unconnected to the thing
/// it grounds.
pub fn copper_on_layer(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    layer: Layer,
    pour_net: Option<NetId>,
) -> (Vec<Rect>, Vec<Rect>) {
    let (foreign, own) = copper_in_the_way(world, library, layer, pour_net);
    let mut boxes: Vec<Rect> = foreign.lands.iter().map(Land::bounds).collect();
    boxes.extend(foreign.tracks.iter().map(Track::bounds));
    (boxes, own.iter().map(|pad| pad.copper.bounds()).collect())
}

/// A pad of the pour's own net.
struct OwnPad {
    copper: Land,
    drilled: bool,
    size: (Nm, Nm),
    centre: Point,
    /// The way it is turned on the board.
    turn: Rotation,
    /// How the pad itself says a pour joins it.
    stated: Option<PourJoins>,
}

/// Which pads a pour joins by spokes, and which way the spokes run.
type PadJoins = (PourJoins, SpokesRun);

impl OwnPad {
    /// Whether the pour runs over it: no gap round it and no spokes.
    fn is_solid(&self, joins: PadJoins) -> bool {
        match self.joined_by(joins) {
            PourJoins::Solid => true,
            PourJoins::SpokesToDrilled => !self.drilled,
            PourJoins::Spokes | PourJoins::Nothing => false,
        }
    }

    /// What it states itself, in a pour filled by the figures of its file, and
    /// otherwise what the pour does with every pad.
    fn joined_by(&self, (joins, run): PadJoins) -> PourJoins {
        run.joined_by(self.stated, joins)
    }

    /// Its spokes where they do not stand square to the board, and `None` where
    /// they do.
    fn slanted_spokes(&self, run: SpokesRun, options: &PourOptions) -> Option<Vec<Vec<Point>>> {
        const QUARTER: i32 = 90_000;
        let turn = run.first_spoke(self.turn, self.copper.is_round());
        if turn.0.rem_euclid(QUARTER) == 0 {
            return None;
        }
        let (half_w, half_h) = (self.size.0 .0 / 2, self.size.1 .0 / 2);
        let pad = Rect::new(
            Point::new(Nm(-half_w), Nm(-half_h)),
            Point::new(Nm(half_w), Nm(half_h)),
        );
        // The gap has corners that stand this much out of the round, and a
        // spoke may end at one.
        let past = cypcb_core::pour_shape::POUR_ARC_ERROR;
        let options = PourOptions {
            thermal_gap: Nm(options.thermal_gap.0 + past.0),
            ..*options
        };
        let bars = pour::thermal_spokes(pad, &options);
        let on_board = |bar: Rect| -> Vec<Point> {
            let corners = ring_of(bar).into_iter();
            corners.map(|c| place_pad(self.centre, c, turn)).collect()
        };
        Some(bars.into_iter().map(on_board).collect())
    }
}

/// The same, with what stands at a slant as it stands.
fn copper_in_the_way(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    layer: Layer,
    pour_net: Option<NetId>,
) -> (Foreign, Vec<OwnPad>) {
    use crate::components::{FootprintRef, NetConnections, Position};

    let mut foreign = Foreign::default();
    let mut own = Vec::new();

    /// A placed part as this function needs it: where it is, how it is turned,
    /// which footprint it wears, what its pins are wired to and how its pads
    /// say a pour joins them.
    type Placement = (
        Point,
        f64,
        String,
        Vec<(String, NetId)>,
        Vec<Option<PourJoins>>,
    );

    let placements: Vec<Placement> = {
        let ecs = world.ecs_mut();
        crate::in_build_order::<(
            &Position,
            &Rotation,
            &FootprintRef,
            Option<&NetConnections>,
            Option<&PadsJoinedBy>,
        )>(ecs)
        .into_iter()
        .map(|(position, rotation, footprint, nets, joined)| {
            let pins = nets
                .map(|n| n.iter().map(|p| (p.pin.clone(), p.net)).collect())
                .unwrap_or_default();
            (
                position.0,
                rotation.to_degrees(),
                footprint.as_str().to_string(),
                pins,
                joined.map(|by| by.0.clone()).unwrap_or_default(),
            )
        })
        .collect()
    };

    for (position, degrees, name, pins, stated) in placements {
        let Some(footprint) = library.get(&name) else {
            continue;
        };
        let rotation = Rotation::from_degrees(degrees);

        for (index, pad) in footprint.pads.iter().enumerate() {
            if !pad.is_on(layer) {
                continue;
            }
            let pad_net = pins
                .iter()
                .find(|(pin, _)| *pin == pad.number)
                .map(|(_, net)| *net);
            let is_own = pad_net.is_some() && pad_net == pour_net;

            // The pad turns about its own centre by its part's turn and its
            // own together.
            let centre = place_pad(position, pad.position, rotation);
            let turn = Rotation(rotation.0 + pad.rotation.0);
            let copper = Land::of_pad(pad.size, pad.shape, centre, turn);
            if is_own {
                own.push(OwnPad {
                    copper,
                    drilled: pad.drill.is_some(),
                    size: pad.size,
                    centre,
                    turn,
                    stated: stated.get(index).copied().flatten(),
                });
            } else {
                foreign.lands.push(copper);
                // The copper drawn on a custom pad is the pad's as much as its
                // anchor is, and a pour of another net keeps the same distance
                // from it. Without it a pour was laid over a solder jumper's
                // bar, and once the bar reached the files the board was made
                // with the two nets joined.
                foreign
                    .lands
                    .extend(
                        pad.placed_drawn_parts(position, degrees)
                            .into_iter()
                            .map(|piece| Land {
                                corners: piece.core,
                                radius: piece.radius,
                            }),
                    );
            }
        }
    }

    // Traces and vias.
    let traces: Vec<Trace> = {
        let ecs = world.ecs_mut();
        crate::in_build_order::<&Trace>(ecs)
            .into_iter()
            .cloned()
            .collect()
    };
    let mut seen = std::collections::BTreeSet::new();
    for trace in traces {
        if trace.layer != layer || same_net(trace.net_id, pour_net) {
            continue;
        }
        for (segment, width) in trace.strokes() {
            let half_width = Nm(width.0 / 2);
            foreign.tracks.push(Track {
                from: segment.start,
                to: segment.end,
                half_width,
            });
            // Two segments of a track share the round end between them.
            for end in [segment.start, segment.end] {
                if seen.insert((end.x.0, end.y.0, half_width.0)) {
                    foreign.ends.push(Land::disc(end, half_width));
                }
            }
        }
    }

    let vias: Vec<Via> = {
        let ecs = world.ecs_mut();
        crate::in_build_order::<&Via>(ecs)
            .into_iter()
            .copied()
            .collect()
    };
    for via in vias {
        if same_net(via.net_id, pour_net) {
            continue;
        }
        let radius = Nm(via.outer_diameter.0 / 2);
        foreign.lands.push(Land::disc(via.position, radius));
    }

    // Copper letters belong to no net, so every pour keeps clear of them: a
    // pour run over a word joins the word to its net and leaves no word.
    for (from, to, width) in crate::silk_text::copper_letters(world, layer) {
        let half_width = Nm(width.0 / 2);
        foreign.tracks.push(Track {
            from,
            to,
            half_width,
        });
        for end in [from, to] {
            if seen.insert((end.x.0, end.y.0, half_width.0)) {
                foreign.ends.push(Land::disc(end, half_width));
            }
        }
    }

    (foreign, own)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::zone::{Zone, ZoneKind};
    use crate::components::PinConnection;
    use crate::components::{FootprintRef, Layer, NetId, PadShape, Position, Rotation};
    use crate::footprint::Footprint;
    use crate::{NetConnections, RefDes, Value};

    fn board_with_one_pad(pad_net: u32) -> (BoardWorld, FootprintLibrary) {
        let mut world = BoardWorld::new();
        world.set_board("t".to_string(), (Nm::from_mm(20.0), Nm::from_mm(20.0)), 2);

        let mut library = FootprintLibrary::new();
        library.register(
            Footprint {
                placement_origin: None,
                name: "PAD1".into(),
                description: String::new(),
                bounds: Rect::new(Point::ORIGIN, Point::ORIGIN),
                courtyard: Rect::new(Point::ORIGIN, Point::ORIGIN),
                silk: Vec::new(),
                pads: vec![PadDef {
                    hole_offset: None,
                    number: "1".into(),
                    shape: PadShape::Rect,
                    position: Point::ORIGIN,
                    size: (Nm::from_mm(1.0), Nm::from_mm(1.0)),
                    drill: None,
                    slot: None,
                    layers: vec![Layer::TopCopper],
                    mask_margin: None,
                    paste: Default::default(),
                    clearance: None,
                    drawn: Vec::new(),
                    rotation: Rotation::ZERO,
                }],
            }
            .with_courtyard_holding_its_pads(),
        );

        let mut connections = NetConnections::new();
        connections.add(PinConnection::new("1".to_string(), NetId::new(pad_net)));
        world.spawn_component(
            RefDes::new("R1"),
            Value::new("1k"),
            Position::from_mm(10.0, 10.0),
            Rotation::ZERO,
            FootprintRef::new("PAD1"),
            connections,
        );

        (world, library)
    }

    fn ground_zone() -> Zone {
        Zone {
            bounds: Rect {
                min: Point::from_mm(5.0, 5.0),
                max: Point::from_mm(15.0, 15.0),
            },
            kind: ZoneKind::CopperPour,
            layer_mask: Layer::TopCopper.to_copper_mask(),
            name: None,
            net: Some(NetId::new(1)),
        }
    }

    #[test]
    fn a_pad_on_a_foreign_net_is_cut_out_of_the_plane() {
        let (mut world, library) = board_with_one_pad(2);
        let filled = fill_zone(
            &mut world,
            &library,
            Layer::TopCopper,
            &ground_zone(),
            None,
            &PourOptions::default(),
        );

        // The pad sits in the middle of the zone, so cutting it leaves several
        // pieces and none of them may contain the pad's centre.
        assert!(
            filled.shapes.len() > 1,
            "a hole in the middle splits a plane"
        );
        assert!(
            filled.all().next().is_none(),
            "and leaves no rectangle of it"
        );
        let centre = Point::from_mm(10.0, 10.0);
        for piece in filled.all_shapes() {
            assert!(
                !cypcb_core::pour_shape::convex_contains(piece, centre),
                "copper covers a pad on another net"
            );
        }
        assert!(
            filled.spoke_shapes.is_empty(),
            "a foreign pad gets no bridge to the plane"
        );
    }

    #[test]
    fn a_pad_on_the_pours_own_net_gets_bridged_to_it() {
        let (mut world, library) = board_with_one_pad(1);
        let filled = fill_zone(
            &mut world,
            &library,
            Layer::TopCopper,
            &ground_zone(),
            None,
            &PourOptions::default(),
        );

        assert!(
            !filled.spoke_shapes.is_empty(),
            "a pad on the pour's own net is connected by thermal spokes"
        );
    }

    /// The copper a pour keeps clear of, for one 1.0 by 2.0 pad at the origin
    /// of a part at (10, 10): the part turned `part`, the pad `pad`.
    fn pad_boxes(part: Rotation, pad: Rotation) -> (Vec<Rect>, Vec<Rect>) {
        let (mut world, mut library) = board_with_one_pad(1);
        let mut footprint = library.get("PAD1").unwrap().clone();
        footprint.pads[0].size = (Nm::from_mm(1.0), Nm::from_mm(2.0));
        footprint.pads[0].rotation = pad;
        library.register(footprint);
        for mut rotation in world
            .ecs_mut()
            .query::<&mut Rotation>()
            .iter_mut(&mut *world.ecs_mut())
        {
            *rotation = part;
        }
        copper_on_layer(&mut world, &library, Layer::TopCopper, None)
    }

    #[test]
    fn a_pad_turned_in_its_footprint_keeps_the_pour_off_as_its_part_turned() {
        let turned_pad = pad_boxes(Rotation::ZERO, Rotation::DEG_90);
        assert_eq!(turned_pad, pad_boxes(Rotation::DEG_90, Rotation::ZERO));
        assert_ne!(
            turned_pad,
            pad_boxes(Rotation::ZERO, Rotation::ZERO),
            "the control"
        );
    }
    /// How many pieces of copper `pour_net` keeps off, with one 10mm trace
    /// and one via added on `copper_net`.
    fn boxes_with_copper_on(copper_net: Option<NetId>, pour_net: Option<NetId>) -> usize {
        use crate::components::trace::{Trace, TraceSegment, Via};
        let (mut world, library) = board_with_one_pad(1);
        let before = copper_on_layer(&mut world, &library, Layer::TopCopper, pour_net)
            .0
            .len();
        let mut trace = Trace::new(NetId::new(0));
        trace.net_id = copper_net;
        trace.add_segment(TraceSegment::new(
            Point::from_mm(2.0, 2.0),
            Point::from_mm(8.0, 2.0),
        ));
        world.spawn_entity((trace,));
        let mut via = Via::new(Point::from_mm(4.0, 4.0), NetId::new(0));
        via.net_id = copper_net;
        world.spawn_entity((via,));
        copper_on_layer(&mut world, &library, Layer::TopCopper, pour_net)
            .0
            .len()
            - before
    }

    #[test]
    fn a_pour_keeps_off_copper_of_another_net_and_not_its_own() {
        assert_eq!(
            boxes_with_copper_on(Some(NetId::new(2)), Some(NetId::new(1))),
            2
        );
        assert_eq!(
            boxes_with_copper_on(Some(NetId::new(1)), Some(NetId::new(1))),
            0
        );
    }

    #[test]
    fn copper_on_no_net_is_never_the_pours_own() {
        // A pour on no net and copper on no net are not the same net, so the
        // pour keeps off it, as it keeps off copper on any other net. Written
        // with `==` the pair read as equal and the pour poured over it.
        assert_eq!(boxes_with_copper_on(None, None), 2);
        // And a pour on a net keeps off copper on none.
        assert_eq!(boxes_with_copper_on(None, Some(NetId::new(1))), 2);
    }
}
