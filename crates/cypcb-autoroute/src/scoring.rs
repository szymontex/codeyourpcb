//! Routing quality scoring module.
//!
//! Provides a composite quality score for routed PCB boards based on 7 metrics:
//! trace length, via count, DRC violations, smoothness, crossings, layer balance,
//! and a weighted composite score.
//!
//! # Usage
//!
//! ```rust,ignore
//! use cypcb_autoroute::scoring::{score_board, ScoreWeights};
//! use cypcb_drc::DesignRules;
//! use cypcb_world::BoardWorld;
//!
//! let mut world = BoardWorld::new();
//! // ... build and route the board ...
//!
//! let rules = DesignRules::jlcpcb_2layer();
//! let score = score_board(&mut world, &rules, &ScoreWeights::default());
//! println!("Composite: {}", score.composite);
//! ```
//!
//! # Metric Semantics
//!
//! - **total_length**: Sum of all trace segment lengths (Nm). Lower = better.
//! - **via_count**: Number of Via entities. Lower = better.
//! - **drc_violations**: Number of DRC rule violations. Lower = better (0 = target).
//! - **smoothness**: 0.0–1.0 where 1.0 = all bends at 45° multiples. Higher = better.
//! - **crossings**: Same-layer inter-net segment intersections. Lower = better (0 = target).
//! - **layer_balance**: min/max ratio of copper length per layer. 1.0 = balanced. Higher = better.
//! - **composite**: Weighted sum of all metrics, normalized. Lower = better.

use bevy_ecs::prelude::*;
use serde::Serialize;

use cypcb_core::Nm;
use cypcb_drc::rules::clearance::segment_distance;
use cypcb_drc::{run_drc, DesignRules, ViolationKind};
use cypcb_world::components::trace::{Trace, Via};
use cypcb_world::{same_net, BoardWorld};

/// Quality score for a routed PCB board.
///
/// Contains 7 individually-computed metrics plus a weighted composite score.
/// Lower composite = better routing quality.
#[derive(Debug, Clone, Serialize)]
pub struct RoutingScore {
    /// Total routed trace length in nanometers.
    pub total_length: Nm,
    /// Number of vias on the board.
    pub via_count: u32,
    /// Number of DRC violations.
    pub drc_violations: u32,
    /// How many pairs of features the clearance violations above describe.
    ///
    /// The clearance rule reports per pair of *segments*: two features that
    /// touch along a run report once for each segment that takes part, so one
    /// contact can be two dozen rows. On the shipped benchmarks the ratio was
    /// 759 rows to 484 contacts.
    ///
    /// Since 2026-09-26 the rule counts one row per place - one unbroken run of
    /// a trace too close to one pad, one via or one other net's trace - so a
    /// run along one pad is one row however many segments it takes. On the
    /// shipped benchmarks 319 rows for 152 contacts became 219 for the same
    /// 152.
    ///
    /// Published beside `drc_violations` rather than instead of it. The row
    /// count is the sensitive one and the ratchets are set against it; this is
    /// the one that says how many places on the board are actually in fault,
    /// which is the number somebody outside this project reads a table for.
    /// Neither is a correction of the other.
    pub clearance_contacts: u32,
    /// Smoothness score (0.0–1.0). 1.0 = all bends at 45° multiples.
    pub smoothness: f64,
    /// Violations where the two features are touching - measured at 0.00mm.
    ///
    /// Counted apart from the rest because they are a different failure. A
    /// board with copper on copper does not work; a board with a gap under
    /// spec is a yield risk a fab may still build. A ranking that adds them
    /// together prefers three near misses to one short, which is backwards.
    pub shorts: u32,
    /// Pins of a net that no copper of that net reaches, as DRC's
    /// `unrouted-pin` finds them.
    ///
    /// The router's own count is of connections it gave up on. It says
    /// nothing about copper it laid that does not land, which is how
    /// `multi_ic` routes every connection in twelve of its thirteen variants
    /// and still leaves between 3 and 12 pins bare in each of them.
    pub unrouted_pins: u32,
    /// Nets whose copper is in more than one piece, as DRC's `net-split` finds
    /// them: every pin reached, not by the same copper.
    pub net_splits: u32,
    /// Number of same-layer inter-net segment crossings.
    pub crossings: u32,
    /// Layer balance ratio (0.0–1.0): the least copper length on any layer over
    /// the most. 1.0 = copper evenly distributed across layers.
    pub layer_balance: f64,
    /// Weighted composite score. Lower = better.
    pub composite: f64,
}

/// Configurable weights for the composite score formula.
///
/// Each weight controls the relative importance of its metric in the composite.
/// All weights should be non-negative. The default uses equal weights of 1.0.
#[derive(Debug, Clone, Serialize)]
pub struct ScoreWeights {
    pub length: f64,
    pub via: f64,
    pub drc: f64,
    pub smoothness: f64,
    pub crossings: f64,
    pub balance: f64,
}

impl Default for ScoreWeights {
    fn default() -> Self {
        ScoreWeights {
            length: 1.0,
            via: 1.0,
            drc: 1.0,
            smoothness: 1.0,
            crossings: 1.0,
            balance: 1.0,
        }
    }
}

