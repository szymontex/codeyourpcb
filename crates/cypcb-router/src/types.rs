//! Routing result types.
//!
//! Types for representing autorouting results from FreeRouting.

use cypcb_core::{Nm, Point};
use cypcb_world::{Layer, NetId};
use serde::Serialize;

/// Status of the routing operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum RoutingStatus {
    /// All nets successfully routed.
    Complete,
    /// Some nets could not be routed.
    Partial {
        /// Number of two-pin connections that could not be routed.
        ///
        /// Connections, not nets: a net short of three of them counts three.
        /// The two numbers were conflated until 2026-09-11, when every producer
        /// put `unrouted.len()` here - a count of nets - into a field whose
        /// own documentation said connections.
        unrouted_count: usize,
    },
    /// Routing failed completely.
    Failed {
        /// Error message or reason for failure.
        reason: String,
    },
}

impl RoutingStatus {
    /// Check if routing completed successfully.
    pub fn is_complete(&self) -> bool {
        matches!(self, RoutingStatus::Complete)
    }

    /// Check if routing failed.
    pub fn is_failed(&self) -> bool {
        matches!(self, RoutingStatus::Failed { .. })
    }
}

/// A single routed trace segment.
///
/// Represents a wire segment from the autorouter output.
/// Multiple segments form a complete trace path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RouteSegment {
    /// The net this segment belongs to.
    pub net_id: NetId,
    /// Which copper layer this segment is on.
    pub layer: Layer,
    /// Trace width in nanometers.
    pub width: Nm,
    /// Start point of the segment.
    pub start: Point,
    /// End point of the segment.
    pub end: Point,
}

impl RouteSegment {
    /// Create a new route segment.
    pub fn new(net_id: NetId, layer: Layer, width: Nm, start: Point, end: Point) -> Self {
        RouteSegment {
            net_id,
            layer,
            width,
            start,
            end,
        }
    }

    /// Calculate the length of this segment in nanometers.
    pub fn length(&self) -> Nm {
        let dx = self.end.x.0 - self.start.x.0;
        let dy = self.end.y.0 - self.start.y.0;

        // Use i128 to prevent overflow during squared calculation
        let dx_squared = (dx as i128) * (dx as i128);
        let dy_squared = (dy as i128) * (dy as i128);

        let sum = dx_squared + dy_squared;
        let length = (sum as f64).sqrt() as i64;

        Nm(length)
    }
}

/// A via placement from the autorouter.
///
/// Vias connect traces between different copper layers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ViaPlacement {
    /// The net this via belongs to.
    pub net_id: NetId,
    /// Center position of the via.
    pub position: Point,
    /// Drill hole diameter in nanometers.
    pub drill: Nm,
    /// Total via diameter including the annular ring.
    ///
    /// A file states this and the model has a field for it, but this type did
    /// not - so `(size ...)` could not reach `Via` and `apply_routes` computed
    /// `drill * 2` instead, with the comment "Default annular ring". A 0.6/0.3
    /// via came home right by coincidence, because it happens to be 2:1; any
    /// other ring came home with a number nobody chose.
    pub outer_diameter: Nm,
    /// Upper layer connection (typically TopCopper).
    pub start_layer: Layer,
    /// Lower layer connection (typically BottomCopper).
    pub end_layer: Layer,
}

impl ViaPlacement {
    /// Create a new via placement.
    pub fn new(
        net_id: NetId,
        position: Point,
        drill: Nm,
        start_layer: Layer,
        end_layer: Layer,
    ) -> Self {
        // Twice the drill is this project's own ring for a via it places
        // itself, which is a choice rather than an invention: nothing else
        // states a size for a hole the router just decided to make. It is not
        // a default for a via that came out of a file - that one states its
        // size, and `from_file` is how it says so.
        Self::from_file(
            net_id,
            position,
            drill,
            Nm(drill.0 * 2),
            start_layer,
            end_layer,
        )
    }

    /// A via whose size the board file states.
    #[allow(clippy::too_many_arguments)]
    pub fn from_file(
        net_id: NetId,
        position: Point,
        drill: Nm,
        outer_diameter: Nm,
        start_layer: Layer,
        end_layer: Layer,
    ) -> Self {
        ViaPlacement {
            net_id,
            position,
            drill,
            outer_diameter,
            start_layer,
            end_layer,
        }
    }

