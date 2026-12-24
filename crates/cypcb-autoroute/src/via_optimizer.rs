//! Via optimizer: eliminates redundant via pairs where single-layer routing is DRC-clean.
//!
//! Scans for via pairs (down-via at A, up-via at B) with a single segment
//! between them on an alternate layer. If a direct segment on the original
//! layer from A→B is DRC-clean, both vias are eliminated and replaced
//! with a direct segment.

use cypcb_core::{Nm, Point, Rect};
use cypcb_drc::rules::clearance::segment_distance;
use cypcb_router::types::{RouteSegment, ViaPlacement};
use cypcb_world::components::trace::{Trace, Via};
use cypcb_world::components::{rotate_about_origin, KeepoutKind, ZoneOutline};
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::{BoardWorld, FootprintRef, Layer, NetConnections, NetId, Position, Rotation};

use crate::edge_guard::EdgeGuard;
use crate::grid::{index_to_layer, layer_to_index};

/// The owner of a drawn trace that is on no net. Interned nets count up from
/// zero, so no routed net is `NO_NET`: every net sees such a trace as another
/// net's copper and keeps its clearance from it.
pub(crate) const NO_NET: NetId = NetId(u32::MAX);

/// Copper and keepouts the board had before routing, which a replacement
/// segment has to clear as much as the routed copper.
///
/// These are the things `RoutingGrid` marks as obstacles: pads, traces and
/// vias already on the board, keepout zones. Pours are left out for the reason
/// the grid leaves them out - they fill around traces rather than block them.
#[derive(Debug, Clone, Default)]
pub struct BoardObstacles {
    pads: Vec<PadCopper>,
    traces: Vec<RouteSegment>,
    /// The keepouts that forbid tracks, with the layers each is on.
    keepouts: Vec<(Rect, u32)>,
    /// The keepouts that forbid vias and not tracks.
    via_keepouts: Vec<(Rect, u32)>,
    /// The keepouts drawn as a polygon, each with the layers it is on.
    outlined_keepouts: Vec<(ZoneOutline, u32)>,
    /// The ones that forbid vias and not tracks, drawn as a polygon.
    outlined_via_keepouts: Vec<(ZoneOutline, u32)>,
    /// The edge of the board, when the caller asked for copper to be kept off it.
    edge: Option<EdgeGuard>,
}

/// A pad as the smallest circle that covers it, whatever its shape and
/// rotation. That is more copper than a rectangular pad has at its sides, which
/// can only keep a pair that could have gone.
#[derive(Debug, Clone)]
struct PadCopper {
    /// `None` for a pin no net connects: its copper is still copper.
    net: Option<NetId>,
    center: Point,
    radius: Nm,
    /// Empty for a hole with no copper, which no layer may cross.
    layers: Vec<Layer>,
    /// Half the pad's width and height on the board when it sits square to
    /// the axes. A via set beside a pad is measured against this, since the
    /// circle reaches the neighbouring pads of any fine-pitch part. `None` for
    /// a pad turned by another angle, and for a via, which is round anyway.
    half_extent: Option<[i64; 2]>,
    /// The hole on the board: the path of the bit's centre and its radius,
    /// from [`PadDef::hole`](cypcb_world::footprint::PadDef::hole) for a pin
    /// and the drill for a via. `None` for a surface pad.
    hole: Option<([i64; 2], [i64; 2], i64)>,
}

impl BoardObstacles {
    /// Every hole on the board: pins and slots from
    /// [`PadDef::hole`](cypcb_world::footprint::PadDef::hole), and the vias
    /// the designer placed.
    pub fn holes(&self) -> impl Iterator<Item = ([i64; 2], [i64; 2], i64)> + '_ {
        self.pads.iter().filter_map(|pad| pad.hole)
    }

    /// The same, and the edge of the board as an obstacle: a segment or a via
    /// the optimizer puts down stays on the board, out of its cutouts, and
    /// `edge_clearance` from every edge.
    pub fn from_board_with_edge(
        world: &mut BoardWorld,
        library: &FootprintLibrary,
        edge_clearance: Nm,
    ) -> Self {
        let mut board = Self::from_board(world, library);
        board.edge = EdgeGuard::of_board(world, edge_clearance);
        board
    }

    /// Whether the board has an area that forbids tracks or vias.
    pub(crate) fn has_keepouts(&self) -> bool {
        !(self.keepouts.is_empty()
            && self.via_keepouts.is_empty()
            && self.outlined_keepouts.is_empty()
            && self.outlined_via_keepouts.is_empty())
    }

    /// Whether a disc of `width` at `at` stays out of the areas that forbid
    /// tracks, and for a via out of the ones that forbid vias too.
    pub(crate) fn out_of_keepouts(&self, layer: Layer, at: [i64; 2], width: Nm, via: bool) -> bool {
        keepouts_clear(self, layer, at, at, width, via)
    }

    /// Read the pads, placed vias, drawn traces and keepouts off the board.
    pub fn from_board(world: &mut BoardWorld, library: &FootprintLibrary) -> Self {
        let components: Vec<(Point, f64, String, Option<NetConnections>)> = {
            let ecs = world.ecs_mut();
            let mut query =
                ecs.query::<(&Position, &Rotation, &FootprintRef, Option<&NetConnections>)>();
            query
                .iter(ecs)
                .map(|(pos, rot, fp, nets)| {
                    (
                        pos.0,
                        rot.to_degrees(),
                        fp.as_str().to_string(),
                        nets.cloned(),
                    )
                })
                .collect()
        };

        let mut pads = Vec::new();
        for (comp_pos, rotation_deg, fp_name, nets) in &components {
            let Some(footprint) = library.get(fp_name) else {
                continue;
            };
            for pad in &footprint.pads {
                let offset = rotate_about_origin(pad.position, *rotation_deg);
                let (w, h) = (pad.size.0.raw() as f64, pad.size.1.raw() as f64);
                // The pad's sides turn by its part's turn and its own.
                let quarter_turns = (rotation_deg + pad.rotation.to_degrees()) / 90.0;
                let half_extent = (quarter_turns.fract() == 0.0).then(|| {
                    let (hw, hh) = (pad.size.0.raw() / 2, pad.size.1.raw() / 2);
                    if (quarter_turns as i64).rem_euclid(2) == 0 {
                        [hw, hh]
                    } else {
                        [hh, hw]
                    }
                });
                let on_board = |p: Point| {
                    let offset = rotate_about_origin(p, *rotation_deg);
                    [comp_pos.x.0 + offset.x.0, comp_pos.y.0 + offset.y.0]
                };
                let hole = pad
                    .hole()
                    .map(|(start, end, radius)| (on_board(start), on_board(end), radius.0));
                pads.push(PadCopper {
                    net: nets.as_ref().and_then(|n| n.pin_net(&pad.number)),
                    center: Point::new(
                        Nm::new(comp_pos.x.raw() + offset.x.raw()),
                        Nm::new(comp_pos.y.raw() + offset.y.raw()),
                    ),
                    radius: Nm::new(((w * w + h * h).sqrt() / 2.0).ceil() as i64),
                    layers: if pad.is_non_plated() {
                        Vec::new()
                    } else {
                        let copper = pad.copper_mask();
                        (0..32usize)
                            .filter(|index| copper & (1u32 << index) != 0)
                            .map(index_to_layer)
                            .collect()
                    },
                    half_extent,
                    hole,
                });
            }
        }

        // A via already on the board is a round pad of its net on every layer
        // its hole passes. Left out, the pair the router dropped to get past
        // it was taken away again and the direct segment ran through its ring.
        let vias: Vec<Via> = {
            let ecs = world.ecs_mut();
            let mut query = ecs.query::<&Via>();
            query.iter(ecs).copied().collect()
        };
        for via in &vias {
            let copper = via.copper_mask();
            let layers: Vec<Layer> = [Layer::TopCopper, Layer::BottomCopper]
                .into_iter()
                .chain((0..30).map(Layer::Inner))
                .filter(|layer| layer.to_copper_mask() & copper != 0)
                .collect();
            // No layers here means an unplated hole, which every layer must
            // clear; a via with no copper layer is not that.
            if layers.is_empty() {
                continue;
            }
            pads.push(PadCopper {
                net: via.net_id,
                center: via.position,
                radius: Nm::new(via.outer_diameter.raw() / 2),
                layers,
                half_extent: None,
                hole: Some((
                    [via.position.x.0, via.position.y.0],
                    [via.position.x.0, via.position.y.0],
                    via.drill.0 / 2,
                )),
            });
        }

        let traces: Vec<Trace> = {
            let ecs = world.ecs_mut();
            let mut query = ecs.query::<&Trace>();
            query.iter(ecs).cloned().collect()
        };
        let traces = traces
            .iter()
            .flat_map(|trace| {
                trace.segments.iter().enumerate().map(|(i, seg)| {
                    RouteSegment::new(
                        trace.net_id.unwrap_or(NO_NET),
                        trace.layer,
                        trace.width_at(i),
                        seg.start,
                        seg.end,
                    )
                })
            })
            .collect();

        // What a segment has to keep out of is the areas that forbid tracks;
        // what a via has to keep out of is those and the ones that forbid vias.
        let rects = world.zones();
        let outlines = world.outlined_zones();
        let mut keepouts = Vec::new();
        let mut via_keepouts = Vec::new();
        for (entity, zone) in &rects {
            if world.forbids(*entity, zone, KeepoutKind::Tracks) {
                keepouts.push((zone.bounds, zone.layer_mask));
            } else if world.forbids(*entity, zone, KeepoutKind::Vias) {
                via_keepouts.push((zone.bounds, zone.layer_mask));
            }
        }
        let mut outlined_keepouts = Vec::new();
        let mut outlined_via_keepouts = Vec::new();
        for (entity, zone, outline) in outlines {
            if world.forbids(entity, &zone, KeepoutKind::Tracks) {
                outlined_keepouts.push((outline, zone.layer_mask));
            } else if world.forbids(entity, &zone, KeepoutKind::Vias) {
                outlined_via_keepouts.push((outline, zone.layer_mask));
            }
        }

        BoardObstacles {
            pads,
            traces,
            keepouts,
            via_keepouts,
            outlined_keepouts,
            outlined_via_keepouts,
            edge: None,
        }
    }
}

