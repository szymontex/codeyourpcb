//! PathFinder negotiated congestion routing strategy.
//!
//! Implements VPR-style iterative rip-up and reroute using a shared
//! [`CongestionMap`]. All nets are routed simultaneously on the grid.
//! Each iteration re-routes nets that pass through overused cells with
//! increasing congestion penalties until convergence (zero overused cells)
//! or the iteration cap is reached.
//!
//! # Algorithm Overview
//!
//! 1. Route all nets on the grid using A* with congestion-augmented cost.
//! 2. After all nets: update history costs on overused cells.
//! 3. Re-route only nets passing through overused cells (McMurchie and
//!    Ebeling, *PathFinder*, ACM/SIGDA FPGA 1995, section 3.5).
//! 4. Repeat until convergence or iteration cap (50).
//!
//! The congestion cost is added to the A* neighbor cost; the heuristic
//! remains unadulterated to preserve admissibility.

use std::collections::HashMap;

use cypcb_router::types::{
    Finishing, RouteSegment, RoutingResult, SmoothingSnapshot, ViaPlacement,
};
use cypcb_rules::RoutingRuleSet;
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::BoardWorld;

use crate::astar_grid::{astar_grid_from, GridSearchScratch};
use crate::clearance_field::ClearanceField;
use crate::congestion::CongestionMap;
use crate::cost::RoutingCost;
use crate::edge_guard::EdgeGuard;
use crate::grid::{RoutingGrid, CELL_OBSTACLE, CELL_PAD};
use crate::orchestrator::{
    build_spanning_tree, extract_ratsnest, is_multi_layer, order_nets, pad_to_grid_node, NetRoute,
};
use crate::pathfinder::{GridNode, PadZone};
use crate::postprocess;
use crate::repair::Blocker;
use crate::smoother::smooth_routes_within_edge;
use crate::strategy::RoutingStrategy;
use crate::via_optimizer::{optimize_vias, BoardObstacles, NO_NET};
use crate::AutorouteConfig;

/// What a layer change on a pad's copper costs the search by default.
///
/// Large enough that a route takes any reasonable detour instead, small enough
/// that a net with nowhere else to go still gets through - the alternative is
/// an abandoned connection, and this project has measured five vetoes that
/// cost more than they bought. `AutorouteConfig::pad_layer_change_penalty`
/// carries the value; this is what it defaults to.
pub const PAD_LAYER_CHANGE_PENALTY: f64 = 50.0;

/// Maximum number of PathFinder iterations before declaring non-convergence.
pub const MAX_PATHFINDER_ITERATIONS: u32 = 50;

/// PathFinder negotiated congestion routing strategy.
///
/// Routes all nets simultaneously using VPR-style iterative negotiated
/// congestion. Each iteration penalizes overused cells more heavily,
/// forcing nets to find alternative paths. Converges when no cells
/// have more than one net occupying them.
pub struct PathFinderStrategy;

impl RoutingStrategy for PathFinderStrategy {
    fn name(&self) -> &str {
        "pathfinder"
    }

    fn route(
        &self,
        world: &mut BoardWorld,
        library: &FootprintLibrary,
        rules: &dyn RoutingRuleSet,
        config: &AutorouteConfig,
    ) -> RoutingResult {
        self.route_with_blockers(world, library, rules, config, &[])
    }
}

impl PathFinderStrategy {
    /// Resolve the grid resolution this strategy will use for `world`.
    ///
    /// The repair pass needs the same number, so that a cell it forbids lands
    /// where the router will look for it.
    pub fn resolution_for(
        world: &mut BoardWorld,
        rules: &dyn RoutingRuleSet,
        config: &AutorouteConfig,
    ) -> i64 {
        if let Some((board_size, _)) = world.board_info() {
            config.resolve_adaptive_grid_resolution(
                rules,
                board_size.width.raw(),
                board_size.height.raw(),
            )
        } else {
            config.resolve_grid_resolution(rules)
        }
    }

    /// Route the board, refusing every cell named in `blockers`.
    ///
    /// `blockers` is empty on a first pass. The repair pass fills it from real
    /// DRC output, so the router is denied exactly the places the checker
    /// complained about instead of everywhere a geometric rule might apply -
    /// which is what separates this from the blanket vetoes that traded
    /// completeness for correctness.
    pub fn route_with_blockers(
        &self,
        world: &mut BoardWorld,
        library: &FootprintLibrary,
        rules: &dyn RoutingRuleSet,
        config: &AutorouteConfig,
        blockers: &[Blocker],
    ) -> RoutingResult {
        let _span = tracing::info_span!("pathfinder_strategy").entered();
        tracing::info!(
            routing_strategy = self.name(),
            "Starting PathFinder routing"
        );

        // Resolve grid resolution (adaptive for large boards)
        let resolution = Self::resolution_for(world, rules, config);

        // Build grid
        let mut grid = match RoutingGrid::from_board_with_pads(
            world,
            library,
            rules,
            resolution,
            config.pad_rect_extra_cells,
        ) {
            Some(g) => g,
            None => {
                return RoutingResult::failed("Failed to build routing grid (no board entity?)")
            }
        };

        // The holes already drilled, for a search that keeps a new via its
        // distance from them. Read only when it will be charged.
        if config.via_near_hole_penalty > 0.0 {
            grid.set_fixed_holes(BoardObstacles::from_board(world, library).holes().collect());
        }

        // Step 4 of `docs/router-plan.md`. Built only when something will read
        // it, because the transform costs about twice what the grid does and a
        // barrier of zero would pay that for nothing.
        //
        // Seeded from the board as it arrives - pads, keepouts, copper the
        // designer drew - and not rebuilt as routing lays more. That is the
        // documented limit of step 1 and it is the right half to price here:
        // the cross-tab puts more than half of every introduced violation on a
        // cell the grid marked as a pad, and a pad is in this field.
        let field = if config.clearance_barrier > 0.0 {
            Some(ClearanceField::from_board(world, library, &grid))
        } else {
            None
        };

        // Forbid the cells a previous pass was caught violating.
        let layer_count = grid.layer_count() as usize;
        for blocker in blockers {
            let (gx, gy) = grid.nm_to_grid(blocker.at);
            for layer in 0..layer_count {
                if blocker.covers_layer(layer) {
                    grid.mark_obstacle(gx, gy, layer, blocker.radius_cells, CELL_OBSTACLE);
                }
            }
        }

        // Extract ratsnest
        let mut ratsnest = extract_ratsnest(world, library);
        drop_pads_existing_copper_already_joins(world, &mut grid, &mut ratsnest);
        if ratsnest.is_empty() {
            tracing::info!("No nets to route");
            return RoutingResult::complete(Vec::new(), Vec::new());
        }

        // Order nets (short first, power last)
        let order = order_nets(&ratsnest);

        // Widths the design states per net. Read once, before the ratsnest walk
        // borrows the world, and keyed by the raw id so the lookup in the
        // output loop is a hash of a u32 rather than of a net name.
        let net_widths: HashMap<u32, cypcb_core::Nm> = ratsnest
            .iter()
            .filter_map(|net| {
                let width = world.net_constraints(net.net_id)?.width?;
                Some((net.net_id.id(), width))
            })
            .collect();

        // Run PathFinder iteration loop
        let loop_result =
            pathfinder_loop(&mut grid, &ratsnest, &order, rules, config, field.as_ref());

        // Post-process: convert grid paths to segments and vias
        let mut all_segments = Vec::new();
        let mut all_vias = Vec::new();

        for net in &ratsnest {
            if let Some(paths) = loop_result.routed_paths.get(&net.net_id.id()) {
                let (segs, vias) = postprocess::paths_to_output(
                    &grid,
                    net.net_id,
                    paths,
                    rules,
                    net_widths.get(&net.net_id.id()).copied(),
                );
                all_segments.extend(segs);
                all_vias.extend(vias);
            }
        }

        // Smooth traces and optimize vias
        let min_clearance = rules.constraints_for_net(0).min_clearance;
        let edge_guard =
            EdgeGuard::of_board(world, rules.constraints_for_net(0).min_edge_clearance);
        let pre_smooth_segments = all_segments.len();
        let pre_smooth_vias = all_vias.len();

        // Group segments by net_id, smooth each net with other-net context
        let net_ids: Vec<cypcb_world::NetId> = {
            let mut ids: Vec<_> = all_segments.iter().map(|s| s.net_id).collect();
            ids.sort_by_key(|n| n.id());
            ids.dedup();
            ids
        };

        let pads = cypcb_drc::rules::net_pads(world, library);
        let mut smoothed_segments = Vec::new();
        for net_id in &net_ids {
            if !config.smoothing {
                smoothed_segments
                    .extend(all_segments.iter().filter(|s| s.net_id == *net_id).cloned());
                continue;
            }

            let net_segs: Vec<_> = all_segments
                .iter()
                .filter(|s| s.net_id == *net_id)
                .cloned()
                .collect();
            let other_segs: Vec<_> = all_segments
                .iter()
                .filter(|s| s.net_id != *net_id)
                .cloned()
                .collect();
            let net_vias: Vec<_> = all_vias
                .iter()
                .filter(|v| v.net_id == *net_id)
                .map(|v| v.position)
                .collect();
            let smoothed = smooth_routes_within_edge(
                &net_segs,
                &other_segs,
                &net_vias,
                &pads,
                min_clearance,
                config.params.roundness,
                edge_guard.as_ref(),
            );
            smoothed_segments.extend(smoothed);
        }
        let smoothing = config.smoothing.then(|| {
            Box::new(SmoothingSnapshot {
                before: std::mem::take(&mut all_segments),
                after: smoothed_segments.clone(),
                vias: all_vias.clone(),
            })
        });
        all_segments = smoothed_segments;

        let hole_to_hole = rules.constraints_for_net(0).min_hole_to_hole;
        let obstacles = BoardObstacles::from_board_with_edge(
            world,
            library,
            rules.constraints_for_net(0).min_edge_clearance,
        );
        let (optimized_segments, optimized_vias) = optimize_vias(
            all_segments,
            all_vias,
            &obstacles,
            min_clearance,
            hole_to_hole,
        );
        all_segments = optimized_segments;
        all_vias = optimized_vias;

        // A route ends in the cell that holds its pin, which on a coarse grid
        // can be beside a small pad and not on it.
        let joined = postprocess::join_pins(
            &mut all_segments,
            &all_vias,
            &pads,
            cypcb_core::Nm(grid.resolution()),
            min_clearance,
            edge_guard.as_ref(),
        );
        tracing::info!(joined, "pins joined to the copper that ended beside them");

        // The connections found after the negotiation, each only if it keeps
        // the clearance from everything above and from the ones before it. They
        // go out beside the routing and not in it, so it is judged as it was.
        let mut every_pad = pads.clone();
        every_pad.extend(cypcb_drc::rules::pads_on_no_net(world, library));
        let (drawn, placed) = copper_of_the_board(world);
        let holes: Vec<_> = obstacles.holes().collect();
        let mut with_added = all_segments.clone();
        let mut vias_with_added = all_vias.clone();
        let mut connections = 0;
        for (net_id, path) in &loop_result.finished {
            let net = cypcb_world::NetId::new(*net_id);
            let (segments, vias) = postprocess::paths_to_output(
                &grid,
                net,
                &postprocess::not_yet_laid(
                    &grid,
                    net,
                    path,
                    &[with_added.as_slice(), &drawn].concat(),
                    &[vias_with_added.as_slice(), &placed].concat(),
                ),
                rules,
                net_widths.get(net_id).copied(),
            );
            let clear_of = |laid: &[RouteSegment], drilled: &[ViaPlacement]| {
                let board = postprocess::Surroundings {
                    segments: laid,
                    vias: drilled,
                    pads: &every_pad,
                    edge: edge_guard.as_ref(),
                    holes: &holes,
                    hole_to_hole,
                };
                postprocess::keeps_clear(&segments, &vias, &board, min_clearance)
            };
            if clear_of(&with_added, &vias_with_added) && clear_of(&drawn, &placed) {
                with_added.extend(segments);
                vias_with_added.extend(vias);
                connections += 1;
            }
        }
        let finishing = (connections > 0).then(|| {
            postprocess::join_pins(
                &mut with_added,
                &vias_with_added,
                &pads,
                cypcb_core::Nm(grid.resolution()),
                min_clearance,
                edge_guard.as_ref(),
            );
            tracing::info!(connections, "open connections that can still be laid");
            Box::new(loop_result.finishing(
                with_added.split_off(all_segments.len()),
                vias_with_added.split_off(all_vias.len()),
                connections,
            ))
        });

        tracing::info!(
            pre_smooth_segments,
            post_smooth_segments = all_segments.len(),
            pre_smooth_vias,
            post_smooth_vias = all_vias.len(),
            routing_strategy = self.name(),
            "Post-routing smoothing complete"
        );

        if loop_result.is_clean() {
            tracing::info!(
                segments = all_segments.len(),
                vias = all_vias.len(),
                iterations = loop_result.iterations,
                converged = loop_result.converged,
                tier_two_connections = loop_result.tier_two_connections,
                stripped_nets = loop_result.stripped_nets,
                routing_strategy = self.name(),
                "All nets routed successfully"
            );
            RoutingResult {
                smoothing,
                finishing,
                ..RoutingResult::complete(all_segments, all_vias)
            }
        } else {
            tracing::warn!(
                unrouted_nets = loop_result.unrouted.len(),
                unrouted_connections = loop_result.unrouted_connections,
                iterations = loop_result.iterations,
                converged = loop_result.converged,
                routing_strategy = self.name(),
                "Some nets could not be routed"
            );
            RoutingResult {
                smoothing,
                finishing,
                ..RoutingResult::partial(all_segments, all_vias, loop_result.unrouted_connections)
            }
        }
    }
}

