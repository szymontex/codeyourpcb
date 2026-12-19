//! Path post-processing: simplification and output conversion.
//!
//! Converts raw grid paths from the A* pathfinder into minimal
//! [`RouteSegment`] and [`ViaPlacement`] output for `apply_routes()`.
//!
//! # Pipeline
//!
//! 1. [`simplify_path`] — merge collinear grid steps into minimal straight segments
//! 2. [`convert_to_route_segments`] — convert grid coordinates to Nm, apply trace widths

use cypcb_core::{Nm, Point};
use cypcb_drc::rules::clearance::segment_distance;
use cypcb_drc::rules::NetPad;
use cypcb_router::types::{RouteSegment, ViaPlacement};
use cypcb_rules::RoutingRuleSet;
use cypcb_world::{NetId, Via};

use crate::edge_guard::EdgeGuard;
use crate::grid::{index_to_layer, RoutingGrid};
use crate::pathfinder::GridNode;

/// A straight segment in grid coordinates (same layer, same direction).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathSegment {
    /// Start grid node.
    pub start: GridNode,
    /// End grid node.
    pub end: GridNode,
    /// Layer index (redundant with start/end but convenient).
    pub layer: u8,
}

/// A layer transition (via) detected in the grid path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerTransition {
    /// Grid position where the via is placed.
    pub position: GridNode,
    /// Source layer index.
    pub from_layer: u8,
    /// Destination layer index.
    pub to_layer: u8,
}

/// Result of simplifying a grid path.
#[derive(Debug, Clone)]
pub struct SimplifiedPath {
    /// Merged straight segments.
    pub segments: Vec<PathSegment>,
    /// Layer transitions (vias).
    pub transitions: Vec<LayerTransition>,
}

/// Simplify a raw grid path by merging collinear steps.
///
/// Adjacent nodes moving in the same direction (same dx, dy signs) on
/// the same layer collapse into a single [`PathSegment`]. Layer changes
/// produce [`LayerTransition`] entries.
///
/// A path of N collinear horizontal steps becomes 1 segment.
/// An L-shaped path becomes 2 segments.
/// A path crossing layers produces segments + transitions.
pub fn simplify_path(path: &[GridNode]) -> SimplifiedPath {
    let mut segments = Vec::new();
    let mut transitions = Vec::new();

    if path.len() < 2 {
        return SimplifiedPath {
            segments,
            transitions,
        };
    }

    let mut seg_start = path[0];
    let mut prev = path[0];

    for &node in &path[1..] {
        if node.2 != prev.2 {
            // Layer change — emit segment up to prev, then record transition
            if seg_start != prev {
                segments.push(PathSegment {
                    start: seg_start,
                    end: prev,
                    layer: seg_start.2,
                });
            }

            transitions.push(LayerTransition {
                position: prev,
                from_layer: prev.2,
                to_layer: node.2,
            });

            seg_start = node;
        } else {
            // Same layer — check if direction changed
            let dx1 = prev.0 as i32 - seg_start.0 as i32;
            let dy1 = prev.1 as i32 - seg_start.1 as i32;
            let dx2 = node.0 as i32 - prev.0 as i32;
            let dy2 = node.1 as i32 - prev.1 as i32;

            let dir_changed = if dx1 == 0 && dy1 == 0 {
                false // seg_start == prev, no direction yet
            } else {
                dx1.signum() != dx2.signum() || dy1.signum() != dy2.signum()
            };

            if dir_changed {
                segments.push(PathSegment {
                    start: seg_start,
                    end: prev,
                    layer: seg_start.2,
                });
                seg_start = prev;
            }
        }

        prev = node;
    }

    // Emit final segment
    if seg_start != prev {
        segments.push(PathSegment {
            start: seg_start,
            end: prev,
            layer: seg_start.2,
        });
    }

    SimplifiedPath {
        segments,
        transitions,
    }
}

