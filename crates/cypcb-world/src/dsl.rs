//! Writing a routed board back out as `.cypcb` source.
//!
//! The project's promise is that traces persist as readable code rather than
//! as a binary the user cannot inspect. This is the half that makes that true:
//! a routed `BoardWorld` becomes `trace` and `via` blocks a designer can read,
//! edit and put under version control.
//!
//! Lives here rather than in the WASM engine because the command line needs it
//! too, and one implementation is the point.
//!
//! # What this cannot say yet
//!
//! The writer can only be as complete as the language. Two things a `Via`
//! carries have no syntax, so they are rebuilt from defaults on the way back
//! in rather than read:
//!
//! - **its outer diameter.** Rebuilt as twice the drill, which is what both
//!   the router and `sync` assume, so nothing is lost today and a via with a
//!   deliberate ring would be. Proposed syntax when it matters:
//!   `via 10mm,12mm drill 0.3mm diameter 0.6mm`.
//!
//! Which layers a via joins is written now - `layers Top to Inner1` - and left
//! off when the via goes through, which is what a via with no stated pair
//! means.

use crate::in_build_order;
use std::collections::BTreeMap;
use std::fmt::Write;

use crate::components::trace::{Trace, TraceSegment, Via};
use crate::components::Layer;
use crate::world::BoardWorld;

/// Split a trace's segments into runs that actually join end to end.
///
/// Returns one slice per chain. A segment whose start is not the previous
/// segment's end begins a new one.
fn contiguous_runs(
    segments: &[crate::components::trace::TraceSegment],
) -> Vec<&[crate::components::trace::TraceSegment]> {
    let mut runs = Vec::new();
    let mut start = 0usize;
    for i in 1..segments.len() {
        if segments[i].start != segments[i - 1].end {
            runs.push(&segments[start..i]);
            start = i;
        }
    }
    if start < segments.len() {
        runs.push(&segments[start..]);
    }
    runs
}

/// Format millimetres so a round trip is exact.
///
/// Six decimal places is 1nm resolution, which guarantees nm -> mm string ->
/// parse -> nm returns the value it started with.
/// ` -0.05mm`, ` -10%` or ` -0.05mm -10%`: what follows `paste`.
fn paste_words(paste: crate::components::PasteMargin) -> String {
    let mut words = String::new();
    if let Some(margin) = paste.margin {
        words.push_str(&format!(" {}mm", format_mm(margin.0 as f64 / 1e6)));
    }
    if let Some(ppm) = paste.ratio_ppm {
        words.push_str(&format!(" {}%", ppm as f64 / 10_000.0));
    }
    words
}

fn format_mm(mm: f64) -> String {
    format!("{:.6}", mm)
}

/// A number as the language would read it back: `10`, `0.5`, `1.27`.
/// The suffix the writer files a bottom part's footprint under once it has
/// set it upright. Not a name a design can write, like `@bottom`.
const AS_PLACED: &str = "@as-placed";

/// A point as the language writes one: `Xmm, Ymm`.
fn point_as_written(at: cypcb_core::Point) -> String {
    format!(
        "{}mm, {}mm",
        format_mm(at.x.0 as f64 / 1e6),
        format_mm(at.y.0 as f64 / 1e6)
    )
}

/// A piece of copper drawn on a pad, as the language writes it.
/// The `on` list for a pad, when its layers are not its kind's, and whether
/// the list says all of them.
///
/// A drilled pad is copper on every layer and mask on both faces, a surface
/// pad copper, paste and mask on its face; `on` names the kinds of layer a
/// pad is on, and for a drilled pad its mask and paste are on both faces.
fn pad_layers_as_written(pad: &crate::footprint::PadDef) -> (Option<String>, bool) {
    use crate::components::Layer;
    let has = |layer: Layer| pad.layers.contains(&layer);
    let copper = pad.layers.iter().any(|layer| layer.is_copper());
    let drilled = pad.drill.is_some();
    let (mask, paste, whole) = if drilled {
        (
            has(Layer::TopMask) || has(Layer::BottomMask),
            has(Layer::TopPaste) || has(Layer::BottomPaste),
            has(Layer::TopMask) == has(Layer::BottomMask)
                && has(Layer::TopPaste) == has(Layer::BottomPaste),
        )
    } else {
        let other_face = pad.layers.iter().any(|layer| {
            matches!(
                layer,
                Layer::BottomCopper | Layer::BottomMask | Layer::BottomPaste | Layer::Inner(_)
            )
        });
        (has(Layer::TopMask), has(Layer::TopPaste), !other_face)
    };
    if !copper && !mask && !paste {
        return (None, false);
    }
    let kind = (true, true, !drilled);
    if (copper, mask, paste) == kind {
        return (None, whole);
    }
    let words: Vec<&str> = [(copper, "copper"), (mask, "mask"), (paste, "paste")]
        .into_iter()
        .filter_map(|(on, word)| on.then_some(word))
        .collect();
    (Some(words.join(", ")), whole)
}

fn drawn_as_written(piece: &crate::footprint::DrawnCopper) -> String {
    let path = |points: &[cypcb_core::Point]| {
        points
            .iter()
            .map(|&at| point_as_written(at))
            .collect::<Vec<_>>()
            .join(" to ")
    };
    match piece {
        crate::footprint::DrawnCopper::Filled(corners) => format!("fill {}", path(corners)),
        crate::footprint::DrawnCopper::Stroke {
            path: points,
            width,
        } => format!(
            "line {} width {}mm",
            path(points),
            format_mm(width.0 as f64 / 1e6)
        ),
        crate::footprint::DrawnCopper::Dot { centre, radius } => format!(
            "dot {} radius {}mm",
            point_as_written(*centre),
            format_mm(radius.0 as f64 / 1e6)
        ),
    }
}

fn format_number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{value:.0}")
    } else {
        let text = format!("{value:.6}");
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// A value with the tolerance it was stated with: `10kohm +/- 5%`,
/// `3.3V +/- 0.1V`, `100nF to 220nF`.
///
/// The tolerance was once thought to have no written form, and the writer
/// dropped every assertion carrying one: `examples/v2-constraints.cypcb` went
/// in with five and came back with two. The grammar reads all three forms.
fn physical_as_written(value: &cypcb_parser::ast::PhysicalValue) -> String {
    use cypcb_parser::ast::ToleranceKind;
    let base = format!("{}{}", format_number(value.value), value.unit);
    match value.tolerance.as_ref().map(|t| &t.kind) {
        None => base,
        Some(ToleranceKind::Percentage { value }) => {
            format!("{base} +/- {}%", format_number(*value))
        }
        Some(ToleranceKind::Absolute(by)) => format!("{base} +/- {}", physical_as_written(by)),
        Some(ToleranceKind::Range(to)) => format!("{base} to {}", physical_as_written(to)),
    }
}

/// One operand of an assertion, or `None` when it cannot be spelled.
fn assert_operand_as_written(operand: &cypcb_parser::ast::AssertOperand) -> Option<String> {
    use cypcb_parser::ast::AssertOperand;
    match operand {
        AssertOperand::QualifiedName { parts, .. } => Some(parts.join(".")),
        AssertOperand::Physical(value) => Some(physical_as_written(value)),
        AssertOperand::Dimension(dimension) => Some(format!(
            "{}{}",
            format_number(dimension.value),
            dimension.unit
        )),
        AssertOperand::Number { value, .. } => Some(format_number(*value)),
    }
}

/// An `accept` statement as the language spells it.
///
/// Public because the checker quotes the statement back when nothing on the
/// board matches it.
pub fn accept_as_written(accept: &cypcb_parser::ast::AcceptDef) -> String {
    use cypcb_parser::ast::AcceptSubject;
    let subjects: Vec<String> = accept
        .subjects
        .iter()
        .map(|subject| match subject {
            AcceptSubject::Part { name } => name.value.clone(),
            AcceptSubject::Pin { pin } => format!("{}.{}", pin.component.value, pin.pin),
            AcceptSubject::Net { name } => format!("net {}", net_name_as_written(&name.value)),
        })
        .collect();
    format!(
        "accept \"{}\" on {} because \"{}\"",
        accept.finding.value,
        subjects.join(", "),
        accept.reason.value
    )
}

/// One assertion as a statement, or `None` when a half of it cannot be spelled.
fn assert_as_written(expression: &cypcb_parser::ast::AssertExpression) -> Option<String> {
    use cypcb_parser::ast::AssertExpression;
    match expression {
        AssertExpression::Comparison {
            left, op, right, ..
        } => Some(format!(
            "assert {} {op} {}",
            assert_operand_as_written(left)?,
            assert_operand_as_written(right)?
        )),
        AssertExpression::Within { left, target, .. } => Some(format!(
            "assert {} within {}",
            assert_operand_as_written(left)?,
            physical_as_written(target)
        )),
    }
}

/// The constraint block for a net that asks for something, or nothing at all.
///
/// Written in the units the grammar reads: millimetres for a width, a
/// clearance and both halves of a neck, milliamps for a current, ohms for a
/// target impedance - which the model keeps in hundredths, so it comes back
/// out as a decimal.
fn net_constraints_as_written(asks: &crate::registry::NetConstraints) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(width) = asks.width {
        parts.push(format!("width {}mm", format_mm(width.to_mm())));
    }
    if let Some(clearance) = asks.clearance {
        parts.push(format!("clearance {}mm", format_mm(clearance.to_mm())));
    }
    if let Some(current) = asks.current_ma {
        parts.push(format!("current {current}mA"));
    }
    if let Some(impedance) = asks.impedance_ohms_x100 {
        parts.push(format!("impedance {}ohm", f64::from(impedance) / 100.0));
    }
    if let Some(neck) = asks.neck {
        parts.push(format!(
            "neck {}mm for {}mm",
            format_mm(neck.width.to_mm()),
            format_mm(neck.length.to_mm())
        ));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!(" [{}]", parts.join(" "))
    }
}

