//! Findings the designer has looked at and will build.
//!
//! `accept "courtyard-clearance" on J1, J2 because "one shroud covers both"`.
//!
//! Every board somebody builds breaks a rule on purpose somewhere, and a list
//! that always has three rows in it is a list nobody reads the fourth row of.
//! What is accepted leaves the list of violations and keeps its place in the
//! report, with the reason beside it.
//!
//! Three things keep a statement from hiding more than it says:
//!
//! - it names **every** part, pin and net in the finding, so a third part
//!   pushed against `J1` next year is news;
//! - copper touching copper is never accepted, because no reason makes a
//!   shorted board work;
//! - one that matches nothing is reported, so a statement left behind after
//!   the board changed does not sit there waiting for a fault to hide.

use std::collections::BTreeSet;

use bevy_ecs::entity::Entity;
use cypcb_core::Nm;
use cypcb_parser::ast::{AcceptDef, AcceptSubject, Span};
use cypcb_world::components::zone::Zone;
use cypcb_world::components::{NetId, PadInstance, RefDes};
use cypcb_world::dsl::accept_as_written;
use cypcb_world::BoardWorld;

use crate::violation::{DrcViolation, ViolationKind};

/// A finding the design accepts.
#[derive(Debug, Clone)]
pub struct Accepted {
    /// What the checker found.
    pub violation: DrcViolation,
    /// Why it is all right, in the designer's words.
    pub reason: String,
    /// The statement that accepts it.
    pub span: Span,
}

/// An `accept` that accepts nothing on this board.
#[derive(Debug, Clone)]
pub struct Unmatched {
    /// The statement, as it is written.
    pub statement: String,
    /// Why nothing matches it.
    pub why: String,
    /// Where it is.
    pub span: Span,
}

/// One thing a finding is about, as the language can name it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Feature {
    Part(String),
    Pin(String, String),
    Net(String),
}

impl Feature {
    fn of(subject: &AcceptSubject) -> Self {
        match subject {
            AcceptSubject::Part { name } => Feature::Part(name.value.clone()),
            AcceptSubject::Pin { pin } => {
                Feature::Pin(pin.component.value.clone(), pin.pin.to_string())
            }
            AcceptSubject::Net { name } => Feature::Net(name.value.clone()),
        }
    }

    /// What an entity is called, or nothing for one the language has no name
    /// for - the board itself, a keepout, copper on no net.
    fn named(world: &BoardWorld, entity: Entity) -> Option<Self> {
        if let Some(refdes) = world.get::<RefDes>(entity) {
            return Some(Feature::Part(refdes.as_str().to_string()));
        }
        if let Some(pad) = world.get::<PadInstance>(entity) {
            return world
                .get::<RefDes>(pad.parent)
                .map(|refdes| Feature::Part(refdes.as_str().to_string()));
        }
        let net = world
            .get::<NetId>(entity)
            .copied()
            .or_else(|| world.get::<Zone>(entity).and_then(|zone| zone.net))?;
        world
            .net_name(net)
            .map(|name| Feature::Net(name.to_string()))
    }
}

/// Everything a finding is about, or nothing when part of it has no name.
fn features(world: &BoardWorld, violation: &DrcViolation) -> Option<BTreeSet<Feature>> {
    let mut found = BTreeSet::new();
    for entity in std::iter::once(violation.entity).chain(violation.other_entity) {
        found.insert(Feature::named(world, entity)?);
    }
    // A pin no copper reaches is about the pin, and the part has others.
    if let Some((part, pin)) = violation.pin() {
        found.remove(&Feature::Part(part.to_string()));
        found.insert(Feature::Pin(part.to_string(), pin.to_string()));
    }
    Some(found)
}

fn is_a_short(violation: &DrcViolation) -> bool {
    violation.kind == ViolationKind::Clearance && violation.actual == Some(Nm::ZERO)
}

/// Take what the design accepts out of what the checker found.
pub(crate) fn accept(
    world: &BoardWorld,
    found: Vec<DrcViolation>,
) -> (Vec<DrcViolation>, Vec<Accepted>, Vec<Unmatched>) {
    let statements = world.accepted();
    if statements.is_empty() {
        return (found, Vec::new(), Vec::new());
    }
    let asked: Vec<(&AcceptDef, BTreeSet<Feature>)> = statements
        .iter()
        .map(|accept| (accept, accept.subjects.iter().map(Feature::of).collect()))
        .collect();

    let mut used = vec![false; asked.len()];
    let mut only_shorts = vec![false; asked.len()];
    let mut left = Vec::new();
    let mut accepted = Vec::new();
    for violation in found {
        let kind = violation.kind.to_string();
        let about = features(world, &violation);
        let mut reason = None;
        for (index, (accept, named)) in asked.iter().enumerate() {
            if accept.finding.value != kind || about.as_ref() != Some(named) {
                continue;
            }
            if is_a_short(&violation) {
                only_shorts[index] = true;
                continue;
            }
            used[index] = true;
            reason.get_or_insert(*accept);
        }
        match reason {
            Some(accept) => accepted.push(Accepted {
                violation,
                reason: accept.reason.value.clone(),
                span: accept.span,
            }),
            None => left.push(violation),
        }
    }

    let unmatched = asked
        .iter()
        .enumerate()
        .filter(|(index, _)| !used[*index])
        .map(|(index, (accept, named))| Unmatched {
            statement: accept_as_written(accept),
            why: why_not(world, accept, named, only_shorts[index]),
            span: accept.span,
        })
        .collect();
    (left, accepted, unmatched)
}

/// What to change in a statement that matched nothing, the surest thing first.
fn why_not(
    world: &BoardWorld,
    accept: &AcceptDef,
    named: &BTreeSet<Feature>,
    short: bool,
) -> String {
    if short {
        return "this is copper touching copper, and no reason makes that board work".to_string();
    }
    let kinds: Vec<String> = ViolationKind::ALL.iter().map(|k| k.to_string()).collect();
    if !kinds.contains(&accept.finding.value) {
        return format!(
            "`{}` is not a kind of finding. They are: {}",
            accept.finding.value,
            kinds.join(", ")
        );
    }
    let parts: BTreeSet<String> = world
        .ecs()
        .iter_entities()
        .filter_map(|entity| entity.get::<RefDes>().map(|r| r.as_str().to_string()))
        .collect();
    for feature in named {
        match feature {
            Feature::Part(part) | Feature::Pin(part, _) if !parts.contains(part) => {
                return format!("there is no part `{part}` on this board");
            }
            Feature::Net(net) if world.get_net(net).is_none() => {
                return format!("there is no net `{net}` on this board");
            }
            _ => {}
        }
    }
    "the checker finds nothing that is about exactly this. A finding is accepted by naming \
     every part and net in it, and the pin where it is about a pin"
        .to_string()
}
