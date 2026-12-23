//! CodeYourPCB Design Rule Check (DRC) Engine
//!
//! Validates PCB designs against manufacturer constraints before fabrication.
//! Uses the spatial index for efficient clearance checking with O(log n) queries.
//!
//! # Architecture
//!
//! DRC rules are implemented as structs that implement the [`DrcRule`] trait.
//! The engine runs all enabled rules against the board and collects violations.
//!
//! # Usage
//!
//! `no_run` rather than `ignore`: the example needs a board to say anything, so
//! it is not run, but it is compiled. It was `ignore` until 2026-09-14 and it
//! did not compile - it passed `&world` where `run_drc` takes `&mut`, on the
//! front page of this crate, where a reader copies from.
//!
//! ```no_run
//! use cypcb_drc::{run_drc, DesignRules, Preset, PresetRules};
//! use cypcb_world::BoardWorld;
//!
//! let mut world = BoardWorld::new();
//! // ... load board ...
//!
//! // Use a manufacturer preset
//! let rules = DesignRules::jlcpcb_2layer();
//! let result = run_drc(&mut world, &rules);
//!
//! // Or lookup by name (from DSL parsing)
//! let preset = Preset::from_name("pcbway").unwrap();
//! let _rules = preset.rules();
//!
//! if result.passed() {
//!     println!("Board passes DRC!");
//! } else {
//!     println!("{} violations found", result.violation_count());
//!     for violation in &result.violations {
//!         println!("  {}: {}", violation.kind, violation.message);
//!     }
//! }
//! ```

pub mod accepted;
pub mod net_rules;
pub mod presets;
pub mod rules;
pub mod table_choice;
pub mod violation;

pub use accepted::{Accepted, Unmatched};
pub use net_rules::{copper_layer_count, preset_for_world, ruleset_for_world};
pub use presets::{DesignRules, Preset, PresetRules};
/// The trace width that hits an impedance target in a given stack position.
///
/// The checker's own inverse, published so the language server answers the
/// same question with the same arithmetic.
pub use rules::impedance::width_for as impedance_width_for;
pub use rules::DrcRule;
pub use table_choice::{table_for, table_for_editor, UnknownTable};
pub use violation::{clearance_contacts, pair_of, shortfall, shorts, DrcViolation, ViolationKind};

use cypcb_world::in_build_order;
use cypcb_world::BoardWorld;

use hashbrown::HashMap;

/// Result of running DRC on a board.
#[derive(Debug, Clone, Default)]
pub struct DrcResult {
    /// List of violations found.
    pub violations: Vec<DrcViolation>,
    /// Time taken to run DRC in milliseconds (for performance tracking).
    pub duration_ms: u64,
    /// What the design accepts with an `accept` statement. Found like the
    /// rest, and not among the violations.
    pub accepted: Vec<Accepted>,
    /// The `accept` statements nothing on the board matches.
    pub unmatched: Vec<Unmatched>,
}

impl DrcResult {
    /// Check if the board passed all checks.
    ///
    /// # Examples
    ///
    /// ```
    /// use cypcb_drc::DrcResult;
    ///
    /// let result = DrcResult { duration_ms: 10, ..DrcResult::default() };
    /// assert!(result.passed());
    /// ```
    pub fn passed(&self) -> bool {
        self.violations.is_empty()
    }

    /// Number of violations found.
    ///
    /// # Examples
    ///
    /// ```
    /// use cypcb_drc::DrcResult;
    ///
    /// let result = DrcResult { duration_ms: 10, ..DrcResult::default() };
    /// assert_eq!(result.violation_count(), 0);
    /// ```
    pub fn violation_count(&self) -> usize {
        self.violations.len()
    }
}