/// Optimize vias by eliminating redundant via pairs.
///
/// For each net, finds via pairs where:
/// 1. Via A transitions from layer L1 to L2 at point A
/// 2. Via B transitions from layer L2 back to L1 at point B
/// 3. A single segment exists between A and B on layer L2
/// 4. No other copper of the net meets A or B on L2
///
/// If a direct segment from A→B on L1 keeps `min_clearance` edge to edge from
/// every other net's segments, vias and pads, and from the traces and
/// keepouts in `board`, both vias are removed and the intermediate segment is
/// replaced with a direct segment on L1.
///
/// The other nets' copper is read from `segments` and `vias` themselves, as
/// they stand after each earlier elimination. It used to be a separate
/// argument, and every caller passed it empty, so the check had nothing to
/// check: on `led_blink` a GND pair was replaced by a diagonal that crosses
/// SW_OUT.
///
/// Condition 4 keeps the net connected. A via that another branch of the net
/// starts from on L2 is that branch's only way up; removing it leaves the
/// branch, and the pad at its far end, cut off from the rest of the net.
///
/// A pair that is a surface pad's only copper stays, but not where it stands:
/// the router steps onto the pad and off again, so both vias sit on the pad's
/// edge and ring its neighbours. The pair is moved to one via past the end of
/// the pad, joined to it by a short neck on the pad's layer - where fine-pitch
/// parts are fanned out by hand - if that via, the neck and the two runs to it
/// on the original layer clear everything. A via on the pad itself is not
/// tried: an unfilled hole in a pad wicks solder away from the joint.
///
/// # Arguments
/// * `segments` - All route segments
/// * `vias` - All via placements
/// * `board` - What was on the board before routing
/// * `min_clearance` - Minimum clearance distance, edge to edge
/// * `min_hole_to_hole` - Minimum distance between drilled holes, edge to edge,
///   which a moved via keeps from every other via and from every hole that
///   was on the board before routing, pins' holes included
///
/// # Returns
/// Tuple of (optimized segments, optimized vias)
pub fn optimize_vias(
    segments: Vec<RouteSegment>,
    vias: Vec<ViaPlacement>,
    board: &BoardObstacles,
    min_clearance: Nm,
    min_hole_to_hole: Nm,
) -> (Vec<RouteSegment>, Vec<ViaPlacement>) {
    if vias.len() < 2 {
        return (segments, vias);
    }

    // Group vias by net_id
    let mut net_ids: Vec<NetId> = vias.iter().map(|v| v.net_id).collect();
    net_ids.sort_by_key(|n| n.id());
    net_ids.dedup();

    let mut kept_segments = segments;
    let mut kept_vias = vias;
    let mut removed_via_indices: Vec<usize> = Vec::new();
    let mut removed_seg_indices: Vec<usize> = Vec::new();
    let mut added_segments: Vec<RouteSegment> = Vec::new();
    let mut added_vias: Vec<ViaPlacement> = Vec::new();

    for net_id in &net_ids {
        // Collect vias for this net
        let net_vias: Vec<(usize, ViaPlacement)> = kept_vias
            .iter()
            .enumerate()
            .filter(|(_, v)| v.net_id == *net_id)
            .map(|(i, v)| (i, v.clone()))
            .collect();

        // Try to find eliminable via pairs
        for i in 0..net_vias.len() {
            for j in (i + 1)..net_vias.len() {
                let (idx_a, ref via_a) = net_vias[i];
                let (idx_b, ref via_b) = net_vias[j];

                // Check if already marked for removal
                if removed_via_indices.contains(&idx_a) || removed_via_indices.contains(&idx_b) {
                    continue;
                }

                // Check if they form a complementary pair:
                // via_a goes L1→L2, via_b goes L2→L1 (or vice versa)
                let is_complementary =
                    via_a.start_layer == via_b.end_layer && via_a.end_layer == via_b.start_layer;

                if !is_complementary {
                    continue;
                }

                let original_layer = via_a.start_layer;
                let alternate_layer = via_a.end_layer;

                // Find the segment between via_a and via_b on the alternate layer
                let between_seg_idx = kept_segments.iter().enumerate().position(|(si, s)| {
                    !removed_seg_indices.contains(&si)
                        && s.net_id == *net_id
                        && s.layer == alternate_layer
                        && ((s.start == via_a.position && s.end == via_b.position)
                            || (s.start == via_b.position && s.end == via_a.position))
                });

                let between_seg_idx = match between_seg_idx {
                    Some(idx) => idx,
                    None => continue,
                };

                // Any other copper of this net on the alternate layer that
                // touches either via still needs that via.
                let via_still_used = kept_segments.iter().enumerate().any(|(si, s)| {
                    si != between_seg_idx
                        && !removed_seg_indices.contains(&si)
                        && s.net_id == *net_id
                        && s.layer == alternate_layer
                        && (touches(s, via_a) || touches(s, via_b))
                });
                if via_still_used {
                    continue;
                }

                // The same holds for a pad. The router can reach a surface pad
                // from the far side by stepping up onto it and straight back
                // down, and then the short run between the two vias is the
                // pad's only copper. On `multi_ic` that was U1.63: VCC_3V3
                // came up onto the top-layer pad and went down again one cell
                // later, the pair was replaced by a bottom-layer segment under
                // the pad, and the pin was left with no copper at all.
                let hop_pads = pads_needing_the_hop(
                    board,
                    *net_id,
                    &kept_segments[between_seg_idx],
                    original_layer,
                    [via_a.position.x.0, via_a.position.y.0],
                    [via_b.position.x.0, via_b.position.y.0],
                );
                if let Some(&pad) = hop_pads.first() {
                    let between = kept_segments[between_seg_idx].clone();
                    let surroundings = Surroundings {
                        segments: kept_segments
                            .iter()
                            .enumerate()
                            .filter(|(si, _)| !removed_seg_indices.contains(si))
                            .map(|(_, s)| s)
                            .chain(added_segments.iter())
                            .chain(board.traces.iter())
                            .collect(),
                        vias: kept_vias
                            .iter()
                            .enumerate()
                            .filter(|(vi, _)| {
                                !removed_via_indices.contains(vi) && *vi != idx_a && *vi != idx_b
                            })
                            .map(|(_, v)| v)
                            .chain(added_vias.iter())
                            .collect(),
                        board,
                        min_clearance,
                        min_hole_to_hole,
                    };
                    let a = [via_a.position.x.0, via_a.position.y.0];
                    let b = [via_b.position.x.0, via_b.position.y.0];
                    let centre = [pad.center.x.0, pad.center.y.0];
                    // Only a pair that fouls something moves: a via ringing
                    // another net's copper, or two holes closer than the fab
                    // drills. A clean pair traded for one via, a neck and a
                    // bend measured worse on `multi_ic` with Tight Pads. And one
                    // neck reaches one pad: a run that is the only copper of
                    // two - D3.1 there - stays.
                    let holes_apart =
                        segment_distance(a, a, b, b) - via_a.drill.0 / 2 - via_b.drill.0 / 2;
                    let pair_fouls = holes_apart < min_hole_to_hole.0
                        || !surroundings.via_clear(*net_id, a, via_a)
                        || !surroundings.via_clear(*net_id, b, via_b);
                    let sites = if hop_pads.len() == 1 && pair_fouls {
                        dog_bone_sites(pad, via_a, min_clearance, a, b)
                    } else {
                        Vec::new()
                    };
                    let site = sites.into_iter().find(|&site| {
                        surroundings.via_clear(*net_id, site, via_a)
                            && surroundings.segment_clear(
                                *net_id,
                                between.layer,
                                centre,
                                site,
                                between.width,
                            )
                            && runs_to_the_via(pad, a, site, b).iter().all(|&(p1, p2)| {
                                surroundings.segment_clear(
                                    *net_id,
                                    original_layer,
                                    p1,
                                    p2,
                                    between.width,
                                )
                            })
                    });
                    if let Some(site) = site {
                        let at = Point::new(Nm(site[0]), Nm(site[1]));
                        tracing::info!(
                            net_id = net_id.id(),
                            at = ?format!("({},{})", site[0], site[1]),
                            "moved a hop onto a surface pad to one via past its end"
                        );
                        removed_via_indices.push(idx_a);
                        removed_via_indices.push(idx_b);
                        removed_seg_indices.push(between_seg_idx);
                        let mut via = via_a.clone();
                        via.position = at;
                        added_vias.push(via);
                        added_segments.push(RouteSegment::new(
                            *net_id,
                            between.layer,
                            between.width,
                            pad.center,
                            at,
                        ));
                        for (from, to) in runs_to_the_via(pad, a, site, b) {
                            added_segments.push(RouteSegment::new(
                                *net_id,
                                original_layer,
                                between.width,
                                Point::new(Nm(from[0]), Nm(from[1])),
                                Point::new(Nm(to[0]), Nm(to[1])),
                            ));
                        }
                    }
                    continue;
                }

                // Check if a direct segment on the original layer is DRC-clean
                let direct_start = via_a.position;
                let direct_end = via_b.position;
                let width = kept_segments[between_seg_idx].width;

                let p1 = [direct_start.x.0, direct_start.y.0];
                let p2 = [direct_end.x.0, direct_end.y.0];

                let live_segments = kept_segments
                    .iter()
                    .enumerate()
                    .filter(|(si, _)| !removed_seg_indices.contains(si))
                    .map(|(_, s)| s)
                    .chain(added_segments.iter());
                let segments_clear = live_segments
                    .chain(board.traces.iter())
                    .filter(|s| s.net_id != *net_id && s.layer == original_layer)
                    .all(|other| {
                        let p3 = [other.start.x.0, other.start.y.0];
                        let p4 = [other.end.x.0, other.end.y.0];
                        let needed = min_clearance.0 + width.0 / 2 + other.width.0 / 2;
                        segment_distance(p1, p2, p3, p4) >= needed
                    });

                let vias_clear = kept_vias
                    .iter()
                    .enumerate()
                    // A via is read as copper on every layer. On a blind or
                    // buried via that is more copper than there is, which can
                    // only keep a pair that could have gone.
                    .filter(|(vi, v)| !removed_via_indices.contains(vi) && v.net_id != *net_id)
                    .map(|(_, v)| v)
                    .chain(added_vias.iter().filter(|v| v.net_id != *net_id))
                    .all(|other| {
                        let p3 = [other.position.x.0, other.position.y.0];
                        let needed = min_clearance.0 + width.0 / 2 + other.outer_diameter.0 / 2;
                        segment_distance(p1, p2, p3, p3) >= needed
                    });

                let board_clear =
                    board_clear(board, *net_id, original_layer, p1, p2, width, min_clearance);

                if segments_clear && vias_clear && board_clear {
                    tracing::info!(
                        net_id = net_id.id(),
                        from = ?format!("({},{})", direct_start.x.0, direct_start.y.0),
                        to = ?format!("({},{})", direct_end.x.0, direct_end.y.0),
                        "eliminated via pair — direct single-layer path is DRC-clean"
                    );

                    removed_via_indices.push(idx_a);
                    removed_via_indices.push(idx_b);
                    removed_seg_indices.push(between_seg_idx);

                    // Add direct segment on original layer
                    added_segments.push(RouteSegment::new(
                        *net_id,
                        original_layer,
                        width,
                        direct_start,
                        direct_end,
                    ));
                }
            }
        }
    }

    // Apply removals (in reverse order to preserve indices)
    removed_via_indices.sort_unstable();
    removed_via_indices.dedup();
    for idx in removed_via_indices.iter().rev() {
        kept_vias.remove(*idx);
    }

    removed_seg_indices.sort_unstable();
    removed_seg_indices.dedup();
    for idx in removed_seg_indices.iter().rev() {
        kept_segments.remove(*idx);
    }

    kept_segments.extend(added_segments);
    kept_vias.extend(added_vias);

    (kept_segments, merge_stacked_vias(kept_vias))
}

