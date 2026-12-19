//! Edge clearance rule.
//!
//! Validates that all copper features maintain minimum distance from
//! the board edge. Manufacturing requires this clearance to prevent
//! copper exposure when the board is routed (cut to shape).

use cypcb_core::{Nm, Point};
use cypcb_world::components::{BoardEdge, BoardSize};
use cypcb_world::BoardWorld;

use super::clearance::{segment_distance, EntryCopper, Piece};
use super::DrcRule;
use crate::presets::DesignRules;
use crate::violation::DrcViolation;

/// Rule that checks minimum copper-to-board-edge clearance.
///
/// For each entry in the spatial index, checks that the copper it stands for
/// is at least `min_edge_clearance` away from the board edge: the outline
/// where the board states one, the `BoardSize` rectangle with origin at
/// (0, 0) otherwise. The copper is a pad, a via disc, a trace centreline
/// grown by half its width, or a pour box.
///
/// If no board size is defined, this rule silently passes (no violations).
///
/// # Examples
///
/// ```rust,ignore
/// use cypcb_drc::rules::{EdgeClearanceRule, DrcRule};
/// use cypcb_drc::presets::DesignRules;
/// use cypcb_world::BoardWorld;
///
/// let mut world = BoardWorld::new();
/// world.set_board("test".into(), (Nm::from_mm(50.0), Nm::from_mm(50.0)), 2);
/// // ... add copper features ...
///
/// let rules = DesignRules::jlcpcb_2layer(); // 0.3mm edge clearance
/// let violations = EdgeClearanceRule.check(&mut world, &rules);
/// ```
pub struct EdgeClearanceRule;

