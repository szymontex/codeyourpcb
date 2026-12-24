//! Soldermask and solderpaste layer export.
//!
//! Soldermask layers define where solder mask is ABSENT (openings for pads).
//! Solderpaste layers define where solder paste should be applied (SMD pads only).

use crate::apertures::{aperture_for_pad, ApertureManager, ApertureShape};
use crate::coords::{nm_to_gerber, CoordinateFormat};
use crate::gerber::copper::ExportError;
use crate::gerber::header::{write_header, GerberFileFunction, Side};
use cypcb_core::Nm;
use cypcb_world::components::{FootprintRef, Position, Rotation};
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::in_build_order;
use cypcb_world::{BoardWorld, Layer};

/// Configuration for mask and paste layer export.
///
/// Controls dimensional adjustments for mask openings and paste stencils.
#[derive(Debug, Clone, Copy)]
pub struct MaskPasteConfig {
    /// Mask expansion: how much larger the mask opening is than the pad.
    /// Typical value: 50,000 nm (0.05mm) for standard manufacturing.
    pub mask_expansion: Nm,

    /// Paste reduction: percentage reduction of paste aperture vs pad size.
    /// Typical value: 0.0 (no reduction) to 0.1 (10% reduction).
    /// 0.0 means paste aperture = pad size.
    pub paste_reduction: f64,
}

impl Default for MaskPasteConfig {
    fn default() -> Self {
        Self {
            mask_expansion: Nm(50_000), // 0.05mm standard expansion
            paste_reduction: 0.0,       // No reduction by default
        }
    }
}

impl MaskPasteConfig {
    /// Create a new configuration with default values.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set mask expansion.
    pub fn with_mask_expansion(mut self, expansion: Nm) -> Self {
        self.mask_expansion = expansion;
        self
    }

    /// Set paste reduction percentage (0.0 to 1.0).
    pub fn with_paste_reduction(mut self, reduction: f64) -> Self {
        self.paste_reduction = reduction;
        self
    }
}

/// Export a soldermask layer to Gerber format.
///
/// Soldermask is the protective coating on the PCB. This export defines
/// the OPENINGS where mask is absent (where pads are exposed for soldering).
///
/// # Arguments
///
/// * `world` - The board world containing all entities
/// * `library` - Footprint library for pad definitions
/// * `side` - Which side to export (Top or Bottom)
/// * `format` - Coordinate format specification
/// * `config` - Mask/paste configuration (for expansion)
///
/// # Returns
///
/// A complete Gerber file as a string, or an error if export fails.
///
/// # Examples
///
/// ```
/// use cypcb_export::gerber::mask::{export_soldermask, MaskPasteConfig};
/// use cypcb_export::gerber::header::Side;
/// use cypcb_world::BoardWorld;
/// use cypcb_world::footprint::FootprintLibrary;
/// use cypcb_export::coords::CoordinateFormat;
/// use cypcb_core::Nm;
///
/// let mut world = BoardWorld::new();
/// world.set_board("test".into(), (Nm::from_mm(100.0), Nm::from_mm(100.0)), 2);
/// let library = FootprintLibrary::new();
/// let format = CoordinateFormat::FORMAT_MM_2_6;
/// let config = MaskPasteConfig::default();
///
/// let gerber = export_soldermask(&mut world, &library, Side::Top, &format, &config, cypcb_export::stamp::Stamp::UNIX_EPOCH).unwrap();
/// assert!(gerber.contains("TF.FileFunction,Soldermask,Top"));
/// assert!(gerber.contains("M02*")); // End of file
/// ```
pub fn export_soldermask(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    side: Side,
    format: &CoordinateFormat,
    config: &MaskPasteConfig,
    stamp: crate::stamp::Stamp,
) -> Result<String, ExportError> {
    let mut output = String::new();
    let mut apertures = ApertureManager::new();

    // Determine layer based on side
    // The pads that ask for an opening: those listing this side's mask, the
    // way KiCad plots it. Choosing by copper opened every pad on the copper,
    // a test pad meant to stay covered and a pad drawn on the copper alone
    // with them.
    let layer = match side {
        Side::Top => Layer::TopMask,
        Side::Bottom => Layer::BottomMask,
    };

    let function = GerberFileFunction::Soldermask(side);
    // The board's own margin, where it states one, over the fabricator's: a
    // KiCad board says `pad_to_mask_clearance 0` and was drawn that way.
    let config = &config.with_mask_expansion(world.mask_margin().unwrap_or(config.mask_expansion));
    // The design's own name, the same one the silkscreen and outline files
    // carry. This read the board's size and threw it away for a literal, so a
    // fabricator matching files by project name saw two projects in one
    // directory.
    let board_name = world.board_name().unwrap_or("board");
    let total_layers = world.board_info().map(|(_, ls)| ls.count).unwrap_or(2);

    // Write header
    output.push_str(&write_header(
        &function,
        board_name,
        format,
        total_layers,
        stamp,
    ));

    // Collect drawing commands
    let mut drawing_commands = String::new();

    // Set polarity to dark (exposed areas are positive)
    drawing_commands.push_str("%LPD*%\n");

    // Export mask openings (pads with expansion)
    export_mask_openings(
        world,
        library,
        layer,
        &mut apertures,
        &mut drawing_commands,
        format,
        config,
    )?;

    // Emit aperture definitions
    output.push_str(&apertures.to_definitions(format));

    // Emit drawing commands
    output.push_str(&drawing_commands);

    // End of file
    output.push_str("M02*\n");

    Ok(output)
}