/// Score a routed board on all 7 metrics.
///
/// Queries ECS entities for traces and vias, runs DRC, computes smoothness,
/// crossing count, layer balance, and a weighted composite score.
///
/// # Arguments
///
/// * `world` - Board world with routed traces (mutable for ECS queries and DRC)
/// * `rules` - Design rules for DRC checking
/// * `weights` - Weights for the composite score formula
///
/// # Returns
///
/// A [`RoutingScore`] with all 7 metrics populated.
/// # Prerequisite
///
/// The caller must have built the spatial index over the routed board, with
/// [`BoardWorld::rebuild_spatial_index_from_library`]. Both the DRC count and
/// the crossing count read that index, and an index sized from anything other
/// than the real footprints under-reports both.
pub fn score_board(
    world: &mut BoardWorld,
    rules: &DesignRules,
    weights: &ScoreWeights,
) -> RoutingScore {
    let _span = tracing::debug_span!("score_board").entered();

    // Collect trace data from ECS
    let traces: Vec<TraceData> = {
        let mut query = world.ecs_mut().query::<(Entity, &Trace)>();
        query
            .iter(world.ecs())
            .map(|(entity, trace)| TraceData {
                entity,
                segments: trace.segments.clone(),
                layer: trace.layer,
                net_id: trace.net_id,
            })
            .collect()
    };

    // 1. Total trace length
    let total_length: i64 = traces.iter().map(|t| t.total_length()).sum();
    let total_length = Nm(total_length);

    // 2. Via count
    let via_count: u32 = {
        let mut query = world.ecs_mut().query::<&Via>();
        query.iter(world.ecs()).count() as u32
    };

    // 3. DRC violations
    let drc_result = run_drc(world, rules);
    let drc_violations = drc_result.violation_count() as u32;
    // Copper touching copper, which is a different thing from a rule that
    // measured zero: `cypcb_drc::shorts` is guarded on the clearance kind, so
    // a via with no annular ring is not counted here as a short.
    let shorts = cypcb_drc::shorts(&drc_result.violations) as u32;
    let clearance_contacts = cypcb_drc::clearance_contacts(&drc_result.violations) as u32;
    // Read off the same run, not a second one: a separate `run_drc` costs
    // nearly what the whole of `score_board` does, 464 ms against 490 ms over
    // `multi_ic`'s thirteen variants.
    let count = |kind: ViolationKind| {
        drc_result
            .violations
            .iter()
            .filter(|v| v.kind == kind)
            .count() as u32
    };
    let unrouted_pins = count(ViolationKind::UnroutedPin);
    let net_splits = count(ViolationKind::NetSplit);

    // 4. Smoothness
    let smoothness = compute_smoothness(&traces);

    // 5. Crossings (rebuild spatial index to include traces)
    let crossings = compute_crossings(world, &traces);

    // 6. Layer balance
    let layer_balance = compute_layer_balance(
        &traces,
        world
            .board_info()
            .map(|(_, stack)| stack.count as usize)
            .unwrap_or(2),
    );

    // 7. Composite
    let board_diagonal = board_diagonal_nm(world);
    let composite = compute_composite(
        total_length,
        via_count,
        drc_violations,
        smoothness,
        crossings,
        layer_balance,
        board_diagonal,
        weights,
    );

    tracing::debug!(
        total_length_mm = total_length.0 as f64 / 1_000_000.0,
        via_count,
        drc_violations,
        smoothness,
        crossings,
        layer_balance,
        composite,
        "Board scoring complete"
    );

    RoutingScore {
        total_length,
        via_count,
        drc_violations,
        clearance_contacts,
        shorts,
        unrouted_pins,
        net_splits,
        smoothness,
        crossings,
        layer_balance,
        composite,
    }
}

// ============================================================================
// Internal data structures
// ============================================================================

use cypcb_world::components::trace::TraceSegment;
use cypcb_world::Layer;
use cypcb_world::NetId;

/// Collected trace data for metric computation.
struct TraceData {
    entity: Entity,
    segments: Vec<TraceSegment>,
    layer: Layer,
    net_id: Option<NetId>,
}

impl TraceData {
    fn total_length(&self) -> i64 {
        self.segments.iter().map(|s| s.length().0).sum()
    }
}

// ============================================================================
// Smoothness metric
// ============================================================================

/// Compute the angle penalty for a bend angle in radians.
///
/// Returns a value in [0.0, 1.0] measuring how far the angle deviates
/// from the nearest 45° multiple. 0.0 = on a 45° multiple (ideal),
/// 1.0 = maximally off (22.5° from nearest multiple).
pub(crate) fn angle_penalty(angle_rad: f64) -> f64 {
    let deg45 = std::f64::consts::FRAC_PI_4; // π/4 = 45°
                                             // Normalize angle to [0, π/4) range by taking modulo 45°
    let remainder = (angle_rad.abs() % deg45).min(deg45 - (angle_rad.abs() % deg45));
    // Max deviation from a 45° multiple is 22.5° = π/8
    let max_deviation = deg45 / 2.0;
    (remainder / max_deviation).min(1.0)
}

/// Compute smoothness across all traces.
///
/// Finds every point where two pieces of copper on the same net and layer
/// meet, measures the turn there, and returns `1.0 - mean penalty`. A turn at
/// a multiple of 45 degrees costs nothing; the penalty rises to 1.0 at 22.5
/// degrees off one.
///
/// **This reads 1.0 on every board the in-house router produces, and that is
/// now an answer rather than an accident.** The old version looked for bends
/// inside a single trace entity, and at that time `apply_routes` gave every
/// entity exactly one segment, so it never examined a single corner. The value
/// was the `total_bends == 0` default. Measuring properly gives 1.0 too,
/// because the router works on a 45-degree grid - but it would stop being 1.0
/// the moment anything laid copper off that grid, which is what a metric is
/// for.
///
/// `apply_routes` no longer shapes its entities that way: it collects segments
/// into one `Trace` per net and layer. That is not why this function is
/// correct. It regroups by net and layer itself, below, so whatever granularity
/// the router hands it does not reach the measurement - which is the property
/// worth having, and the reason the sentence above is written in the past
/// tense.
///
/// Edge cases:
/// - Empty board (no traces) → 1.0 (perfect)
/// - Copper on one net that never meets → not a bend, skipped
/// - Zero-length segments (start == end) → skipped
fn compute_smoothness(traces: &[TraceData]) -> f64 {
    // Bends live between trace entities, not inside them.
    //
    // This walked `trace.segments.windows(2)` and skipped any trace with fewer
    // than two segments. `apply_routes` built one entity per route segment at
    // the time, so every trace had exactly one segment, every trace was
    // skipped, `total_bends` stayed 0, and the function returned its 1.0
    // default. It reported a perfectly smooth board for every board ever
    // routed, on every fixture, in every table.
    //
    // `apply_routes` groups by net and layer now, so that particular shape is
    // gone - and this function does not depend on its being gone, because it
    // regroups below regardless.
    //
    // A bend is where two pieces of copper on the same net and layer meet at a
    // point. Grouped by net and layer first, because comparing every segment
    // against every other would be quadratic in the whole board rather than in
    // one net.
    let mut by_net_and_layer: std::collections::HashMap<(NetId, Layer), Vec<&TraceSegment>> =
        std::collections::HashMap::new();
    for trace in traces {
        // Copper on no net meets no other copper as the same net, so it bends
        // at no joint this walks.
        let Some(net) = trace.net_id else {
            continue;
        };
        for segment in &trace.segments {
            by_net_and_layer
                .entry((net, trace.layer))
                .or_default()
                .push(segment);
        }
    }

    let mut total_penalty = 0.0;
    let mut total_bends = 0u32;

    for segments in by_net_and_layer.values() {
        for (i, seg_a) in segments.iter().enumerate() {
            for seg_b in &segments[i + 1..] {
                let Some((from_a, joint, from_b)) = shared_corner(seg_a, seg_b) else {
                    continue;
                };

                // Both directions measured *away from the joint*, which is the
                // only way to read the turn. Using each segment's own
                // start-to-end direction reads a straight run as a reversal
                // whenever the router happened to emit the second segment
                // pointing back at the first.
                let a = (
                    (from_a.x.0 - joint.x.0) as f64,
                    (from_a.y.0 - joint.y.0) as f64,
                );
                let b = (
                    (from_b.x.0 - joint.x.0) as f64,
                    (from_b.y.0 - joint.y.0) as f64,
                );
                if (a.0 == 0.0 && a.1 == 0.0) || (b.0 == 0.0 && b.1 == 0.0) {
                    continue;
                }

                // Straight copper leaves the joint in opposite directions, so
                // the angle between them is π and the bend is zero.
                let between = (a.1.atan2(a.0) - b.1.atan2(b.0)).abs();
                let between = if between > std::f64::consts::PI {
                    2.0 * std::f64::consts::PI - between
                } else {
                    between
                };
                let bend = std::f64::consts::PI - between;

                total_penalty += angle_penalty(bend);
                total_bends += 1;
            }
        }
    }

    if total_bends == 0 {
        return 1.0;
    }

    1.0 - (total_penalty / total_bends as f64)
}

