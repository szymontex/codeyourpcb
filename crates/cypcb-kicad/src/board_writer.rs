//! Writing a whole board out as a `.kicad_pcb`.
//!
//! A design written here is text a person edits; KiCad is where the rest of
//! the world's boards live. The importer has read `.kicad_pcb` for a long time
//! and `writer.rs` can put routed copper back into a file it came from, but
//! nothing could take a `.cypcb` design and produce a KiCad board - so a
//! design written in this language could not be opened by anyone who does not
//! use this tool.
//!
//! What is written: the board outline on `Edge.Cuts`, one footprint per part
//! with its pads, its legend and their nets, every copper pour as a `(zone
//! ...)`, every trace as `(segment ...)`, every via as `(via ...)`, and the net
//! list they refer to. Not written: 3D models, and most of the setup block's
//! dozens of fields. KiCad fills its own defaults for what a file leaves out,
//! and inventing values for them here would be inventing a board.
//!
//! The file is read back by this project's own importer and the board that
//! comes out is compared with the one that went in. That is a closed loop, so
//! it cannot catch a shape both halves agree on and KiCad does not - which is
//! what real KiCad found on 2026-08-10: a board written here sat in the corner
//! of the drawing sheet, and `--preset` wrote a `(setup (rules ...))` node
//! pcbnew refuses to open at all.

use crate::sexpr::escaped;
use std::fmt::Write as _;

use cypcb_core::Nm;
use cypcb_world::components::trace::{Trace, Via};
use cypcb_world::components::zone::{KeepoutKind, KeepoutKinds, Zone, ZoneKind, ZoneOutline};
use cypcb_world::components::{
    EdgeConnector, FootprintRef, Layer, NetConnections, PadShape, Position, RefDes, Rotation,
    Stackup, StackupLayerKind, Value,
};
use cypcb_world::footprint::SilkShape;
use cypcb_world::in_build_order;
use cypcb_world::BoardWorld;

/// The KiCad name for a copper layer.
fn copper_layer(layer: Layer) -> Option<String> {
    Some(match layer {
        Layer::TopCopper => "F.Cu".to_string(),
        Layer::BottomCopper => "B.Cu".to_string(),
        Layer::Inner(n) => format!("In{}.Cu", n + 1),
        _ => return None,
    })
}

/// Millimetres, printed the way pcbnew writes them.
/// The optional token that says a person pinned this copper.
///
/// The format defines it as a bare `(locked)` for a track segment, a track arc
/// and a via, in each case after the layer and before the net (KiCad board file
/// format, all versions from 6.0, read 2026-09-11). Writing a token in the
/// wrong shape is how this file once produced a `(setup (rules ...))` node
/// pcbnew refused to open at all, so the position was read rather than assumed.
fn locked_token(locked: bool) -> &'static str {
    if locked {
        " (locked)"
    } else {
        ""
    }
}

/// A share kept in millionths, as KiCad writes a ratio.
fn share(ppm: i32) -> String {
    mm(Nm(ppm as i64))
}