/// Export a solderpaste layer to Gerber format.
///
/// Solderpaste (solder stencil) defines where solder paste is applied.
/// Only SMD pads receive paste (THT pads are excluded).
///
/// # Arguments
///
/// * `world` - The board world containing all entities
/// * `library` - Footprint library for pad definitions
/// * `side` - Which side to export (Top or Bottom)
/// * `format` - Coordinate format specification
/// * `config` - Mask/paste configuration (for paste reduction)
///
/// # Returns
///
/// A complete Gerber file as a string, or an error if export fails.
///
/// # Examples
///
/// ```
/// use cypcb_export::gerber::mask::{export_solderpaste, MaskPasteConfig};
/// use cypcb_export::gerber::header::Side;
/// use cypcb_world::BoardWorld;
/// use cypcb_world::footprint::FootprintLibrary;
/// use cypcb_export::coords::CoordinateFormat;
/// use cypcb_core::Nm;
///
/// let mut world = BoardWorld::new();
/// world.set_board("test".into(), (Nm::from_mm(100.0), Nm::from_mm(100.0)), 2);
/// let library = FootprintLibrary::new();
/// let format = CoordinateFormat::FORMAT_MM_2_6;
/// let config = MaskPasteConfig::default();
///
/// let gerber = export_solderpaste(&mut world, &library, Side::Top, &format, &config, cypcb_export::stamp::Stamp::UNIX_EPOCH).unwrap();
/// assert!(gerber.contains("TF.FileFunction,Paste,Top"));
/// assert!(gerber.contains("M02*")); // End of file
/// ```
pub fn export_solderpaste(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    side: Side,
    format: &CoordinateFormat,
    config: &MaskPasteConfig,
    stamp: crate::stamp::Stamp,
) -> Result<String, ExportError> {
    let mut output = String::new();
    let mut apertures = ApertureManager::new();

    // Determine layer based on side
    // The pads that ask for paste: those listing this side's paste, the way
    // KiCad plots it. Choosing by copper printed paste on every surface pad,
    // a solder jumper meant to be bridged by hand among them.
    let layer = match side {
        Side::Top => Layer::TopPaste,
        Side::Bottom => Layer::BottomPaste,
    };

    let function = GerberFileFunction::Solderpaste(side);
    // The design's own name, the same one the silkscreen and outline files
    // carry. This read the board's size and threw it away for a literal, so a
    // fabricator matching files by project name saw two projects in one
    // directory.
    let board_name = world.board_name().unwrap_or("board");
    let total_layers = world.board_info().map(|(_, ls)| ls.count).unwrap_or(2);

    // Write header
    output.push_str(&write_header(
        &function,
        board_name,
        format,
        total_layers,
        stamp,
    ));

    // Collect drawing commands
    let mut drawing_commands = String::new();

    // Set polarity to dark (paste areas are positive)
    drawing_commands.push_str("%LPD*%\n");

    // Export paste stencil openings (SMD pads only, with reduction)
    export_paste_openings(
        world,
        library,
        layer,
        &mut apertures,
        &mut drawing_commands,
        format,
        config,
    )?;

    // Emit aperture definitions
    output.push_str(&apertures.to_definitions(format));

    // Emit drawing commands
    output.push_str(&drawing_commands);

    // End of file
    output.push_str("M02*\n");

    Ok(output)
}