/// How deep a copper layer lies: top first, inner layers in order, bottom last.
fn depth(layer: Layer) -> u16 {
    match layer {
        Layer::TopCopper => 0,
        Layer::Inner(n) => n as u16 + 1,
        _ => u16::MAX,
    }
}

/// One via where the router placed two of the same net on the same spot.
///
/// Two paths of a net that change layer in the same cell each bring their own
/// via, and the file then asks for two holes drilled into one another. The
/// checker reports the pair as a hole-to-hole fault at 0.00mm; 46 of the 107
/// hole-to-hole faults on the benchmark boards were such pairs.
///
/// Two vias are one when they share net, position, drill and ring, and their
/// spans meet: they overlap or one ends on the layer the other starts from.
/// The merged via spans both, which joins exactly the layers the two joined
/// between them. Spans that do not meet stay two vias - one hole through both
/// would join the layers between them, which neither did. Vias of two nets are
/// never merged, whatever their position.
pub fn merge_stacked_vias(vias: Vec<ViaPlacement>) -> Vec<ViaPlacement> {
    let mut kept: Vec<ViaPlacement> = Vec::with_capacity(vias.len());
    let mut pending = vias;
    // A merge widens a span, and the wider span can meet a via the narrower
    // one did not, so the pass runs until nothing merges.
    loop {
        let mut merged_any = false;
        for via in pending.drain(..) {
            let span = (
                depth(via.start_layer).min(depth(via.end_layer)),
                depth(via.start_layer).max(depth(via.end_layer)),
            );
            let same = kept.iter_mut().find(|k| {
                let k_span = (
                    depth(k.start_layer).min(depth(k.end_layer)),
                    depth(k.start_layer).max(depth(k.end_layer)),
                );
                k.net_id == via.net_id
                    && k.position == via.position
                    && k.drill == via.drill
                    && k.outer_diameter == via.outer_diameter
                    && k_span.0 <= span.1
                    && span.0 <= k_span.1
            });
            match same {
                Some(k) => {
                    let layers = [k.start_layer, k.end_layer, via.start_layer, via.end_layer];
                    k.start_layer = *layers
                        .iter()
                        .min_by_key(|l| depth(**l))
                        .expect("four layers");
                    k.end_layer = *layers
                        .iter()
                        .max_by_key(|l| depth(**l))
                        .expect("four layers");
                    merged_any = true;
                }
                None => kept.push(via),
            }
        }
        if !merged_any {
            return kept;
        }
        pending = std::mem::take(&mut kept);
    }
}