/// Where two segments meet, with the far end of each.
///
/// Returns `(far end of a, the joint, far end of b)`, or `None` when they do
/// not touch - two runs of the same net that never meet are two runs, not a
/// bend.
fn shared_corner(
    a: &TraceSegment,
    b: &TraceSegment,
) -> Option<(cypcb_core::Point, cypcb_core::Point, cypcb_core::Point)> {
    for (joint_a, far_a) in [(a.start, a.end), (a.end, a.start)] {
        for (joint_b, far_b) in [(b.start, b.end), (b.end, b.start)] {
            if joint_a == joint_b {
                return Some((far_a, joint_a, far_b));
            }
        }
    }
    None
}

// ============================================================================
// Crossing detection
// ============================================================================

/// Count same-layer inter-net segment crossings.
///
/// Uses the spatial index for efficient candidate selection. For each trace
/// segment, queries nearby segments on the same layer. Only counts crossings
/// between different nets (same-net junctions are intentional connections).
///
/// Uses canonical entity+segment pair ordering to avoid double-counting.
fn compute_crossings(world: &mut BoardWorld, traces: &[TraceData]) -> u32 {
    use cypcb_core::{Point, Rect};
    use std::collections::HashSet;

    // The caller owns the index. This used to rebuild it here, sizing every
    // component as a fixed 1mm box - which both discarded whatever the caller
    // had built and left the world holding an index that hides violations on
    // any component larger than a millimetre.

    // Build entity → (layer, net_id, segments) lookup
    let mut trace_lookup: std::collections::HashMap<Entity, &TraceData> =
        std::collections::HashMap::new();
    for td in traces {
        trace_lookup.insert(td.entity, td);
    }

    let mut crossings: u32 = 0;
    // Track checked pairs to avoid double-counting: (entity_a, seg_idx_a, entity_b, seg_idx_b)
    let mut checked: HashSet<(u32, usize, u32, usize)> = HashSet::new();

    for trace in traces {
        let layer_mask = trace.layer.to_copper_mask();

        for (seg_idx, seg) in trace.segments.iter().enumerate() {
            // Build query AABB around this segment
            let min_x = seg.start.x.0.min(seg.end.x.0);
            let min_y = seg.start.y.0.min(seg.end.y.0);
            let max_x = seg.start.x.0.max(seg.end.x.0);
            let max_y = seg.start.y.0.max(seg.end.y.0);

            let query_region = Rect::from_points(
                Point::new(Nm(min_x), Nm(min_y)),
                Point::new(Nm(max_x), Nm(max_y)),
            );

            // Query spatial index for nearby entities on same layer
            let candidates = world.query_region_on_layers(query_region, layer_mask);

            for candidate_entity in candidates {
                // Skip self
                if candidate_entity == trace.entity {
                    continue;
                }

                // Look up candidate trace data
                let candidate = match trace_lookup.get(&candidate_entity) {
                    Some(td) => td,
                    None => continue, // Not a trace entity (pad, component, etc.)
                };

                // Skip same-net (junctions, not crossings)
                if same_net(candidate.net_id, trace.net_id) {
                    continue;
                }

                // Check each candidate segment for intersection
                for (cand_seg_idx, cand_seg) in candidate.segments.iter().enumerate() {
                    // Canonical pair ordering to avoid double-counting
                    let pair = if trace.entity.index() < candidate_entity.index()
                        || (trace.entity.index() == candidate_entity.index()
                            && seg_idx < cand_seg_idx)
                    {
                        (
                            trace.entity.index(),
                            seg_idx,
                            candidate_entity.index(),
                            cand_seg_idx,
                        )
                    } else {
                        (
                            candidate_entity.index(),
                            cand_seg_idx,
                            trace.entity.index(),
                            seg_idx,
                        )
                    };

                    if !checked.insert(pair) {
                        continue;
                    }

                    // Use segment_distance to detect intersection (distance == 0)
                    let dist = segment_distance(
                        [seg.start.x.0, seg.start.y.0],
                        [seg.end.x.0, seg.end.y.0],
                        [cand_seg.start.x.0, cand_seg.start.y.0],
                        [cand_seg.end.x.0, cand_seg.end.y.0],
                    );

                    if dist == 0 {
                        crossings += 1;
                    }
                }
            }
        }
    }

    crossings
}

// ============================================================================
// Layer balance
// ============================================================================