/// Convert simplified grid path segments into [`RouteSegment`] and [`ViaPlacement`] output.
///
/// - Grid coordinates are converted to Nm via `grid.grid_to_nm()`
/// - Layer indices map to `Layer` enum (0→TopCopper, 1→BottomCopper, 2+→Inner)
/// - Trace width comes from `width_override` when the design states one for
///   this net, floored at the preset minimum; otherwise from the preset
/// - Via drill size comes from `rules.constraints_for_net(net_id).min_via_drill`
pub fn convert_to_route_segments(
    simplified: &SimplifiedPath,
    grid: &RoutingGrid,
    net_id: NetId,
    rules: &dyn RoutingRuleSet,
    width_override: Option<cypcb_core::Nm>,
) -> (Vec<RouteSegment>, Vec<ViaPlacement>) {
    let constraints = rules.constraints_for_net(net_id.id());
    // A design that writes `net VCC [width 0.3mm]` has said something the fab
    // preset cannot know. Its number wins, and never goes below the preset
    // minimum - a design cannot ask for copper thinner than the board house
    // will etch.
    let trace_width = width_override
        .map(|width| width.max(constraints.min_trace_width))
        .unwrap_or(constraints.min_trace_width);
    let via_drill = constraints.min_via_drill;

    let mut segments = Vec::with_capacity(simplified.segments.len());
    let mut vias = Vec::with_capacity(simplified.transitions.len());

    for seg in &simplified.segments {
        let start = grid.grid_to_nm(seg.start.0 as u32, seg.start.1 as u32);
        let end = grid.grid_to_nm(seg.end.0 as u32, seg.end.1 as u32);
        let layer = index_to_layer(seg.layer as usize);
        segments.push(RouteSegment::new(net_id, layer, trace_width, start, end));
    }

    for tr in &simplified.transitions {
        let pos = grid.grid_to_nm(tr.position.0 as u32, tr.position.1 as u32);
        let from = index_to_layer(tr.from_layer as usize);
        let to = index_to_layer(tr.to_layer as usize);
        vias.push(ViaPlacement::new(net_id, pos, via_drill, from, to));
    }

    (segments, vias)
}

/// Join to its pad a route that ended beside it.
///
/// A route ends at the centre of the cell that holds the pad's centre, and a
/// cell is up to 0.7 of its own width from the centre of anything inside it.
/// On a fine grid that is inside the copper of every pad; on a coarse one it
/// is beside a small pad, and the connection counts as routed while the pad
/// has nothing of its net on it. For every pad of a net that has copper, that
/// no copper of the net reaches, and that has an end of the net's copper
/// within `reach` of its centre, this lays a segment from that end to the
/// centre, on the layer of the end. It is laid like any other segment: not if
/// it comes nearer another net's copper than `min_clearance`, and not off the
/// board.
///
/// Returns how many segments it laid.
pub fn join_pins(
    segments: &mut Vec<RouteSegment>,
    vias: &[ViaPlacement],
    pads: &[NetPad],
    reach: Nm,
    min_clearance: Nm,
    edge: Option<&EdgeGuard>,
) -> usize {
    let mut laid = Vec::new();
    for pad in pads {
        let own = |s: &&RouteSegment| s.net_id == pad.net;
        if !segments.iter().any(|s| own(&s)) {
            continue;
        }
        let touched = segments.iter().filter(own).any(|s| {
            pad.mask & s.layer.to_copper_mask() != 0
                && pad.touched_by(s.start, s.end, s.width.0 / 2)
        }) || vias.iter().any(|v| {
            v.net_id == pad.net && pad.touched_by(v.position, v.position, v.outer_diameter.0 / 2)
        });
        if touched {
            continue;
        }

        // The nearest end of the net's copper on a layer the pad is on.
        let nearest = segments
            .iter()
            .filter(own)
            .filter(|s| pad.mask & s.layer.to_copper_mask() != 0)
            .flat_map(|s| [(s.start, s), (s.end, s)])
            .map(|(end, s)| (distance(end, pad.centre), end, s))
            .filter(|(apart, _, _)| *apart <= reach.0)
            .min_by_key(|(apart, _, _)| *apart);
        let Some((_, end, owner)) = nearest else {
            continue;
        };

        let (p1, p2) = ([end.x.0, end.y.0], [pad.centre.x.0, pad.centre.y.0]);
        // A stub keeps the clearance, or at least comes no nearer than the end
        // it starts from already is: on a pad at fine pitch that end is beside
        // the neighbour, and the stub goes away from it.
        let fine = |stub: i64, from_end: i64, need: i64| stub >= need || stub >= from_end;
        let clear_of_segments = segments
            .iter()
            .chain(laid.iter())
            .filter(|s| s.net_id != pad.net && s.layer == owner.layer)
            .all(|s| {
                let (a, b) = ([s.start.x.0, s.start.y.0], [s.end.x.0, s.end.y.0]);
                fine(
                    segment_distance(p1, p2, a, b),
                    segment_distance(p1, p1, a, b),
                    min_clearance.0 + owner.width.0 / 2 + s.width.0 / 2,
                )
            });
        let clear_of_vias = vias.iter().filter(|v| v.net_id != pad.net).all(|v| {
            let at = [v.position.x.0, v.position.y.0];
            fine(
                segment_distance(p1, p2, at, at),
                segment_distance(p1, p1, at, at),
                min_clearance.0 + owner.width.0 / 2 + v.outer_diameter.0 / 2,
            )
        });
        let clear_of_pads = pads
            .iter()
            .filter(|other| other.net != pad.net && other.mask & owner.layer.to_copper_mask() != 0)
            .all(|other| {
                fine(
                    other.distance_to(end, pad.centre),
                    other.distance_to(end, end),
                    min_clearance.0 + owner.width.0 / 2,
                )
            });
        if clear_of_segments
            && clear_of_vias
            && clear_of_pads
            && edge.is_none_or(|guard| guard.allows(p1, p2, owner.width))
        {
            laid.push(RouteSegment::new(
                pad.net,
                owner.layer,
                owner.width,
                end,
                pad.centre,
            ));
        }
    }
    let count = laid.len();
    segments.extend(laid);
    count
}

