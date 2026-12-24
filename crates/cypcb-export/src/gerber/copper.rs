//! Copper layer Gerber export.
//!
//! Exports copper layers (Top, Bottom, Inner) with pads, traces, and vias.
//! Uses flash commands (D03) for pads and vias, draw commands (D01) for traces.

use crate::apertures::{aperture_for_pad, ApertureManager, ApertureShape};
use crate::coords::{nm_to_gerber, CoordinateFormat};
use crate::gerber::header::{write_header, CopperSide, GerberFileFunction};
use cypcb_core::{Nm, Point};
use cypcb_world::components::trace::{Trace, Via};
use cypcb_world::components::{place_pad, FootprintRef, Position, Rotation};
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::in_build_order;
use cypcb_world::teardrop::teardrop_copper;
use cypcb_world::{BoardWorld, Layer};

/// Export error types.
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("Footprint not found in library: {0}")]
    FootprintNotFound(String),
}

/// Export a copper layer to Gerber format.
///
/// Generates a complete Gerber file for the specified copper layer,
/// including pads, traces, and vias.
///
/// # Arguments
///
/// * `world` - The board world containing all entities
/// * `library` - Footprint library for pad definitions
/// * `layer` - Which copper layer to export (TopCopper, BottomCopper, Inner)
/// * `format` - Coordinate format specification
///
/// # Returns
///
/// A complete Gerber file as a string, or an error if export fails.
///
/// # Examples
///
/// ```
/// use cypcb_export::gerber::copper::export_copper_layer;
/// use cypcb_world::{BoardWorld, Layer};
/// use cypcb_world::footprint::FootprintLibrary;
/// use cypcb_export::coords::CoordinateFormat;
/// use cypcb_core::Nm;
///
/// let mut world = BoardWorld::new();
/// world.set_board("test".into(), (Nm::from_mm(100.0), Nm::from_mm(100.0)), 2);
/// let library = FootprintLibrary::new();
/// let format = CoordinateFormat::FORMAT_MM_2_6;
///
/// let gerber = export_copper_layer(&mut world, &library, Layer::TopCopper, &format, cypcb_export::stamp::Stamp::UNIX_EPOCH).unwrap();
/// assert!(gerber.contains("TF.FileFunction,Copper,L1,Top"));
/// assert!(gerber.contains("M02*")); // End of file
/// ```
pub fn export_copper_layer(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    layer: Layer,
    format: &CoordinateFormat,
    stamp: crate::stamp::Stamp,
) -> Result<String, ExportError> {
    // The clearance a pour keeps from foreign copper is the fab's, and this
    // crate does not know the fab. `ExportJob` does, and passes it through
    // `export_copper_layer_with`; this default is what a caller gets who has
    // not said - deliberately generous, because a pour that keeps too much
    // distance is a smaller board and one that keeps too little is a short.
    export_copper_layer_with(
        world,
        library,
        layer,
        format,
        &crate::pour::PourOptions::default(),
        stamp,
    )
}

/// Export a copper layer, filling any pour on it to `pour_clearance`.
///
/// See [`export_copper_layer`] for the shape of the output. The clearance is
/// separate because it comes from the fabrication rules, which this crate does
/// not carry.
pub fn export_copper_layer_with(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    layer: Layer,
    format: &CoordinateFormat,
    pour: &crate::pour::PourOptions,
    stamp: crate::stamp::Stamp,
) -> Result<String, ExportError> {
    // Only copper layers are supported
    assert!(layer.is_copper(), "Layer must be a copper layer");

    let mut output = String::new();
    let mut apertures = ApertureManager::new();

    // Determine file function based on layer
    let board_layers = world.board_info().map(|(_, ls)| ls.count).unwrap_or(2);
    let copper_side = match layer {
        Layer::TopCopper => CopperSide::Top,
        Layer::BottomCopper => CopperSide::Bottom,
        Layer::Inner(n) => CopperSide::Inner(n),
        _ => unreachable!("Non-copper layer passed to export_copper_layer"),
    };
    // One place decides which Gerber layer this is, shared with the drill
    // files, because two copies of that arithmetic is how the first inner
    // layer came to claim L1 alongside the top copper.
    let layer_num = Some(crate::gerber::header::copper_layer_number(
        layer,
        board_layers,
    ));

    let function = GerberFileFunction::Copper(copper_side, layer_num);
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

    // Collect all drawing commands (will be emitted after aperture definitions)
    let mut drawing_commands = String::new();

    // Export pads
    export_pads(
        world,
        library,
        layer,
        &mut apertures,
        &mut drawing_commands,
        format,
    )?;

    // Export traces
    export_traces(world, layer, &mut apertures, &mut drawing_commands, format);

    // Export vias (if they span this layer)
    export_vias(world, layer, &mut apertures, &mut drawing_commands, format);

    // The fillets where tracks meet pads, before the pour, so a pour still
    // cuts its clearance around them the way it does around a track. They are
    // in the board as copper when the board asks for them.
    export_teardrops(world, layer, &mut drawing_commands, format);

    // Words in copper, drawn as strokes like a track.
    export_copper_letters(world, layer, &mut apertures, &mut drawing_commands, format);

    // Fill any copper pour on this layer, last, so the regions are cut around
    // copper that is already placed.
    export_pours(world, library, layer, pour, &mut drawing_commands, format);

    // Emit aperture definitions
    output.push_str(&apertures.to_definitions(format));

    // Emit drawing commands
    output.push_str(&drawing_commands);

    // End of file
    output.push_str("M02*\n");

    Ok(output)
}