/// Render every trace and via on the board as `.cypcb` source.
///
/// Returns an empty string for a board with neither, so a caller can tell
/// "nothing routed" from "here is the routing".
/// Whether a name can be written into the language and read back out.
///
/// The grammar's `identifier` is `[a-zA-Z_][a-zA-Z0-9_]*` and there is no
/// quoted form, so a net called `VBUS+`, `D+` or `D-` - which is every USB
/// design there is - cannot be named at all. `from-kicad` interns whatever a
/// KiCad file carries, so a world can hold such a net even though a designer
/// could never have typed one.
///
/// Writing it anyway produces a file this project's own parser rejects, which
/// on the viewer's save path means work the user cannot reopen. Until the
/// grammar grows a quoted form, the writer omits what it cannot spell and says
/// so in the file - the same choice already made for copper pours a few lines
/// down, and for the same reason: a stated gap beats a silent one.
pub(crate) fn is_writable_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A pad name written so the readers get back what the model holds.
///
/// A bare number and a bare identifier are written as they are. Anything else
/// needs quotes, which is the form the grammar accepts for exactly this case:
/// `A1+`, a name starting with a digit and carrying a letter, a name with a
/// space in it. Writing such a name bare would produce a file this project
/// cannot read back, which is the round trip failing silently.
pub(crate) fn pad_name_as_written(name: &str) -> String {
    let bare_number = !name.is_empty() && name.chars().all(|c| c.is_ascii_digit());
    if bare_number || is_writable_identifier(name) {
        name.to_string()
    } else {
        format!("{:?}", name)
    }
}

/// A net name written so the readers get back what the model holds.
///
/// The same question a pad name asks, with one difference: a net is never a
/// bare number, so an identifier is the only unquoted form. `VBUS+`, `3V3` and
/// `D-` all come back quoted, which is what the grammar accepts and what
/// `net_name` was added for.
pub(crate) fn net_name_as_written(name: &str) -> String {
    if is_writable_identifier(name) {
        name.to_string()
    } else {
        format!("{:?}", name)
    }
}

/// Every piece of copper in the world, whoever drew it.
pub fn traces_as_dsl(world: &mut BoardWorld) -> String {
    traces_as_dsl_filtered(world, false)
}

/// Only the copper the router put there.
///
/// `cypcb route` writes its answer by appending trace blocks to a copy of the
/// source, so the source's own copper is already in the file: writing the
/// whole world on top of it produces the same trace twice. The board carried
/// it - `examples/routing-test.cypcb` declares one `trace VCC` by hand, the
/// router leaves it alone, and the written file held two identical blocks that
/// `cypcb check` reported as three violations of copper drawn over itself
/// while `cypcb route` reported none, because the world it measured held one.
///
/// Copper already on a net is kept and left alone. `apply_routes` despawns
/// every autorouted trace and every via marked `RouterPlaced` before it spawns
/// its own, so after it has run the world's autorouted traces and marked vias
/// are exactly this run's, and the rest is what the source said.
pub fn routed_traces_as_dsl(world: &mut BoardWorld) -> String {
    traces_as_dsl_filtered(world, true)
}

/// One piece of copper as a text can state it, whichever world it is in: the
/// net by its name, because two worlds number their nets apart.
#[derive(PartialEq)]
struct Stated {
    net: Option<String>,
    trace: Option<WrittenTrace>,
    via: Option<Via>,
}

/// The copper a board holds that its text does not.
pub struct CopperBeside {
    /// `trace` blocks for all of it.
    pub written: String,
    /// Where in the text the blocks are whose copper has been moved or taken
    /// away since, in order.
    pub outdated: Vec<(usize, usize)>,
}

/// What has to be written beside a text for the two to be this board.
///
/// `text` is the world the text makes and `loaded` the one the board was loaded
/// as. A `trace` block whose copper is all on the board is left to say so
/// itself. One that was loaded and whose copper is not all there any more is
/// outdated, and what is left of it is written with the rest. One that was
/// never loaded has been typed since and is nobody's to take out. No trace
/// comes from anywhere else: a module holds none and an import brings none in.
///
/// Copper the text states twice is written once: a save used to append every
/// trace of the board, so a file holds as many copies of a hand-written one as
/// it was saved times.
pub fn copper_beside(
    world: &mut BoardWorld,
    text: &mut BoardWorld,
    loaded: &mut BoardWorld,
) -> CopperBeside {
    let loaded: Vec<Stated> = stated(loaded)
        .into_iter()
        .map(|(copper, _)| copper)
        .collect();
    let (board, _): (Vec<Stated>, Vec<_>) = stated(world).into_iter().unzip();
    let mut spoken_for = vec![false; board.len()];

    let mut by_block: BTreeMap<(usize, usize), Vec<Stated>> = BTreeMap::new();
    for (copper, span) in stated(text) {
        by_block.entry(span).or_default().push(copper);
    }
    let mut kept: Vec<Stated> = Vec::new();
    let mut outdated = Vec::new();
    for (span, copper) in by_block {
        let mut found = Vec::new();
        for piece in &copper {
            let at = (0..board.len())
                .find(|at| !spoken_for[*at] && !found.contains(at) && board[*at] == *piece);
            found.extend(at);
        }
        if found.len() < copper.len() && copper.iter().all(|piece| loaded.contains(piece)) {
            outdated.push(span);
            continue;
        }
        for at in found {
            spoken_for[at] = true;
        }
        kept.extend(copper);
    }

    let mut traces = Vec::new();
    let mut vias = Vec::new();
    let mut written: Vec<&Stated> = Vec::new();
    for (piece, _) in board
        .iter()
        .zip(&spoken_for)
        .filter(|(_, spoken)| !**spoken)
    {
        if kept.contains(piece) || written.contains(&piece) {
            continue;
        }
        written.push(piece);
        let net = piece.net.as_deref().and_then(|name| world.get_net(name));
        if let Some((trace, neck, curve)) = &piece.trace {
            let mut trace = trace.clone();
            trace.net_id = net;
            traces.push((trace, *neck, *curve));
        }
        if let Some(mut via) = piece.via {
            via.net_id = net;
            vias.push(via);
        }
    }
    CopperBeside {
        written: copper_written(world, traces, &vias),
        outdated,
    }
}

/// Every trace and every via a person or the router placed, with the span of
/// the block it came from - `(0, 0)` for copper drawn since.
fn stated(world: &mut BoardWorld) -> Vec<(Stated, (usize, usize))> {
    use crate::components::trace::{Curve, TraceNeck};
    use crate::components::SourceSpan;

    let at = |span: Option<&SourceSpan>| span.map_or((0, 0), |s| (s.start_byte, s.end_byte));
    let ecs = world.ecs_mut();
    let traces: Vec<(WrittenTrace, (usize, usize))> = in_build_order::<(
        &Trace,
        Option<&TraceNeck>,
        Option<&Curve>,
        Option<&SourceSpan>,
    )>(ecs)
    .into_iter()
    .map(|(trace, neck, curve, span)| ((trace.clone(), neck.copied(), curve.copied()), at(span)))
    .collect();
    let vias: Vec<(Via, (usize, usize))> = in_build_order::<(
        &Via,
        Option<&SourceSpan>,
        bevy_ecs::query::Has<crate::components::Stitched>,
    )>(ecs)
    .into_iter()
    .filter(|(_, _, stitched)| !stitched)
    .map(|(via, span, _)| (*via, at(span)))
    .collect();

    let name =
        |net: Option<crate::NetId>| net.and_then(|net| world.net_name(net)).map(str::to_string);
    let traces = traces.into_iter().map(|((mut trace, neck, curve), span)| {
        let net = name(trace.net_id.take());
        let trace = Some((trace, neck, curve));
        (
            Stated {
                net,
                trace,
                via: None,
            },
            span,
        )
    });
    let vias = vias.into_iter().map(|(mut via, span)| {
        let net = name(via.net_id.take());
        (
            Stated {
                net,
                trace: None,
                via: Some(via),
            },
            span,
        )
    });
    traces.chain(vias).collect()
}

/// A trace as the blocks the language can write it in: one `width` each.
///
/// A net of a KiCad board runs at several widths on one layer, and a block
/// states one. Written as one block, every segment came back at the width of
/// the first. A declared neck is not a second width: the block states the neck
/// and the thin copper is drawn from that when the file is read.
fn one_per_width(trace: Trace, neck: Option<cypcb_core::Nm>) -> Vec<Trace> {
    let widths: Vec<cypcb_core::Nm> = trace.widths(neck).into_iter().map(|(w, _)| w).collect();
    // The neck goes with the copper it is a neck in: the trace's own width, or
    // the first there is when every segment states another.
    let Some(home) = widths
        .iter()
        .find(|width| **width == trace.width)
        .or(widths.first())
        .copied()
    else {
        return vec![trace];
    };
    if widths == [trace.width] {
        return vec![trace];
    }
    widths
        .into_iter()
        .map(|width| Trace {
            width,
            segments: trace
                .strokes()
                .filter(|(segment, of)| {
                    *of == width || (width == home && neck.is_some() && segment.width == neck)
                })
                .map(|(segment, _)| TraceSegment::new(segment.start, segment.end))
                .collect(),
            ..trace.clone()
        })
        .collect()
}

/// A trace with the two things that say how it was drawn.
type WrittenTrace = (
    Trace,
    Option<crate::components::trace::TraceNeck>,
    Option<crate::components::trace::Curve>,
);

fn traces_as_dsl_filtered(world: &mut BoardWorld, only_routed: bool) -> String {
    // The neck comes with the trace. It is a separate component, and reading
    // the two in separate passes would pair them by iteration order - which is
    // not an order this project relies on anywhere else and should not start
    // relying on here.
    // The curve comes with it too, for the same reason: a trace spawned from
    // an `arc` is a dozen chords in the world, and writing those back turns
    // one sentence into twelve - and flattens the flattening on the next save.
    let trace_data: Vec<WrittenTrace> = {
        let ecs = world.ecs_mut();
        in_build_order::<(
            &Trace,
            Option<&crate::components::trace::TraceNeck>,
            Option<&crate::components::trace::Curve>,
        )>(ecs)
        .into_iter()
        .filter(|(trace, _, _)| {
            !only_routed || trace.source == crate::components::trace::TraceSource::Autorouted
        })
        .map(|(trace, neck, curve)| (trace.clone(), neck.copied(), curve.copied()))
        .collect()
    };

    // Collect all vias grouped by net name, except the ones a stitched pour
    // produced: those are what its `stitch` line means, and writing them back
    // as copper would turn one rule into a hundred holes - and stitch the
    // stitching on the next trip through.
    let via_data: Vec<Via> = {
        let ecs = world.ecs_mut();
        // A via without the mark is one the source declared, locked or not,
        // and it is already in the copy of the source this run appends to.
        // This asked `!via.locked`, which held only while every clear deleted
        // unlocked vias; once the clears kept a declared via, `cypcb route`
        // on `blind-via` wrote its two vias a second time.
        in_build_order::<(
            &Via,
            Option<&crate::components::trace::RouterPlaced>,
            bevy_ecs::query::Has<crate::components::Stitched>,
        )>(ecs)
        .into_iter()
        .filter(|(_, _, stitched)| !stitched)
        .map(|(via, placed, _)| (via, placed))
        .filter(|(_, placed)| !only_routed || placed.is_some())
        .map(|(via, _)| *via)
        .collect()
    };

    copper_written(world, trace_data, &via_data)
}