/// Whether a direct segment on `layer` clears the pads and keepouts on the
/// board. Drawn traces are checked with the routed segments.
fn board_clear(
    board: &BoardObstacles,
    net_id: NetId,
    layer: Layer,
    p1: [i64; 2],
    p2: [i64; 2],
    width: Nm,
    min_clearance: Nm,
) -> bool {
    let pads_clear = board
        .pads
        .iter()
        .filter(|pad| pad.net != Some(net_id))
        .filter(|pad| pad.layers.is_empty() || pad.layers.contains(&layer))
        .all(|pad| {
            let c = [pad.center.x.0, pad.center.y.0];
            segment_distance(p1, p2, c, c) >= min_clearance.0 + width.0 / 2 + pad.radius.0
        });

    pads_clear
        && keepouts_clear(board, layer, p1, p2, width, false)
        && edge_clear(board, p1, p2, width)
}

/// Whether a segment of `width` keeps to the board and its clearance from the
/// edge. A via is the same question with its own width and the one point twice.
fn edge_clear(board: &BoardObstacles, p1: [i64; 2], p2: [i64; 2], width: Nm) -> bool {
    board
        .edge
        .as_ref()
        .is_none_or(|guard| guard.allows(p1, p2, width))
}

/// Whether a segment on `layer` stays out of the board's keepouts: the ones
/// that forbid tracks, and with `via` also the ones that forbid vias.
fn keepouts_clear(
    board: &BoardObstacles,
    layer: Layer,
    p1: [i64; 2],
    p2: [i64; 2],
    width: Nm,
    via: bool,
) -> bool {
    keepout_set_clear(
        &board.keepouts,
        &board.outlined_keepouts,
        layer,
        p1,
        p2,
        width,
    ) && (!via
        || keepout_set_clear(
            &board.via_keepouts,
            &board.outlined_via_keepouts,
            layer,
            p1,
            p2,
            width,
        ))
}

/// Whether a segment on `layer` stays out of these keepouts.
fn keepout_set_clear(
    keepouts: &[(Rect, u32)],
    outlined_keepouts: &[(ZoneOutline, u32)],
    layer: Layer,
    p1: [i64; 2],
    p2: [i64; 2],
    width: Nm,
) -> bool {
    let Some(index) = layer_to_index(layer) else {
        return true;
    };
    let rects_clear = keepouts
        .iter()
        .filter(|(_, mask)| mask & (1 << index) != 0)
        .all(|(rect, _)| {
            let (lo, hi) = ([rect.min.x.0, rect.min.y.0], [rect.max.x.0, rect.max.y.0]);
            let inside =
                |p: [i64; 2]| p[0] >= lo[0] && p[0] <= hi[0] && p[1] >= lo[1] && p[1] <= hi[1];
            let corners = [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]];
            !inside(p1)
                && !inside(p2)
                && (0..4).all(|i| {
                    segment_distance(p1, p2, corners[i], corners[(i + 1) % 4]) >= width.0 / 2
                })
        });
    // The same question of a polygon: neither end inside it, and every edge of
    // it at least half the width from the segment.
    rects_clear
        && outlined_keepouts
            .iter()
            .filter(|(_, mask)| mask & (1 << index) != 0)
            .all(|(outline, _)| {
                let corners: Vec<[i64; 2]> =
                    outline.corners().iter().map(|c| [c.x.0, c.y.0]).collect();
                let at = |p: [i64; 2]| outline.contains(Point::new(Nm(p[0]), Nm(p[1])));
                !at(p1)
                    && !at(p2)
                    && (0..corners.len()).all(|i| {
                        segment_distance(p1, p2, corners[i], corners[(i + 1) % corners.len()])
                            >= width.0 / 2
                    })
            })
}

/// The pads of the pair's own net that the run between the two vias reaches
/// and the direct segment that would replace it does not.
///
/// The pad is the covering circle `BoardObstacles` keeps, so a run that only
/// passes near a pad can read as reaching it. That errs toward keeping a pair,
/// which costs two vias; the other way costs a pin.
fn pads_needing_the_hop<'a>(
    board: &'a BoardObstacles,
    net_id: NetId,
    between: &RouteSegment,
    original_layer: Layer,
    p1: [i64; 2],
    p2: [i64; 2],
) -> Vec<&'a PadCopper> {
    let a = [between.start.x.0, between.start.y.0];
    let b = [between.end.x.0, between.end.y.0];
    board
        .pads
        .iter()
        .filter(|pad| pad.net == Some(net_id) && pad.layers.contains(&between.layer))
        .filter(|pad| {
            let c = [pad.center.x.0, pad.center.y.0];
            let reach = pad.radius.0 + between.width.0 / 2;
            let reached_now = segment_distance(a, b, c, c) <= reach;
            let reached_after =
                pad.layers.contains(&original_layer) && segment_distance(p1, p2, c, c) <= reach;
            reached_now && !reached_after
        })
        .collect()
}

/// The copper a moved via and its runs have to clear: every segment and via
/// but the pair being moved, and what was on the board before routing.
struct Surroundings<'a> {
    segments: Vec<&'a RouteSegment>,
    vias: Vec<&'a ViaPlacement>,
    board: &'a BoardObstacles,
    min_clearance: Nm,
    min_hole_to_hole: Nm,
}

impl Surroundings<'_> {
    /// Whether a segment of `net` on `layer` keeps its clearance from every
    /// other net's copper there. Vias count on every layer, as above.
    fn segment_clear(
        &self,
        net: NetId,
        layer: Layer,
        p1: [i64; 2],
        p2: [i64; 2],
        width: Nm,
    ) -> bool {
        let c = self.min_clearance.0;
        let segments = self
            .segments
            .iter()
            .filter(|s| s.net_id != net && s.layer == layer)
            .all(|s| {
                let (p3, p4) = ([s.start.x.0, s.start.y.0], [s.end.x.0, s.end.y.0]);
                segment_distance(p1, p2, p3, p4) >= c + width.0 / 2 + s.width.0 / 2
            });
        let vias = self.vias.iter().filter(|v| v.net_id != net).all(|v| {
            let q = [v.position.x.0, v.position.y.0];
            segment_distance(p1, p2, q, q) >= c + width.0 / 2 + v.outer_diameter.0 / 2
        });
        let pads = self
            .board
            .pads
            .iter()
            .filter(|pad| pad.net != Some(net))
            .filter(|pad| pad.layers.is_empty() || pad.layers.contains(&layer))
            .all(|pad| pad_gap(pad, p1, p2) >= c + width.0 / 2);
        segments
            && vias
            && pads
            && keepouts_clear(self.board, layer, p1, p2, width, false)
            && edge_clear(self.board, p1, p2, width)
    }

    /// Whether `via` moved to `at` clears every other net's copper on every
    /// layer, and every other hole by `min_hole_to_hole` whatever its net.
    fn via_clear(&self, net: NetId, at: [i64; 2], via: &ViaPlacement) -> bool {
        let c = self.min_clearance.0;
        let r = via.outer_diameter.0 / 2;
        let segments = self.segments.iter().filter(|s| s.net_id != net).all(|s| {
            let (p3, p4) = ([s.start.x.0, s.start.y.0], [s.end.x.0, s.end.y.0]);
            segment_distance(at, at, p3, p4) >= c + r + s.width.0 / 2
        });
        let vias = self.vias.iter().all(|v| {
            let q = [v.position.x.0, v.position.y.0];
            let apart = segment_distance(at, at, q, q);
            let holes = apart - via.drill.0 / 2 - v.drill.0 / 2 >= self.min_hole_to_hole.0;
            holes && (v.net_id == net || apart >= c + r + v.outer_diameter.0 / 2)
        });
        let pads = self
            .board
            .pads
            .iter()
            .filter(|pad| pad.net != Some(net))
            .all(|pad| pad_gap(pad, at, at) >= c + r);
        // A pin's hole is a hole whatever the pin's net: the checker measures
        // a via beside a connector pin of its own net as it measures two vias.
        let board_holes =
            self.board
                .pads
                .iter()
                .filter_map(|pad| pad.hole)
                .all(|(start, end, radius)| {
                    segment_distance(at, at, start, end) - radius - via.drill.0 / 2
                        >= self.min_hole_to_hole.0
                });
        let keepouts = [Layer::TopCopper, Layer::BottomCopper]
            .into_iter()
            .chain((0..30).map(Layer::Inner))
            .all(|layer| keepouts_clear(self.board, layer, at, at, Nm(2 * r), true));
        segments
            && vias
            && pads
            && board_holes
            && keepouts
            && edge_clear(self.board, at, at, Nm(2 * r))
    }
}

