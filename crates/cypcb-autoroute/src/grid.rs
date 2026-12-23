//! Routing grid for discretizing the PCB board into cells.
//!
//! The [`RoutingGrid`] converts the continuous board space into a uniform grid
//! where each cell tracks per-layer occupancy. This enables A* pathfinding
//! on a discrete graph structure.
//!
//! # Coordinate System
//!
//! The grid uses the same coordinate origin as the board (top-left corner).
//! Board positions in nanometers are converted to grid indices via integer
//! division by the grid resolution.

use std::collections::HashMap;

use cypcb_core::{Nm, Point, Rect};
use cypcb_drc::rules::drills_span;
use cypcb_drc::DesignRules;
use cypcb_rules::RoutingRuleSet;
use cypcb_world::components::rotate_about_origin;
use cypcb_world::components::trace::Via;
use cypcb_world::components::{BoardEdge, KeepoutKind, ZoneOutline};
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::{BoardWorld, Layer, NetId};

/// Cell occupancy flags (bitfield).
pub const CELL_FREE: u8 = 0;
pub const CELL_PAD: u8 = 1 << 0;
pub const CELL_TRACE: u8 = 1 << 1;
/// Copper a trace covers beside its centre line.
///
/// A minimum-width trace is 0.127mm on a 0.254mm cell, so the cell next to the
/// one the search walked holds copper the grid would otherwise call free. It
/// is marked separately from `CELL_TRACE` because it can be yielded: a net
/// with nowhere else to go may route through a halo cell, where routing
/// through the centre line of another net's trace is a short.
pub const CELL_HALO: u8 = 1 << 2;
/// A keepout region: the board says nothing may enter here.
///
/// It had the same bit as `CELL_HALO` until 2026-09-17, which made every
/// keepout cell read as copper a trace merely brushes - yieldable to a net
/// with nowhere else to go, and passable on the search's second attempt.
/// A halo is a preference and a keepout is a prohibition.
pub const CELL_ZONE: u8 = 1 << 5;
pub const CELL_VIA: u8 = 1 << 3;
/// Generic obstacle (clearance bloat, board edge, etc.)
pub const CELL_OBSTACLE: u8 = 1 << 4;

/// A component as `populate_pads` reads it: where it sits, how it is turned,
/// which footprint it uses, and the net behind each of its pins.
type ComponentPlacement = (Point, f64, String, Vec<(String, u32)>);

/// Statistics about the routing grid.
#[derive(Debug, Clone, Default)]
pub struct GridStats {
    /// Grid width in cells.
    pub width: u32,
    /// Grid height in cells.
    pub height: u32,
    /// Number of routing layers.
    pub layers: u8,
    /// Total occupied cells across all layers.
    pub obstacle_cell_count: u64,
    /// Grid resolution in nanometers.
    pub resolution_nm: i64,
}

/// A discretized routing grid for the PCB board.
///
/// Each cell is a `u8` bitfield tracking what occupies that position
/// on each copper layer. The grid is indexed as `[layer][y * width + x]`.
///
/// # Grid Resolution
///
/// The default resolution is `min_clearance / 2` from the design rules,
/// typically ~63µm for JLCPCB. This ensures that clearance violations
/// are detectable at the grid level.
///
/// # Coordinate Conversion
///
/// Board coordinates (nanometers) are converted to grid indices:
/// - `grid_x = (nm_x - origin_x) / resolution`
/// - `grid_y = (nm_y - origin_y) / resolution`
///
/// The origin offset ensures the grid starts at (0,0) regardless of
/// the board's position in design space.
#[derive(Debug, Clone)]
pub struct RoutingGrid {
    /// Grid width in cells.
    width: u32,
    /// Grid height in cells.
    height: u32,
    /// Grid resolution (cell size) in nanometers.
    resolution: i64,
    /// Board origin offset in nanometers (top-left corner).
    origin_x: i64,
    /// Board origin offset in nanometers (top-left corner).
    origin_y: i64,
    /// Number of copper layers.
    layer_count: u8,
    /// How many cells one layer holds: `width * height`.
    ///
    /// The three grids below were `Vec<Vec<_>>` until 2026-08-08. Every read
    /// was two bounds checks and a pointer chase - load the layer's `Vec`,
    /// then load the cell - and the layers sat wherever the allocator put
    /// them. They are one flat allocation each now, indexed
    /// `layer * plane + y * width + x`, which is one bounds check, one load,
    /// and a board that a cache line can walk.
    plane: usize,
    /// The via drilled for a step from one routing layer to another,
    /// `via_spans[from * layer_count + to]`. Empty when the span is the step
    /// itself, as on a board of two layers.
    via_spans: Vec<(Layer, Layer)>,
    /// Occupancy, `layers[layer * plane + y * width + x]`.
    layers: Vec<u8>,
    /// Per-cell net ownership for dynamic route tracking, or `u32::MAX`.
    net_map: Vec<u32>,

    /// Which net's pad copper a cell carries, or `u32::MAX` for none.
    ///
    /// Kept apart from `net_map` because a rip-up clears that one: a pad is
    /// not ripped up, and until this existed the grid knew a cell was
    /// somebody's pad without knowing whose. That is what forced a net's pad
    /// zone to open every cell near any of its pads, sibling pins included -
    /// 109 of stm32_breakout's 118 part-to-trace faults sit in exactly those
    /// cells.
    pad_net: Vec<u32>,

    /// Which net the copper already on the board belongs to - a trace the
    /// designer drew or a via they placed - or `u32::MAX` for none.
    ///
    /// Kept apart from `net_map` for the reason `pad_net` is: a rip-up clears
    /// that one, and hand copper is not ripped up. Without it the grid marked
    /// hand copper as belonging to nobody, so its own net could not cross it
    /// either and went round its own wire - measured on a two-pad board, a
    /// detour through two vias to reach a pad the hand trace already touched.
    fixed_net: Vec<u32>,

    /// Cells where a via may not be placed, whatever else the cell holds.
    ///
    /// Apart from `layers` for the reason a flag there would be wrong: a cell
    /// flagged in `layers` is blocked to tracks too, and a rule area that
    /// forbids vias leaves tracks alone. Empty until a keepout forbids vias
    /// and not tracks, which is no board at all in most designs.
    no_via: Vec<bool>,

    /// The cells inside each piece of hand copper a pad of the ratsnest sits
    /// on, keyed by net and by the pad's own cell.
    ///
    /// The piece and the pad are one conductor, so a connection that reaches
    /// any of these cells has reached the pad. Only a cell whose centre lies
    /// in the copper is here: a route that stops on one ends on the wire, not
    /// beside it.
    hand_copper: HashMap<(u32, HandCell), Vec<HandCell>>,

    /// The holes on the board before routing - pins, slots and the designer's
    /// vias - as the path of the bit's centre and its radius, in nm. Filled
    /// only for a search that prices a via's distance from them.
    fixed_holes: Vec<([i64; 2], [i64; 2], i64)>,
}

/// A cell of hand copper as the search names it: x, y and layer.
type HandCell = (u16, u16, u8);

/// A cell two nets' hand copper both reach: nobody's to cross.
const FIXED_CONTESTED: u32 = u32::MAX - 1;

impl RoutingGrid {
    /// Build a routing grid from a board world and design rules.
    ///
    /// Iterates all pads, zones, and locked traces in the board, marking
    /// grid cells as occupied with appropriate clearance bloat.
    ///
    /// # Arguments
    ///
    /// * `world` - Board world with components, zones, and traces
    /// * `library` - Footprint library for pad geometry
    /// * `rules` - Design rules for clearance values
    /// * `resolution_nm` - Grid cell size in nanometers
    ///
    /// # Panics
    ///
    /// Returns `None` if the board has no board entity set.
    pub fn from_board(
        world: &mut BoardWorld,
        library: &FootprintLibrary,
        rules: &dyn RoutingRuleSet,
        resolution_nm: i64,
    ) -> Option<Self> {
        Self::from_board_with_pads(world, library, rules, resolution_nm, None)
    }