/// The traces and vias the board carried before it was routed, as the router
/// writes its own. Copper on no net gets a number no net has.
fn copper_of_the_board(world: &mut BoardWorld) -> (Vec<RouteSegment>, Vec<ViaPlacement>) {
    use cypcb_world::components::trace::{Trace, Via};
    let ecs = world.ecs_mut();
    let segments = ecs
        .query::<&Trace>()
        .iter(ecs)
        .flat_map(|trace| {
            let net = trace.net_id.unwrap_or(NO_NET);
            trace
                .strokes()
                .map(move |(s, width)| RouteSegment::new(net, trace.layer, width, s.start, s.end))
                .collect::<Vec<_>>()
        })
        .collect();
    let vias = ecs
        .query::<&Via>()
        .iter(ecs)
        .map(|via| ViaPlacement {
            net_id: via.net_id.unwrap_or(NO_NET),
            position: via.position,
            drill: via.drill,
            outer_diameter: via.outer_diameter,
            start_layer: via.start_layer,
            end_layer: via.end_layer,
        })
        .collect();
    (segments, vias)
}

/// Result of the PathFinder iteration loop.
pub struct PathFinderLoopResult {
    /// Per-net routed grid paths.
    pub routed_paths: HashMap<u32, Vec<Vec<GridNode>>>,
    /// Paths for connections the negotiation left open, found after it, each
    /// with its net. They are not among `routed_paths` and their connections
    /// count as unrouted: the grid let them through, and whether they keep
    /// their distance is measured on the copper.
    pub finished: Vec<(u32, Vec<GridNode>)>,
    /// Net IDs that could not be routed after all iterations.
    pub unrouted: Vec<u32>,
    /// How many two-pin connections those nets are still short of.
    ///
    /// Never smaller than `unrouted.len()`, and larger whenever one net lost
    /// more than one connection. This is the number `RoutingStatus::Partial`
    /// reports, because that is what its field says it holds.
    pub unrouted_connections: usize,
    /// Number of iterations run.
    pub iterations: u32,
    /// Whether the algorithm converged (zero overused cells).
    pub converged: bool,
    /// How many cells were overused at the end of each iteration.
    ///
    /// The trajectory, not just where it stopped. Two runs that end at the
    /// same count can have got there in opposite ways, and the question this
    /// vector is on - why a cost change of a hundredth moves the result by 28
    /// violations - is a question about the path, not the endpoint.
    pub overuse_per_iteration: Vec<usize>,
    /// Connections routed on tier 2 of the pad-zone admission.
    pub tier_two_connections: usize,
    /// Nets stripped after the negotiation because they shared copper.
    pub stripped_nets: usize,
    /// Nets still sharing copper with another net when routing ended.
    pub shorted_nets: usize,
}

/// Take out the pads copper already on the board connects.
///
/// The router asks for a spanning tree over every pad of a net, so a net a
/// designer has already wired by hand is routed again and the board ends up
/// with two copies of one connection. Only one pad per piece of copper needs
/// a route to it.
///
/// The pieces are [`cypcb_drc::rules::copper_pieces`]: what `check` reports
/// `net-split` from and the viewer draws its ratsnest from. This used to be
/// its own reading of the board - a pad counted as on a trace when its box
/// overlapped the segment's - and it was the third answer to one question.
///
/// The pad kept for a piece of copper hands that piece to the grid: a route
/// to the pad may start or stop anywhere on it, instead of running beside the
/// wire to reach the pad at its end. The other pads of the piece are part of
/// it, so a piece that is two pads touching and nothing else is reached at
/// whichever of the two is nearer. Such a pad is reached at its centre, as a
/// pad the ratsnest routes to is: a goal anywhere in its copper let a route
/// graze its edge and stop, which R-08 measured on multi_ic's J2.5 at 29.9
/// degrees.
fn drop_pads_existing_copper_already_joins(
    world: &mut BoardWorld,
    grid: &mut RoutingGrid,
    ratsnest: &mut [NetRoute],
) {
    let copper = cypcb_drc::rules::copper_pieces(world);

    for net in ratsnest.iter_mut() {
        let Some(pieces) = copper.iter().find(|pieces| pieces.net == net.net_id) else {
            continue;
        };

        // One pad per piece, plus every pad the pieces do not name.
        let piece_of: Vec<Option<usize>> = net
            .pads
            .iter()
            .map(|pad| {
                pieces.pieces.iter().position(|piece| {
                    piece
                        .pins
                        .iter()
                        .any(|pin| pin.at == pad.position && pin.pin == pad.pin)
                })
            })
            .collect();
        let mut kept: Vec<usize> = Vec::new();
        let mut pads = Vec::with_capacity(net.pads.len());
        for (pad, &piece) in net.pads.iter().zip(&piece_of) {
            match piece {
                Some(index) if kept.contains(&index) => {
                    tracing::debug!(
                        net = %net.net_name,
                        pin = %pad.pin,
                        "pad already connected by copper on the board"
                    );
                }
                Some(index) => {
                    kept.push(index);
                    let piece = &pieces.pieces[index];
                    let mut cells = Vec::new();
                    // The other pads of the piece, each at its centre on
                    // every layer it is on. A pad on
                    // the kept pad's own cell - one land drawn twice, as a
                    // USB-C receptacle's A4 and B9 are - adds no copper, and
                    // registering it only made the kept pad a start for every
                    // later connection of the net: on esp32_starter VBUS then
                    // routed across the channel BOOT needs, and BOOT stayed
                    // open.
                    let kept_at = crate::orchestrator::pad_to_grid_node(grid, pad);
                    for (other, _) in net
                        .pads
                        .iter()
                        .zip(&piece_of)
                        .filter(|(other, of)| **of == Some(index) && !std::ptr::eq(*other, pad))
                    {
                        let (gx, gy, _) = crate::orchestrator::pad_to_grid_node(grid, other);
                        if (gx, gy) == (kept_at.0, kept_at.1) {
                            continue;
                        }
                        for layer in 0..grid.layer_count() {
                            if other.layer_mask & (1 << layer) != 0 {
                                cells.push((gx, gy, layer));
                            }
                        }
                    }
                    if piece.is_conductor() {
                        for segment in &piece.segments {
                            let Some(layer) = crate::grid::layer_to_index(segment.layer) else {
                                continue;
                            };
                            cells.extend(grid.copper_cells_of_segment(
                                segment.start,
                                segment.end,
                                segment.half_width,
                                layer,
                            ));
                        }
                        for via in &piece.vias {
                            cells.extend(grid.copper_cells_of_via(via));
                        }
                    }
                    grid.set_hand_copper(net.net_id.id(), kept_at, cells);
                    pads.push(pad.clone());
                }
                None => pads.push(pad.clone()),
            }
        }
        net.pads = pads;
    }
}

/// Price a via by the holes closer to it than the hole-to-hole rule allows.
///
/// A route's hole is spread over its neighbours as the map records it. A hole
/// on the board before routing is spread here, once, over every cell whose
/// centre is too close to it on every layer: a pin or a slot is drilled
/// through the board. The distance is measured to the path of the bit, so a
/// slot keeps a via off its whole length.
fn mark_near_holes(
    congestion_map: &mut CongestionMap,
    grid: &RoutingGrid,
    rules: &dyn RoutingRuleSet,
    penalty: f64,
) {
    let constraints = rules.constraints_for_net(0);
    let via_radius = constraints.min_via_drill.raw() / 2;
    let spacing = constraints.min_hole_to_hole.raw();
    congestion_map.set_near_hole_penalty(penalty, 2 * via_radius + spacing, grid.resolution());

    let mut cells = Vec::new();
    for &(start, end, radius) in grid.fixed_holes() {
        let reach = via_radius + radius + spacing;
        let low = grid.nm_to_grid(cypcb_core::Point::new(
            cypcb_core::Nm::new(start[0].min(end[0]) - reach),
            cypcb_core::Nm::new(start[1].min(end[1]) - reach),
        ));
        let high = grid.nm_to_grid(cypcb_core::Point::new(
            cypcb_core::Nm::new(start[0].max(end[0]) + reach),
            cypcb_core::Nm::new(start[1].max(end[1]) + reach),
        ));
        for gy in low.1..=high.1 {
            for gx in low.0..=high.0 {
                let at = grid.grid_to_nm(gx, gy);
                if distance_to_path([at.x.raw(), at.y.raw()], start, end) < reach as f64 {
                    for layer in 0..grid.layer_count() {
                        cells.push((gx, gy, layer));
                    }
                }
            }
        }
    }
    congestion_map.mark_near_fixed_hole(&cells);
}