/// Distance from a segment's centreline to a pad's copper edge: to the
/// rectangle when the pad sits square to the axes, to the covering circle
/// otherwise. Zero when the segment reaches into the pad.
///
/// The pair elimination above still measures the circle. Moving it to the
/// rectangle frees pairs on every board, which is a change of its own.
fn pad_gap(pad: &PadCopper, p1: [i64; 2], p2: [i64; 2]) -> i64 {
    let c = [pad.center.x.0, pad.center.y.0];
    let Some([hw, hh]) = pad.half_extent else {
        return (segment_distance(p1, p2, c, c) - pad.radius.0).max(0);
    };
    let (lo, hi) = ([c[0] - hw, c[1] - hh], [c[0] + hw, c[1] + hh]);
    let inside = |p: [i64; 2]| p[0] >= lo[0] && p[0] <= hi[0] && p[1] >= lo[1] && p[1] <= hi[1];
    if inside(p1) || inside(p2) {
        return 0;
    }
    let corners = [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]];
    (0..4)
        .map(|i| segment_distance(p1, p2, corners[i], corners[(i + 1) % 4]))
        .min()
        .unwrap_or(0)
}

/// Where one via can reach `pad` through a short neck: past either end of the
/// pad's long side, its ring a clearance off the pad's end, the end nearer
/// the pair it replaces first. Nothing for a pad whose rectangle is not known.
fn dog_bone_sites(
    pad: &PadCopper,
    via: &ViaPlacement,
    min_clearance: Nm,
    a: [i64; 2],
    b: [i64; 2],
) -> Vec<[i64; 2]> {
    let Some([hw, hh]) = pad.half_extent else {
        return Vec::new();
    };
    let c = [pad.center.x.0, pad.center.y.0];
    let reach = min_clearance.0 + via.outer_diameter.0 / 2;
    let mut sites = if hw >= hh {
        vec![[c[0] + hw + reach, c[1]], [c[0] - hw - reach, c[1]]]
    } else {
        vec![[c[0], c[1] + hh + reach], [c[0], c[1] - hh - reach]]
    };
    let mid = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
    sites.sort_by_key(|s| {
        let (dx, dy) = ((s[0] - mid[0]) as i128, (s[1] - mid[1]) as i128);
        dx * dx + dy * dy
    });
    sites
}

/// The runs on the original layer from the first old via to the new one and
/// on to the second: out along the pad's long axis, then square onto the via.
/// A straight run from each old via meets the other at the new one in a vee,
/// an acute corner no grid step makes - 31.9 degrees at U1.63.
fn runs_to_the_via(
    pad: &PadCopper,
    a: [i64; 2],
    site: [i64; 2],
    b: [i64; 2],
) -> Vec<([i64; 2], [i64; 2])> {
    let along_x = pad.half_extent.is_none_or(|[hw, hh]| hw >= hh);
    let turn = |p: [i64; 2]| {
        if along_x {
            [site[0], p[1]]
        } else {
            [p[0], site[1]]
        }
    };
    let (ka, kb) = (turn(a), turn(b));
    [(a, ka), (ka, site), (site, kb), (kb, b)]
        .into_iter()
        .filter(|(p, q)| p != q)
        .collect()
}