fn mm(nm: Nm) -> String {
    let value = nm.0 as f64 / 1_000_000.0;
    let text = format!("{value:.6}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-" {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

/// The drawing sheet every file this writer produces says it is on.
const SHEET_WIDTH: Nm = Nm(297_000_000);
const SHEET_HEIGHT: Nm = Nm(210_000_000);

/// Where the design's own origin - its bottom-left corner - lands on the
/// drawing sheet.
///
/// A design counts from its own corner, and those numbers used to be written
/// straight out - so every board opened in KiCad sat jammed into the top-left
/// corner of an A4 sheet, with any silkscreen that overhangs the outline off
/// the paper on negative coordinates. A board drawn in pcbnew sits on the
/// sheet. Centre it, and keep a margin when the board is larger than the
/// sheet rather than pushing it off the other side.
fn sheet_origin(size: cypcb_world::BoardSize) -> cypcb_core::Point {
    const MARGIN: i64 = 10_000_000;
    cypcb_core::Point::new(
        Nm(((SHEET_WIDTH.0 - size.width.0) / 2).max(MARGIN)),
        Nm(((SHEET_HEIGHT.0 - size.height.0) / 2).max(MARGIN) + size.height.0),
    )
}

/// A board coordinate, written where it lands on the sheet. The sheet's Y
/// grows down, so [`crate::frame`] turns it over.
fn on_sheet(origin: cypcb_core::Point, x: Nm, y: Nm) -> (String, String) {
    let (x, y) = crate::frame::sheet_nm(origin, cypcb_core::Point::new(x, y));
    (mm(x), mm(y))
}

/// A Y inside a footprint, written the way a footprint in the file states
/// it: turned over by [`crate::frame`], as every Y on the sheet is.
fn local_y(y: Nm) -> String {
    mm(Nm(-y.0))
}

/// The copper drawn on a pad as KiCad's primitives, in the pad's own frame
/// with y pointing down: a filled `gr_poly`, a `gr_line` for each step of a
/// line, a filled `gr_circle` for a dot - the forms the reader takes back.
fn primitives(drawn: &[cypcb_world::footprint::DrawnCopper]) -> String {
    use cypcb_world::footprint::DrawnCopper;
    let xy = |at: cypcb_core::Point| format!("{} {}", mm(at.x), local_y(at.y));
    let mut out = Vec::new();
    for piece in drawn {
        match piece {
            DrawnCopper::Filled(corners) => {
                let pts: Vec<String> = corners
                    .iter()
                    .map(|&at| format!("(xy {})", xy(at)))
                    .collect();
                out.push(format!(
                    "(gr_poly (pts {}) (width 0) (fill yes))",
                    pts.join(" ")
                ));
            }
            DrawnCopper::Stroke { path, width } => {
                if let [only] = path.as_slice() {
                    out.push(format!(
                        "(gr_circle (center {}) (end {} {}) (width 0) (fill yes))",
                        xy(*only),
                        mm(cypcb_core::Nm(only.x.0 + width.0 / 2)),
                        local_y(only.y)
                    ));
                }
                for step in path.windows(2) {
                    out.push(format!(
                        "(gr_line (start {}) (end {}) (width {}))",
                        xy(step[0]),
                        xy(step[1]),
                        mm(*width)
                    ));
                }
            }
            DrawnCopper::Dot { centre, radius } => out.push(format!(
                "(gr_circle (center {}) (end {} {}) (width 0) (fill yes))",
                xy(*centre),
                mm(cypcb_core::Nm(centre.x.0 + radius.0)),
                local_y(centre.y)
            )),
        }
    }
    out.join(" ")
}

/// KiCad's name for a pad shape.
///
/// A rounded rectangle is written as one, with the corner ratio the footprint
/// states; an oblong pad is KiCad's `oval`.
fn pad_shape(shape: PadShape) -> (&'static str, Option<u8>) {
    match shape {
        PadShape::Circle => ("circle", None),
        PadShape::Rect => ("rect", None),
        PadShape::RoundRect { corner_ratio } => ("roundrect", Some(corner_ratio)),
        PadShape::Oblong => ("oval", None),
    }
}

/// Write the board as a KiCad board file.
///
/// `generator` is what KiCad shows as the program that wrote the file.
/// The numbers KiCad checks a board against.
///
/// Passed in rather than derived here: which fabricator a board is for is the
/// caller's knowledge, and this crate has no opinion about design rules. Every
/// field is a number some fab published, which is why there is no `Default` -
/// a rule set nobody chose is the thing this avoids.
#[derive(Debug, Clone, Copy)]
pub struct KicadDesignRules {
    /// Minimum copper-to-copper gap.
    pub clearance: Nm,
    /// Narrowest trace the fab will make.
    pub track_width: Nm,
    /// Smallest finished via.
    pub via_diameter: Nm,
    /// Smallest via drill.
    pub via_drill: Nm,
    /// How far the solder mask opening extends beyond the pad, per side.
    pub mask_expansion: Nm,
    /// Smallest hole the fab will drill at all, via or through-hole pad.
    pub drill_size: Nm,
    /// Closest two holes may be, edge to edge.
    pub hole_to_hole: Nm,
    /// Closest copper may come to the routed board edge.
    pub edge_clearance: Nm,
    /// Closest silkscreen may come to exposed copper.
    pub silk_clearance: Nm,
    /// Narrowest ring of copper left around a drilled hole.
    pub annular_ring: Nm,
    /// Distance a pour keeps from copper it does not connect to.
    pub pour_clearance: Nm,
    /// Narrowest silkscreen line the house will print.
    pub silk_width: Nm,
    /// Gap cut around a pad on the pour's own net, before the spokes go back.
    pub thermal_relief_gap: Nm,
    /// Width of each spoke bridging that gap.
    pub thermal_relief_spoke_width: Nm,
}

/// What KiCad calls each entry of a stackup, and what it says the entry is.
///
/// Every layer line pcbnew writes carries a name, so a design that named none
/// still needs one. The copper names follow the same rule the `(layers ...)`
/// node above already uses - `F.Cu`, `In1.Cu`, `B.Cu` - the surface finishes
/// take the side they sit on, and the dielectrics are numbered the way KiCad
/// numbers them, which is what `dielectric 1` is.
///
/// A name the design stated wins: it is what the fabricator was told.
fn stackup_entries(stackup: &Stackup, copper_layers: usize) -> Vec<(String, &'static str)> {
    let coppers: Vec<usize> = stackup
        .layers
        .iter()
        .enumerate()
        .filter(|(_, layer)| layer.kind == StackupLayerKind::Copper)
        .map(|(index, _)| index)
        .collect();
    let first_copper = coppers.first().copied();
    let last_copper = coppers.last().copied();

    let mut dielectric = 0usize;
    let mut inner = 0usize;
    let mut entries = Vec::with_capacity(stackup.layers.len());
    for (index, layer) in stackup.layers.iter().enumerate() {
        // Before the first copper is the front of the board and after the last
        // is the back. A stackup with no copper at all has neither, and its
        // surface finishes default to the front rather than to nothing.
        let front = last_copper.is_none_or(|last| index < last);
        let (name, type_name) = match layer.kind {
            StackupLayerKind::Copper => (
                if Some(index) == first_copper {
                    "F.Cu".to_string()
                } else if Some(index) == last_copper {
                    "B.Cu".to_string()
                } else {
                    inner += 1;
                    // A stackup that describes more copper than the board has
                    // is a contradiction the checker reports; this writer still
                    // has to name the layer, and naming it past the board's
                    // count would produce a layer pcbnew has not been told
                    // about.
                    format!("In{}.Cu", inner.min(copper_layers.saturating_sub(1)))
                },
                "copper",
            ),
            StackupLayerKind::Mask => {
                if front {
                    ("F.Mask".to_string(), "Top Solder Mask")
                } else {
                    ("B.Mask".to_string(), "Bottom Solder Mask")
                }
            }
            // KiCad's stackup has no word for either, and inventing a type
            // name would produce a file pcbnew refuses. They are written as
            // what they physically are - a dielectric film and a dielectric
            // sheet - under a name that says which, so nothing is silently
            // lost and nothing is silently invented.
            StackupLayerKind::Coverlay => {
                if front {
                    ("F.Coverlay".to_string(), "prepreg")
                } else {
                    ("B.Coverlay".to_string(), "prepreg")
                }
            }
            StackupLayerKind::Stiffener => {
                if front {
                    ("F.Stiffener".to_string(), "core")
                } else {
                    ("B.Stiffener".to_string(), "core")
                }
            }
            StackupLayerKind::Silk => {
                if front {
                    ("F.SilkS".to_string(), "Top Silk Screen")
                } else {
                    ("B.SilkS".to_string(), "Bottom Silk Screen")
                }
            }
            StackupLayerKind::Paste => {
                if front {
                    ("F.Paste".to_string(), "Top Solder Paste")
                } else {
                    ("B.Paste".to_string(), "Bottom Solder Paste")
                }
            }
            StackupLayerKind::Core => {
                dielectric += 1;
                (format!("dielectric {dielectric}"), "core")
            }
            StackupLayerKind::Prepreg => {
                dielectric += 1;
                (format!("dielectric {dielectric}"), "prepreg")
            }
        };
        entries.push((layer.name.clone().unwrap_or(name), type_name));
    }
    entries
}

/// The stackup, in the order and the shape `FormatBoardStackup` writes it.
///
/// Fields in pcbnew's order - type, thickness, material - and each one omitted
/// when the design did not state it. A thickness invented here would be a
/// number the fabricator is quoted on that nobody chose.
///
/// The `(type ...)` words come from `BuildDefaultStackupList`, which is what
/// actually sets the name every board carries: `KEY_COPPER`, `KEY_CORE` and
/// `KEY_PREPREG` for copper and dielectric, and the human labels
/// The layers a pad lists in a KiCad board, from the ones it is on.
///
/// A surface pad names its face's copper, paste and mask, as many of them as
/// it is on: the part's own face decides, because the geometry is the
/// unmirrored footprint and its pads name front-side layers whichever way
/// round the part is soldered. A drilled pad's copper is `*.Cu`, and its mask
/// and paste `*.` when on both faces or the one face's when on one. Written
/// as a surface pad's three and a drilled pad's two whatever the pad was on,
/// a test point went to KiCad pasted and a stencil window as copper.
fn pad_layers_for_kicad(pad: &cypcb_world::footprint::PadDef, on_bottom: bool) -> String {
    let has = |layer: Layer| pad.layers.contains(&layer);
    let copper = pad.layers.iter().any(|layer| layer.is_copper());
    let mut names: Vec<String> = Vec::new();
    if pad.is_smd() {
        let face = if on_bottom || matches!(pad.layers.first(), Some(Layer::BottomCopper)) {
            "B"
        } else {
            "F"
        };
        if copper {
            names.push(format!("{face}.Cu"));
        }
        if has(Layer::TopPaste) || has(Layer::BottomPaste) {
            names.push(format!("{face}.Paste"));
        }
        if has(Layer::TopMask) || has(Layer::BottomMask) {
            names.push(format!("{face}.Mask"));
        }
    } else {
        if copper {
            names.push("*.Cu".to_string());
        }
        for (top, bottom, kind) in [
            (Layer::TopMask, Layer::BottomMask, "Mask"),
            (Layer::TopPaste, Layer::BottomPaste, "Paste"),
        ] {
            match (has(top), has(bottom)) {
                (true, true) => names.push(format!("*.{kind}")),
                (true, false) => names.push(format!("F.{kind}")),
                (false, true) => names.push(format!("B.{kind}")),
                (false, false) => {}
            }
        }
    }
    names
        .iter()
        .map(|name| format!("\"{name}\""))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `Top Solder Mask`, `Bottom Solder Mask`, `Top Silk Screen` and
/// `Bottom Silk Screen` for the surface finishes. The defaults in
/// `BOARD_STACKUP_ITEM`'s constructor - `soldermask`, `silkscreen` - are
/// overwritten there before anything is written, and reading the constructor
/// alone is how this writer shipped two wrong tokens once already.
fn write_stackup(out: &mut String, stackup: &Stackup, copper_layers: usize) {
    let entries = stackup_entries(stackup, copper_layers);
    let _ = writeln!(out, "    (stackup");
    for (layer, (name, type_name)) in stackup.layers.iter().zip(entries) {
        let mut line = format!("      (layer \"{name}\" (type \"{type_name}\")");
        if let Some(thickness) = layer.thickness {
            let _ = write!(line, " (thickness {})", mm(thickness));
        }
        if let Some(material) = &layer.material {
            let _ = write!(line, " (material \"{}\")", escaped(material));
        }
        // pcbnew's order: colour after the material, before the two dielectric
        // numbers. It writes this on mask and silkscreen only.
        if let Some(color) = &layer.color {
            let _ = write!(line, " (color \"{}\")", escaped(color));
        }
        // pcbnew's own order puts these last, after the material.
        if let Some(dk) = layer.dk_x1000 {
            let _ = write!(line, " (epsilon_r {})", f64::from(dk) / 1_000.0);
        }
        if let Some(df) = layer.df_x1000000 {
            let _ = write!(line, " (loss_tangent {})", f64::from(df) / 1_000_000.0);
        }
        // Every sheet after the first, as pcbnew writes them: one
        // `(addsublayer ...)` each, inside the layer's own parentheses.
        for sheet in &layer.sheets {
            let _ = write!(line, " (addsublayer");
            if let Some(thickness) = sheet.thickness {
                let _ = write!(line, " (thickness {})", mm(thickness));
            }
            if let Some(material) = &sheet.material {
                let _ = write!(line, " (material \"{}\")", escaped(material));
            }
            if let Some(dk) = sheet.dk_x1000 {
                let _ = write!(line, " (epsilon_r {})", f64::from(dk) / 1_000.0);
            }
            if let Some(df) = sheet.df_x1000000 {
                let _ = write!(line, " (loss_tangent {})", f64::from(df) / 1_000_000.0);
            }
            line.push(')');
        }
        line.push(')');
        let _ = writeln!(out, "{line}");
    }
    // What the fabricator does to the board rather than what it presses.
    // pcbnew writes these after the layers, and writes nothing for a flag that
    // is off - which is why they are emitted only when the design states them.
    if let Some(finish) = &stackup.finish {
        let _ = writeln!(out, "      (copper_finish \"{}\")", escaped(finish));
    }
    if stackup.impedance_controlled {
        let _ = writeln!(out, "      (dielectric_constraints yes)");
    }
    if let Some(connector) = stackup.edge_connector {
        let word = match connector {
            EdgeConnector::Plain => "yes",
            EdgeConnector::Bevelled => "bevelled",
        };
        let _ = writeln!(out, "      (edge_connector {word})");
    }
    if stackup.castellated_pads {
        let _ = writeln!(out, "      (castellated_pads yes)");
    }
    if stackup.edges_plated {
        let _ = writeln!(out, "      (edge_plating yes)");
    }
    let _ = writeln!(out, "    )");
}

/// Write a board, optionally stating the rules it was checked against.
pub fn write_board(world: &mut BoardWorld, generator: &str) -> String {
    write_board_with_rules(world, generator, None)
}

pub fn write_board_with_rules(
    world: &mut BoardWorld,
    generator: &str,
    rules: Option<KicadDesignRules>,
) -> String {
    let (size, stack) = world
        .board_info()
        .unwrap_or((cypcb_world::BoardSize::default(), Default::default()));
    let copper_layers = stack.count.max(2) as usize;
    let origin = sheet_origin(size);

    // Nets, numbered the way KiCad numbers them: 0 is the unconnected net and
    // has to be there, or pcbnew refuses the file.
    let mut nets: Vec<(usize, String)> = vec![(0, String::new())];
    let mut net_number = std::collections::HashMap::new();
    for (id, name) in world.nets() {
        let number = nets.len();
        net_number.insert(id, number);
        nets.push((number, name.to_string()));
    }

    let mut out = String::new();
    let _ = writeln!(
        out,
        "(kicad_pcb (version 20221018) (generator \"{generator}\")"
    );
    // How thick the board is. A design that states a stackup has already said,
    // and the checker and the Gerber job file both read it - this line was a
    // hardcoded 1.6, so one export produced a job file saying 1.570mm and a
    // KiCad board saying 1.6 for the same design. Two files out of one command
    // disagreeing about the board is worse than either number being wrong.
    //
    // A design that states no stackup keeps 1.6: that is the industry's
    // ordinary two-layer build and what this line always claimed, and it is
    // the one number here that is a default rather than a measurement.
    let thickness = world
        .stackup()
        .and_then(|stackup| stackup.total_thickness())
        .map(mm)
        .unwrap_or_else(|| "1.6".to_string());
    let _ = writeln!(out, "  (general (thickness {thickness}))");
    let _ = writeln!(out, "  (paper \"A4\")");

    // The board's own name. KiCad keeps no field for it on the board itself,
    // and the title block is where pcbnew puts the name a person reads - so
    // this is where it goes, rather than being dropped. Without it a design
    // written out and read back came home called `KiCad PCB`, whatever its
    // author had called it, and nothing said so.
    if let Some(name) = world.board_name() {
        let _ = writeln!(out, "  (title_block");
        let _ = writeln!(out, "    (title \"{}\")", escaped(name));
        let _ = writeln!(out, "  )");
    }

    // What KiCad checks the board against, as much of it as belongs in a board
    // file: the fab's own mask expansion, which was a literal 0 before.
    //
    // The minimums do **not** live here. They were written as a
    // `(setup (rules (min_clearance ...) ...))` node, which is not something
    // pcbnew has: KiCad 10.0.5 refuses the whole file with
    //
    //   Failed to load board: Unexpected rules in 'x.kicad_pcb', line 6, offset 6.
    //
    // so `--preset` produced a board nobody could open, and the closed loop of
    // reading it back with this project's own importer said it was fine. KiCad
    // keeps those numbers in the project file beside the board; `project.rs`
    // writes it.
    //
    // The mask margin the board states wins over the house's: it is what the
    // design was drawn and checked with.
    let stackup = world.stackup().cloned();
    let mask_margin = world
        .mask_margin()
        .or(rules.as_ref().map(|rules| rules.mask_expansion));
    // So does the paste it states for every pad that, with its part, states
    // none.
    let paste = world.paste_margin();
    if mask_margin.is_some() || stackup.is_some() || paste.is_stated() {
        let _ = writeln!(out, "  (setup");
        if let Some(margin) = mask_margin {
            let _ = writeln!(out, "    (pad_to_mask_clearance {})", mm(margin));
        }
        if let Some(margin) = paste.margin {
            let _ = writeln!(out, "    (pad_to_paste_clearance {})", mm(margin));
        }
        if let Some(ratio) = paste.ratio_ppm {
            let _ = writeln!(out, "    (pad_to_paste_clearance_ratio {})", share(ratio));
        }
        if let Some(stackup) = &stackup {
            write_stackup(&mut out, stackup, copper_layers);
        }
        let _ = writeln!(out, "  )");
    }

    // Layers. Copper first, in KiCad's order, then the technical layers every
    // board has.
    let _ = writeln!(out, "  (layers");
    let _ = writeln!(out, "    (0 \"F.Cu\" signal)");
    for inner in 1..copper_layers.saturating_sub(1) {
        let _ = writeln!(out, "    ({inner} \"In{inner}.Cu\" signal)");
    }
    let _ = writeln!(out, "    (31 \"B.Cu\" signal)");
    for (number, name) in [
        (36, "B.SilkS"),
        (37, "F.SilkS"),
        (38, "B.Mask"),
        (39, "F.Mask"),
        (44, "Edge.Cuts"),
    ] {
        let _ = writeln!(out, "    ({number} \"{name}\" user)");
    }
    let _ = writeln!(out, "  )");

    for (number, name) in &nets {
        let _ = writeln!(out, "  (net {number} \"{}\")", escaped(name));
    }

    // The outline the design states, or the rectangle its size describes when
    // it states none. Writing the rectangle either way - which this did until
    // 2026-08-09 - sends a board with a cutout to KiCad as a plain rectangle,
    // and the Gerber exporter has honoured the real outline all along, so the
    // two files disagreed about the shape of the same board.
    let corners: Vec<(Nm, Nm)> = world
        .board_entity()
        .and_then(|entity| {
            world
                .ecs()
                .get::<cypcb_world::components::BoardOutline>(entity)
        })
        .map(|outline| outline.points.iter().map(|p| (p.x, p.y)).collect())
        .unwrap_or_else(|| {
            let (w, h) = (size.width, size.height);
            vec![(Nm(0), Nm(0)), (w, Nm(0)), (w, h), (Nm(0), h)]
        });
    // How the edge was drawn where it is not straight: the arcs and circles
    // the polygons below were sampled from.
    let curves = world
        .board_entity()
        .and_then(|entity| {
            world
                .ecs()
                .get::<cypcb_world::components::EdgeCurves>(entity)
        })
        .cloned();
    write_edge_loop(&mut out, origin, &corners, curves.as_ref().map(|c| &c.ring));

    // The holes in the board, each a closed loop on the same layer. They sit
    // inside the outline, which is how KiCad tells a hole from a second board.
    let cutouts: Vec<Vec<(Nm, Nm)>> = world
        .board_entity()
        .and_then(|entity| {
            world
                .ecs()
                .get::<cypcb_world::components::BoardCutouts>(entity)
        })
        .map(|cutouts| {
            cutouts
                .rings
                .iter()
                .map(|ring| ring.iter().map(|p| (p.x, p.y)).collect())
                .collect()
        })
        .unwrap_or_default();
    for (index, ring) in cutouts.iter().enumerate() {
        write_edge_loop(
            &mut out,
            origin,
            ring,
            curves.as_ref().and_then(|c| c.cutouts.get(index)),
        );
    }

    write_footprints(world, origin, &net_number, rules.as_ref(), &mut out);
    write_copper(world, origin, &net_number, &mut out);
    write_zones(world, origin, &net_number, rules.as_ref(), &mut out);
    write_teardrops(world, origin, &net_number, &mut out);
    write_copper_letters(world, origin, &mut out);

    let _ = writeln!(out, ")");
    out
}

fn write_footprints(
    world: &mut BoardWorld,
    origin: cypcb_core::Point,
    net_number: &std::collections::HashMap<cypcb_world::NetId, usize>,
    rules: Option<&KicadDesignRules>,
    out: &mut String,
) {
    let library = world.footprints().clone();
    /// One part, read out of the world before the file is written.
    ///
    /// A named struct rather than a seven-element tuple: the tuple had grown
    /// to the point where the compiler complained about it, and a reader
    /// counting commas to find out which `String` is the footprint is one
    /// transposition away from a wrong board.
    struct Placed {
        refdes: String,
        footprint: String,
        position: cypcb_core::Point,
        rotation: i32,
        value: String,
        connections: Option<NetConnections>,
        on_bottom: bool,
    }

    let mut parts: Vec<Placed> = Vec::new();
    {
        let ecs = world.ecs_mut();
        for (refdes, position, rotation, footprint, value, connections, side) in in_build_order::<(
            &RefDes,
            &Position,
            &Rotation,
            &FootprintRef,
            Option<&Value>,
            Option<&NetConnections>,
            Option<&cypcb_world::components::Side>,
        )>(ecs)
        {
            parts.push(Placed {
                refdes: refdes.0.clone(),
                footprint: footprint.0.clone(),
                position: position.0,
                rotation: rotation.0,
                value: value.map(|v| v.0.clone()).unwrap_or_default(),
                connections: connections.cloned(),
                on_bottom: matches!(side, Some(cypcb_world::components::Side::Bottom)),
            });
        }
    }

    for part in parts {
        let Placed {
            refdes,
            footprint: footprint_name,
            position,
            rotation,
            value,
            connections,
            on_bottom,
        } = part;
        // KiCad states the face on the footprint and mirrors the geometry
        // itself, which is what this project's own KiCad reader relies on: a
        // back-side footprint in a real board file carries `(layer "B.Cu")`
        // and pad coordinates identical to a front-side one.
        //
        // So a bottom part is written from the footprint the design named,
        // not from the mirrored copy the world holds - writing the mirror as
        // well would flip it twice - and the layer names carry the side. It
        // used to write the mirrored copy under `(layer "F.Cu")`, under the
        // derived name `0402@bottom`, with its legend on the front: KiCad
        // opened a front-side part whose pads were on the back.
        let library_name = cypcb_world::footprint::base_name(&footprint_name).to_string();
        let geometry_name = if on_bottom {
            library_name.clone()
        } else {
            footprint_name.clone()
        };
        let Some(footprint) = library.get(&geometry_name) else {
            continue;
        };

        let (face, silk_layer, fab_layer) = if on_bottom {
            ("B.Cu", "B.SilkS", "B.Fab")
        } else {
            ("F.Cu", "F.SilkS", "F.Fab")
        };

        let _ = writeln!(
            out,
            "  (footprint \"cypcb:{}\" (layer \"{face}\") (at {} {} {})",
            escaped(&library_name),
            on_sheet(origin, position.x, position.y).0,
            on_sheet(origin, position.x, position.y).1,
            rotation as f64 / 1000.0
        );
        // The stroke a legend is printed with is a fab number: a line thinner
        // than the house's minimum is a legend that does not come out. Stated
        // only when a table was chosen; otherwise the node carries the size and
        // KiCad supplies its own stroke, which is the same policy the zone node
        // follows.
        let effects = match rules {
            Some(rules) => format!("(font (size 1 1) (thickness {}))", mm(rules.silk_width)),
            None => "(font (size 1 1))".to_string(),
        };
        let _ = writeln!(
            out,
            "    (fp_text reference \"{}\" (at 0 -1) (layer \"{silk_layer}\") (effects {effects}))",
            escaped(&refdes)
        );
        let _ = writeln!(
            out,
            "    (fp_text value \"{}\" (at 0 1) (layer \"{fab_layer}\") (effects {effects}))",
            escaped(&value)
        );

        for pad in &footprint.pads {
            let (shape, corner_ratio) = pad_shape(pad.shape);
            // A pad with copper drawn on it is KiCad's `custom` pad, the shape
            // it is named by its anchor. KiCad's anchor is a rectangle or a
            // circle; any other shape goes out as the rectangle of its size.
            let (shape, corner_ratio) = if pad.drawn.is_empty() {
                (shape, corner_ratio)
            } else {
                ("custom", None)
            };
            // An unplated hole is its own kind in KiCad: written as
            // `thru_hole` it was plated and flashed on every copper layer.
            let kind = if pad.is_smd() {
                "smd"
            } else if pad.is_non_plated() {
                "np_thru_hole"
            } else {
                "thru_hole"
            };
            let layers = pad_layers_for_kicad(pad, on_bottom);

            let net = connections
                .as_ref()
                .and_then(|c| c.pin_net(&pad.number))
                .and_then(|id| net_number.get(&id).map(|n| (*n, id)));

            // A pad's angle in a board file is its turn on the board, the
            // part's and its own together, and none at all when that is zero:
            // KiCad's writer prints `GetOrientation()` and leaves it out when
            // it `IsZero()` (`pcb_io_kicad_sexpr.cpp` at a62d8cd4, read
            // 2026-09-26), and its reader takes the part's turn back off
            // (`PAD::SetOrientation` in `pad.cpp`). Written without it, every
            // pad of a turned part opened in KiCad lying the other way.
            let on_board = (rotation + pad.rotation.0).rem_euclid(360_000);
            let angle = if on_board == 0 {
                String::new()
            } else {
                format!(" {}", on_board as f64 / 1000.0)
            };
            // KiCad's `(at)` is the hole - the anchor - and the copper is
            // where `(drill ... (offset x y))` puts it from there, so a pad
            // whose hole is not in the middle of its copper is written at its
            // hole with the offset of its copper (`PAD::ShapePos`,
            // `pcbnew/pad.cpp`; KiCad master, read 2026-10-11).
            let anchor = pad.hole_centre();
            let _ = write!(
                out,
                "    (pad \"{}\" {kind} {shape} (at {} {}{angle}) (size {} {}) (layers {layers})",
                escaped(footprint.drawn_number(&pad.number)),
                mm(anchor.x),
                local_y(anchor.y),
                mm(pad.size.0),
                mm(pad.size.1),
            );
            // The copper from the hole, in the pad's own frame: the hole from
            // the copper negated, in KiCad's frame where y points down.
            let copper_from_hole = pad.hole_offset.map(|hole| {
                format!(
                    " (offset {} {})",
                    mm(cypcb_core::Nm(-hole.x.0)),
                    local_y(cypcb_core::Nm(-hole.y.0))
                )
            });
            if let Some(ratio) = corner_ratio {
                let _ = write!(out, " (roundrect_rratio {})", ratio as f64 / 100.0);
            }
            // A slot is written the way KiCad writes one, with both of its
            // dimensions. `(drill {narrow})` would hand back a round hole for
            // the slot the board came in with, which is the part that stops
            // fitting.
            match (pad.slot, pad.drill) {
                (Some((width, height)), _) if pad.is_slot() => {
                    let _ = write!(
                        out,
                        " (drill oval {} {}{})",
                        mm(width),
                        mm(height),
                        copper_from_hole.as_deref().unwrap_or("")
                    );
                }
                (_, Some(drill)) => {
                    let _ = write!(
                        out,
                        " (drill {}{})",
                        mm(drill),
                        copper_from_hole.as_deref().unwrap_or("")
                    );
                }
                (_, None) => {}
            }
            if let Some((number, id)) = net {
                let name = world.net_name(id).unwrap_or_default();
                let _ = write!(out, " (net {number} \"{}\")", escaped(name));
            }
            // What other copper keeps from this pad when it asks for its own
            // figure. Each pad carries the figure it ends up with, its
            // footprint's included, so it is written on the pad.
            if let Some(clearance) = pad.clearance {
                let _ = write!(out, " (clearance {})", mm(clearance));
            }
            // How far the mask opens past this pad when it asks for its own
            // figure, its footprint's included, so it is written on the pad.
            // Left out, KiCad opens the pad by the board's figure.
            if let Some(margin) = pad.mask_margin {
                let _ = write!(out, " (solder_mask_margin {})", mm(margin));
            }
            // The paste it asks for, its part's included, the same way.
            if let Some(margin) = pad.paste.margin {
                let _ = write!(out, " (solder_paste_margin {})", mm(margin));
            }
            if let Some(ratio) = pad.paste.ratio_ppm {
                let _ = write!(out, " (solder_paste_margin_ratio {})", share(ratio));
            }
            if !pad.drawn.is_empty() {
                let anchor = if pad.shape == PadShape::Circle {
                    "circle"
                } else {
                    "rect"
                };
                let _ = write!(
                    out,
                    " (options (clearance outline) (anchor {anchor})) (primitives {})",
                    primitives(&pad.drawn)
                );
            }
            let _ = writeln!(out, ")");
        }

        write_legend(footprint, silk_layer, rules, out);

        let _ = writeln!(out, "  )");
    }
}

/// The part's legend, by the same rule the Gerber writer uses.
///
/// A footprint with artwork prints its artwork; one without prints its
/// courtyard outline, which is what tells a person where a part is when they
/// look at the board. `gerber/silk.rs` has drawn it that way since the
/// silkscreen was written, and the KiCad file carried **nothing** - measured on
/// one example board, 38 stroked segments in `F_SilkS.gbr` against 0 `fp_line`
/// in the `.kicad_pcb` for the same three parts.
///
/// The geometry is the footprint's own, unmirrored: a bottom part is written
/// under `(layer "B.Cu")` with `B.SilkS` here, and KiCad mirrors both from the
/// layer.
fn write_legend(
    footprint: &cypcb_world::footprint::Footprint,
    layer: &str,
    rules: Option<&KicadDesignRules>,
    out: &mut String,
) {
    if !footprint.silk.is_empty() {
        for shape in &footprint.silk {
            match *shape {
                SilkShape::Segment { start, end, width } => {
                    let _ = writeln!(
                        out,
                        "    (fp_line (start {} {}) (end {} {}) (stroke (width {}) (type solid)) (layer \"{layer}\"))",
                        mm(start.x),
                        local_y(start.y),
                        mm(end.x),
                        local_y(end.y),
                        mm(width)
                    );
                }
                SilkShape::Circle {
                    centre,
                    radius,
                    width,
                } => {
                    let _ = writeln!(
                        out,
                        "    (fp_circle (center {} {}) (end {} {}) (stroke (width {}) (type solid)) (fill none) (layer \"{layer}\"))",
                        mm(centre.x),
                        local_y(centre.y),
                        mm(cypcb_core::Nm(centre.x.0 + radius.0)),
                        local_y(centre.y),
                        mm(width)
                    );
                }
            }
        }
        return;
    }

    // The courtyard, drawn as four lines rather than a rectangle primitive,
    // because that is what a footprint's outline is in a KiCad file.
    let (min, max) = (footprint.courtyard.min, footprint.courtyard.max);
    let corners = [
        (min.x, min.y, max.x, min.y),
        (max.x, min.y, max.x, max.y),
        (max.x, max.y, min.x, max.y),
        (min.x, max.y, min.x, min.y),
    ];
    // The same fab number the footprint's own silk shapes twenty lines above
    // carry in their own `width` field: this outline is silkscreen too, and a
    // line thinner than the house's minimum does not print.
    //
    // literal: 0.12mm is KiCad's own default silk stroke and is used only when
    // no fab table was chosen. A line has to have a width, so unlike the zone
    // node there is nothing to leave out.
    let stroke = match rules {
        Some(rules) => mm(rules.silk_width),
        None => "0.12".to_string(),
    };
    for (x1, y1, x2, y2) in corners {
        let _ = writeln!(
            out,
            "    (fp_line (start {} {}) (end {} {}) (stroke (width {}) (type solid)) (layer \"{layer}\"))",
            mm(x1),
            local_y(y1),
            mm(x2),
            local_y(y2),
            stroke
        );
    }
}

/// Words in copper, one `gr_text` each, on the copper layer they stand on.
///
/// The middle of the box is where the text was put, which is where KiCad
/// places a text that states no `justify`. Both sizes are the height: this
/// project's letters have one width for a height, and the file says how wide
/// a KiCad glyph is, which is not the same number.
fn write_copper_letters(world: &mut BoardWorld, origin: cypcb_core::Point, out: &mut String) {
    let texts: Vec<cypcb_world::components::BoardText> =
        in_build_order::<&cypcb_world::components::BoardText>(world.ecs_mut())
            .into_iter()
            .filter(|text| text.copper.is_some())
            .cloned()
            .collect();
    for text in texts {
        let (Some(layer), Some(width)) = (copper_layer(text.layer), text.copper) else {
            continue;
        };
        let (x, y) = on_sheet(origin, text.position.x, text.position.y);
        let _ = writeln!(
            out,
            "  (gr_text \"{}\" (at {x} {y}) (layer \"{layer}\") (effects (font (size {h} {h}) (thickness {w}))))",
            escaped(&text.content),
            h = mm(text.height),
            w = mm(width),
        );
    }
}

/// Copper pours and keepouts, as KiCad states them.
///
/// A ground plane is close to every two-layer board anybody makes, and this
/// file carried none: a design with `zone gnd_pour { ... }` exported eight
/// lines of geometry and no plane at all. The board opened in KiCad without
/// its ground, which is the same silence the Gerber writer had before the
/// pour was implemented.
///
/// The shape is the one this project's own KiCad reader accepts, and its
/// fixture is the authority for it: a net number and name, a layer, a filled
/// polygon of points. A zone spanning two layers becomes one `(zone ...)` per
/// layer, which is how KiCad stores it - `(layers ...)` on a zone is for
/// keepouts and rule areas rather than for a pour.
fn write_zones(
    world: &mut BoardWorld,
    origin: cypcb_core::Point,
    net_number: &std::collections::HashMap<cypcb_world::NetId, usize>,
    rules: Option<&KicadDesignRules>,
    out: &mut String,
) {
    type Written = (
        Zone,
        Option<ZoneOutline>,
        KeepoutKinds,
        u32,
        Option<cypcb_world::components::PourStated>,
    );
    let zones: Vec<Written> = {
        // In the order the board was built. A keepout that forbids only some
        // kinds carries a component a pour does not, which puts the two in
        // different archetypes, and the archetypes are walked in an order of
        // their own: the zones were written in a different order on a second
        // save.
        in_build_order::<(
            &Zone,
            Option<&ZoneOutline>,
            Option<&KeepoutKinds>,
            Option<&cypcb_world::components::PourPriority>,
            Option<&cypcb_world::components::PourFill>,
            Option<&cypcb_world::components::PourStated>,
        )>(world.ecs_mut())
        .into_iter()
        .map(|(zone, outline, kinds, priority, fill, stated)| {
            (
                zone.clone(),
                outline.cloned(),
                KeepoutKinds::of(kinds),
                priority.map_or(0, |p| p.0),
                fill.map(|fill| cypcb_world::components::PourStated::all_of(*fill))
                    .or(stated.copied()),
            )
        })
        .collect()
    };

    for (zone, outline, kinds, priority, stated) in zones {
        // A flex region is not copper. It says which part of the board bends,
        // which KiCad has no area for - and writing it as a pour made it one
        // netless `(zone ...)` per copper layer, 32 of them for a region
        // stated on `all`, every one of which the importer then refused as
        // `a zone is poured to no net`. `to-kicad` names the regions it
        // cannot carry instead.
        //
        // A named area is the same case one step further: it is not copper and
        // not even a fact about the board, only a rectangle something else
        // points at - `core 1mm covers rigid_left`. Writing one as a pour
        // would put copper on the board the design never asked for.
        if matches!(zone.kind, ZoneKind::Flex | ZoneKind::Region) {
            continue;
        }

        let net = zone
            .net
            .and_then(|id| net_number.get(&id).copied())
            .unwrap_or(0);
        let net_name = zone
            .net
            .and_then(|id| world.net_name(id))
            .unwrap_or_default();

        // One zone for the whole set, as KiCad writes it: the zone is one object
        // that lives on several layers, and a copy per layer is a different
        // board - `n` zones where the design has one, none of which knows the
        // others are the same pour. KiCad lists the layers of a copper zone, one
        // by one, in layer order, and never the `F&B.Cu` and `*.Cu` set names
        // (`pcb_io_kicad_sexpr.cpp` `format( const ZONE* )` asks `formatLayers`
        // to enumerate for a zone on copper). One layer is `(layer ...)`, more
        // are `(layers ...)`.
        let layers = copper_layers_of(zone.layer_mask);
        if layers.is_empty() {
            continue;
        }
        let keepout = matches!(zone.kind, ZoneKind::Keepout);
        let _ = writeln!(out, "  (zone");
        let _ = writeln!(out, "    (net {net})");
        let _ = writeln!(out, "    (net_name \"{}\")", escaped(net_name));
        let _ = writeln!(out, "    {}", zone_layers(&layers));
        if let Some(name) = &zone.name {
            let _ = writeln!(out, "    (name \"{}\")", escaped(name));
        }
        // KiCad leaves it out at 0 as well.
        if priority != 0 && !keepout {
            let _ = writeln!(out, "    (priority {priority})");
        }
        // `(hatch edge ...)` used to be written here as a literal. It sets
        // how KiCad *draws* the zone outline on screen - the format calls it
        // the outline display hatch style and pitch - so it is a property of
        // somebody else's view of this board rather than of the board. The
        // bar a literal has to meet is the one `(version ...)` meets: not a
        // property of the board at all. A display setting fails it from the
        // other side - it is not ours to state - so nothing is written and
        // KiCad draws the outline however its reader prefers.
        if keepout {
            // A keepout is an area rule rather than copper: KiCad calls it
            // a zone with nothing allowed in it, and fills nothing.
            let switch = |kind: KeepoutKind| {
                if kinds.forbids(kind) {
                    "not_allowed"
                } else {
                    "allowed"
                }
            };
            let _ = writeln!(
                out,
                "    (keepout (tracks {}) (vias {}) (pads {}) (copperpour {}) (footprints {}))",
                switch(KeepoutKind::Tracks),
                switch(KeepoutKind::Vias),
                switch(KeepoutKind::Pads),
                switch(KeepoutKind::Pour),
                switch(KeepoutKind::Footprints)
            );
        } else {
            // Both of these were literals, and both are fab numbers the design
            // rules already carry.
            //
            // `connect_pads` clearance is the distance the pour keeps from
            // pads it does not connect to - an antipad, not the thermal gap,
            // which is a different number written below. The literal was
            // 0.5mm against tables holding 0.2 to 0.3, so an exported pour
            // stood roughly twice as far off every pad as the house asks.
            //
            // `min_thickness` is the narrowest fill the pour will keep, and
            // anything thinner is not drawn - the same question as the
            // narrowest trace the house will etch. The literal was 0.25mm,
            // wider than `min_trace_width` in every fab preset (0.09 to
            // 0.1524) and equal to it only in the prototype table, so on a
            // real board it threw away copper the fabricator would have made.
            // The relief comes from the fab table, not from here. It used
            // to be two literals of 0.5mm, which is what a reader of this
            // file got whatever the board was checked against - and both
            // shipped export presets order 0.254mm, so the Gerbers and the
            // KiCad file stated reliefs differing by a factor of about two
            // for one board.
            //
            // With no rules chosen, nothing is stated: this file's own
            // policy is that KiCad fills its defaults for what is left out
            // and inventing a value here would be inventing a board. The
            // same reasoning the export command already applies to the
            // whole `(setup ...)` node - rules nobody chose are worse than
            // none, because KiCad believes them.
            write_fill(out, stated.unwrap_or_default(), rules);
        }
        let _ = writeln!(out, "    (polygon");
        // The corners of the zone: the ring it was drawn as, or the four
        // corners of its box when it is a rectangle.
        let ring: Vec<cypcb_core::Point> = match &outline {
            Some(outline) => outline.corners().to_vec(),
            None => vec![
                zone.bounds.min,
                cypcb_core::Point::new(zone.bounds.max.x, zone.bounds.min.y),
                zone.bounds.max,
                cypcb_core::Point::new(zone.bounds.min.x, zone.bounds.max.y),
            ],
        };
        let xys: Vec<String> = ring
            .iter()
            .map(|corner| {
                let (x, y) = on_sheet(origin, corner.x, corner.y);
                format!("(xy {x} {y})")
            })
            .collect();
        let _ = writeln!(out, "      (pts {})", xys.join(" "));
        let _ = writeln!(out, "    )");
        let _ = writeln!(out, "  )");
    }
}

/// One closed shape on Edge.Cuts. Straight lines, except where the board came
/// with an arc or a circle: those are written as the arc or the circle, with
/// the middle point the file gave, and not as the line pieces they were
/// sampled into.
/// How a pour is filled, as KiCad states it in a zone: each figure the pour
/// states, and those of the house where it states none. How pads are joined
/// and what becomes of an island are written only when the pour states them,
/// so a pour of the house reads in KiCad as it did.
fn write_fill(
    out: &mut String,
    stated: cypcb_world::components::PourStated,
    rules: Option<&KicadDesignRules>,
) {
    use cypcb_world::components::{Islands, PourJoins};
    let clearance = stated.clearance.or(rules.map(|r| r.pour_clearance));
    let min_width = stated.min_width.or(rules.map(|r| r.track_width));
    let thermal = stated
        .thermal
        .or(rules.map(|r| (r.thermal_relief_gap, r.thermal_relief_spoke_width)));
    let joins = match stated.joins {
        None | Some(PourJoins::Spokes) => "",
        Some(PourJoins::SpokesToDrilled) => " thru_hole_only",
        Some(PourJoins::Solid) => " yes",
        Some(PourJoins::Nothing) => " no",
    };
    match clearance {
        Some(clearance) => {
            let _ = writeln!(
                out,
                "    (connect_pads{joins} (clearance {}))",
                mm(clearance)
            );
        }
        None if !joins.is_empty() => {
            let _ = writeln!(out, "    (connect_pads{joins})");
        }
        None => {}
    }
    if let Some(width) = min_width {
        let _ = writeln!(out, "    (min_thickness {})", mm(width));
    }
    let mut fill = String::from("    (fill yes");
    if let Some((gap, spoke)) = thermal {
        let _ = write!(
            fill,
            " (thermal_gap {}) (thermal_bridge_width {})",
            mm(gap),
            mm(spoke)
        );
    }
    // Inside the fill, where KiCad writes them.
    match stated.islands {
        Some(Islands::Kept) => fill.push_str(" (island_removal_mode 1)"),
        Some(Islands::RemovedBelow(um2)) => {
            let _ = write!(
                fill,
                " (island_removal_mode 2) (island_area_min {})",
                um2 as f64 / 1e6
            );
        }
        Some(Islands::Removed) | None => {}
    }
    let _ = writeln!(out, "{fill})");
}

fn write_edge_loop(
    out: &mut String,
    origin: cypcb_core::Point,
    points: &[(Nm, Nm)],
    curves: Option<&cypcb_world::components::CurveSet>,
) {
    if let Some((centre, radius)) = curves.and_then(|c| c.circle) {
        let (cx, cy) = on_sheet(origin, centre.x, centre.y);
        let (ex, ey) = on_sheet(origin, Nm(centre.x.0 + radius.0), centre.y);
        // literal: how KiCad draws the edge, as for the lines - the pen, not the board
        let _ = writeln!(
            out,
            "  (gr_circle (center {cx} {cy}) (end {ex} {ey}) (stroke (width 0.1) (type solid)) (fill none) (layer \"Edge.Cuts\"))"
        );
        return;
    }
    let mut index = 0;
    while index < points.len() {
        if let Some(arc) = curves.and_then(|c| c.arcs.iter().find(|a| a.first == index)) {
            let (sx, sy) = on_sheet(origin, points[arc.first].0, points[arc.first].1);
            let (mx, my) = on_sheet(origin, arc.mid.x, arc.mid.y);
            let end = points[arc.last % points.len()];
            let (ex, ey) = on_sheet(origin, end.0, end.1);
            // literal: how KiCad draws the edge, as for the lines - the pen, not the board
            let _ = writeln!(
                out,
                "  (gr_arc (start {sx} {sy}) (mid {mx} {my}) (end {ex} {ey}) (stroke (width 0.1) (type solid)) (layer \"Edge.Cuts\"))"
            );
            index = arc.last.max(index + 1);
            continue;
        }
        let (x1, y1) = points[index];
        let (x2, y2) = points[(index + 1) % points.len()];
        let (sx1, sy1) = on_sheet(origin, x1, y1);
        let (sx2, sy2) = on_sheet(origin, x2, y2);
        // literal: how KiCad draws the outline, not where the board ends -
        // the edge is the geometry in the coordinates, and the stroke is the
        // pen it is drawn with. No fab table states one.
        let _ = writeln!(
            out,
            "  (gr_line (start {sx1} {sy1}) (end {sx2} {sy2}) (stroke (width 0.1) (type solid)) (layer \"Edge.Cuts\"))"
        );
        index += 1;
    }
}

/// Every teardrop the board holds, as the zone KiCad keeps it as.
///
/// KiCad's `TEARDROP_MANAGER::createTeardrop` (`pcbnew/teardrop/teardrop.cpp`)
/// makes a `ZONE` on the layer and net of the track the teardrop grows from,
/// with its local clearance 0, the zone minimum thickness (0.0254mm), its pad
/// connection `FULL`, island removal `NEVER`, an invisible border and the fill
/// equal to the outline; `PCB_IO_KICAD_SEXPR::format( const ZONE* )`
/// (`pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr.cpp`) writes a teardrop zone
/// with no uuid and no name, `(attr (teardrop (type padvia)))` for the type, no
/// thermal figures, and the polygon twice: the outline and the filled copper.
/// The invisible border is written as `(hatch none ...)` with the border pitch
/// clamped to its minimum, 0.1mm (`ZONE::SetBorderDisplayStyle` in `zone.cpp`,
/// `ZONE_BORDER_HATCH_MINDIST_MM` in `zones.h`). Its priority is the one
/// `TEARDROP_MANAGER::setTeardropPriorities` hands out: on each copper layer
/// the teardrops by decreasing outline area, the first at `MAGIC_TEARDROP_ZONE_ID`
/// (30000), the next at 30001 and so on, because zones of equal priority on
/// different nets do not clear each other. Equal areas keep the order the
/// teardrops were made in. All of it read from the KiCad master branch on
/// 2026-10-11.
///
/// The figures that are KiCad's own constants stay literals here for the reason
/// the pour's do not: they are not a property of this board and no fab table
/// states them. The solder mask zone KiCad makes beside each copper teardrop
/// (`createTeardropMask`) is not written: the mask over a teardrop is derived
/// from the copper by whoever reads the board, as it is here.
fn write_teardrops(
    world: &mut BoardWorld,
    origin: cypcb_core::Point,
    net_number: &std::collections::HashMap<cypcb_world::NetId, usize>,
    out: &mut String,
) {
    let held: Vec<_> = cypcb_world::teardrop::teardrop_copper(world)
        .into_iter()
        .filter_map(|(_, teardrop, net)| Some((copper_layer(teardrop.layer)?, teardrop, net)))
        .collect();

    // Per layer, the largest first; the sort is stable, so equal areas keep the
    // order `teardrop_copper` gives, which is the order they were made in.
    let mut by_area: Vec<usize> = (0..held.len()).collect();
    by_area.sort_by_key(|&i| std::cmp::Reverse(held[i].1.double_area()));
    let mut next_on: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
    let mut priority = vec![0u32; held.len()];
    for i in by_area {
        // literal: `MAGIC_TEARDROP_ZONE_ID`, where `teardrop.cpp` starts the priorities of each layer
        let next = next_on.entry(held[i].0.clone()).or_insert(30000);
        priority[i] = *next;
        *next += 1;
    }

    for (i, (layer, teardrop, net)) in held.iter().enumerate() {
        let number = net_number.get(net).copied().unwrap_or(0);
        let net_name = world.net_name(*net).unwrap_or_default().to_string();
        let points = teardrop
            .outline
            .iter()
            .map(|p| {
                let (x, y) = on_sheet(origin, p.x, p.y);
                format!("(xy {x} {y})")
            })
            .collect::<Vec<_>>()
            .join(" ");

        let _ = writeln!(out, "  (zone");
        let _ = writeln!(out, "    (net {number})");
        let _ = writeln!(out, "    (net_name \"{}\")", escaped(&net_name));
        let _ = writeln!(out, "    (layer \"{layer}\")");
        // literal: KiCad's own border pitch for a teardrop zone, the minimum `ZONE_BORDER_HATCH_MINDIST_MM`
        let _ = writeln!(out, "    (hatch none 0.1)");
        let _ = writeln!(out, "    (priority {})", priority[i]);
        let _ = writeln!(out, "    (attr (teardrop (type padvia)))");
        let _ = writeln!(out, "    (connect_pads yes (clearance 0))");
        // literal: KiCad's zone minimum thickness, which `createTeardrop` sets and no fab table states
        let _ = writeln!(out, "    (min_thickness 0.0254)");
        let _ = writeln!(out, "    (fill yes (island_removal_mode 1))");
        let _ = writeln!(out, "    (polygon");
        let _ = writeln!(out, "      (pts {points})");
        let _ = writeln!(out, "    )");
        let _ = writeln!(out, "    (filled_polygon");
        let _ = writeln!(out, "      (layer \"{layer}\")");
        let _ = writeln!(out, "      (pts {points})");
        let _ = writeln!(out, "    )");
        let _ = writeln!(out, "  )");
    }
}

/// The `(layer ...)` or `(layers ...)` node of a zone on these copper layers.
fn zone_layers(layers: &[String]) -> String {
    match layers {
        [only] => format!("(layer \"{only}\")"),
        many => {
            let named: Vec<String> = many.iter().map(|layer| format!("\"{layer}\"")).collect();
            format!("(layers {})", named.join(" "))
        }
    }
}

/// The copper layers a zone's mask names, in order from the top.
fn copper_layers_of(mask: u32) -> Vec<String> {
    let mut layers = Vec::new();
    if mask & 0b01 != 0 {
        layers.push("F.Cu".to_string());
    }
    if mask & 0b10 != 0 {
        layers.push("B.Cu".to_string());
    }
    for inner in 0..30u32 {
        if mask & (1 << (2 + inner)) != 0 {
            layers.push(format!("In{}.Cu", inner + 1));
        }
    }
    layers
}

fn write_copper(
    world: &mut BoardWorld,
    origin: cypcb_core::Point,
    net_number: &std::collections::HashMap<cypcb_world::NetId, usize>,
    out: &mut String,
) {
    // The curve comes with the copper. KiCad holds arcs natively - a track arc
    // is `(arc (start ...) (mid ...) (end ...))` - and writing a curve out as
    // the dozen chords it was flattened into hands a KiCad user copper they
    // cannot edit as the one curve it is.
    type CurvedTrace = (Trace, Option<cypcb_world::components::trace::Curve>);
    let traces: Vec<CurvedTrace> = {
        let ecs = world.ecs_mut();
        in_build_order::<(&Trace, Option<&cypcb_world::components::trace::Curve>)>(ecs)
            .into_iter()
            .map(|(trace, curve)| (trace.clone(), curve.copied()))
            .collect()
    };
    for (trace, curve) in traces {
        let Some(layer) = copper_layer(trace.layer) else {
            continue;
        };
        // Copper on no net is `(net 0)`, KiCad's own number for it.
        let net = trace
            .net_id
            .and_then(|id| net_number.get(&id).copied())
            .unwrap_or(0);

        if let Some(curve) = curve {
            if let (Some(first), Some(last)) = (trace.segments.first(), trace.segments.last()) {
                // The mid-point is the one thing this model does not hold, and
                // deriving it is arithmetic about arcs rather than about
                // KiCad, so `cypcb_world::arc` owns it.
                let arc = cypcb_world::arc::Arc {
                    centre: curve.centre,
                    radius: {
                        let dx = (first.start.x.0 - curve.centre.x.0) as f64;
                        let dy = (first.start.y.0 - curve.centre.y.0) as f64;
                        cypcb_core::Nm((dx * dx + dy * dy).sqrt().round() as i64)
                    },
                    start_millideg: {
                        let dx = (first.start.x.0 - curve.centre.x.0) as f64;
                        let dy = (first.start.y.0 - curve.centre.y.0) as f64;
                        (dy.atan2(dx).to_degrees() * 1000.0).round() as i32
                    },
                    sweep_millideg: curve.sweep_millideg,
                };
                let mid = arc.mid();
                let _ = writeln!(
                    out,
                    "  (arc (start {} {}) (mid {} {}) (end {} {}) (width {}) (layer \"{layer}\"){} (net {net}))",
                    on_sheet(origin, first.start.x, first.start.y).0,
                    on_sheet(origin, first.start.x, first.start.y).1,
                    on_sheet(origin, mid.x, mid.y).0,
                    on_sheet(origin, mid.x, mid.y).1,
                    on_sheet(origin, last.end.x, last.end.y).0,
                    on_sheet(origin, last.end.x, last.end.y).1,
                    mm(trace.width),
                    locked_token(trace.locked)
                );
                continue;
            }
        }
        // A width per segment, not per trace. KiCad has always written one
        // `(width ...)` inside each `(segment ...)`, and this wrote the
        // trace's for all of them - so a board that came in with a neck into a
        // pad went out uniform, and the round trip quietly widened copper the
        // designer had made thin on purpose. `width_at` answers the trace's
        // width for every segment that states none, so a board that really is
        // one width end to end is written exactly as before.
        for (index, segment) in trace.segments.iter().enumerate() {
            let _ = writeln!(
                out,
                "  (segment (start {} {}) (end {} {}) (width {}) (layer \"{layer}\"){} (net {net}))",
                on_sheet(origin, segment.start.x, segment.start.y).0,
                on_sheet(origin, segment.start.x, segment.start.y).1,
                on_sheet(origin, segment.end.x, segment.end.y).0,
                on_sheet(origin, segment.end.x, segment.end.y).1,
                mm(trace.width_at(index)),
                locked_token(trace.locked)
            );
        }
    }

    let vias: Vec<Via> = {
        let ecs = world.ecs_mut();
        let mut query = ecs.query::<&Via>();
        query.iter(ecs).cloned().collect()
    };
    for via in vias {
        let (Some(start), Some(end)) = (copper_layer(via.start_layer), copper_layer(via.end_layer))
        else {
            continue;
        };
        let net = via
            .net_id
            .and_then(|id| net_number.get(&id).copied())
            .unwrap_or(0);
        let _ = writeln!(
            out,
            "  (via{} (at {} {}) (size {}) (drill {}) (layers \"{start}\" \"{end}\") (net {net}))",
            locked_token(via.locked),
            on_sheet(origin, via.position.x, via.position.y).0,
            on_sheet(origin, via.position.x, via.position.y).1,
            mm(via.outer_diameter),
            mm(via.drill)
        );
    }
}