/// Export pads on the specified layer.
fn export_pads(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    layer: Layer,
    apertures: &mut ApertureManager,
    output: &mut String,
    format: &CoordinateFormat,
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
            if !pad.is_on(layer) {
                continue;
            }

            // The pad turned with its part - where it lands and the aperture it
            // is flashed with, from the one place a pad is turned.
            let outline = pad.outline(position.0, *rotation);
            let abs_pos = outline.centre;
            let aperture_shape = aperture_for_pad(&outline);
            let dcode = apertures.get_or_create(aperture_shape);

            // Select aperture
            output.push_str(&format!("D{}*\n", dcode));

            // Flash pad at position
            let x = nm_to_gerber(abs_pos.x.0, format);
            let y = nm_to_gerber(abs_pos.y.0, format);
            output.push_str(&format!("X{}Y{}D03*\n", x, y));

            // The copper drawn on a custom pad, beside its anchor.
            let drawn = pad.placed_drawn_parts(position.0, rotation.to_degrees());
            crate::gerber::drawn::emit_drawn(&drawn, Nm(0), apertures, output, format);
        }
    }

    Ok(())
}

/// Export traces on the specified layer.
fn export_traces(
    world: &mut BoardWorld,
    layer: Layer,
    apertures: &mut ApertureManager,
    output: &mut String,
    format: &CoordinateFormat,
) {
    // Query all traces on this layer
    for trace in in_build_order::<&Trace>(world.ecs_mut()) {
        // Skip traces on other layers
        if trace.layer != layer {
            continue;
        }

        // Skip empty traces
        if trace.segments.is_empty() {
            continue;
        }

        // Move to start of first segment
        // Lift the pen wherever the segments stop joining.
        //
        // A `Trace` holds every segment a net has on this layer, and a net with
        // three or more pads branches: the list is several chains, not one.
        // Moving once and drawing through all of them etches a straight line
        // from the end of one branch to the start of the next - copper nobody
        // routed, across whatever lies between. The DSL writer had the same
        // defect; this is the copy that reaches the board house.
        //
        // And change the aperture wherever the width does. Until 2026-12-19
        // the trace's own width was selected once and every segment drawn
        // with it, so a neck reached the fabricator at full width and a KiCad
        // net at the width of its first segment.
        let mut pen: Option<cypcb_core::Point> = None;
        let mut aperture: Option<cypcb_core::Nm> = None;
        for (segment, width) in trace.strokes() {
            if aperture != Some(width) {
                let dcode = apertures.get_or_create(ApertureShape::Circle { diameter: width.0 });
                output.push_str(&format!("D{dcode}*\n"));
                aperture = Some(width);
                pen = None;
            }
            if pen != Some(segment.start) {
                let x = nm_to_gerber(segment.start.x.0, format);
                let y = nm_to_gerber(segment.start.y.0, format);
                output.push_str(&format!("X{}Y{}D02*\n", x, y)); // D02 = move
            }
            let end = segment.end;
            let x = nm_to_gerber(end.x.0, format);
            let y = nm_to_gerber(end.y.0, format);
            output.push_str(&format!("X{}Y{}D01*\n", x, y)); // D01 = draw
            pen = Some(end);
        }
    }
}