    /// The same, with the shape a pad blocks stated.
    ///
    /// `None` is the disc this grid has always marked: the pad's longer
    /// half-side in every direction. `Some(extra)` marks the pad's own
    /// rectangle, turned the way the part is turned, with `extra` cells of
    /// reach beyond the clearance.
    ///
    /// The disc over-blocks an oblong pad by the difference between its sides -
    /// 0.7mm on each long side of a 2.0mm by 0.6mm pad - which K011 and
    /// D-DRC-002 both say is wrong and which the checker has never done.
    /// Measured on 2026-08-28: the rectangle alone helps two fixtures and
    /// shorts two others, so what the disc is really buying is margin the cost
    /// model does not ask for, and `pad_obstacle_shape_sweep` is where that
    /// trade is measured rather than guessed.
    pub fn from_board_with_pads(
        world: &mut BoardWorld,
        library: &FootprintLibrary,
        rules: &dyn RoutingRuleSet,
        resolution_nm: i64,
        pad_rect_extra_cells: Option<u16>,
    ) -> Option<Self> {
        let _span = tracing::info_span!("grid_construction").entered();

        let (board_size, layer_stack) = world.board_info()?;

        let board_width_nm = board_size.width.raw();
        let board_height_nm = board_size.height.raw();
        let layer_count = layer_stack.count.min(32);

        // Only track copper layers for routing
        // For a 2-layer board: layers 0 (top) and 1 (bottom)
        let routing_layers = layer_count.min(32);

        let grid_w = ((board_width_nm + resolution_nm - 1) / resolution_nm) as u32;
        let grid_h = ((board_height_nm + resolution_nm - 1) / resolution_nm) as u32;

        let total_cells = grid_w as u64 * grid_h as u64;
        if total_cells > 10_000_000 {
            tracing::warn!(
                width = grid_w,
                height = grid_h,
                total_cells,
                resolution_nm,
                "Grid exceeds 10M cells — consider increasing resolution"
            );
        }

        tracing::info!(
            board_width_mm = board_width_nm as f64 / 1_000_000.0,
            board_height_mm = board_height_nm as f64 / 1_000_000.0,
            grid_width = grid_w,
            grid_height = grid_h,
            resolution_um = resolution_nm as f64 / 1_000.0,
            layers = routing_layers,
            "Grid constructed"
        );

        let cell_count = (grid_w as usize) * (grid_h as usize);
        let total = cell_count * routing_layers as usize;
        let layers_vec: Vec<u8> = vec![CELL_FREE; total];
        let pad_net: Vec<u32> = vec![u32::MAX; total];
        let fixed_net: Vec<u32> = vec![u32::MAX; total];
        let net_map: Vec<u32> = vec![u32::MAX; total];

        let mut grid = RoutingGrid {
            width: grid_w,
            height: grid_h,
            resolution: resolution_nm,
            origin_x: 0,
            origin_y: 0,
            layer_count: routing_layers,
            plane: cell_count,
            via_spans: drilled_spans(world, rules, routing_layers),
            layers: layers_vec,
            net_map,
            pad_net,
            fixed_net,
            no_via: Vec::new(),
            hand_copper: HashMap::new(),
            fixed_holes: Vec::new(),
        };

        // Bloat obstacles by the clearance *plus half a trace*, because the
        // grid tracks a route's centre line: a path node sitting exactly
        // min_clearance from a pad still has half its copper inside that gap.
        // Without the trace term, a legal-looking route lands 0.0635mm from a
        // pad that requires 0.127mm.
        let constraints = rules.board_constraints();
        let keepout_nm = constraints.min_clearance.raw() + constraints.min_trace_width.raw() / 2;
        let clearance_cells = ((keepout_nm + resolution_nm - 1) / resolution_nm) as u32;

        // Mark pads as obstacles
        grid.populate_pads(world, library, clearance_cells, pad_rect_extra_cells);

        // Mark zones as obstacles
        grid.populate_zones(world, clearance_cells);

        // The edge of the board is an obstacle too: nothing is routed off it,
        // through a cutout, or within the fab's edge clearance of it.
        if let Some(edge) = BoardEdge::of_or_size(world) {
            let edge_gap = constraints.min_edge_clearance.raw();
            grid.populate_edge(
                &edge,
                edge_gap + constraints.min_trace_width.raw() / 2,
                // The via the router places has a ring twice its drill across.
                edge_gap + constraints.min_via_drill.raw(),
            );
        }

        // Mark locked traces as obstacles
        grid.populate_locked_traces(world, clearance_cells);

        // And the vias already on the board, the same way
        grid.populate_placed_vias(world, clearance_cells);

        // And the teardrops the board holds: copper beside its tracks
        grid.populate_teardrops(world, clearance_cells);

        // And the words etched into the copper: copper of no net
        grid.populate_copper_letters(world, clearance_cells);

        Some(grid)
    }