    /// Create a through-hole via (top to bottom copper).
    pub fn through_hole(net_id: NetId, position: Point, drill: Nm) -> Self {
        Self::new(
            net_id,
            position,
            drill,
            Layer::TopCopper,
            Layer::BottomCopper,
        )
    }
}

/// Result of an autorouting operation.
///
/// Contains the routing status and all generated routes and vias.
#[derive(Debug, Clone, Serialize)]
pub struct RoutingResult {
    /// Status of the routing operation.
    pub status: RoutingStatus,
    /// Generated trace segments.
    pub routes: Vec<RouteSegment>,
    /// Generated via placements.
    pub vias: Vec<ViaPlacement>,
    /// The copper on either side of the smoother, when it ran.
    ///
    /// Read by the benchmark, which holds the smoother to never adding a
    /// piece to a net, and by nothing else - so it is not serialized.
    #[serde(skip)]
    pub smoothing: Option<Box<SmoothingSnapshot>>,
    /// Connections the routing left open and the router can still lay.
    ///
    /// Not among `routes` and `vias`, and not taken off the count of `status`:
    /// routings are compared, and repaired, on what they negotiated.
    /// [`finished`](Self::finished) adds them once one has been chosen.
    #[serde(skip)]
    pub finishing: Option<Box<Finishing>>,
}

/// Copper that closes connections a routing left open, and touches nothing.
#[derive(Debug, Clone)]
pub struct Finishing {
    /// The segments to add.
    pub routes: Vec<RouteSegment>,
    /// The vias to add.
    pub vias: Vec<ViaPlacement>,
    /// How many open connections they close.
    pub connections: usize,
    /// Whether the routing is complete once every connection is closed. It is
    /// not while two of its nets share copper.
    pub clean: bool,
}

/// The copper just before and just after the smoother.
///
/// Kept so a board routed once can be measured twice: whatever the smoother
/// did is the difference between `before` and `after` with the same vias, and
/// no second routing, which would lay different copper, is needed to see it.
#[derive(Debug, Clone)]
pub struct SmoothingSnapshot {
    /// The segments as the router laid them.
    pub before: Vec<RouteSegment>,
    /// The same segments as the smoother returned them, before the via
    /// optimizer touches anything.
    pub after: Vec<RouteSegment>,
    /// The vias as the router placed them. The smoother holds them in place.
    pub vias: Vec<ViaPlacement>,
}

impl RoutingResult {
    /// Create a successful routing result.
    pub fn complete(routes: Vec<RouteSegment>, vias: Vec<ViaPlacement>) -> Self {
        RoutingResult {
            status: RoutingStatus::Complete,
            routes,
            vias,
            smoothing: None,
            finishing: None,
        }
    }

    /// Create a partial routing result.
    pub fn partial(
        routes: Vec<RouteSegment>,
        vias: Vec<ViaPlacement>,
        unrouted_count: usize,
    ) -> Self {
        RoutingResult {
            status: RoutingStatus::Partial { unrouted_count },
            routes,
            vias,
            smoothing: None,
            finishing: None,
        }
    }

    /// Create a failed routing result.
    pub fn failed(reason: impl Into<String>) -> Self {
        RoutingResult {
            status: RoutingStatus::Failed {
                reason: reason.into(),
            },
            routes: Vec::new(),
            vias: Vec::new(),
            smoothing: None,
            finishing: None,
        }
    }

    /// The same routing with the connections in `finishing` laid.
    pub fn finished(mut self) -> Self {
        let Some(finishing) = self.finishing.take() else {
            return self;
        };
        self.routes.extend(finishing.routes);
        self.vias.extend(finishing.vias);
        if let RoutingStatus::Partial { unrouted_count } = self.status {
            let open = unrouted_count.saturating_sub(finishing.connections);
            self.status = if open == 0 && finishing.clean {
                RoutingStatus::Complete
            } else {
                RoutingStatus::Partial {
                    unrouted_count: open,
                }
            };
        }
        self
    }

