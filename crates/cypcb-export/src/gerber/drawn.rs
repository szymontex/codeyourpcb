//! Copper drawn on a pad, written to the files the board is made from.
//!
//! A KiCad `custom` pad is an anchor with copper drawn on it - a solder
//! jumper's half moon, a land its maker drew. The anchor is flashed like any
//! pad; the drawn copper is written beside it, from the same convex pieces the
//! checker measures, so the copper the fabricator makes is the copper the
//! checker passed. Until 2026-12-23 only the anchor reached the files: a probe
//! board with a 0.3mm anchor and a 3 by 0.4mm bar came out as the anchor
//! alone, on the copper and on the mask, while `kicad-cli` wrote both.
//!
//! A piece is a core grown by a radius. A point is a round flash, a line a
//! round draw, a triangle a region with its edges drawn round when it is
//! grown - which together cover exactly the core grown by the radius.

use crate::apertures::{ApertureManager, ApertureShape};
use crate::coords::{nm_to_gerber, CoordinateFormat};
use cypcb_core::{Nm, Point};
use cypcb_world::footprint::ConvexPiece;

/// Write each piece grown by `grow` past its own radius: nothing for the
/// copper, the pad's mask margin for the mask.
///
/// A grow that leaves a point or a line no width writes nothing for it, and a
/// triangle is written at its core when a margin below zero would shrink it.
pub(crate) fn emit_drawn(
    pieces: &[ConvexPiece],
    grow: Nm,
    apertures: &mut ApertureManager,
    output: &mut String,
    format: &CoordinateFormat,
) {
    for piece in pieces {
        let reach = piece.radius.0 + grow.0;
        let pen = |apertures: &mut ApertureManager, output: &mut String| {
            let dcode = apertures.get_or_create(ApertureShape::Circle {
                diameter: reach * 2,
            });
            output.push_str(&format!("D{dcode}*\n"));
        };
        match piece.core.as_slice() {
            [] => {}
            [only] => {
                if reach > 0 {
                    pen(apertures, output);
                    move_to(*only, "D03", output, format);
                }
            }
            [start, end] => {
                if reach > 0 {
                    pen(apertures, output);
                    move_to(*start, "D02", output, format);
                    move_to(*end, "D01", output, format);
                }
            }
            corners => {
                output.push_str("G36*\n");
                for (index, corner) in corners.iter().chain(corners.first()).enumerate() {
                    move_to(
                        *corner,
                        if index == 0 { "D02" } else { "D01" },
                        output,
                        format,
                    );
                }
                output.push_str("G37*\n");
                if reach > 0 {
                    pen(apertures, output);
                    for (index, corner) in corners.iter().chain(corners.first()).enumerate() {
                        move_to(
                            *corner,
                            if index == 0 { "D02" } else { "D01" },
                            output,
                            format,
                        );
                    }
                }
            }
        }
    }
}

/// The pieces shrunk toward `centre` by `factor`, the way the paste shrinks
/// the anchor's aperture by its ratio.
pub(crate) fn shrunk(pieces: Vec<ConvexPiece>, centre: Point, factor: f64) -> Vec<ConvexPiece> {
    let scale = |from: i64, to: i64| from + ((to - from) as f64 * factor).round() as i64;
    pieces
        .into_iter()
        .map(|piece| ConvexPiece {
            core: piece
                .core
                .iter()
                .map(|at| Point::new(Nm(scale(centre.x.0, at.x.0)), Nm(scale(centre.y.0, at.y.0))))
                .collect(),
            radius: Nm((piece.radius.0 as f64 * factor).round() as i64),
        })
        .collect()
}

fn move_to(at: Point, command: &str, output: &mut String, format: &CoordinateFormat) {
    let x = nm_to_gerber(at.x.0, format);
    let y = nm_to_gerber(at.y.0, format);
    output.push_str(&format!("X{x}Y{y}{command}*\n"));
}
