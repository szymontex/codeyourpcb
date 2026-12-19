//! Net ordering and routing orchestration.
//!
//! This module is the "brain" of the autorouter. It:
//! 1. Extracts the ratsnest (unrouted connections) from `BoardWorld`
//! 2. Orders nets by routing priority (short first, power last)
//! 3. Routes each net sequentially using A* pathfinding
//! 4. Handles congestion via rip-up/reroute when a net fails

use std::collections::HashMap;
use std::ops::Not;

use cypcb_core::{Nm, Point};
use cypcb_rules::RoutingRuleSet;
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::{BoardWorld, Entity, FootprintRef, NetConnections, NetId, Position, Rotation};

use crate::cost::RoutingCost;
use crate::grid::RoutingGrid;
use crate::pathfinder::{find_path_with_zones, GridNode, PadZone};
use crate::AutorouteConfig;
use cypcb_world::components::{rotate_about_origin, Zone, ZoneOutline};

/// A pad target for routing — the absolute position and layer info of a single pad.
#[derive(Debug, Clone)]
pub struct PadTarget {
    /// Absolute board position in nanometers.
    pub position: Point,
    /// Copper layer mask (bit 0 = top, bit 1 = bottom, ...).
    pub layer_mask: u32,
    /// Pad size (width, height) in nanometers.
    pub pad_size: (Nm, Nm),
    /// Pin name/number for diagnostics.
    pub pin: String,
}

/// A net and its pad targets for routing.
#[derive(Debug, Clone)]
pub struct NetRoute {
    /// The net ID.
    pub net_id: NetId,
    /// The net name (for diagnostics and power/ground detection).
    pub net_name: String,
    /// All pad targets belonging to this net.
    pub pads: Vec<PadTarget>,
}

/// A point-to-point connection within a net (one edge of the spanning tree).
#[derive(Debug, Clone)]
pub struct Connection {
    pub from_idx: usize,
    pub to_idx: usize,
}

/// Net pins on the board that `library` has no pad for.
///
/// [`extract_ratsnest`] steps over a part whose footprint the library does
/// not hold, and over a pin its footprint has no pad for, so those pads never
/// reach the net list the router reports on. Two routing tests synchronised
/// the board with one library and routed with a fresh one: the parts drawn
/// with a footprint the design defined vanished from their nets, and the
/// router said Complete over copper it never laid. [`route_board`] counts
/// them with this and says Partial instead.
///
/// [`route_board`]: crate::route_board
pub fn pins_the_library_cannot_place(world: &mut BoardWorld, library: &FootprintLibrary) -> usize {
    let ecs = world.ecs_mut();
    let mut query = ecs.query::<(&FootprintRef, &NetConnections)>();
    query
        .iter(ecs)
        .map(|(footprint, nets)| match library.get(footprint.as_str()) {
            None => nets.iter().count(),
            Some(footprint) => nets
                .iter()
                .filter(|pin| footprint.pads.iter().all(|pad| pad.number != pin.pin))
                .count(),
        })
        .sum()
}

/// Extract the ratsnest from a board world.
///
/// For each net, collects all pin pads that belong to it by iterating
/// components and matching pin connections against the footprint library.
pub fn extract_ratsnest(world: &mut BoardWorld, library: &FootprintLibrary) -> Vec<NetRoute> {
    ratsnest(world, library, true)
}

/// The same, with the pads that stand in a pour of their own net among the
/// rest: for a caller that asks where the copper of the pour really is.
pub(crate) fn extract_every_pad(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
) -> Vec<NetRoute> {
    ratsnest(world, library, false)
}

