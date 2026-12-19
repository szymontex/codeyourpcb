//! A*-based PCB autorouter for CodeYourPCB.
//!
//! Replaces the FreeRouting JAR dependency with a custom routing engine
//! that produces `RoutingResult` output compatible with the existing
//! `apply_routes()` pipeline.
//!
//! # Workflow
//!
//! 1. Build a [`RoutingGrid`] from a `BoardWorld` and design rules
//! 2. Call [`route_board()`] to run the A* router on all unrouted nets
//! 3. The returned [`RoutingResult`] contains segments and vias ready for `apply_routes()`
//!
//! # Example
//!
//! ```rust,ignore
//! use cypcb_autoroute::{route_board, AutorouteConfig};
//! use cypcb_rules::presets::{RulesPreset, PresetRuleSet};
//!
//! let config = AutorouteConfig::default();
//! let preset = RulesPreset::from_name("jlcpcb").unwrap();
//! let rules = PresetRuleSet::new(preset);
//! let result = route_board(&world, &library, &rules, &config);
//! ```

pub mod astar_grid;
pub mod astar_improved;
pub mod clearance_field;
pub mod congestion;
pub mod cost;
pub mod debug_route;
pub mod edge_guard;
pub mod grid;
pub mod legal;
pub mod noise_band;
pub mod orchestrator;
pub mod pathfinder;
pub mod pathfinder_v2;
pub mod postprocess;
pub mod repair;
pub mod scoring;
pub mod smoother;
pub mod strategy;
pub mod variant;
pub mod via_optimizer;

pub use noise_band::{noise_band, stacked_hole_band};

use cypcb_router::types::{RoutingResult, RoutingStatus};
use cypcb_rules::RoutingRuleSet;
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::{BoardSize, BoardWorld, LayerStack};
use serde::{Deserialize, Serialize};

use strategy::StrategyKind;

/// User-facing tuning parameters for the autorouter.
///
/// These are the subset of routing settings exposed as sliders in the UI.
/// All fields have sane defaults and can be independently adjusted.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AutorouteParams {
    /// Via cost multiplier (0.1–10.0, default 1.0). Higher = fewer vias.
    #[serde(default = "default_via_cost")]
    pub via_cost: f64,

    /// Layer preference (-1.0–1.0, default 0.0).
    /// -1.0 = bottom-heavy, 0.0 = balanced, 1.0 = top-heavy.
    #[serde(default)]
    pub layer_preference: f64,

    /// Chamfer roundness (0.0–1.0, default 0.5).
    /// 0.0 = no chamfering, 1.0 = maximum chamfer.
    #[serde(default = "default_roundness")]
    pub roundness: f64,

    /// Grid density multiplier (0.5–2.0, default 1.0).
    /// Higher = finer grid = more precise but slower routing.
    #[serde(default = "default_density")]
    pub density: f64,
}

fn default_via_cost() -> f64 {
    1.0
}
fn default_roundness() -> f64 {
    0.5
}
fn default_density() -> f64 {
    1.0
}

impl Default for AutorouteParams {
    fn default() -> Self {
        Self {
            via_cost: 1.0,
            layer_preference: 0.0,
            roundness: 0.5,
            density: 1.0,
        }
    }
}

impl AutorouteParams {
    /// Return a copy with all fields clamped to their valid ranges.
    pub fn clamped(&self) -> Self {
        Self {
            via_cost: self.via_cost.clamp(0.1, 10.0),
            layer_preference: self.layer_preference.clamp(-1.0, 1.0),
            roundness: self.roundness.clamp(0.0, 1.0),
            density: self.density.clamp(0.5, 2.0),
        }
    }
}

/// Configuration for the autorouter.
#[derive(Debug, Clone)]
pub struct AutorouteConfig {
    /// Grid resolution in nanometers. Smaller = more precise but slower.
    /// Default: derived from `min_clearance / 2` (~63µm for JLCPCB).
    /// Set to `None` to auto-derive from rules.
    pub grid_resolution_nm: Option<i64>,

    /// Maximum negotiated-congestion iterations before the router stops.
    ///
    /// Zero means the strategy's own cap, which is 50. PathFinder ignored this
    /// field entirely until it was wired up - only the legacy orchestrator
    /// read it - so the 10 it used to default to never applied to the router
    /// that ships.
    pub max_ripup_iterations: u32,