/// The parts of a path that are not on the board yet.
///
/// A search starts at a pin, and the cheapest way out of it is along the net's
/// own copper. Drawn as it is found, that way is the same trace twice and the
/// same hole drilled twice. A step along the middle of a segment of the net, or
/// down a via of it, is left out, and the path falls into what lies between.
pub fn not_yet_laid(
    grid: &RoutingGrid,
    net: NetId,
    path: &[GridNode],
    segments: &[RouteSegment],
    vias: &[ViaPlacement],
) -> Vec<Vec<GridNode>> {
    let at = |node: &GridNode| {
        let point = grid.grid_to_nm(node.0.into(), node.1.into());
        [point.x.0, point.y.0]
    };
    let laid = |from: &GridNode, to: &GridNode| {
        let (a, b) = (at(from), at(to));
        if from.2 != to.2 {
            let layers = [from.2, to.2].map(|layer| index_to_layer(layer.into()).to_copper_mask());
            return vias.iter().filter(|via| via.net_id == net).any(|via| {
                let copper = copper_of(via);
                [via.position.x.0, via.position.y.0] == a && layers.iter().all(|l| copper & l != 0)
            });
        }
        let layer = index_to_layer(from.2.into());
        segments
            .iter()
            .filter(|s| s.net_id == net && s.layer == layer)
            .any(|s| {
                let (start, end) = ([s.start.x.0, s.start.y.0], [s.end.x.0, s.end.y.0]);
                [a, b]
                    .iter()
                    .all(|&p| segment_distance(p, p, start, end) == 0)
            })
    };
    let mut pieces = Vec::new();
    let mut piece: Vec<GridNode> = Vec::new();
    for step in path.windows(2) {
        if laid(&step[0], &step[1]) {
            pieces.push(std::mem::take(&mut piece));
            continue;
        }
        if piece.is_empty() {
            piece.push(step[0]);
        }
        piece.push(step[1]);
    }
    pieces.push(piece);
    pieces.retain(|piece| !piece.is_empty());
    pieces
}

/// The copper layers a via has a ring on.
fn copper_of(placed: &ViaPlacement) -> u32 {
    let mut via = Via::new(placed.position, placed.net_id);
    via.start_layer = placed.start_layer;
    via.end_layer = placed.end_layer;
    via.copper_mask()
}

/// What a board already has that new copper must keep its distance from.
pub struct Surroundings<'a> {
    /// The segments on the board.
    pub segments: &'a [RouteSegment],
    /// The vias on the board.
    pub vias: &'a [ViaPlacement],
    /// Every pad, the ones on no net too.
    pub pads: &'a [NetPad],
    /// The edge of the board, when the rules keep copper off it.
    pub edge: Option<&'a EdgeGuard>,
    /// The holes that are not a via above: the path of the bit and its radius.
    pub holes: &'a [([i64; 2], [i64; 2], i64)],
    /// How far a hole keeps from every other, whatever its net.
    pub hole_to_hole: Nm,
}