fn ratsnest(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    pours_connect: bool,
) -> Vec<NetRoute> {
    let _span = tracing::info_span!("extract_ratsnest").entered();

    // Collect component data: (position, rotation_deg, footprint_name, net_connections)
    //
    // In the order the world was built, not the order the query hands them
    // over. bevy matches a query to its archetypes through a hash map seeded
    // once per process, so a board whose parts do not all carry the same
    // components (a `spec` block on one part and not the next) came back in a
    // different order from one run of the program to the next. The pads of a
    // net were then routed in a different order, and
    // `examples/v2-constraints.cypcb` gave two different boards. An entity id
    // follows the order the world was built in, which is the same every run.
    let components: Vec<(Point, f64, String, NetConnections)> = {
        let ecs = world.ecs_mut();
        let mut query =
            ecs.query::<(Entity, &Position, &Rotation, &FootprintRef, &NetConnections)>();
        let mut rows: Vec<(Entity, (Point, f64, String, NetConnections))> = query
            .iter(ecs)
            .map(|(entity, pos, rot, fp, nets)| {
                (
                    entity,
                    (
                        pos.0,
                        rot.to_degrees(),
                        fp.as_str().to_string(),
                        nets.clone(),
                    ),
                )
            })
            .collect();
        rows.sort_by_key(|(entity, _)| *entity);
        rows.into_iter().map(|(_, row)| row).collect()
    };

    // Copper pours, with the net each is poured to. A pad of that net sitting
    // inside one is already connected by the plane - routing to it would be
    // laying copper on top of copper.
    let mut drawn: Vec<(NetId, Zone, Option<ZoneOutline>)> = world
        .zones()
        .into_iter()
        .filter_map(|(_entity, zone)| {
            let net = zone.net?;
            zone.is_keepout().not().then_some((net, zone, None))
        })
        .collect();
    // The pours drawn as a polygon connect what their ring holds, not what the
    // box round it does.
    drawn.extend(
        world
            .outlined_zones()
            .into_iter()
            .filter_map(|(_entity, zone, outline)| {
                let net = zone.net?;
                zone.is_copper_pour().then_some((net, zone, Some(outline)))
            }),
    );
    // Less the ground each gives up to a pour of a higher priority: a pad there
    // has no copper of this one to sit in.
    if !pours_connect {
        drawn.clear();
    }
    let pours: Vec<CoveringPour> = drawn
        .into_iter()
        .map(|(net, zone, outline)| CoveringPour {
            given_up: cypcb_world::copper::given_up(world, &zone, outline.as_ref(), Nm::ZERO),
            net,
            bounds: zone.bounds,
            outline,
            layers: zone.layer_mask,
        })
        .collect();

    // Build a map: net_id -> Vec<PadTarget>
    let mut net_pads: HashMap<NetId, Vec<PadTarget>> = HashMap::new();
    // And the pads a pour of their net already connects.
    let mut on_the_pour: HashMap<NetId, Vec<PadTarget>> = HashMap::new();

    for (comp_pos, rotation_deg, fp_name, net_conns) in &components {
        let footprint = match library.get(fp_name) {
            Some(fp) => fp,
            None => {
                tracing::warn!(footprint = %fp_name, "Footprint not found in library, skipping");
                continue;
            }
        };

        for pin_conn in net_conns.iter() {
            // Every pad the pin names. A footprint may draw one pin as several
            // pads - a switch's two legs, a receptacle's four shield tabs - and
            // KiCad's default is that each of them needs copper: "The ratsnest
            // shows missing connections between same-numbered pads" unless the
            // footprint says its duplicate numbers are jumpers (KiCad 10
            // manual, "Jumper pads"; `updateJumperPads` in
            // `connectivity_algo.cpp`, which joins them only when
            // `GetDuplicatePadNumbersAreJumpers()` is set and the default is
            // false; both read 2026-09-25). This language has no such flag, so
            // every pad is a target, which is what `cypcb check` asks for.
            // Until then only the first pad of the name was routed and the
            // check reported the rest unrouted.
            let pad_defs: Vec<_> = footprint
                .pads
                .iter()
                .filter(|pad| pad.number == pin_conn.pin)
                .collect();
            if pad_defs.is_empty() {
                tracing::debug!(
                    pin = %pin_conn.pin,
                    footprint = %fp_name,
                    "Pin not found in footprint"
                );
                continue;
            }

            for pad_def in pad_defs {
                // Compute absolute pad position
                let pad_pos = rotate_about_origin(pad_def.position, *rotation_deg);
                let abs_pos = Point::new(
                    Nm::new(comp_pos.x.raw() + pad_pos.x.raw()),
                    Nm::new(comp_pos.y.raw() + pad_pos.y.raw()),
                );

                // The routing index of a layer is its bit in the copper mask.
                let layer_mask = pad_def.copper_mask();

                let target = PadTarget {
                    position: abs_pos,
                    layer_mask,
                    pad_size: pad_def.size,
                    pin: pin_conn.pin.clone(),
                };
                if covered_by_pour(&pours, pin_conn.net, abs_pos, layer_mask) {
                    tracing::debug!(
                        net = pin_conn.net.id(),
                        pin = %pin_conn.pin,
                        "Pad is inside a pour of its own net, nothing to route"
                    );
                    on_the_pour.entry(pin_conn.net).or_default().push(target);
                    continue;
                }

                net_pads.entry(pin_conn.net).or_default().push(target);
            }
        }
    }

    // Collect net names and build NetRoutes
    let mut ratsnest = Vec::new();
    // Sort by net ID for determinism
    let mut net_ids: Vec<NetId> = net_pads.keys().copied().collect();
    net_ids.sort_by_key(|n| n.id());

    for net_id in net_ids {
        let mut pads = net_pads.remove(&net_id).unwrap();
        // Pads the pour does not reach have to reach it, or the net is in two
        // pieces: one pad left over got no track at all, and several were
        // joined to each other and not to the plane. The pour's nearest pad is
        // where they meet it.
        if let Some(door) = nearest_to(on_the_pour.get(&net_id), &pads) {
            pads.push(door);
        }
        if pads.len() < 2 {
            // Single-pad nets don't need routing (e.g., SIGNAL with one pin)
            continue;
        }

        let net_name = world.net_name(net_id).unwrap_or("unnamed").to_string();

        tracing::debug!(
            net_id = net_id.id(),
            net_name = %net_name,
            pad_count = pads.len(),
            "Net extracted"
        );

        ratsnest.push(NetRoute {
            net_id,
            net_name,
            pads,
        });
    }

    tracing::info!(net_count = ratsnest.len(), "Ratsnest extracted");
    ratsnest
}

/// Order nets by routing priority.
///
/// Priority rules:
/// 1. Critical nets (HighSpeed signal class) go first
/// 2. Short nets (smallest Manhattan span) before long ones
/// 3. Power/ground nets go last
///
/// Returns indices into the ratsnest slice, sorted by priority.
pub fn order_nets(ratsnest: &[NetRoute]) -> Vec<usize> {
    let mut indices: Vec<usize> = (0..ratsnest.len()).collect();

    indices.sort_by(|&a, &b| {
        let net_a = &ratsnest[a];
        let net_b = &ratsnest[b];

        let a_power = is_power_net(&net_a.net_name);
        let b_power = is_power_net(&net_b.net_name);

        // Power nets go last
        match (a_power, b_power) {
            (true, false) => return std::cmp::Ordering::Greater,
            (false, true) => return std::cmp::Ordering::Less,
            _ => {}
        }

        // Sort by Manhattan span (shorter first)
        let a_span = manhattan_span(&net_a.pads);
        let b_span = manhattan_span(&net_b.pads);
        a_span.cmp(&b_span)
    });

    indices
}

/// Check if a net name indicates power or ground.
fn is_power_net(name: &str) -> bool {
    let upper = name.to_uppercase();
    matches!(
        upper.as_str(),
        "VCC"
            | "VDD"
            | "GND"
            | "VSS"
            | "5V"
            | "3V3"
            | "3.3V"
            | "12V"
            | "1V8"
            | "1.8V"
            | "+5V"
            | "+3V3"
            | "+3.3V"
            | "+12V"
            | "+1V8"
            | "+1.8V"
            | "VBAT"
            | "VBUS"
            | "V+"
            | "V-"
    )
}