/// Draw the copper letters of this layer, a stroke at a time.
///
/// A word on a copper layer is etched like a track. Until this was written a
/// KiCad board's copper legend never reached its copper file, and `kicad-cli`
/// draws every one of them.
fn export_copper_letters(
    world: &mut BoardWorld,
    layer: Layer,
    apertures: &mut ApertureManager,
    output: &mut String,
    format: &CoordinateFormat,
) {
    let mut pen: Option<cypcb_core::Point> = None;
    let mut aperture: Option<cypcb_core::Nm> = None;
    for (start, end, width) in cypcb_world::silk_text::copper_letters(world, layer) {
        if aperture != Some(width) {
            let dcode = apertures.get_or_create(ApertureShape::Circle { diameter: width.0 });
            output.push_str(&format!("D{dcode}*\n"));
            aperture = Some(width);
            pen = None;
        }
        if pen != Some(start) {
            let x = nm_to_gerber(start.x.0, format);
            let y = nm_to_gerber(start.y.0, format);
            output.push_str(&format!("X{}Y{}D02*\n", x, y));
        }
        let x = nm_to_gerber(end.x.0, format);
        let y = nm_to_gerber(end.y.0, format);
        output.push_str(&format!("X{}Y{}D01*\n", x, y));
        pen = Some(end);
    }
}

/// Export vias that span the specified layer.
fn export_vias(
    world: &mut BoardWorld,
    layer: Layer,
    apertures: &mut ApertureManager,
    output: &mut String,
    format: &CoordinateFormat,
) {
    // Query all vias
    for via in in_build_order::<&Via>(world.ecs_mut()) {
        // The same answer the checks get, so the file carries the copper
        // they measured.
        if via.copper_mask() & layer.to_copper_mask() == 0 {
            continue;
        }

        // Get or create circular aperture for via outer diameter
        let aperture_shape = ApertureShape::Circle {
            diameter: via.outer_diameter.0,
        };
        let dcode = apertures.get_or_create(aperture_shape);

        // Select aperture
        output.push_str(&format!("D{}*\n", dcode));

        // Flash via at position
        let x = nm_to_gerber(via.position.x.0, format);
        let y = nm_to_gerber(via.position.y.0, format);
        output.push_str(&format!("X{}Y{}D03*\n", x, y));
    }
}

/// Where a pad sits on the board, from the rotation an export carries.
///
/// The exporters hold rotation in millidegrees while the model's own helper
/// takes a [`Rotation`], so this is the one line between them. The arithmetic
/// itself lives in `cypcb-world` beside the pads it places - there used to be
/// five copies of it, and two disagreed about rounding.
pub(crate) fn place_pad_millideg(
    component_pos: Point,
    pad_offset: Point,
    rotation_millideg: i32,
) -> Point {
    place_pad(component_pos, pad_offset, Rotation(rotation_millideg))
}

/// Fill every copper pour on this layer, as Gerber regions.
///
/// The geometry is [`cypcb_world::copper::fill_zone`], shared with the viewer
/// so the screen shows the copper the fabricator gets.
fn export_pours(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    layer: Layer,
    options: &crate::pour::PourOptions,
    output: &mut String,
    format: &CoordinateFormat,
) {
    use cypcb_world::components::zone::ZoneKind;

    let mask = layer.to_copper_mask();
    let zones: Vec<_> = world
        .zones()
        .into_iter()
        .filter(|(_, zone)| zone.kind == ZoneKind::CopperPour && zone.layer_mask & mask != 0)
        .collect();

    for (entity, zone) in zones {
        // A hatched pour is a mesh rather than a sheet, and the Gerber carries
        // what the board gets.
        let hatch = world
            .ecs()
            .get::<cypcb_world::components::Hatch>(entity)
            .copied();
        let filled = cypcb_world::copper::fill_pour(
            world,
            library,
            layer,
            entity,
            (&zone, None, hatch),
            options,
        );
        for piece in filled.all() {
            emit_region(*piece, output, format);
        }
        // A pour a rule area cuts at a slant comes back as convex pieces.
        for shape in filled.all_shapes() {
            emit_polygon(shape, output, format);
        }
    }

    // The pours drawn as a polygon, as the convex pieces the filler laid down.
    for (entity, zone, outline) in cypcb_world::copper::outlined_pours(world, layer) {
        let filled = cypcb_world::copper::fill_pour(
            world,
            library,
            layer,
            entity,
            (&zone, Some(&outline), None),
            options,
        );
        for shape in filled.all_shapes() {
            emit_polygon(shape, output, format);
        }
    }
}