/// Whether new copper keeps `clearance` from every other net's, its distance
/// from the edge of the board, and each new hole its distance from every hole.
pub fn keeps_clear(
    segments: &[RouteSegment],
    vias: &[ViaPlacement],
    board: &Surroundings,
    clearance: Nm,
) -> bool {
    // A segment of no length is a disc, so a via is one on each layer it has.
    struct Stroke {
        net: NetId,
        layers: u32,
        ends: [Point; 2],
        half: i64,
    }
    let strokes = |segments: &[RouteSegment], vias: &[ViaPlacement]| -> Vec<Stroke> {
        let of_segments = segments.iter().map(|s| Stroke {
            net: s.net_id,
            layers: s.layer.to_copper_mask(),
            ends: [s.start, s.end],
            half: s.width.0 / 2,
        });
        let of_vias = vias.iter().map(|v| Stroke {
            net: v.net_id,
            layers: copper_of(v),
            ends: [v.position, v.position],
            half: v.outer_diameter.0 / 2,
        });
        of_segments.chain(of_vias).collect()
    };
    let others = strokes(board.segments, board.vias);
    let at = |p: Point| [p.x.0, p.y.0];
    let drilled = |via: &ViaPlacement| (at(via.position), at(via.position), via.drill.0 / 2);
    let holes_clear = vias.iter().enumerate().all(|(index, via)| {
        let (here, _, radius) = drilled(via);
        let placed = board.vias.iter().chain(&vias[..index]).map(drilled);
        placed
            .chain(board.holes.iter().copied())
            .all(|(start, end, other)| {
                segment_distance(here, here, start, end) - radius - other >= board.hole_to_hole.0
            })
    });
    holes_clear
        && strokes(segments, vias).iter().all(|new| {
            others
                .iter()
                .filter(|other| other.net != new.net && other.layers & new.layers != 0)
                .all(|other| {
                    segment_distance(
                        at(new.ends[0]),
                        at(new.ends[1]),
                        at(other.ends[0]),
                        at(other.ends[1]),
                    ) >= new.half + other.half + clearance.0
                })
                && board
                    .pads
                    .iter()
                    .filter(|pad| pad.net != new.net && pad.mask & new.layers != 0)
                    .all(|pad| pad.distance_to(new.ends[0], new.ends[1]) >= new.half + clearance.0)
                && board.edge.is_none_or(|edge| {
                    edge.allows(at(new.ends[0]), at(new.ends[1]), Nm(2 * new.half))
                })
        })
}

fn distance(a: Point, b: Point) -> i64 {
    (((a.x.0 - b.x.0) as f64).hypot((a.y.0 - b.y.0) as f64)).round() as i64
}