/// Run DRC on a board world.
///
/// Executes all enabled rules against the board and returns accumulated violations.
///
/// # Arguments
///
/// * `world` - The board world to check (mutable for ECS queries)
/// * `rules` - Design rules to check against
///
/// # Returns
///
/// DrcResult with all violations found.
///
/// # Examples
///
/// ```rust,ignore
/// use cypcb_drc::{run_drc, DesignRules};
/// use cypcb_world::BoardWorld;
///
/// let mut world = BoardWorld::new();
/// let rules = DesignRules::default();
/// let result = run_drc(&mut world, &rules);
/// println!("DRC completed in {}ms", result.duration_ms);
/// ```
pub fn run_drc(world: &mut BoardWorld, rules: &DesignRules) -> DrcResult {
    // Timing - skip in WASM (Instant may not work reliably)
    #[cfg(not(target_arch = "wasm32"))]
    let start = std::time::Instant::now();

    let mut violations = Vec::new();

    // Create all rule checkers
    let checkers: Vec<Box<dyn DrcRule>> = vec![
        Box::new(rules::ClearanceRule),
        // Words etched into copper belong to no net, and a track through one
        // joins them; the pour keeps clear of them, and so must the rest.
        Box::new(rules::WordsInCopperRule),
        Box::new(rules::MinDrillSizeRule),
        Box::new(rules::MinTraceWidthRule),
        Box::new(rules::UnconnectedPinRule),
        Box::new(rules::KeepoutRule),
        Box::new(rules::EdgeClearanceRule),
        Box::new(rules::AnnularRingRule),
        Box::new(rules::HoleToHoleRule),
        Box::new(rules::MountingHoleClearanceRule),
        Box::new(rules::ViaDiameterRule),
        Box::new(rules::ViaDrillRule),
        Box::new(rules::CourtyardClearanceRule),
        Box::new(rules::SolderMaskBridgeRule),
        Box::new(rules::SilkClearanceRule),
        Box::new(rules::TraceCurrentRule),
        Box::new(rules::ImpedanceRule),
        Box::new(rules::NeckDownRule),
        Box::new(rules::ZoneOverlapRule),
        Box::new(rules::PourIslandRule),
        // Registered on 2026-08-07, once the router stopped leaving routes in
        // two halves. It asks the question `UnconnectedPinRule` cannot: the
        // schematic naming a net for a pin says nothing about whether anybody
        // laid the copper.
        Box::new(rules::UnroutedPinRule),
        // And the question it cannot answer: every pin of a net cut in two is
        // reached by copper, just not by the same copper.
        Box::new(rules::NetSplitRule),
        Box::new(rules::AssertionRule),
        Box::new(rules::DiffPairSkewRule),
        Box::new(rules::StackupRule),
        Box::new(rules::PasteClearanceRule),
        Box::new(rules::HoleToEdgeRule),
        Box::new(rules::SlotClearanceRule),
        Box::new(rules::PadLandRule),
        Box::new(rules::LandOutsideCourtyardRule),
        Box::new(rules::PadEntryRule),
        Box::new(rules::DrillAspectRatioRule),
        // A blind or buried via is a hole drilled in its own lamination
        // cycle. Both flags a fab table sets for them had been dropped before
        // they reached any rule, so nothing asked whether the house drills
        // one - the same gap `castellated_holes_allowed` had.
        Box::new(rules::ViaSpanRule),
        // A plated hole in a bend cracks: the barrel is copper and the
        // laminate around it moves. Reports nothing on a board that declares
        // no flexible region, which is every board this project shipped
        // before rigid-flex had a word here.
        Box::new(rules::FlexHoleRule),
        // An area a design names has to be an area. A rectangle whose corners
        // share an edge contains nothing, and every reader of it - the handoff
        // document, the 3D view, the copper filler - is pointed at a shape
        // that is not there.
        Box::new(rules::EmptyAreaRule),
        // And it has to be on the board. Copper pours are left to
        // `edge-clearance`, which already measures copper against the edge; a
        // second row for one fault teaches a reader to skim the panel.
        Box::new(rules::AreaOffBoardRule),
        // And two areas the stack states a build for cannot cover the same
        // strip: the handoff writes a group for each, so a fabricator reading
        // both is told the board is two thicknesses in one place.
        Box::new(rules::AreaOverlapRule),
        // And a fold no tighter than the ribbon takes: the copper on the
        // outside of a tight bend is stretched past what the laminate holds,
        // and every house publishes the limit as a multiple of the ribbon's
        // own thickness.
        Box::new(rules::BendRadiusRule),
        // And copper that crosses a fold rather than following it: IPC-2223
        // routes a bend area perpendicular to the bend, so every conductor
        // takes the same strain over it.
        Box::new(rules::FlexTraceAngleRule),
        // And copper that meets copper at less than a right angle: etchant
        // trapped in the corner keeps working after the rest of the board is
        // finished, and undercuts the trace where it was drawn full width.
        Box::new(rules::AcuteAngleRule),
        // And a plane poured solid across a fold: a sheet of copper over a
        // bend cracks the way a trace along one does, at the width of the
        // whole plane, which is why IPC-2223 asks for a hatched polygon there.
        Box::new(rules::SolidPourInBendRule),
        // And a mesh the house can actually etch: a line of a hatch is copper
        // like any other and the space between two lines is clearance, so both
        // are held to the table every other feature is held to.
        Box::new(rules::HatchEtchableRule),
    ];

    // Run each checker. Two of them ask which copper is joined to which, and
    // the pours are filled once for both.
    rules::hold_copper(world, rules);
    for checker in &checkers {
        violations.extend(checker.check(world, rules));
    }
    rules::let_go_of_copper(world);

    // Sort into a canonical order. The rules run in a fixed sequence, but each
    // one walks the spatial index or an ECS query, and neither promises the
    // same order twice. An unsorted report makes two runs of the same board
    // undiffable and leaves anything that consumes the list - a repair pass, a
    // regression baseline - reading noise.
    violations.sort_by_key(|v| {
        (
            v.kind as u8,
            v.location.x.0,
            v.location.y.0,
            v.entity.index(),
            v.other_entity.map_or(u32::MAX, |e| e.index()),
        )
    });

    // Enrich violation messages with entity names (refdes, net, pad info).
    // Build lookups from ECS once, then annotate all violations.
    enrich_violation_messages(&mut violations, world);

    let (violations, accepted, unmatched) = accepted::accept(world, violations);

    #[cfg(not(target_arch = "wasm32"))]
    let duration_ms = start.elapsed().as_millis() as u64;
    #[cfg(target_arch = "wasm32")]
    let duration_ms = 0; // Skip timing in WASM

    DrcResult {
        violations,
        duration_ms,
        accepted,
        unmatched,
    }
}