/// Draw the teardrops of this layer, as the board holds them.
///
/// Item 1 of the KiCad parity audit: a track meeting a pad at a right angle
/// tears away there when the board is drilled or flexed. A teardrop is copper in
/// the board like a track or a via - [`BoardWorld::rebuild_teardrops`] makes it,
/// once, from the ratios the board states - and this writes each as a region,
/// in the order the board holds them.
fn export_teardrops(
    world: &mut BoardWorld,
    layer: Layer,
    output: &mut String,
    format: &CoordinateFormat,
) {
    for (_, copper, _) in teardrop_copper(world) {
        if copper.layer == layer {
            emit_polygon(&copper.outline, output, format);
        }
    }
}

/// Emit one closed polygon as a Gerber region.
fn emit_polygon(points: &[cypcb_core::Point], output: &mut String, format: &CoordinateFormat) {
    if points.len() < 3 {
        return;
    }
    output.push_str("G36*\n");
    for (index, point) in points.iter().chain(points.first()).enumerate() {
        let gx = nm_to_gerber(point.x.0, format);
        let gy = nm_to_gerber(point.y.0, format);
        let command = if index == 0 { "D02" } else { "D01" };
        output.push_str(&format!("X{}Y{}{}*\n", gx, gy, command));
    }
    output.push_str("G37*\n");
}

/// Emit one rectangle as a Gerber region.
fn emit_region(rect: cypcb_core::Rect, output: &mut String, format: &CoordinateFormat) {
    let corners = [
        (rect.min.x, rect.min.y),
        (rect.max.x, rect.min.y),
        (rect.max.x, rect.max.y),
        (rect.min.x, rect.max.y),
        (rect.min.x, rect.min.y),
    ];

    output.push_str("G36*\n");
    for (index, (x, y)) in corners.iter().enumerate() {
        let gx = nm_to_gerber(x.0, format);
        let gy = nm_to_gerber(y.0, format);
        let command = if index == 0 { "D02" } else { "D01" };
        output.push_str(&format!("X{}Y{}{}*\n", gx, gy, command));
    }
    output.push_str("G37*\n");
}

#[cfg(test)]
mod tests {
    use super::*;
    use cypcb_core::Nm;
    use cypcb_core::{Point, Rect};
    use cypcb_world::components::trace::TraceSegment;
    use cypcb_world::components::PadShape;
    use cypcb_world::footprint::{Footprint, PadDef};
    use cypcb_world::NetId;
    use cypcb_world::{NetConnections, RefDes, Value};

    #[test]
    fn test_export_empty_layer() {
        let mut world = BoardWorld::new();
        world.set_board("test".into(), (Nm::from_mm(100.0), Nm::from_mm(80.0)), 2);
        let library = FootprintLibrary::new();
        let format = CoordinateFormat::FORMAT_MM_2_6;

        let result = export_copper_layer(
            &mut world,
            &library,
            Layer::TopCopper,
            &format,
            crate::stamp::Stamp::UNIX_EPOCH,
        );
        assert!(result.is_ok());

        let gerber = result.unwrap();
        assert!(gerber.contains("TF.FileFunction,Copper,L1,Top"));
        assert!(gerber.contains("M02*"));
    }

    #[test]
    fn test_export_with_simple_pad() {
        let mut world = BoardWorld::new();
        world.set_board("test".into(), (Nm::from_mm(100.0), Nm::from_mm(80.0)), 2);

        // Create a simple footprint with one pad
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
                drill: None,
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
        let result = export_copper_layer(
            &mut world,
            &library,
            Layer::TopCopper,
            &format,
            crate::stamp::Stamp::UNIX_EPOCH,
        );
        assert!(result.is_ok());

        let gerber = result.unwrap();
        // Should have aperture definition
        assert!(gerber.contains("%ADD"));
        // Should have flash command (D03)
        assert!(gerber.contains("D03"));
        // 10mm and 20mm, in the 2.6 format the header declares.
        assert!(gerber.contains("X10000000Y20000000"));
    }

    #[test]
    fn test_export_with_trace() {
        let mut world = BoardWorld::new();
        world.set_board("test".into(), (Nm::from_mm(100.0), Nm::from_mm(80.0)), 2);

        // Create a trace
        let net_id = world.intern_net("VCC");
        let mut trace = Trace::new(net_id);
        trace.layer = Layer::TopCopper;
        trace.width = Nm::from_mm(0.2);
        trace.add_segment(TraceSegment::new(
            Point::from_mm(5.0, 5.0),
            Point::from_mm(10.0, 5.0),
        ));
        trace.add_segment(TraceSegment::new(
            Point::from_mm(10.0, 5.0),
            Point::from_mm(10.0, 10.0),
        ));
        world.ecs_mut().spawn(trace);

        let library = FootprintLibrary::new();
        let format = CoordinateFormat::FORMAT_MM_2_6;
        let result = export_copper_layer(
            &mut world,
            &library,
            Layer::TopCopper,
            &format,
            crate::stamp::Stamp::UNIX_EPOCH,
        );
        assert!(result.is_ok());

        let gerber = result.unwrap();
        // Should have move command (D02)
        assert!(gerber.contains("D02"));
        // Should have draw commands (D01)
        assert!(gerber.contains("D01"));
    }