    /// Cost multiplier for placing vias. Higher = fewer vias.
    pub via_cost_multiplier: f64,

    /// What the search's estimate of the remaining distance is multiplied by.
    ///
    /// At 1.0 the heuristic never overestimates, which is what makes A*
    /// return the cheapest path and what makes it explore so widely. Above
    /// 1.0 the search believes the goal is further than it is, follows the
    /// most promising direction harder, and returns a path that may cost up
    /// to that factor more than the best one - the standard trade, and one
    /// this project measures rather than assumes.
    pub heuristic_weight: f64,

    /// Whether to prefer routing on the top layer when possible.
    pub prefer_top_layer: bool,

    /// Which routing strategy to use. Defaults to `StrategyKind::PathFinder`.
    pub strategy: StrategyKind,

    /// User-facing tuning parameters.
    pub params: AutorouteParams,

    /// How many DRC-driven repair passes to run per block radius.
    ///
    /// Each pass forbids the cells the checker complained about and routes
    /// again, keeping the result only if the variant ranking puts it ahead and
    /// the board stays complete. Zero disables repair, which is the default.
    ///
    /// Every attempt is a full re-route of the board, and with the default two
    /// radii of two passes that is four of them: multi_ic took 259.5s with
    /// repair against 74.7s without on 2026-08-06, for the same board. So one
    /// run does not pay for it, and `generate_variants` spends it on the winner
    /// alone - on 2026-09-26 that ranked three of the seven benchmark boards
    /// higher at up to 1.46x the ranking's wall clock.
    ///
    /// From 2026-08-07 to 2026-09-26 every attempt routed nothing: it ran on a
    /// board still carrying the copper it was repairing, and the router leaves
    /// alone a net copper already joins. Nothing measured in that window says
    /// anything about the pass.
    pub repair_passes: u32,

    /// What a cell costs the search for each via ring covering it.
    ///
    /// A via's ring is copper roughly 0.55mm across against a 0.254mm cell,
    /// and the search has never been able to see it: `via_footprint_cells`
    /// feeds the congestion map, where a cell occupied once costs nothing
    /// because the formula charges for overuse rather than presence. So a
    /// route crosses a ring for free. Trace-to-via is the largest group of
    /// 0.00mm overlaps on every benchmark board.
    ///
    /// Zero keeps the old behaviour.
    pub via_ring_penalty: f64,

    /// What it costs to change layer where a via already is.
    ///
    /// The congestion map counts how many vias pass through each cell, and
    /// this is charged per hole at the moment the search decides to place one.
    /// Zero reproduces the router before stacking was priced.
    pub via_stack_penalty: f64,

    /// What a via pays per hole closer to it than `min_hole_to_hole` allows:
    /// another route's via, a pin, a slot or a via the designer placed.
    ///
    /// Zero reproduces the router before it was priced. Never a default: it
    /// is a variant's price, and the ranking picks it where it wins.
    pub via_near_hole_penalty: f64,

    /// What one cell of another net's pad inside a via's keepout costs.
    ///
    /// Separate from `via_foreign_copper_penalty` because the two are not the
    /// same size of thing: a keepout disc covers many more pad cells than
    /// trace cells on a dense board, and charging them the same took
    /// stm32_breakout from 239 violations to 259.
    pub via_foreign_pad_penalty: f64,
    /// What copper closer than the fab allows costs the search, as a barrier.
    ///
    /// Step 4 of `docs/router-plan.md`. Zero at legal clearance and rising as
    /// the square of how far under it a node sits, so a short is the most
    /// expensive thing the search can buy - which is what this project's own
    /// ranking already says it should be. `required` is the same figure the
    /// grid bloats obstacles by, `min_clearance + min_trace_width / 2`.
    ///
    /// Read from `ClearanceField`, which knows distances and not nets, so the
    /// term is gated: outside the routing net's own pad zones it applies to
    /// everything, and inside them only to cells whose `pad_owner` is a
    /// different net. A route has to be free to reach its own pin.
    ///
    /// **Default 0.0**, which switches the whole thing off including the cost
    /// of building the field. Nothing measured has earned a non-zero default
    /// yet; `clearance_barrier_sweep` is where that is decided.
    pub clearance_barrier: f64,

    /// What a layer change on a pad's copper costs the search.
    ///
    /// A via landing on somebody's pad is copper on copper. Priced rather than
    /// forbidden: forbidding it was measured and moved multi_ic from 140
    /// violations to 375.
    pub pad_layer_change_penalty: f64,