/// How far a point is from the segment `start`-`end`, in nm.
fn distance_to_path(at: [i64; 2], start: [i64; 2], end: [i64; 2]) -> f64 {
    let (px, py) = ((at[0] - start[0]) as f64, (at[1] - start[1]) as f64);
    let (dx, dy) = ((end[0] - start[0]) as f64, (end[1] - start[1]) as f64);
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 {
        ((px * dx + py * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ((px - t * dx).powi(2) + (py - t * dy).powi(2)).sqrt()
}

/// Run the PathFinder negotiated congestion iteration loop.
///
/// This is the core algorithm:
/// 1. Initialize CongestionMap and per-net cell index.
/// 2. Iteration 1: route all nets.
/// 3. Subsequent iterations: only re-route nets through overused cells.
/// 4. After each iteration: update history, check convergence.
pub fn pathfinder_loop(
    grid: &mut RoutingGrid,
    ratsnest: &[NetRoute],
    order: &[usize],
    rules: &dyn RoutingRuleSet,
    config: &AutorouteConfig,
    field: Option<&ClearanceField>,
) -> PathFinderLoopResult {
    let _span = tracing::info_span!("pathfinder_loop").entered();

    let width = grid.width();
    let height = grid.height();
    let layers = grid.layer_count();

    // The search's working memory, made once for this grid and handed to every
    // connection routed on it. It used to be three collections allocated per
    // connection inside `pathfinding::astar` - on a board with hundreds of
    // connections and up to fifty iterations, tens of thousands of times.
    let mut scratch = GridSearchScratch::for_grid(width, height, layers as usize);

    // Initialize congestion map
    let mut congestion_map = CongestionMap::new(width, height, layers);
    let mut overuse_per_iteration: Vec<usize> = Vec::new();
    congestion_map.set_ring_penalty(config.via_ring_penalty);
    congestion_map.set_stack_penalty(config.via_stack_penalty);
    if config.via_near_hole_penalty > 0.0 {
        mark_near_holes(
            &mut congestion_map,
            grid,
            rules,
            config.via_near_hole_penalty,
        );
    }

    // Per-net cell index: net_id -> cells occupied by this net.
    // Enables O(path_length) rip-up instead of scanning the entire grid.
    let mut net_cells: HashMap<u32, Vec<(u32, u32, u8)>> = HashMap::new();

    // Per-net connections that only a tier-2 search could route, as indices
    // into the net's spanning tree. Kept for the last routing of each net.
    let mut tier_two: HashMap<u32, Vec<usize>> = HashMap::new();

    // Per-net routed paths: net_id -> list of GridNode paths
    let mut routed_paths: HashMap<u32, Vec<Vec<GridNode>>> = HashMap::new();
    // Which connection of the net's spanning tree each of those paths is.
    let mut routed_connections: HashMap<u32, Vec<usize>> = HashMap::new();

    // Precompute pad zones per net
    let pad_zones_per_net: Vec<Vec<PadZone>> = ratsnest
        .iter()
        .map(|net| {
            net.pads
                .iter()
                .map(|pad| {
                    crate::orchestrator::pad_to_zone_with_margin(
                        grid,
                        pad,
                        config.pad_zone_margin_cells,
                    )
                })
                .collect()
        })
        .collect();

    // History cost escalation: starts at 0.5, increases by 0.1 per iteration
    let beta_base = 0.5_f64;
    let beta_increment = 0.1_f64;

    let mut converged = false;
    let mut final_iteration = 0u32;
    // Negotiated congestion is supposed to shrink the overused set until it is
    // empty. When it stops shrinking it has settled on a conflict it cannot
    // resolve, and every further iteration re-routes the same nets to the same
    // places - only slower, because the history cost keeps growing and A*
    // explores more of the grid each time. Stop after this many iterations
    // without a new best.
    let stagnation_limit = config.stagnation_limit;
    // Path cells per net, rings excluded, for reporting contested copper.
    let mut trace_cells: HashMap<u32, Vec<(u32, u32, u8)>> = HashMap::new();
    // Ring cells per net, so a rip-up takes its rings' price with it.
    let mut ring_cells: HashMap<u32, Vec<(u32, u32, u8)>> = HashMap::new();
    let mut hole_cells: HashMap<u32, Vec<(u32, u32, u8)>> = HashMap::new();
    let mut best_overused = usize::MAX;
    let mut iterations_without_progress = 0u32;

    // `max_ripup_iterations` has been on `AutorouteConfig` all along and only
    // the legacy orchestrator read it - this strategy ran to a private
    // constant. Zero means the constant, so a caller that says nothing gets
    // what it got before.
    let iteration_cap = if config.max_ripup_iterations == 0 {
        MAX_PATHFINDER_ITERATIONS
    } else {
        config.max_ripup_iterations.min(MAX_PATHFINDER_ITERATIONS)
    };

    // Pass 0 is the negotiation. Pass 1 strips the nets that ended it
    // sharing copper with another net and routes them again where only
    // tier 1 may go.
    let mut pass = 0u8;
    let mut victims: Vec<usize> = Vec::new();
    let mut stripped_nets = 0usize;
    'passes: loop {
        let iterations = if pass == 0 {
            1..=iteration_cap
        } else {
            final_iteration + 1..=final_iteration + 1
        };
        for iteration in iterations {
            final_iteration = iteration;
            let _iter_span = tracing::info_span!("pathfinder_iteration", iteration).entered();

            // Determine which nets to re-route
            let nets_to_route: Vec<usize> = if pass == 1 {
                victims.clone()
            } else if iteration == 1 {
                // First iteration: route all nets
                order.to_vec()
            } else {
                // Subsequent: only nets passing through overused cells
                let overused = congestion_map.overused_cells();
                overuse_per_iteration.push(overused.len());
                if overused.is_empty() {
                    converged = true;
                    tracing::info!(iteration, "PathFinder converged — zero overused cells");
                    break;
                }

                if overused.len() < best_overused {
                    best_overused = overused.len();
                    iterations_without_progress = 0;
                } else {
                    iterations_without_progress += 1;
                    if stagnation_limit > 0 && iterations_without_progress >= stagnation_limit {
                        tracing::info!(
                            iteration,
                            overused = overused.len(),
                            "PathFinder stalled — overused set stopped shrinking"
                        );
                        break;
                    }
                }

                nets_needing_reroute(order, ratsnest, &net_cells, &overused)
            };

            let nets_to_route_count = nets_to_route.len();

            for &net_idx in &nets_to_route {
                let net = &ratsnest[net_idx];
                let net_id = net.net_id.id();

                // Rip up previous route if exists.
                //
                // Clear only the cells this net actually recorded. Scanning the whole
                // grid for the net id (clear_route) does the same work in
                // width * height * layers steps per rip-up, and PathFinder rips up
                // most nets on every iteration.
                if let Some(rings) = ring_cells.remove(&net_id) {
                    congestion_map.unmark_rings(&rings);
                }
                if let Some(holes) = hole_cells.remove(&net_id) {
                    congestion_map.unmark_holes(&holes);
                }
                if let Some(cells) = net_cells.remove(&net_id) {
                    congestion_map.unmark_net(&cells);
                    grid.clear_cells(&cells, net_id);
                }
                routed_paths.remove(&net_id);
                tier_two.remove(&net_id);

                // Route this net's connections
                let connections = build_spanning_tree(&net.pads);
                let net_pad_zones = &pad_zones_per_net[net_idx];

                // A via's ring plus the clearance and half the trace that meets it:
                // the radius the next net has to stay outside of.
                let constraints = rules.constraints_for_net(net_id);
                let via_keepout_nm = constraints.min_via_drill.raw() / 2
                    + constraints.min_via_annular_ring.raw()
                    + constraints.min_clearance.raw()
                    + constraints.min_trace_width.raw() / 2;
                let via_radius_cells =
                    ((via_keepout_nm + grid.resolution() - 1) / grid.resolution()).max(0) as u32;

                // The copper a via ring actually is, in cells: drill plus annular
                // ring, without the clearance the keepout radius adds. Rounded
                // rather than ceilinged, because a ring 1.09 cells across that is
                // rounded up owns two cells in every direction.
                let via_copper_nm =
                    constraints.min_via_drill.raw() / 2 + constraints.min_via_annular_ring.raw();
                let via_copper_cells =
                    ((via_copper_nm + grid.resolution() - 1) / grid.resolution()).max(1) as u32;

                let mut net_path_cells: Vec<(u32, u32, u8)> = Vec::new();
                // The path on its own, without the via rings that go into the
                // congestion map with it. Two nets sharing one of these is copper
                // on copper; two nets sharing a ring cell is not, and mixing them
                // is what made the overuse figure unreadable.
                let mut net_trace_cells: Vec<(u32, u32, u8)> = Vec::new();
                let mut net_ring_cells: Vec<(u32, u32, u8)> = Vec::new();
                let mut net_hole_cells: Vec<(u32, u32, u8)> = Vec::new();
                let mut net_paths: Vec<Vec<GridNode>> = Vec::new();
                let mut net_connections: Vec<usize> = Vec::new();
                let mut net_ok = true;
                let mut net_tier_two: Vec<usize> = Vec::new();

                for (conn_index, conn) in connections.iter().enumerate() {
                    let from_pad = &net.pads[conn.from_idx];
                    let to_pad = &net.pads[conn.to_idx];

                    // `build_spanning_tree` grows its tree one pad at a time, so
                    // `to_idx` is the pad that is not connected yet and
                    // `from_idx` is one that already is. A connection allowed to
                    // use its own net's copper does not choose an end to start
                    // from: the search is seeded with every cell the net already
                    // owns, each at cost zero, and stops at the pad this
                    // connection adds - the step PathFinder itself takes
                    // (McMurchie and Ebeling, ACM/SIGDA FPGA 1995). The second
                    // copy of a trunk cannot be drawn, because the wave already
                    // stands on all of the first.
                    let own_copper = if config.stop_at_own_copper {
                        OwnCopper::of_paths(&net_paths)
                    } else {
                        None
                    };
                    let start = pad_to_grid_node(grid, from_pad);
                    let end = pad_to_grid_node(grid, to_pad);
                    let any_end = is_multi_layer(to_pad.layer_mask);

                    // Copper the designer drew is one conductor with the pad it
                    // touches. A connection may leave from any piece a pad of the
                    // tree sits on - the tree is the first pad and every pad
                    // reached since, because a connection that fails ends the
                    // net - and has arrived when it touches the piece its new pad
                    // sits on. Without this a pad wired half-way by hand was
                    // routed to in full, alongside its own wire.
                    let mut hand_seeds: Vec<GridNode> = std::iter::once(connections[0].from_idx)
                        .chain(connections[..conn_index].iter().map(|c| c.to_idx))
                        .flat_map(|pad| {
                            grid.hand_copper(net_id, pad_to_grid_node(grid, &net.pads[pad]))
                                .iter()
                                .copied()
                        })
                        .collect();
                    hand_seeds.sort_unstable();
                    hand_seeds.dedup();
                    let hand_goals = grid.hand_copper(net_id, end).to_vec();

                    // Route with congestion-augmented cost
                    let search = Search {
                        rules,
                        net_id,
                        pad_zones: net_pad_zones,
                        via_cost_multiplier: config.via_cost_multiplier,
                        layer_preference: config.params.layer_preference,
                        block_foreign_copper: config.pad_zone_blocks_foreign_copper,
                        strict_zone: false,
                        via_foreign_copper_penalty: config.via_foreign_copper_penalty,
                        via_touching_trace_penalty: config.via_touching_trace_penalty,
                        via_foreign_pad_penalty: config.via_foreign_pad_penalty,
                        foreign_pad_penalty: config.foreign_pad_penalty,
                        pad_layer_change_penalty: config.pad_layer_change_penalty,
                        yield_halo: false,
                        heuristic_weight: config.heuristic_weight,
                        field,
                        clearance_barrier: config.clearance_barrier,
                    };
                    // Tier 1 shuts every cell another net's copper or pad holds,
                    // inside a pad zone as much as outside it. A connection with
                    // no path there is searched again on tier 2, which is the
                    // admission the router had before and the one that lays a
                    // trace across a neighbour's pad when two pins share a cell.
                    let tiers: &[bool] = if pass == 1 {
                        &[true]
                    } else if config.pad_zone_strict_first {
                        &[true, false]
                    } else {
                        &[false]
                    };
                    let mut path = None;
                    let mut on_tier_two = false;
                    for &strict_zone in tiers {
                        let tier = Search {
                            strict_zone,
                            ..search
                        };
                        path = find_path_congestion_augmented(
                            grid,
                            &mut scratch,
                            start,
                            end,
                            any_end,
                            own_copper.as_ref(),
                            &hand_seeds,
                            &hand_goals,
                            &congestion_map,
                            &tier,
                        );

                        // A reservation that cannot be relaxed is a veto, and three
                        // measured experiments in this vector say a veto costs more
                        // than it buys. When the strict attempt finds nothing, the
                        // second one may route through the copper a neighbouring trace
                        // only brushes - never through its centre line. An abandoned
                        // connection is a board that does not work; a tight gap is a
                        // violation the checker will name.
                        // Tier 1 does not relax the reservation: a connection that
                        // brushes a neighbour's copper to avoid a pad zone has traded
                        // one contact for another.
                        if path.is_none() && config.reserve_trace_footprint && !strict_zone {
                            let relaxed = Search {
                                yield_halo: true,
                                ..tier
                            };
                            path = find_path_congestion_augmented(
                                grid,
                                &mut scratch,
                                start,
                                end,
                                any_end,
                                own_copper.as_ref(),
                                &hand_seeds,
                                &hand_goals,
                                &congestion_map,
                                &relaxed,
                            );
                        }
                        if path.is_some() {
                            on_tier_two = config.pad_zone_strict_first && !strict_zone;
                            break;
                        }
                    }

                    match path {
                        Some(p) => {
                            if on_tier_two {
                                net_tier_two.push(conn_index);
                            }
                            // Reserve the copper the trace actually covers, not
                            // the centre line the search walked. A minimum-width
                            // trace is 0.127mm on a 0.254mm cell, so the cell next
                            // to a marked one is free as far as the grid knows and
                            // the two nets' copper ends up touching - which is what
                            // 176 of stm32_breakout's 238 clearance violations are.
                            // The returned cells go into net_path_cells so rip-up
                            // clears them; a cell marked and not recorded is a
                            // permanent wall.
                            if config.reserve_trace_footprint {
                                for cell in grid.mark_route_footprint(&p, net_id, 1) {
                                    net_path_cells.push(cell);
                                    net_trace_cells.push(cell);
                                }
                            } else {
                                for node in &p {
                                    net_path_cells.push((node.0 as u32, node.1 as u32, node.2));
                                    net_trace_cells.push((node.0 as u32, node.1 as u32, node.2));
                                }
                            }
                            // Wherever the path changes layer there is a via, and a
                            // via is far wider than the single cell the path marks.
                            for pair in p.windows(2) {
                                let (a, b) = (pair[0], pair[1]);
                                if a.2 != b.2 && a.0 == b.0 && a.1 == b.1 {
                                    let spanned = grid.via_layers(a.2, b.2);
                                    for layer in grid.layers_in(spanned) {
                                        net_hole_cells.push((a.0 as u32, a.1 as u32, layer));
                                    }

                                    let ring = grid.via_footprint_cells(
                                        a.0 as u32,
                                        a.1 as u32,
                                        (a.2, b.2),
                                        via_radius_cells,
                                    );
                                    net_ring_cells.extend(ring.iter().copied());
                                    net_path_cells.extend(ring);

                                    // Under the same flag as the trace above, the
                                    // ring's own copper is reserved in the grid.
                                    // Not its keepout: marking the full keepout
                                    // disc was measured and rejected - at 0.254mm
                                    // per cell it blocks 0.508mm around a ring
                                    // that is 0.277mm across, and both boards got
                                    // worse. This marks what the copper covers,
                                    // and only cells no other net already owns.
                                    if config.reserve_trace_footprint {
                                        let via: Vec<GridNode> = grid
                                            .layers_in(spanned)
                                            .map(|layer| (a.0, a.1, layer))
                                            .collect();
                                        for cell in grid.mark_route_footprint(
                                            &via,
                                            net_id,
                                            via_copper_cells,
                                        ) {
                                            net_path_cells.push(cell);
                                        }
                                    }
                                }
                            }
                            net_paths.push(p);
                            net_connections.push(conn_index);
                        }
                        None => {
                            // A router that gives up has to say on what. Without
                            // this the result carries a count and nothing else, so
                            // "6 unrouted" is a number nobody can act on.
                            tracing::warn!(
                                net = %net.net_name,
                                from = %format!(
                                    "{}.{} at {:.3},{:.3}mm",
                                    net.net_name,
                                    from_pad.pin,
                                    from_pad.position.x.to_mm(),
                                    from_pad.position.y.to_mm()
                                ),
                                to = %format!(
                                    "{}.{} at {:.3},{:.3}mm",
                                    net.net_name,
                                    to_pad.pin,
                                    to_pad.position.x.to_mm(),
                                    to_pad.position.y.to_mm()
                                ),
                                "No path found: connection abandoned"
                            );
                            net_ok = false;
                            if pass == 1 {
                                continue;
                            }
                            break;
                        }
                    }
                }

                // A net occupies a cell once. net_path_cells collects every
                // connection of the net, so the cells where its own branches meet
                // appear twice, and marking them twice pushes occupancy over a
                // capacity of one - the router then spends every remaining
                // iteration negotiating against itself over junctions it created
                // and cannot remove.
                net_path_cells.sort_unstable();
                net_path_cells.dedup();
                net_trace_cells.sort_unstable();
                net_trace_cells.dedup();
                net_ring_cells.sort_unstable();
                net_ring_cells.dedup();
                net_hole_cells.sort_unstable();
                net_hole_cells.dedup();

                if (net_ok || (pass == 1 && !net_paths.is_empty())) && !connections.is_empty() {
                    if !net_tier_two.is_empty() {
                        tier_two.insert(net_id, net_tier_two);
                    }
                    // Update congestion map with this net's cells
                    congestion_map.mark_net(&net_path_cells);
                    congestion_map.mark_rings(&net_ring_cells);
                    ring_cells.insert(net_id, net_ring_cells);
                    congestion_map.mark_holes(&net_hole_cells);
                    hole_cells.insert(net_id, net_hole_cells);
                    trace_cells.insert(net_id, net_trace_cells);
                    net_cells.insert(net_id, net_path_cells);
                    routed_paths.insert(net_id, net_paths);
                    routed_connections.insert(net_id, net_connections);
                } else if !connections.is_empty() {
                    // Partially routed or failed — still track what we got
                    // Mark cells we did place
                    if !net_path_cells.is_empty() {
                        congestion_map.mark_net(&net_path_cells);
                        net_cells.insert(net_id, net_path_cells);
                    }
                    routed_paths.insert(net_id, net_paths);
                    routed_connections.insert(net_id, net_connections);
                }
            }

            // Update history costs
            let beta = beta_base + beta_increment * (iteration as f64 - 1.0);
            congestion_map.update_history(beta);

            let overuse = congestion_map.overuse_count();

            tracing::info!(
                iteration,
                overused_cells = overuse,
                nets_rerouted = nets_to_route_count,
                total_nets = ratsnest.len(),
                beta = format!("{:.1}", beta),
                "PathFinder iteration complete"
            );

            if pass == 0 && overuse == 0 {
                converged = true;
                tracing::info!(iteration, "PathFinder converged — zero overused cells");
                break;
            }
        }

        if pass == 1 || !config.resolve_contested {
            break 'passes;
        }
        let found = nets_sharing_copper(
            grid,
            ratsnest,
            order,
            &trace_cells,
            &routed_paths,
            rules.constraints_for_net(0).min_trace_width.raw() / 2,
        );
        if found.is_empty() {
            break 'passes;
        }
        for victim in &found {
            let net = &ratsnest[victim.net_idx];
            let net_id = net.net_id.id();
            tracing::info!(
                net = %net.net_name,
                cell = %format!(
                    "cell ({}, {}) layer {} = {:.3},{:.3}mm",
                    victim.cell.0,
                    victim.cell.1,
                    victim.cell.2,
                    grid.grid_to_nm_x(victim.cell.0) as f64 / 1_000_000.0,
                    grid.grid_to_nm_y(victim.cell.1) as f64 / 1_000_000.0
                ),
                why = %victim.why,
                "Net stripped: it shares copper with another net"
            );
            if let Some(rings) = ring_cells.remove(&net_id) {
                congestion_map.unmark_rings(&rings);
            }
            if let Some(holes) = hole_cells.remove(&net_id) {
                congestion_map.unmark_holes(&holes);
            }
            if let Some(cells) = net_cells.remove(&net_id) {
                congestion_map.unmark_net(&cells);
                grid.clear_cells(&cells, net_id);
            }
            routed_paths.remove(&net_id);
            tier_two.remove(&net_id);
            trace_cells.remove(&net_id);
        }
        stripped_nets = found.len();
        victims = found.iter().map(|v| v.net_idx).collect();
        pass = 1;
    }

    let finished = finish_open_nets(
        &mut RoutedBoard {
            grid: &mut *grid,
            scratch: &mut scratch,
            connections: &routed_connections,
        },
        ratsnest,
        order,
        &pad_zones_per_net,
        rules,
        config,
        field,
        &congestion_map,
    );

    for &net_idx in &victims {
        let net = &ratsnest[net_idx];
        let wanted = build_spanning_tree(&net.pads).len();
        let routed = routed_paths
            .get(&net.net_id.id())
            .map_or(0, |paths| paths.len());
        tracing::info!(
            net = %net.net_name,
            routed,
            wanted,
            result = if routed == wanted {
                "routed on tier 1"
            } else {
                "unrouted connections left"
            },
            "Stripped net routed again"
        );
    }

    if !converged {
        let overuse = congestion_map.overuse_count();

        // Which cells two nets' *traces* hold, as opposed to the via rings
        // that make up most of the overuse count. These are shorts: one cell
        // of copper claimed twice.
        let mut holders: HashMap<(u32, u32, u8), Vec<u32>> = HashMap::new();
        for (net_id, cells) in &trace_cells {
            for cell in cells {
                holders.entry(*cell).or_default().push(*net_id);
            }
        }
        let names: HashMap<u32, &str> = ratsnest
            .iter()
            .map(|net| (net.net_id.id(), net.net_name.as_str()))
            .collect();
        let mut contested: Vec<((u32, u32, u8), Vec<u32>)> = holders
            .into_iter()
            .filter(|(_, nets)| nets.len() > 1)
            .collect();
        contested.sort_by_key(|(cell, _)| *cell);

        tracing::warn!(
            iterations = final_iteration,
            remaining_overuse = overuse,
            contested_trace_cells = contested.len(),
            "PathFinder did not converge within iteration cap"
        );

        for (cell, nets) in contested.iter().take(40) {
            let mut held: Vec<&str> = nets
                .iter()
                .map(|id| names.get(id).copied().unwrap_or("?"))
                .collect();
            held.sort_unstable();
            tracing::warn!(
                at = %format!(
                    "cell ({}, {}) layer {} = {:.3},{:.3}mm",
                    cell.0,
                    cell.1,
                    cell.2,
                    grid.grid_to_nm_x(cell.0) as f64 / 1_000_000.0,
                    grid.grid_to_nm_y(cell.1) as f64 / 1_000_000.0
                ),
                nets = %held.join(" + "),
                "Two nets hold one cell of copper"
            );
        }
    }

    // What is left unrouted, counted two ways because the two numbers are not
    // the same and a caller that asks for one and gets the other is misled.
    // A net with eight pins is seven connections; leaving three of them out
    // makes one unrouted net and three unrouted connections. The shortfall is
    // available right here - the filter below already compares the two counts
    // to decide whether a net is finished - and throwing it away is what left
    // `RoutingStatus::Partial` naming connections while carrying nets.
    let mut unrouted: Vec<u32> = Vec::new();
    let mut unrouted_connections: usize = 0;
    for net in ratsnest.iter() {
        let net_id = net.net_id.id();
        let connections = build_spanning_tree(&net.pads);
        if connections.is_empty() {
            continue; // Single-pad or no connections needed
        }
        let routed = routed_paths.get(&net_id).map_or(0, |paths| paths.len());
        if routed < connections.len() {
            unrouted.push(net_id);
            unrouted_connections += connections.len() - routed;
        }
    }

    let mut tier_two_connections = 0usize;
    for net in ratsnest.iter() {
        let Some(indices) = tier_two.get(&net.net_id.id()) else {
            continue;
        };
        let connections = build_spanning_tree(&net.pads);
        for &index in indices {
            let conn = &connections[index];
            tier_two_connections += 1;
            tracing::info!(
                net = %net.net_name,
                from = %net.pads[conn.from_idx].pin,
                to = %net.pads[conn.to_idx].pin,
                "Connection routed on tier 2: no path kept clear of other nets' copper and pads"
            );
        }
    }

    // With the strip off the router is what it was: it says nothing of the
    // nets that share copper.
    let shorted_nets = if config.resolve_contested {
        nets_sharing_copper(
            grid,
            ratsnest,
            order,
            &trace_cells,
            &routed_paths,
            rules.constraints_for_net(0).min_trace_width.raw() / 2,
        )
        .len()
    } else {
        0
    };

    PathFinderLoopResult {
        routed_paths,
        finished,
        unrouted,
        unrouted_connections,
        iterations: final_iteration,
        converged,
        overuse_per_iteration,
        tier_two_connections,
        stripped_nets,
        shorted_nets,
    }
}

impl PathFinderLoopResult {
    /// Whether every connection is routed and no net shares copper with
    /// another. A connection that touches another net is not a connection.
    pub fn is_clean(&self) -> bool {
        self.unrouted.is_empty() && self.shorted_nets == 0
    }

    /// Copper that closes `connections` of the open ones. Closing the last
    /// does not complete a routing whose nets share copper elsewhere.
    fn finishing(
        &self,
        routes: Vec<RouteSegment>,
        vias: Vec<ViaPlacement>,
        connections: usize,
    ) -> Finishing {
        Finishing {
            routes,
            vias,
            connections,
            clean: self.shorted_nets == 0,
        }
    }
}

/// A net that holds copper another net holds, and where.
struct Victim {
    net_idx: usize,
    cell: (u32, u32, u8),
    why: String,
}

/// The nets that share copper with another net, in routing order.
///
/// Two nets holding one trace cell are both named, and all but the one
/// routed first are returned. A connection routed on tier 2 whose path runs
/// over another net's pad is named too. What is returned is what a pass that
/// routes again would have to move.
fn nets_sharing_copper(
    grid: &RoutingGrid,
    ratsnest: &[NetRoute],
    order: &[usize],
    trace_cells: &HashMap<u32, Vec<(u32, u32, u8)>>,
    routed_paths: &HashMap<u32, Vec<Vec<GridNode>>>,
    half_trace_nm: i64,
) -> Vec<Victim> {
    use std::collections::BTreeMap;
    let rank: HashMap<u32, usize> = order
        .iter()
        .enumerate()
        .map(|(rank, &idx)| (ratsnest[idx].net_id.id(), rank))
        .collect();
    let name_of = |id: u32| -> String {
        ratsnest
            .iter()
            .find(|net| net.net_id.id() == id)
            .map_or_else(|| "?".to_string(), |net| net.net_name.clone())
    };
    let mut holders: BTreeMap<(u32, u32, u8), Vec<u32>> = BTreeMap::new();
    for (net_id, cells) in trace_cells {
        for cell in cells {
            holders.entry(*cell).or_default().push(*net_id);
        }
    }
    let mut chosen: BTreeMap<u32, ((u32, u32, u8), String)> = BTreeMap::new();
    for (cell, nets) in holders.iter().filter(|(_, nets)| nets.len() > 1) {
        let keeper = *nets
            .iter()
            .min_by_key(|id| rank.get(id).copied().unwrap_or(usize::MAX))
            .expect("two holders");
        for &net_id in nets.iter().filter(|&&id| id != keeper) {
            chosen
                .entry(net_id)
                .or_insert_with(|| (*cell, format!("holds the cell with {}", name_of(keeper))));
        }
    }
    // A path that runs over another net's pad. The grid's pad owner covers
    // the pad and the reach round it, so it only picks the cells worth
    // measuring; the pad's own box decides.
    let at = |node: &GridNode| {
        (
            grid.grid_to_nm_x(node.0 as u32),
            grid.grid_to_nm_y(node.1 as u32),
        )
    };
    for (net_id, paths) in routed_paths {
        if chosen.contains_key(net_id) {
            continue;
        }
        'paths: for path in paths {
            for (k, node) in path.iter().enumerate() {
                let Some(owner) = grid.pad_owner(node.0 as u32, node.1 as u32, node.2 as usize)
                else {
                    continue;
                };
                if owner == *net_id {
                    continue;
                }
                let Some(other) = ratsnest.iter().find(|n| n.net_id.id() == owner) else {
                    continue;
                };
                let next = path.get(k + 1).filter(|n| n.2 == node.2).unwrap_or(node);
                let (from, to) = (at(node), at(next));
                for pad in &other.pads {
                    if pad.layer_mask >> node.2 & 1 == 0 {
                        continue;
                    }
                    let half = (
                        pad.pad_size.0.raw() / 2 + half_trace_nm,
                        pad.pad_size.1.raw() / 2 + half_trace_nm,
                    );
                    let lo = (pad.position.x.raw() - half.0, pad.position.y.raw() - half.1);
                    let hi = (pad.position.x.raw() + half.0, pad.position.y.raw() + half.1);
                    if segment_meets_box(from, to, lo, hi) {
                        chosen.insert(
                            *net_id,
                            (
                                (node.0 as u32, node.1 as u32, node.2),
                                format!("crosses a pad of {}", other.net_name),
                            ),
                        );
                        break 'paths;
                    }
                }
            }
        }
    }
    let mut victims: Vec<Victim> = chosen
        .into_iter()
        .filter_map(|(net_id, (cell, why))| {
            let net_idx = ratsnest.iter().position(|net| net.net_id.id() == net_id)?;
            Some(Victim { net_idx, cell, why })
        })
        .collect();
    victims.sort_by_key(|v| rank.get(&ratsnest[v.net_idx].net_id.id()).copied());
    victims
}

/// What the negotiation leaves behind, for [`finish_open_nets`] to go round.
struct RoutedBoard<'a> {
    grid: &'a mut RoutingGrid,
    scratch: &'a mut GridSearchScratch,
    /// Which connection of the net's spanning tree each path is.
    connections: &'a HashMap<u32, Vec<usize>>,
}