/// Whether a segment's centreline passes through a via's centre.
fn touches(segment: &RouteSegment, via: &ViaPlacement) -> bool {
    let p = [via.position.x.0, via.position.y.0];
    let a = [segment.start.x.0, segment.start.y.0];
    let b = [segment.end.x.0, segment.end.y.0];
    segment_distance(p, p, a, b) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use cypcb_core::Point;
    use cypcb_world::Layer;

    fn make_seg(net_id: u32, layer: Layer, x1: f64, y1: f64, x2: f64, y2: f64) -> RouteSegment {
        RouteSegment::new(
            NetId::new(net_id),
            layer,
            Nm::from_mm(0.2),
            Point::from_mm(x1, y1),
            Point::from_mm(x2, y2),
        )
    }

    fn make_via(net_id: u32, x: f64, y: f64, start: Layer, end: Layer) -> ViaPlacement {
        ViaPlacement::new(
            NetId::new(net_id),
            Point::from_mm(x, y),
            Nm::from_mm(0.3),
            start,
            end,
        )
    }

    #[test]
    fn a_via_may_not_be_moved_into_an_area_that_forbids_vias() {
        let via = make_via(1, 0.0, 0.0, Layer::TopCopper, Layer::BottomCopper);
        let area = Rect::new(Point::from_mm(4.0, -2.0), Point::from_mm(8.0, 2.0));
        let allowed = |board: &BoardObstacles| {
            let surroundings = Surroundings {
                segments: Vec::new(),
                vias: Vec::new(),
                board,
                min_clearance: Nm::from_mm(0.127),
                min_hole_to_hole: Nm(0),
            };
            let at = [Point::from_mm(6.0, 0.0).x.0, Point::from_mm(6.0, 0.0).y.0];
            surroundings.via_clear(NetId::new(1), at, &via)
        };
        assert!(allowed(&BoardObstacles::default()), "the control");
        let vias_only = BoardObstacles {
            via_keepouts: vec![(area, 0b11)],
            ..BoardObstacles::default()
        };
        assert!(!allowed(&vias_only));
        // An area that forbids tracks keeps a via out as well: the cells are shut.
        let tracks_only = BoardObstacles {
            keepouts: vec![(area, 0b11)],
            ..BoardObstacles::default()
        };
        assert!(!allowed(&tracks_only));
    }

    #[test]
    fn a_via_on_no_net_is_in_the_way_of_every_net() {
        // The direct top segment between the pair runs through a via the
        // designer placed on no net. Net 0 is the first net on the board -
        // what copper on no net used to be read as - and its pair may not
        // take a path through that via.
        use cypcb_world::components::trace::Via;
        let build = |obstacle: bool| {
            let mut world = BoardWorld::new();
            world.set_board("t".to_string(), (Nm::from_mm(40.0), Nm::from_mm(20.0)), 2);
            world.intern_net("FIRST");
            if obstacle {
                let mut via = Via::new(Point::from_mm(15.0, 0.0), NetId::new(0));
                via.net_id = None;
                world.spawn_entity((via,));
            }
            BoardObstacles::from_board(&mut world, &FootprintLibrary::new())
        };
        let pair = || {
            (
                vec![
                    make_seg(0, Layer::TopCopper, 0.0, 0.0, 10.0, 0.0),
                    make_seg(0, Layer::BottomCopper, 10.0, 0.0, 20.0, 0.0),
                    make_seg(0, Layer::TopCopper, 20.0, 0.0, 30.0, 0.0),
                ],
                vec![
                    make_via(0, 10.0, 0.0, Layer::TopCopper, Layer::BottomCopper),
                    make_via(0, 20.0, 0.0, Layer::BottomCopper, Layer::TopCopper),
                ],
            )
        };
        let optimize = |board: &BoardObstacles| {
            let (segments, vias) = pair();
            optimize_vias(segments, vias, board, Nm::from_mm(0.127), Nm(0))
                .1
                .len()
        };
        assert_eq!(
            optimize(&build(false)),
            0,
            "the control: nothing in the way"
        );
        assert_eq!(optimize(&build(true)), 2, "a via on no net is in the way");
    }

    #[test]
    fn via_pair_eliminated_when_drc_clean() {
        // Net 1: seg on top → via down at (5,0) → seg on bottom → via up at (10,0) → seg on top
        let segments = vec![
            make_seg(1, Layer::TopCopper, 0.0, 0.0, 5.0, 0.0),
            make_seg(1, Layer::BottomCopper, 5.0, 0.0, 10.0, 0.0), // between vias
            make_seg(1, Layer::TopCopper, 10.0, 0.0, 15.0, 0.0),
        ];
        let vias = vec![
            make_via(1, 5.0, 0.0, Layer::TopCopper, Layer::BottomCopper),
            make_via(1, 10.0, 0.0, Layer::BottomCopper, Layer::TopCopper),
        ];

        let (opt_segs, opt_vias) =
            optimize_vias(segments, vias, &BoardObstacles::default(), Nm(0), Nm(0));

        assert_eq!(opt_vias.len(), 0, "both vias should be eliminated");
        // Should have: original top seg + direct top seg replacing bottom + original top seg
        assert!(
            opt_segs.len() >= 3,
            "should have at least 3 segments after optimization"
        );
        // All segments should be on top layer
        for s in &opt_segs {
            assert_eq!(
                s.layer,
                Layer::TopCopper,
                "all segments should be on top layer"
            );
        }
    }

    #[test]
    fn via_pair_not_eliminated_when_drc_blocked() {
        let segments = vec![
            make_seg(1, Layer::TopCopper, 0.0, 0.0, 5.0, 0.0),
            make_seg(1, Layer::BottomCopper, 5.0, 0.0, 10.0, 0.0),
            make_seg(1, Layer::TopCopper, 10.0, 0.0, 15.0, 0.0),
            // Another net's copper on the top layer right in the path
            make_seg(99, Layer::TopCopper, 7.0, -0.05, 8.0, 0.05),
        ];
        let vias = vec![
            make_via(1, 5.0, 0.0, Layer::TopCopper, Layer::BottomCopper),
            make_via(1, 10.0, 0.0, Layer::BottomCopper, Layer::TopCopper),
        ];

        let (opt_segs, opt_vias) = optimize_vias(
            segments,
            vias,
            &BoardObstacles::default(),
            Nm::from_mm(0.15),
            Nm(0),
        );

        assert_eq!(
            opt_vias.len(),
            2,
            "vias should be kept when DRC blocks direct path"
        );
        assert!(
            opt_segs.iter().any(|s| s.layer == Layer::BottomCopper),
            "bottom layer segment should be preserved"
        );
    }

    #[test]
    fn no_vias_no_change() {
        let segments = vec![make_seg(1, Layer::TopCopper, 0.0, 0.0, 10.0, 0.0)];
        let vias: Vec<ViaPlacement> = vec![];

        let (opt_segs, opt_vias) = optimize_vias(
            segments.clone(),
            vias,
            &BoardObstacles::default(),
            Nm(0),
            Nm(0),
        );

        assert_eq!(opt_segs.len(), 1);
        assert!(opt_vias.is_empty());
    }

    #[test]
    fn single_via_no_pair() {
        let segments = vec![
            make_seg(1, Layer::TopCopper, 0.0, 0.0, 5.0, 0.0),
            make_seg(1, Layer::BottomCopper, 5.0, 0.0, 10.0, 0.0),
        ];
        let vias = vec![make_via(1, 5.0, 0.0, Layer::TopCopper, Layer::BottomCopper)];

        let (opt_segs, opt_vias) =
            optimize_vias(segments, vias, &BoardObstacles::default(), Nm(0), Nm(0));

        assert_eq!(opt_vias.len(), 1, "single via cannot form a pair");
        assert_eq!(opt_segs.len(), 2);
    }

    #[test]
    fn via_optimization_preserves_net_id() {
        let net_id = NetId::new(7);
        let segments = vec![
            RouteSegment::new(
                net_id,
                Layer::TopCopper,
                Nm::from_mm(0.25),
                Point::from_mm(0.0, 0.0),
                Point::from_mm(5.0, 0.0),
            ),
            RouteSegment::new(
                net_id,
                Layer::BottomCopper,
                Nm::from_mm(0.25),
                Point::from_mm(5.0, 0.0),
                Point::from_mm(10.0, 0.0),
            ),
            RouteSegment::new(
                net_id,
                Layer::TopCopper,
                Nm::from_mm(0.25),
                Point::from_mm(10.0, 0.0),
                Point::from_mm(15.0, 0.0),
            ),
        ];
        let vias = vec![
            ViaPlacement::new(
                net_id,
                Point::from_mm(5.0, 0.0),
                Nm::from_mm(0.3),
                Layer::TopCopper,
                Layer::BottomCopper,
            ),
            ViaPlacement::new(
                net_id,
                Point::from_mm(10.0, 0.0),
                Nm::from_mm(0.3),
                Layer::BottomCopper,
                Layer::TopCopper,
            ),
        ];

        let (opt_segs, _) = optimize_vias(segments, vias, &BoardObstacles::default(), Nm(0), Nm(0));
        for s in &opt_segs {
            assert_eq!(
                s.net_id, net_id,
                "net_id must be preserved after via optimization"
            );
        }
    }

    /// GND on `led_blink` with the flag on, as the router hands it over: a
    /// trace into a via at (23.495, 18.161), a single bottom segment to a via
    /// at (30.353, 11.303), and SW_OUT running down x = 24.511 on the top
    /// layer between them. The direct top segment crosses SW_OUT at
    /// (24.511, 17.145), which is the short the checker reported.
    fn led_blink_gnd_pair() -> (Vec<RouteSegment>, Vec<ViaPlacement>) {
        let w = 0.127;
        let seg = |net: u32, layer, x1, y1, x2, y2| {
            RouteSegment::new(
                NetId::new(net),
                layer,
                Nm::from_mm(w),
                Point::from_mm(x1, y1),
                Point::from_mm(x2, y2),
            )
        };
        let segments = vec![
            seg(1, Layer::TopCopper, 20.447, 15.113, 23.495, 18.161),
            seg(1, Layer::BottomCopper, 23.495, 18.161, 30.353, 11.303),
            seg(1, Layer::TopCopper, 30.353, 11.303, 30.861, 10.795),
            seg(4, Layer::TopCopper, 18.161, 6.985, 24.511, 13.335),
            seg(4, Layer::TopCopper, 24.511, 13.335, 24.511, 22.987),
        ];
        let vias = vec![
            make_via(1, 23.495, 18.161, Layer::TopCopper, Layer::BottomCopper),
            make_via(1, 30.353, 11.303, Layer::BottomCopper, Layer::TopCopper),
        ];
        (segments, vias)
    }

    #[test]
    fn a_pair_whose_direct_path_crosses_another_net_is_kept() {
        let (segments, vias) = led_blink_gnd_pair();

        let (opt_segs, opt_vias) = optimize_vias(
            segments,
            vias,
            &BoardObstacles::default(),
            Nm::from_mm(0.127),
            Nm(0),
        );

        assert_eq!(
            opt_vias.len(),
            2,
            "the pair would have shorted GND to SW_OUT"
        );
        let gnd_on_top_crossing_sw_out = opt_segs.iter().any(|s| {
            s.net_id == NetId::new(1)
                && s.layer == Layer::TopCopper
                && s.start == Point::from_mm(23.495, 18.161)
                && s.end == Point::from_mm(30.353, 11.303)
        });
        assert!(!gnd_on_top_crossing_sw_out);
    }

    #[test]
    fn the_same_pair_goes_when_the_other_net_is_not_there() {
        // The control for the test above: without SW_OUT the pair is exactly
        // what the optimizer exists to remove, so a kept pair up there is the
        // other net's doing and not a pair the optimizer never takes.
        let (segments, vias) = led_blink_gnd_pair();
        let segments: Vec<_> = segments
            .into_iter()
            .filter(|s| s.net_id == NetId::new(1))
            .collect();

        let (_, opt_vias) = optimize_vias(
            segments,
            vias,
            &BoardObstacles::default(),
            Nm::from_mm(0.127),
            Nm(0),
        );

        assert!(opt_vias.is_empty());
    }

    #[test]
    fn a_via_another_branch_of_the_net_leaves_from_is_kept() {
        // With the flag on, a second GND connection on `led_blink` starts
        // from the first via on the bottom layer and runs to the via under
        // C2. Removing the first via leaves that branch, and C2's GND pad,
        // joined to nothing - a break the checker has no rule to report.
        let (segments, vias) = led_blink_gnd_pair();
        let mut segments: Vec<_> = segments
            .into_iter()
            .filter(|s| s.net_id == NetId::new(1))
            .collect();
        segments.push(make_seg(
            1,
            Layer::BottomCopper,
            23.495,
            18.161,
            25.527,
            20.193,
        ));

        let (_, opt_vias) = optimize_vias(
            segments,
            vias,
            &BoardObstacles::default(),
            Nm::from_mm(0.127),
            Nm(0),
        );

        assert_eq!(opt_vias.len(), 2);
    }

    #[test]
    fn clearance_is_measured_from_the_copper_edge() {
        // Centrelines 0.3 mm apart clear a 0.15 mm rule between centrelines
        // and fail it between edges: two 0.2 mm traces leave 0.1 mm of gap.
        let segments = vec![
            make_seg(1, Layer::TopCopper, 0.0, 0.0, 5.0, 0.0),
            make_seg(1, Layer::BottomCopper, 5.0, 0.0, 10.0, 0.0),
            make_seg(1, Layer::TopCopper, 10.0, 0.0, 15.0, 0.0),
            make_seg(99, Layer::TopCopper, 6.0, 0.3, 9.0, 0.3),
        ];
        let vias = vec![
            make_via(1, 5.0, 0.0, Layer::TopCopper, Layer::BottomCopper),
            make_via(1, 10.0, 0.0, Layer::BottomCopper, Layer::TopCopper),
        ];

        let (_, opt_vias) = optimize_vias(
            segments,
            vias,
            &BoardObstacles::default(),
            Nm::from_mm(0.15),
            Nm(0),
        );

        assert_eq!(opt_vias.len(), 2);
    }

    #[test]
    fn another_nets_via_in_the_path_keeps_the_pair() {
        let segments = vec![
            make_seg(1, Layer::TopCopper, 0.0, 0.0, 5.0, 0.0),
            make_seg(1, Layer::BottomCopper, 5.0, 0.0, 10.0, 0.0),
            make_seg(1, Layer::TopCopper, 10.0, 0.0, 15.0, 0.0),
        ];
        let vias = vec![
            make_via(1, 5.0, 0.0, Layer::TopCopper, Layer::BottomCopper),
            make_via(1, 10.0, 0.0, Layer::BottomCopper, Layer::TopCopper),
            make_via(99, 7.5, 0.0, Layer::TopCopper, Layer::BottomCopper),
        ];

        let (_, opt_vias) = optimize_vias(
            segments,
            vias,
            &BoardObstacles::default(),
            Nm::from_mm(0.15),
            Nm(0),
        );

        assert_eq!(opt_vias.len(), 3);
    }

    fn straight_pair() -> (Vec<RouteSegment>, Vec<ViaPlacement>) {
        let segments = vec![
            make_seg(1, Layer::TopCopper, 0.0, 0.0, 5.0, 0.0),
            make_seg(1, Layer::BottomCopper, 5.0, 0.0, 10.0, 0.0),
            make_seg(1, Layer::TopCopper, 10.0, 0.0, 15.0, 0.0),
        ];
        let vias = vec![
            make_via(1, 5.0, 0.0, Layer::TopCopper, Layer::BottomCopper),
            make_via(1, 10.0, 0.0, Layer::BottomCopper, Layer::TopCopper),
        ];
        (segments, vias)
    }

    fn board_with_pad(net: Option<u32>, layers: Vec<Layer>) -> BoardObstacles {
        BoardObstacles {
            pads: vec![PadCopper {
                net: net.map(NetId::new),
                center: Point::from_mm(7.5, 0.6),
                radius: Nm::from_mm(0.4),
                layers,
                half_extent: None,
                hole: None,
            }],
            ..BoardObstacles::default()
        }
    }

    #[test]
    fn another_nets_pad_beside_the_path_keeps_the_pair() {
        // The two shorts the fix left on `stm32_breakout` before pads were
        // read were both a direct segment run through a pad of another net.
        // Centre 0.6 mm off the line, 0.4 mm of pad: 0.1 mm of trace edge to
        // pad edge, under a 0.15 mm rule.
        let (segments, vias) = straight_pair();
        let board = board_with_pad(Some(2), vec![Layer::TopCopper]);

        let (_, opt_vias) = optimize_vias(segments, vias, &board, Nm::from_mm(0.15), Nm(0));

        assert_eq!(opt_vias.len(), 2);
    }

    #[test]
    fn a_pad_no_net_connects_is_still_copper() {
        let (segments, vias) = straight_pair();
        let board = board_with_pad(None, vec![Layer::TopCopper]);

        let (_, opt_vias) = optimize_vias(segments, vias, &board, Nm::from_mm(0.15), Nm(0));

        assert_eq!(opt_vias.len(), 2);
    }

    #[test]
    fn a_pad_on_the_other_layer_or_the_same_net_does_not_block() {
        for board in [
            board_with_pad(Some(2), vec![Layer::BottomCopper]),
            board_with_pad(Some(1), vec![Layer::TopCopper]),
        ] {
            let (segments, vias) = straight_pair();
            let (_, opt_vias) = optimize_vias(segments, vias, &board, Nm::from_mm(0.15), Nm(0));
            assert!(opt_vias.is_empty(), "{board:?}");
        }
    }

    /// U1.63 on `multi_ic`, reduced: a net comes up onto a top-layer pad from
    /// the bottom, runs one cell along it and goes back down. The run between
    /// the vias is the only copper on the pad, so the pair stays.
    fn a_hop_onto_a_surface_pad(
        pad_layers: Vec<Layer>,
    ) -> (Vec<RouteSegment>, Vec<ViaPlacement>, BoardObstacles) {
        let segments = vec![
            make_seg(1, Layer::BottomCopper, 0.0, 0.0, 5.0, 0.2),
            make_seg(1, Layer::TopCopper, 5.0, 0.2, 5.0, -0.2),
            make_seg(1, Layer::BottomCopper, 5.0, -0.2, 5.0, -5.0),
        ];
        let vias = vec![
            make_via(1, 5.0, 0.2, Layer::BottomCopper, Layer::TopCopper),
            make_via(1, 5.0, -0.2, Layer::TopCopper, Layer::BottomCopper),
        ];
        let board = BoardObstacles {
            pads: vec![PadCopper {
                net: Some(NetId::new(1)),
                center: Point::from_mm(4.8, 0.0),
                radius: Nm::from_mm(0.62),
                layers: pad_layers,
                half_extent: None,
                hole: None,
            }],
            ..BoardObstacles::default()
        };
        (segments, vias, board)
    }

    #[test]
    fn a_surface_pad_reached_only_between_the_vias_keeps_the_pair() {
        let (segments, vias, board) = a_hop_onto_a_surface_pad(vec![Layer::TopCopper]);

        let (opt_segs, opt_vias) = optimize_vias(segments, vias, &board, Nm::from_mm(0.1), Nm(0));

        assert_eq!(opt_vias.len(), 2, "the pad's only copper was replaced");
        assert!(opt_segs.iter().any(|s| s.layer == Layer::TopCopper));
    }

    #[test]
    fn a_pad_the_direct_segment_also_reaches_does_not_keep_it() {
        // The control: a through-hole pad is on the bottom too, the direct
        // segment still lands on it, and the pair is as redundant as ever.
        let (segments, vias, board) =
            a_hop_onto_a_surface_pad(vec![Layer::TopCopper, Layer::BottomCopper]);

        let (_, opt_vias) = optimize_vias(segments, vias, &board, Nm::from_mm(0.1), Nm(0));

        assert!(opt_vias.is_empty());
    }

    /// U1.63 on `multi_ic` with the rectangles known: LQFP pads 1.2 x 0.3 mm
    /// at 0.5 mm pitch, and the hop's two 0.4 mm vias on the pad's edge, each
    /// ringing a neighbour of another net.
    fn a_hop_between_fine_pitch_pads(
        neighbours: bool,
    ) -> (Vec<RouteSegment>, Vec<ViaPlacement>, BoardObstacles) {
        let seg = |layer, x1, y1, x2, y2| {
            RouteSegment::new(
                NetId::new(1),
                layer,
                Nm::from_mm(0.1),
                Point::from_mm(x1, y1),
                Point::from_mm(x2, y2),
            )
        };
        let segments = vec![
            seg(Layer::BottomCopper, 0.0, 1.0, 5.2, 0.2),
            seg(Layer::TopCopper, 5.2, 0.2, 5.2, -0.2),
            seg(Layer::BottomCopper, 5.2, -0.2, 5.2, -5.0),
        ];
        let via = |y, start, end| {
            ViaPlacement::new(
                NetId::new(1),
                Point::from_mm(5.2, y),
                Nm::from_mm(0.2),
                start,
                end,
            )
        };
        let vias = vec![
            via(0.2, Layer::BottomCopper, Layer::TopCopper),
            via(-0.2, Layer::TopCopper, Layer::BottomCopper),
        ];
        let pad = |net: u32, y: f64| PadCopper {
            net: Some(NetId::new(net)),
            center: Point::from_mm(5.0, y),
            radius: Nm::from_mm(0.62),
            layers: vec![Layer::TopCopper],
            half_extent: Some([Nm::from_mm(0.6).0, Nm::from_mm(0.15).0]),
            hole: None,
        };
        let mut pads = vec![pad(1, 0.0)];
        if neighbours {
            pads.extend([pad(2, 0.5), pad(3, -0.5)]);
        }
        let board = BoardObstacles {
            pads,
            ..BoardObstacles::default()
        };
        (segments, vias, board)
    }

    #[test]
    fn a_hop_that_rings_its_neighbours_moves_past_the_end_of_the_pad() {
        let (segments, vias, board) = a_hop_between_fine_pitch_pads(true);

        let (opt_segs, opt_vias) =
            optimize_vias(segments, vias, &board, Nm::from_mm(0.1), Nm::from_mm(0.45));

        // 5.0 + 0.6 of pad + 0.1 of clearance + 0.2 of ring.
        let at: Vec<_> = opt_vias
            .iter()
            .map(|v| (v.position.x.0, v.position.y.0))
            .collect();
        assert_eq!(at, vec![(5_900_000, 0)], "one via past the pad's end");
        let neck = opt_segs.iter().any(|s| {
            s.layer == Layer::TopCopper
                && s.start == Point::from_mm(5.0, 0.0)
                && s.end.x.0 == 5_900_000
                && s.end.y.0 == 0
        });
        assert!(neck, "a neck from the pad to the via: {opt_segs:#?}");
        let hop = opt_segs
            .iter()
            .any(|s| s.layer == Layer::TopCopper && s.start == Point::from_mm(5.2, 0.2));
        assert!(!hop, "the hop across the pad is gone: {opt_segs:#?}");
    }

    #[test]
    fn a_hop_that_fouls_nothing_stays_where_the_router_put_it() {
        // The control: no neighbours and no hole rule, so the pair is clean and
        // a move would only trade it for a neck and a bend.
        let (segments, vias, board) = a_hop_between_fine_pitch_pads(false);

        let (_, opt_vias) = optimize_vias(segments, vias, &board, Nm::from_mm(0.1), Nm(0));

        assert_eq!(opt_vias.len(), 2);
    }

    #[test]
    fn a_hop_that_is_the_only_copper_of_two_pads_stays() {
        // D3.1 on `multi_ic` with Tight Pads: the run between the vias also
        // reached a second pad of the net, and a neck to the first left the
        // second with no copper at all.
        let (segments, vias, mut board) = a_hop_between_fine_pitch_pads(true);
        board.pads.push(PadCopper {
            net: Some(NetId::new(1)),
            center: Point::from_mm(5.6, -0.2),
            radius: Nm::from_mm(0.5),
            layers: vec![Layer::TopCopper],
            half_extent: None,
            hole: None,
        });

        let (_, opt_vias) =
            optimize_vias(segments, vias, &board, Nm::from_mm(0.1), Nm::from_mm(0.45));

        assert_eq!(opt_vias.len(), 2);
    }

    #[test]
    fn a_keepout_across_the_path_keeps_the_pair() {
        let (segments, vias) = straight_pair();
        let board = BoardObstacles {
            keepouts: vec![(
                Rect::new(Point::from_mm(7.0, -1.0), Point::from_mm(8.0, 1.0)),
                0b1,
            )],
            ..BoardObstacles::default()
        };

        let (_, opt_vias) = optimize_vias(segments, vias, &board, Nm::from_mm(0.15), Nm(0));

        assert_eq!(opt_vias.len(), 2);
    }

    fn triangle(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> ZoneOutline {
        ZoneOutline::new(vec![
            Point::from_mm(a.0, a.1),
            Point::from_mm(b.0, b.1),
            Point::from_mm(c.0, c.1),
        ])
        .expect("a triangle")
    }

    #[test]
    fn a_polygon_keepout_across_the_path_keeps_the_pair() {
        let (segments, vias) = straight_pair();
        let board = BoardObstacles {
            outlined_keepouts: vec![(triangle((7.0, -1.0), (8.0, -1.0), (7.5, 1.0)), 0b1)],
            ..BoardObstacles::default()
        };

        let (_, opt_vias) = optimize_vias(segments, vias, &board, Nm::from_mm(0.15), Nm(0));

        assert_eq!(opt_vias.len(), 2, "the direct run would cross the triangle");
    }

    #[test]
    fn a_polygon_keepout_round_the_path_keeps_the_pair() {
        let (segments, vias) = straight_pair();
        // The whole direct run is inside it, and no edge of it is near.
        let board = BoardObstacles {
            outlined_keepouts: vec![(triangle((3.0, -4.0), (12.0, -4.0), (7.5, 8.0)), 0b1)],
            ..BoardObstacles::default()
        };

        let (_, opt_vias) = optimize_vias(segments, vias, &board, Nm::from_mm(0.15), Nm(0));

        assert_eq!(opt_vias.len(), 2, "the run would lie inside the triangle");
    }

    #[test]
    fn a_polygon_keepout_beside_the_path_lets_the_pair_go() {
        let (segments, vias) = straight_pair();
        let board = BoardObstacles {
            outlined_keepouts: vec![(triangle((6.0, 1.0), (9.0, 1.0), (7.5, 3.0)), 0b1)],
            ..BoardObstacles::default()
        };

        let (_, opt_vias) = optimize_vias(segments, vias, &board, Nm::from_mm(0.15), Nm(0));

        assert_eq!(opt_vias.len(), 0, "a millimetre clear of the triangle");
    }

    #[test]
    fn a_polygon_keepout_on_the_other_layer_lets_the_pair_go() {
        let (segments, vias) = straight_pair();
        let board = BoardObstacles {
            outlined_keepouts: vec![(triangle((7.0, -1.0), (8.0, -1.0), (7.5, 1.0)), 0b10)],
            ..BoardObstacles::default()
        };

        let (_, opt_vias) = optimize_vias(segments, vias, &board, Nm::from_mm(0.15), Nm(0));

        assert_eq!(
            opt_vias.len(),
            0,
            "the direct run is on the top layer and the keepout is not"
        );
    }

    /// A via beside a pad turned inside its footprint is kept off the pad as
    /// it stands: its sides swap with its own turn as with its part's.
    #[test]
    fn a_pad_s_own_turn_swaps_the_sides_a_via_keeps_off() {
        use cypcb_world::components::{FootprintRef, PadShape, Position, RefDes, Rotation, Value};
        use cypcb_world::footprint::{Footprint, PadDef};
        let extent = |part: Rotation, pad: Rotation| {
            let mut world = BoardWorld::new();
            world.set_board("t".to_string(), (Nm::from_mm(20.0), Nm::from_mm(20.0)), 2);
            let mut library = FootprintLibrary::new();
            library.register(
                Footprint {
                    placement_origin: None,
                    name: "P".into(),
                    description: String::new(),
                    bounds: cypcb_core::Rect::new(Point::ORIGIN, Point::ORIGIN),
                    courtyard: cypcb_core::Rect::new(Point::ORIGIN, Point::ORIGIN),
                    silk: Vec::new(),
                    pads: vec![PadDef {
                        hole_offset: None,
                        number: "1".into(),
                        shape: PadShape::Rect,
                        position: Point::ORIGIN,
                        size: (Nm::from_mm(1.0), Nm::from_mm(2.0)),
                        drill: None,
                        slot: None,
                        layers: vec![Layer::TopCopper],
                        mask_margin: None,
                        paste: Default::default(),
                        clearance: None,
                        drawn: Vec::new(),
                        rotation: pad,
                    }],
                }
                .with_courtyard_holding_its_pads(),
            );
            world.spawn_component(
                RefDes::new("R1"),
                Value::new("x"),
                Position::from_mm(10.0, 10.0),
                part,
                FootprintRef::new("P"),
                NetConnections::new(),
            );
            BoardObstacles::from_board(&mut world, &library).pads[0].half_extent
        };
        let turned_pad = extent(Rotation::ZERO, Rotation::DEG_90);
        assert_eq!(turned_pad, extent(Rotation::DEG_90, Rotation::ZERO));
        assert_eq!(turned_pad, Some([1_000_000, 500_000]));
    }
}