/// `trace` blocks for this copper, net by net.
fn copper_written(world: &BoardWorld, trace_data: Vec<WrittenTrace>, via_data: &[Via]) -> String {
    let trace_data: Vec<WrittenTrace> = trace_data
        .into_iter()
        .flat_map(|(trace, neck, curve)| {
            let declared = neck
                .or_else(|| world.net_constraints(trace.net_id?)?.neck)
                .map(|neck| neck.width);
            one_per_width(trace, declared)
                .into_iter()
                .map(move |part| (part, neck, curve))
        })
        .collect();

    if trace_data.is_empty() && via_data.is_empty() {
        return String::new();
    }

    // Group traces by net name, using BTreeMap for deterministic ordering
    type NeckedTrace<'a> = (
        &'a Trace,
        Option<crate::components::trace::TraceNeck>,
        Option<crate::components::trace::Curve>,
    );
    let mut net_traces: BTreeMap<String, Vec<NeckedTrace<'_>>> = BTreeMap::new();
    let mut net_vias: BTreeMap<String, Vec<&Via>> = BTreeMap::new();

    for (trace, neck, curve) in &trace_data {
        let net_name = trace
            .net_id
            .and_then(|net| world.net_name(net))
            .unwrap_or("unknown")
            .to_string();
        net_traces
            .entry(net_name)
            .or_default()
            .push((trace, *neck, *curve));
    }

    // A net's traces are written in an order of their own rather than the
    // order the world hands them over. Bevy iterates archetypes, and a trace
    // carrying a curve sits in a different one from a plain trace - so a board
    // read from a saved file gave its blocks back in a different order and the
    // second save differed from the first. A file that changes when nothing
    // changed is a file nobody can keep in version control.
    for traces in net_traces.values_mut() {
        traces.sort_by_key(|(trace, _, _)| {
            let start = trace
                .segments
                .first()
                .map(|segment| (segment.start.x.0, segment.start.y.0))
                .unwrap_or((0, 0));
            (format!("{:?}", trace.layer), start.0, start.1)
        });
    }

    for via in via_data {
        let net_name = via
            .net_id
            .and_then(|net| world.net_name(net))
            .unwrap_or("unknown")
            .to_string();
        net_vias.entry(net_name).or_default().push(via);
    }

    // Collect all net names
    let mut all_nets: Vec<String> = net_traces.keys().cloned().collect();
    for net in net_vias.keys() {
        if !all_nets.contains(net) {
            all_nets.push(net.clone());
        }
    }
    all_nets.sort();

    // Every net is written. A name the identifier rule refuses is quoted
    // rather than dropped: the language grew `net_name` for exactly this, so
    // the copper on `VBUS+` no longer has to be left behind to keep the file
    // readable. This used to filter those nets out and print a comment naming
    // them, which was the honest answer while the grammar had no quoted form.

    let mut output = String::with_capacity(4096);

    for net_name in &all_nets {
        let traces = net_traces.get(net_name);
        let vias = net_vias.get(net_name);

        if traces.is_none() && vias.is_none() {
            continue;
        }

        // For each trace on this net, emit a separate trace block
        if let Some(traces) = traces {
            for (trace, neck, curve) in traces {
                let _ = writeln!(output, "trace {} {{", net_name_as_written(net_name));

                // Layer
                let layer_str = match trace.layer {
                    Layer::TopCopper => "Top",
                    Layer::BottomCopper => "Bottom",
                    // One-based in the language, zero-based in the model:
                    // `Layer::Inner(0)` is the first inner layer and the
                    // grammar calls it `Inner1`. Writing the raw number
                    // produced `layer Inner0`, which does not parse, so a
                    // routed four-layer board could not be read back at all.
                    Layer::Inner(n) => {
                        let _ = writeln!(output, "    layer Inner{}", n + 1);
                        ""
                    }
                    _ => "Top",
                };
                if !layer_str.is_empty() {
                    let _ = writeln!(output, "    layer {}", layer_str);
                }

                // Width
                let width_mm = trace.width.to_mm();
                let _ = writeln!(output, "    width {}mm", format_mm(width_mm));

                // Path - one polyline per contiguous run of segments.
                //
                // A `Trace` holds every segment a net has on a layer, and a net
                // with more than two pads branches: the segment list is a set
                // of chains, not one chain. Writing it as a single `path`
                // draws a straight line from the end of one branch to the
                // start of the next, which is copper that was never routed.
                // Measured on examples/blink.cypcb: 2 DRC violations in the
                // routed board, 13 in the file it was written to.
                // A curve is written as the curve it was. The chords are what
                // the checker reads; the sentence is what a person edits, and
                // a saved file has to hold both without one becoming the other.
                if let Some(curve) = curve {
                    let start = trace
                        .segments
                        .first()
                        .map(|segment| segment.start)
                        .unwrap_or(curve.centre);
                    let _ = write!(
                        output,
                        "    arc start {}mm,{}mm centre {}mm,{}mm sweep {}",
                        format_mm(start.x.to_mm()),
                        format_mm(start.y.to_mm()),
                        format_mm(curve.centre.x.to_mm()),
                        format_mm(curve.centre.y.to_mm()),
                        format_number(curve.sweep_millideg.abs() as f64 / 1000.0)
                    );
                    // Counter-clockwise is the direction with no word on it.
                    if curve.sweep_millideg < 0 {
                        let _ = write!(output, " clockwise");
                    }
                    let _ = writeln!(output);
                }

                // A curve was written above; the chords it became are not
                // written again. `continue` here would skip the rest of the
                // block - the neck, the `locked` line and the closing brace -
                // and the first version of this did exactly that: the saved
                // file ran two `trace` blocks together and would not parse.
                for run in contiguous_runs(&trace.segments)
                    .into_iter()
                    .filter(|_| curve.is_none())
                {
                    let _ = write!(output, "    path ");
                    let first = run[0];
                    let _ = write!(
                        output,
                        "{}mm,{}mm",
                        format_mm(first.start.x.to_mm()),
                        format_mm(first.start.y.to_mm())
                    );
                    for seg in run {
                        let _ = write!(
                            output,
                            " -> {}mm,{}mm",
                            format_mm(seg.end.x.to_mm()),
                            format_mm(seg.end.y.to_mm())
                        );
                    }
                    let _ = writeln!(output);
                }

                // The neck, so a board written down can be read back as the
                // board it was. Without this line a routed file lost the
                // declaration and, on reload, the geometry: `apply_neck` draws
                // the thin stretch from the declaration, and a file with the
                // path but not the `neck` reloads as uniform copper.
                if let Some(neck) = neck {
                    let _ = writeln!(
                        output,
                        "    neck {}mm for {}mm",
                        format_mm(neck.width.to_mm()),
                        format_mm(neck.length.to_mm())
                    );
                }

                // Locked
                if trace.locked {
                    let _ = writeln!(output, "    locked");
                }

                let _ = writeln!(output, "}}");
                let _ = writeln!(output);
            }
        }

        // Vias that are not associated with a trace (standalone vias)
        // These get their own trace block
        if let Some(vias) = vias {
            for via in vias {
                let _ = writeln!(output, "trace {} {{", net_name_as_written(net_name));
                let _ = writeln!(
                    output,
                    "    via {}mm,{}mm drill {}mm{}",
                    format_mm(via.position.x.to_mm()),
                    format_mm(via.position.y.to_mm()),
                    format_mm(via.drill.to_mm()),
                    via_span_suffix(via)
                );
                if via.locked {
                    let _ = writeln!(output, "    locked");
                }
                let _ = writeln!(output, "}}");
                let _ = writeln!(output);
            }
        }
    }

    // Trim trailing newline
    while output.ends_with('\n') {
        output.pop();
    }
    // Add exactly one trailing newline
    output.push('\n');

    output
}

/// ` layers Top to Inner1`, or nothing at all for a via that goes through.
///
/// Written only when it says something: a through via with the pair spelled
/// out is noise in every file, and its absence already means through.
fn via_span_suffix(via: &crate::components::trace::Via) -> String {
    use crate::components::Layer;

    if via.start_layer == Layer::TopCopper && via.end_layer == Layer::BottomCopper {
        return String::new();
    }
    format!(
        " layers {} to {}",
        layer_keyword(via.start_layer),
        layer_keyword(via.end_layer)
    )
}