/// Route what the negotiation left open, round everything it laid.
///
/// A net ends at its first connection without a path, so one pin walled in by
/// its neighbours leaves every pin after it open: nine on the one net of
/// `issue22010`. Letting the net go on inside the negotiation was measured on
/// 2026-12-19 and costs other nets their room - `stm32_breakout` with every
/// variant went from 11 shorts and no open pin to 22 and 6. Here nothing laid
/// moves. The paths come back apart from the rest, each with its net, because
/// a cell is not a distance: whether one goes on the board is decided on the
/// finished copper, in its real width.
#[allow(clippy::too_many_arguments)]
fn finish_open_nets(
    board: &mut RoutedBoard,
    ratsnest: &[NetRoute],
    order: &[usize],
    pad_zones_per_net: &[Vec<PadZone>],
    rules: &dyn RoutingRuleSet,
    config: &AutorouteConfig,
    field: Option<&ClearanceField>,
    congestion_map: &CongestionMap,
) -> Vec<(u32, Vec<GridNode>)> {
    let mut finished = Vec::new();
    for &net_idx in order {
        let net = &ratsnest[net_idx];
        let net_id = net.net_id.id();
        let tree = build_spanning_tree(&net.pads);
        let joined = board.connections.get(&net_id);
        let open: Vec<usize> = (0..tree.len())
            .filter(|index| !joined.is_some_and(|joined| joined.contains(index)))
            .collect();
        if open.is_empty() {
            continue;
        }
        for &index in &open {
            let grid = &mut *board.grid;
            let to_pad = &net.pads[tree[index].to_idx];
            let end = pad_to_grid_node(grid, to_pad);
            // The tree grows one pad at a time, so a path from any pad before
            // this one joins it to the rest, whichever pad it was to come from.
            let before: Vec<GridNode> = std::iter::once(tree[0].from_idx)
                .chain(tree[..index].iter().map(|conn| conn.to_idx))
                .map(|pad| pad_to_grid_node(grid, &net.pads[pad]))
                .collect();
            let mut seeds: Vec<GridNode> = before
                .iter()
                .flat_map(|&pad| grid.hand_copper(net_id, pad).iter().copied())
                .chain(before.iter().copied())
                .collect();
            seeds.sort_unstable();
            seeds.dedup();
            let goals = grid.hand_copper(net_id, end).to_vec();
            let found = find_path_congestion_augmented(
                grid,
                board.scratch,
                pad_to_grid_node(grid, &net.pads[tree[index].from_idx]),
                end,
                is_multi_layer(to_pad.layer_mask),
                None,
                &seeds,
                &goals,
                congestion_map,
                &Search {
                    rules,
                    net_id,
                    pad_zones: &pad_zones_per_net[net_idx],
                    via_cost_multiplier: config.via_cost_multiplier,
                    layer_preference: config.params.layer_preference,
                    block_foreign_copper: true,
                    strict_zone: true,
                    via_foreign_copper_penalty: config.via_foreign_copper_penalty,
                    via_touching_trace_penalty: config.via_touching_trace_penalty,
                    via_foreign_pad_penalty: config.via_foreign_pad_penalty,
                    foreign_pad_penalty: config.foreign_pad_penalty,
                    pad_layer_change_penalty: config.pad_layer_change_penalty,
                    yield_halo: false,
                    heuristic_weight: config.heuristic_weight,
                    field,
                    clearance_barrier: config.clearance_barrier,
                },
            );
            let Some(path) = found else {
                continue;
            };
            grid.mark_route_footprint(&path, net_id, 1);
            finished.push((net_id, path));
        }
    }
    finished
}