/// Convert multiple raw grid paths for a net into final output.
///
/// Convenience wrapper: calls `simplify_path` + `convert_to_route_segments`
/// for each path, collecting all results. Logs post-processing stats.
pub fn paths_to_output(
    grid: &RoutingGrid,
    net_id: NetId,
    paths: &[Vec<GridNode>],
    rules: &dyn RoutingRuleSet,
    width_override: Option<cypcb_core::Nm>,
) -> (Vec<RouteSegment>, Vec<ViaPlacement>) {
    let mut all_segments = Vec::new();
    let mut all_vias = Vec::new();
    let mut raw_steps = 0usize;

    for path in paths {
        raw_steps += path.len();
        let simplified = simplify_path(path);
        let (segs, vias) =
            convert_to_route_segments(&simplified, grid, net_id, rules, width_override);
        all_segments.extend(segs);

        // Every via the path asked for is kept.
        //
        // Deleting the ones that landed on a pad left the two halves of a
        // route on two layers with nothing joining them: the board came back
        // open and every check agreed it was fine. The search refuses to
        // change layer on a pad now, so there is nothing here to delete.
        all_vias.extend(vias);
    }

    let filtered_count = raw_steps; // for logging
    tracing::info!(
        net_id = net_id.id(),
        raw_steps = filtered_count,
        segments = all_segments.len(),
        vias = all_vias.len(),
        "post-processing: {} raw steps -> {} segments, {} vias",
        filtered_count,
        all_segments.len(),
        all_vias.len()
    );

    (all_segments, all_vias)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::make_test_grid;
    use cypcb_core::Nm;
    use cypcb_rules::constraints::DesignConstraints;
    use cypcb_rules::RoutingRuleSet;
    use cypcb_world::{Layer, NetId};

    struct TestRules {
        base: DesignConstraints,
    }

    impl TestRules {
        fn new() -> Self {
            Self {
                base: DesignConstraints::default(),
            }
        }
    }

    impl RoutingRuleSet for TestRules {
        fn constraints_for_net(&self, _net_id: u32) -> &DesignConstraints {
            &self.base
        }
        fn via_cost(&self, from_layer: u8, to_layer: u8) -> f64 {
            let span = (from_layer as i16 - to_layer as i16).unsigned_abs() as f64;
            span * 2.0
        }
        fn layer_change_cost(&self, layer: u8) -> f64 {
            if layer == 0 {
                0.1
            } else {
                0.5
            }
        }
        fn clearance_between(&self, _net_a: u32, _net_b: u32) -> Nm {
            self.base.min_clearance
        }
    }

    #[test]
    fn collinear_merge_horizontal() {
        // 5 horizontal steps → 1 segment
        let path: Vec<GridNode> = (0..6).map(|x| (x, 5, 0)).collect();
        let simplified = simplify_path(&path);

        assert_eq!(
            simplified.segments.len(),
            1,
            "5 horizontal steps should merge into 1 segment"
        );
        assert_eq!(simplified.segments[0].start, (0, 5, 0));
        assert_eq!(simplified.segments[0].end, (5, 5, 0));
        assert_eq!(simplified.segments[0].layer, 0);
        assert!(simplified.transitions.is_empty());
    }

    #[test]
    fn collinear_merge_vertical() {
        let path: Vec<GridNode> = (0..8).map(|y| (3, y, 0)).collect();
        let simplified = simplify_path(&path);

        assert_eq!(simplified.segments.len(), 1);
        assert_eq!(simplified.segments[0].start, (3, 0, 0));
        assert_eq!(simplified.segments[0].end, (3, 7, 0));
    }

    #[test]
    fn collinear_merge_diagonal() {
        // Diagonal steps (1,1), (2,2), (3,3), (4,4) — same direction
        let path: Vec<GridNode> = (0..5).map(|i| (i, i, 0)).collect();
        let simplified = simplify_path(&path);

        assert_eq!(simplified.segments.len(), 1);
        assert_eq!(simplified.segments[0].start, (0, 0, 0));
        assert_eq!(simplified.segments[0].end, (4, 4, 0));
    }

    #[test]
    fn l_shaped_path_two_segments() {
        // Horizontal then vertical: L-shape
        let mut path: Vec<GridNode> = Vec::new();
        // Horizontal: (0,5) -> (5,5)
        for x in 0..=5 {
            path.push((x, 5, 0));
        }
        // Vertical: (5,5) -> (5,10)
        for y in 6..=10 {
            path.push((5, y, 0));
        }

        let simplified = simplify_path(&path);
        assert_eq!(
            simplified.segments.len(),
            2,
            "L-shaped path should produce 2 segments"
        );
        assert_eq!(simplified.segments[0].start, (0, 5, 0));
        assert_eq!(simplified.segments[0].end, (5, 5, 0));
        assert_eq!(simplified.segments[1].start, (5, 5, 0));
        assert_eq!(simplified.segments[1].end, (5, 10, 0));
        assert!(simplified.transitions.is_empty());
    }

    #[test]
    fn path_with_via_produces_transition() {
        // Horizontal on layer 0, then via, then horizontal on layer 1
        let path: Vec<GridNode> = vec![
            (0, 5, 0),
            (1, 5, 0),
            (2, 5, 0),
            (3, 5, 0),
            (3, 5, 1), // via
            (4, 5, 1),
            (5, 5, 1),
        ];

        let simplified = simplify_path(&path);
        assert_eq!(
            simplified.segments.len(),
            2,
            "Should have 2 segments (one per layer)"
        );
        assert_eq!(
            simplified.transitions.len(),
            1,
            "Should have 1 layer transition"
        );

        let via = &simplified.transitions[0];
        assert_eq!(via.position, (3, 5, 0));
        assert_eq!(via.from_layer, 0);
        assert_eq!(via.to_layer, 1);

        // Segment before via
        assert_eq!(simplified.segments[0].start, (0, 5, 0));
        assert_eq!(simplified.segments[0].end, (3, 5, 0));
        assert_eq!(simplified.segments[0].layer, 0);

        // Segment after via
        assert_eq!(simplified.segments[1].start, (3, 5, 1));
        assert_eq!(simplified.segments[1].end, (5, 5, 1));
        assert_eq!(simplified.segments[1].layer, 1);
    }

    #[test]
    fn coordinate_conversion_accuracy() {
        let grid = make_test_grid(100, 100, 63_500, 2); // 63.5µm resolution
        let rules = TestRules::new();
        let net_id = NetId::new(1);

        // Create a path from (10,20) to (50,20) on layer 0
        let path: Vec<GridNode> = (10..=50).map(|x| (x, 20, 0)).collect();
        let simplified = simplify_path(&path);
        let (segments, _vias) = convert_to_route_segments(&simplified, &grid, net_id, &rules, None);

        assert_eq!(segments.len(), 1);
        let seg = &segments[0];

        // Verify endpoint coordinates are within 1 grid cell of expected Nm
        let expected_start_x = 10 * 63_500 + 63_500 / 2; // center of cell 10
        let expected_end_x = 50 * 63_500 + 63_500 / 2; // center of cell 50
        let expected_y = 20 * 63_500 + 63_500 / 2;

        let err_start_x = (seg.start.x.raw() - expected_start_x).abs();
        let err_end_x = (seg.end.x.raw() - expected_end_x).abs();
        let err_y = (seg.start.y.raw() - expected_y).abs();

        assert!(
            err_start_x <= grid.resolution(),
            "Start X error {} exceeds resolution {}",
            err_start_x,
            grid.resolution()
        );
        assert!(
            err_end_x <= grid.resolution(),
            "End X error {} exceeds resolution {}",
            err_end_x,
            grid.resolution()
        );
        assert!(
            err_y <= grid.resolution(),
            "Y error {} exceeds resolution {}",
            err_y,
            grid.resolution()
        );

        // Layer should be TopCopper (index 0)
        assert_eq!(seg.layer, Layer::TopCopper);

        // Width should match rules
        assert_eq!(seg.width, rules.constraints_for_net(1).min_trace_width);
    }

    #[test]
    fn via_placement_correct_drill_and_layers() {
        let grid = make_test_grid(50, 50, 100_000, 2);
        let rules = TestRules::new();
        let net_id = NetId::new(5);

        // Path with a via at (25, 25)
        let path: Vec<GridNode> = vec![
            (20, 25, 0),
            (21, 25, 0),
            (22, 25, 0),
            (23, 25, 0),
            (24, 25, 0),
            (25, 25, 0),
            (25, 25, 1), // via
            (26, 25, 1),
            (27, 25, 1),
            (28, 25, 1),
            (29, 25, 1),
            (30, 25, 1),
        ];

        let simplified = simplify_path(&path);
        let (segments, vias) = convert_to_route_segments(&simplified, &grid, net_id, &rules, None);

        assert_eq!(segments.len(), 2);
        assert_eq!(vias.len(), 1);

        let via = &vias[0];
        assert_eq!(via.net_id, net_id);
        assert_eq!(via.drill, rules.constraints_for_net(5).min_via_drill);
        assert_eq!(via.start_layer, Layer::TopCopper);
        assert_eq!(via.end_layer, Layer::BottomCopper);

        // Via position should be at grid cell (25, 25) center
        let expected_x = 25 * 100_000 + 100_000 / 2;
        let expected_y = 25 * 100_000 + 100_000 / 2;
        assert_eq!(via.position.x.raw(), expected_x);
        assert_eq!(via.position.y.raw(), expected_y);
    }

    #[test]
    fn empty_and_single_node_paths() {
        let empty: Vec<GridNode> = vec![];
        let s = simplify_path(&empty);
        assert!(s.segments.is_empty());
        assert!(s.transitions.is_empty());

        let single: Vec<GridNode> = vec![(5, 5, 0)];
        let s = simplify_path(&single);
        assert!(s.segments.is_empty());
        assert!(s.transitions.is_empty());
    }

    #[test]
    fn two_node_path() {
        let path: Vec<GridNode> = vec![(0, 0, 0), (1, 0, 0)];
        let s = simplify_path(&path);
        assert_eq!(s.segments.len(), 1);
        assert_eq!(s.segments[0].start, (0, 0, 0));
        assert_eq!(s.segments[0].end, (1, 0, 0));
    }

    #[test]
    fn all_segments_get_correct_width() {
        let grid = make_test_grid(30, 30, 100_000, 2);
        let rules = TestRules::new();
        let net_id = NetId::new(3);
        let expected_width = rules.constraints_for_net(3).min_trace_width;

        // Z-shaped path: horizontal + diagonal + horizontal
        let mut path: Vec<GridNode> = Vec::new();
        for x in 0..=5 {
            path.push((x, 5, 0));
        }
        for i in 1..=5 {
            path.push((5 + i, 5 + i, 0));
        }
        for x in 11..=15 {
            path.push((x, 10, 0));
        }

        let simplified = simplify_path(&path);
        let (segments, _) = convert_to_route_segments(&simplified, &grid, net_id, &rules, None);

        assert_eq!(segments.len(), 3, "Z-shaped path should produce 3 segments");
        for seg in &segments {
            assert_eq!(
                seg.width, expected_width,
                "Every segment must have the rule-defined trace width"
            );
            assert_eq!(seg.net_id, net_id);
        }
    }

    #[test]
    fn new_copper_keeps_its_distance_from_every_other_net() {
        let (a, b) = (NetId::new(1), NetId::new(2));
        let wide = Nm::from_mm(0.2);
        let along = |net, layer, y: f64| {
            let (from, to) = (Point::from_mm(0.0, y), Point::from_mm(10.0, y));
            RouteSegment::new(net, layer, wide, from, to)
        };
        let clearance = Nm::from_mm(0.127);
        let clear = |new: &RouteSegment, laid: &[RouteSegment], vias: &[ViaPlacement]| {
            let board = Surroundings {
                segments: laid,
                vias,
                pads: &[],
                edge: None,
                holes: &[],
                hole_to_hole: Nm(0),
            };
            keeps_clear(std::slice::from_ref(new), &[], &board, clearance)
        };
        let new = along(a, Layer::TopCopper, 0.0);

        // Two 0.2mm traces: 0.327mm from middle to middle is the clearance.
        assert!(clear(&new, &[along(b, Layer::TopCopper, 0.327)], &[]));
        assert!(!clear(&new, &[along(b, Layer::TopCopper, 0.326)], &[]));
        assert!(clear(&new, &[along(b, Layer::BottomCopper, 0.0)], &[]));
        assert!(
            clear(&new, &[along(a, Layer::TopCopper, 0.1)], &[]),
            "its own"
        );

        // A via 0.6mm across is on every layer it passes.
        let via = |y: f64| ViaPlacement::through_hole(b, Point::from_mm(5.0, y), Nm::from_mm(0.3));
        for layer in [Layer::TopCopper, Layer::Inner(0), Layer::BottomCopper] {
            let new = along(a, layer, 0.0);
            assert!(clear(&new, &[], &[via(0.527)]));
            assert!(!clear(&new, &[], &[via(0.526)]));
        }
        // And a new via is measured as a trace is.
        let dropped = [ViaPlacement::through_hole(
            a,
            Point::from_mm(5.0, 0.5),
            Nm::from_mm(0.3),
        )];
        for (net, kept) in [(b, false), (a, true)] {
            let board = Surroundings {
                segments: &[along(net, Layer::Inner(0), 0.0)],
                vias: &[],
                pads: &[],
                edge: None,
                holes: &[],
                hole_to_hole: Nm(0),
            };
            assert_eq!(keeps_clear(&[], &dropped, &board, clearance), kept);
        }
    }

    #[test]
    fn a_new_hole_keeps_its_distance_from_every_hole() {
        let net = NetId::new(1);
        let drill = Nm::from_mm(0.3);
        let via = |net, x: f64| ViaPlacement::through_hole(net, Point::from_mm(x, 5.0), drill);
        let clear = |new: &[ViaPlacement], vias: &[ViaPlacement], slot: Option<f64>| {
            let holes: Vec<_> = slot
                .map(|x| {
                    (
                        [Nm::from_mm(x).0, 0],
                        [Nm::from_mm(x).0, 9_000_000],
                        500_000,
                    )
                })
                .into_iter()
                .collect();
            let board = Surroundings {
                segments: &[],
                vias,
                pads: &[],
                edge: None,
                holes: &holes,
                hole_to_hole: Nm::from_mm(0.5),
            };
            keeps_clear(&[], new, &board, Nm::from_mm(0.127))
        };
        // Two 0.3mm holes: 0.8mm from middle to middle, the net's own too.
        let new = [via(net, 5.0)];
        assert!(clear(&new, &[via(net, 5.8)], None));
        assert!(!clear(&new, &[via(net, 5.79)], None), "its own net's hole");
        assert!(!clear(&new, &[via(net, 5.0)], None), "the same hole");
        // A slot 1mm wide that passes 5mm above its own end.
        assert!(clear(&new, &[], Some(6.15)));
        assert!(!clear(&new, &[], Some(6.14)));
        // And the new ones from each other.
        assert!(clear(&[via(net, 5.0), via(net, 5.8)], &[], None));
        assert!(!clear(&[via(net, 5.0), via(net, 5.79)], &[], None));
    }

    #[test]
    fn a_path_along_the_nets_own_copper_starts_where_it_leaves_it() {
        let grid = make_test_grid(20, 20, 1_000_000, 2);
        let net = NetId::new(1);
        let at = |x: u32, y: u32| grid.grid_to_nm(x, y);
        let wide = Nm::from_mm(0.2);
        let trace = |net, layer, to| RouteSegment::new(net, layer, wide, at(2, 2), to);
        let via = |net| ViaPlacement::through_hole(net, at(5, 2), Nm::from_mm(0.3));

        // Along y = 2 to a via, down it, and on to (8, 5).
        let along = [(2, 2, 0), (3, 2, 0), (4, 2, 0), (5, 2, 0)];
        let off = [(5, 2, 1), (6, 3, 1), (7, 4, 1), (8, 5, 1)];
        let path = [along, off].concat();
        let whole_path = std::slice::from_ref(&path);
        let left = |segments: &[RouteSegment], vias: &[ViaPlacement]| {
            not_yet_laid(&grid, net, &path, segments, vias)
        };
        let whole = trace(net, Layer::TopCopper, at(9, 2));
        assert_eq!(left(&[], &[]), whole_path, "nothing is laid");
        assert_eq!(
            left(std::slice::from_ref(&whole), &[via(net)]),
            [off.to_vec()]
        );
        assert_eq!(
            left(std::slice::from_ref(&whole), &[]),
            [path[3..].to_vec()],
            "the hole is still to be drilled"
        );
        assert_eq!(
            left(&[], &[via(net)]),
            [along.to_vec(), off.to_vec()],
            "what is laid in the middle parts the path"
        );
        // A trace that ends at 4mm covers half the step between the middles of
        // cells 3 and 4: the step is still to be laid.
        let short = trace(net, Layer::TopCopper, Point::new(Nm(4_000_000), at(2, 2).y));
        assert_eq!(left(&[short], &[]), [path[1..].to_vec()]);

        // Another net's copper, and the other layer's, is not the path's.
        let other = NetId::new(2);
        assert_eq!(
            left(&[trace(other, Layer::TopCopper, at(9, 2))], &[via(other)]),
            whole_path
        );
        assert_eq!(
            left(&[trace(net, Layer::BottomCopper, at(9, 2))], &[]),
            whole_path
        );
        // A via that does not reach the layer the path goes to.
        let mut blind = via(net);
        blind.end_layer = Layer::Inner(0);
        assert_eq!(left(&[], &[blind]), whole_path);
        assert!(not_yet_laid(&grid, net, &along, &[whole], &[]).is_empty());
    }

    #[test]
    fn new_copper_keeps_its_distance_from_the_edge() {
        let mut world = cypcb_world::BoardWorld::new();
        world.set_board("t".into(), (Nm::from_mm(20.0), Nm::from_mm(10.0)), 2);
        let edge = EdgeGuard::of_board(&world, Nm::from_mm(0.3));
        let board = Surroundings {
            segments: &[],
            vias: &[],
            pads: &[],
            edge: edge.as_ref(),
            holes: &[],
            hole_to_hole: Nm(0),
        };
        let clear = |y: f64| {
            let (from, to) = (Point::from_mm(5.0, y), Point::from_mm(15.0, y));
            let new =
                RouteSegment::new(NetId::new(1), Layer::TopCopper, Nm::from_mm(0.2), from, to);
            keeps_clear(&[new], &[], &board, Nm::from_mm(0.127))
        };
        assert!(clear(0.4));
        assert!(!clear(0.39));
    }
}
