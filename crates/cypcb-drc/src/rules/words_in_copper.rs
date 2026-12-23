//! Words in copper keep their distance from the copper of every net.
//!
//! A word etched into a copper layer is copper of no net, like a track that
//! belongs to nobody: a track of a net drawn through it joins the word to the
//! net, and a word touching two nets shorts them. The pour already keeps
//! clear of the letters; this is the checker's half.
//!
//! Each stroke of each word is measured against every pad, track and via on
//! its layer, and each piece of copper too near a word is one row, at the
//! place they come nearest. What a word keeps from a piece of copper is the
//! fab's minimum, or what that copper's net or pad asks when it asks for more.
//! Copper of no net is not measured against a word: two pieces of copper that
//! belong to nobody join nothing, the rule `clearance` keeps for tracks and
//! vias on no net. A pad on no net is measured, as `clearance` measures it.

use bevy_ecs::entity::Entity;
use cypcb_core::{Nm, Point};
use cypcb_world::components::trace::{Trace, Via};
use cypcb_world::components::{BoardText, FootprintRef, NetId};
use cypcb_world::footprint::SilkShape;
use cypcb_world::in_build_order;
use cypcb_world::BoardWorld;
use hashbrown::HashMap;

use crate::presets::DesignRules;
use crate::violation::DrcViolation;

use super::clearance::{component_pads, segment_closest, segment_to_copper_distance};
use super::DrcRule;

/// Rule for the distance between words in copper and the copper around them.
pub struct WordsInCopperRule;

/// The nearest a word comes to one piece of copper.
struct Nearest {
    distance: i64,
    at: Point,
    required: Nm,
}

impl DrcRule for WordsInCopperRule {
    fn name(&self) -> &'static str {
        "words-in-copper"
    }

    fn check(&self, world: &mut BoardWorld, rules: &DesignRules) -> Vec<DrcViolation> {
        let words: Vec<(Entity, BoardText)> = {
            let ecs = world.ecs_mut();
            in_build_order::<(Entity, &BoardText)>(ecs)
                .into_iter()
                .filter(|(_, text)| text.copper.is_some())
                .map(|(entity, text)| (entity, text.clone()))
                .collect()
        };
        if words.is_empty() {
            return Vec::new();
        }

        // What a net asks of the copper beside it, where it asks more than the
        // fab's minimum.
        let asks = |world: &BoardWorld, net: NetId| -> Nm {
            world
                .net_constraints(net)
                .and_then(|constraints| constraints.clearance)
                .map_or(rules.min_clearance, |stated| {
                    stated.max(rules.min_clearance)
                })
        };

        let parts: HashMap<u32, Entity> = {
            let ecs = world.ecs_mut();
            in_build_order::<(Entity, &FootprintRef)>(ecs)
                .into_iter()
                .map(|(entity, _)| (entity.index(), entity))
                .collect()
        };
        let pads = component_pads(world);
        let traces: Vec<(Entity, Trace)> = {
            let ecs = world.ecs_mut();
            in_build_order::<(Entity, &Trace)>(ecs)
                .into_iter()
                .map(|(entity, trace)| (entity, trace.clone()))
                .collect()
        };
        let vias: Vec<(Entity, Via)> = {
            let ecs = world.ecs_mut();
            in_build_order::<(Entity, &Via)>(ecs)
                .into_iter()
                .map(|(entity, via)| (entity, *via))
                .collect()
        };

        let mut violations = Vec::new();
        for (word, text) in &words {
            let Some(width) = text.copper else { continue };
            let half = width.0 / 2;
            let mask = text.layer.to_copper_mask();
            let strokes: Vec<([i64; 2], [i64; 2])> = cypcb_world::silk_text::centred_strokes(
                &text.content,
                text.position,
                text.height,
                width,
            )
            .into_iter()
            .filter_map(|shape| match shape {
                SilkShape::Segment { start, end, .. } => {
                    Some(([start.x.0, start.y.0], [end.x.0, end.y.0]))
                }
                SilkShape::Circle { .. } => None,
            })
            .collect();
            // The nearest each piece of copper comes, keyed by its entity and,
            // for a part, the pad.
            let mut nearest: Vec<(Entity, Nearest)> = Vec::new();
            let mut keep = |other: Entity, found: Nearest| {
                if found.distance < found.required.0 {
                    nearest.push((other, found));
                }
            };

            let mut part_indices: Vec<&u32> = pads.keys().collect();
            part_indices.sort();
            for index in part_indices {
                let Some(&part) = parts.get(index) else {
                    continue;
                };
                for pad in &pads[index] {
                    if pad.layer_mask & mask == 0 {
                        continue;
                    }
                    let required = pad.clearance.map_or_else(
                        || pad.net.map_or(rules.min_clearance, |net| asks(world, net)),
                        |own| own.max(rules.min_clearance),
                    );
                    let mut best: Option<(i64, Point)> = None;
                    for copper in pad.all_copper() {
                        for &(from, to) in &strokes {
                            let (at, gap) = segment_to_copper_distance(from, to, copper);
                            let gap = (gap - half).max(0);
                            if best.is_none_or(|(d, _)| gap < d) {
                                best = Some((gap, at));
                            }
                        }
                    }
                    if let Some((distance, at)) = best {
                        keep(
                            part,
                            Nearest {
                                distance,
                                at,
                                required,
                            },
                        );
                    }
                }
            }

            for (entity, trace) in &traces {
                if trace.layer != text.layer {
                    continue;
                }
                let Some(net) = trace.net_id else { continue };
                let mut best: Option<(i64, Point)> = None;
                for (segment, trace_width) in trace.strokes() {
                    let (a, b) = (
                        [segment.start.x.0, segment.start.y.0],
                        [segment.end.x.0, segment.end.y.0],
                    );
                    for &(from, to) in &strokes {
                        let (at, gap) = segment_closest(from, to, a, b);
                        let gap = (gap - half - trace_width.0 / 2).max(0);
                        if best.is_none_or(|(d, _)| gap < d) {
                            best = Some((gap, at));
                        }
                    }
                }
                if let Some((distance, at)) = best {
                    keep(
                        *entity,
                        Nearest {
                            distance,
                            at,
                            required: asks(world, net),
                        },
                    );
                }
            }

            for (entity, via) in &vias {
                if via.copper_mask() & mask == 0 {
                    continue;
                }
                let Some(net) = via.net_id else { continue };
                let centre = [via.position.x.0, via.position.y.0];
                let mut best: Option<i64> = None;
                for &(from, to) in &strokes {
                    let (_, gap) = segment_closest(from, to, centre, centre);
                    let gap = (gap - half - via.outer_diameter.0 / 2).max(0);
                    if best.is_none_or(|d| gap < d) {
                        best = Some(gap);
                    }
                }
                if let Some(distance) = best {
                    keep(
                        *entity,
                        Nearest {
                            distance,
                            at: via.position,
                            required: asks(world, net),
                        },
                    );
                }
            }

            // Named as every clearance row is, by the pair: `word 'TOP' <-> U1`.
            for (other, found) in nearest {
                violations.push(DrcViolation::clearance(
                    *word,
                    other,
                    Nm(found.distance),
                    found.required,
                    found.at,
                ));
            }
        }
        violations
    }
}