/// Find a path using A* with congestion-augmented neighbor cost.
///
/// The base cost comes from `RoutingCost::neighbor_cost()`. Congestion cost
/// from the `CongestionMap` is added on top. The heuristic remains
/// unadulterated (admissible) to preserve A* optimality.
#[allow(clippy::too_many_arguments)]
/// How many cells inside a via's keepout belong to another net.
///
/// Both layers the via joins are counted, because its copper is on both. The
/// last count is the cells of another net's copper from the file the via's
/// own copper would meet: that is a short the search refuses outright.
fn foreign_cells_in_via_keepout(
    grid: &RoutingGrid,
    x: u32,
    y: u32,
    layers: (u8, u8),
    net_id: u32,
    radius: u32,
    touch_nm: i64,
) -> (u32, u32, u32, u32) {
    let r = radius as i64;
    let res = grid.resolution();
    let mut routed = 0;
    let mut pads = 0;
    let mut touching = 0;
    let mut fixed_touching = 0;
    for layer in grid.layers_in(grid.via_layers(layers.0, layers.1)) {
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy > r * r {
                    continue;
                }
                let cx = x as i64 + dx;
                let cy = y as i64 + dy;
                if cx < 0 || cy < 0 {
                    continue;
                }
                if matches!(
                    grid.net_at(cx as u32, cy as u32, layer as usize),
                    Some(owner) if owner != net_id
                ) {
                    routed += 1;
                    // Counted apart: a trace cell this near is not crowding the
                    // via, it is a short the moment the via is drilled.
                    if grid.cell(cx as u32, cy as u32, layer as usize) & crate::grid::CELL_TRACE
                        != 0
                        && (dx * dx + dy * dy) * res * res < touch_nm * touch_nm
                    {
                        touching += 1;
                    }
                } else if matches!(
                    grid.pad_owner(cx as u32, cy as u32, layer as usize),
                    Some(owner) if owner != net_id
                ) {
                    // Counted apart, and priced apart. A pad is copper the
                    // search could not see at all until this existed - a via
                    // paid for landing its ring on another net's trace and
                    // nothing for landing it on another net's pad - and the
                    // two cannot share a price: charging pads the 0.25 a trace
                    // cell costs took stm32_breakout 239 -> 259 and multi_ic
                    // 336 -> 392, because a keepout disc covers many more pad
                    // cells than trace cells on a dense board.
                    pads += 1;
                }
                // Asked of every cell, not after the two above: hand copper
                // in a pad's reach or beside a route is still hand copper.
                if matches!(
                    grid.fixed_owner(cx as u32, cy as u32, layer as usize),
                    Some(owner) if owner != net_id
                ) && (dx * dx + dy * dy) * res * res < touch_nm * touch_nm
                {
                    fixed_touching += 1;
                }
            }
        }
    }
    (routed, pads, touching, fixed_touching)
}

/// Everything the search charges for beyond distance, and the net it is
/// charging on behalf of.
///
/// Gathered into one argument because the list had grown to fourteen: each
/// experiment in this vector that survived measurement left a knob behind, and
/// a fourteen-argument call is a place for two of them to be swapped by
/// accident.
struct Search<'a> {
    rules: &'a dyn RoutingRuleSet,
    net_id: u32,
    pad_zones: &'a [PadZone],
    via_cost_multiplier: f64,
    layer_preference: f64,
    block_foreign_copper: bool,
    /// Tier 1 of the pad zone: a cell another net's copper or pad holds stays
    /// shut whatever the zone says. Off, the zone admits it - tier 2.
    strict_zone: bool,
    via_foreign_copper_penalty: f64,
    /// What one cell of another net's trace touching a via's copper costs.
    via_touching_trace_penalty: f64,
    /// What one cell of another net's **pad** inside a via's keepout costs.
    via_foreign_pad_penalty: f64,
    foreign_pad_penalty: f64,
    /// What a layer change on a pad's copper costs.
    pad_layer_change_penalty: f64,
    /// Whether a net with nowhere else to go may cross reserved copper.
    yield_halo: bool,
    /// What the search's estimate of the remaining distance is multiplied by.
    heuristic_weight: f64,
    /// How far each cell is from the nearest copper, when anything reads it.
    field: Option<&'a ClearanceField>,
    /// What copper closer than the fab allows costs. Zero switches it off.
    clearance_barrier: f64,
}

/// The copper one net already holds, as the cells a search starts from.
///
/// Sorted, because every one of them enters the frontier at the same cost and
/// the order they go in is the order ties come out: a set walked in hash
/// order would route a different board on every run.
struct OwnCopper {
    cells: Vec<GridNode>,
}

impl OwnCopper {
    /// The copper of the paths already found for this net, or `None` while it
    /// has none - which is every net's first connection, and the case whose
    /// behaviour must not move.
    fn of_paths(paths: &[Vec<GridNode>]) -> Option<Self> {
        let mut cells: Vec<GridNode> = paths.iter().flatten().copied().collect();
        if cells.is_empty() {
            return None;
        }
        cells.sort_unstable();
        cells.dedup();
        Some(OwnCopper { cells })
    }

    fn cells(&self) -> &[GridNode] {
        &self.cells
    }
}

#[allow(clippy::too_many_arguments)]
fn find_path_congestion_augmented(
    grid: &mut RoutingGrid,
    scratch: &mut GridSearchScratch,
    start: GridNode,
    end: GridNode,
    any_end_layer: bool,
    own_copper: Option<&OwnCopper>,
    hand_seeds: &[GridNode],
    hand_goals: &[GridNode],
    congestion_map: &CongestionMap,
    search: &Search<'_>,
) -> Option<Vec<GridNode>> {
    let Search {
        rules,
        net_id,
        pad_zones,
        via_cost_multiplier,
        layer_preference,
        block_foreign_copper,
        strict_zone,
        via_foreign_copper_penalty,
        via_touching_trace_penalty,
        via_foreign_pad_penalty,
        foreign_pad_penalty,
        pad_layer_change_penalty,
        yield_halo,
        heuristic_weight,
        field,
        clearance_barrier,
    } = *search;
    // The same figure the grid bloats every obstacle by, and the one
    // `cypcb-drc` measures a pair against: the fab's clearance plus the half
    // trace whose centre line the search walks.
    let required_clearance_nm = {
        let c = rules.constraints_for_net(net_id);
        c.min_clearance.raw() + c.min_trace_width.raw() / 2
    };

    let grid_w = grid.width();
    let grid_h = grid.height();
    let layer_count = grid.layer_count();

    // The radius a via's ring wants clear of foreign copper: the hole, the
    // annular ring, the fab's clearance and half the trace that meets it.
    // Used as a price, never as a veto - see `via_foreign_copper_penalty`. The
    // one veto is another net's copper from the file within `via_touch_nm`.
    let via_keepout_cells = if via_foreign_copper_penalty > 0.0 {
        let constraints = rules.constraints_for_net(net_id);
        let keepout_nm = constraints.min_via_drill.raw() / 2
            + constraints.min_via_annular_ring.raw()
            + constraints.min_clearance.raw()
            + constraints.min_trace_width.raw() / 2;
        ((keepout_nm + grid.resolution() - 1) / grid.resolution()).max(0) as u32
    } else {
        0
    };
    // How near a trace's centre line may come before its copper meets the
    // via's: the via is placed with a diameter of twice the drill, so its
    // radius is the drill, and the trace adds half its width.
    let via_touch_nm = {
        let constraints = rules.constraints_for_net(net_id);
        constraints.min_via_drill.raw() + constraints.min_trace_width.raw() / 2
    };
    let via_touch_cells = ((via_touch_nm + grid.resolution() - 1) / grid.resolution()) as u32;

    // Validate bounds
    if start.0 as u32 >= grid_w
        || start.1 as u32 >= grid_h
        || start.2 >= layer_count
        || end.0 as u32 >= grid_w
        || end.1 as u32 >= grid_h
        || end.2 >= layer_count
    {
        return None;
    }

    let cost_fn = RoutingCost::weighted(
        rules,
        net_id,
        via_cost_multiplier,
        layer_preference,
        grid.layer_count(),
        heuristic_weight,
    );

    // One goal, the pad this connection adds, wherever the wave started - or
    // any cell of the hand copper that pad sits on, which is the same
    // conductor. `hand_goals` is sorted.
    let success = |node: GridNode| -> bool {
        (node.0 == end.0 && node.1 == end.1 && (any_end_layer || node.2 == end.2))
            || hand_goals.binary_search(&node).is_ok()
    };

    // 8-directional movement offsets
    const DIRECTIONS: [(i32, i32); 8] = [
        (0, -1),
        (1, -1),
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
        (-1, -1),
    ];

    // The neighbours are written into a buffer the search owns and reuses, so
    // expanding a node allocates nothing. This closure returned a `Vec` once,
    // which was a malloc and a free per node expansion and put the allocator
    // at 69.6% of the router's instructions.
    let successors = |node: GridNode, neighbors: &mut Vec<(GridNode, u64)>| {
        let (nx, ny, nl) = node;

        // 8-directional movement on same layer
        for &(dx, dy) in &DIRECTIONS {
            let new_x = nx as i32 + dx;
            let new_y = ny as i32 + dy;
            if new_x < 0 || new_y < 0 {
                continue;
            }
            let ux = new_x as u32;
            let uy = new_y as u32;
            if ux >= grid_w || uy >= grid_h {
                continue;
            }

            // A diagonal step passes between the two cells beside it. If
            // another net owns one of those, the two diagonals cross without
            // ever sharing a cell - copper on copper at 0.00mm, and the largest
            // remaining group of clearance violations. Refuse to cut that
            // corner.
            if dx != 0 && dy != 0 {
                let side_a = grid.net_at(ux, ny as u32, nl as usize);
                let side_b = grid.net_at(nx as u32, uy, nl as usize);
                let blocked = |owner: Option<u32>, x: u32, y: u32| {
                    if yield_halo && grid.is_halo_only(x, y, nl as usize) {
                        return false;
                    }
                    matches!(owner, Some(other) if other != net_id)
                };
                if blocked(side_a, ux, ny as u32) || blocked(side_b, nx as u32, uy) {
                    continue;
                }
            }

            let target = (ux as u16, uy as u16, nl);
            let free = if yield_halo {
                grid.is_free_ignoring_halo(ux, uy, nl as usize)
            } else {
                grid.is_free(ux, uy, nl as usize)
            };
            if free
                || success(target)
                || pad_zone_open(
                    grid,
                    ux,
                    uy,
                    nl as usize,
                    net_id,
                    pad_zones,
                    block_foreign_copper,
                    strict_zone,
                )
                || grid.net_at(ux, uy, nl as usize) == Some(net_id)
                || grid.is_own_fixed_copper(ux, uy, nl as usize, net_id)
            {
                let base = cost_fn.neighbor_cost(node, target);
                let congestion = congestion_map.congestion_cost(ux, uy, nl);

                // Step 4 of `docs/router-plan.md`: what the checker will
                // charge, charged here, as a barrier rather than a veto.
                //
                // The field knows distances and not nets, so it cannot be
                // asked about a route's own pad - which is the one approach
                // every route has to make. `in_pad_zone` is the gate: outside
                // the routing net's own zones this applies to everything,
                // inside them only to a cell a *different* net's pad owns.
                // That keeps a route free to reach its own pin and still
                // paying for a stranger's pad it is sitting on, which is where
                // the cross-tab puts half of every introduced violation.
                let barrier = match field {
                    Some(field) if clearance_barrier > 0.0 => {
                        let charged = if in_pad_zone(ux as u16, uy as u16, pad_zones) {
                            matches!(grid.pad_owner(ux, uy, nl as usize), Some(o) if o != net_id)
                        } else {
                            true
                        };
                        if charged {
                            clearance_penalty(
                                field.distance_nm(ux, uy, nl as usize),
                                required_clearance_nm,
                                clearance_barrier,
                            )
                        } else {
                            0.0
                        }
                    }
                    _ => 0.0,
                };

                // Another net's pad copper, priced rather than forbidden. A
                // net's pad zone opens every cell near any of its own pins so
                // a route can reach them, and the pin next door came free with
                // it: 109 of stm32_breakout's 118 part-to-trace faults are
                // routes taking that opening. Refusing it was measured -
                // stm32_breakout lost six connections and multi_ic gained 115
                // violations - which is the seventh veto in this vector to
                // cost more than it buys.
                let foreign_pad = match grid.pad_owner(ux, uy, nl as usize) {
                    Some(owner) if owner != net_id => foreign_pad_penalty,
                    _ => 0.0,
                };
                neighbors.push((
                    target,
                    float_to_int_cost(base + congestion + foreign_pad + barrier),
                ));
            }
        }

        // Via transitions
        for target_layer in 0..layer_count {
            if target_layer == nl {
                continue;
            }
            let target = (nx, ny, target_layer);

            // A rule area that forbids vias keeps one out whatever else the
            // cell holds, on any layer the hole passes.
            if grid.via_forbidden(nx as u32, ny as u32, grid.via_layers(nl, target_layer)) {
                continue;
            }

            // A via may not be placed on a pad's copper or inside its
            // clearance. `paths_to_output` used to delete such vias after the
            // fact, which left the two halves of a route on two layers with
            // nothing joining them - the board came back open and every check
            // agreed it was fine. Refusing the transition here is the same
            // rule applied where it can still be routed around.
            let on_pad = grid.cell(nx as u32, ny as u32, nl as usize) & CELL_PAD != 0
                || grid.cell(nx as u32, ny as u32, target_layer as usize) & CELL_PAD != 0;

            let free = if yield_halo {
                grid.is_free_ignoring_halo(nx as u32, ny as u32, target_layer as usize)
            } else {
                grid.is_free(nx as u32, ny as u32, target_layer as usize)
            };
            if free
                || success(target)
                || pad_zone_open(
                    grid,
                    nx as u32,
                    ny as u32,
                    target_layer as usize,
                    net_id,
                    pad_zones,
                    block_foreign_copper,
                    strict_zone,
                )
                || grid.net_at(nx as u32, ny as u32, target_layer as usize) == Some(net_id)
                || grid.is_own_fixed_copper(nx as u32, ny as u32, target_layer as usize, net_id)
            {
                // The hole is drilled through every layer between the two, and
                // on those it is copper as much as on the ends: another net's
                // trace there is a short, not a gap to price.
                let spanned = grid.via_layers(nl, target_layer);
                let barrel_clear = grid.layers_in(spanned).all(|layer| {
                    layer == nl
                        || layer == target_layer
                        || grid.is_free(nx as u32, ny as u32, layer as usize)
                        || grid.net_at(nx as u32, ny as u32, layer as usize) == Some(net_id)
                        || grid.is_own_fixed_copper(nx as u32, ny as u32, layer as usize, net_id)
                });
                if !barrel_clear {
                    continue;
                }
                let base = cost_fn.neighbor_cost(node, target);
                let congestion = congestion_map.congestion_cost(nx as u32, ny as u32, target_layer);

                // A second hole where one already is. Charged here and nowhere
                // else, because this is the only place the search decides to
                // *place* a via - the ring price charges for crossing the
                // copper around one, which was measured against these
                // violations and moved none of them.
                let stacking = congestion_map.stacking_cost(nx as u32, ny as u32, nl)
                    + congestion_map.stacking_cost(nx as u32, ny as u32, target_layer);

                // A hole too close to another, anywhere the two spans share.
                // Zero unless a variant prices it.
                let near_holes = grid
                    .layers_in(spanned)
                    .map(|layer| congestion_map.near_hole_cost(nx as u32, ny as u32, layer))
                    .fold(0.0, f64::max);

                // A layer change on a pad's copper or inside its clearance is
                // priced, not forbidden. Forbidding it was measured - it moved
                // multi_ic from 140 violations to 375 by pushing the routing
                // somewhere worse - and this vector has five other measurements
                // saying a veto during expansion costs more than it buys.
                let pad_crossing = if on_pad {
                    pad_layer_change_penalty
                } else {
                    0.0
                };
                let (routed, pads, touching, fixed_touching) = foreign_cells_in_via_keepout(
                    grid,
                    nx as u32,
                    ny as u32,
                    (nl, target_layer),
                    net_id,
                    via_keepout_cells.max(via_touch_cells),
                    via_touch_nm,
                );
                if fixed_touching > 0 {
                    continue;
                }
                let crowding = if via_keepout_cells > 0 {
                    routed as f64 * via_foreign_copper_penalty
                        + pads as f64 * via_foreign_pad_penalty
                        + touching as f64 * via_touching_trace_penalty
                } else {
                    0.0
                };
                neighbors.push((
                    target,
                    float_to_int_cost(
                        base + congestion + crowding + pad_crossing + stacking + near_holes,
                    ),
                ));
            }
        }
    };

    // Heuristic remains unadulterated for admissibility. The goal is the pad
    // however many cells the search starts from, so the estimate is the
    // ordinary one to `end` - or, when the pad sits on hand copper, to the
    // nearer of `end` and the box around that copper, which is never further
    // than any cell of it.
    let goal_box = hand_goals
        .iter()
        .fold(None::<(u16, u16, u16, u16)>, |bounds, node| {
            Some(match bounds {
                None => (node.0, node.1, node.0, node.1),
                Some((x0, y0, x1, y1)) => (
                    x0.min(node.0),
                    y0.min(node.1),
                    x1.max(node.0),
                    y1.max(node.1),
                ),
            })
        });
    let heuristic = |node: GridNode| -> u64 {
        let to_pad = cost_fn.heuristic(node, end);
        let estimate = match goal_box {
            Some((x0, y0, x1, y1)) => {
                let nearest = (node.0.clamp(x0, x1), node.1.clamp(y0, y1), node.2);
                to_pad.min(cost_fn.heuristic(node, nearest))
            }
            None => to_pad,
        };
        float_to_int_cost(estimate)
    };

    // The net's own copper, every cell of it at cost zero, with the pad the
    // tree already reached in front: that pad is on the tree whether or not a
    // path has walked through its cell. Hand copper the tree's pads sit on
    // comes last.
    let seeds: Vec<GridNode> = match own_copper {
        Some(own) => std::iter::once(start)
            .chain(own.cells().iter().copied())
            .chain(hand_seeds.iter().copied())
            .collect(),
        None => std::iter::once(start)
            .chain(hand_seeds.iter().copied())
            .collect(),
    };
    let path = astar_grid_from(scratch, &seeds, successors, heuristic, success)?.to_vec();

    // Mark path cells on grid
    for node in &path {
        grid.mark_route(node.0 as u32, node.1 as u32, node.2 as usize, net_id);
    }
    Some(path)
}