/// A `zone` or `keepout` block, or a comment saying why there is neither.
///
/// Two things can stop a zone being written, and each says so in the file
/// rather than disappearing:
///
/// - a layer mask that is not exactly top, exactly bottom or every layer. The
///   language has three words for a zone's layer and a mask has thirty-two
///   bits, so an inner-layer pour - which `from-kicad` builds whenever a
///   four-layer board has one - cannot be spelled. Writing `all` instead would
///   move copper onto layers the design never put it on, and for a keepout it
///   would forbid copper where the design allowed it.
/// - a name the grammar's `identifier` refuses.
///
/// A pour whose net needs quoting used to be a third, and a pour *named* after
/// such a net was a fourth: the grammar took an identifier for a zone name, so
/// a `GND` pour came through and a `VBUS+` pour was described in a comment.
/// Both the net and the name take `net_name` now, which is the rule that knows
/// about quotes.
fn zone_as_dsl(
    zone: &crate::components::zone::Zone,
    stitch: Option<cypcb_core::Nm>,
    radius: Option<cypcb_core::Nm>,
    hatch: Option<crate::components::Hatch>,
    priority: Option<crate::components::PourPriority>,
    fill: Option<crate::components::PourStated>,
    net_names: &std::collections::HashMap<u32, String>,
) -> String {
    use crate::components::zone::ZoneKind;

    let mut out = String::new();
    let what = match zone.kind {
        ZoneKind::Keepout => "keepout",
        ZoneKind::CopperPour => "zone",
        ZoneKind::Flex => "flex",
        ZoneKind::Region => "region",
    };

    let layer = match zone.layer_mask {
        0b01 => "top",
        0b10 => "bottom",
        0xFFFF_FFFF => "all",
        mask => {
            let _ = writeln!(
                out,
                "// one {what} on layer mask {mask:#b} is not written: the language says \
                 top, bottom or all, and this is none of the three"
            );
            return out;
        }
    };

    let net = zone
        .net
        .and_then(|net_id| net_names.get(&net_id.0))
        .map(|name| net_name_as_written(name));

    match &zone.name {
        Some(name) => {
            let _ = writeln!(out, "{what} {} {{", net_name_as_written(name));
        }
        None => {
            let _ = writeln!(out, "{what} {{");
        }
    }
    let _ = writeln!(
        out,
        "    bounds {}mm, {}mm to {}mm, {}mm",
        format_mm(zone.bounds.min.x.to_mm()),
        format_mm(zone.bounds.min.y.to_mm()),
        format_mm(zone.bounds.max.x.to_mm()),
        format_mm(zone.bounds.max.y.to_mm())
    );
    let _ = writeln!(out, "    layer {layer}");
    if let Some(net) = net {
        let _ = writeln!(out, "    net {net}");
    }
    if let Some(priority) = priority {
        let _ = writeln!(out, "    priority {}", priority.0);
    }
    // The pitch, not the vias. A stitched pour states a rule and the vias are
    // what the rule produces; writing them out as copper would turn a request
    // into a hundred holes the next reader cannot tell from hand-placed ones.
    if let Some(pitch) = stitch {
        let _ = writeln!(out, "    stitch {}mm", format_mm(pitch.to_mm()));
    }
    // How tightly the board is folded here, when the design says. A save that
    // dropped it would hand back a file whose bend the checker can no longer
    // measure against the stack.
    if let Some(radius) = radius {
        let _ = writeln!(out, "    radius {}mm", format_mm(radius.to_mm()));
    }
    // The mesh, when the pour asked for one. Written as the two figures the
    // design gave rather than as the copper they produce: a hatch is a rule,
    // and the lines it makes are what the filler does with it.
    if let Some(hatch) = hatch {
        let _ = writeln!(
            out,
            "    hatch {}mm pitch {}mm",
            format_mm(hatch.width.to_mm()),
            format_mm(hatch.pitch.to_mm())
        );
    }
    // How it is filled, each figure the pour states and none it leaves to the
    // house: a pour read from KiCad states them all, and a save that dropped
    // them would fill it by other figures when it is read back.
    if let Some(fill) = fill {
        use crate::components::{Islands, PourJoins};
        if let Some(clearance) = fill.clearance {
            let _ = writeln!(out, "    clearance {}mm", format_mm(clearance.to_mm()));
        }
        if let Some(width) = fill.min_width {
            let _ = writeln!(out, "    min_width {}mm", format_mm(width.to_mm()));
        }
        if let Some((gap, spoke)) = fill.thermal {
            let _ = writeln!(
                out,
                "    thermal {}mm spoke {}mm",
                format_mm(gap.to_mm()),
                format_mm(spoke.to_mm())
            );
        }
        if let Some(joins) = fill.joins {
            let word = match joins {
                PourJoins::Spokes => "spokes",
                PourJoins::SpokesToDrilled => "spokes_on_drilled",
                PourJoins::Solid => "solid",
                PourJoins::Nothing => "none",
            };
            let _ = writeln!(out, "    pads {word}");
        }
        match fill.islands {
            Some(Islands::Kept) => {
                let _ = writeln!(out, "    islands kept");
            }
            Some(Islands::Removed) => {
                let _ = writeln!(out, "    islands removed");
            }
            Some(Islands::RemovedBelow(um2)) => {
                let _ = writeln!(out, "    islands below {}", format_number(um2 as f64 / 1e6));
            }
            None => {}
        }
    }
    let _ = writeln!(out, "}}");
    let _ = writeln!(out);
    out
}

/// The raw id of every net that has copper on it, trace or via, and whether
/// any copper is on no net at all.
///
/// The writer emits a `trace` block per net that carries copper, whether or
/// not any pin is on that net, so this is the set of names the file has to
/// declare on top of the ones the parts imply.
fn copper_nets(world: &mut BoardWorld) -> (Vec<u32>, bool) {
    let mut nets: Vec<Option<crate::components::NetId>> = in_build_order::<&Trace>(world.ecs_mut())
        .into_iter()
        .map(|trace| trace.net_id)
        .collect();
    nets.extend(
        in_build_order::<&Via>(world.ecs_mut())
            .into_iter()
            .map(|via| via.net_id),
    );
    let on_no_net = nets.iter().any(Option::is_none);
    let mut ids: Vec<u32> = nets.into_iter().flatten().map(|net| net.0).collect();
    ids.sort_unstable();
    ids.dedup();
    (ids, on_no_net)
}

/// A `stackup` block as a `board` block writes it, indented to sit inside one.
///
/// Pulled out of `board_as_dsl` so that a test needing this stack as *source
/// text* gets the same words the writer emits. `cypcb-fixtures` holds a stack
/// whose four copper layers all answer differently - the shape three shipped
/// index errors needed and did not have - and it held it only as a
/// `Stackup` value, which a test driving the command line cannot use. The
/// alternative was a second formatter in the fixture crate, and two
/// formatters for one block is how the spelling of a layer came to disagree
/// with itself.
/// A ratio as the language writes it: `0.5`, not `0.5000000`.
fn format_ratio(value: f64) -> String {
    let mut text = format!("{value:.4}");
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.push('0');
    }
    text
}

pub fn stackup_as_dsl(stackup: &crate::components::Stackup) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "    stackup {{");
    // What the fabricator does to the board, before what it presses: a reader
    // looking for the finish should not have to walk eleven layer lines first.
    if let Some(finish) = &stackup.finish {
        let _ = writeln!(out, "        finish {}", quoted(finish));
    }
    if stackup.edges_plated {
        let _ = writeln!(out, "        edges plated");
    }
    if stackup.castellated_pads {
        let _ = writeln!(out, "        pads castellated");
    }
    if let Some(connector) = stackup.edge_connector {
        let word = match connector {
            crate::components::EdgeConnector::Plain => "plain",
            crate::components::EdgeConnector::Bevelled => "bevelled",
        };
        let _ = writeln!(out, "        connector {word}");
    }
    if stackup.impedance_controlled {
        let _ = writeln!(out, "        impedance controlled");
    }
    for pair in &stackup.drill_pairs {
        let _ = writeln!(out, "        drill {} to {}", pair.start, pair.end);
    }
    for layer in &stackup.layers {
        // A layer that stated no thickness is written without one. The
        // alternative - filling in a plausible foil or prepreg - would
        // turn a gap in the design into a number the fab is quoted on.
        let mut line = format!("        {}", layer.kind.as_str());
        if let Some(name) = &layer.name {
            let _ = write!(line, " {}", quoted(name));
        }
        if let Some(thickness) = layer.thickness {
            // In the unit the design wrote, when it wrote one. A stackup that
            // says `copper 1oz` is quoting the fab table it was written
            // against, and answering `copper 0.034998mm` hands the fabricator
            // arithmetic instead of the order they asked for.
            match layer.written_as {
                Some(unit) if unit != cypcb_core::Unit::Mm => {
                    // Not `format_mm`: six decimals is 1nm resolution in
                    // millimetres and noise in any other unit - `1oz` would
                    // come back as `1.000000oz`. `f64`'s own Display prints
                    // the shortest text that reads back as the same number.
                    let _ = write!(line, " {}{}", unit.from_nm(thickness), unit);
                }
                _ => {
                    let _ = write!(line, " {}mm", format_mm(thickness.0 as f64 / 1e6));
                }
            }
        }
        if let Some(material) = &layer.material {
            let _ = write!(line, " material {}", quoted(material));
        }
        if let Some(color) = &layer.color {
            let _ = write!(line, " color {}", quoted(color));
        }
        // `f64`'s own Display prints the shortest text that reads back as
        // the same number, so 4500 thousandths comes out `4.5` and 8900
        // millionths comes out `0.0089` - and both round back to the
        // integer they left as.
        if let Some(dk) = layer.dk_x1000 {
            let _ = write!(line, " dk {}", f64::from(dk) / 1_000.0);
        }
        if let Some(df) = layer.df_x1000000 {
            let _ = write!(line, " df {}", f64::from(df) / 1_000_000.0);
        }
        // Where the layer stops, when it does not run the whole panel. Before
        // the sheets, the way the grammar reads it: a sheet belongs to the
        // slot and the coverage belongs to the layer.
        match &layer.coverage {
            Some(crate::components::LayerCoverage::Only(region)) => {
                let _ = write!(line, " covers {}", net_name_as_written(region));
            }
            Some(crate::components::LayerCoverage::Outside(region)) => {
                let _ = write!(line, " outside {}", net_name_as_written(region));
            }
            None => {}
        }
        // Every sheet after the first, on the same line: they are one slot,
        // and a fabricator reads them as one.
        for sheet in &layer.sheets {
            let _ = write!(line, " sheet");
            if let Some(thickness) = sheet.thickness {
                match sheet.written_as {
                    Some(unit) if unit != cypcb_core::Unit::Mm => {
                        let _ = write!(line, " {}{}", unit.from_nm(thickness), unit);
                    }
                    _ => {
                        let _ = write!(line, " {}mm", format_mm(thickness.0 as f64 / 1e6));
                    }
                }
            }
            if let Some(material) = &sheet.material {
                let _ = write!(line, " material {}", quoted(material));
            }
            if let Some(dk) = sheet.dk_x1000 {
                let _ = write!(line, " dk {}", f64::from(dk) / 1_000.0);
            }
            if let Some(df) = sheet.df_x1000000 {
                let _ = write!(line, " df {}", f64::from(df) / 1_000_000.0);
            }
        }
        let _ = writeln!(out, "{line}");
    }
    let _ = writeln!(out, "    }}");
    out
}

/// A layer as a `trace` block writes it.
///
/// One spelling, not two: this held its own copy of the copper names while
/// `Display` held another, and the two disagreed - this one wrote `Inner1`
/// for the first inner layer and `Display` wrote `Inner 0` for the same
/// layer. `Display` is the one spelling now, and it is this one.
fn layer_keyword(layer: crate::components::Layer) -> String {
    layer.to_string()
}

/// The kind word the language wants for a part, taken from its reference.
///
/// KiCad does not record what a part *is*. A board file has a reference
/// designator, a value and a footprint name, and nothing that says "resistor" -
/// so an import either states a kind or the file it writes will not parse.
///
/// The reference designator prefix is where that lives, and it is a convention
/// rather than a guess: `R` for resistors, `C` for capacitors, `U` for
/// integrated circuits, and so on, the same letters every schematic has used
/// for decades. Where the prefix is not one of them the answer is `generic`,
/// which the language has for exactly this - a part whose kind nobody stated.
/// Inventing one from the footprint name would be inventing a fact about the
/// board.
pub fn kind_from_refdes(refdes: &str) -> &'static str {
    let letters: String = refdes
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .flat_map(char::to_uppercase)
        .collect();
    match letters.as_str() {
        "R" | "RN" | "RV" | "VR" => "resistor",
        "C" | "CP" => "capacitor",
        "L" | "FB" => "inductor",
        "U" | "IC" => "ic",
        "LED" | "DS" => "led",
        "D" | "CR" => "diode",
        "Q" | "T" => "transistor",
        "J" | "P" | "CN" | "CON" => "connector",
        "Y" | "X" | "XTAL" => "crystal",
        _ => "generic",
    }
}