impl DrcRule for EdgeClearanceRule {
    fn name(&self) -> &'static str {
        "edge-clearance"
    }

    fn check(&self, world: &mut BoardWorld, rules: &DesignRules) -> Vec<DrcViolation> {
        let mut violations = Vec::new();
        let min_edge = rules.min_edge_clearance;

        // Get board size — if no board is defined, skip
        let board_entity = match world.board_entity() {
            Some(e) => e,
            None => return violations,
        };
        let board_size = match world.ecs().get::<BoardSize>(board_entity) {
            Some(bs) => *bs,
            None => return violations,
        };

        // The real edge when the board states one - its outline and every
        // cutout in it, which KiCad measures copper against like any other
        // Edge.Cuts shape (drc_test_provider_edge_clearance.cpp:272-279,
        // :358-361) - otherwise the rectangle `BoardSize` describes. A cutout,
        // a slot and a chamfer all live inside the same bounding box, so
        // measuring against the box passes copper that sits outside the
        // actual edge.
        let outline = BoardEdge::of(world);

        // Board edges are at x=0, x=width, y=0, y=height
        let board_w = board_size.width.0;
        let board_h = board_size.height.0;

        // Check each spatial entry against the four edges.
        //
        // Copper pours are measured too, and they are not in the index: a zone
        // covers every pad inside it, so indexing one would have the clearance
        // rule report a violation against each. The edge is the one question a
        // zone's own outline can answer, and a plane hanging off the board is
        // copper the router will cut through - which nothing reported before,
        // because nothing looked.
        // A component sits in the index as its **courtyard**, and a courtyard
        // is not copper. This rule measured that box until 2026-08-31, so a
        // part whose body overhangs the edge while its pads stay well inside
        // was refused for copper it does not have - the same defect
        // `ClearanceRule` was fixed for, and the same collector fixes it:
        // where a component has pad geometry, its pads are what gets measured.
        let copper = EntryCopper::collect(world);

        let mut entries: Vec<_> = world.spatial().iter().cloned().collect();
        for (entity, zone) in world.zones() {
            // `is_copper_pour`, not `!is_keepout`: this measures copper against
            // the board edge, and only a pour is copper. A flexible region is
            // an area the board bends in - it reaches the edge by definition,
            // being the full width of the ribbon, so measuring one reported
            // every rigid-flex board as having copper 0.00mm from its own
            // outline.
            if !zone.is_copper_pour() {
                continue;
            }
            entries.push(cypcb_world::SpatialEntry::new(
                entity,
                zone.bounds.min,
                zone.bounds.max,
                zone.layer_mask,
            ));
        }

        for entry in &entries {
            // The copper this entry stands for, as `EntryCopper` gives it. A
            // pad or a via is a core grown by a radius and a trace segment a
            // centreline grown by half its width; the edge is as far from the
            // copper as from the core or the centreline, less the radius.
            let pieces = copper.pieces(entry);

            // Distance to each edge of the rectangle, negative outside it.
            let to_rectangle = |x: i64, y: i64| x.min(y).min(board_w - x).min(board_h - y);
            let distance_of = |piece: &Piece| match *piece {
                Piece::Area(copper) => {
                    let (lo, hi) = (copper.core.lower(), copper.core.upper());
                    let (min_x, min_y, max_x, max_y) = (lo[0], lo[1], hi[0], hi[1]);
                    let to_core = match &outline {
                        // Its four sides, where the box is not the core.
                        Some(outline) if copper.turned.is_some() => copper
                            .sides()
                            .iter()
                            .map(|(from, to)| stroke_to_outline(outline, *from, *to))
                            .min()
                            .unwrap_or(i64::MAX),
                        Some(outline) => distance_to_outline(outline, min_x, min_y, max_x, max_y),
                        None => to_rectangle(min_x, min_y).min(to_rectangle(max_x, max_y)),
                    };
                    to_core - copper.radius
                }
                Piece::Stroke { from, to, radius } => {
                    let to_axis = match &outline {
                        Some(outline) => stroke_to_outline(outline, from, to),
                        // A rectangle is convex, so a segment's nearest point to
                        // its edge is one of the segment's ends.
                        None => to_rectangle(from[0], from[1]).min(to_rectangle(to[0], to[1])),
                    };
                    to_axis - radius
                }
            };

            // The nearest piece of this entry's copper, and one report per
            // entry rather than one per pad: a part too close to the edge is
            // one fault however many of its pads are out.
            let Some(nearest) = pieces.iter().min_by_key(|piece| distance_of(piece)) else {
                continue;
            };
            let min_dist = distance_of(nearest);

            if min_dist < min_edge.0 {
                violations.push(DrcViolation::edge_clearance(
                    entry.entity,
                    Nm(min_dist.max(0)), // clamp negative to 0
                    min_edge,
                    nearest.centre(),
                ));
            }
        }

        // The pours drawn as a polygon. A rectangle's pour is measured as the
        // zone it declares, not as the copper the fill leaves, and so is a
        // ring: the ring is what is measured, and where it is nearest the edge
        // is where the violation is put.
        for (entity, zone, ring) in world.outlined_zones() {
            if !zone.is_copper_pour() {
                continue;
            }
            let corners = ring.corners();
            let (min_dist, at) = match &outline {
                Some(outline) => (
                    ring_to_outline(outline, corners),
                    nearest_corner(outline, corners),
                ),
                None => {
                    let to_rectangle = |p: &Point| {
                        let (x, y) = (p.x.0, p.y.0);
                        x.min(y).min(board_w - x).min(board_h - y)
                    };
                    let nearest = corners
                        .iter()
                        .min_by_key(|p| to_rectangle(p))
                        .copied()
                        .expect("a ring has corners");
                    (to_rectangle(&nearest), nearest)
                }
            };
            if min_dist < min_edge.0 {
                violations.push(DrcViolation::edge_clearance(
                    entity,
                    Nm(min_dist.max(0)),
                    min_edge,
                    at,
                ));
            }
        }

        violations
    }
}

/// How far a ring of corners sits from the board's edge: its outline and each
/// cutout in it.
///
/// Every edge of the one against every edge of the other, which is exact for two
/// shapes that do not overlap and gives zero when an edge crosses. A ring with a
/// corner off the board reads as zero, for the reason a box does: copper off the
/// board is not "well clear of the edge".
fn ring_to_outline(outline: &BoardEdge, corners: &[Point]) -> i64 {
    if corners.iter().any(|c| !outline.contains(*c)) {
        return 0;
    }
    let mut nearest = i64::MAX;
    for (a, b) in outline.edges() {
        let edge = ([a.x.raw(), a.y.raw()], [b.x.raw(), b.y.raw()]);
        for i in 0..corners.len() {
            let (p, q) = (corners[i], corners[(i + 1) % corners.len()]);
            nearest = nearest.min(crate::rules::clearance::segment_distance(
                [p.x.raw(), p.y.raw()],
                [q.x.raw(), q.y.raw()],
                edge.0,
                edge.1,
            ));
        }
    }
    nearest
}