/// Export mask openings (pads with expansion).
fn export_mask_openings(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    layer: Layer,
    apertures: &mut ApertureManager,
    output: &mut String,
    format: &CoordinateFormat,
    config: &MaskPasteConfig,
) -> Result<(), ExportError> {
    // Query all components with position and footprint
    for (position, footprint_ref, rotation) in
        in_build_order::<(&Position, &FootprintRef, &Rotation)>(world.ecs_mut())
    {
        // Look up footprint in library
        let footprint = library
            .get(&footprint_ref.0)
            .ok_or_else(|| ExportError::FootprintNotFound(footprint_ref.0.clone()))?;

        // Iterate over pads
        for pad in &footprint.pads {
            // Check if pad is on this layer
            if !pad.layers.contains(&layer) {
                continue;
            }

            // The pad turned with its part - where it lands and the aperture it
            // is flashed with, from the one place a pad is turned.
            let outline = pad.outline(position.0, *rotation);
            let abs_pos = outline.centre;
            let base_shape = aperture_for_pad(&outline);

            // How far the opening runs past the copper. The board's figure
            // comes from the fabricator's table and covers every pad on it;
            // a pad that states its own is a pad whose part needs one, and
            // KiCad writes that per pad - `(solder_mask_margin 0.1016)` on a
            // through-hole connector, so the mask does not creep onto copper
            // a hand-soldered joint has to wet. Read since 2026-08-31 and
            // dropped before it, which meant those pads were made with the
            // board's figure instead of the one their footprint asked for.
            //
            // A pad's own margin is for its copper. An unplated hole is read
            // with no copper whether the file lists it on `*.Mask` alone or
            // on `*.Cu` too, and kicad-cli 10.0.6 opens the two differently
            // (measured 2026-12-23: the first at its own size whatever its
            // margin or the board's says, the second grown by both), so a
            // hole keeps the board's figure, as it had before the margin was
            // read.
            let expansion = match pad.mask_margin {
                Some(margin) if pad.copper_mask() != 0 => margin,
                _ => config.mask_expansion,
            };
            let expanded_shape = apply_expansion(base_shape, expansion);

            let dcode = apertures.get_or_create(expanded_shape);

            // Select aperture
            output.push_str(&format!("D{}*\n", dcode));

            // Flash opening at position
            let x = nm_to_gerber(abs_pos.x.0, format);
            let y = nm_to_gerber(abs_pos.y.0, format);
            output.push_str(&format!("X{}Y{}D03*\n", x, y));

            // The copper drawn on a custom pad opens by the same margin.
            let drawn = pad.placed_drawn_parts(position.0, rotation.to_degrees());
            crate::gerber::drawn::emit_drawn(&drawn, expansion, apertures, output, format);
        }
    }

    Ok(())
}