/// Whether the language spells this as a word: a letter or underscore, then
/// letters, digits and underscores.
fn is_word(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The reference each part is written under, one for each of `references` and
/// in the same order.
///
/// The language names a component with a word, and a board does not have to.
/// KiCad keeps whatever was typed, so a board arrives with `REF**` on a logo,
/// `??` on a part nobody annotated, `kibuzzard-675DA838` from a plug-in and the
/// same `J1` twice. A reference that is a word, and the first of its name, is
/// written as it is. Any other has each character outside a word turned into an
/// underscore, an underscore put before a first character that is not a letter,
/// and a number after it when the name is taken. A name that was never in the
/// board's list of words is never taken from the word that is in it, in either
/// order.
///
/// The kind a part is written with comes from the letters its reference starts
/// with, and none of this changes them: only characters that are not letters
/// are replaced, and the underscore put in front is not a letter.
pub fn written_references(references: &[&str]) -> Vec<String> {
    let mut taken: std::collections::HashSet<String> = references
        .iter()
        .filter(|reference| is_word(reference))
        .map(|reference| reference.to_string())
        .collect();
    let mut placed: std::collections::HashSet<&str> = std::collections::HashSet::new();
    references
        .iter()
        .map(|reference| {
            if is_word(reference) && placed.insert(reference) {
                return reference.to_string();
            }
            let mut base: String = reference
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            if !base.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
                base.insert(0, '_');
            }
            let mut name = base.clone();
            let mut number = 1;
            while taken.contains(&name) {
                number += 1;
                name = format!("{base}_{number}");
            }
            taken.insert(name.clone());
            name
        })
        .collect()
}

/// A board's reference as the text of a comment: quoted, on one line.
fn comment_text(reference: &str) -> String {
    quoted(&reference.replace(['\n', '\r'], " "))
}

/// Quote a string the way the language reads one back.
/// A component's value as the language would read it back.
///
/// `value 10kohm` is a physical value the checker can compare - `assert
/// R1.value >= 10kohm` is what `examples/v2-constraints.cypcb` demonstrates -
/// and the writer quoted every value it wrote. A quoted value is a string, a
/// string is not a resistance, and the comparison that passed before a save
/// failed after it: measured on that example, the saved board reported an
/// `assertion` violation the original did not have.
///
/// Written bare only when the whole value is a number and a unit this
/// language knows. `"LDO-3V3"` and `"10k"` are strings and stay quoted, and so
/// does anything carrying a tolerance, which has a form here that this writer
/// does not produce.
fn value_as_written(value: &str) -> String {
    let split = value
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+'))
        .unwrap_or(value.len());
    let (number, unit) = value.split_at(split);
    let reads_back = !number.is_empty()
        && !unit.is_empty()
        && number.parse::<f64>().is_ok()
        && unit.parse::<cypcb_core::PhysicalUnit>().is_ok();
    if reads_back {
        value.to_string()
    } else {
        quoted(value)
    }
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Render a whole board as `.cypcb` source.
///
/// The counterpart to `cypcb to-kicad`, and the half that makes a KiCad board
/// something you can edit rather than only something the tools will accept: a
/// `BoardWorld` - whatever it was read from - becomes the text a person keeps
/// under version control.
///
/// # What this writes, and what it cannot
///
/// Written: the board and its layer count, a declared outline when the board is
/// not the rectangle its size describes, a `footprint` definition for every
/// footprint the design uses that is not built in, one `component` per part
/// with its value, placement, rotation and side, a `net` block per net listing
/// the pins on it, and the routed copper through [`traces_as_dsl`].
///
/// Pours, keepouts, flex and named regions are written too, and so are the
/// board's words, measurements, assertions and differential pairs.
///
/// What the language cannot say is not dropped in silence: see
/// [`board_as_dsl_reporting`], which names it.
pub fn board_as_dsl(world: &mut BoardWorld) -> String {
    board_as_dsl_reporting(world).source
}

/// A board written as `.cypcb`, with what the writing could not carry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WrittenBoard {
    /// The design, as text.
    pub source: String,
    /// One line per kind of thing the file does not hold, with how many:
    /// `2 zones not written: ...`. Empty when the file is the whole board.
    ///
    /// A person saving a KiCad board as a design believes they have their
    /// board. Whatever the file leaves out has to reach them, not a comment
    /// inside a file they are not reading.
    pub not_written: Vec<String>,
    /// The components written under another reference than the board gave
    /// them, as (the board's, the file's), in the order they were written.
    ///
    /// The language spells a reference as a word, and a KiCad board holds
    /// `REF**`, `??`, `TA-101` and the same `J1` twice. The file names such a
    /// part with a word of its own, and the board's reference stands in a
    /// comment above it.
    pub renamed: Vec<(String, String)>,
}