    /// How many cells beyond a pad's own copper its zone opens.
    ///
    /// The zone is the opening a route needs to reach the pad it is heading
    /// for. Every cell of margin also opens the copper around whatever else is
    /// that close, which on a dense board is the pin next door.
    pub pad_zone_margin_cells: u16,

    /// What shape a pad blocks on the grid.
    ///
    /// `None` is the disc this router marked until 2026-08-28: the pad's
    /// longer half-side in every direction, which over-blocks an oblong pad by
    /// the difference between its sides. `Some(extra)` marks the pad's own
    /// rectangle at the angle the part sits at, with `extra` cells of reach
    /// beyond the clearance.
    ///
    /// **Two is what ships**, and it is a measurement rather than a
    /// preference. The rectangle alone - `Some(0)` - improves two fixtures and
    /// shorts two others, because the disc was buying margin the cost model
    /// does not ask for. `pad_obstacle_shape_sweep` measured the rectangle at
    /// nought to three cells of reach on all six fixtures: at two, five of the
    /// six improve on the disc - `led_blink` 2 violations to **0**,
    /// `shift_driver` 65 to **7**, `qfp_fanout` 318 to **271**,
    /// `stm32_breakout` 199 to **187**, `plane_board` 28 to **26** - and
    /// `multi_ic` gives up 12 violations while losing 35 shorts, 176 to 141.
    pub pad_rect_extra_cells: Option<u16>,

    /// Whether a route may enter a pad's keepout that another net's copper
    /// already occupies.
    ///
    /// The keepout exists so a route can reach the pad it is heading for. It
    /// admits any cell inside it, occupied or not, which is how two nets end
    /// up on one cell: 20 of stm32_breakout's 26 copper-on-copper overlaps sit
    /// on exactly such a cell. Closing it removes them and costs detours -
    /// 858 segments become 1084 - so it is only worth having if the cost model
    /// can pay for the copper it adds.
    pub pad_zone_blocks_foreign_copper: bool,

    /// Whether the first routing searches each connection with every cell
    /// another net's copper or pad holds shut, pad zones included, and only
    /// searches again with the zone open if that finds nothing.
    ///
    /// Off by default. The nets stripped after the negotiation (see
    /// `resolve_contested`) are always routed again this way. Measured on
    /// 2026-10-30 over 179 boards, on in the first routing as well it left
    /// more shorts than the strip alone and changed 49 boards where the strip
    /// alone changed 17.
    pub pad_zone_strict_first: bool,

    /// Whether a net that ended the negotiation sharing copper with another
    /// net is stripped and routed again on tier 1 alone.
    ///
    /// The negotiation can end with two nets on one cell, and a connection
    /// routed through a pad's zone can cross another net's pad. Both are
    /// shorts the board will carry. Stripped, such a net gets a path that keeps clear of
    /// other nets, or is left unrouted and said so. Added 2026-10-30.
    pub resolve_contested: bool,

    /// Whether a connection may finish on the copper its own net already
    /// holds, instead of running all the way to the pad at the far end.
    ///
    /// Each connection of a net is searched pad to pad, and copper the net has
    /// already laid is cheap to walk along rather than a place to stop - so
    /// the second connection follows the first down the same corridor and
    /// writes a second copy of it. Measured on the six benchmark boards:
    /// **635 grid cells shared between two paths of one net, against 0 cells
    /// repeated inside one path**, which is a shared trunk and not a path
    /// doubling back. With this on, the search for a connection stops at the
    /// first cell of its own net's copper it reaches, so the second copy is
    /// impossible to draw rather than removed afterwards.
    ///
    /// **Off by default** until the four figures a fabricated board is judged
    /// on - duplicated junctions, total length, via count and wall clock -
    /// are measured on all six boards with it on.
    pub stop_at_own_copper: bool,

    /// Whether a routed trace reserves the copper it covers, or only the
    /// centre line the search walked.
    ///
    /// A minimum-width trace is 0.127mm on a 0.254mm cell, so the cell beside
    /// a marked one reads as free while the copper in it is touching. Marking
    /// the cells around each node closes that, and the measurement says it is
    /// a per-board trade rather than a default: on multi_ic the introduced
    /// violations fall from 143 to 64 and the routing gets 6 seconds faster,
    /// while led_blink goes from 2 to 4 - which is why it is a variant the
    /// scorer can pick rather than a rule every board obeys.
    pub reserve_trace_footprint: bool,