    #[test]
    fn test_export_with_via() {
        let mut world = BoardWorld::new();
        world.set_board("test".into(), (Nm::from_mm(100.0), Nm::from_mm(80.0)), 2);

        // Create a via
        let net_id = world.intern_net("GND");
        let via = Via::new(Point::from_mm(15.0, 25.0), net_id);
        world.ecs_mut().spawn(via);

        let library = FootprintLibrary::new();
        let format = CoordinateFormat::FORMAT_MM_2_6;
        let result = export_copper_layer(
            &mut world,
            &library,
            Layer::TopCopper,
            &format,
            crate::stamp::Stamp::UNIX_EPOCH,
        );
        assert!(result.is_ok());

        let gerber = result.unwrap();
        // Should flash via (D03)
        assert!(gerber.contains("D03"));
        // 15mm and 25mm, in the 2.6 format the header declares.
        assert!(gerber.contains("X15000000Y25000000"));
    }

    #[test]
    fn test_place_pad_millideg_no_rotation() {
        let comp_pos = Point::from_mm(10.0, 20.0);
        let pad_offset = Point::from_mm(1.0, 2.0);
        let result = place_pad_millideg(comp_pos, pad_offset, 0);
        assert_eq!(result, Point::from_mm(11.0, 22.0));
    }

    #[test]
    fn test_place_pad_millideg_with_rotation() {
        let comp_pos = Point::from_mm(10.0, 20.0);
        let pad_offset = Point::from_mm(5.0, 0.0);
        // 90 degrees = 90,000 millidegrees
        let result = place_pad_millideg(comp_pos, pad_offset, 90_000);

        // After 90° rotation: (5, 0) -> (0, 5)
        // Then add component position: (10, 20) + (0, 5) = (10, 25)
        // Allow small floating-point error
        let expected = Point::from_mm(10.0, 25.0);
        let dx = (result.x.0 - expected.x.0).abs();
        let dy = (result.y.0 - expected.y.0).abs();
        assert!(dx < 100); // Less than 0.1 micron error
        assert!(dy < 100);
    }

    #[test]
    fn a_through_via_is_flashed_on_every_copper_layer() {
        let mut world = BoardWorld::new();
        world.set_board("test".into(), (Nm::from_mm(20.0), Nm::from_mm(20.0)), 4);
        let net_id = NetId::new(0);
        let mut via = Via::new(Point::from_mm(10.0, 10.0), net_id);
        // Written from the bottom up, the way the router writes a via it
        // climbed.
        via.start_layer = Layer::BottomCopper;
        via.end_layer = Layer::TopCopper;
        world.ecs_mut().spawn(via);
        let library = FootprintLibrary::new();
        let format = CoordinateFormat::FORMAT_MM_2_6;

        for layer in [
            Layer::TopCopper,
            Layer::Inner(0),
            Layer::Inner(1),
            Layer::BottomCopper,
        ] {
            let gerber = export_copper_layer(
                &mut world,
                &library,
                layer,
                &format,
                crate::stamp::Stamp::UNIX_EPOCH,
            )
            .unwrap();
            assert!(
                gerber.contains("X10000000Y10000000D03*"),
                "{layer:?} has no flash for the via:\n{gerber}"
            );
        }
    }

    #[test]
    fn test_export_bottom_layer_number() {
        let mut world = BoardWorld::new();
        world.set_board("test".into(), (Nm::from_mm(100.0), Nm::from_mm(80.0)), 4);
        let library = FootprintLibrary::new();
        let format = CoordinateFormat::FORMAT_MM_2_6;

        let result = export_copper_layer(
            &mut world,
            &library,
            Layer::BottomCopper,
            &format,
            crate::stamp::Stamp::UNIX_EPOCH,
        );
        assert!(result.is_ok());

        let gerber = result.unwrap();
        // Bottom layer of 4-layer board should be L4
        assert!(gerber.contains("TF.FileFunction,Copper,L4,Bot"));
    }
}