/// Copper length on each layer that carries a trace, in nanometres: every
/// segment's length summed under the layer of the `Trace` holding it.
fn copper_length_per_layer(traces: &[TraceData]) -> std::collections::HashMap<Layer, i64> {
    let mut lengths = std::collections::HashMap::new();
    for trace in traces {
        *lengths.entry(trace.layer).or_insert(0) += trace.total_length();
    }
    lengths
}

/// Compute layer balance as the least copper length on a layer over the most.
///
/// Returns 1.0 for single-layer boards or boards with no traces.
fn compute_layer_balance(traces: &[TraceData], copper_layers: usize) -> f64 {
    if traces.is_empty() {
        return 1.0;
    }

    // Measured against the layers the board has, not the ones it happened to
    // use.
    //
    // This counted only the layers that carried copper, so a route that put
    // everything on the top of a two-layer board had one entry in the map,
    // min == max, and scored a perfect 1.0 - "single layer, balanced by
    // definition". On `led_blink` that is not hypothetical: the `Low-Via`
    // variant lays 0 vias and scores `balance 1.000`, while every variant that
    // actually spreads across both layers scores 0.200. The term rewarded the
    // opposite of its name in the one case where it varies most.
    //
    // Whether spreading is desirable at all is a separate question, and one
    // the composite already answers elsewhere - it charges per via. This
    // function's job is to say what it is named for.
    //
    // It also counted one per `Trace` entity, and `apply_routes_as` emits one
    // entity per net and layer, so the ratio read how many nets reached each
    // layer: one net holding nine tenths of the copper tied with one net
    // holding the rest. It weighs the copper now.
    let layers = copper_layers.max(1);
    let lengths = copper_length_per_layer(traces);

    let max_length = *lengths.values().max().unwrap_or(&0);
    if max_length == 0 {
        return 1.0;
    }

    // Unused layers count as zero, which is what makes a single-layer route on
    // a two-layer board score 0 rather than 1.
    let min_length = if lengths.len() < layers {
        0
    } else {
        *lengths.values().min().unwrap_or(&0)
    };

    min_length as f64 / max_length as f64
}

// ============================================================================
// Composite score
// ============================================================================

/// Get the board diagonal in nanometers for length normalization.
///
/// Returns a default of 100mm diagonal if no board is set.
fn board_diagonal_nm(world: &BoardWorld) -> f64 {
    if let Some((size, _)) = world.board_info() {
        let w = size.width.0 as f64;
        let h = size.height.0 as f64;
        (w * w + h * h).sqrt()
    } else {
        // Default: 100mm diagonal
        100_000_000.0
    }
}

/// Compute the weighted composite score. Lower = better.
///
/// Formula:
/// ```text
/// composite = w_length * (total_length / board_diagonal)
///           + w_via * via_count
///           + w_drc * drc_violations * 1000
///           + w_smoothness * (1.0 - smoothness) * 100
///           + w_crossings * crossings * 500
///           + w_balance * (1.0 - layer_balance) * 50
/// ```
#[allow(clippy::too_many_arguments)]
pub(crate) fn compute_composite(
    total_length: Nm,
    via_count: u32,
    drc_violations: u32,
    smoothness: f64,
    crossings: u32,
    layer_balance: f64,
    board_diagonal: f64,
    weights: &ScoreWeights,
) -> f64 {
    let norm_length = if board_diagonal > 0.0 {
        total_length.0 as f64 / board_diagonal
    } else {
        0.0
    };

    weights.length * norm_length
        + weights.via * via_count as f64
        + weights.drc * drc_violations as f64 * 1000.0
        + weights.smoothness * (1.0 - smoothness) * 100.0
        + weights.crossings * crossings as f64 * 500.0
        + weights.balance * (1.0 - layer_balance) * 50.0
}