    /// What a via pays for each foreign cell inside the keepout its ring
    /// needs, per cell, on top of the via cost.
    ///
    /// A price rather than a veto. Refusing such a via was measured and
    /// reverted - it fixed led_blink and cost multi_ic 117 violations - and it
    /// was the fifth veto in this vector to cost more than it bought. A price
    /// lets the search take a tight via when the alternative is worse, which
    /// is the thing a veto cannot express. Zero means the via pays nothing,
    /// which is the behaviour before this existed.
    pub via_foreign_copper_penalty: f64,

    /// What a via pays, on top of `via_foreign_copper_penalty`, for each cell
    /// of another net's trace close enough that the two coppers touch.
    ///
    /// The keepout price charges a cell whose copper would overlap the via
    /// the same as one in the clearance ring round it, and every trace-on-via
    /// short the winners carried on stm32_breakout and qfp_fanout came from a
    /// layer change the search took on such copper. Zero is the router
    /// without it; `docs/routing.md` has the sweep, and why it is a variant.
    pub via_touching_trace_penalty: f64,

    /// What crossing another net's pad copper costs the search, per cell.
    ///
    /// A net's pad zone opens every cell near any of its own pins so a route
    /// can reach them, and the pin next door comes free with it: 109 of
    /// stm32_breakout's 118 part-to-trace faults are routes taking that
    /// opening. Refusing it was measured and cost six abandoned connections;
    /// pricing it helps one board and hurts another - multi_ic 336 -> 267
    /// violations at 20.0, stm32_breakout 239 -> 280 - so it is a variant
    /// rather than a default. Zero is the router without it.
    pub foreign_pad_penalty: f64,

    /// Whether to smooth the grid paths into diagonals before emitting them.
    ///
    /// On by default: raw grid output is a staircase, which is longer, uglier
    /// and harder to manufacture than the diagonal it approximates. The switch
    /// exists because the smoother moves copper after the grid has finished
    /// reasoning about clearance, and no measurement could separate the
    /// violations it introduces from the ones it inherits without a run to
    /// compare against.
    pub smoothing: bool,

    /// How many PathFinder iterations may pass without shrinking the overused
    /// set before the loop gives up.
    ///
    /// An overused cell is two nets on one cell of copper, so a run that ends
    /// with overuse ships overlapping traces. The break exists because the
    /// loop used to burn all 50 iterations re-routing the same nets; it is a
    /// trade of correctness for time, and it is worth knowing what each end of
    /// it costs.
    pub stagnation_limit: u32,

    /// Block radii, in cells, that repair tries around each reported violation.
    ///
    /// Each radius is an independent attempt and the best measured result
    /// wins, so this is a list of candidates rather than a tuned constant.
    /// Both are tried because neither wins everywhere. Those numbers were
    /// measured before the clearance rule was fixed; on the current checker
    /// neither radius improves any benchmark board, which is why the pass is
    /// off by default.
    pub repair_block_radii: Vec<u32>,
}

impl AutorouteConfig {
    /// How a board is routed when it is routed once: `cypcb route --fast`, and
    /// `cypcb score` on a board with no copper. [`Default`] is the starting
    /// point the negotiated variants differ from, which is another question.
    pub fn one_run() -> Self {
        AutorouteConfig {
            strategy: StrategyKind::Legal,
            ..AutorouteConfig::default()
        }
    }
}

impl Default for AutorouteConfig {
    fn default() -> Self {
        Self {
            grid_resolution_nm: None,
            max_ripup_iterations: 0,
            via_cost_multiplier: 1.0,
            heuristic_weight: 1.0,
            prefer_top_layer: true,
            strategy: StrategyKind::default(),
            params: AutorouteParams::default(),
            via_ring_penalty: 0.0,
            via_stack_penalty: 0.0,
            via_near_hole_penalty: 0.0,
            via_foreign_pad_penalty: 0.0,
            clearance_barrier: 0.0,
            pad_layer_change_penalty: crate::pathfinder_v2::PAD_LAYER_CHANGE_PENALTY,
            pad_zone_margin_cells: crate::orchestrator::DEFAULT_PAD_ZONE_MARGIN_CELLS,
            pad_rect_extra_cells: Some(2),
            pad_zone_blocks_foreign_copper: false,
            pad_zone_strict_first: false,
            resolve_contested: true,
            stop_at_own_copper: false,
            reserve_trace_footprint: true,
            via_foreign_copper_penalty: 0.25,
            via_touching_trace_penalty: 0.0,
            foreign_pad_penalty: 0.0,
            smoothing: true,
            stagnation_limit: 3,
            repair_passes: 0,
            repair_block_radii: vec![0, 2],
        }
    }
}