    /// Populate pad obstacles from all components in the world.
    fn populate_pads(
        &mut self,
        world: &mut BoardWorld,
        library: &FootprintLibrary,
        clearance_cells: u32,
        pad_rect_extra_cells: Option<u16>,
    ) {
        use cypcb_world::{FootprintRef, Position, Rotation};

        // Collect component data to avoid borrow conflict
        let components: Vec<ComponentPlacement> = {
            let ecs = world.ecs_mut();
            let mut query = ecs.query::<(
                &Position,
                &Rotation,
                &FootprintRef,
                Option<&cypcb_world::components::NetConnections>,
            )>();
            query
                .iter(ecs)
                .map(|(pos, rot, fp, nets)| {
                    let pins: Vec<(String, u32)> = nets
                        .map(|n| n.iter().map(|c| (c.pin.clone(), c.net.id())).collect())
                        .unwrap_or_default();
                    (pos.0, rot.to_degrees(), fp.as_str().to_string(), pins)
                })
                .collect()
        };

        for (comp_pos, rotation_deg, fp_name, pins) in &components {
            if let Some(footprint) = library.get(fp_name) {
                for pad in &footprint.pads {
                    // Rotate pad position around component origin
                    let pad_pos = rotate_about_origin(pad.position, *rotation_deg);
                    let abs_x = comp_pos.x.raw() + pad_pos.x.raw();
                    let abs_y = comp_pos.y.raw() + pad_pos.y.raw();

                    // Determine pad radius for obstacle marking
                    let pad_radius_nm = pad.size.0.raw().max(pad.size.1.raw()) / 2;
                    let pad_radius_cells =
                        ((pad_radius_nm + self.resolution - 1) / self.resolution) as u32;

                    // A mounting hole has no copper, so the loop below would
                    // walk an empty list and the search would route a trace
                    // straight through it - and then across it on the other
                    // layer too. The drill goes through the whole board, so it
                    // blocks every layer.
                    if pad.is_non_plated() {
                        for li in 0..self.layer_count {
                            // `CELL_OBSTACLE`, not `CELL_PAD`: a pad is
                            // something a net may be let into, and there is no
                            // net that belongs in a mounting hole.
                            self.mark_obstacle_at_nm(
                                abs_x,
                                abs_y,
                                li as usize,
                                pad_radius_cells + clearance_cells,
                                CELL_OBSTACLE,
                            );
                        }
                        continue;
                    }

                    // Mark on each layer the pad has copper on. The routing
                    // index of a layer is its bit in the copper mask.
                    let copper = pad.copper_mask();
                    for li in 0..usize::from(self.layer_count) {
                        if copper & (1u32 << li) != 0 {
                            match pad_rect_extra_cells {
                                Some(extra) => self.mark_pad_rect_at_nm(
                                    abs_x,
                                    abs_y,
                                    pad.size.0.raw() / 2,
                                    pad.size.1.raw() / 2,
                                    *rotation_deg + pad.rotation.to_degrees(),
                                    li,
                                    clearance_cells + extra as u32,
                                    CELL_PAD,
                                ),
                                None => self.mark_obstacle_at_nm(
                                    abs_x,
                                    abs_y,
                                    li,
                                    pad_radius_cells + clearance_cells,
                                    CELL_PAD,
                                ),
                            }

                            // Whose pad it is, priced by `foreign_pad_penalty`
                            // (`PathFinder Pad Aware` and others); walled inside a
                            // pad zone it lost twice, see docs/routing.md.
                            if let Some((_, net)) = pins.iter().find(|(pin, _)| *pin == pad.number)
                            {
                                match pad_rect_extra_cells {
                                    Some(extra) => self.mark_pad_owner_rect_at_nm(
                                        abs_x,
                                        abs_y,
                                        pad.size.0.raw() / 2,
                                        pad.size.1.raw() / 2,
                                        *rotation_deg + pad.rotation.to_degrees(),
                                        li,
                                        clearance_cells + extra as u32,
                                        *net,
                                    ),
                                    None => self.mark_pad_owner_at_nm(
                                        abs_x,
                                        abs_y,
                                        li,
                                        pad_radius_cells + clearance_cells,
                                        *net,
                                    ),
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Populate zone obstacles from all zones in the world.
    fn populate_zones(&mut self, world: &mut BoardWorld, clearance_cells: u32) {
        let zones = world.zones();
        for (entity, zone) in &zones {
            // Copper pour zones are not obstacles for routing (they fill
            // around traces, not block them). A keepout is one for the kinds
            // it forbids: tracks block the cells to everything, vias block the
            // placing of a via alone, and pads, footprints and pour are not
            // things the router lays down.
            let tracks = world.forbids(*entity, zone, KeepoutKind::Tracks);
            let vias = world.forbids(*entity, zone, KeepoutKind::Vias);
            if !tracks && !vias {
                continue;
            }

            // Mark all cells within the zone bounds + clearance
            let min_gx = self.nm_to_grid_x(zone.bounds.min.x.raw());
            let min_gy = self.nm_to_grid_y(zone.bounds.min.y.raw());
            let max_gx = self.nm_to_grid_x(zone.bounds.max.x.raw());
            let max_gy = self.nm_to_grid_y(zone.bounds.max.y.raw());

            // Expand by clearance
            let min_gx = min_gx.saturating_sub(clearance_cells);
            let min_gy = min_gy.saturating_sub(clearance_cells);
            let max_gx = (max_gx + clearance_cells).min(self.width.saturating_sub(1));
            let max_gy = (max_gy + clearance_cells).min(self.height.saturating_sub(1));

            for layer_idx in 0..self.layer_count {
                if zone.on_layer(layer_idx) {
                    for gy in min_gy..=max_gy {
                        for gx in min_gx..=max_gx {
                            if tracks {
                                self.set_cell(gx, gy, layer_idx as usize, CELL_ZONE);
                            } else {
                                self.forbid_via_at(gx, gy, layer_idx as usize);
                            }
                        }
                    }
                }
            }
        }

        // The keepouts drawn as a polygon: the cells the outline reaches and
        // not the cells of its box.
        for (entity, zone, outline) in world.outlined_zones() {
            let tracks = world.forbids(entity, &zone, KeepoutKind::Tracks);
            let vias = world.forbids(entity, &zone, KeepoutKind::Vias);
            if !tracks && !vias {
                continue;
            }
            let cells = self.cells_meeting(&outline, clearance_cells);
            for layer_idx in 0..self.layer_count {
                if zone.on_layer(layer_idx) {
                    for &(gx, gy) in &cells {
                        if tracks {
                            self.set_cell(gx, gy, layer_idx as usize, CELL_ZONE);
                        } else {
                            self.forbid_via_at(gx, gy, layer_idx as usize);
                        }
                    }
                }
            }
        }
    }

    /// Close the cells the board edge keeps copper out of.
    ///
    /// A track is drawn along the centres of cells, so a cell is shut to it
    /// when its centre is off the board, in a cutout, or nearer an edge than
    /// `track_reach_nm`: the fab's edge clearance and half a track. A via is
    /// shut out of the cells nearer than `via_reach_nm`, which has its ring
    /// in place of half a track, so a cell can be open to a track and shut to
    /// a via. The same rule as a keepout, `CELL_ZONE` for tracks and the
    /// `no_via` map for vias, and read from the same [`BoardEdge`] the checks
    /// and the fabrication files read.
    fn populate_edge(&mut self, edge: &BoardEdge, track_reach_nm: i64, via_reach_nm: i64) {
        for (gx, gy) in self.cells_off_the_board(edge) {
            self.close_to_track(gx, gy);
            self.forbid_via_everywhere(gx, gy);
        }

        // Near an edge: every edge of the outline and of every cutout, in
        // pieces short enough that the cells of a piece's box are about the
        // cells of its band.
        let piece_nm = 64.0 * self.resolution as f64;
        for (a, b) in edge.edges() {
            let (a, b) = (
                (a.x.raw() as f64, a.y.raw() as f64),
                (b.x.raw() as f64, b.y.raw() as f64),
            );
            let length = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
            let pieces = (length / piece_nm).ceil().max(1.0) as u32;
            for k in 0..pieces {
                let (t0, t1) = (
                    f64::from(k) / f64::from(pieces),
                    f64::from(k + 1) / f64::from(pieces),
                );
                let from = (a.0 + (b.0 - a.0) * t0, a.1 + (b.1 - a.1) * t0);
                let to = (a.0 + (b.0 - a.0) * t1, a.1 + (b.1 - a.1) * t1);
                self.close_near(from, to, track_reach_nm as f64, via_reach_nm as f64);
            }
        }
    }

    /// The cells whose centre is off the board or in a cutout.
    ///
    /// A row at a time, from the spans of the row, rather than a question to
    /// every edge for every cell.
    pub fn cells_off_the_board(&self, edge: &BoardEdge) -> Vec<(u32, u32)> {
        let mut cells = Vec::new();
        for gy in 0..self.height {
            let spans = edge.spans_at(self.grid_to_nm_y(gy));
            let mut next = 0;
            for gx in 0..self.width {
                let x = self.grid_to_nm_x(gx) as f64;
                while next < spans.len() && x >= spans[next].1 {
                    next += 1;
                }
                if next < spans.len() && x >= spans[next].0 {
                    continue;
                }
                cells.push((gx, gy));
            }
        }
        cells
    }

    /// The cells the edge itself passes through: every edge of the outline and
    /// of every cutout, walked in steps of half a cell so none is skipped.
    pub fn cells_on_the_edge(&self, edge: &BoardEdge) -> Vec<(u32, u32)> {
        let step = (self.resolution as f64 / 2.0).max(1.0);
        let mut cells = Vec::new();
        for (a, b) in edge.edges() {
            let (dx, dy) = (
                (b.x.raw() - a.x.raw()) as f64,
                (b.y.raw() - a.y.raw()) as f64,
            );
            let steps = ((dx * dx + dy * dy).sqrt() / step).ceil().max(1.0) as u32;
            for k in 0..=steps {
                let t = f64::from(k) / f64::from(steps);
                let point = Point::new(
                    Nm::new(a.x.raw() + (dx * t).round() as i64),
                    Nm::new(a.y.raw() + (dy * t).round() as i64),
                );
                cells.push(self.nm_to_grid(point));
            }
        }
        cells.sort_unstable();
        cells.dedup();
        cells
    }

    /// Shut the cells within `track_reach` of a stretch of edge to tracks and
    /// the cells within `via_reach` of it to vias.
    fn close_near(&mut self, from: (f64, f64), to: (f64, f64), track_reach: f64, via_reach: f64) {
        let reach = track_reach.max(via_reach);
        let res = self.resolution as f64;
        let first =
            |low: f64, origin: i64| (((low - reach - origin as f64) / res).floor().max(0.0)) as u32;
        let last = |high: f64, origin: i64, cells: u32| {
            (((high + reach - origin as f64) / res).floor().max(0.0) as u32)
                .min(cells.saturating_sub(1))
        };
        let (min_gx, max_gx) = (
            first(from.0.min(to.0), self.origin_x),
            last(from.0.max(to.0), self.origin_x, self.width),
        );
        let (min_gy, max_gy) = (
            first(from.1.min(to.1), self.origin_y),
            last(from.1.max(to.1), self.origin_y, self.height),
        );
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let length_sq = dx * dx + dy * dy;
        for gy in min_gy..=max_gy {
            let cy = self.grid_to_nm_y(gy) as f64;
            for gx in min_gx..=max_gx {
                let cx = self.grid_to_nm_x(gx) as f64;
                let along = if length_sq == 0.0 {
                    0.0
                } else {
                    (((cx - from.0) * dx + (cy - from.1) * dy) / length_sq).clamp(0.0, 1.0)
                };
                let apart = ((cx - (from.0 + along * dx)).powi(2)
                    + (cy - (from.1 + along * dy)).powi(2))
                .sqrt();
                if apart < track_reach {
                    self.close_to_track(gx, gy);
                }
                if apart < via_reach {
                    self.forbid_via_everywhere(gx, gy);
                }
            }
        }
    }

    /// Shut a cell to tracks on every layer.
    fn close_to_track(&mut self, x: u32, y: u32) {
        for layer in 0..self.layer_count as usize {
            self.set_cell(x, y, layer, CELL_ZONE);
        }
    }

    /// Shut a cell to vias on every layer.
    fn forbid_via_everywhere(&mut self, x: u32, y: u32) {
        for layer in 0..self.layer_count as usize {
            self.forbid_via_at(x, y, layer);
        }
    }

    /// Mark a cell as one a via may not be placed in.
    fn forbid_via_at(&mut self, x: u32, y: u32, layer: usize) {
        if x >= self.width || y >= self.height || layer >= self.layer_count as usize {
            return;
        }
        if self.no_via.is_empty() {
            self.no_via = vec![false; self.layers.len()];
        }
        let idx = self.cell_index(x, y, layer);
        self.no_via[idx] = true;
    }

    /// Whether a via at this cell, spanning the routing layers in `layers`
    /// (a mask from [`via_layers`](Self::via_layers)), would sit in an area
    /// that forbids vias on any layer it passes.
    #[inline]
    pub fn via_forbidden(&self, x: u32, y: u32, layers: u32) -> bool {
        if self.no_via.is_empty() || x >= self.width || y >= self.height {
            return false;
        }
        self.layers_in(layers)
            .any(|layer| self.no_via[self.cell_index(x, y, layer as usize)])
    }

    /// Populate locked trace obstacles.
    /// Copper already on the board, whether or not it is locked.
    ///
    /// Only locked traces used to be marked, so a trace the designer drew and
    /// did not lock was invisible to the router - measured on a four-layer
    /// board where a hand trace crossed a routed one at 0.00mm. `locked` means
    /// "do not rip this up"; unlocked copper is still copper.
    fn populate_locked_traces(&mut self, world: &mut BoardWorld, clearance_cells: u32) {
        use cypcb_world::components::trace::Trace;

        // Collect trace data to avoid borrow conflict
        let traces: Vec<Trace> = {
            let ecs = world.ecs_mut();
            let mut query = ecs.query::<&Trace>();
            query.iter(ecs).cloned().collect()
        };

        for trace in &traces {
            if let Some(layer_idx) = layer_to_index(trace.layer) {
                if (layer_idx as u8) >= self.layer_count {
                    continue;
                }
                for (seg, width) in trace.strokes() {
                    let half_width_nm = width.raw() / 2;
                    let half_width_cells =
                        ((half_width_nm + self.resolution - 1) / self.resolution) as u32;
                    let radius_cells = half_width_cells + clearance_cells;

                    // Rasterize the segment by stepping along it
                    self.rasterize_segment(
                        seg.start.x.raw(),
                        seg.start.y.raw(),
                        seg.end.x.raw(),
                        seg.end.y.raw(),
                        layer_idx,
                        radius_cells,
                        CELL_TRACE,
                    );
                    self.claim_fixed_segment(
                        [seg.start.x.raw(), seg.start.y.raw()],
                        [seg.end.x.raw(), seg.end.y.raw()],
                        layer_idx,
                        radius_cells,
                        trace.net_id.map_or(FIXED_CONTESTED, |net| net.id()),
                    );
                }
            }
        }
    }

    /// Populate the teardrops: polygons of copper, owned by their track's net,
    /// that the router must keep its distance from as it does from the track.
    ///
    /// A cell is marked wherever its centre lies inside the polygon, grown by
    /// the clearance. The polygon is a few cells across, so every cell of its
    /// box is looked at.
    fn populate_teardrops(&mut self, world: &mut BoardWorld, clearance_cells: u32) {
        for (_, teardrop, net) in cypcb_world::teardrop::teardrop_copper(world) {
            let Some(layer_idx) = layer_to_index(teardrop.layer) else {
                continue;
            };
            if (layer_idx as u8) >= self.layer_count {
                continue;
            }
            let bounds = teardrop.bounds();
            let (min_x, max_x) = (
                self.nm_to_grid_x(bounds.min.x.raw()),
                self.nm_to_grid_x(bounds.max.x.raw()),
            );
            let (min_y, max_y) = (
                self.nm_to_grid_y(bounds.min.y.raw()),
                self.nm_to_grid_y(bounds.max.y.raw()),
            );
            for gy in min_y..=max_y {
                for gx in min_x..=max_x {
                    if !teardrop.contains(self.grid_to_nm(gx, gy)) {
                        continue;
                    }
                    self.mark_obstacle(gx, gy, layer_idx, clearance_cells, CELL_TRACE);
                    self.claim_fixed_disc(gx, gy, layer_idx, clearance_cells, net.id());
                }
            }
        }
    }

    /// Populate the words in copper: strokes of copper that belong to no net,
    /// marked the way a trace on no net is, so no net is routed through them.
    ///
    /// They were not marked at all, so a net with a word between its pads was
    /// routed straight through the letters and `check` failed the board the
    /// router had just made.
    fn populate_copper_letters(&mut self, world: &mut BoardWorld, clearance_cells: u32) {
        for layer_idx in 0..self.layer_count as usize {
            let letters = cypcb_world::silk_text::copper_letters(world, index_to_layer(layer_idx));
            for (start, end, width) in letters {
                let half_width_cells =
                    ((width.raw() / 2 + self.resolution - 1) / self.resolution) as u32;
                let radius_cells = half_width_cells + clearance_cells;
                self.rasterize_segment(
                    start.x.raw(),
                    start.y.raw(),
                    end.x.raw(),
                    end.y.raw(),
                    layer_idx,
                    radius_cells,
                    CELL_TRACE,
                );
                self.claim_fixed_segment(
                    [start.x.raw(), start.y.raw()],
                    [end.x.raw(), end.y.raw()],
                    layer_idx,
                    radius_cells,
                    FIXED_CONTESTED,
                );
            }
        }
    }

    /// Populate the vias already on the board: placed in a `.cypcb` trace,
    /// imported from KiCad, or dropped by a stitched pour.
    ///
    /// Only traces used to be marked, so a via the designer placed was
    /// invisible to every route. It is marked as a hand trace is - copper on
    /// every layer its hole passes, owned by its net in `fixed_net` - and its
    /// own net is served the way a trace's is, by
    /// `drop_pads_existing_copper_already_joins`.
    fn populate_placed_vias(&mut self, world: &mut BoardWorld, clearance_cells: u32) {
        let vias: Vec<Via> = {
            let ecs = world.ecs_mut();
            let mut query = ecs.query::<&Via>();
            query.iter(ecs).copied().collect()
        };

        for via in &vias {
            let half_ring_nm = via.outer_diameter.raw() / 2;
            let ring_cells = ((half_ring_nm + self.resolution - 1) / self.resolution) as u32;
            for layer in self.layers_in(self.copper_layers(via.start_layer, via.end_layer)) {
                self.mark_obstacle_at_nm(
                    via.position.x.raw(),
                    via.position.y.raw(),
                    layer as usize,
                    ring_cells + clearance_cells,
                    CELL_TRACE,
                );
                self.claim_fixed_disc(
                    self.nm_to_grid_x(via.position.x.raw()),
                    self.nm_to_grid_y(via.position.y.raw()),
                    layer as usize,
                    ring_cells + clearance_cells,
                    via.net_id.map_or(FIXED_CONTESTED, |net| net.id()),
                );
            }
        }
    }

    /// Rasterize a line segment onto the grid, marking cells within `radius_cells`.
    #[allow(clippy::too_many_arguments)]
    fn rasterize_segment(
        &mut self,
        x0_nm: i64,
        y0_nm: i64,
        x1_nm: i64,
        y1_nm: i64,
        layer: usize,
        radius_cells: u32,
        flag: u8,
    ) {
        // Step along the segment at grid resolution
        let dx = x1_nm - x0_nm;
        let dy = y1_nm - y0_nm;
        let length_nm = ((dx as f64).powi(2) + (dy as f64).powi(2)).sqrt() as i64;
        let steps = (length_nm / self.resolution).max(1);

        for i in 0..=steps {
            let t = i as f64 / steps as f64;
            let px = x0_nm + (dx as f64 * t) as i64;
            let py = y0_nm + (dy as f64 * t) as i64;

            let gx = self.nm_to_grid_x(px);
            let gy = self.nm_to_grid_y(py);

            self.mark_obstacle(gx, gy, layer, radius_cells, flag);
        }
    }

    /// Record `net` as the owner of the cells a hand segment marks, stepping
    /// along it the way `rasterize_segment` does.
    fn claim_fixed_segment(
        &mut self,
        from: [i64; 2],
        to: [i64; 2],
        layer: usize,
        radius_cells: u32,
        net: u32,
    ) {
        let dx = to[0] - from[0];
        let dy = to[1] - from[1];
        let length_nm = ((dx as f64).powi(2) + (dy as f64).powi(2)).sqrt() as i64;
        let steps = (length_nm / self.resolution).max(1);

        for i in 0..=steps {
            let t = i as f64 / steps as f64;
            let gx = self.nm_to_grid_x(from[0] + (dx as f64 * t) as i64);
            let gy = self.nm_to_grid_y(from[1] + (dy as f64 * t) as i64);
            self.claim_fixed_disc(gx, gy, layer, radius_cells, net);
        }
    }

    /// Record `net` as the owner of hand copper over the disc
    /// `mark_obstacle` covers. A cell two nets reach is nobody's.
    fn claim_fixed_disc(&mut self, cx: u32, cy: u32, layer: usize, radius_cells: u32, net: u32) {
        if layer >= self.layer_count as usize {
            return;
        }
        let r = radius_cells as i64;
        let min_x = (cx as i64 - r).max(0) as u32;
        let max_x = (cx as i64 + r).min(self.width as i64 - 1) as u32;
        let min_y = (cy as i64 - r).max(0) as u32;
        let max_y = (cy as i64 + r).min(self.height as i64 - 1) as u32;

        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let (ddx, ddy) = (x as i64 - cx as i64, y as i64 - cy as i64);
                if ddx * ddx + ddy * ddy > r * r {
                    continue;
                }
                let idx = self.cell_index(x, y, layer);
                let owner = &mut self.fixed_net[idx];
                if *owner == u32::MAX {
                    *owner = net;
                } else if *owner != net {
                    *owner = FIXED_CONTESTED;
                }
            }
        }
    }

    /// The net of the copper already on the board in this cell, if any.
    ///
    /// Copper of no net, or of two nets in one cell, answers with a value no
    /// net carries, so it is foreign to every net.
    #[inline]
    pub fn fixed_owner(&self, x: u32, y: u32, layer: usize) -> Option<u32> {
        if x >= self.width || y >= self.height || layer >= self.layer_count as usize {
            return None;
        }
        let owner = self.fixed_net[self.cell_index(x, y, layer)];
        (owner != u32::MAX).then_some(owner)
    }

    /// Whether this cell is blocked only by copper already on the board that
    /// belongs to `net_id`.
    ///
    /// A net may run over its own hand trace: it is the same conductor. It may
    /// not use that to get past anything else in the cell - a pad, a zone,
    /// another net's route or another net's hand copper.
    #[inline]
    pub fn is_own_fixed_copper(&self, x: u32, y: u32, layer: usize, net_id: u32) -> bool {
        if x >= self.width || y >= self.height || layer >= self.layer_count as usize {
            return false;
        }
        let idx = self.cell_index(x, y, layer);
        let routed = self.net_map[idx];
        self.fixed_net[idx] == net_id
            && (routed == u32::MAX || routed == net_id)
            && self.layers[idx] & !(CELL_TRACE | CELL_HALO) == 0
    }

    /// The cells whose centre lies inside a segment `reach_nm` wide on each
    /// side of its centre line, on `layer`.
    ///
    /// Whose else copper a cell is near does not matter here: these are where
    /// a search stands, not where it steps, and every step out of one is
    /// judged by the rules any step is.
    fn copper_cells_within(
        &self,
        from: Point,
        to: Point,
        reach_nm: i64,
        layer: usize,
    ) -> Vec<(u16, u16, u8)> {
        if layer >= self.layer_count as usize {
            return Vec::new();
        }
        let (x0, y0) = (from.x.raw() as f64, from.y.raw() as f64);
        let (dx, dy) = (to.x.raw() as f64 - x0, to.y.raw() as f64 - y0);
        let length_sq = dx * dx + dy * dy;
        let reach = reach_nm as f64;
        let min_x = self.nm_to_grid_x(from.x.raw().min(to.x.raw()) - reach_nm);
        let max_x = self.nm_to_grid_x(from.x.raw().max(to.x.raw()) + reach_nm);
        let min_y = self.nm_to_grid_y(from.y.raw().min(to.y.raw()) - reach_nm);
        let max_y = self.nm_to_grid_y(from.y.raw().max(to.y.raw()) + reach_nm);

        let mut cells = Vec::new();
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let (px, py) = (
                    self.grid_to_nm_x(x) as f64 - x0,
                    self.grid_to_nm_y(y) as f64 - y0,
                );
                let t = if length_sq > 0.0 {
                    ((px * dx + py * dy) / length_sq).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let (ex, ey) = (px - t * dx, py - t * dy);
                if ex * ex + ey * ey > reach * reach {
                    continue;
                }
                cells.push((x as u16, y as u16, layer as u8));
            }
        }
        cells
    }

    /// The cells inside a hand segment's copper: `half_width_nm` either side
    /// of its centre line.
    pub fn copper_cells_of_segment(
        &self,
        from: Point,
        to: Point,
        half_width_nm: i64,
        layer: usize,
    ) -> Vec<(u16, u16, u8)> {
        self.copper_cells_within(from, to, half_width_nm, layer)
    }

    /// The cells inside a placed via's ring, on every layer its hole passes.
    pub fn copper_cells_of_via(&self, via: &Via) -> Vec<(u16, u16, u8)> {
        self.layers_in(self.copper_layers(via.start_layer, via.end_layer))
            .flat_map(|layer| {
                self.copper_cells_within(
                    via.position,
                    via.position,
                    via.outer_diameter.raw() / 2,
                    layer as usize,
                )
            })
            .collect()
    }

    /// Record the hand copper the pad at `pad` sits on, for its net.
    pub fn set_hand_copper(
        &mut self,
        net: u32,
        pad: (u16, u16, u8),
        mut cells: Vec<(u16, u16, u8)>,
    ) {
        cells.sort_unstable();
        cells.dedup();
        if !cells.is_empty() {
            self.hand_copper.insert((net, pad), cells);
        }
    }

    /// Record the holes on the board before routing.
    pub fn set_fixed_holes(&mut self, holes: Vec<([i64; 2], [i64; 2], i64)>) {
        self.fixed_holes = holes;
    }

    /// The holes on the board before routing, if anybody recorded them.
    pub fn fixed_holes(&self) -> &[([i64; 2], [i64; 2], i64)] {
        &self.fixed_holes
    }

    /// The hand copper the pad at `pad` sits on, sorted, or nothing.
    pub fn hand_copper(&self, net: u32, pad: (u16, u16, u8)) -> &[(u16, u16, u8)] {
        self.hand_copper
            .get(&(net, pad))
            .map_or(&[], |cells| cells.as_slice())
    }

    // ========================================================================
    // Coordinate conversion
    // ========================================================================

    /// Convert a nanometer X coordinate to a grid X index.
    #[inline]
    pub fn nm_to_grid_x(&self, nm: i64) -> u32 {
        let adjusted = nm - self.origin_x;
        if adjusted < 0 {
            0
        } else {
            ((adjusted / self.resolution) as u32).min(self.width.saturating_sub(1))
        }
    }

    /// Convert a nanometer Y coordinate to a grid Y index.
    #[inline]
    pub fn nm_to_grid_y(&self, nm: i64) -> u32 {
        let adjusted = nm - self.origin_y;
        if adjusted < 0 {
            0
        } else {
            ((adjusted / self.resolution) as u32).min(self.height.saturating_sub(1))
        }
    }

    /// Convert a grid X index back to nanometers (center of cell).
    #[inline]
    pub fn grid_to_nm_x(&self, gx: u32) -> i64 {
        self.origin_x + (gx as i64) * self.resolution + self.resolution / 2
    }

    /// The cells that a polygon zone reaches, grown by `grow` cells each way.
    ///
    /// A cell is the half-open square it covers, and one is chosen when that
    /// square - taken `grow` cells wider on every side - shares a point with the
    /// outline. A notch of a concave outline stays free beyond `grow` cells from
    /// its edges, which the cells of the outline's box would not.
    pub fn cells_meeting(&self, outline: &ZoneOutline, grow: u32) -> Vec<(u32, u32)> {
        let bounds = outline.bounds();
        let first_x = self.nm_to_grid_x(bounds.min.x.raw()).saturating_sub(grow);
        let first_y = self.nm_to_grid_y(bounds.min.y.raw()).saturating_sub(grow);
        let last_x =
            (self.nm_to_grid_x(bounds.max.x.raw()) + grow).min(self.width.saturating_sub(1));
        let last_y =
            (self.nm_to_grid_y(bounds.max.y.raw()) + grow).min(self.height.saturating_sub(1));
        let reach = i64::from(grow) * self.resolution;
        let mut cells = Vec::new();
        for gy in first_y..=last_y {
            for gx in first_x..=last_x {
                let x0 = self.origin_x + i64::from(gx) * self.resolution;
                let y0 = self.origin_y + i64::from(gy) * self.resolution;
                let square = Rect::new(
                    Point::new(Nm::new(x0 - reach), Nm::new(y0 - reach)),
                    Point::new(
                        Nm::new(x0 + self.resolution - 1 + reach),
                        Nm::new(y0 + self.resolution - 1 + reach),
                    ),
                );
                if outline.meets(square) {
                    cells.push((gx, gy));
                }
            }
        }
        cells
    }

    /// Convert a grid Y index back to nanometers (center of cell).
    #[inline]
    pub fn grid_to_nm_y(&self, gy: u32) -> i64 {
        self.origin_y + (gy as i64) * self.resolution + self.resolution / 2
    }

    /// Convert a nanometer position to grid coordinates.
    #[inline]
    pub fn nm_to_grid(&self, pos: Point) -> (u32, u32) {
        (
            self.nm_to_grid_x(pos.x.raw()),
            self.nm_to_grid_y(pos.y.raw()),
        )
    }

    /// Convert grid coordinates to a nanometer position (center of cell).
    #[inline]
    pub fn grid_to_nm(&self, gx: u32, gy: u32) -> Point {
        Point::new(
            Nm::new(self.grid_to_nm_x(gx)),
            Nm::new(self.grid_to_nm_y(gy)),
        )
    }

    // ========================================================================
    // Cell access
    // ========================================================================

    /// The index of a cell whose coordinates have already been checked.
    ///
    /// Every caller of this checks `x`, `y` and `layer` against the grid's
    /// own bounds first, which is what makes the unchecked reads below sound.
    #[inline]
    fn cell_index(&self, x: u32, y: u32, layer: usize) -> usize {
        let idx = layer * self.plane + (y as usize) * (self.width as usize) + (x as usize);
        debug_assert!(
            idx < self.layers.len(),
            "cell_index called without checking bounds: {x},{y} layer {layer}"
        );
        idx
    }

    /// The occupancy flags of a cell, or every flag set for one that is not
    /// on the board.
    ///
    /// `u8::MAX` off the board is what lets the three readers below drop their
    /// own bounds check: it is not `CELL_FREE`, it is not `CELL_HALO`, and it
    /// is not `CELL_FREE` with the halo bit cleared, so each of them answers
    /// exactly what it answered when it checked the bounds itself.
    ///
    /// The search reads this once per neighbour, eight to eleven times per
    /// node expansion, millions of times per board. The bounds are checked
    /// here, once, in a form the compiler can see; the read itself is
    /// unchecked because the check above has already proved it.
    #[inline]
    fn occupancy(&self, x: u32, y: u32, layer: usize) -> u8 {
        if x >= self.width || y >= self.height || layer >= self.layer_count as usize {
            // Off the board reads as occupied: nothing may route there.
            return u8::MAX;
        }
        let idx = self.cell_index(x, y, layer);
        // SAFETY: x < width, y < height and layer < layer_count are all just
        // checked, so `layer * plane + y * width + x` is inside the map.
        unsafe { *self.layers.get_unchecked(idx) }
    }

    /// Check if a cell is free (no obstacles) on the given layer.
    #[inline]
    pub fn is_free(&self, x: u32, y: u32, layer: usize) -> bool {
        self.occupancy(x, y, layer) == CELL_FREE
    }

    /// Whether a cell is free once the copper a trace merely brushes is
    /// ignored.
    ///
    /// A net that finds no path at all is worse than a net that runs close to
    /// another: an abandoned connection is a board that does not work, and a
    /// tight gap is a violation the checker will name. This is the second
    /// attempt's test, never the first.
    #[inline]
    pub fn is_free_ignoring_halo(&self, x: u32, y: u32, layer: usize) -> bool {
        self.occupancy(x, y, layer) & !CELL_HALO == CELL_FREE
    }

    /// Whether this cell holds only the copper a neighbouring trace brushes.
    #[inline]
    pub fn is_halo_only(&self, x: u32, y: u32, layer: usize) -> bool {
        self.occupancy(x, y, layer) == CELL_HALO
    }

    /// Get the occupancy flags for a cell.
    #[inline]
    pub fn cell(&self, x: u32, y: u32, layer: usize) -> u8 {
        if x >= self.width || y >= self.height || layer >= self.layer_count as usize {
            return u8::MAX; // Out of bounds = fully blocked
        }
        let idx = (y as usize) * (self.width as usize) + (x as usize);
        self.layers[layer * self.plane + idx]
    }

    /// Set an occupancy flag on a cell.
    #[inline]
    fn set_cell(&mut self, x: u32, y: u32, layer: usize, flag: u8) {
        if x >= self.width || y >= self.height || layer >= self.layer_count as usize {
            return;
        }
        let idx = (y as usize) * (self.width as usize) + (x as usize);
        self.layers[layer * self.plane + idx] |= flag;
    }

    /// Mark a circular area around (cx, cy) as occupied on the given layer.
    pub fn mark_obstacle(&mut self, cx: u32, cy: u32, layer: usize, radius_cells: u32, flag: u8) {
        if layer >= self.layer_count as usize {
            return;
        }

        let r = radius_cells as i64;
        let r_sq = r * r;

        let min_x = (cx as i64 - r).max(0) as u32;
        let max_x = (cx as i64 + r).min(self.width as i64 - 1) as u32;
        let min_y = (cy as i64 - r).max(0) as u32;
        let max_y = (cy as i64 + r).min(self.height as i64 - 1) as u32;

        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let dx = x as i64 - cx as i64;
                let dy = y as i64 - cy as i64;
                if dx * dx + dy * dy <= r_sq {
                    self.set_cell(x, y, layer, flag);
                }
            }
        }
    }

    /// The cells a pad's own rectangle covers, turned the way the part is.
    ///
    /// A cell is covered when its centre is inside the rectangle measured in
    /// the pad's own frame, which is the test `ClearanceRule` makes.
    fn pad_rect_cells(
        &self,
        nm_x: i64,
        nm_y: i64,
        half_w: i64,
        half_h: i64,
        rotation_deg: f64,
        reach_cells: u32,
    ) -> Vec<(u32, u32)> {
        let reach_nm = reach_cells as i64 * self.resolution;
        let reach_x = half_w + reach_nm;
        let reach_y = half_h + reach_nm;
        let turn = rotation_deg.to_radians();
        let (sin, cos) = turn.sin_cos();
        // The rotated rectangle's own bounding box, so the scan covers it at
        // any angle.
        let span_x = (reach_x as f64 * cos.abs() + reach_y as f64 * sin.abs()).ceil() as i64;
        let span_y = (reach_x as f64 * sin.abs() + reach_y as f64 * cos.abs()).ceil() as i64;

        let min_x = self.nm_to_grid_x(nm_x - span_x);
        let max_x = self.nm_to_grid_x(nm_x + span_x);
        let min_y = self.nm_to_grid_y(nm_y - span_y);
        let max_y = self.nm_to_grid_y(nm_y + span_y);

        let mut cells = Vec::new();
        for gy in min_y..=max_y {
            for gx in min_x..=max_x {
                let dx = (self.grid_to_nm_x(gx) - nm_x) as f64;
                let dy = (self.grid_to_nm_y(gy) - nm_y) as f64;
                let local_x = dx * cos + dy * sin;
                let local_y = -dx * sin + dy * cos;
                if local_x.abs() <= reach_x as f64 && local_y.abs() <= reach_y as f64 {
                    cells.push((gx, gy));
                }
            }
        }
        cells
    }

    /// Mark a pad as its own rectangle on one layer.
    #[allow(clippy::too_many_arguments)]
    fn mark_pad_rect_at_nm(
        &mut self,
        nm_x: i64,
        nm_y: i64,
        half_w: i64,
        half_h: i64,
        rotation_deg: f64,
        layer: usize,
        reach_cells: u32,
        flag: u8,
    ) {
        if layer >= self.layer_count as usize {
            return;
        }
        for (x, y) in self.pad_rect_cells(nm_x, nm_y, half_w, half_h, rotation_deg, reach_cells) {
            self.set_cell(x, y, layer, flag);
        }
    }

    /// Record which net a pad's copper belongs to, over its own rectangle.
    #[allow(clippy::too_many_arguments)]
    fn mark_pad_owner_rect_at_nm(
        &mut self,
        nm_x: i64,
        nm_y: i64,
        half_w: i64,
        half_h: i64,
        rotation_deg: f64,
        layer: usize,
        reach_cells: u32,
        net: u32,
    ) {
        if layer >= self.layer_count as usize {
            return;
        }
        for (x, y) in self.pad_rect_cells(nm_x, nm_y, half_w, half_h, rotation_deg, reach_cells) {
            let idx = layer * self.plane + y as usize * self.width as usize + x as usize;
            if self.pad_net[idx] == u32::MAX {
                self.pad_net[idx] = net;
            }
        }
    }

    /// Mark obstacle given absolute nanometer coordinates.
    fn mark_obstacle_at_nm(
        &mut self,
        nm_x: i64,
        nm_y: i64,
        layer: usize,
        radius_cells: u32,
        flag: u8,
    ) {
        let gx = self.nm_to_grid_x(nm_x);
        let gy = self.nm_to_grid_y(nm_y);
        self.mark_obstacle(gx, gy, layer, radius_cells, flag);
    }

    /// Record which net a pad's copper belongs to, over the same disc the
    /// obstacle marking covers.
    ///
    /// A cell already claimed by another net's pad keeps its first owner: two
    /// pads of different nets whose clearances overlap is a placement fault,
    /// and the router should treat that copper as foreign either way.
    fn mark_pad_owner_at_nm(&mut self, nm_x: i64, nm_y: i64, layer: usize, radius: u32, net: u32) {
        let cx = self.nm_to_grid_x(nm_x) as i64;
        let cy = self.nm_to_grid_y(nm_y) as i64;
        let r = radius as i64;

        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy > r * r {
                    continue;
                }
                let (x, y) = (cx + dx, cy + dy);
                if x < 0 || y < 0 || x >= self.width as i64 || y >= self.height as i64 {
                    continue;
                }
                if layer >= self.layer_count as usize {
                    continue;
                }
                let idx = y as usize * self.width as usize + x as usize;
                if self.pad_net[layer * self.plane + idx] == u32::MAX {
                    self.pad_net[layer * self.plane + idx] = net;
                }
            }
        }
    }

    /// Which net's pad copper this cell carries, if any.
    pub fn pad_owner(&self, x: u32, y: u32, layer: usize) -> Option<u32> {
        if x >= self.width || y >= self.height || layer >= self.layer_count as usize {
            return None;
        }
        let idx = self.cell_index(x, y, layer);
        // SAFETY: as `net_at`, and the same guard three lines up.
        match unsafe { *self.pad_net.get_unchecked(idx) } {
            u32::MAX => None,
            net => Some(net),
        }
    }

    /// Claim a cell's pad copper for `net`, for a test that needs a pad on a
    /// grid it built by hand.
    #[cfg(test)]
    pub(crate) fn set_pad_owner(&mut self, x: u32, y: u32, layer: usize, net: u32) {
        let idx = layer * self.plane + y as usize * self.width as usize + x as usize;
        self.pad_net[idx] = net;
    }

    /// Lay hand copper of `net` in one cell, as a trace the file carries
    /// would, for a test that builds its grid by hand.
    #[cfg(test)]
    pub(crate) fn set_fixed_copper(&mut self, x: u32, y: u32, layer: usize, net: u32) {
        self.mark_obstacle(x, y, layer, 0, CELL_TRACE);
        self.claim_fixed_disc(x, y, layer, 0, net);
    }

    /// Mark cells along a route for a specific net.
    pub fn mark_route(&mut self, x: u32, y: u32, layer: usize, net_id: u32) {
        if x >= self.width || y >= self.height || layer >= self.layer_count as usize {
            return;
        }
        let idx = (y as usize) * (self.width as usize) + (x as usize);
        self.layers[layer * self.plane + idx] |= CELL_TRACE;
        self.net_map[layer * self.plane + idx] = net_id;
    }

    /// Reserve the copper a routed path actually occupies.
    ///
    /// `mark_route` marks a single cell per path node, but a trace is wider
    /// than one cell: at the default resolution of `min_clearance / 2` a
    /// minimum-width trace covers two, and the neighbouring net takes the
    /// other one legitimately. That is where the 0.00mm clearance violations
    /// come from - the grid never knew the copper was there.
    ///
    /// Marks every cell within `radius` of each node, skipping cells another
    /// net already owns (rip-up decides who yields, not this). Returns the
    /// cells it marked so the caller can record them for congestion accounting
    /// and clear them on rip-up.
    pub fn mark_route_footprint(
        &mut self,
        path: &[(u16, u16, u8)],
        net_id: u32,
        radius: u32,
    ) -> Vec<(u32, u32, u8)> {
        let mut marked = Vec::with_capacity(path.len() * ((2 * radius as usize + 1).pow(2)));

        for &(nx, ny, nl) in path {
            let layer = nl as usize;
            if layer >= self.layer_count as usize {
                continue;
            }
            let min_x = (nx as u32).saturating_sub(radius);
            let max_x = (nx as u32 + radius).min(self.width.saturating_sub(1));
            let min_y = (ny as u32).saturating_sub(radius);
            let max_y = (ny as u32 + radius).min(self.height.saturating_sub(1));

            for cy in min_y..=max_y {
                for cx in min_x..=max_x {
                    let idx = (cy as usize) * (self.width as usize) + (cx as usize);
                    let owner = self.net_map[layer * self.plane + idx];
                    if owner != u32::MAX && owner != net_id {
                        continue; // Another net's copper - leave it alone
                    }
                    let on_path = cx == nx as u32 && cy == ny as u32;
                    let fixed = self.fixed_net[layer * self.plane + idx];
                    if !on_path && fixed != u32::MAX && fixed != net_id {
                        // Copper the board already carries, and not this net's.
                        // Owning the cell would let the net through it.
                        continue;
                    }
                    let flag = if on_path { CELL_TRACE } else { CELL_HALO };
                    self.layers[layer * self.plane + idx] |= flag;
                    self.net_map[layer * self.plane + idx] = net_id;
                    marked.push((cx, cy, nl));
                }
            }
        }

        marked.sort_unstable();
        marked.dedup();
        marked
    }

    /// Every routing layer a via between `from` and `to` has copper on, one
    /// bit per routing index.
    ///
    /// The search changes layer in one step, from any layer to any other, and
    /// routing indices are not in stack order: `BottomCopper` is 1 and the
    /// inner layers come after it. Which layers the hole passes is
    /// [`Via::copper_mask`]'s answer, the one the checks and the exports read.
    /// Until 2026-09-24 the router marked a via's ring on the two layers it
    /// joins and nothing between, so a route on an inner layer could run
    /// through the barrel of a via that passed it.
    pub fn via_layers(&self, from: u8, to: u8) -> u32 {
        let (start, end) = self.via_span(from, to);
        self.copper_layers(start, end)
    }

    /// The layers a via is drilled between to take a route from one routing
    /// layer to another: the shortest span the build drills that has both.
    ///
    /// Until 2026-12-19 it was the two layers of the step, whatever the rules
    /// said of blind vias, and `check` refused 128 vias the router had drawn on
    /// 6 of 102 boards.
    pub fn via_span(&self, from: u8, to: u8) -> (Layer, Layer) {
        self.via_spans
            .get(from as usize * self.layer_count as usize + to as usize)
            .copied()
            .unwrap_or_else(|| (index_to_layer(from as usize), index_to_layer(to as usize)))
    }

    /// Every routing layer a hole between these two has copper on, one bit per
    /// routing index.
    fn copper_layers(&self, start: Layer, end: Layer) -> u32 {
        let mut via = Via::new(Point::from_mm(0.0, 0.0), NetId::new(0));
        via.start_layer = start;
        via.end_layer = end;
        let copper = via.copper_mask();
        (0..self.layer_count)
            .filter(|&index| copper & index_to_layer(index as usize).to_copper_mask() != 0)
            .fold(0, |mask, index| mask | 1 << index)
    }

    /// The routing layers named by a mask from [`via_layers`](Self::via_layers).
    pub fn layers_in(&self, mask: u32) -> impl Iterator<Item = u8> {
        (0..self.layer_count).filter(move |&index| mask >> index & 1 == 1)
    }

    /// The cells a via's copper covers on every layer it passes.
    ///
    /// A path marks one cell where it changes layer, but a via's ring is far
    /// bigger than a cell - 0.554mm against 0.0635mm for JLCPCB, about nine
    /// cells across. Handing these cells to the congestion map lets other nets
    /// see the ring and price it, without blocking the board outright.
    pub fn via_footprint_cells(
        &self,
        x: u32,
        y: u32,
        layers: (u8, u8),
        radius: u32,
    ) -> Vec<(u32, u32, u8)> {
        let mut marked = Vec::new();
        let r = radius as i64;
        let r_sq = r * r;

        for layer in self.layers_in(self.via_layers(layers.0, layers.1)) {
            let min_x = (x as i64 - r).max(0) as u32;
            let max_x = ((x as i64 + r) as u32).min(self.width.saturating_sub(1));
            let min_y = (y as i64 - r).max(0) as u32;
            let max_y = ((y as i64 + r) as u32).min(self.height.saturating_sub(1));

            for cy in min_y..=max_y {
                let dy = cy as i64 - y as i64;
                for cx in min_x..=max_x {
                    let dx = cx as i64 - x as i64;
                    if dx * dx + dy * dy > r_sq {
                        continue; // Outside the ring
                    }
                    marked.push((cx, cy, layer));
                }
            }
        }

        marked.sort_unstable();
        marked.dedup();
        marked
    }

    /// Clear a known set of cells belonging to a net (for rip-up).
    ///
    /// Equivalent to [`clear_route`](RoutingGrid::clear_route) when the caller
    /// already knows which cells the net occupies, but costs `cells.len()` steps
    /// instead of a full `width * height * layers` scan.
    ///
    /// Cells the net no longer owns are left alone - during negotiated congestion
    /// another net may have taken them over, and its trace must survive.
    pub fn clear_cells(&mut self, cells: &[(u32, u32, u8)], net_id: u32) {
        for &(x, y, layer) in cells {
            let layer = layer as usize;
            if x >= self.width || y >= self.height || layer >= self.layer_count as usize {
                continue;
            }
            let idx = (y as usize) * (self.width as usize) + (x as usize);
            if self.net_map[layer * self.plane + idx] == net_id {
                self.take_up(layer * self.plane + idx);
            }
        }
    }

    /// Clear all cells belonging to a specific net (for rip-up).
    pub fn clear_route(&mut self, net_id: u32) {
        for layer in 0..self.layer_count as usize {
            let w = self.width as usize;
            let h = self.height as usize;
            for idx in 0..(w * h) {
                if self.net_map[layer * self.plane + idx] == net_id {
                    self.take_up(layer * self.plane + idx);
                }
            }
        }
    }

    /// Take a route off one cell and leave what was there before it.
    ///
    /// A route's flag is the flag the board's own copper is marked with. Until
    /// 2026-12-19 both went, so the first rip-up beside a via from the file
    /// opened the via to every net after it.
    fn take_up(&mut self, cell: usize) {
        self.net_map[cell] = u32::MAX;
        self.layers[cell] &= !(CELL_TRACE | CELL_HALO);
        if self.fixed_net[cell] != u32::MAX {
            self.layers[cell] |= CELL_TRACE;
        }
    }

    // ========================================================================
    // Statistics
    // ========================================================================

    /// Get grid dimensions and obstacle statistics.
    pub fn stats(&self) -> GridStats {
        let obstacle_count = self.layers.iter().filter(|&&c| c != CELL_FREE).count() as u64;

        GridStats {
            width: self.width,
            height: self.height,
            layers: self.layer_count,
            obstacle_cell_count: obstacle_count,
            resolution_nm: self.resolution,
        }
    }

    /// Grid width in cells.
    #[inline]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Grid height in cells.
    #[inline]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Number of routing layers.
    #[inline]
    pub fn layer_count(&self) -> u8 {
        self.layer_count
    }

    /// Grid resolution in nanometers.
    #[inline]
    pub fn resolution(&self) -> i64 {
        self.resolution
    }

    /// Get the net ID that owns a cell, or `None` if unowned.
    #[inline]
    pub fn net_at(&self, x: u32, y: u32, layer: usize) -> Option<u32> {
        if x >= self.width || y >= self.height || layer >= self.layer_count as usize {
            return None;
        }
        let idx = self.cell_index(x, y, layer);
        // SAFETY: the guard above proved x, y and layer are in range, so the
        // index is inside the map. `debug_assert!` in `cell_index` keeps that
        // proof honest in a debug build.
        let net = unsafe { *self.net_map.get_unchecked(idx) };
        if net == u32::MAX {
            None
        } else {
            Some(net)
        }
    }
}

// ============================================================================
// Helpers
// ============================================================================

/// Convert a `Layer` enum to a routing layer index (0-based).
///
/// Returns `None` for non-copper layers.
pub fn layer_to_index(layer: Layer) -> Option<usize> {
    match layer {
        Layer::TopCopper => Some(0),
        Layer::BottomCopper => Some(1),
        Layer::Inner(n) => Some(2 + n as usize),
        _ => None,
    }
}

/// Convert a routing layer index back to a `Layer` enum.
pub fn index_to_layer(index: usize) -> Layer {
    match index {
        0 => Layer::TopCopper,
        1 => Layer::BottomCopper,
        n => Layer::Inner((n - 2) as u8),
    }
}

/// For each step between two routing layers, the via a build drills for it:
/// the shortest span holding both that [`drills_span`] allows, the upper one of
/// two equals. A build that drills none of them gets the through hole.
pub(crate) fn drilled_spans(
    world: &BoardWorld,
    rules: &dyn RoutingRuleSet,
    layer_count: u8,
) -> Vec<(Layer, Layer)> {
    if layer_count < 3 {
        return Vec::new();
    }
    let rules = DesignRules::from_constraints(rules.board_constraints());
    let pairs = world
        .stackup()
        .map(|stackup| stackup.drill_pairs.clone())
        .unwrap_or_default();
    let count = layer_count as usize;
    // Where a routing layer lies in the stack, and what lies there.
    let depth = |index: usize| match index {
        0 => 0,
        1 => count - 1,
        n => n - 1,
    };
    let at = |depth: usize| match depth {
        0 => Layer::TopCopper,
        d if d == count - 1 => Layer::BottomCopper,
        d => Layer::Inner((d - 1) as u8),
    };
    let drilled = |upper: usize, lower: usize| {
        (0..=upper)
            .flat_map(|start| (lower..count).map(move |end| (start, end)))
            .filter(|&(start, end)| drills_span((at(start), at(end)), count, &rules, &pairs))
            .min_by_key(|&(start, end)| (end - start, start))
            .unwrap_or((0, count - 1))
    };
    (0..count * count)
        .map(|step| (depth(step / count), depth(step % count)))
        .map(|(from, to)| {
            let (start, end) = drilled(from.min(to), from.max(to));
            if from <= to {
                (at(start), at(end))
            } else {
                (at(end), at(start))
            }
        })
        .collect()
}

/// Create a minimal grid for unit testing (no board needed).
pub fn make_test_grid(width: u32, height: u32, resolution_nm: i64, layers: u8) -> RoutingGrid {
    let cell_count = (width as usize) * (height as usize);
    let total = cell_count * layers as usize;
    RoutingGrid {
        width,
        height,
        resolution: resolution_nm,
        origin_x: 0,
        origin_y: 0,
        layer_count: layers,
        plane: cell_count,
        via_spans: Vec::new(),
        layers: vec![CELL_FREE; total],
        net_map: vec![u32::MAX; total],
        pad_net: vec![u32::MAX; total],
        fixed_net: vec![u32::MAX; total],
        no_via: Vec::new(),
        hand_copper: HashMap::new(),
        fixed_holes: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cypcb_core::Point;

    /// The module already has one of these; this shadowed it with a copy that
    /// had to be edited in step whenever the grid's shape changed.
    fn make_test_grid(width: u32, height: u32, resolution_nm: i64, layers: u8) -> RoutingGrid {
        super::make_test_grid(width, height, resolution_nm, layers)
    }

    #[test]
    fn a_net_may_cross_only_its_own_hand_copper() {
        let mut grid = make_test_grid(20, 20, 100_000, 2);
        grid.mark_obstacle(5, 5, 0, 2, CELL_TRACE);
        grid.claim_fixed_disc(5, 5, 0, 2, 7);

        assert!(grid.is_own_fixed_copper(5, 5, 0, 7), "its own wire");
        assert!(!grid.is_own_fixed_copper(5, 5, 0, 8), "another net's wire");
        assert!(!grid.is_own_fixed_copper(5, 5, 1, 7), "the other layer");
        assert!(
            !grid.is_own_fixed_copper(15, 15, 0, 7),
            "a free cell is not hand copper"
        );

        // Hand copper does not open what else is in the cell.
        grid.set_cell(6, 5, 0, CELL_PAD);
        assert!(
            !grid.is_own_fixed_copper(6, 5, 0, 7),
            "a pad under the wire"
        );
        grid.mark_route(4, 5, 0, 8);
        assert!(
            !grid.is_own_fixed_copper(4, 5, 0, 7),
            "another net routed there"
        );

        // Two nets' hand copper reaching one cell: neither crosses it.
        grid.claim_fixed_disc(5, 7, 0, 0, 8);
        assert!(
            !grid.is_own_fixed_copper(5, 7, 0, 7),
            "contested, first net"
        );
        assert!(
            !grid.is_own_fixed_copper(5, 7, 0, 8),
            "contested, second net"
        );
    }

    #[test]
    fn clear_cells_frees_every_cell_of_the_net() {
        let mut grid = make_test_grid(10, 10, 63_500, 2);
        let cells: Vec<(u32, u32, u8)> = (0..5).map(|x| (x, 3, 0)).collect();
        for &(x, y, layer) in &cells {
            grid.mark_route(x, y, layer as usize, 7);
        }
        assert!(!grid.is_free(2, 3, 0));

        grid.clear_cells(&cells, 7);

        for &(x, y, layer) in &cells {
            assert!(
                grid.is_free(x, y, layer as usize),
                "cell ({x},{y}) must not stay blocked after rip-up"
            );
            assert_eq!(grid.net_at(x, y, layer as usize), None);
        }
    }

    #[test]
    fn clear_cells_leaves_cells_taken_over_by_another_net() {
        let mut grid = make_test_grid(10, 10, 63_500, 2);
        grid.mark_route(1, 1, 0, 7);
        grid.mark_route(2, 1, 0, 7);
        // Net 9 negotiated cell (2,1) away from net 7.
        grid.mark_route(2, 1, 0, 9);

        grid.clear_cells(&[(1, 1, 0), (2, 1, 0)], 7);

        assert!(grid.is_free(1, 1, 0), "net 7's own cell is released");
        assert_eq!(grid.net_at(2, 1, 0), Some(9), "net 9 keeps its cell");
        assert!(!grid.is_free(2, 1, 0));
    }

    /// A via of net 1 from the file, two cells in radius, at (10, 10).
    fn a_grid_with_a_via_from_the_file() -> RoutingGrid {
        let mut grid = make_test_grid(20, 20, 100_000, 1);
        grid.mark_obstacle(10, 10, 0, 2, CELL_TRACE);
        grid.claim_fixed_disc(10, 10, 0, 2, 1);
        grid
    }

    #[test]
    fn a_route_beside_copper_from_the_file_does_not_take_it_over() {
        let mut grid = a_grid_with_a_via_from_the_file();
        // Row 13 is clear of the via; the halo of a route there is not.
        let beside: Vec<(u16, u16, u8)> = (5..15).map(|x| (x, 13, 0)).collect();

        let marked = grid.mark_route_footprint(&beside, 2, 1);

        assert_eq!(grid.net_at(10, 12, 0), None, "the via's cell is the via's");
        assert!(!marked.contains(&(10, 12, 0)));
        assert_eq!(grid.net_at(7, 12, 0), Some(2), "the halo stands elsewhere");
        // The via's own net may hold it.
        assert!(grid
            .mark_route_footprint(&[(10, 8, 0)], 1, 1)
            .contains(&(10, 9, 0)));
    }

    #[test]
    fn taking_up_a_route_leaves_the_copper_from_the_file() {
        let across: Vec<(u16, u16, u8)> = (5..15).map(|x| (x, 10, 0)).collect();
        for one_by_one in [true, false] {
            let mut grid = a_grid_with_a_via_from_the_file();
            let marked = grid.mark_route_footprint(&across, 1, 1);
            if one_by_one {
                grid.clear_cells(&marked, 1);
            } else {
                grid.clear_route(1);
            }
            assert!(!grid.is_free(10, 10, 0), "the via is still copper");
            assert!(!grid.is_free_ignoring_halo(10, 10, 0));
            assert!(grid.is_own_fixed_copper(10, 10, 0, 1), "and net 1's");
            assert_eq!(grid.net_at(10, 10, 0), None);
            assert!(grid.is_free(6, 10, 0), "the route beside it is gone");
            assert!(grid.is_free(6, 11, 0), "and so is its halo");
        }
    }

    #[test]
    fn coordinate_round_trip_accuracy() {
        // Grid: 100 cells wide, resolution = 63500 nm (63.5µm ≈ min_clearance/2)
        let grid = make_test_grid(100, 100, 63_500, 2);

        // Test several positions
        for &nm_x in &[0i64, 63_500, 500_000, 3_175_000, 6_300_000] {
            let gx = grid.nm_to_grid_x(nm_x);
            let back = grid.grid_to_nm_x(gx);
            let error = (back - nm_x).abs();
            // Round-trip should be within 1 grid cell
            assert!(
                error <= grid.resolution,
                "Round-trip error {error} exceeds resolution {} for nm_x={nm_x}",
                grid.resolution
            );
        }
    }

    #[test]
    fn coordinate_round_trip_point() {
        let grid = make_test_grid(200, 200, 50_000, 2);

        let original = Point::from_mm(5.0, 3.0);
        let (gx, gy) = grid.nm_to_grid(original);
        let back = grid.grid_to_nm(gx, gy);

        let err_x = (back.x.raw() - original.x.raw()).abs();
        let err_y = (back.y.raw() - original.y.raw()).abs();

        assert!(
            err_x <= grid.resolution,
            "X round-trip error {err_x} > {}",
            grid.resolution
        );
        assert!(
            err_y <= grid.resolution,
            "Y round-trip error {err_y} > {}",
            grid.resolution
        );
    }

    #[test]
    fn obstacle_marking_circular() {
        let mut grid = make_test_grid(20, 20, 100_000, 1);

        // Mark obstacle at center (10, 10) with radius 3
        grid.mark_obstacle(10, 10, 0, 3, CELL_PAD);

        // Center should be marked
        assert!(!grid.is_free(10, 10, 0));
        assert_eq!(grid.cell(10, 10, 0) & CELL_PAD, CELL_PAD);

        // Cell at radius 3 (along axis) should be marked
        assert!(!grid.is_free(13, 10, 0));
        assert!(!grid.is_free(7, 10, 0));

        // Cell at radius 4 along axis should be free (outside radius 3)
        assert!(grid.is_free(14, 10, 0));

        // Corner cell at (13, 13): distance = sqrt(9+9) ≈ 4.24 > 3, should be free
        assert!(grid.is_free(13, 13, 0));
    }

    #[test]
    fn clearance_bloat_extends_obstacle() {
        let mut grid = make_test_grid(30, 30, 100_000, 1);

        // Mark pad with radius 2, plus clearance 3 = total radius 5
        let pad_radius = 2u32;
        let clearance = 3u32;
        grid.mark_obstacle(15, 15, 0, pad_radius + clearance, CELL_PAD);

        // Cell at distance 4 from center should be blocked (within 5)
        assert!(!grid.is_free(19, 15, 0)); // distance 4

        // Cell at distance 6 along axis should be free (outside 5)
        assert!(grid.is_free(21, 15, 0));
    }

    #[test]
    fn layer_isolation() {
        let mut grid = make_test_grid(20, 20, 100_000, 2);

        // Mark obstacle only on layer 0
        grid.mark_obstacle(10, 10, 0, 2, CELL_PAD);

        // Layer 0 should be blocked
        assert!(!grid.is_free(10, 10, 0));

        // Layer 1 should still be free
        assert!(grid.is_free(10, 10, 1));
    }

    #[test]
    fn is_free_out_of_bounds() {
        let grid = make_test_grid(10, 10, 100_000, 2);

        // Out of bounds should return false (not free)
        assert!(!grid.is_free(10, 0, 0)); // x == width
        assert!(!grid.is_free(0, 10, 0)); // y == height
        assert!(!grid.is_free(0, 0, 2)); // layer == layer_count
        assert!(!grid.is_free(100, 100, 0));
    }

    #[test]
    fn mark_and_clear_route() {
        let mut grid = make_test_grid(10, 10, 100_000, 1);

        // Mark a route for net 42
        grid.mark_route(3, 3, 0, 42);
        grid.mark_route(4, 3, 0, 42);
        grid.mark_route(5, 3, 0, 42);

        assert!(!grid.is_free(3, 3, 0));
        assert!(!grid.is_free(4, 3, 0));
        assert!(!grid.is_free(5, 3, 0));

        // Clear net 42
        grid.clear_route(42);

        assert!(grid.is_free(3, 3, 0));
        assert!(grid.is_free(4, 3, 0));
        assert!(grid.is_free(5, 3, 0));
    }

    #[test]
    fn clear_route_preserves_other_obstacles() {
        let mut grid = make_test_grid(10, 10, 100_000, 1);

        // Mark a pad at (5, 5)
        grid.set_cell(5, 5, 0, CELL_PAD);

        // Mark a route over it for net 7
        grid.mark_route(5, 5, 0, 7);

        // Clear net 7's route
        grid.clear_route(7);

        // The pad should still be there
        assert!(!grid.is_free(5, 5, 0));
        assert_eq!(grid.cell(5, 5, 0) & CELL_PAD, CELL_PAD);
    }

    #[test]
    fn stats_counts_obstacles() {
        let mut grid = make_test_grid(10, 10, 100_000, 2);

        // Initially all free
        let stats = grid.stats();
        assert_eq!(stats.obstacle_cell_count, 0);
        assert_eq!(stats.width, 10);
        assert_eq!(stats.height, 10);
        assert_eq!(stats.layers, 2);

        // Mark some cells
        grid.set_cell(0, 0, 0, CELL_PAD);
        grid.set_cell(1, 1, 1, CELL_ZONE);

        let stats = grid.stats();
        assert_eq!(stats.obstacle_cell_count, 2);
    }

    #[test]
    fn layer_to_index_mapping() {
        assert_eq!(layer_to_index(Layer::TopCopper), Some(0));
        assert_eq!(layer_to_index(Layer::BottomCopper), Some(1));
        assert_eq!(layer_to_index(Layer::Inner(0)), Some(2));
        assert_eq!(layer_to_index(Layer::Inner(1)), Some(3));
        assert_eq!(layer_to_index(Layer::TopSilk), None);
        assert_eq!(layer_to_index(Layer::Outline), None);
    }

    #[test]
    fn rotate_point_90_degrees() {
        let p = Point::from_mm(1.0, 0.0);
        let rotated = rotate_about_origin(p, 90.0);
        // After 90° rotation: (1, 0) -> (0, 1)
        assert!(
            (rotated.x.raw()).abs() < 1000, // within 1µm
            "x should be ~0, got {}",
            rotated.x.raw()
        );
        assert!(
            (rotated.y.raw() - 1_000_000).abs() < 1000,
            "y should be ~1mm, got {}",
            rotated.y.raw()
        );
    }

    #[test]
    fn rotate_point_zero_is_identity() {
        let p = Point::from_mm(3.5, 7.2);
        let rotated = rotate_about_origin(p, 0.0);
        assert_eq!(rotated.x.raw(), p.x.raw());
        assert_eq!(rotated.y.raw(), p.y.raw());
    }

    /// The two directions of the routing layer index, and the trap between
    /// them.
    ///
    /// The router numbers copper `Top, Bottom, Inner1, Inner2` - the bottom
    /// face at **1**, before any inner layer - while a stackup runs top to
    /// bottom with the inner layers in the middle. Three shipped defects in
    /// this project have been an index read in the wrong one of those orders,
    /// and nothing named either function in a test.
    #[test]
    fn a_layer_and_its_routing_index_convert_both_ways() {
        assert_eq!(layer_to_index(Layer::TopCopper), Some(0));
        assert_eq!(layer_to_index(Layer::BottomCopper), Some(1));
        // `Inner` is zero-based here and one-based in the language: what a
        // designer writes as `Inner1` is `Layer::Inner(0)`, and the router
        // puts it at index 2.
        assert_eq!(layer_to_index(Layer::Inner(0)), Some(2));
        assert_eq!(layer_to_index(Layer::Inner(1)), Some(3));

        assert_eq!(index_to_layer(0), Layer::TopCopper);
        assert_eq!(index_to_layer(1), Layer::BottomCopper);
        assert_eq!(index_to_layer(2), Layer::Inner(0));
        assert_eq!(index_to_layer(3), Layer::Inner(1));

        // And the round trip, over more layers than any fixture has.
        for index in 0..8usize {
            let layer = index_to_layer(index);
            assert_eq!(
                layer_to_index(layer),
                Some(index),
                "index {index} came back as {layer:?}, which converts to \
                 something else"
            );
        }
    }

    #[test]
    fn a_layer_that_carries_no_copper_has_no_routing_index() {
        // The router grids copper and nothing else: a mask or a legend has no
        // index, and `None` is what keeps them out of the grid rather than a
        // number that would land on somebody else's layer.
        assert_eq!(layer_to_index(Layer::TopMask), None);
        assert_eq!(layer_to_index(Layer::TopSilk), None);
    }

    /// A keepout is not copper a net may brush past.
    ///
    /// `CELL_ZONE` marks the cells of a keepout zone and `CELL_HALO` marks the
    /// copper a trace covers beside its centre line, and the search treats the
    /// two differently on purpose: a halo cell is yielded to a net with nowhere
    /// else to go, a keepout is a region the board says nothing may enter. They
    /// are different questions and they need different bits.
    #[test]
    fn a_keepout_is_not_copper_a_net_may_brush_past() {
        let mut grid = make_test_grid(10, 10, 100_000, 2);

        grid.set_cell(1, 1, 0, CELL_HALO);
        grid.set_cell(2, 2, 0, CELL_ZONE);

        // The control: a halo cell is exactly what the second attempt yields.
        assert!(
            grid.is_halo_only(1, 1, 0),
            "a halo cell stopped reading as one, so the case below proves nothing"
        );
        assert!(grid.is_free_ignoring_halo(1, 1, 0));

        assert!(
            !grid.is_halo_only(2, 2, 0),
            "a keepout cell reads as the copper a trace brushes, so a net with \
             nowhere else to go routes into a region the board forbids"
        );
        assert!(
            !grid.is_free_ignoring_halo(2, 2, 0),
            "the second attempt walks through a keepout"
        );
    }
}