/// Compute the total Manhattan span of a set of pads (bounding box perimeter proxy).
fn manhattan_span(pads: &[PadTarget]) -> i64 {
    if pads.is_empty() {
        return 0;
    }
    let mut min_x = i64::MAX;
    let mut max_x = i64::MIN;
    let mut min_y = i64::MAX;
    let mut max_y = i64::MIN;

    for pad in pads {
        let x = pad.position.x.raw();
        let y = pad.position.y.raw();
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }

    (max_x - min_x) + (max_y - min_y)
}

/// Build a minimum spanning tree of pad positions using greedy nearest-neighbor.
///
/// Returns ordered connections (edges) between pad indices.
pub fn build_spanning_tree(pads: &[PadTarget]) -> Vec<Connection> {
    if pads.len() < 2 {
        return Vec::new();
    }

    let n = pads.len();
    let mut in_tree = vec![false; n];
    let mut connections = Vec::with_capacity(n - 1);

    // Start from pad 0
    in_tree[0] = true;
    let mut tree_count = 1;

    while tree_count < n {
        let mut best_from = 0;
        let mut best_to = 0;
        let mut best_dist = i64::MAX;

        for (i, &in_t) in in_tree.iter().enumerate() {
            if !in_t {
                continue;
            }
            for (j, &in_t_j) in in_tree.iter().enumerate() {
                if in_t_j {
                    continue;
                }
                let dist = manhattan_distance(&pads[i].position, &pads[j].position);
                if dist < best_dist {
                    best_dist = dist;
                    best_from = i;
                    best_to = j;
                }
            }
        }

        in_tree[best_to] = true;
        tree_count += 1;
        connections.push(Connection {
            from_idx: best_from,
            to_idx: best_to,
        });
    }

    connections
}

fn manhattan_distance(a: &Point, b: &Point) -> i64 {
    (a.x.raw() - b.x.raw()).abs() + (a.y.raw() - b.y.raw()).abs()
}

/// Result of routing all nets.
pub struct RoutingLoopResult {
    /// Per-net routed grid paths.
    pub routed_paths: HashMap<u32, Vec<Vec<GridNode>>>,
    /// Net IDs that could not be routed.
    pub unrouted: Vec<u32>,
    /// How many two-pin connections those nets are still short of.
    ///
    /// Never smaller than `unrouted.len()`, and larger whenever one net lost
    /// more than one connection.
    pub unrouted_connections: usize,
    /// Total via count across all nets.
    pub total_vias: usize,
}

/// Route all nets on the grid with rip-up/reroute.
pub fn route_all_nets(
    grid: &mut RoutingGrid,
    ratsnest: &[NetRoute],
    order: &[usize],
    rules: &dyn RoutingRuleSet,
    config: &AutorouteConfig,
) -> RoutingLoopResult {
    let _span = tracing::info_span!("route_all_nets").entered();

    // Track routed paths per net (net_id -> list of paths)
    let mut routed_paths: HashMap<u32, Vec<Vec<GridNode>>> = HashMap::new();
    let mut unrouted: Vec<u32> = Vec::new();
    let mut unrouted_connections: usize = 0;

    for &net_idx in order {
        let net = &ratsnest[net_idx];
        let net_id = net.net_id.id();
        let connections = build_spanning_tree(&net.pads);

        let _net_span = tracing::info_span!(
            "route_net",
            net_id = net_id,
            net_name = %net.net_name,
            connections = connections.len(),
        )
        .entered();

        tracing::info!(
            net_id = net_id,
            net_name = %net.net_name,
            connection_count = connections.len(),
            "Routing net"
        );

        let mut net_success = true;
        let mut net_paths: Vec<Vec<GridNode>> = Vec::new();

        // Compute pad zones for all pads in this net
        let net_pad_zones: Vec<PadZone> =
            net.pads.iter().map(|pad| pad_to_zone(grid, pad)).collect();

        for conn in &connections {
            let from_pad = &net.pads[conn.from_idx];
            let to_pad = &net.pads[conn.to_idx];

            let start = pad_to_grid_node(grid, from_pad);
            let end = pad_to_grid_node(grid, to_pad);

            // Determine if end pad is through-hole (can end on any layer)
            let any_end = is_multi_layer(to_pad.layer_mask);

            let cost = RoutingCost::new(
                rules,
                net_id,
                config.via_cost_multiplier,
                config.params.layer_preference,
                grid.layer_count(),
            );

            // Try to route directly
            match find_path_with_zones(grid, start, end, &cost, any_end, &net_pad_zones) {
                Some(path) => {
                    net_paths.push(path);
                }
                None => {
                    // Rip-up/reroute: find blocking net and retry
                    let conn_attempt = ConnectionAttempt {
                        start,
                        end,
                        any_end,
                        net_id,
                        pad_zones: &net_pad_zones,
                    };
                    let routed = attempt_ripup_reroute(
                        grid,
                        &conn_attempt,
                        &mut routed_paths,
                        ratsnest,
                        rules,
                        config,
                    );
                    match routed {
                        Some(path) => {
                            net_paths.push(path);
                        }
                        None => {
                            tracing::warn!(
                                net_id = net_id,
                                net_name = %net.net_name,
                                from_pin = %from_pad.pin,
                                to_pin = %to_pad.pin,
                                "Connection failed after rip-up attempts"
                            );
                            net_success = false;
                        }
                    }
                }
            }
        }

        if net_success && !connections.is_empty() {
            tracing::info!(
                net_id = net_id,
                net_name = %net.net_name,
                path_count = net_paths.len(),
                "Net routed successfully"
            );
            routed_paths.insert(net_id, net_paths);
        } else if !connections.is_empty() {
            // Partial route — still record what we got
            tracing::warn!(
                net_id = net_id,
                net_name = %net.net_name,
                "Net partially routed"
            );
            // The shortfall, not just the fact of one. A net short of three
            // connections is three things a designer has to finish, and
            // reporting it as one net understates the work by two.
            unrouted_connections += connections.len().saturating_sub(net_paths.len());
            routed_paths.insert(net_id, net_paths);
            unrouted.push(net_id);
        }
    }

    // Count total vias
    let total_vias: usize = routed_paths
        .values()
        .flat_map(|paths| paths.iter())
        .map(|path| path.windows(2).filter(|w| w[0].2 != w[1].2).count())
        .sum();

    let routed_count = ratsnest.len() - unrouted.len();
    tracing::info!(
        routed = routed_count,
        total = ratsnest.len(),
        vias = total_vias,
        "Routing complete"
    );

    RoutingLoopResult {
        routed_paths,
        unrouted,
        unrouted_connections,
        total_vias,
    }
}