/// The corner of the ring that is nearest the board's edge: where to say the
/// violation is.
fn nearest_corner(outline: &BoardEdge, corners: &[Point]) -> Point {
    corners
        .iter()
        .copied()
        .min_by_key(|c| {
            outline
                .edges()
                .map(|(a, b)| {
                    crate::rules::clearance::point_to_segment_distance(
                        [c.x.raw(), c.y.raw()],
                        [a.x.raw(), a.y.raw()],
                        [b.x.raw(), b.y.raw()],
                    )
                })
                .min()
                .unwrap_or(i64::MAX)
        })
        .expect("a ring has corners")
}

/// How far a bounding box sits from the board's edge.
///
/// The box's own four sides are measured against every edge of the ring, which
/// is exact for two convex shapes that do not overlap and gives zero when they
/// do. A box whose centre falls outside the ring reads as zero rather than a
/// positive distance: copper off the board is not "well clear of the edge".
pub(crate) fn distance_to_outline(
    outline: &BoardEdge,
    min_x: i64,
    min_y: i64,
    max_x: i64,
    max_y: i64,
) -> i64 {
    let centre = Point::new(Nm((min_x + max_x) / 2), Nm((min_y + max_y) / 2));
    if !outline.contains(centre) {
        return 0;
    }

    let box_edges = [
        ([min_x, min_y], [max_x, min_y]),
        ([max_x, min_y], [max_x, max_y]),
        ([max_x, max_y], [min_x, max_y]),
        ([min_x, max_y], [min_x, min_y]),
    ];

    let mut nearest = i64::MAX;
    for (a, b) in outline.edges() {
        let edge = ([a.x.raw(), a.y.raw()], [b.x.raw(), b.y.raw()]);
        for (p, q) in &box_edges {
            nearest = nearest.min(crate::rules::clearance::segment_distance(
                *p, *q, edge.0, edge.1,
            ));
        }
    }
    nearest
}