/// Enrich violation messages with human-readable entity identifiers.
///
/// Builds lookups from ECS (entity → refdes, entity → net name, entity → pad parent)
/// and prepends entity identifiers to each violation message so users can see
/// which components/traces are involved.
fn enrich_violation_messages(violations: &mut [DrcViolation], world: &mut BoardWorld) {
    use cypcb_world::components::trace::{Trace, Via};
    use cypcb_world::components::{NetId, PadInstance, RefDes};

    // Entity index → refdes string
    let refdes_map: HashMap<u32, String> = {
        let ecs = world.ecs_mut();
        in_build_order::<(bevy_ecs::entity::Entity, &RefDes)>(ecs)
            .into_iter()
            .map(|(e, r)| (e.index(), r.as_str().to_string()))
            .collect()
    };

    // Entity index → net name (for traces/vias with NetId)
    let net_name_map: HashMap<u32, String> = {
        let ecs = world.ecs_mut();
        let pairs: Vec<_> = in_build_order::<(bevy_ecs::entity::Entity, &NetId)>(ecs)
            .into_iter()
            .map(|(e, n)| (e.index(), *n))
            .collect();

        pairs
            .into_iter()
            .filter_map(|(idx, net_id)| world.net_name(net_id).map(|name| (idx, name.to_string())))
            .collect()
    };

    // Entity index → parent refdes (for PadInstance entities)
    let pad_parent_map: HashMap<u32, String> = {
        let ecs = world.ecs_mut();
        let pads: Vec<_> = in_build_order::<(bevy_ecs::entity::Entity, &PadInstance)>(ecs)
            .into_iter()
            .map(|(e, pi)| (e.index(), pi.parent.index()))
            .collect();
        pads.into_iter()
            .filter_map(|(idx, parent_idx)| refdes_map.get(&parent_idx).map(|r| (idx, r.clone())))
            .collect()
    };

    // Entity index → "trace on <net>" or "via on <net>"
    let trace_label_map: HashMap<u32, String> = {
        let ecs = world.ecs_mut();
        in_build_order::<(bevy_ecs::entity::Entity, &Trace)>(ecs)
            .into_iter()
            .map(|(e, _)| {
                let net = net_name_map
                    .get(&e.index())
                    .map(|n| n.as_str())
                    .unwrap_or("?");
                (e.index(), format!("trace '{}'", net))
            })
            .collect()
    };

    let via_label_map: HashMap<u32, String> = {
        let ecs = world.ecs_mut();
        in_build_order::<(bevy_ecs::entity::Entity, &Via)>(ecs)
            .into_iter()
            .map(|(e, _)| {
                let net = net_name_map
                    .get(&e.index())
                    .map(|n| n.as_str())
                    .unwrap_or("?");
                (e.index(), format!("via '{}'", net))
            })
            .collect()
    };

    // A teardrop is copper of its track's net, and is named for it.
    let teardrop_label_map: HashMap<u32, String> = cypcb_world::teardrop::teardrop_copper(world)
        .into_iter()
        .map(|(e, _, _)| {
            let net = net_name_map
                .get(&e.index())
                .map(|n| n.as_str())
                .unwrap_or("?");
            (e.index(), format!("teardrop '{}'", net))
        })
        .collect();

    let pour_label_map: HashMap<u32, String> = world
        .all_zones()
        .into_iter()
        .filter(|(_, zone, _)| zone.is_copper_pour())
        .map(|(e, zone, _)| {
            let net = zone.net.and_then(|net| world.net_name(net)).unwrap_or("?");
            (e.index(), format!("pour '{}'", net))
        })
        .collect();

    // A word etched into copper, named by what it says.
    let word_label_map: HashMap<u32, String> = {
        let ecs = world.ecs_mut();
        in_build_order::<(
            bevy_ecs::entity::Entity,
            &cypcb_world::components::BoardText,
        )>(ecs)
        .into_iter()
        .filter(|(_, text)| text.copper.is_some())
        .map(|(e, text)| (e.index(), format!("word '{}'", text.content)))
        .collect()
    };

    // Helper: get human label for an entity
    let label = |idx: u32| -> String {
        if let Some(r) = refdes_map.get(&idx) {
            return r.clone();
        }
        if let Some(r) = pad_parent_map.get(&idx) {
            return format!("pad on {}", r);
        }
        if let Some(l) = trace_label_map.get(&idx) {
            return l.clone();
        }
        if let Some(l) = via_label_map.get(&idx) {
            return l.clone();
        }
        if let Some(l) = teardrop_label_map.get(&idx) {
            return l.clone();
        }
        if let Some(l) = pour_label_map.get(&idx) {
            return l.clone();
        }
        if let Some(l) = word_label_map.get(&idx) {
            return l.clone();
        }
        // Nothing in the world names this entity. Rather than invent a label,
        // say nothing: a message that already reads as a sentence is better
        // without `entity #0:` in front of it.
        String::new()
    };

    for v in violations.iter_mut() {
        let primary = label(v.entity.index());
        let secondary = v.other_entity.map(|e| label(e.index()));

        // Prepend entity info to the message
        let between = match (primary.is_empty(), secondary) {
            (true, _) => String::new(),
            (false, Some(ref other)) if !other.is_empty() => {
                format!("{} ↔ {}: ", primary, other)
            }
            (false, _) => format!("{}: ", primary),
        };

        // Only prepend if message doesn't already contain the refdes
        if !between.is_empty() && !v.message.contains(&primary) {
            v.message = format!("{}{}", between, v.message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_drc_result_passed_empty() {
        let result = DrcResult::default();
        assert!(result.passed());
        assert_eq!(result.violation_count(), 0);
    }

    #[test]
    fn test_drc_result_with_violations() {
        use bevy_ecs::entity::Entity;
        use cypcb_core::Point;

        let result = DrcResult {
            violations: vec![DrcViolation::unconnected_pin(
                Entity::from_raw(1),
                "1",
                "R1",
                Point::ORIGIN,
            )],
            duration_ms: 5,
            ..DrcResult::default()
        };

        assert!(!result.passed());
        assert_eq!(result.violation_count(), 1);
    }

    #[test]
    fn test_run_drc_empty_world() {
        let mut world = BoardWorld::new();
        let rules = DesignRules::default();
        let result = run_drc(&mut world, &rules);

        // Empty world should have no violations
        assert!(result.passed());
    }
}