/// Parameters for a single connection routing attempt.
struct ConnectionAttempt<'a> {
    start: GridNode,
    end: GridNode,
    any_end: bool,
    net_id: u32,
    pad_zones: &'a [PadZone],
}

/// Attempt rip-up/reroute to resolve congestion.
///
/// Searches around the start/end for blocking nets, rips up the most
/// likely blocker, routes the current net, then re-routes the victim.
#[allow(clippy::too_many_arguments)]
fn attempt_ripup_reroute(
    grid: &mut RoutingGrid,
    attempt: &ConnectionAttempt<'_>,
    routed_paths: &mut HashMap<u32, Vec<Vec<GridNode>>>,
    ratsnest: &[NetRoute],
    rules: &dyn RoutingRuleSet,
    config: &AutorouteConfig,
) -> Option<Vec<GridNode>> {
    let max_iters = config.max_ripup_iterations;
    let current_net_id = attempt.net_id;

    for iter in 0..max_iters {
        // Find a blocking net near the endpoints
        let victim_id = find_blocking_net(grid, attempt.start, attempt.end);

        let victim_id = match victim_id {
            Some(id) if id != current_net_id => id,
            _ => {
                tracing::debug!(
                    iter,
                    current_net = current_net_id,
                    "No suitable victim net found for rip-up"
                );
                return None;
            }
        };

        tracing::warn!(
            iter,
            victim = victim_id,
            current = current_net_id,
            "Rip-up: removing net to make way"
        );

        // Save victim's paths before clearing
        let victim_paths = routed_paths.remove(&victim_id);

        // Clear victim from grid
        grid.clear_route(victim_id);

        // Try routing current net
        let cost = RoutingCost::new(
            rules,
            current_net_id,
            config.via_cost_multiplier,
            config.params.layer_preference,
            grid.layer_count(),
        );
        if let Some(path) = find_path_with_zones(
            grid,
            attempt.start,
            attempt.end,
            &cost,
            attempt.any_end,
            attempt.pad_zones,
        ) {
            // Current net routed. Now re-route victim.
            if let Some(old_paths) = victim_paths {
                let victim_cost = RoutingCost::new(
                    rules,
                    victim_id,
                    config.via_cost_multiplier,
                    config.params.layer_preference,
                    grid.layer_count(),
                );
                let mut victim_rerouted = Vec::new();
                let mut victim_ok = true;

                // Find the victim's net route info for pad targets
                let victim_net = ratsnest.iter().find(|n| n.net_id.id() == victim_id);
                if let Some(victim_net) = victim_net {
                    let victim_pad_zones: Vec<PadZone> = victim_net
                        .pads
                        .iter()
                        .map(|pad| pad_to_zone(grid, pad))
                        .collect();
                    let victim_conns = build_spanning_tree(&victim_net.pads);
                    for conn in &victim_conns {
                        let v_start = pad_to_grid_node(grid, &victim_net.pads[conn.from_idx]);
                        let v_end = pad_to_grid_node(grid, &victim_net.pads[conn.to_idx]);
                        let v_any_end = is_multi_layer(victim_net.pads[conn.to_idx].layer_mask);

                        match find_path_with_zones(
                            grid,
                            v_start,
                            v_end,
                            &victim_cost,
                            v_any_end,
                            &victim_pad_zones,
                        ) {
                            Some(vp) => victim_rerouted.push(vp),
                            None => {
                                victim_ok = false;
                                break;
                            }
                        }
                    }
                }

                if victim_ok {
                    tracing::info!(victim = victim_id, "Victim net re-routed successfully");
                    if !victim_rerouted.is_empty() {
                        routed_paths.insert(victim_id, victim_rerouted);
                    }
                    return Some(path);
                } else {
                    // Re-routing victim failed. Undo: clear current net, restore victim.
                    tracing::debug!(victim = victim_id, "Victim re-route failed, restoring");
                    // Clear what we just routed for current net
                    grid.clear_route(current_net_id);
                    // Remove path cells we added
                    // Restore victim's original paths
                    for old_path in &old_paths {
                        for node in old_path {
                            grid.mark_route(
                                node.0 as u32,
                                node.1 as u32,
                                node.2 as usize,
                                victim_id,
                            );
                        }
                    }
                    routed_paths.insert(victim_id, old_paths);
                    // Try next iteration with a different victim
                    continue;
                }
            }

            return Some(path);
        } else {
            // Current net still can't route even with victim removed. Restore victim.
            if let Some(old_paths) = victim_paths {
                for old_path in &old_paths {
                    for node in old_path {
                        grid.mark_route(node.0 as u32, node.1 as u32, node.2 as usize, victim_id);
                    }
                }
                routed_paths.insert(victim_id, old_paths);
            }
        }
    }

    None
}