// ============================================================================
// Unit tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use cypcb_core::{Nm, Point};
    use cypcb_world::components::trace::{Trace, TraceSegment, TraceSource};
    use cypcb_world::footprint::FootprintLibrary;
    use cypcb_world::Layer;
    use cypcb_world::NetId;

    // ====================================================================
    // Angle penalty tests
    // ====================================================================

    #[test]
    fn test_angle_penalty_0_degrees() {
        // 0° = on a 45° multiple (0° is a multiple of 45°)
        let penalty = angle_penalty(0.0);
        assert!(
            penalty.abs() < 1e-10,
            "0° should have zero penalty, got {penalty}"
        );
    }

    #[test]
    fn test_angle_penalty_45_degrees() {
        let penalty = angle_penalty(std::f64::consts::FRAC_PI_4);
        assert!(
            penalty.abs() < 1e-10,
            "45° should have zero penalty, got {penalty}"
        );
    }

    #[test]
    fn test_angle_penalty_90_degrees() {
        let penalty = angle_penalty(std::f64::consts::FRAC_PI_2);
        assert!(
            penalty.abs() < 1e-10,
            "90° should have zero penalty, got {penalty}"
        );
    }

    #[test]
    fn the_penalty_is_the_distance_to_the_nearest_45_degree_multiple() {
        // The form, worked by hand: how far the turn is from the nearest
        // multiple of 45 degrees, over the furthest it can be, which is 22.5.
        //
        //   23 deg -> min(23, 45 - 23) = 22   -> 22 / 22.5   = 0.977778
        //   10 deg -> min(10, 35)      = 10   -> 10 / 22.5   = 0.444444
        //    5 deg -> min(5, 40)       = 5    ->  5 / 22.5   = 0.222222
        //   40 deg -> min(40, 5)       = 5    ->  5 / 22.5   = 0.222222
        //
        // A band would let a wrong denominator through: 22/45 is 0.489 and
        // still "between 0 and 1", which is what this test used to assert.
        for (degrees, expected) in [
            (23.0_f64, 22.0 / 22.5),
            (10.0, 10.0 / 22.5),
            (5.0, 5.0 / 22.5),
            (40.0, 5.0 / 22.5),
        ] {
            let penalty = angle_penalty(degrees.to_radians());
            assert!(
                (penalty - expected).abs() < 1e-9,
                "{degrees} degrees is {expected} off a 45 degree multiple, not {penalty}"
            );
        }
    }

    #[test]
    fn test_angle_penalty_22_5_degrees() {
        // 22.5° is maximally between 0° and 45° → penalty = 1.0
        let angle = 22.5_f64.to_radians();
        let penalty = angle_penalty(angle);
        assert!(
            (penalty - 1.0).abs() < 1e-10,
            "22.5° should have max penalty 1.0, got {penalty}"
        );
    }

    #[test]
    fn test_angle_penalty_negative() {
        // Negative angles should be treated same as positive
        let penalty_pos = angle_penalty(std::f64::consts::FRAC_PI_4);
        let penalty_neg = angle_penalty(-std::f64::consts::FRAC_PI_4);
        assert!(
            (penalty_pos - penalty_neg).abs() < 1e-10,
            "Negative angles should have same penalty as positive"
        );
    }

    // ====================================================================
    // Layer balance tests
    // ====================================================================

    fn make_trace_data(layer: Layer, net_id: u32) -> TraceData {
        TraceData {
            entity: Entity::from_raw(net_id),
            segments: vec![TraceSegment::new(
                Point::from_mm(0.0, 0.0),
                Point::from_mm(10.0, 0.0),
            )],
            layer,
            net_id: Some(NetId::new(net_id)),
        }
    }

    #[test]
    fn test_layer_balance_empty() {
        assert!((compute_layer_balance(&[], 2) - 1.0).abs() < 1e-10);
    }

    #[test]
    fn test_layer_balance_single_layer() {
        let traces = vec![
            make_trace_data(Layer::TopCopper, 0),
            make_trace_data(Layer::TopCopper, 1),
            make_trace_data(Layer::TopCopper, 2),
        ];
        // Was "Single layer should be 1.0". Three traces on the top of a
        // two-layer board is the least balanced a board can be, and it scored
        // the same as a perfect split - see
        // `tests/layer_balance_means_what_it_says.rs` for what that did to the
        // variant ranking on `led_blink`.
        assert!(
            compute_layer_balance(&traces, 2).abs() < 1e-10,
            "one layer of two is not balanced"
        );
    }

    #[test]
    fn test_layer_balance_perfectly_balanced() {
        let traces = vec![
            make_trace_data(Layer::TopCopper, 0),
            make_trace_data(Layer::TopCopper, 1),
            make_trace_data(Layer::BottomCopper, 2),
            make_trace_data(Layer::BottomCopper, 3),
        ];
        assert!(
            (compute_layer_balance(&traces, 2) - 1.0).abs() < 1e-10,
            "2+2 should be perfectly balanced"
        );
    }

    #[test]
    fn test_layer_balance_imbalanced() {
        let traces = vec![
            make_trace_data(Layer::TopCopper, 0),
            make_trace_data(Layer::TopCopper, 1),
            make_trace_data(Layer::TopCopper, 2),
            make_trace_data(Layer::TopCopper, 3),
            make_trace_data(Layer::BottomCopper, 4),
        ];
        // 10 mm against 40 mm → balance = 0.25
        let balance = compute_layer_balance(&traces, 2);
        assert!(
            (balance - 0.25).abs() < 1e-10,
            "4:1 should be 0.25, got {balance}"
        );
    }

    // ====================================================================
    // Smoothness tests
    // ====================================================================

    #[test]
    fn test_smoothness_empty() {
        assert!((compute_smoothness(&[]) - 1.0).abs() < 1e-10);
    }

    #[test]
    fn test_smoothness_no_bends() {
        // Single segment trace — no bends
        let traces = vec![TraceData {
            entity: Entity::from_raw(0),
            segments: vec![TraceSegment::new(
                Point::from_mm(0.0, 0.0),
                Point::from_mm(10.0, 0.0),
            )],
            layer: Layer::TopCopper,
            net_id: Some(NetId::new(0)),
        }];
        assert!(
            (compute_smoothness(&traces) - 1.0).abs() < 1e-10,
            "No bends should be perfect smoothness"
        );
    }

    #[test]
    fn test_smoothness_90_degree_bend() {
        // Two segments forming a 90° bend — a 45° multiple, so no penalty
        let traces = vec![TraceData {
            entity: Entity::from_raw(0),
            segments: vec![
                TraceSegment::new(Point::from_mm(0.0, 0.0), Point::from_mm(10.0, 0.0)),
                TraceSegment::new(Point::from_mm(10.0, 0.0), Point::from_mm(10.0, 10.0)),
            ],
            layer: Layer::TopCopper,
            net_id: Some(NetId::new(0)),
        }];
        let smoothness = compute_smoothness(&traces);
        assert!(
            (smoothness - 1.0).abs() < 1e-10,
            "90° bend is a 45° multiple → perfect smoothness, got {smoothness}"
        );
    }

    #[test]
    fn test_smoothness_45_degree_bend() {
        // Horizontal then 45° diagonal — 45° bend, a 45° multiple
        let traces = vec![TraceData {
            entity: Entity::from_raw(0),
            segments: vec![
                TraceSegment::new(Point::from_mm(0.0, 0.0), Point::from_mm(10.0, 0.0)),
                TraceSegment::new(Point::from_mm(10.0, 0.0), Point::from_mm(20.0, 10.0)),
            ],
            layer: Layer::TopCopper,
            net_id: Some(NetId::new(0)),
        }];
        let smoothness = compute_smoothness(&traces);
        assert!(
            (smoothness - 1.0).abs() < 1e-10,
            "45° bend should be perfect, got {smoothness}"
        );
    }

    #[test]
    fn test_smoothness_zero_length_segment_skipped() {
        // Zero-length segment should be skipped, not cause panic
        let traces = vec![TraceData {
            entity: Entity::from_raw(0),
            segments: vec![
                TraceSegment::new(Point::from_mm(0.0, 0.0), Point::from_mm(10.0, 0.0)),
                TraceSegment::new(Point::from_mm(10.0, 0.0), Point::from_mm(10.0, 0.0)), // zero-length
                TraceSegment::new(Point::from_mm(10.0, 0.0), Point::from_mm(10.0, 10.0)),
            ],
            layer: Layer::TopCopper,
            net_id: Some(NetId::new(0)),
        }];
        let smoothness = compute_smoothness(&traces);
        // Should not panic, and the valid bend (0° to 90°) should still be computed
        assert!(
            (0.0..=1.0).contains(&smoothness),
            "Smoothness with zero-length segment should be in [0,1], got {smoothness}"
        );
    }

    // ====================================================================
    // Composite formula tests
    // ====================================================================

    #[test]
    fn test_composite_all_zero() {
        let composite = compute_composite(
            Nm(0),         // length
            0,             // vias
            0,             // drc
            1.0,           // smoothness (perfect)
            0,             // crossings
            1.0,           // balance (perfect)
            100_000_000.0, // diagonal
            &ScoreWeights::default(),
        );
        assert!(
            composite.abs() < 1e-10,
            "Perfect board should have zero composite, got {composite}"
        );
    }

    #[test]
    fn test_composite_length_contributes() {
        let diagonal = 100_000_000.0; // 100mm
        let weights = ScoreWeights::default();

        let composite = compute_composite(
            Nm(100_000_000), // 100mm length = 1.0 normalized
            0,
            0,
            1.0,
            0,
            1.0,
            diagonal,
            &weights,
        );
        assert!(
            (composite - 1.0).abs() < 1e-10,
            "100mm length / 100mm diagonal = 1.0 contribution, got {composite}"
        );
    }

    #[test]
    fn test_composite_via_contributes() {
        let composite = compute_composite(
            Nm(0),
            5,
            0,
            1.0,
            0,
            1.0,
            100_000_000.0,
            &ScoreWeights::default(),
        );
        assert!(
            (composite - 5.0).abs() < 1e-10,
            "5 vias with weight 1.0 = 5.0, got {composite}"
        );
    }

    #[test]
    fn test_composite_drc_contributes() {
        let composite = compute_composite(
            Nm(0),
            0,
            3,
            1.0,
            0,
            1.0,
            100_000_000.0,
            &ScoreWeights::default(),
        );
        assert!(
            (composite - 3000.0).abs() < 1e-10,
            "3 DRC violations × 1000 = 3000, got {composite}"
        );
    }

    #[test]
    fn test_composite_lower_is_better() {
        let weights = ScoreWeights::default();
        let diagonal = 100_000_000.0;

        let good = compute_composite(Nm(50_000_000), 2, 0, 0.95, 0, 0.9, diagonal, &weights);
        let bad = compute_composite(Nm(200_000_000), 10, 5, 0.5, 3, 0.3, diagonal, &weights);
        assert!(
            good < bad,
            "Better routing should have lower composite: good={good} bad={bad}"
        );
    }

    // ====================================================================
    // RoutingScore JSON serialization
    // ====================================================================

    #[test]
    fn test_routing_score_serialization() {
        let score = RoutingScore {
            total_length: Nm::from_mm(100.0),
            via_count: 5,
            drc_violations: 0,
            clearance_contacts: 0,
            shorts: 0,
            unrouted_pins: 0,
            net_splits: 0,
            smoothness: 0.95,
            crossings: 1,
            layer_balance: 0.8,
            composite: 42.5,
        };

        let json = serde_json::to_string(&score).expect("RoutingScore should serialize to JSON");
        assert!(
            json.contains("\"via_count\":5"),
            "JSON should contain via_count"
        );
        assert!(
            json.contains("\"smoothness\":0.95"),
            "JSON should contain smoothness"
        );
        assert!(
            json.contains("\"composite\":42.5"),
            "JSON should contain composite"
        );
    }

    #[test]
    fn crossings_over_a_turned_part_are_counted_the_same() {
        // The crossing count asks the spatial index for nearby copper and
        // keeps only traces, so a part in the index - turned or not - must
        // not change it. Two traces on two nets cross over pad 2 of a bar
        // whose pads are 6mm apart on a 7mm by 1mm courtyard.
        use cypcb_core::Rect;
        use cypcb_world::components::{
            FootprintRef, NetConnections, PadShape, Position, RefDes, Rotation, Value,
        };
        use cypcb_world::footprint::{Footprint, PadDef};

        let pad = |number: &str, x: f64| PadDef {
            hole_offset: None,
            number: number.to_string(),
            shape: PadShape::Rect,
            position: Point::from_mm(x, 0.0),
            size: (Nm::from_mm(0.6), Nm::from_mm(0.6)),
            drill: None,
            slot: None,
            layers: vec![Layer::TopCopper],
            mask_margin: None,
            paste: Default::default(),
            clearance: None,
            drawn: Vec::new(),
            rotation: Rotation::ZERO,
        };
        let courtyard = Rect::from_center_size(Point::ORIGIN, (Nm::from_mm(7.0), Nm::from_mm(1.0)));
        let mut library = FootprintLibrary::new();
        library.register(
            Footprint {
                placement_origin: None,
                name: "BAR".to_string(),
                description: "two pads 6mm apart".to_string(),
                pads: vec![pad("1", -3.0), pad("2", 3.0)],
                bounds: courtyard,
                courtyard,
                silk: Vec::new(),
            }
            .expect_pads_in_courtyard(),
        );

        let mut counted = Vec::new();
        for degrees in [0.0_f64, 90.0, 45.0] {
            let mut world = BoardWorld::new();
            world.set_board("t".to_string(), (Nm::from_mm(20.0), Nm::from_mm(20.0)), 2);
            world.spawn_component(
                RefDes::new("U1"),
                Value::new("bar"),
                Position::from_mm(10.0, 10.0),
                Rotation::from_degrees(degrees),
                FootprintRef::new("BAR"),
                NetConnections::new(),
            );
            let (sin, cos) = degrees.to_radians().sin_cos();
            let (x, y) = (10.0 + 3.0 * cos, 10.0 + 3.0 * sin);
            for (net, from, to) in [
                (1, Point::from_mm(x - 1.0, y), Point::from_mm(x + 1.0, y)),
                (2, Point::from_mm(x, y - 1.0), Point::from_mm(x, y + 1.0)),
            ] {
                world.spawn_entity(Trace {
                    segments: vec![TraceSegment::new(from, to)],
                    width: Nm::from_mm(0.1),
                    layer: Layer::TopCopper,
                    net_id: Some(NetId::new(net)),
                    locked: false,
                    source: TraceSource::Manual,
                });
            }
            world.rebuild_spatial_index_from_library(&library);
            let score = score_board(
                &mut world,
                &DesignRules::default(),
                &ScoreWeights::default(),
            );
            counted.push((degrees, score.crossings));
        }
        assert_eq!(counted, vec![(0.0, 1), (90.0, 1), (45.0, 1)]);
    }

    // ====================================================================
    // score_board integration (unit-level with mock world)
    // ====================================================================

    #[test]
    fn test_score_board_empty_world() {
        let mut world = BoardWorld::new();
        world.set_board(
            "Empty".to_string(),
            (Nm::from_mm(50.0), Nm::from_mm(30.0)),
            2,
        );

        let rules = DesignRules::default();
        world.rebuild_spatial_index_from_library(&FootprintLibrary::new());
        let score = score_board(&mut world, &rules, &ScoreWeights::default());

        assert_eq!(score.total_length, Nm(0), "Empty board has zero length");
        assert_eq!(score.via_count, 0, "Empty board has zero vias");
        assert_eq!(score.crossings, 0, "Empty board has zero crossings");
        assert!(
            (score.smoothness - 1.0).abs() < 1e-10,
            "Empty board has perfect smoothness"
        );
        assert!(
            (score.layer_balance - 1.0).abs() < 1e-10,
            "Empty board has perfect balance"
        );
        assert!(
            score.composite.abs() < 1e-10,
            "Empty board has zero composite"
        );
    }

    #[test]
    fn test_score_board_with_traces() {
        let mut world = BoardWorld::new();
        world.set_board(
            "Test".to_string(),
            (Nm::from_mm(100.0), Nm::from_mm(100.0)),
            2,
        );

        // Spawn a simple trace
        let trace = Trace {
            segments: vec![
                TraceSegment::new(Point::from_mm(0.0, 0.0), Point::from_mm(10.0, 0.0)),
                TraceSegment::new(Point::from_mm(10.0, 0.0), Point::from_mm(10.0, 10.0)),
            ],
            width: Nm::from_mm(0.2),
            layer: Layer::TopCopper,
            net_id: Some(NetId::new(1)),
            locked: false,
            source: TraceSource::Manual,
        };
        world.spawn_entity(trace);

        let rules = DesignRules::default();
        world.rebuild_spatial_index_from_library(&FootprintLibrary::new());
        let score = score_board(&mut world, &rules, &ScoreWeights::default());

        // 10mm + 10mm = 20mm
        assert_eq!(score.total_length, Nm::from_mm(20.0));
        assert_eq!(score.via_count, 0);
        assert!(score.smoothness > 0.0 && score.smoothness <= 1.0);
        // Both traces are on the top of a two-layer board, so the bottom
        // carries nothing and the balance is zero. This read `1.0` while the
        // metric counted only the layers that had copper on them.
        assert!(score.layer_balance.abs() < 1e-10);
        // Composite should be > 0 (we have length)
        assert!(score.composite > 0.0);
    }

    #[test]
    fn test_score_board_with_vias() {
        let mut world = BoardWorld::new();
        world.set_board(
            "Test".to_string(),
            (Nm::from_mm(50.0), Nm::from_mm(50.0)),
            2,
        );

        // Spawn vias
        let via1 = Via::new(Point::from_mm(10.0, 10.0), NetId::new(1));
        let via2 = Via::new(Point::from_mm(20.0, 20.0), NetId::new(1));
        world.spawn_entity(via1);
        world.spawn_entity(via2);

        let rules = DesignRules::default();
        world.rebuild_spatial_index_from_library(&FootprintLibrary::new());
        let score = score_board(&mut world, &rules, &ScoreWeights::default());

        assert_eq!(score.via_count, 2);
    }

    // ====================================================================
    // Crossing detection unit test
    // ====================================================================

    #[test]
    fn test_crossings_different_nets() {
        let mut world = BoardWorld::new();
        world.set_board(
            "Test".to_string(),
            (Nm::from_mm(50.0), Nm::from_mm(50.0)),
            2,
        );

        // Two crossing traces on same layer, different nets (X shape)
        let t1 = Trace {
            segments: vec![TraceSegment::new(
                Point::from_mm(0.0, 0.0),
                Point::from_mm(10.0, 10.0),
            )],
            width: Nm::from_mm(0.2),
            layer: Layer::TopCopper,
            net_id: Some(NetId::new(1)),
            locked: false,
            source: TraceSource::Manual,
        };
        let t2 = Trace {
            segments: vec![TraceSegment::new(
                Point::from_mm(0.0, 10.0),
                Point::from_mm(10.0, 0.0),
            )],
            width: Nm::from_mm(0.2),
            layer: Layer::TopCopper,
            net_id: Some(NetId::new(2)),
            locked: false,
            source: TraceSource::Manual,
        };

        world.spawn_entity(t1);
        world.spawn_entity(t2);

        let rules = DesignRules::default();
        world.rebuild_spatial_index_from_library(&FootprintLibrary::new());
        let score = score_board(&mut world, &rules, &ScoreWeights::default());

        assert!(
            score.crossings >= 1,
            "Two crossing traces on same layer, different nets should have >=1 crossing, got {}",
            score.crossings
        );
    }

    #[test]
    fn a_sharp_joint_between_runs_on_no_net_is_not_a_bend() {
        // Two straight runs that end at one point and leave it 22 degrees
        // apart. On one net that is a sharp bend and costs smoothness; on no
        // net they are not the same copper, so they do not meet as a bend.
        let smoothness = |net: Option<NetId>| {
            let mut world = BoardWorld::new();
            world.set_board(
                "Test".to_string(),
                (Nm::from_mm(50.0), Nm::from_mm(50.0)),
                2,
            );
            for (from, to) in [((0.0, 0.0), (10.0, 0.0)), ((10.0, 0.0), (0.0, 4.0))] {
                world.spawn_entity(Trace {
                    segments: vec![TraceSegment::new(
                        Point::from_mm(from.0, from.1),
                        Point::from_mm(to.0, to.1),
                    )],
                    width: Nm::from_mm(0.2),
                    layer: Layer::TopCopper,
                    net_id: net,
                    locked: false,
                    source: TraceSource::Manual,
                });
            }
            world.rebuild_spatial_index_from_library(&FootprintLibrary::new());
            score_board(
                &mut world,
                &DesignRules::default(),
                &ScoreWeights::default(),
            )
            .smoothness
        };
        assert!(smoothness(Some(NetId::new(0))) < 1.0, "the control");
        assert!((smoothness(None) - 1.0).abs() < 1e-10);
    }

    #[test]
    fn crossings_between_copper_on_no_net_are_counted() {
        // An X of two traces that are both on no net. They are not the same
        // net as each other, so this is a crossing, not a junction. Compared
        // with `==` the pair of `None` read equal and it was not counted.
        let mut world = BoardWorld::new();
        world.set_board(
            "Test".to_string(),
            (Nm::from_mm(50.0), Nm::from_mm(50.0)),
            2,
        );
        for (from, to) in [((0.0, 0.0), (10.0, 10.0)), ((0.0, 10.0), (10.0, 0.0))] {
            world.spawn_entity(Trace {
                segments: vec![TraceSegment::new(
                    Point::from_mm(from.0, from.1),
                    Point::from_mm(to.0, to.1),
                )],
                width: Nm::from_mm(0.2),
                layer: Layer::TopCopper,
                net_id: None,
                locked: false,
                source: TraceSource::Manual,
            });
        }
        world.rebuild_spatial_index_from_library(&FootprintLibrary::new());
        let score = score_board(
            &mut world,
            &DesignRules::default(),
            &ScoreWeights::default(),
        );
        assert!(score.crossings >= 1, "got {}", score.crossings);
    }

    #[test]
    fn test_crossings_same_net_not_counted() {
        let mut world = BoardWorld::new();
        world.set_board(
            "Test".to_string(),
            (Nm::from_mm(50.0), Nm::from_mm(50.0)),
            2,
        );

        // Two crossing traces on same layer, same net (junction)
        let t1 = Trace {
            segments: vec![TraceSegment::new(
                Point::from_mm(0.0, 0.0),
                Point::from_mm(10.0, 10.0),
            )],
            width: Nm::from_mm(0.2),
            layer: Layer::TopCopper,
            net_id: Some(NetId::new(1)),
            locked: false,
            source: TraceSource::Manual,
        };
        let t2 = Trace {
            segments: vec![TraceSegment::new(
                Point::from_mm(0.0, 10.0),
                Point::from_mm(10.0, 0.0),
            )],
            width: Nm::from_mm(0.2),
            layer: Layer::TopCopper,
            net_id: Some(NetId::new(1)), // Same net
            locked: false,
            source: TraceSource::Manual,
        };

        world.spawn_entity(t1);
        world.spawn_entity(t2);

        let rules = DesignRules::default();
        world.rebuild_spatial_index_from_library(&FootprintLibrary::new());
        let score = score_board(&mut world, &rules, &ScoreWeights::default());

        assert_eq!(
            score.crossings, 0,
            "Same-net crossings should not be counted"
        );
    }

    #[test]
    fn test_crossings_different_layers_not_counted() {
        let mut world = BoardWorld::new();
        world.set_board(
            "Test".to_string(),
            (Nm::from_mm(50.0), Nm::from_mm(50.0)),
            2,
        );

        // Two crossing traces on different layers, different nets
        let t1 = Trace {
            segments: vec![TraceSegment::new(
                Point::from_mm(0.0, 0.0),
                Point::from_mm(10.0, 10.0),
            )],
            width: Nm::from_mm(0.2),
            layer: Layer::TopCopper,
            net_id: Some(NetId::new(1)),
            locked: false,
            source: TraceSource::Manual,
        };
        let t2 = Trace {
            segments: vec![TraceSegment::new(
                Point::from_mm(0.0, 10.0),
                Point::from_mm(10.0, 0.0),
            )],
            width: Nm::from_mm(0.2),
            layer: Layer::BottomCopper, // Different layer
            net_id: Some(NetId::new(2)),
            locked: false,
            source: TraceSource::Manual,
        };

        world.spawn_entity(t1);
        world.spawn_entity(t2);

        let rules = DesignRules::default();
        world.rebuild_spatial_index_from_library(&FootprintLibrary::new());
        let score = score_board(&mut world, &rules, &ScoreWeights::default());

        assert_eq!(
            score.crossings, 0,
            "Different-layer crossings should not be counted"
        );
    }

    /// **R-12's table states four multipliers and nothing was reading two of
    /// them.** `a_crossing_is_charged_twice` holds the 1000 and the 500 by
    /// computing its own expected difference; the 100 on the smoothness
    /// shortfall and the 50 on the layer-balance shortfall were stated in the
    /// canon, written here, and read by nothing. Each one is taken by moving a
    /// single input and asking what the composite charged for it.
    ///
    /// The zero baseline is asserted rather than assumed: every figure below is
    /// a difference from it, and a baseline that quietly stopped being zero
    /// would leave four differences that still look right.
    #[test]
    fn the_composite_charges_each_term_the_multiplier_the_canon_states() {
        let weights = ScoreWeights::default();
        let composite = |drc: u32, smoothness: f64, crossings: u32, balance: f64| {
            compute_composite(Nm(0), 0, drc, smoothness, crossings, balance, 0.0, &weights)
        };

        let baseline = composite(0, 1.0, 0, 1.0);
        assert_eq!(
            baseline, 0.0,
            "a board with no length, no vias, nothing wrong and a perfect \
             smoothness and balance has to score zero, or the four differences \
             below are measured against something"
        );

        let charged: &[(&str, f64, f64)] = &[
            ("a DRC violation", composite(1, 1.0, 0, 1.0), 1000.0),
            ("a crossing", composite(0, 1.0, 1, 1.0), 500.0),
            (
                "the whole smoothness shortfall",
                composite(0, 0.0, 0, 1.0),
                100.0,
            ),
            (
                "the whole layer-balance shortfall",
                composite(0, 1.0, 0, 0.0),
                50.0,
            ),
        ];

        for (what, scored, stated) in charged {
            let charged_for_it = scored - baseline;
            println!("composite charges {charged_for_it} for {what}");
            assert!(
                (charged_for_it - stated).abs() < 1e-9,
                "R-12 says the composite charges {stated} for {what} and it charged \
                 {charged_for_it}. Either the weight moved and the canon's table has to \
                 move with it, or the term stopped being multiplied at all."
            );
        }
    }
}