/// How many cells a large board's routing grid may have, over all its layers,
/// before its cell is made wider than the track pitch.
///
/// Until 2026-12-19 every board over 80mm got the wider cell, because "larger
/// boards have proportionally wider trace spacing". The pins do not know how
/// large the board is: at 0.508mm a 72 x 91mm board left pins unreachable that
/// the pitch reaches. What a large board does cost is time, and that goes with
/// the cells. `multi_ic`, at 800,000, traded 4 open pins for 2 shorts at the
/// pitch and took twice as long, so the budget is below it.
pub const GRID_CELL_BUDGET: i64 = 750_000;

impl AutorouteConfig {
    /// Resolve the grid resolution: use explicit value or derive from rules.
    pub fn resolve_grid_resolution(&self, rules: &dyn RoutingRuleSet) -> i64 {
        self.grid_resolution_nm.unwrap_or_else(|| {
            // One cell per legal track position: a trace plus the clearance it
            // needs. Neighbouring cells are then clearance-legal by
            // construction, which is what a routing grid is for.
            //
            // The old half-a-clearance grid let two nets sit in adjacent cells
            // whose copper physically overlapped. Measured on stm32_breakout:
            // 238 DRC violations in 127.8s at clearance/2, against 124 in 9.7s
            // at track pitch, with the same board fully routed.
            let constraints = rules.constraints_for_net(0);
            let pitch = constraints.min_trace_width.raw() + constraints.min_clearance.raw();
            pitch.max(10_000) // floor at 10µm
        })
    }

    /// Resolve the grid resolution, with a wider cell where the grid would be
    /// too large to search.
    ///
    /// The cell is the track pitch. A board over 80mm whose grid would have more
    /// than [`GRID_CELL_BUDGET`] cells gets twice the pitch, and one over 200mm
    /// three times.
    ///
    /// The `params.density` multiplier is applied as the final step:
    /// density > 1.0 → finer grid (smaller resolution), density < 1.0 → coarser.
    /// Resolution is clamped so it never goes below 10µm.
    pub fn resolve_adaptive_grid_resolution(
        &self,
        rules: &dyn RoutingRuleSet,
        board: &BoardSize,
        layers: &LayerStack,
    ) -> i64 {
        // An explicit resolution is an instruction, not a hint. Scaling it
        // because the board is large meant a caller asking for 0.254mm on a
        // 100mm board silently got 0.508mm, and a benchmark sweep comparing
        // resolutions compared the same grid twice without saying so.
        if let Some(explicit) = self.grid_resolution_nm {
            return explicit.max(10_000);
        }

        let base = self.resolve_grid_resolution(rules);
        let cells =
            (board.width.raw() / base) * (board.height.raw() / base) * i64::from(layers.count);
        let side = board.width.raw().max(board.height.raw());
        let scale = if side <= 80_000_000 || cells <= GRID_CELL_BUDGET {
            1
        } else if side <= 200_000_000 {
            2
        } else {
            3
        };
        let adapted = base * scale;
        if scale > 1 {
            tracing::info!(
                base_resolution_um = base as f64 / 1_000.0,
                adapted_resolution_um = adapted as f64 / 1_000.0,
                scale,
                cells,
                "Adaptive grid: coarsening a grid too large to search"
            );
        }

        // Apply density multiplier: higher density = finer grid = smaller resolution
        let density = self.params.density.clamp(0.5, 2.0);
        let density_adjusted = (adapted as f64 / density).round() as i64;

        // Floor at 10µm to prevent astronomically large grids
        density_adjusted.max(10_000)
    }
}