/// How far a trace segment's centreline sits from the board's edge.
///
/// Measured against every edge of the ring, as a box is. A segment whose
/// midpoint falls outside the ring reads as zero, for the reason a box does.
fn stroke_to_outline(outline: &BoardEdge, from: [i64; 2], to: [i64; 2]) -> i64 {
    let middle = Point::new(Nm((from[0] + to[0]) / 2), Nm((from[1] + to[1]) / 2));
    if !outline.contains(middle) {
        return 0;
    }
    outline
        .edges()
        .map(|(a, b)| segment_distance(from, to, [a.x.raw(), a.y.raw()], [b.x.raw(), b.y.raw()]))
        .min()
        .unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {

    #[test]
    fn an_l_shaped_board_is_measured_against_its_own_edge() {
        use cypcb_world::components::BoardOutline;

        // An L: 40x40 with the top-right quarter removed. A pad at 30mm, 30mm
        // sits inside the bounding box and outside the board.
        let mut world = BoardWorld::new();
        world.set_board("l".to_string(), (Nm::from_mm(40.0), Nm::from_mm(40.0)), 2);
        let board = world.board_entity().unwrap();
        let outline = BoardOutline::new(vec![
            Point::from_mm(0.0, 0.0),
            Point::from_mm(40.0, 0.0),
            Point::from_mm(40.0, 20.0),
            Point::from_mm(20.0, 20.0),
            Point::from_mm(20.0, 40.0),
            Point::from_mm(0.0, 40.0),
        ])
        .expect("a ring");
        assert!(outline.contains(Point::from_mm(10.0, 10.0)));
        assert!(!outline.contains(Point::from_mm(30.0, 30.0)));
        world.ecs_mut().entity_mut(board).insert(outline);

        let in_the_notch = world.ecs_mut().spawn(()).id();
        let well_inside = world.ecs_mut().spawn(()).id();
        world
            .ecs_mut()
            .resource_mut::<cypcb_world::SpatialIndex>()
            .rebuild(vec![
                SpatialEntry::new(
                    in_the_notch,
                    Point::from_mm(29.0, 29.0),
                    Point::from_mm(31.0, 31.0),
                    0b01,
                ),
                SpatialEntry::new(
                    well_inside,
                    Point::from_mm(9.0, 9.0),
                    Point::from_mm(11.0, 11.0),
                    0b01,
                ),
            ]);

        let violations = EdgeClearanceRule.check(&mut world, &DesignRules::jlcpcb_2layer());

        assert_eq!(
            violations.len(),
            1,
            "only the pad in the removed corner is off the board: {violations:?}"
        );
        assert_eq!(violations[0].entity, in_the_notch);
        assert_eq!(violations[0].kind, ViolationKind::EdgeClearance);
    }
    use super::*;
    use crate::ViolationKind;
    use bevy_ecs::prelude::*;
    use cypcb_world::SpatialEntry;

    fn make_world_with_board_and_entries(
        board_w_mm: f64,
        board_h_mm: f64,
        entries: Vec<SpatialEntry>,
    ) -> BoardWorld {
        let mut world = BoardWorld::new();
        world.set_board(
            "test".into(),
            (Nm::from_mm(board_w_mm), Nm::from_mm(board_h_mm)),
            2,
        );
        world
            .ecs_mut()
            .resource_mut::<cypcb_world::SpatialIndex>()
            .rebuild(entries);
        world
    }

    #[test]
    fn test_no_violation_centered() {
        // Pad well inside a 50mm board
        let entries = vec![SpatialEntry::new(
            Entity::from_raw(0),
            Point::from_mm(20.0, 20.0),
            Point::from_mm(21.0, 21.0),
            0b01,
        )];
        let mut world = make_world_with_board_and_entries(50.0, 50.0, entries);
        let rules = DesignRules::jlcpcb_2layer(); // 0.3mm edge clearance

        let violations = EdgeClearanceRule.check(&mut world, &rules);
        assert!(violations.is_empty(), "Centered pad should pass");
    }

    #[test]
    fn test_violation_too_close_to_left_edge() {
        // Pad 0.1mm from left edge, rule requires 0.3mm
        let entries = vec![SpatialEntry::new(
            Entity::from_raw(0),
            Point::from_mm(0.1, 20.0),
            Point::from_mm(1.1, 21.0),
            0b01,
        )];
        let mut world = make_world_with_board_and_entries(50.0, 50.0, entries);
        let rules = DesignRules::jlcpcb_2layer();

        let violations = EdgeClearanceRule.check(&mut world, &rules);
        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].kind, ViolationKind::EdgeClearance);
    }

    #[test]
    fn test_violation_too_close_to_right_edge() {
        // Pad 0.1mm from right edge of 50mm board
        let entries = vec![SpatialEntry::new(
            Entity::from_raw(0),
            Point::from_mm(49.0, 20.0),
            Point::from_mm(49.9, 21.0),
            0b01,
        )];
        let mut world = make_world_with_board_and_entries(50.0, 50.0, entries);
        let rules = DesignRules::jlcpcb_2layer();

        let violations = EdgeClearanceRule.check(&mut world, &rules);
        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].kind, ViolationKind::EdgeClearance);
    }

    #[test]
    fn test_violation_too_close_to_top_edge() {
        let entries = vec![SpatialEntry::new(
            Entity::from_raw(0),
            Point::from_mm(20.0, 49.0),
            Point::from_mm(21.0, 49.9),
            0b01,
        )];
        let mut world = make_world_with_board_and_entries(50.0, 50.0, entries);
        let rules = DesignRules::jlcpcb_2layer();

        let violations = EdgeClearanceRule.check(&mut world, &rules);
        assert_eq!(violations.len(), 1);
    }

    #[test]
    fn test_violation_too_close_to_bottom_edge() {
        let entries = vec![SpatialEntry::new(
            Entity::from_raw(0),
            Point::from_mm(20.0, 0.05),
            Point::from_mm(21.0, 1.05),
            0b01,
        )];
        let mut world = make_world_with_board_and_entries(50.0, 50.0, entries);
        let rules = DesignRules::jlcpcb_2layer();

        let violations = EdgeClearanceRule.check(&mut world, &rules);
        assert_eq!(violations.len(), 1);
    }

    #[test]
    fn test_no_board_no_violations() {
        // No board defined — rule should pass silently
        let mut world = BoardWorld::new();
        let rules = DesignRules::jlcpcb_2layer();
        let violations = EdgeClearanceRule.check(&mut world, &rules);
        assert!(violations.is_empty());
    }

    #[test]
    fn test_exactly_at_clearance_passes() {
        // Pad exactly at min_edge_clearance from left edge (0.3mm)
        let entries = vec![SpatialEntry::new(
            Entity::from_raw(0),
            Point::from_mm(0.3, 20.0),
            Point::from_mm(1.3, 21.0),
            0b01,
        )];
        let mut world = make_world_with_board_and_entries(50.0, 50.0, entries);
        let rules = DesignRules::jlcpcb_2layer();

        let violations = EdgeClearanceRule.check(&mut world, &rules);
        assert!(violations.is_empty(), "Exactly at clearance should pass");
    }

    #[test]
    fn test_multiple_violations() {
        // Two pads too close to edges
        let entries = vec![
            SpatialEntry::new(
                Entity::from_raw(0),
                Point::from_mm(0.1, 20.0), // too close to left
                Point::from_mm(1.1, 21.0),
                0b01,
            ),
            SpatialEntry::new(
                Entity::from_raw(1),
                Point::from_mm(20.0, 49.9), // too close to top
                Point::from_mm(21.0, 50.0),
                0b01,
            ),
            SpatialEntry::new(
                Entity::from_raw(2),
                Point::from_mm(20.0, 20.0), // well inside — OK
                Point::from_mm(21.0, 21.0),
                0b01,
            ),
        ];
        let mut world = make_world_with_board_and_entries(50.0, 50.0, entries);
        let rules = DesignRules::jlcpcb_2layer();

        let violations = EdgeClearanceRule.check(&mut world, &rules);
        assert_eq!(violations.len(), 2, "Expected 2 violations");
    }

    #[test]
    fn test_empty_spatial_index() {
        let mut world = BoardWorld::new();
        world.set_board("test".into(), (Nm::from_mm(50.0), Nm::from_mm(50.0)), 2);
        let rules = DesignRules::default();
        let violations = EdgeClearanceRule.check(&mut world, &rules);
        assert!(violations.is_empty());
    }

    /// The measurement behind every edge-clearance number on a board whose
    /// outline is not a rectangle.
    ///
    /// `distance_to_outline` takes a bounding box and the ring, and answers
    /// how far one sits from the other - measuring the box's four sides
    /// against every edge of the ring rather than its centre against the
    /// nearest one. Nothing named it in a test.
    #[test]
    fn a_box_is_measured_from_its_own_sides_to_the_ring() {
        use cypcb_world::components::BoardEdge;

        // The U from `examples/cutout.cypcb`: 40 by 30 with a slot cut down
        // from the top edge between x = 15 and x = 25.
        let u = BoardEdge::new(
            vec![
                Point::from_mm(0.0, 0.0),
                Point::from_mm(40.0, 0.0),
                Point::from_mm(40.0, 30.0),
                Point::from_mm(25.0, 30.0),
                Point::from_mm(25.0, 10.0),
                Point::from_mm(15.0, 10.0),
                Point::from_mm(15.0, 30.0),
                Point::from_mm(0.0, 30.0),
            ],
            vec![],
        );

        let mm = |v: f64| Nm::from_mm(v).raw();

        // A 1mm box in the left arm, its centre 5mm from the left edge: the
        // nearest side of the box is 4.5mm from it, not 5mm.
        assert_eq!(
            distance_to_outline(&u, mm(4.5), mm(19.5), mm(5.5), mm(20.5)),
            mm(4.5)
        );

        // The same box in the middle of the arm, equidistant from the left
        // edge and the slot wall.
        assert_eq!(
            distance_to_outline(&u, mm(7.0), mm(14.5), mm(8.0), mm(15.5)),
            mm(7.0)
        );

        // Copper in the slot is not copper well clear of the edge: a box whose
        // centre falls outside the ring reads zero.
        assert_eq!(
            distance_to_outline(&u, mm(19.5), mm(19.5), mm(20.5), mm(20.5)),
            0
        );

        // And a box straddling the slot wall touches the ring.
        assert_eq!(
            distance_to_outline(&u, mm(12.0), mm(18.0), mm(16.0), mm(22.0)),
            0
        );
    }
}