    /// Check if routing completed successfully.
    pub fn is_complete(&self) -> bool {
        self.status.is_complete()
    }

    /// Get the total number of route segments.
    pub fn route_count(&self) -> usize {
        self.routes.len()
    }

    /// Get the total number of vias.
    pub fn via_count(&self) -> usize {
        self.vias.len()
    }

    /// Calculate the total routed wire length.
    pub fn total_length(&self) -> Nm {
        let total: i64 = self.routes.iter().map(|r| r.length().0).sum();
        Nm(total)
    }
}

impl Default for RoutingResult {
    fn default() -> Self {
        RoutingResult {
            status: RoutingStatus::Complete,
            routes: Vec::new(),
            vias: Vec::new(),
            smoothing: None,
            finishing: None,
        }
    }
}

/// Quality metrics for routing results.
///
/// Used to evaluate the "satisfaction score" of a routing solution.
/// Lower values generally indicate better routing quality.
///
/// # Example
///
/// ```
/// use cypcb_router::types::RoutingMetrics;
/// use cypcb_core::Nm;
///
/// let metrics = RoutingMetrics {
///     total_length: Nm::from_mm(150.0),
///     via_count: 5,
///     layer_changes: 5,
///     unrouted_connections: 0,
/// };
///
/// assert!(metrics.is_complete());
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoutingMetrics {
    /// Total routed wire length in nanometers.
    pub total_length: Nm,

    /// Number of vias used.
    pub via_count: u32,

    /// Number of layer changes (equals via_count for simple designs).
    pub layer_changes: u32,

    /// Number of nets that could not be routed.
    pub unrouted_connections: u32,
}

impl RoutingMetrics {
    /// Check if all nets were successfully routed.
    pub fn is_complete(&self) -> bool {
        self.unrouted_connections == 0
    }

    /// Calculate a simple quality score (lower is better).
    ///
    /// Scoring formula:
    /// - Base: total_length in mm
    /// - Penalty: +5mm per via
    /// - Penalty: +1000mm per unrouted connection
    ///
    /// This provides a rough measure for comparing routing solutions.
    pub fn quality_score(&self) -> f64 {
        let length_mm = self.total_length.0 as f64 / 1_000_000.0;
        let via_penalty = self.via_count as f64 * 5.0;
        let unrouted_penalty = self.unrouted_connections as f64 * 1000.0;

        length_mm + via_penalty + unrouted_penalty
    }
}