/// [`board_as_dsl`], and the list of what it could not write.
pub fn board_as_dsl_reporting(world: &mut BoardWorld) -> WrittenBoard {
    let mut not_written: Vec<String> = Vec::new();
    use crate::components::{
        FootprintRef, NetConnections, Position, RefDes, Rotation, Side, Value,
    };

    let (size, stack) = world
        .board_info()
        .unwrap_or((crate::BoardSize::default(), Default::default()));

    // The parts, read out before anything borrows the world again.
    struct Part {
        refdes: String,
        footprint: String,
        value: String,
        position: cypcb_core::Point,
        rotation: i32,
        on_bottom: bool,
        connections: Option<NetConnections>,
        /// The catalogue part to buy, when the design named one.
        lcsc: Option<String>,
        /// What the datasheet says about the part, when the design said it.
        spec: Option<crate::components::PartSpec>,
    }
    let mut parts: Vec<Part> = {
        let ecs = world.ecs_mut();
        in_build_order::<(
            &RefDes,
            &Position,
            &Rotation,
            &FootprintRef,
            Option<&Value>,
            Option<&NetConnections>,
            Option<&Side>,
            Option<&crate::components::LcscPart>,
            Option<&crate::components::PartSpec>,
        )>(ecs)
        .into_iter()
        .map(
            |(refdes, position, rotation, footprint, value, connections, side, lcsc, spec)| Part {
                refdes: refdes.0.clone(),
                footprint: footprint.0.clone(),
                value: value.map(|v| v.0.clone()).unwrap_or_default(),
                position: position.0,
                rotation: rotation.0,
                on_bottom: matches!(side, Some(Side::Bottom)),
                connections: connections.cloned(),
                lcsc: lcsc.map(|part| part.0.clone()),
                spec: spec.cloned(),
            },
        )
        .collect()
    };
    // Written in the order a person reads them, not in whatever order the ECS
    // happens to hold: a diff between two imports of the same board should be
    // empty, and entity order is not a promise the ECS makes.
    parts.sort_by(|a, b| a.refdes.cmp(&b.refdes));
    // The reference each part is written under, in the same order.
    let written_as =
        written_references(&parts.iter().map(|p| p.refdes.as_str()).collect::<Vec<_>>());
    let renamed: Vec<(String, String)> = parts
        .iter()
        .zip(&written_as)
        .filter(|(part, name)| part.refdes != **name)
        .map(|(part, name)| (part.refdes.clone(), name.clone()))
        .collect();

    // With the pitch beside each one: a stitched pour keeps its rule through a
    // round trip, and the vias it produced are not written as copper.
    type WrittenZone = (
        crate::components::zone::Zone,
        Option<cypcb_core::Nm>,
        Option<cypcb_core::Nm>,
        Option<crate::components::Hatch>,
        Option<crate::components::PourPriority>,
        Option<crate::components::PourStated>,
    );
    // A zone that is a ring of corners is not here: the language has a
    // rectangle for a zone and no word for a polygon yet, and written as its
    // bounding box a pour would be copper where the shape was drawn to avoid
    // it. It is counted and named in `not_written`.
    let mut outlined_zones = 0usize;
    let mut partial_keepouts = 0usize;
    let zones: Vec<WrittenZone> = {
        let ecs = world.ecs_mut();
        in_build_order::<(
            &crate::components::zone::Zone,
            Option<&crate::components::StitchPitch>,
            Option<&crate::components::BendRadius>,
            Option<&crate::components::Hatch>,
            Option<&crate::components::PourPriority>,
            Option<&crate::components::KeepoutKinds>,
            Option<&crate::components::ZoneOutline>,
            Option<&crate::components::PourFill>,
            Option<&crate::components::PourStated>,
        )>(ecs)
        .into_iter()
        .filter(|(zone, _, _, _, _, kinds, outline, _, _)| {
            outlined_zones += usize::from(outline.is_some());
            if outline.is_none() && zone.is_keepout() {
                partial_keepouts +=
                    usize::from(!crate::components::KeepoutKinds::of(*kinds).is_all());
            }
            outline.is_none()
        })
        .map(
            |(zone, pitch, radius, hatch, priority, _, _, fill, stated)| {
                (
                    zone.clone(),
                    pitch.map(|p| p.0),
                    radius.map(|r| r.0),
                    hatch.copied(),
                    priority.copied(),
                    fill.map(|fill| crate::components::PourStated::all_of(*fill))
                        .or(stated.copied()),
                )
            },
        )
        .collect()
    };

    let outline: Option<Vec<cypcb_core::Point>> = world
        .board_entity()
        .and_then(|entity| world.ecs().get::<crate::components::BoardOutline>(entity))
        .map(|outline| outline.points.clone());

    let cutouts = world
        .board_entity()
        .and_then(|entity| world.ecs().get::<crate::components::BoardCutouts>(entity))
        .map_or(0, |cutouts| cutouts.rings.len());

    // The fabricator the design named, carried straight back out. A board that
    // named none writes none: this writer's job is to return what it was given,
    // and inventing a fab here would make every round trip claim a choice the
    // source never made.
    let fab: Option<String> = world.fab().map(|fab| fab.to_string());

    // What the board asked for where its tracks meet its pads.
    let teardrops: Option<crate::components::Teardrops> = world.teardrops();
    let mask_margin = world.mask_margin();
    let paste = world.paste_margin();

    // The layers a fabricator is expected to press together, likewise carried
    // straight back out. This block was read, checked against the layer count
    // and then dropped on the way out, so a design that said how it wanted to
    // be built lost that on its first save through the editor - and the number
    // it feeds, `Stackup::total_thickness`, is the depth every plated hole is
    // drilled through and the figure a fab quotes against.
    let stackup: Option<crate::components::Stackup> = world.stackup().cloned();

    let name = world.board_name().unwrap_or("board").to_string();
    let safe_name: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();

    let mut out = String::new();
    let _ = writeln!(out, "version 1");
    let _ = writeln!(out);
    let _ = writeln!(out, "board {safe_name} {{");
    let _ = writeln!(
        out,
        "    size {}mm x {}mm",
        format_mm(size.width.0 as f64 / 1e6),
        format_mm(size.height.0 as f64 / 1e6)
    );
    let _ = writeln!(out, "    layers {}", stack.count.max(2));
    if let Some(stackup) = &stackup {
        let _ = write!(out, "{}", stackup_as_dsl(stackup));
    }
    if let Some(fab) = fab {
        let _ = writeln!(out, "    fab {fab}");
    }
    // The fillets, written back as the board asked for them. A board that asked
    // with the ordinary ratios gets the bare word: writing the numbers out
    // would turn a request into a specification the source never made, and the
    // next reader would have no way to tell which of the two it was looking at.
    if let Some(teardrops) = teardrops {
        let default = crate::components::Teardrops::default();
        if teardrops == default {
            let _ = writeln!(out, "    teardrops");
        } else {
            let _ = writeln!(out, "    teardrops {{");
            let _ = writeln!(out, "        length {}", format_ratio(teardrops.length));
            let _ = writeln!(out, "        width {}", format_ratio(teardrops.width));
            let _ = writeln!(out, "    }}");
        }
    }
    if let Some(margin) = mask_margin {
        let _ = writeln!(out, "    mask {}mm", format_mm(margin.to_mm()));
    }
    if paste.is_stated() {
        let _ = writeln!(out, "    paste{}", paste_words(paste));
    }
    let _ = writeln!(out, "}}");

    // An outline is only worth stating when the board is not the rectangle its
    // size already describes.
    if let Some(points) = outline {
        let corners = [
            cypcb_core::Point::new(cypcb_core::Nm(0), cypcb_core::Nm(0)),
            cypcb_core::Point::new(size.width, cypcb_core::Nm(0)),
            cypcb_core::Point::new(size.width, size.height),
            cypcb_core::Point::new(cypcb_core::Nm(0), size.height),
        ];
        let is_plain_rectangle = points.len() == 4 && points.iter().all(|p| corners.contains(p));
        if !is_plain_rectangle && points.len() >= 3 {
            let _ = writeln!(out);
            let _ = writeln!(out, "outline {{");
            for point in &points {
                let _ = writeln!(
                    out,
                    "    point {}mm, {}mm",
                    format_mm(point.x.0 as f64 / 1e6),
                    format_mm(point.y.0 as f64 / 1e6)
                );
            }
            let _ = writeln!(out, "}}");
        }
    }

    // Footprint definitions, for every footprint the board uses that a fresh
    // library does not already have. A KiCad board names parts things like
    // `Package_QFP:LQFP-48_7x7mm_P0.5mm`, which no built-in library has, so
    // without this the file names pads nobody can resolve.
    // A footprint definition takes the same kind of name a net does - bare
    // where it can be, quoted where it cannot - so `0805` stays `0805` and
    // `Package_QFP:LQFP-48_7x7mm_P0.5mm` stays itself. It used to be rewritten
    // into an identifier, which meant a part imported from KiCad as `0805`
    // went back out as `_0805` and a round trip renamed every footprint on the
    // board. Names that still collide are given a number rather than silently
    // merged, because two footprints wearing one name is two parts with the
    // wrong pads.

    let builtin = crate::footprint::FootprintLibrary::new();
    let mut library = world.footprints().clone();
    // A part read from KiCad on the bottom stands against its footprint as
    // the file holds it, already turned over - KiCad stores a bottom part's
    // pads where they land, and the reader places them as they are. Written
    // beside `side bottom` that copy was turned over a second time on reload:
    // measured 2026-12-23, 846 parts on 38 of KiCad's test boards came back
    // mirrored. Such a part is written against its footprint set upright,
    // under a name of its own when a part on the top wears the stored one.
    for part in &mut parts {
        if !part.on_bottom || crate::footprint::base_name(&part.footprint) != part.footprint {
            continue;
        }
        let Some(stored) = library.get(&part.footprint) else {
            continue;
        };
        let key = format!("{}{AS_PLACED}", part.footprint);
        if library.get(&key).is_none() {
            let mut upright = crate::footprint::mirrored_to_bottom(stored);
            upright.name = key.clone();
            upright.description = stored.description.clone();
            library.register_design(upright);
        }
        part.footprint = key;
    }
    // A part on the bottom is placed against a mirrored copy of its footprint,
    // filed under a derived name - `CAP_POLARISED@bottom` - which is this
    // project's own arrangement rather than anything a design says. Written as
    // it stands, that copy came back **beside** the `side bottom` line that
    // caused it, so a reload mirrored the pads a second time: measured on
    // `examples/two-sided-power.cypcb`, a board that reported two unconnected
    // pins came back reporting a clearance fault and an unrouted pin as well.
    //
    // So the definitions are written under the names the design asked for, and
    // `side bottom` says the rest.
    let mut used: Vec<String> = parts
        .iter()
        .map(|p| crate::footprint::base_name(&p.footprint).to_string())
        .collect();
    used.sort();
    used.dedup();
    // What each footprint is called in the written file, so the components
    // below name exactly what the definitions above declare.
    let mut written_name: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    let mut taken: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut offset_holes = 0usize;
    let mut layers_not_said = 0usize;
    let mut placed_by_field = 0usize;
    for name in &used {
        if builtin.contains(name) {
            written_name.insert(name.clone(), name.clone());
            continue;
        }
        let Some(footprint) = library.get(name) else {
            written_name.insert(name.clone(), name.clone());
            continue;
        };
        // The library prefix goes: `cypcb:0402` and
        // `Package_QFP:LQFP-48_7x7mm_P0.5mm` are KiCad's way of saying which
        // library a part came from, and this language's own library is keyed
        // by the bare name - so a `0402` that went out to KiCad has to come
        // home as `0402` rather than as `cypcb:0402`.
        let bare = name.strip_suffix(AS_PLACED).unwrap_or(name.as_str());
        let mut identifier = bare.rsplit(':').next().unwrap_or(bare).to_string();
        if !taken.insert(identifier.clone()) {
            let mut n = 2;
            while !taken.insert(format!("{identifier}_{n}")) {
                n += 1;
            }
            identifier = format!("{identifier}_{n}");
        }
        written_name.insert(name.clone(), identifier.clone());
        let _ = writeln!(out);
        if footprint.placement_origin.is_some() {
            placed_by_field += 1;
        }
        let _ = writeln!(out, "footprint {} {{", net_name_as_written(&identifier));
        let (cw, ch) = (footprint.courtyard.width(), footprint.courtyard.height());
        let _ = write!(
            out,
            "    courtyard {}mm x {}mm",
            format_mm(cw.0 as f64 / 1e6),
            format_mm(ch.0 as f64 / 1e6)
        );
        // Where it stands, when that is not the origin. A KiCad footprint's
        // origin is often pin 1, and the size alone read back centred there:
        // all six KiCad boards in the benchmark moved a courtyard on save.
        let centre = footprint.courtyard.center();
        if centre != cypcb_core::Point::ORIGIN {
            let _ = write!(
                out,
                " at {}mm, {}mm",
                format_mm(centre.x.0 as f64 / 1e6),
                format_mm(centre.y.0 as f64 / 1e6)
            );
        }
        let _ = writeln!(out);
        for pad in &footprint.pads {
            if pad.hole_offset.is_some() {
                offset_holes += 1;
            }
            let shape = match pad.shape {
                crate::components::PadShape::Circle => "circle",
                crate::components::PadShape::Rect => "rect",
                crate::components::PadShape::RoundRect { .. } => "roundrect",
                crate::components::PadShape::Oblong => "oblong",
            };
            let _ = write!(
                out,
                "    pad {} {shape} at {}mm, {}mm",
                pad_name_as_written(&pad.number),
                format_mm(pad.position.x.0 as f64 / 1e6),
                format_mm(pad.position.y.0 as f64 / 1e6)
            );
            // The pad's turn inside its footprint. Written only when it has
            // one, so a design whose pads stand square reads as it always has.
            if pad.rotation != Rotation::ZERO {
                let _ = write!(out, " rotate {}", pad.rotation.0 as f64 / 1000.0);
            }
            let _ = write!(
                out,
                " size {}mm x {}mm",
                format_mm(pad.size.0 .0 as f64 / 1e6),
                format_mm(pad.size.1 .0 as f64 / 1e6)
            );
            if let Some(drill) = pad.drill {
                match pad.slot {
                    Some((w, h)) if w != h => {
                        let _ = write!(
                            out,
                            " drill {}mm x {}mm",
                            format_mm(w.0 as f64 / 1e6),
                            format_mm(h.0 as f64 / 1e6)
                        );
                    }
                    _ => {
                        let _ = write!(out, " drill {}mm", format_mm(drill.0 as f64 / 1e6));
                    }
                }
            }
            // How round the corners are, which the word `roundrect` does not
            // say. A board imported from KiCad states this per pad, and a
            // design saved without it read back as 25% whatever it had been.
            if let crate::components::PadShape::RoundRect { corner_ratio } = pad.shape {
                let _ = write!(out, " corner {corner_ratio}%");
            }
            // The opening this pad asks for. Written only when the pad asks
            // for one: a design that says nothing takes the fabricator's
            // figure, and writing a zero here would order a mask cut back to
            // the copper's edge on every pad that never asked.
            if let Some(margin) = pad.mask_margin {
                let _ = write!(out, " mask {}mm", format_mm(margin.0 as f64 / 1e6));
            }
            // What other copper keeps from this pad, when it asks for its own
            // figure: dropped here, a board imported from KiCad and saved was
            // checked against its nets instead.
            if let Some(clearance) = pad.clearance {
                let _ = write!(out, " clearance {}mm", format_mm(clearance.0 as f64 / 1e6));
            }
            // The paste the pad asks for, its part's included.
            if pad.paste.is_stated() {
                let _ = write!(out, " paste{}", paste_words(pad.paste));
            }
            // What the pad is on, when it is not what its kind is on. Dropped
            // here, a KiCad test point came back pasted, a stencil window came
            // back as copper and an unplated hole came back plated.
            let (on, said_whole) = pad_layers_as_written(pad);
            if !said_whole {
                layers_not_said += 1;
            }
            if let Some(on) = on {
                let _ = write!(out, " on {on}");
            }
            // The copper drawn on the pad beside its shape: KiCad's custom
            // pad. Dropped here, a solder jumper's bar was gone from a board
            // read from KiCad and saved, without a word.
            if !pad.drawn.is_empty() {
                let _ = writeln!(out, " {{");
                for piece in &pad.drawn {
                    let _ = writeln!(out, "        {}", drawn_as_written(piece));
                }
                let _ = write!(out, "    }}");
            }
            let _ = writeln!(out);
        }

        // The legend the fabricator prints.
        //
        // `SilkClearanceRule` measures printed designators rather than a
        // footprint's own artwork, so dropping these changed nothing the
        // checker says - it changed the board. The silkscreen gerber is drawn
        // from these shapes, so a design saved through here exported a
        // different board than the one it came from, silently.
        for shape in &footprint.silk {
            match shape {
                crate::footprint::SilkShape::Segment { start, end, width } => {
                    let _ = writeln!(
                        out,
                        "    silk line {}mm, {}mm to {}mm, {}mm width {}mm",
                        format_mm(start.x.0 as f64 / 1e6),
                        format_mm(start.y.0 as f64 / 1e6),
                        format_mm(end.x.0 as f64 / 1e6),
                        format_mm(end.y.0 as f64 / 1e6),
                        format_mm(width.0 as f64 / 1e6)
                    );
                }
                crate::footprint::SilkShape::Circle {
                    centre,
                    radius,
                    width,
                } => {
                    let _ = writeln!(
                        out,
                        "    silk circle {}mm, {}mm radius {}mm width {}mm",
                        format_mm(centre.x.0 as f64 / 1e6),
                        format_mm(centre.y.0 as f64 / 1e6),
                        format_mm(radius.0 as f64 / 1e6),
                        format_mm(width.0 as f64 / 1e6)
                    );
                }
            }
        }
        let _ = writeln!(out, "}}");
    }

    for (part, name) in parts.iter().zip(&written_as) {
        let _ = writeln!(out);
        if *name != part.refdes {
            let _ = writeln!(out, "// was {}", comment_text(&part.refdes));
        }
        let _ = writeln!(
            out,
            "component {} {} {} {{",
            name,
            kind_from_refdes(&part.refdes),
            quoted({
                let base = crate::footprint::base_name(&part.footprint);
                written_name.get(base).map(String::as_str).unwrap_or(base)
            })
        );
        if !part.value.is_empty() {
            let _ = writeln!(out, "    value {}", value_as_written(&part.value));
        }
        let _ = writeln!(
            out,
            "    at {}mm, {}mm",
            format_mm(part.position.x.0 as f64 / 1e6),
            format_mm(part.position.y.0 as f64 / 1e6)
        );
        if part.rotation != 0 {
            let _ = writeln!(out, "    rotate {}", part.rotation as f64 / 1000.0);
        }
        if part.on_bottom {
            let _ = writeln!(out, "    side bottom");
        }
        // The part to buy. A footprint says what the pads look like and a
        // value says what is printed on it; neither says which part an
        // assembly house orders, and the writer dropped the one line that
        // does - so a design saved through here came back with a bill of
        // materials whose `LCSC Part #` column is empty.
        if let Some(part_number) = &part.lcsc {
            let _ = writeln!(out, "    lcsc {}", quoted(part_number));
        }
        // What the datasheet says, which an assertion reads: `assert
        // U1.output within 3.3V +/- 0.1V` has nothing to measure once the
        // `spec` block is gone, and the writer used to drop it.
        if let Some(spec) = part.spec.as_ref().filter(|spec| !spec.entries.is_empty()) {
            let _ = writeln!(out, "    spec {{");
            for (name, typed) in &spec.entries {
                let _ = writeln!(
                    out,
                    "        {name} {}{}",
                    format_number(typed.value),
                    typed.unit
                );
            }
            let _ = writeln!(out, "    }}");
        }
        let _ = writeln!(out, "}}");
    }

    // Nets, each listing the pins on it. Read off the parts rather than out of
    // the net table, because a net nothing connects to is a name with no
    // meaning in this language and would write an empty block.
    // Keyed by the raw id: `NetId` is not `Ord`, and the map is only ever a
    // lookup here so the ordering it would give is not wanted either.
    let net_names: std::collections::HashMap<u32, String> = world
        .nets()
        .map(|(id, name)| (id.0, name.to_string()))
        .collect();
    let mut pins_by_net: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (part, written) in parts.iter().zip(&written_as) {
        let Some(connections) = &part.connections else {
            continue;
        };
        for connection in connections.iter() {
            let Some(name) = net_names.get(&connection.net.0) else {
                continue;
            };
            pins_by_net
                .entry(name.clone())
                .or_default()
                .push(format!("{}.{}", written, connection.pin));
        }
    }
    // A net that carries copper and connects to no pin is declared too, with
    // an empty block. The comment above said such a net "is a name with no
    // meaning in this language" - which is true of a net that carries nothing,
    // and false the moment a trace names it: the trace writer emits
    // `trace GND { ... }` from the copper alone, so leaving the declaration
    // out wrote a file that parses and then fails to sync with `MissingNet`.
    // The same shape as the quoting fault below, from the other direction.
    //
    // `net GND { }` is legal: `net_definition` takes an optional pin list.
    //
    // Copper on no net - KiCad's net 0, which a board holds for a track nobody
    // connected - is written on a net called `unknown`, here and in the trace
    // writer. Declared too: the trace named a net the file never had.
    let (copper_net_ids, mut on_no_net) = copper_nets(world);
    for net_id in copper_net_ids {
        match net_names.get(&net_id) {
            Some(name) => {
                pins_by_net.entry(name.clone()).or_default();
            }
            None => on_no_net = true,
        }
    }
    if on_no_net {
        pins_by_net.entry("unknown".to_string()).or_default();
        not_written.push(
            "copper on no net is written on a net called unknown: the language has no copper \
             without one"
                .to_string(),
        );
    }

    // The second of the two places that used to drop a net for want of a
    // spelling. The trace writer was the other, and a fix to one alone left
    // the file with `trace "VBUS+"` and no `net "VBUS+"` above it - which
    // parses and then fails to sync with `MissingNet`, a worse outcome than
    // either whole answer.
    // What a net asks for, beside its name.
    //
    // `net SIG [width 0.5mm clearance 0.3mm current 500mA]` is four figures
    // three rules read - `MinTraceWidthRule`, `TraceCurrentRule` and
    // `ImpedanceRule` - and the writer used to drop every one of them. A board
    // written out and read back came home with its nets unconstrained and
    // those three quietly checking nothing, which is the same shape of silent
    // loss as the pours and the named pads before it.
    let ids_by_name: std::collections::HashMap<&String, u32> =
        net_names.iter().map(|(id, name)| (name, *id)).collect();

    for (net, mut pins) in pins_by_net {
        pins.sort();
        pins.dedup();
        let asks = ids_by_name
            .get(&net)
            .and_then(|id| world.net_constraints(crate::NetId::new(*id)))
            .map(|asks| net_constraints_as_written(&asks))
            .unwrap_or_default();
        let _ = writeln!(out);
        let _ = writeln!(out, "net {}{} {{", net_name_as_written(&net), asks);
        for pin in pins {
            let _ = writeln!(out, "    {pin}");
        }
        let _ = writeln!(out, "}}");
    }

    // What the design asserts about itself, after the parts the assertions are
    // about.
    //
    // `assert R1.value >= 10kohm` is a rule the checker reports as an
    // `assertion` violation, and the writer dropped it: a board saved through
    // here came back with the parts and none of the claims made about them,
    // which is the same shape of loss as the differential pair - a rule rather
    // than a sentence's brevity.
    //
    // An assertion this writer cannot spell exactly is left out rather than
    // approximated: a tolerance on an operand has no written form here, and a
    // claim written down wrong is worse than one written down not at all.
    let claims: Vec<String> = world
        .assertions()
        .iter()
        .filter_map(|assertion| assert_as_written(&assertion.expression))
        .collect();
    for claim in claims {
        let _ = writeln!(out, "\n{claim}");
    }

    // The findings the designer has looked at and will build. Dropped here,
    // every one of them would come back as news on the next check.
    for accept in world.accepted() {
        let _ = writeln!(out, "\n{}", accept_as_written(accept));
    }

    // The pairs that carry one signal between them, after the nets they name.
    //
    // `diffpair USB { USB_DP USB_DM }` is what `DiffPairSkewRule` measures,
    // and unlike a `netclass` it is flattened onto nothing: the world keeps
    // the pair as its own statement. The writer dropped it, so a board written
    // out came back with two ordinary nets and a rule with nothing to check -
    // a rule lost rather than a sentence's brevity, which is what a class
    // costs.
    //
    // A pair whose halves cannot be spelled bare is left out with the rest of
    // what this writer cannot say: `diffpair` takes identifiers, and a net
    // called `D+` has no written form here.
    let unspellable_pairs = world
        .diff_pairs()
        .iter()
        .filter(|pair| {
            !(is_writable_identifier(&pair.positive.value)
                && is_writable_identifier(&pair.negative.value))
        })
        .count();
    if unspellable_pairs > 0 {
        not_written.push(format!(
            "{unspellable_pairs} diff pair(s) not written: a net name that needs quotes, which diffpair does not take"
        ));
    }
    let pairs: Vec<String> = world
        .diff_pairs()
        .iter()
        .filter(|pair| {
            is_writable_identifier(&pair.positive.value)
                && is_writable_identifier(&pair.negative.value)
        })
        .map(|pair| {
            format!(
                "\ndiffpair {} {{\n    {}\n    {}\n}}\n",
                pair.name.value, pair.positive.value, pair.negative.value
            )
        })
        .collect();
    for pair in pairs {
        out.push_str(&pair);
    }

    // Keepouts and copper pours, after the nets a pour is poured to and before
    // the copper. This block used to write a comment saying "the language has
    // no syntax for one yet", which had stopped being true: `zone_definition`
    // takes bounds, a layer and a net, and `sync_zone` reads all three. A board
    // imported from KiCad with a ground plane lost that plane on its first save
    // through the editor, under a note claiming the loss was unavoidable.
    for (zone, stitch, radius, hatch, priority, fill) in &zones {
        out.push_str(&zone_as_dsl(
            zone, *stitch, *radius, *hatch, *priority, *fill, &net_names,
        ));
    }
    let unnamed_layers = zones
        .iter()
        .filter(|(zone, ..)| !matches!(zone.layer_mask, 0b01 | 0b10 | 0xFFFF_FFFF))
        .count();
    if unnamed_layers > 0 {
        not_written.push(format!(
            "{unnamed_layers} zone(s) not written: on a set of layers other than top, bottom or all"
        ));
    }

    // The measurements, before the words: a reader meets the board's size
    // before its labels. Documentation either way - neither reaches copper.
    let dimensions: Vec<crate::components::BoardDimension> = {
        let ecs = world.ecs_mut();
        in_build_order::<&crate::components::BoardDimension>(ecs)
            .into_iter()
            .copied()
            .collect()
    };
    for dimension in &dimensions {
        let _ = writeln!(out, "dimension {{");
        let _ = writeln!(
            out,
            "    from {}mm, {}mm",
            format_mm(dimension.from.x.to_mm()),
            format_mm(dimension.from.y.to_mm())
        );
        let _ = writeln!(
            out,
            "    to {}mm, {}mm",
            format_mm(dimension.to.x.to_mm()),
            format_mm(dimension.to.y.to_mm())
        );
        let _ = writeln!(out, "    offset {}mm", format_mm(dimension.offset.to_mm()));
        let _ = writeln!(out, "}}");
        let _ = writeln!(out);
    }

    // The design's own words. Written after the zones for the same reason the
    // zones come after the parts: a reader meets the board, then what is on it,
    // then what is written on top.
    let texts: Vec<crate::components::BoardText> = {
        let ecs = world.ecs_mut();
        in_build_order::<&crate::components::BoardText>(ecs)
            .into_iter()
            .cloned()
            .collect()
    };
    for text in &texts {
        // Copper letters name their copper layer the way a trace does; ink
        // names its side.
        let layer = match (text.copper, text.layer) {
            (Some(_), crate::Layer::BottomCopper) => "bottom".to_string(),
            (Some(_), crate::Layer::Inner(n)) => format!("inner{}", n + 1),
            (_, crate::Layer::BottomSilk) => "bottom".to_string(),
            _ => "top".to_string(),
        };
        let _ = writeln!(out, "text {} {{", quoted(&text.content));
        let _ = writeln!(
            out,
            "    at {}mm, {}mm",
            format_mm(text.position.x.to_mm()),
            format_mm(text.position.y.to_mm())
        );
        let _ = writeln!(out, "    layer {layer}");
        let _ = writeln!(out, "    height {}mm", format_mm(text.height.to_mm()));
        if let Some(width) = text.copper {
            let _ = writeln!(out, "    copper {}mm", format_mm(width.to_mm()));
        }
        let _ = writeln!(out, "}}");
        let _ = writeln!(out);
    }

    let off_the_legend = texts
        .iter()
        .filter(|text| {
            text.copper.is_none()
                && !matches!(text.layer, crate::Layer::TopSilk | crate::Layer::BottomSilk)
        })
        .count();
    if off_the_legend > 0 {
        not_written.push(format!(
            "{off_the_legend} text(s) written on the top legend instead of their own layer"
        ));
    }

    // A zone drawn as a polygon.
    if outlined_zones > 0 {
        not_written.push(format!(
            "{outlined_zones} zone(s) that are not rectangles not written: the language has \
             no word for a polygon, and a bounding box would be copper where the shape was \
             drawn to avoid it"
        ));
    }

    // A hole in the board. The outline is one ring.
    if cutouts > 0 {
        not_written.push(format!(
            "{cutouts} cutout(s) not written: the language has no word for a hole in the \
             board, so the board comes back without them"
        ));
    }

    // A keepout that forbids only some kinds. The language's `keepout` forbids
    // all five, so one written for a rule area that forbids fewer would keep
    // out more than the board asked.
    if partial_keepouts > 0 {
        not_written.push(format!(
            "{partial_keepouts} keepout(s) written as forbidding everything: the language has no \
             word for forbidding only some of tracks, vias, pads, copper pour and footprints"
        ));
    }

    // A hole off the middle of its pad. The language puts the hole of a pad
    // where its copper is, so a footprint that states an offset is written with
    // the hole moved back to the middle: the copper stays, and the drill file
    // of the board read back is not the one it was sent with.
    if offset_holes > 0 {
        not_written.push(format!(
            "{offset_holes} pad(s) with the hole off the middle of the copper written with it in the middle"
        ));
    }

    // A pad on a set of layers `on` cannot name: a mask or paste on one face
    // of a drilled pad, a surface pad with layers on both faces, a pad on no
    // layer at all. Written as the nearest the language can say.
    if layers_not_said > 0 {
        not_written.push(format!(
            "{layers_not_said} pad(s) on a set of layers the language cannot say written as the nearest it can"
        ));
    }

    // The point a footprint asks the pick-and-place file to place it by. The
    // language has no word for it, so the footprint is written without, and
    // the placement file of the board read back is the default for the kind of
    // part: the origin of a surface-mount one, the middle of the pads of a
    // through-hole one.
    if placed_by_field > 0 {
        not_written.push(format!(
            "{placed_by_field} footprint(s) that state the point they are placed by in the \
             pick-and-place file written without it"
        ));
    }

    // A via's ring has no word yet: the reader rebuilds it as twice the drill.
    // One that had another ring comes back a different via.
    let (own_ring, autorouted) = {
        let ecs = world.ecs_mut();
        let own_ring = in_build_order::<&Via>(ecs)
            .into_iter()
            .filter(|via| via.outer_diameter.0 != via.drill.0 * 2)
            .count();
        let autorouted = in_build_order::<&Trace>(ecs)
            .into_iter()
            .filter(|trace| trace.source == crate::components::trace::TraceSource::Autorouted)
            .count();
        (own_ring, autorouted)
    };
    if own_ring > 0 {
        not_written.push(format!(
            "{own_ring} via(s) written with a ring of twice the drill instead of their own"
        ));
    }
    if autorouted > 0 {
        not_written.push(format!(
            "{autorouted} autorouted trace(s) written as drawn by hand"
        ));
    }

    // Teardrop copper a file carried. The language states teardrops as a
    // request on the board - `teardrops` - and this model builds them from the
    // tracks, so a polygon read from a KiCad board has no written form: the
    // copper the board was sent with is not the copper it will be built with.
    let read_teardrops = crate::teardrop::teardrop_copper(world)
        .iter()
        .filter(|(_, copper, _)| copper.land.is_none())
        .count();
    if read_teardrops > 0 {
        not_written.push(format!(
            "{read_teardrops} teardrop(s) read from the board not written: the language asks for \
             teardrops (`teardrops`) and builds them from the tracks, it does not state a polygon"
        ));
    }

    let traces = traces_as_dsl(world);
    if !traces.is_empty() {
        let _ = writeln!(out);
        out.push_str(&traces);
    }

    WrittenBoard {
        source: out,
        not_written,
        renamed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cypcb_core::Nm;

    fn written(references: &[&str]) -> Vec<String> {
        written_references(references)
    }

    #[test]
    fn a_reference_that_is_a_word_and_alone_is_written_as_it_is() {
        assert_eq!(
            written(&["R1", "C_2", "_x", "U10"]),
            ["R1", "C_2", "_x", "U10"]
        );
    }

    #[test]
    fn a_reference_that_is_not_a_word_has_each_other_character_made_an_underscore() {
        assert_eq!(
            written(&[
                "REF**",
                "G***",
                "TA-101",
                "??",
                "J?",
                "+3.3V2",
                "5V1",
                "BUCKTOOT(BATT)1"
            ]),
            [
                "REF__",
                "G___",
                "TA_101",
                "__",
                "J_",
                "_3_3V2",
                "_5V1",
                "BUCKTOOT_BATT_1"
            ]
        );
        assert_eq!(written(&[""]), ["_"], "nothing at all is still a name");
    }

    #[test]
    fn a_reference_written_twice_is_numbered_from_the_second() {
        assert_eq!(written(&["J1", "J1", "J1"]), ["J1", "J1_2", "J1_3"]);
        assert_eq!(written(&["REF**", "REF**"]), ["REF__", "REF___2"]);
    }

    #[test]
    fn a_name_that_is_taken_is_never_taken_again_in_either_order() {
        // `R-1` spells `R_1`, which the board's own `R_1` already is.
        assert_eq!(written(&["R-1", "R_1"]), ["R_1_2", "R_1"]);
        assert_eq!(written(&["R_1", "R-1"]), ["R_1", "R_1_2"]);
        // A number that is taken moves on: the board has `J1_2` too.
        assert_eq!(written(&["J1", "J1", "J1_2"]), ["J1", "J1_3", "J1_2"]);
    }

    #[test]
    fn every_name_is_a_word_and_none_is_written_twice() {
        let board = [
            "REF**", "REF**", "REF*", "REF_", "REF__", "G***", "J1", "J1", "J1_2", "a-b", "a_b",
            "a b", "", "_", "__", "5", "5V", "_5", "??", "?", "+",
        ];
        let names = written(&board);
        assert_eq!(names.len(), board.len());
        let mut seen = std::collections::HashSet::new();
        for name in &names {
            assert!(is_word(name), "{name:?} is not a word");
            assert!(seen.insert(name.clone()), "{name:?} twice in {names:?}");
        }
    }

    #[test]
    fn the_kind_comes_out_the_same_for_the_name_written_as_for_the_name_given() {
        let board = [
            "REF**", "G***", "TA-101", "??", "J?", "J1", "J1", "R-1", "R_1", "C+1", "U(1)",
            "LED-3", "D?", "Q?", "FB-2", "5V1", "+3.3V2",
        ];
        for (given, now) in board.iter().zip(written(&board)) {
            assert_eq!(
                kind_from_refdes(given),
                kind_from_refdes(&now),
                "{given} became {now}"
            );
        }
    }

    #[test]
    fn millimetres_round_trip_exactly() {
        // The DSL is the storage format, so a value written out and read back
        // has to be the value that went in - at 1nm resolution, six decimals.
        for nm in [Nm(1), Nm(127_000), Nm(1_000_000), Nm(99_999_999)] {
            let text = format_mm(nm.to_mm());
            let parsed: f64 = text.parse().expect("a number");
            assert_eq!(
                Nm((parsed * 1_000_000.0).round() as i64),
                nm,
                "{text} did not come back as {nm:?}"
            );
        }
    }
}