/// Export paste stencil openings (SMD pads only, with reduction).
fn export_paste_openings(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    layer: Layer,
    apertures: &mut ApertureManager,
    output: &mut String,
    format: &CoordinateFormat,
    config: &MaskPasteConfig,
) -> Result<(), ExportError> {
    let board_paste = world.paste_margin();
    // Query all components with position and footprint
    for (position, footprint_ref, rotation) in
        in_build_order::<(&Position, &FootprintRef, &Rotation)>(world.ecs_mut())
    {
        // Look up footprint in library
        let footprint = library
            .get(&footprint_ref.0)
            .ok_or_else(|| ExportError::FootprintNotFound(footprint_ref.0.clone()))?;

        // Iterate over pads
        for pad in &footprint.pads {
            // Check if pad is on this layer
            if !pad.layers.contains(&layer) {
                continue;
            }

            // A drilled pad that lists paste is printed too, as KiCad plots
            // it: paste in the hole is what such a pad asks for. Measured
            // 2026-12-23 with kicad-cli 10.0.6 on a through-hole pad listing
            // `*.Paste`: a flash on both paste files.

            // The pad turned with its part - where it lands and the aperture it
            // is flashed with, from the one place a pad is turned.
            let outline = pad.outline(position.0, *rotation);
            let abs_pos = outline.centre;
            let base_shape = aperture_for_pad(&outline);

            // What the pad, its part or the board states decides the opening;
            // the fabricator's reduction stands only where none of them says
            // anything. An opening that comes to nothing is left out, as
            // `kicad-cli` leaves it. A pad with paste and no copper is a
            // stencil window drawn at the size it is meant to print, and
            // `kicad-cli` 10.0.6 opens it at that size whatever the pad, its
            // part or the board states.
            let paste = if pad.copper_mask() == 0 {
                cypcb_world::components::PasteMargin::default()
            } else {
                pad.paste.or(board_paste)
            };
            let reduced_shape = if paste.is_stated() {
                match apply_paste(base_shape, paste) {
                    Some(shape) => shape,
                    None => continue,
                }
            } else {
                apply_reduction(base_shape, config.paste_reduction)
            };

            let dcode = apertures.get_or_create(reduced_shape);

            // Select aperture
            output.push_str(&format!("D{}*\n", dcode));

            // Flash paste opening at position
            let x = nm_to_gerber(abs_pos.x.0, format);
            let y = nm_to_gerber(abs_pos.y.0, format);
            output.push_str(&format!("X{}Y{}D03*\n", x, y));

            // The copper drawn on a custom pad is printed with it, shrunk
            // toward the pad's middle by the ratio its anchor is.
            let drawn = pad.placed_drawn_parts(position.0, rotation.to_degrees());
            let drawn =
                crate::gerber::drawn::shrunk(drawn, abs_pos, 1.0 - config.paste_reduction.max(0.0));
            crate::gerber::drawn::emit_drawn(&drawn, Nm(0), apertures, output, format);
        }
    }

    Ok(())
}

/// Apply expansion to an aperture shape (for mask openings).
fn apply_expansion(shape: ApertureShape, expansion: Nm) -> ApertureShape {
    match shape {
        ApertureShape::Circle { diameter } => ApertureShape::Circle {
            diameter: diameter + (expansion.0 * 2), // Add to diameter (both sides)
        },
        ApertureShape::Rectangle { width, height } => ApertureShape::Rectangle {
            width: width + (expansion.0 * 2),
            height: height + (expansion.0 * 2),
        },
        ApertureShape::Oblong { width, height } => ApertureShape::Oblong {
            width: width + (expansion.0 * 2),
            height: height + (expansion.0 * 2),
        },
        ApertureShape::RoundRect {
            width,
            height,
            corner_ratio,
        } => ApertureShape::RoundRect {
            width: width + (expansion.0 * 2),
            height: height + (expansion.0 * 2),
            corner_ratio,
        },
        // The opening runs past the copper on every side, so a shape stood at
        // an angle keeps its angle and grows both sides.
        ApertureShape::TurnedRect {
            width,
            height,
            millideg,
        } => ApertureShape::TurnedRect {
            width: width + (expansion.0 * 2),
            height: height + (expansion.0 * 2),
            millideg,
        },
        ApertureShape::TurnedRoundRect {
            width,
            height,
            corner_ratio,
            millideg,
        } => ApertureShape::TurnedRoundRect {
            width: width + (expansion.0 * 2),
            height: height + (expansion.0 * 2),
            corner_ratio,
            millideg,
        },
        ApertureShape::TurnedOblong {
            width,
            height,
            millideg,
        } => ApertureShape::TurnedOblong {
            width: width + (expansion.0 * 2),
            height: height + (expansion.0 * 2),
            millideg,
        },
    }
}