/// Determine which nets need re-routing based on overused cells.
///
/// A net needs re-routing if any of its cells overlap with the set of
/// overused cells. The base algorithm re-routes every net every iteration;
/// routing "only the signals involved in congested nodes" is the enhancement
/// in section 3.5 of McMurchie and Ebeling, *PathFinder*, ACM/SIGDA FPGA 1995.
fn nets_needing_reroute(
    order: &[usize],
    ratsnest: &[NetRoute],
    net_cells: &HashMap<u32, Vec<(u32, u32, u8)>>,
    overused: &[(u32, u32, u8)],
) -> Vec<usize> {
    use std::collections::HashSet;
    let overused_set: HashSet<(u32, u32, u8)> = overused.iter().copied().collect();

    order
        .iter()
        .copied()
        .filter(|&net_idx| {
            let net_id = ratsnest[net_idx].net_id.id();
            match net_cells.get(&net_id) {
                Some(cells) => cells.iter().any(|c| overused_set.contains(c)),
                None => true, // Unrouted nets should be attempted
            }
        })
        .collect()
}

/// What a node closer to copper than the fab allows costs.
///
/// Zero in the legal region and rising as the square of how far under it the
/// node sits, normalised by the requirement so `k` means the same thing on a
/// board with a different clearance. Unbounded at contact, which is what makes
/// a short the most expensive thing the search can buy.
///
/// `i64::MAX` is the field's answer for a layer carrying no copper at all -
/// nothing is near, at any distance - and it costs nothing.
#[inline]
fn clearance_penalty(distance: Option<i64>, required_nm: i64, k: f64) -> f64 {
    let Some(distance) = distance else {
        return 0.0;
    };
    if distance == i64::MAX || distance >= required_nm || required_nm <= 0 {
        return 0.0;
    }
    let short = (required_nm - distance) as f64 / required_nm as f64;
    k * short * short
}

/// Check if a position is within any pad zone.
#[inline]
/// May this net use this cell on its way into one of its own pads?
///
/// With `block_foreign_copper` off this is the historical behaviour: any cell
/// inside the zone, whatever is already in it. With it on, a cell another
/// net's route holds is refused - the zone is there to get through a keepout,
/// not through someone else's trace.
///
/// `strict` is tier 1 of the admission: a cell another net's route or another
/// net's pad holds is refused, and `block_foreign_copper` is not asked. A
/// connection with no path on tier 1 is searched again with `strict` off.
#[allow(clippy::too_many_arguments)]
fn pad_zone_open(
    grid: &RoutingGrid,
    x: u32,
    y: u32,
    layer: usize,
    net_id: u32,
    zones: &[PadZone],
    block_foreign_copper: bool,
    strict: bool,
) -> bool {
    if !in_pad_zone(x as u16, y as u16, zones) {
        return false;
    }

    // Copper the board already carries is never given way: another net's
    // hand trace or via in a pad's reach is a short whatever tier asks.
    if matches!(grid.fixed_owner(x, y, layer), Some(owner) if owner != net_id) {
        return false;
    }

    if strict {
        return !matches!(grid.net_at(x, y, layer), Some(owner) if owner != net_id)
            && !matches!(grid.pad_owner(x, y, layer), Some(owner) if owner != net_id);
    }

    if !block_foreign_copper {
        return true;
    }
    !matches!(grid.net_at(x, y, layer), Some(owner) if owner != net_id)
}

fn in_pad_zone(x: u16, y: u16, zones: &[PadZone]) -> bool {
    for zone in zones {
        let dx = (x as i32 - zone.cx as i32).unsigned_abs();
        let dy = (y as i32 - zone.cy as i32).unsigned_abs();
        let r = zone.radius as u32;
        if dx <= r && dy <= r && dx * dx + dy * dy <= r * r {
            return true;
        }
    }
    false
}

/// Convert an f64 cost to u64 with milli-unit precision.
#[inline]
fn float_to_int_cost(f: f64) -> u64 {
    (f * 1000.0).round() as u64
}