/// Route all unrouted nets on the board.
///
/// This is the main entry point for the autorouter. It dispatches to the
/// routing strategy selected in `config.strategy`:
///
/// - `StrategyKind::ImprovedAStar` — congestion-aware A* with multi-victim rip-up
/// - `StrategyKind::PathFinder` — VPR-style negotiated congestion router
///
/// # Arguments
///
/// * `world` - The board world containing components, pads, zones, and existing traces
/// * `library` - Footprint library for pad geometry lookup
/// * `rules` - Design rules providing clearances, widths, and via costs
/// * `config` - Autorouter configuration (grid resolution, iteration limits, etc.)
///
/// # Returns
///
/// A `RoutingResult` containing all generated route segments and vias, or a
/// failure status if routing could not complete.
pub fn route_board(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    rules: &dyn RoutingRuleSet,
    config: &AutorouteConfig,
) -> RoutingResult {
    route_board_unfinished(world, library, rules, config).finished()
}

/// [`route_board`], with the connections it could still close left in
/// [`RoutingResult::finishing`]: what a comparison of routings is made on.
pub(crate) fn route_board_unfinished(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    rules: &dyn RoutingRuleSet,
    config: &AutorouteConfig,
) -> RoutingResult {
    let _span = tracing::info_span!("route_board").entered();

    // Apply params.via_cost to via_cost_multiplier if params differ from default
    let mut effective_config = config.clone();
    let clamped = config.params.clamped();
    effective_config.via_cost_multiplier = clamped.via_cost;
    effective_config.params = clamped;

    let strategy: Box<dyn strategy::RoutingStrategy> = match effective_config.strategy {
        StrategyKind::ImprovedAStar => {
            tracing::info!(strategy = %effective_config.strategy, "Dispatching to ImprovedAStarStrategy");
            Box::new(astar_improved::ImprovedAStarStrategy)
        }
        StrategyKind::PathFinder => {
            tracing::info!(strategy = %effective_config.strategy, "Dispatching to PathFinderStrategy");
            Box::new(pathfinder_v2::PathFinderStrategy)
        }
        StrategyKind::Legal => {
            tracing::info!(strategy = %effective_config.strategy, "Dispatching to LegalStrategy");
            Box::new(legal::LegalStrategy)
        }
    };

    let result = strategy.route(world, library, rules, &effective_config);

    // Repair re-routes with PathFinder, so it only applies to a PathFinder
    // solution - handing it an A* result would silently swap strategies.
    let result = match effective_config.strategy {
        StrategyKind::PathFinder => {
            repair::repair_routes(world, library, rules, &effective_config, result)
        }
        StrategyKind::ImprovedAStar | StrategyKind::Legal => result,
    };

    // A net pin whose pad the library does not hold was never in the net
    // list, so the strategy's Complete does not cover it.
    let unseen = orchestrator::pins_the_library_cannot_place(world, library);
    if unseen == 0 {
        return result;
    }
    tracing::warn!(
        pins = unseen,
        "Net pins with no pad in the footprint library, left unrouted"
    );
    let status = match result.status {
        RoutingStatus::Complete => RoutingStatus::Partial {
            unrouted_count: unseen,
        },
        RoutingStatus::Partial { unrouted_count } => RoutingStatus::Partial {
            unrouted_count: unrouted_count + unseen,
        },
        failed @ RoutingStatus::Failed { .. } => failed,
    };
    RoutingResult { status, ..result }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_default_values() {
        let params = AutorouteParams::default();
        assert_eq!(params.via_cost, 1.0);
        assert_eq!(params.layer_preference, 0.0);
        assert_eq!(params.roundness, 0.5);
        assert_eq!(params.density, 1.0);
    }

    #[test]
    fn params_clamped() {
        let params = AutorouteParams {
            via_cost: 100.0,
            layer_preference: -5.0,
            roundness: 2.0,
            density: 0.0,
        };
        let clamped = params.clamped();
        assert_eq!(clamped.via_cost, 10.0);
        assert_eq!(clamped.layer_preference, -1.0);
        assert_eq!(clamped.roundness, 1.0);
        assert_eq!(clamped.density, 0.5);

        // Also check lower bounds
        let params2 = AutorouteParams {
            via_cost: -1.0,
            layer_preference: 0.5,
            roundness: -0.5,
            density: 3.0,
        };
        let clamped2 = params2.clamped();
        assert_eq!(clamped2.via_cost, 0.1);
        assert_eq!(clamped2.layer_preference, 0.5);
        assert_eq!(clamped2.roundness, 0.0);
        assert_eq!(clamped2.density, 2.0);
    }

    #[test]
    fn params_serde_roundtrip() {
        let params = AutorouteParams {
            via_cost: 3.5,
            layer_preference: -0.7,
            roundness: 0.8,
            density: 1.5,
        };
        let json = serde_json::to_string(&params).unwrap();
        let deserialized: AutorouteParams = serde_json::from_str(&json).unwrap();
        assert_eq!(params, deserialized);
    }

    #[test]
    fn params_from_json_partial() {
        // Only via_cost specified; other fields should use defaults
        let json = r#"{"via_cost": 5.0}"#;
        let params: AutorouteParams = serde_json::from_str(json).unwrap();
        assert_eq!(params.via_cost, 5.0);
        assert_eq!(params.layer_preference, 0.0);
        assert_eq!(params.roundness, 0.5);
        assert_eq!(params.density, 1.0);
    }

    #[test]
    fn params_from_json_empty() {
        // Empty JSON object should give all defaults
        let json = "{}";
        let params: AutorouteParams = serde_json::from_str(json).unwrap();
        assert_eq!(params, AutorouteParams::default());
    }

    #[test]
    fn params_from_json_invalid() {
        // Malformed JSON should fail to parse
        let json = "not json at all";
        let result: Result<AutorouteParams, _> = serde_json::from_str(json);
        assert!(result.is_err());
    }

    #[test]
    fn config_default_has_default_params() {
        let config = AutorouteConfig::default();
        assert_eq!(config.params, AutorouteParams::default());
    }

    #[test]
    fn density_affects_grid_resolution() {
        use cypcb_core::Nm;
        use cypcb_rules::{DesignConstraints, RoutingRuleSet};

        struct TestRules;
        impl RoutingRuleSet for TestRules {
            fn constraints_for_net(&self, _: u32) -> &DesignConstraints {
                // Use a static to satisfy the lifetime
                static CONSTRAINTS: std::sync::OnceLock<DesignConstraints> =
                    std::sync::OnceLock::new();
                CONSTRAINTS.get_or_init(DesignConstraints::default)
            }
            fn via_cost(&self, _: u8, _: u8) -> f64 {
                2.0
            }
            fn layer_change_cost(&self, _: u8) -> f64 {
                0.1
            }
            fn clearance_between(&self, _: u32, _: u32) -> Nm {
                Nm(127_000) // 0.127mm
            }
        }

        let rules = TestRules;
        let mut config = AutorouteConfig::default();

        let board = BoardSize {
            width: Nm(50_000_000),
            height: Nm(30_000_000),
        };
        let layers = LayerStack::new(2);

        // Default density = 1.0
        config.params.density = 1.0;
        let res_default = config.resolve_adaptive_grid_resolution(&rules, &board, &layers);

        // Higher density = finer grid = smaller resolution
        config.params.density = 2.0;
        let res_dense = config.resolve_adaptive_grid_resolution(&rules, &board, &layers);

        // Lower density = coarser grid = larger resolution
        config.params.density = 0.5;
        let res_coarse = config.resolve_adaptive_grid_resolution(&rules, &board, &layers);

        assert!(
            res_dense < res_default,
            "density=2.0 should produce finer grid (smaller resolution) than default"
        );
        assert!(
            res_coarse > res_default,
            "density=0.5 should produce coarser grid (larger resolution) than default"
        );
        assert!(res_dense >= 10_000, "resolution should never go below 10µm");

        // A long side alone does not widen the cell; too many cells do. The
        // default rules give a pitch of 0.254mm.
        config.params.density = 1.0;
        let cell = |width: i64, height: i64, count: u8| {
            let size = BoardSize {
                width: Nm(width * 1_000_000),
                height: Nm(height * 1_000_000),
            };
            config.resolve_adaptive_grid_resolution(&rules, &size, &LayerStack::new(count))
        };
        assert_eq!(cell(72, 91, 2), 254_000, "over 80mm, 202,000 cells");
        assert_eq!(cell(150, 150, 2), 254_000, "696,000 cells");
        assert_eq!(cell(300, 20, 4), 254_000, "long and narrow, 368,000");
        assert_eq!(cell(150, 150, 4), 508_000, "1,392,000 cells");
        assert_eq!(cell(20, 300, 12), 762_000, "over 200mm, 1,100,000 cells");
        assert_eq!(cell(79, 79, 16), 254_000, "1,548,000 cells, under 80mm");
    }
}