/// The paste opening a pad stating `paste` asks for: each side grows by twice
/// what [`PasteMargin::grow`] gives for it, the pad's own sides whatever way it
/// is turned. `None` when a side comes to nothing.
///
/// [`PasteMargin::grow`]: cypcb_world::components::PasteMargin::grow
fn apply_paste(
    shape: ApertureShape,
    paste: cypcb_world::components::PasteMargin,
) -> Option<ApertureShape> {
    let side = |length: i64| {
        let grown = length + 2 * paste.grow(Nm(length)).0;
        (grown > 0).then_some(grown)
    };
    Some(match shape {
        ApertureShape::Circle { diameter } => ApertureShape::Circle {
            diameter: side(diameter)?,
        },
        ApertureShape::Rectangle { width, height } => ApertureShape::Rectangle {
            width: side(width)?,
            height: side(height)?,
        },
        ApertureShape::Oblong { width, height } => ApertureShape::Oblong {
            width: side(width)?,
            height: side(height)?,
        },
        ApertureShape::RoundRect {
            width,
            height,
            corner_ratio,
        } => ApertureShape::RoundRect {
            width: side(width)?,
            height: side(height)?,
            corner_ratio,
        },
        ApertureShape::TurnedRect {
            width,
            height,
            millideg,
        } => ApertureShape::TurnedRect {
            width: side(width)?,
            height: side(height)?,
            millideg,
        },
        ApertureShape::TurnedRoundRect {
            width,
            height,
            corner_ratio,
            millideg,
        } => ApertureShape::TurnedRoundRect {
            width: side(width)?,
            height: side(height)?,
            corner_ratio,
            millideg,
        },
        ApertureShape::TurnedOblong {
            width,
            height,
            millideg,
        } => ApertureShape::TurnedOblong {
            width: side(width)?,
            height: side(height)?,
            millideg,
        },
    })
}