/// Find the net that is most likely blocking routing between start and end.
///
/// Samples points along the direct line from start to end and searches
/// around each sample for occupied cells owned by other nets. This finds
/// blockers anywhere along the path, not just near endpoints.
fn find_blocking_net(grid: &RoutingGrid, start: GridNode, end: GridNode) -> Option<u32> {
    let search_radius = 3u32;
    let mut net_counts: HashMap<u32, u32> = HashMap::new();

    // Sample points along the line from start to end
    let dx = end.0 as i32 - start.0 as i32;
    let dy = end.1 as i32 - start.1 as i32;
    let steps = (dx.abs().max(dy.abs()) as u32).max(1);
    // Sample at most ~10 points to keep it fast
    let sample_step = (steps / 10).max(1);

    let mut i = 0u32;
    while i <= steps {
        let t = i as f64 / steps as f64;
        let sx = start.0 as f64 + dx as f64 * t;
        let sy = start.1 as f64 + dy as f64 * t;
        let cx = sx.round() as u32;
        let cy = sy.round() as u32;

        for layer in 0..grid.layer_count() as usize {
            let min_x = cx.saturating_sub(search_radius);
            let max_x = (cx + search_radius).min(grid.width().saturating_sub(1));
            let min_y = cy.saturating_sub(search_radius);
            let max_y = (cy + search_radius).min(grid.height().saturating_sub(1));

            for y in min_y..=max_y {
                for x in min_x..=max_x {
                    if let Some(net_id) = grid.net_at(x, y, layer) {
                        *net_counts.entry(net_id).or_insert(0) += 1;
                    }
                }
            }
        }

        i += sample_step;
        // Always include the last point
        if i > steps && i - sample_step < steps {
            i = steps;
        }
    }

    // Return the net with the most cells along the path
    net_counts
        .into_iter()
        .max_by_key(|&(_, count)| count)
        .map(|(net_id, _)| net_id)
}

/// Convert a PadTarget to the best GridNode for routing.
pub fn pad_to_grid_node(grid: &RoutingGrid, pad: &PadTarget) -> GridNode {
    let (gx, gy) = grid.nm_to_grid(pad.position);
    // Pick the preferred layer from the layer mask
    let layer = preferred_layer(pad.layer_mask);
    (gx as u16, gy as u16, layer)
}

/// Compute a PadZone (allowed area) for a pad target.
///
/// The zone radius covers the pad's physical extent plus one cell of margin,
/// so that routes can enter and exit the pad even though it's marked as an obstacle.
pub fn pad_to_zone(grid: &RoutingGrid, pad: &PadTarget) -> PadZone {
    pad_to_zone_with_margin(grid, pad, DEFAULT_PAD_ZONE_MARGIN_CELLS)
}

/// How many cells beyond the pad's own copper the zone opens by default.
///
/// Three cells is 0.762mm on the 0.254mm grid the dense fixtures use, which is
/// wider than the gap between the two pads of an 0402. What that costs is
/// measured in `pad_zone_margin_sweep`.
///
/// Two was tried and reverted, twice. The first time the sweep covered three
/// boards; the second time it covered six, after the two broken fixtures were
/// repaired, and the answer came out the same for a sharper reason: **the two
/// boards that want 2 are the two the value would have been fitted on.**
/// Every fixture added since prefers 3 once shorts are counted -
/// `shift_driver` 33 against 38, `qfp_fanout` 147 against 186, `plane_board`
/// 18 against 24 - and `led_blink` gains its first short at 2, a via touching
/// a foreign pad at 0.00mm. `stm32_breakout` also becomes far less
/// predictable: its spread across via prices widens from 30 violations to 77.
/// The full before-and-after is in `docs/routing.md`.
pub const DEFAULT_PAD_ZONE_MARGIN_CELLS: u16 = 3;

/// The same, with the margin stated.
pub fn pad_to_zone_with_margin(grid: &RoutingGrid, pad: &PadTarget, margin: u16) -> PadZone {
    let (gx, gy) = grid.nm_to_grid(pad.position);
    let pad_radius_nm = pad.pad_size.0.raw().max(pad.pad_size.1.raw()) / 2;
    let pad_radius_cells = ((pad_radius_nm + grid.resolution() - 1) / grid.resolution()) as u16;
    PadZone {
        cx: gx as u16,
        cy: gy as u16,
        radius: pad_radius_cells + margin,
    }
}

/// Pick the routing layer a pad is entered on: the lowest one it has.
///
/// Bit 0 is the top face, so the lowest copper layer a pad reaches is also the
/// one a router prefers to enter it from - a through-hole pad is approached
/// from the top rather than from the middle of the board.
///
/// This used to special-case the top layer before falling back to the lowest
/// set bit, and **the special case could not change an answer**: wherever it
/// fired, bit 0 was set, and the lowest set bit was 0 too. Two of the tests
/// below pin what is left - a pad with every layer is entered at 0, and a pad
/// on the bottom and the first inner layer at 1 rather than 2 - so removing
/// the branch is a deletion rather than a change.
fn preferred_layer(layer_mask: u32) -> u8 {
    layer_mask.trailing_zeros() as u8
}

/// Check if a layer mask covers multiple copper layers (through-hole pad).
pub fn is_multi_layer(layer_mask: u32) -> bool {
    layer_mask.count_ones() > 1
}

/// The one of `covered` nearest to any of `pads`; the first of several as near.
fn nearest_to(covered: Option<&Vec<PadTarget>>, pads: &[PadTarget]) -> Option<PadTarget> {
    covered?
        .iter()
        .min_by_key(|target| {
            pads.iter()
                .map(|pad| {
                    let dx = i128::from(pad.position.x.0 - target.position.x.0);
                    let dy = i128::from(pad.position.y.0 - target.position.y.0);
                    dx * dx + dy * dy
                })
                .min()
        })
        .cloned()
}

/// A copper pour as the question "is this pad already connected" sees it.
struct CoveringPour {
    net: NetId,
    bounds: cypcb_core::Rect,
    outline: Option<ZoneOutline>,
    layers: u32,
    given_up: cypcb_world::copper::GivenUp,
}