/// Calculate routing metrics from a RoutingResult.
///
/// # Example
///
/// ```
/// use cypcb_router::types::{RoutingResult, RouteSegment, ViaPlacement, calculate_metrics};
/// use cypcb_world::{Layer, NetId};
/// use cypcb_core::{Nm, Point};
///
/// let routes = vec![
///     RouteSegment::new(NetId::new(0), Layer::TopCopper, Nm::from_mm(0.2),
///         Point::from_mm(0.0, 0.0), Point::from_mm(10.0, 0.0)),
/// ];
/// let vias = vec![
///     ViaPlacement::through_hole(NetId::new(0), Point::from_mm(10.0, 0.0), Nm::from_mm(0.3)),
/// ];
///
/// let result = RoutingResult::complete(routes, vias);
/// let metrics = calculate_metrics(&result);
///
/// assert_eq!(metrics.via_count, 1);
/// assert_eq!(metrics.total_length, Nm::from_mm(10.0));
/// ```
pub fn calculate_metrics(result: &RoutingResult) -> RoutingMetrics {
    let total_length = result.total_length();
    let via_count = result.vias.len() as u32;

    // Count layer changes (each via represents a layer change)
    let layer_changes = via_count;

    // Connections, not nets - see `RoutingStatus::Partial`.
    let unrouted_connections = match &result.status {
        RoutingStatus::Complete => 0,
        RoutingStatus::Partial { unrouted_count } => *unrouted_count as u32,
        RoutingStatus::Failed { .. } => u32::MAX, // Unknown, assume worst
    };

    RoutingMetrics {
        total_length,
        via_count,
        layer_changes,
        unrouted_connections,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_routing_status() {
        assert!(RoutingStatus::Complete.is_complete());
        assert!(!RoutingStatus::Complete.is_failed());

        let partial = RoutingStatus::Partial { unrouted_count: 5 };
        assert!(!partial.is_complete());
        assert!(!partial.is_failed());

        let failed = RoutingStatus::Failed {
            reason: "timeout".into(),
        };
        assert!(!failed.is_complete());
        assert!(failed.is_failed());
    }

    #[test]
    fn test_route_segment() {
        let seg = RouteSegment::new(
            NetId::new(0),
            Layer::TopCopper,
            Nm::from_mm(0.2),
            Point::from_mm(0.0, 0.0),
            Point::from_mm(10.0, 0.0),
        );

        assert_eq!(seg.net_id, NetId::new(0));
        assert_eq!(seg.layer, Layer::TopCopper);
        assert_eq!(seg.width, Nm::from_mm(0.2));
        assert_eq!(seg.length(), Nm::from_mm(10.0));
    }

    #[test]
    fn test_route_segment_diagonal() {
        // 3-4-5 triangle
        let seg = RouteSegment::new(
            NetId::new(0),
            Layer::TopCopper,
            Nm::from_mm(0.2),
            Point::from_mm(0.0, 0.0),
            Point::from_mm(3.0, 4.0),
        );

        assert_eq!(seg.length(), Nm::from_mm(5.0));
    }

    #[test]
    fn test_via_placement() {
        let via =
            ViaPlacement::through_hole(NetId::new(1), Point::from_mm(5.0, 5.0), Nm::from_mm(0.3));

        assert_eq!(via.net_id, NetId::new(1));
        assert_eq!(via.position, Point::from_mm(5.0, 5.0));
        assert_eq!(via.drill, Nm::from_mm(0.3));
        assert_eq!(via.start_layer, Layer::TopCopper);
        assert_eq!(via.end_layer, Layer::BottomCopper);
    }

    #[test]
    fn test_routing_result_complete() {
        let routes = vec![RouteSegment::new(
            NetId::new(0),
            Layer::TopCopper,
            Nm::from_mm(0.2),
            Point::from_mm(0.0, 0.0),
            Point::from_mm(10.0, 0.0),
        )];
        let vias = vec![ViaPlacement::through_hole(
            NetId::new(0),
            Point::from_mm(10.0, 0.0),
            Nm::from_mm(0.3),
        )];

        let result = RoutingResult::complete(routes, vias);

        assert!(result.is_complete());
        assert_eq!(result.route_count(), 1);
        assert_eq!(result.via_count(), 1);
        assert_eq!(result.total_length(), Nm::from_mm(10.0));
    }

    #[test]
    fn test_routing_result_partial() {
        let result = RoutingResult::partial(Vec::new(), Vec::new(), 3);

        assert!(!result.is_complete());
        assert_eq!(result.route_count(), 0);

        if let RoutingStatus::Partial { unrouted_count } = result.status {
            assert_eq!(unrouted_count, 3);
        } else {
            panic!("Expected Partial status");
        }
    }

    #[test]
    fn test_routing_result_failed() {
        let result = RoutingResult::failed("Process crashed");

        assert!(!result.is_complete());
        assert!(result.routes.is_empty());
        assert!(result.vias.is_empty());

        if let RoutingStatus::Failed { reason } = result.status {
            assert_eq!(reason, "Process crashed");
        } else {
            panic!("Expected Failed status");
        }
    }

    #[test]
    fn test_routing_result_default() {
        let result = RoutingResult::default();

        assert!(result.is_complete());
        assert!(result.routes.is_empty());
        assert!(result.vias.is_empty());
    }

    #[test]
    fn test_routing_metrics_complete() {
        let metrics = RoutingMetrics {
            total_length: Nm::from_mm(100.0),
            via_count: 3,
            layer_changes: 3,
            unrouted_connections: 0,
        };

        assert!(metrics.is_complete());
    }

    #[test]
    fn test_routing_metrics_incomplete() {
        let metrics = RoutingMetrics {
            total_length: Nm::from_mm(50.0),
            via_count: 1,
            layer_changes: 1,
            unrouted_connections: 2,
        };

        assert!(!metrics.is_complete());
    }

    #[test]
    fn test_routing_metrics_quality_score() {
        // Simple case: 100mm length, 0 vias, 0 unrouted
        let metrics = RoutingMetrics {
            total_length: Nm::from_mm(100.0),
            via_count: 0,
            layer_changes: 0,
            unrouted_connections: 0,
        };

        // Score should be just the length
        assert!((metrics.quality_score() - 100.0).abs() < 0.01);

        // With vias
        let metrics_with_vias = RoutingMetrics {
            total_length: Nm::from_mm(100.0),
            via_count: 2,
            layer_changes: 2,
            unrouted_connections: 0,
        };

        // Score = 100 + (2 * 5) = 110
        assert!((metrics_with_vias.quality_score() - 110.0).abs() < 0.01);
    }

    #[test]
    fn test_calculate_metrics_complete() {
        let routes = vec![
            RouteSegment::new(
                NetId::new(0),
                Layer::TopCopper,
                Nm::from_mm(0.2),
                Point::from_mm(0.0, 0.0),
                Point::from_mm(10.0, 0.0),
            ),
            RouteSegment::new(
                NetId::new(0),
                Layer::BottomCopper,
                Nm::from_mm(0.2),
                Point::from_mm(10.0, 0.0),
                Point::from_mm(20.0, 0.0),
            ),
        ];
        let vias = vec![ViaPlacement::through_hole(
            NetId::new(0),
            Point::from_mm(10.0, 0.0),
            Nm::from_mm(0.3),
        )];

        let result = RoutingResult::complete(routes, vias);
        let metrics = calculate_metrics(&result);

        assert_eq!(metrics.total_length, Nm::from_mm(20.0));
        assert_eq!(metrics.via_count, 1);
        assert_eq!(metrics.layer_changes, 1);
        assert_eq!(metrics.unrouted_connections, 0);
        assert!(metrics.is_complete());
    }

    #[test]
    fn test_calculate_metrics_partial() {
        let routes = vec![RouteSegment::new(
            NetId::new(0),
            Layer::TopCopper,
            Nm::from_mm(0.2),
            Point::from_mm(0.0, 0.0),
            Point::from_mm(5.0, 0.0),
        )];

        let result = RoutingResult::partial(routes, Vec::new(), 3);
        let metrics = calculate_metrics(&result);

        assert_eq!(metrics.total_length, Nm::from_mm(5.0));
        assert_eq!(metrics.via_count, 0);
        assert_eq!(metrics.unrouted_connections, 3);
        assert!(!metrics.is_complete());
    }

    #[test]
    fn test_routing_metrics_default() {
        let metrics = RoutingMetrics::default();

        assert_eq!(metrics.total_length, Nm(0));
        assert_eq!(metrics.via_count, 0);
        assert_eq!(metrics.layer_changes, 0);
        assert_eq!(metrics.unrouted_connections, 0);
        assert!(metrics.is_complete());
    }

    #[test]
    fn a_finished_routing_counts_what_was_closed() {
        let net = NetId::new(1);
        let piece = |x: f64| {
            let (from, to) = (Point::from_mm(x, 0.0), Point::from_mm(x + 1.0, 0.0));
            RouteSegment::new(net, Layer::TopCopper, Nm::from_mm(0.2), from, to)
        };
        let left = |open: usize, closed: usize, clean: bool| {
            let mut result = RoutingResult::partial(vec![piece(0.0)], Vec::new(), open);
            result.finishing = Some(Box::new(Finishing {
                routes: vec![piece(5.0)],
                vias: vec![ViaPlacement::through_hole(
                    net,
                    Point::ORIGIN,
                    Nm::from_mm(0.3),
                )],
                connections: closed,
                clean,
            }));
            let result = result.finished();
            assert_eq!((result.routes.len(), result.vias.len()), (2, 1));
            assert!(result.finishing.is_none(), "it is laid once");
            result.status
        };
        assert_eq!(
            left(3, 1, true),
            RoutingStatus::Partial { unrouted_count: 2 }
        );
        assert_eq!(left(1, 1, true), RoutingStatus::Complete);
        // Two nets still share copper, and closing a connection does not help.
        assert_eq!(
            left(1, 1, false),
            RoutingStatus::Partial { unrouted_count: 0 }
        );
    }
}