/// Apply reduction to an aperture shape (for paste stencils).
fn apply_reduction(shape: ApertureShape, reduction: f64) -> ApertureShape {
    if reduction <= 0.0 {
        // No reduction, return original shape
        return shape;
    }

    let factor = 1.0 - reduction; // e.g., 0.1 reduction = 0.9 factor

    match shape {
        ApertureShape::Circle { diameter } => ApertureShape::Circle {
            diameter: ((diameter as f64) * factor) as i64,
        },
        ApertureShape::Rectangle { width, height } => ApertureShape::Rectangle {
            width: ((width as f64) * factor) as i64,
            height: ((height as f64) * factor) as i64,
        },
        ApertureShape::Oblong { width, height } => ApertureShape::Oblong {
            width: ((width as f64) * factor) as i64,
            height: ((height as f64) * factor) as i64,
        },
        ApertureShape::RoundRect {
            width,
            height,
            corner_ratio,
        } => ApertureShape::RoundRect {
            width: ((width as f64) * factor) as i64,
            height: ((height as f64) * factor) as i64,
            corner_ratio,
        },
        // Both sides shrink by the same proportion and the angle stands.
        ApertureShape::TurnedRect {
            width,
            height,
            millideg,
        } => ApertureShape::TurnedRect {
            width: ((width as f64) * factor) as i64,
            height: ((height as f64) * factor) as i64,
            millideg,
        },
        ApertureShape::TurnedRoundRect {
            width,
            height,
            corner_ratio,
            millideg,
        } => ApertureShape::TurnedRoundRect {
            width: ((width as f64) * factor) as i64,
            height: ((height as f64) * factor) as i64,
            corner_ratio,
            millideg,
        },
        ApertureShape::TurnedOblong {
            width,
            height,
            millideg,
        } => ApertureShape::TurnedOblong {
            width: ((width as f64) * factor) as i64,
            height: ((height as f64) * factor) as i64,
            millideg,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cypcb_core::{Point, Rect};
    use cypcb_world::components::PadShape;
    use cypcb_world::footprint::{Footprint, PadDef};
    use cypcb_world::{NetConnections, RefDes, Value};

    #[test]
    fn test_export_empty_soldermask() {
        let mut world = BoardWorld::new();
        world.set_board("test".into(), (Nm::from_mm(100.0), Nm::from_mm(80.0)), 2);
        let library = FootprintLibrary::new();
        let format = CoordinateFormat::FORMAT_MM_2_6;
        let config = MaskPasteConfig::default();

        let result = export_soldermask(
            &mut world,
            &library,
            Side::Top,
            &format,
            &config,
            crate::stamp::Stamp::UNIX_EPOCH,
        );
        assert!(result.is_ok());

        let gerber = result.unwrap();
        assert!(gerber.contains("TF.FileFunction,Soldermask,Top"));
        assert!(gerber.contains("%LPD*%")); // Dark polarity
        assert!(gerber.contains("M02*"));
    }

    #[test]
    fn test_export_empty_solderpaste() {
        let mut world = BoardWorld::new();
        world.set_board("test".into(), (Nm::from_mm(100.0), Nm::from_mm(80.0)), 2);
        let library = FootprintLibrary::new();
        let format = CoordinateFormat::FORMAT_MM_2_6;
        let config = MaskPasteConfig::default();

        let result = export_solderpaste(
            &mut world,
            &library,
            Side::Top,
            &format,
            &config,
            crate::stamp::Stamp::UNIX_EPOCH,
        );
        assert!(result.is_ok());

        let gerber = result.unwrap();
        assert!(gerber.contains("TF.FileFunction,Paste,Top"));
        assert!(gerber.contains("M02*"));
    }

    #[test]
    fn test_export_soldermask_with_pad() {
        let mut world = BoardWorld::new();
        world.set_board("test".into(), (Nm::from_mm(100.0), Nm::from_mm(80.0)), 2);

        // Create a footprint with one SMD pad
        let mut library = FootprintLibrary::new();
        let footprint = Footprint {
            placement_origin: None,
            name: "test_fp".into(),
            description: "Test footprint".into(),
            bounds: Rect::new(Point::ORIGIN, Point::ORIGIN),
            courtyard: Rect::new(Point::ORIGIN, Point::ORIGIN),
            silk: Vec::new(),
            pads: vec![PadDef {
                hole_offset: None,
                number: "1".into(),
                shape: PadShape::Circle,
                position: Point::ORIGIN,
                size: (Nm::from_mm(1.0), Nm::from_mm(1.0)),
                drill: None, // SMD pad
                slot: None,
                layers: vec![Layer::TopCopper, Layer::TopMask],
                mask_margin: None,
                paste: Default::default(),
                clearance: None,
                drawn: Vec::new(),
                rotation: Rotation::ZERO,
            }],
        }
        .with_courtyard_holding_its_pads();
        library.register(footprint);

        // Spawn component
        world.spawn_component(
            RefDes::new("R1"),
            Value::new("10k"),
            Position::from_mm(10.0, 20.0),
            Rotation::ZERO,
            FootprintRef::new("test_fp"),
            NetConnections::new(),
        );

        let format = CoordinateFormat::FORMAT_MM_2_6;
        let config = MaskPasteConfig::default(); // 0.05mm expansion

        let result = export_soldermask(
            &mut world,
            &library,
            Side::Top,
            &format,
            &config,
            crate::stamp::Stamp::UNIX_EPOCH,
        );
        assert!(result.is_ok());

        let gerber = result.unwrap();
        // Should have aperture (expanded from 1.0mm to 1.1mm)
        assert!(gerber.contains("%ADD"));
        assert!(gerber.contains("D03")); // Flash command
        assert!(gerber.contains("1.100000")); // Expanded diameter
    }

    #[test]
    fn test_export_solderpaste_excludes_tht() {
        let mut world = BoardWorld::new();
        world.set_board("test".into(), (Nm::from_mm(100.0), Nm::from_mm(80.0)), 2);

        // Create a footprint with THT pad
        let mut library = FootprintLibrary::new();
        let footprint = Footprint {
            placement_origin: None,
            name: "test_fp".into(),
            description: "Test footprint".into(),
            bounds: Rect::new(Point::ORIGIN, Point::ORIGIN),
            courtyard: Rect::new(Point::ORIGIN, Point::ORIGIN),
            silk: Vec::new(),
            pads: vec![PadDef {
                hole_offset: None,
                number: "1".into(),
                shape: PadShape::Circle,
                position: Point::ORIGIN,
                size: (Nm::from_mm(1.0), Nm::from_mm(1.0)),
                drill: Some(Nm::from_mm(0.6)), // THT pad with drill
                slot: None,
                layers: vec![Layer::TopCopper],
                mask_margin: None,
                paste: Default::default(),
                clearance: None,
                drawn: Vec::new(),
                rotation: Rotation::ZERO,
            }],
        }
        .with_courtyard_holding_its_pads();
        library.register(footprint);

        // Spawn component
        world.spawn_component(
            RefDes::new("R1"),
            Value::new("10k"),
            Position::from_mm(10.0, 20.0),
            Rotation::ZERO,
            FootprintRef::new("test_fp"),
            NetConnections::new(),
        );

        let format = CoordinateFormat::FORMAT_MM_2_6;
        let config = MaskPasteConfig::default();

        let result = export_solderpaste(
            &mut world,
            &library,
            Side::Top,
            &format,
            &config,
            crate::stamp::Stamp::UNIX_EPOCH,
        );
        assert!(result.is_ok());

        let gerber = result.unwrap();
        // Should have header but NO apertures (THT pad excluded)
        assert!(!gerber.contains("%ADD"));
        assert!(!gerber.contains("D03"));
    }

    #[test]
    fn test_mask_paste_config_defaults() {
        let config = MaskPasteConfig::default();
        assert_eq!(config.mask_expansion, Nm(50_000)); // 0.05mm
        assert_eq!(config.paste_reduction, 0.0);
    }

    #[test]
    fn test_mask_paste_config_builders() {
        let config = MaskPasteConfig::new()
            .with_mask_expansion(Nm(100_000))
            .with_paste_reduction(0.1);

        assert_eq!(config.mask_expansion, Nm(100_000));
        assert_eq!(config.paste_reduction, 0.1);
    }

    #[test]
    fn test_apply_expansion() {
        let shape = ApertureShape::Circle {
            diameter: 1_000_000, // 1mm
        };
        let expanded = apply_expansion(shape, Nm(50_000)); // +0.05mm on each side

        assert_eq!(
            expanded,
            ApertureShape::Circle {
                diameter: 1_100_000, // 1.1mm
            }
        );
    }

    #[test]
    fn test_apply_reduction() {
        let shape = ApertureShape::Rectangle {
            width: 1_000_000, // 1mm
            height: 500_000,  // 0.5mm
        };
        let reduced = apply_reduction(shape, 0.1); // 10% reduction = 90% of original

        assert_eq!(
            reduced,
            ApertureShape::Rectangle {
                width: 900_000,  // 0.9mm
                height: 450_000, // 0.45mm
            }
        );
    }

    #[test]
    fn test_apply_reduction_zero() {
        let shape = ApertureShape::Circle {
            diameter: 1_000_000,
        };
        let reduced = apply_reduction(shape.clone(), 0.0);

        assert_eq!(reduced, shape); // No change
    }
}