/// Whether a pad is already connected by a copper pour of its own net.
///
/// The pour has to be on a layer the pad reaches - a ground plane on the bottom
/// does not connect a top-side SMD pad - and has to contain the pad's centre.
fn covered_by_pour(pours: &[CoveringPour], net: NetId, position: Point, pad_layers: u32) -> bool {
    pours.iter().any(|pour| {
        pour.net == net
            && pour.layers & pad_layers != 0
            && match &pour.outline {
                Some(outline) => outline.contains(position),
                None => pour.bounds.contains(position),
            }
            && pour.given_up.keeps(pour.layers & pad_layers, position)
    })
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_pour_drawn_as_a_polygon_covers_what_its_ring_holds() {
        use cypcb_world::components::ZoneOutline;
        let net = NetId::new(1);
        let l = ZoneOutline::new(vec![
            Point::from_mm(0.0, 0.0),
            Point::from_mm(20.0, 0.0),
            Point::from_mm(20.0, 10.0),
            Point::from_mm(10.0, 10.0),
            Point::from_mm(10.0, 20.0),
            Point::from_mm(0.0, 20.0),
        ])
        .expect("an L");
        let pour = |bounds, outline| CoveringPour {
            net,
            bounds,
            outline,
            layers: 0b01,
            given_up: Default::default(),
        };
        let pours = vec![pour(l.bounds(), Some(l))];
        // In the foot of the L, and on its edge.
        assert!(covered_by_pour(
            &pours,
            net,
            Point::from_mm(15.0, 5.0),
            0b01
        ));
        assert!(covered_by_pour(
            &pours,
            net,
            Point::from_mm(20.0, 5.0),
            0b01
        ));
        // In the notch, which is inside the box and outside the L.
        assert!(!covered_by_pour(
            &pours,
            net,
            Point::from_mm(15.0, 15.0),
            0b01
        ));
        // Another net, another layer.
        assert!(!covered_by_pour(
            &pours,
            NetId::new(2),
            Point::from_mm(15.0, 5.0),
            0b01
        ));
        assert!(!covered_by_pour(
            &pours,
            net,
            Point::from_mm(15.0, 5.0),
            0b10
        ));
        // The control: the same pour as a rectangle covers the notch.
        let boxed = vec![pour(pours[0].bounds, None)];
        assert!(covered_by_pour(
            &boxed,
            net,
            Point::from_mm(15.0, 15.0),
            0b01
        ));
    }

    #[test]
    fn pads_off_the_plane_are_taken_to_its_nearest_pad() {
        let at = |pin: &str, x: f64, y: f64| PadTarget {
            position: Point::from_mm(x, y),
            layer_mask: 0b01,
            pad_size: (Nm::from_mm(1.0), Nm::from_mm(1.0)),
            pin: pin.to_string(),
        };
        let on_the_plane = vec![
            at("far", 30.0, 0.0),
            at("near", 9.0, 4.0),
            at("mid", 0.0, 9.0),
        ];
        // Nearest to the second of the two, not to the first.
        let off = [at("a", 0.0, 0.0), at("b", 12.0, 8.0)];
        let door = nearest_to(Some(&on_the_plane), &off).expect("a door");
        assert_eq!(door.pin, "near");
        assert!(nearest_to(None, &off).is_none());
    }

    #[test]
    fn a_ground_plane_removes_its_net_from_the_ratsnest() {
        use cypcb_world::components::zone::Zone;
        use cypcb_world::components::{NetConnections, PinConnection, RefDes, Value};
        use cypcb_world::footprint::FootprintLibrary;

        // Two parts whose pin 2 is GND and whose pin 1 is a signal between them.
        let build = |with_pour: bool| {
            let mut world = BoardWorld::new();
            world.set_board("t".to_string(), (Nm::from_mm(40.0), Nm::from_mm(20.0)), 2);
            let gnd = world.intern_net("GND");
            let sig = world.intern_net("SIG");

            for (index, refdes) in ["R1", "R2"].iter().enumerate() {
                let mut nets = NetConnections::new();
                nets.add(PinConnection::new("1".to_string(), sig));
                nets.add(PinConnection::new("2".to_string(), gnd));
                world.spawn_component(
                    RefDes::new(*refdes),
                    Value::new("10k"),
                    Position::from_mm(10.0 + index as f64 * 15.0, 10.0),
                    Rotation::ZERO,
                    FootprintRef::new("0402"),
                    nets,
                );
            }

            if with_pour {
                let bounds =
                    cypcb_core::Rect::new(Point::from_mm(0.0, 0.0), Point::from_mm(40.0, 20.0));
                world
                    .ecs_mut()
                    .spawn(Zone::copper_pour_for_net(bounds, 0b01, gnd));
            }
            world
        };

        let library = FootprintLibrary::new();

        let mut without = build(false);
        let bare = extract_ratsnest(&mut without, &library);
        assert!(
            bare.iter().any(|net| net.net_name == "GND"),
            "with no plane, GND has to be routed: {:?}",
            bare.iter().map(|n| &n.net_name).collect::<Vec<_>>()
        );

        let mut with = build(true);
        let poured = extract_ratsnest(&mut with, &library);
        assert!(
            !poured.iter().any(|net| net.net_name == "GND"),
            "a top-side plane over both GND pads connects them: {:?}",
            poured.iter().map(|n| &n.net_name).collect::<Vec<_>>()
        );
        assert!(
            poured.iter().any(|net| net.net_name == "SIG"),
            "the signal still needs routing"
        );
    }
    use super::*;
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
    fn order_nets_short_before_long() {
        let short_net = NetRoute {
            net_id: NetId::new(1),
            net_name: "SHORT".into(),
            pads: vec![
                PadTarget {
                    position: Point::from_mm(0.0, 0.0),
                    layer_mask: 1,
                    pad_size: (Nm::from_mm(0.6), Nm::from_mm(0.5)),
                    pin: "1".into(),
                },
                PadTarget {
                    position: Point::from_mm(1.0, 0.0),
                    layer_mask: 1,
                    pad_size: (Nm::from_mm(0.6), Nm::from_mm(0.5)),
                    pin: "2".into(),
                },
            ],
        };

        let long_net = NetRoute {
            net_id: NetId::new(2),
            net_name: "LONG".into(),
            pads: vec![
                PadTarget {
                    position: Point::from_mm(0.0, 0.0),
                    layer_mask: 1,
                    pad_size: (Nm::from_mm(0.6), Nm::from_mm(0.5)),
                    pin: "1".into(),
                },
                PadTarget {
                    position: Point::from_mm(20.0, 10.0),
                    layer_mask: 1,
                    pad_size: (Nm::from_mm(0.6), Nm::from_mm(0.5)),
                    pin: "2".into(),
                },
            ],
        };

        let ratsnest = vec![long_net, short_net];
        let order = order_nets(&ratsnest);

        // Short net (index 1) should come before long net (index 0)
        assert_eq!(order[0], 1, "Short net should be first");
        assert_eq!(order[1], 0, "Long net should be second");
    }

    #[test]
    fn order_nets_power_last() {
        let signal_net = NetRoute {
            net_id: NetId::new(1),
            net_name: "SIGNAL".into(),
            pads: vec![
                PadTarget {
                    position: Point::from_mm(0.0, 0.0),
                    layer_mask: 1,
                    pad_size: (Nm::from_mm(0.6), Nm::from_mm(0.5)),
                    pin: "1".into(),
                },
                PadTarget {
                    position: Point::from_mm(20.0, 20.0),
                    layer_mask: 1,
                    pad_size: (Nm::from_mm(0.6), Nm::from_mm(0.5)),
                    pin: "2".into(),
                },
            ],
        };

        let vcc_net = NetRoute {
            net_id: NetId::new(2),
            net_name: "VCC".into(),
            pads: vec![
                PadTarget {
                    position: Point::from_mm(0.0, 0.0),
                    layer_mask: 1,
                    pad_size: (Nm::from_mm(0.6), Nm::from_mm(0.5)),
                    pin: "1".into(),
                },
                PadTarget {
                    position: Point::from_mm(1.0, 0.0),
                    layer_mask: 1,
                    pad_size: (Nm::from_mm(0.6), Nm::from_mm(0.5)),
                    pin: "2".into(),
                },
            ],
        };

        let gnd_net = NetRoute {
            net_id: NetId::new(3),
            net_name: "GND".into(),
            pads: vec![
                PadTarget {
                    position: Point::from_mm(0.0, 0.0),
                    layer_mask: 1,
                    pad_size: (Nm::from_mm(0.6), Nm::from_mm(0.5)),
                    pin: "1".into(),
                },
                PadTarget {
                    position: Point::from_mm(2.0, 0.0),
                    layer_mask: 1,
                    pad_size: (Nm::from_mm(0.6), Nm::from_mm(0.5)),
                    pin: "2".into(),
                },
            ],
        };

        let ratsnest = vec![vcc_net, signal_net, gnd_net];
        let order = order_nets(&ratsnest);

        // Signal net should come first (non-power), power/ground last
        assert_eq!(order[0], 1, "Signal net should be first");
        // VCC and GND are both power, should be at end
        assert!(
            order[1] == 0 || order[1] == 2,
            "Power nets should be at end"
        );
        assert!(
            order[2] == 0 || order[2] == 2,
            "Power nets should be at end"
        );
    }

    #[test]
    fn ripup_triggers_on_blocked_path() {
        use crate::grid::make_test_grid;
        use crate::pathfinder::find_path;

        // 30x20 grid, 2 layers — net 1 can reroute via layer 1
        let mut grid = make_test_grid(30, 20, 100_000, 2);
        let rules = TestRules::new();
        let config = AutorouteConfig {
            max_ripup_iterations: 3,
            ..Default::default()
        };

        // Route net 1 horizontally through y=10 on layer 0
        let cost1 = RoutingCost::new(&rules, 1, 1.0, 0.0, 2);
        let path1 = find_path(&mut grid, (0, 10, 0), (29, 10, 0), &cost1, false);
        assert!(path1.is_some(), "Net 1 should route on empty grid");

        // Build a ratsnest with net 1 (so rip-up can re-route it)
        // Pads are through-hole (layer_mask = 0b11) so reroute can use either layer
        let net1 = NetRoute {
            net_id: NetId::new(1),
            net_name: "NET1".into(),
            pads: vec![
                PadTarget {
                    position: Point::new(Nm::new(0), Nm::new(1_000_000)),
                    layer_mask: 0b11,
                    pad_size: (Nm::new(100_000), Nm::new(100_000)),
                    pin: "1".into(),
                },
                PadTarget {
                    position: Point::new(Nm::new(2_900_000), Nm::new(1_000_000)),
                    layer_mask: 0b11,
                    pad_size: (Nm::new(100_000), Nm::new(100_000)),
                    pin: "2".into(),
                },
            ],
        };
        let ratsnest = vec![net1];

        let mut routed_paths: HashMap<u32, Vec<Vec<GridNode>>> = HashMap::new();
        routed_paths.insert(1, vec![path1.unwrap()]);

        // Pad zones for net 2 (the current net being routed)
        let net2_pad_zones = vec![
            PadZone {
                cx: 15,
                cy: 0,
                radius: 2,
            },
            PadZone {
                cx: 15,
                cy: 19,
                radius: 2,
            },
        ];

        // Net 2 needs to go from (15, 0) to (15, 19) — crosses net 1
        let conn_attempt = ConnectionAttempt {
            start: (15, 0, 0),
            end: (15, 19, 0),
            any_end: false,
            net_id: 2,
            pad_zones: &net2_pad_zones,
        };
        let result = attempt_ripup_reroute(
            &mut grid,
            &conn_attempt,
            &mut routed_paths,
            &ratsnest,
            &rules,
            &config,
        );

        // The rip-up should have succeeded: removed net 1, routed net 2,
        // then re-routed net 1 (can use layer 1 to go around net 2)
        assert!(
            result.is_some(),
            "Rip-up/reroute should succeed for crossing nets"
        );

        // Net 1 should still be in routed_paths (re-routed)
        assert!(
            routed_paths.contains_key(&1),
            "Victim net 1 should be re-routed"
        );
    }

    #[test]
    fn spanning_tree_produces_n_minus_1_edges() {
        let pads: Vec<PadTarget> = (0..5)
            .map(|i| PadTarget {
                position: Point::from_mm(i as f64 * 3.0, 0.0),
                layer_mask: 1,
                pad_size: (Nm::from_mm(0.6), Nm::from_mm(0.5)),
                pin: format!("{}", i + 1),
            })
            .collect();

        let tree = build_spanning_tree(&pads);
        assert_eq!(tree.len(), 4, "5 pads should produce 4 edges");
    }

    #[test]
    fn extract_ratsnest_on_test_board() {
        // Build a minimal BoardWorld manually
        let mut world = BoardWorld::new();
        let library = FootprintLibrary::new();

        // Set up the board
        world.set_board("test".into(), (Nm::from_mm(40.0), Nm::from_mm(25.0)), 2);

        // Intern nets
        let vcc = world.intern_net("VCC");
        let gnd = world.intern_net("GND");

        // Component R1 at (10mm, 12mm) with 0402 footprint
        let mut r1_nets = NetConnections::new();
        r1_nets.add(cypcb_world::PinConnection::new("1", vcc));
        r1_nets.add(cypcb_world::PinConnection::new("2", gnd));
        world.spawn_component(
            "R1".into(),
            cypcb_world::Value::new("10k"),
            Position::from_mm(10.0, 12.0),
            Rotation::from_degrees(0.0),
            FootprintRef::new("0402"),
            r1_nets,
        );

        // Component R2 at (25mm, 12mm) with 0402 footprint
        let mut r2_nets = NetConnections::new();
        r2_nets.add(cypcb_world::PinConnection::new("1", gnd));
        r2_nets.add(cypcb_world::PinConnection::new("2", gnd));
        world.spawn_component(
            "R2".into(),
            cypcb_world::Value::new("10k"),
            Position::from_mm(25.0, 12.0),
            Rotation::from_degrees(0.0),
            FootprintRef::new("0402"),
            r2_nets,
        );

        let ratsnest = extract_ratsnest(&mut world, &library);

        // VCC has only 1 pad (R1.1) — below routing threshold, excluded
        // GND has 3 pads (R1.2, R2.1, R2.2) — should appear
        assert_eq!(ratsnest.len(), 1, "Only GND net should have 2+ pads");
        assert_eq!(ratsnest[0].net_name, "GND");
        assert_eq!(ratsnest[0].pads.len(), 3);
    }

    /// What a pad opens in the grid, worked by hand.
    ///
    /// A pad is an obstacle - the router must not cross it - and its zone is
    /// the hole in that rule, the cells a route may enter to reach it. The
    /// radius is the pad's own half-extent in cells, rounded **up**, plus the
    /// margin: too small and no route can land, too large and the router walks
    /// through copper it should have gone round. `DEFAULT_PAD_ZONE_MARGIN_CELLS`
    /// is 3 for reasons `docs/routing.md` measures; none of that was named by a
    /// test.
    #[test]
    fn a_pads_zone_is_its_own_radius_in_cells_plus_the_margin() {
        use crate::grid::make_test_grid;

        // The grid the dense fixtures use: 0.254mm to a cell.
        let grid = make_test_grid(100, 100, 254_000, 2);
        let pad = |w: f64, h: f64| PadTarget {
            position: Point::from_mm(10.0, 10.0),
            layer_mask: 1,
            pad_size: (Nm::from_mm(w), Nm::from_mm(h)),
            pin: "1".to_string(),
        };

        // An 0402: 0.6mm across its longer side, so 0.3mm of radius, which is
        // 1.18 cells and rounds up to 2. Three cells of margin puts the zone
        // at 5.
        assert_eq!(pad_to_zone(&grid, &pad(0.5, 0.6)).radius, 5);

        // Exactly one cell of radius stays one cell: 0.508mm across is
        // 0.254mm out, and rounding up must not make that 2.
        assert_eq!(
            pad_to_zone_with_margin(&grid, &pad(0.508, 0.508), 0).radius,
            1
        );

        // A pad smaller than a cell still opens one.
        assert_eq!(pad_to_zone_with_margin(&grid, &pad(0.1, 0.1), 0).radius, 1);

        // The margin is what it says: the same pad, three more cells.
        assert_eq!(
            pad_to_zone_with_margin(&grid, &pad(0.508, 0.508), 3).radius,
            4
        );

        // And the zone sits on the pad, not beside it.
        let zone = pad_to_zone(&grid, &pad(0.5, 0.6));
        let (gx, gy) = grid.nm_to_grid(Point::from_mm(10.0, 10.0));
        assert_eq!((zone.cx, zone.cy), (gx as u16, gy as u16));
    }

    #[test]
    fn a_pad_is_entered_on_a_layer_it_actually_has() {
        use crate::grid::make_test_grid;

        let grid = make_test_grid(100, 100, 254_000, 4);
        let on = |mask: u32| PadTarget {
            position: Point::from_mm(10.0, 10.0),
            layer_mask: mask,
            pad_size: (Nm::from_mm(0.5), Nm::from_mm(0.5)),
            pin: "1".to_string(),
        };

        // Top when the pad has it - a through-hole pad is entered from the
        // face the router prefers rather than from the middle of the board.
        assert_eq!(pad_to_grid_node(&grid, &on(0b1111)).2, 0);
        // A bottom-only pad is entered on the bottom.
        assert_eq!(pad_to_grid_node(&grid, &on(0b0010)).2, 1);
        // And an inner-layer-only pad on that inner layer: bit 2 is the
        // router's first inner layer, which the language calls `Inner1`.
        assert_eq!(pad_to_grid_node(&grid, &on(0b0100)).2, 2);
        // A pad on the bottom and the first inner layer is entered on the
        // bottom: the lowest layer it has, not the highest. Without a mask
        // that sets more than one bit and not bit 0, a rule reading the
        // highest gives the same answers as one reading the lowest.
        assert_eq!(pad_to_grid_node(&grid, &on(0b0110)).2, 1);
    }
}