/// Whether the segment from `a` to `b` meets the box `lo`..`hi`.
fn segment_meets_box(a: (i64, i64), b: (i64, i64), lo: (i64, i64), hi: (i64, i64)) -> bool {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    let d = ((b.0 - a.0) as f64, (b.1 - a.1) as f64);
    for (p, q, l, h) in [(a.0, d.0, lo.0, hi.0), (a.1, d.1, lo.1, hi.1)] {
        let (p, l, h) = (p as f64, l as f64, h as f64);
        if q == 0.0 {
            if p < l || p > h {
                return false;
            }
        } else {
            let (mut u0, mut u1) = ((l - p) / q, (h - p) / q);
            if u0 > u1 {
                std::mem::swap(&mut u0, &mut u1);
            }
            t0 = t0.max(u0);
            t1 = t1.min(u1);
            if t0 > t1 {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hole_on_the_board_prices_every_cell_too_close_to_its_path() {
        // The default rules: a 0.3 mm via drill and 0.5 mm between holes. A
        // slot 0.7 mm wide then keeps a via's centre 1.0 mm off its path.
        let mut grid = make_test_grid(60, 20, 100_000, 2);
        grid.set_fixed_holes(vec![(
            [1_050_000, 1_050_000],
            [2_050_000, 1_050_000],
            350_000,
        )]);
        let mut map = CongestionMap::new(60, 20, 2);
        mark_near_holes(&mut map, &grid, &TestRules::new(), 5.0);
        for layer in 0..2 {
            assert_eq!(map.near_hole_cost(15, 10, layer), 5.0, "on the path");
            assert_eq!(map.near_hole_cost(15, 19, layer), 5.0, "0.9 mm beside it");
            assert_eq!(
                map.near_hole_cost(29, 10, layer),
                5.0,
                "0.9 mm past its end"
            );
            assert_eq!(
                map.near_hole_cost(0, 10, layer),
                0.0,
                "1.0 mm before its start"
            );
        }
    }

    #[test]
    fn a_route_via_keeps_another_two_drills_and_the_rule_away() {
        // 0.15 + 0.15 + 0.5 mm between the centres of two route vias.
        let grid = make_test_grid(60, 20, 100_000, 2);
        let mut map = CongestionMap::new(60, 20, 2);
        mark_near_holes(&mut map, &grid, &TestRules::new(), 5.0);
        map.mark_holes(&[(50, 10, 0)]);
        assert_eq!(map.near_hole_cost(57, 10, 0), 5.0, "0.7 mm away");
        assert_eq!(map.near_hole_cost(58, 10, 0), 0.0, "0.8 mm away");
    }

    #[test]
    fn a_slot_keeps_a_via_off_its_whole_length() {
        let (start, end) = ([0, 0], [10, 0]);
        assert_eq!(
            distance_to_path([5, 3], start, end),
            3.0,
            "beside the middle"
        );
        assert_eq!(distance_to_path([13, 4], start, end), 5.0, "past the end");
        assert_eq!(
            distance_to_path([-3, -4], start, end),
            5.0,
            "before the start"
        );
        assert_eq!(
            distance_to_path([3, 4], [0, 0], [0, 0]),
            5.0,
            "a round hole"
        );
    }
    use crate::grid::make_test_grid;
    use cypcb_core::Nm;
    use cypcb_rules::{DesignConstraints, RoutingRuleSet};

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
    fn pathfinder_strategy_name() {
        let strategy = PathFinderStrategy;
        assert_eq!(strategy.name(), "pathfinder");
    }

    #[test]
    fn congestion_augmented_path_on_empty_grid() {
        let mut grid = make_test_grid(20, 20, 100_000, 1);
        let rules = TestRules::new();
        let congestion = CongestionMap::new(20, 20, 1);

        let search = Search {
            rules: &rules,
            net_id: 1,
            pad_zones: &[],
            via_cost_multiplier: 1.0,
            layer_preference: 0.0,
            block_foreign_copper: false,
            strict_zone: false,
            via_foreign_copper_penalty: 0.0,
            via_foreign_pad_penalty: 0.0,
            via_touching_trace_penalty: 0.0,
            foreign_pad_penalty: 0.0,
            pad_layer_change_penalty: PAD_LAYER_CHANGE_PENALTY,
            yield_halo: false,
            heuristic_weight: 1.0,
            // No field and no barrier: this checks the search's own geometry,
            // and a term that defaults to off should not appear in it.
            field: None,
            clearance_barrier: 0.0,
        };
        let mut scratch =
            GridSearchScratch::for_grid(grid.width(), grid.height(), grid.layer_count() as usize);
        let path = find_path_congestion_augmented(
            &mut grid,
            &mut scratch,
            (0, 0, 0),
            (19, 19, 0),
            false,
            None,
            &[],
            &[],
            &congestion,
            &search,
        );

        assert!(path.is_some(), "Should find path on empty grid");
        let path = path.unwrap();
        assert_eq!(path.first().unwrap(), &(0, 0, 0));
        assert_eq!(path.last().unwrap(), &(19, 19, 0));
    }

    #[test]
    fn pathfinder_converges_crossing_nets() {
        // 30x20 grid, 2 layers, 4 nets that cross each other
        // Net 1: left→right through middle
        // Net 2: top→bottom through middle
        // Net 3: top-left→bottom-right diagonal
        // Net 4: top-right→bottom-left diagonal
        let mut grid = make_test_grid(30, 20, 100_000, 2);
        let rules = TestRules::new();
        let config = AutorouteConfig {
            via_cost_multiplier: 1.0,
            ..Default::default()
        };

        use crate::orchestrator::{NetRoute, PadTarget};
        use cypcb_world::NetId;

        let ratsnest = vec![
            NetRoute {
                net_id: NetId::new(1),
                net_name: "H_CROSS".into(),
                pads: vec![
                    PadTarget {
                        position: cypcb_core::Point::new(Nm::new(0), Nm::new(1_000_000)),
                        layer_mask: 0b11,
                        pad_size: (Nm::new(100_000), Nm::new(100_000)),
                        pin: "1".into(),
                    },
                    PadTarget {
                        position: cypcb_core::Point::new(Nm::new(2_900_000), Nm::new(1_000_000)),
                        layer_mask: 0b11,
                        pad_size: (Nm::new(100_000), Nm::new(100_000)),
                        pin: "2".into(),
                    },
                ],
            },
            NetRoute {
                net_id: NetId::new(2),
                net_name: "V_CROSS".into(),
                pads: vec![
                    PadTarget {
                        position: cypcb_core::Point::new(Nm::new(1_500_000), Nm::new(0)),
                        layer_mask: 0b11,
                        pad_size: (Nm::new(100_000), Nm::new(100_000)),
                        pin: "1".into(),
                    },
                    PadTarget {
                        position: cypcb_core::Point::new(Nm::new(1_500_000), Nm::new(1_900_000)),
                        layer_mask: 0b11,
                        pad_size: (Nm::new(100_000), Nm::new(100_000)),
                        pin: "2".into(),
                    },
                ],
            },
            NetRoute {
                net_id: NetId::new(3),
                net_name: "DIAG1".into(),
                pads: vec![
                    PadTarget {
                        position: cypcb_core::Point::new(Nm::new(100_000), Nm::new(100_000)),
                        layer_mask: 0b11,
                        pad_size: (Nm::new(100_000), Nm::new(100_000)),
                        pin: "1".into(),
                    },
                    PadTarget {
                        position: cypcb_core::Point::new(Nm::new(2_800_000), Nm::new(1_800_000)),
                        layer_mask: 0b11,
                        pad_size: (Nm::new(100_000), Nm::new(100_000)),
                        pin: "2".into(),
                    },
                ],
            },
            NetRoute {
                net_id: NetId::new(4),
                net_name: "DIAG2".into(),
                pads: vec![
                    PadTarget {
                        position: cypcb_core::Point::new(Nm::new(2_800_000), Nm::new(100_000)),
                        layer_mask: 0b11,
                        pad_size: (Nm::new(100_000), Nm::new(100_000)),
                        pin: "1".into(),
                    },
                    PadTarget {
                        position: cypcb_core::Point::new(Nm::new(100_000), Nm::new(1_800_000)),
                        layer_mask: 0b11,
                        pad_size: (Nm::new(100_000), Nm::new(100_000)),
                        pin: "2".into(),
                    },
                ],
            },
        ];

        let order: Vec<usize> = (0..ratsnest.len()).collect();
        let result = pathfinder_loop(&mut grid, &ratsnest, &order, &rules, &config, None);

        // What matters is that four mutually crossing nets all get routed.
        // Convergence to zero overuse is an implementation detail and no longer
        // the only acceptable exit: with diagonal corner-cutting forbidden, this
        // grid settles with residual overuse and the stagnation break ends the
        // loop, having routed everything.
        assert!(
            result.unrouted.is_empty(),
            "all four crossing nets must route, unrouted: {:?}",
            result.unrouted
        );
        assert_eq!(result.routed_paths.len(), 4);
        assert!(
            result.iterations <= 15,
            "Should converge in <15 iterations, took {}",
            result.iterations
        );
        assert!(
            result.unrouted.is_empty(),
            "All nets should be routed, unrouted: {:?}",
            result.unrouted
        );

        // Verify all 4 nets have paths
        for i in 1..=4u32 {
            assert!(
                result.routed_paths.contains_key(&i),
                "Net {i} should have routed paths"
            );
        }
    }

    #[test]
    fn pathfinder_handles_impossible_routing() {
        // 20x10 grid, 1 layer, thick wall completely dividing the grid
        let mut grid = make_test_grid(20, 10, 100_000, 1);
        let rules = TestRules::new();
        let config = AutorouteConfig::default();

        use crate::grid::CELL_OBSTACLE;
        use crate::orchestrator::{NetRoute, PadTarget};
        use cypcb_world::NetId;

        // Build a thick wall from x=7 to x=12 across all y
        // This is wider than any pad zone radius (typically ~4 cells)
        for x in 7..=12u32 {
            for y in 0..10u32 {
                grid.mark_obstacle(x, y, 0, 0, CELL_OBSTACLE);
            }
        }

        let ratsnest = vec![NetRoute {
            net_id: NetId::new(1),
            net_name: "BLOCKED".into(),
            pads: vec![
                PadTarget {
                    position: cypcb_core::Point::new(Nm::new(50_000), Nm::new(50_000)),
                    layer_mask: 1,
                    pad_size: (Nm::new(100_000), Nm::new(100_000)),
                    pin: "1".into(),
                },
                PadTarget {
                    position: cypcb_core::Point::new(Nm::new(1_850_000), Nm::new(50_000)),
                    layer_mask: 1,
                    pad_size: (Nm::new(100_000), Nm::new(100_000)),
                    pin: "2".into(),
                },
            ],
        }];

        let order = vec![0];
        let result = pathfinder_loop(&mut grid, &ratsnest, &order, &rules, &config, None);

        // Should handle gracefully — not crash, report as unrouted
        assert!(
            !result.unrouted.is_empty(),
            "Blocked net should be reported as unrouted"
        );
    }

    /// A net whose two pads sit one above the other, on the top copper and on
    /// the second inner layer, and a net that runs straight under them on the
    /// first inner layer.
    fn a_via_over_a_track() -> Vec<crate::orchestrator::NetRoute> {
        use crate::orchestrator::{NetRoute, PadTarget};
        use cypcb_world::NetId;

        let pad = |x: i64, y: i64, layer_mask: u32| PadTarget {
            position: cypcb_core::Point::new(Nm::new(x), Nm::new(y)),
            layer_mask,
            pad_size: (Nm::new(100_000), Nm::new(100_000)),
            pin: "1".into(),
        };
        vec![
            NetRoute {
                net_id: NetId::new(1),
                net_name: "DOWN".into(),
                pads: vec![
                    pad(2_000_000, 2_000_000, 1 << TOP),
                    pad(2_000_000, 2_000_000, 1 << INNER_1),
                ],
            },
            NetRoute {
                net_id: NetId::new(2),
                net_name: "UNDER".into(),
                pads: vec![
                    pad(2_000_000, 300_000, 1 << INNER_0),
                    pad(2_000_000, 3_700_000, 1 << INNER_0),
                ],
            },
        ]
    }

    /// Routing indices in the order the layers are stacked, top first.
    const TOP: u8 = 0;
    const INNER_0: u8 = 2;
    const INNER_1: u8 = 3;
    const STACK: [u8; 4] = [TOP, INNER_0, INNER_1, 1];

    #[test]
    fn no_track_runs_through_the_barrel_of_a_via_that_passes_its_layer() {
        // Until 2026-09-24 the router reserved a via's ring on the two layers
        // it joins and nothing between, so a track on an inner layer ran
        // straight through a Top-to-Inner2 hole. Both orders are tried: the
        // via laid first and the track routed round it, and the track laid
        // first and the via kept off it.
        let rules = TestRules::new();
        let constraints = rules.constraints_for_net(0).clone();
        let resolution = 100_000;
        // A track this close to the centre of the hole is copper in the hole.
        let reach = constraints.min_via_drill.raw() / 2 + constraints.min_trace_width.raw() / 2;
        // The price on foreign copper near a via is off: it moves a via off a
        // track on this board by itself, and the refusal has to hold without it.
        let config = AutorouteConfig {
            via_foreign_copper_penalty: 0.0,
            ..AutorouteConfig::default()
        };
        let ratsnest = a_via_over_a_track();

        for order in [vec![0, 1], vec![1, 0]] {
            let mut grid = make_test_grid(40, 40, resolution, 4);
            let result = pathfinder_loop(&mut grid, &ratsnest, &order, &rules, &config, None);
            assert!(
                result.unrouted.is_empty(),
                "order {order:?}: both nets route, unrouted {:?}",
                result.unrouted
            );

            for (&net, paths) in &result.routed_paths {
                for pair in paths.iter().flat_map(|path| path.windows(2)) {
                    let (a, b) = (pair[0], pair[1]);
                    if a.2 == b.2 {
                        continue;
                    }
                    let depth = |layer: u8| STACK.iter().position(|&l| l == layer).unwrap();
                    let (upper, lower) = (depth(a.2).min(depth(b.2)), depth(a.2).max(depth(b.2)));
                    let drilled = &STACK[upper..=lower];

                    for (&other, other_paths) in &result.routed_paths {
                        if other == net {
                            continue;
                        }
                        for node in other_paths.iter().flatten() {
                            if !drilled.contains(&node.2) {
                                continue;
                            }
                            let dx = (node.0 as i64 - a.0 as i64) * resolution;
                            let dy = (node.1 as i64 - a.1 as i64) * resolution;
                            assert!(
                                dx * dx + dy * dy >= reach * reach,
                                "order {order:?}: net {other} on layer {} runs through \
                                 the hole of net {net}'s via at ({}, {}) from {} to {}",
                                node.2,
                                a.0,
                                a.1,
                                a.2,
                                b.2
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_via_reserves_its_copper_on_the_layer_it_passes() {
        // The grid is what the next net reads. A Top-to-Inner2 via is drilled
        // through Inner1, and a later net has to find that cell taken there.
        let rules = TestRules::new();
        let ratsnest = a_via_over_a_track();
        let mut grid = make_test_grid(40, 40, 100_000, 4);
        let result = pathfinder_loop(
            &mut grid,
            &ratsnest,
            &[0],
            &rules,
            &AutorouteConfig::default(),
            None,
        );
        let via = result.routed_paths[&1]
            .iter()
            .flat_map(|path| path.windows(2))
            .find(|pair| pair[0].2 != pair[1].2)
            .map(|pair| pair[0])
            .expect("a net from the top copper to the second inner layer needs a via");
        assert_eq!(
            grid.net_at(via.0 as u32, via.1 as u32, INNER_0 as usize),
            Some(1),
            "the via at ({}, {}) is copper on the first inner layer",
            via.0,
            via.1
        );
    }

    #[test]
    fn the_search_does_not_drill_through_another_nets_track() {
        // One cell of another net on the first inner layer, right where the
        // cheapest Top-to-Inner2 via would go. Nothing else is in the way.
        let mut grid = make_test_grid(40, 40, 100_000, 4);
        grid.mark_route(20, 20, INNER_0 as usize, 2);
        let rules = TestRules::new();
        let congestion = CongestionMap::new(40, 40, 4);
        let search = Search {
            rules: &rules,
            net_id: 1,
            pad_zones: &[],
            via_cost_multiplier: 1.0,
            layer_preference: 0.0,
            block_foreign_copper: false,
            strict_zone: false,
            via_foreign_copper_penalty: 0.0,
            via_foreign_pad_penalty: 0.0,
            via_touching_trace_penalty: 0.0,
            foreign_pad_penalty: 0.0,
            pad_layer_change_penalty: PAD_LAYER_CHANGE_PENALTY,
            yield_halo: false,
            heuristic_weight: 1.0,
            field: None,
            clearance_barrier: 0.0,
        };
        let mut scratch =
            GridSearchScratch::for_grid(grid.width(), grid.height(), grid.layer_count() as usize);
        let path = find_path_congestion_augmented(
            &mut grid,
            &mut scratch,
            (20, 20, TOP),
            (20, 20, INNER_1),
            false,
            None,
            &[],
            &[],
            &congestion,
            &search,
        )
        .expect("the via has somewhere else to go");
        for pair in path.windows(2) {
            assert!(
                !(pair[0].2 != pair[1].2 && (pair[0].0, pair[0].1) == (20, 20)),
                "a via at (20, 20) from {} to {} is drilled through net 2 on the first inner layer",
                pair[0].2,
                pair[1].2
            );
        }
    }

    /// A via never lands on another net's copper the file carries. Priced or
    /// not, `foreign_cells_in_via_keepout` saw only routed copper and pads, and
    /// with every price at zero it was not asked at all. Measured 2026-10-31,
    /// `route --fast` on `issue2904`: contacts 2 to 0.
    #[test]
    fn the_search_does_not_drill_into_another_nets_copper_from_the_file() {
        let mut grid = make_test_grid(40, 40, 100_000, 4);
        grid.set_fixed_copper(22, 20, TOP as usize, 2);
        // In the reach of a third net's pad, as the file's traces between the
        // pads of a fine-pitch connector are: the pad must not hide them.
        grid.set_pad_owner(22, 20, TOP as usize, 3);
        let rules = TestRules::new();
        let constraints = rules.constraints_for_net(1);
        let touch_nm = constraints.min_via_drill.raw() + constraints.min_trace_width.raw() / 2;
        let congestion = CongestionMap::new(40, 40, 4);
        let search = Search {
            rules: &rules,
            net_id: 1,
            pad_zones: &[],
            via_cost_multiplier: 1.0,
            layer_preference: 0.0,
            block_foreign_copper: false,
            strict_zone: false,
            via_foreign_copper_penalty: 0.0,
            via_foreign_pad_penalty: 0.0,
            via_touching_trace_penalty: 0.0,
            foreign_pad_penalty: 0.0,
            pad_layer_change_penalty: PAD_LAYER_CHANGE_PENALTY,
            yield_halo: false,
            heuristic_weight: 1.0,
            field: None,
            clearance_barrier: 0.0,
        };
        let mut scratch =
            GridSearchScratch::for_grid(grid.width(), grid.height(), grid.layer_count() as usize);
        let path = find_path_congestion_augmented(
            &mut grid,
            &mut scratch,
            (20, 20, TOP),
            (20, 20, INNER_1),
            false,
            None,
            &[],
            &[],
            &congestion,
            &search,
        )
        .expect("the via has somewhere else to go");
        let via = path
            .windows(2)
            .find(|pair| pair[0].2 != pair[1].2)
            .map(|pair| pair[0])
            .expect("two layers need a via");
        let (dx, dy) = (via.0 as i64 - 22, via.1 as i64 - 20);
        assert!(
            (dx * dx + dy * dy) * 100_000 * 100_000 >= touch_nm * touch_nm,
            "a via at ({}, {}) touches net 2's copper from the file at (22, 20)",
            via.0,
            via.1
        );
    }

    /// A pad zone covering the whole of a small single-layer grid, around the
    /// goal at (18, 2).
    fn a_zone_over_the_grid() -> [PadZone; 1] {
        [PadZone {
            cx: 18,
            cy: 2,
            radius: 40,
        }]
    }

    #[test]
    fn a_cell_another_net_holds_is_shut_on_tier_one_and_open_on_tier_two() {
        let mut grid = make_test_grid(20, 5, 100_000, 1);
        let zones = a_zone_over_the_grid();
        grid.mark_route(5, 2, 0, 2);
        grid.set_pad_owner(7, 2, 0, 2);
        grid.set_pad_owner(9, 2, 0, 1);
        grid.mark_route(11, 2, 0, 1);

        // Another net's trace and another net's pad: tier 1 refuses both.
        assert!(!pad_zone_open(&grid, 5, 2, 0, 1, &zones, false, true));
        assert!(!pad_zone_open(&grid, 7, 2, 0, 1, &zones, false, true));
        // The net's own pad and own trace stay open to it.
        assert!(pad_zone_open(&grid, 9, 2, 0, 1, &zones, false, true));
        assert!(pad_zone_open(&grid, 11, 2, 0, 1, &zones, false, true));
        // Tier 2 is what the router did before: the zone admits all four.
        for x in [5, 7, 9, 11] {
            assert!(pad_zone_open(&grid, x, 2, 0, 1, &zones, false, false));
        }
        // Outside the zone the answer is no on either tier.
        let far = [PadZone {
            cx: 0,
            cy: 0,
            radius: 1,
        }];
        assert!(!pad_zone_open(&grid, 5, 2, 0, 1, &far, false, true));
        assert!(!pad_zone_open(&grid, 5, 2, 0, 1, &far, false, false));
    }

    /// Copper the file carries is not the router's to give way. A pad zone
    /// opened another net's hand trace on every tier, and on `issue17429`
    /// the router laid 20 of its contacts on the file's traces that way.
    #[test]
    fn another_nets_copper_from_the_file_is_shut_on_every_tier() {
        let mut grid = make_test_grid(20, 5, 100_000, 1);
        let zones = a_zone_over_the_grid();
        grid.set_fixed_copper(5, 2, 0, 2);
        grid.set_fixed_copper(7, 2, 0, 1);
        grid.set_fixed_copper(9, 2, 0, 1);
        grid.set_fixed_copper(9, 2, 0, 2);

        for (block_foreign_copper, strict) in [(false, true), (false, false), (true, false)] {
            // Another net's trace from the file.
            assert!(!pad_zone_open(
                &grid,
                5,
                2,
                0,
                1,
                &zones,
                block_foreign_copper,
                strict
            ));
            // The net's own trace from the file.
            assert!(pad_zone_open(
                &grid,
                7,
                2,
                0,
                1,
                &zones,
                block_foreign_copper,
                strict
            ));
            // A cell two nets' copper reaches is nobody's, so it is foreign.
            assert!(!pad_zone_open(
                &grid,
                9,
                2,
                0,
                1,
                &zones,
                block_foreign_copper,
                strict
            ));
        }
    }

    fn search_across_a_wall(strict_zone: bool, gap: Option<u32>) -> Option<Vec<GridNode>> {
        let mut grid = make_test_grid(20, 5, 100_000, 1);
        for y in 0..5 {
            if Some(y) != gap {
                grid.mark_route(10, y, 0, 2);
            }
        }
        let rules = TestRules::new();
        let congestion = CongestionMap::new(20, 5, 1);
        let zones = a_zone_over_the_grid();
        let search = Search {
            rules: &rules,
            net_id: 1,
            pad_zones: &zones,
            via_cost_multiplier: 1.0,
            layer_preference: 0.0,
            block_foreign_copper: false,
            strict_zone,
            via_foreign_copper_penalty: 0.0,
            via_foreign_pad_penalty: 0.0,
            via_touching_trace_penalty: 0.0,
            foreign_pad_penalty: 0.0,
            pad_layer_change_penalty: PAD_LAYER_CHANGE_PENALTY,
            yield_halo: false,
            heuristic_weight: 1.0,
            field: None,
            clearance_barrier: 0.0,
        };
        let mut scratch =
            GridSearchScratch::for_grid(grid.width(), grid.height(), grid.layer_count() as usize);
        find_path_congestion_augmented(
            &mut grid,
            &mut scratch,
            (1, 2, 0),
            (18, 2, 0),
            false,
            None,
            &[],
            &[],
            &congestion,
            &search,
        )
    }

    #[test]
    fn a_wall_of_another_nets_copper_inside_the_zone_stops_tier_one_and_not_tier_two() {
        // Tier 2 walks through the wall, as the router did before the tiers.
        let through = search_across_a_wall(false, None).expect("tier 2 finds the way through");
        assert!(through.iter().any(|node| node.0 == 10));
        // Tier 1 finds nothing, and that is what sends the connection to tier 2.
        assert!(search_across_a_wall(true, None).is_none());
    }

    #[test]
    fn tier_one_goes_round_a_wall_through_its_gap() {
        let path = search_across_a_wall(true, Some(4)).expect("the gap is a way through");
        for node in &path {
            assert!(
                !(node.0 == 10 && node.1 != 4),
                "tier 1 stepped onto the wall at ({}, {})",
                node.0,
                node.1
            );
        }
        assert!(path.iter().any(|node| node.0 == 10 && node.1 == 4));
    }

    fn a_loop_result(unrouted: Vec<u32>, shorted_nets: usize) -> PathFinderLoopResult {
        PathFinderLoopResult {
            routed_paths: HashMap::new(),
            finished: Vec::new(),
            unrouted,
            unrouted_connections: 0,
            iterations: 1,
            converged: false,
            overuse_per_iteration: Vec::new(),
            tier_two_connections: 0,
            stripped_nets: 0,
            shorted_nets,
        }
    }

    #[test]
    fn a_routing_with_a_net_on_another_nets_copper_is_not_clean() {
        assert!(a_loop_result(Vec::new(), 0).is_clean());
        assert!(!a_loop_result(Vec::new(), 1).is_clean());
        assert!(!a_loop_result(vec![7], 0).is_clean());
        let closed = |shorted| a_loop_result(vec![1], shorted).finishing(Vec::new(), Vec::new(), 1);
        assert!(closed(0).clean);
        assert!(!closed(1).clean, "nor once its last connection is closed");
    }

    #[test]
    fn a_segment_meets_a_box_it_crosses_or_ends_in_and_not_one_it_passes() {
        let (lo, hi) = ((10, 10), (20, 20));
        assert!(segment_meets_box((0, 15), (30, 15), lo, hi));
        assert!(segment_meets_box((15, 15), (15, 15), lo, hi));
        assert!(segment_meets_box((0, 0), (12, 12), lo, hi));
        assert!(!segment_meets_box((0, 25), (30, 25), lo, hi));
        assert!(!segment_meets_box((0, 0), (9, 30), lo, hi));
        assert!(!segment_meets_box((25, 0), (25, 30), lo, hi));
    }

    fn a_pad(x_mm: f64, y_mm: f64) -> crate::orchestrator::PadTarget {
        crate::orchestrator::PadTarget {
            position: cypcb_core::Point::from_mm(x_mm, y_mm),
            layer_mask: 1,
            pad_size: (Nm::from_mm(0.4), Nm::from_mm(0.4)),
            pin: "1".to_string(),
        }
    }

    fn a_net(id: u32, name: &str, pads: Vec<crate::orchestrator::PadTarget>) -> NetRoute {
        NetRoute {
            net_id: cypcb_world::NetId::new(id),
            net_name: name.to_string(),
            pads,
        }
    }

    #[test]
    fn a_path_over_another_nets_pad_is_named_and_one_beside_it_is_not() {
        // Net 2's pad is centred on cell (10, 10) and 0.4 mm square. A path
        // along row 10 crosses it. Row 13 is 0.3 mm off its centre line, so a
        // trace 0.127 mm wide stays 0.0865 mm clear - and the grid's pad owner
        // covers that row too, so only the pad's own box can tell them apart.
        let mut grid = make_test_grid(20, 20, 100_000, 1);
        for (x, y) in [(10, 10), (10, 13)] {
            grid.set_pad_owner(x, y, 0, 2);
        }
        let ratsnest = vec![
            a_net(1, "A", Vec::new()),
            a_net(2, "B", vec![a_pad(1.05, 1.05)]),
            a_net(3, "C", Vec::new()),
        ];
        let across: Vec<GridNode> = (5..=15).map(|x| (x, 10, 0)).collect();
        let beside: Vec<GridNode> = (5..=15).map(|x| (x, 13, 0)).collect();
        let routed: HashMap<u32, Vec<Vec<GridNode>>> =
            HashMap::from([(1, vec![across]), (3, vec![beside])]);

        let found = nets_sharing_copper(
            &grid,
            &ratsnest,
            &[0, 1, 2],
            &HashMap::new(),
            &routed,
            63_500,
        );

        assert_eq!(found.len(), 1, "only the path over the pad is named");
        assert_eq!(found[0].net_idx, 0);
        assert!(found[0].why.contains("crosses a pad of B"));
    }

    #[test]
    fn of_two_nets_on_one_cell_the_one_routed_later_gives_way() {
        let grid = make_test_grid(20, 20, 100_000, 1);
        let ratsnest = vec![a_net(1, "A", Vec::new()), a_net(3, "C", Vec::new())];
        let near: Vec<GridNode> = (5..=9).map(|x| (x, 2, 0)).collect();
        let far: Vec<GridNode> = (5..=9).map(|x| (x, 15, 0)).collect();
        let routed: HashMap<u32, Vec<Vec<GridNode>>> =
            HashMap::from([(1, vec![near.clone()]), (3, vec![far, near])]);
        let cells: HashMap<u32, Vec<(u32, u32, u8)>> =
            HashMap::from([(1, vec![(7, 2, 0)]), (3, vec![(7, 2, 0)])]);

        let found = nets_sharing_copper(&grid, &ratsnest, &[0, 1], &cells, &routed, 63_500);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].net_idx, 1, "net 3 comes second and gives way");
        assert!(found[0].why.contains("holds the cell with A"));

        let found = nets_sharing_copper(&grid, &ratsnest, &[1, 0], &cells, &routed, 63_500);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].net_idx, 0, "routed first now, so net 3 stays");
    }

    #[test]
    fn a_walled_pin_costs_the_net_one_connection() {
        // The pin nearest to the first one sits behind a wall wider than any
        // pad zone, so it is tried first and not reached. The negotiation ends
        // the net there; until 2026-12-19 so did the routing, and the pin in
        // the open was never tried.
        let mut grid = make_test_grid(40, 10, 100_000, 1);
        for x in 6..=10u32 {
            for y in 0..10u32 {
                grid.mark_obstacle(x, y, 0, 0, crate::grid::CELL_OBSTACLE);
            }
        }
        let pads = vec![a_pad(1.55, 0.55), a_pad(0.15, 0.55), a_pad(3.45, 0.55)];
        let order: Vec<usize> = build_spanning_tree(&pads)
            .iter()
            .map(|conn| conn.to_idx)
            .collect();
        assert_eq!(
            order,
            [1, 2],
            "the walled pin has to be the first one tried"
        );

        let result = pathfinder_loop(
            &mut grid,
            &[a_net(1, "A", pads)],
            &[0],
            &TestRules::new(),
            &AutorouteConfig::default(),
            None,
        );

        assert_eq!(result.unrouted, [1], "the net is still not whole");
        assert_eq!(result.finished.len(), 1, "one of its two connections");
        let (net, path) = &result.finished[0];
        assert_eq!(*net, 1);
        let ends = [path[0].0, path[path.len() - 1].0];
        assert!(
            ends.iter().any(|x| (13..=17).contains(x)) && ends.iter().any(|x| *x >= 32),
            "the two pins in the open are joined, not {ends:?}"
        );
    }

    #[test]
    fn a_pin_past_the_walled_one_is_reached_from_another() {
        // The walled pin stands between the other two, so the tree reaches the
        // far one from it. Nothing gets out of the box, and the first pin is
        // the only one a path can come from.
        let mut grid = make_test_grid(60, 60, 100_000, 1);
        for x in 9..=29u32 {
            for y in 20..=40u32 {
                if x.abs_diff(19) > 4 || y.abs_diff(30) > 4 {
                    grid.mark_obstacle(x, y, 0, 0, crate::grid::CELL_OBSTACLE);
                }
            }
        }
        let pads = vec![a_pad(0.55, 3.05), a_pad(1.95, 3.05), a_pad(3.35, 3.05)];
        let tree: Vec<(usize, usize)> = build_spanning_tree(&pads)
            .iter()
            .map(|conn| (conn.from_idx, conn.to_idx))
            .collect();
        assert_eq!(
            tree,
            [(0, 1), (1, 2)],
            "the far pin hangs on the walled one"
        );

        let result = pathfinder_loop(
            &mut grid,
            &[a_net(1, "A", pads)],
            &[0],
            &TestRules::new(),
            &AutorouteConfig::default(),
            None,
        );

        assert_eq!(result.finished.len(), 1);
        let path = &result.finished[0].1;
        assert_eq!(path[0].0, 5, "it sets out from the first pin");
        assert!(path[path.len() - 1].0 >= 31, "and ends at the far one");
    }
}
