//! The copper drawn on a pad reaches the files the board is made from.
//!
//! `cargo test -p cypcb-export --test the_files_carry_the_copper_drawn_on_a_pad`
//!
//! A KiCad `custom` pad is an anchor with copper drawn on it. The checker has
//! measured that copper since 2026-12-22, but the Gerber writers flashed the
//! anchor alone: measured 2026-12-23, a probe board with a 0.3mm anchor and a
//! 3 by 0.4mm bar came out of `export` as an `R,0.3` flash on the copper and an
//! `R,0.4` flash on the mask, while `kicad-cli` wrote the anchor and the bar on
//! both. The board house would have made a pad without its bar.
//!
//! These tests read the file back the way a viewer does - flashes, round
//! draws and regions - and ask whether a point is copper, so they hold the
//! copper and not the text that happens to describe it today.

use cypcb_core::{Nm, Point, Rect};
use cypcb_export::coords::CoordinateFormat;
use cypcb_export::gerber::{
    export_copper_layer, export_copper_layer_with, export_soldermask, export_solderpaste,
    MaskPasteConfig, Side,
};
use cypcb_export::pour::PourOptions;
use cypcb_world::components::zone::{Zone, ZoneKind};
use cypcb_world::components::{
    FootprintRef, Layer, NetConnections, PadShape, Position, RefDes, Rotation, Value,
};
use cypcb_world::footprint::{DrawnCopper, Footprint, FootprintLibrary, PadDef};
use cypcb_world::BoardWorld;

const FORMAT: CoordinateFormat = CoordinateFormat::FORMAT_MM_2_6;

fn at(x: f64, y: f64) -> Point {
    Point::from_mm(x, y)
}

/// A bar 1.6mm long and 0.4mm wide, from just behind the anchor to 1.5mm
/// right of it, drawn as a filled polygon.
fn bar() -> DrawnCopper {
    DrawnCopper::Filled(vec![
        at(-0.1, -0.2),
        at(1.5, -0.2),
        at(1.5, 0.2),
        at(-0.1, 0.2),
    ])
}

struct Part {
    drawn: Vec<DrawnCopper>,
    layers: Vec<Layer>,
    mask_margin: Option<Nm>,
    turn: f64,
    place: Point,
    own: f64,
}

impl Part {
    fn with(drawn: Vec<DrawnCopper>) -> Self {
        Part {
            drawn,
            layers: vec![Layer::TopCopper, Layer::TopMask],
            mask_margin: None,
            turn: 0.0,
            place: Point::ORIGIN,
            own: 0.0,
        }
    }

    /// The same, on a pad that lists paste too.
    fn pasted(drawn: Vec<DrawnCopper>) -> Self {
        let mut part = Part::with(drawn);
        part.layers.push(Layer::TopPaste);
        part
    }

    fn board(&self) -> (BoardWorld, FootprintLibrary) {
        let body = Rect::from_center_size(Point::ORIGIN, (Nm::from_mm(5.0), Nm::from_mm(5.0)));
        let mut world = BoardWorld::new();
        world.set_board("t".to_string(), (Nm::from_mm(30.0), Nm::from_mm(20.0)), 2);
        let mut library = FootprintLibrary::new();
        library.register(
            Footprint {
                placement_origin: None,
                name: "JP".to_string(),
                description: String::new(),
                pads: vec![PadDef {
                    hole_offset: None,
                    number: "1".to_string(),
                    shape: PadShape::Rect,
                    position: self.place,
                    size: (Nm::from_mm(0.3), Nm::from_mm(0.3)),
                    drill: None,
                    slot: None,
                    layers: self.layers.clone(),
                    mask_margin: self.mask_margin,
                    paste: Default::default(),
                    clearance: None,
                    drawn: self.drawn.clone(),
                    rotation: Rotation::from_degrees(self.own),
                }],
                bounds: body,
                courtyard: body,
                silk: Vec::new(),
            }
            .expect_pads_in_courtyard(),
        );
        world.spawn_component(
            RefDes::new("JP1"),
            Value::new("v"),
            Position::from_mm(10.0, 10.0),
            Rotation::from_degrees(self.turn),
            FootprintRef::new("JP"),
            NetConnections::new(),
        );
        world.set_footprints(library.clone());
        (world, library)
    }

    fn copper(&self) -> Plot {
        let (mut world, library) = self.board();
        let file = export_copper_layer(
            &mut world,
            &library,
            Layer::TopCopper,
            &FORMAT,
            cypcb_export::stamp::Stamp::UNIX_EPOCH,
        )
        .unwrap();
        Plot::read(&file)
    }

    /// The top copper with a plane of a net the pad is not on poured over the
    /// whole board, keeping `clearance` from foreign copper.
    fn poured(&self, clearance_mm: f64) -> Plot {
        let (mut world, library) = self.board();
        let gnd = world.intern_net("GND");
        world.spawn_entity((Zone {
            bounds: Rect::new(Point::from_mm(2.0, 2.0), Point::from_mm(28.0, 18.0)),
            kind: ZoneKind::CopperPour,
            layer_mask: 0b01,
            name: Some("gnd_pour".to_string()),
            net: Some(gnd),
        },));
        let options = PourOptions {
            clearance: Nm::from_mm(clearance_mm),
            ..Default::default()
        };
        let file = export_copper_layer_with(
            &mut world,
            &library,
            Layer::TopCopper,
            &FORMAT,
            &options,
            cypcb_export::stamp::Stamp::UNIX_EPOCH,
        )
        .unwrap();
        Plot::read(&file)
    }

    fn mask(&self, config: &MaskPasteConfig) -> Plot {
        let (mut world, library) = self.board();
        let file = export_soldermask(
            &mut world,
            &library,
            Side::Top,
            &FORMAT,
            config,
            cypcb_export::stamp::Stamp::UNIX_EPOCH,
        )
        .unwrap();
        Plot::read(&file)
    }

    fn paste(&self, config: &MaskPasteConfig) -> Plot {
        let (mut world, library) = self.board();
        let file = export_solderpaste(
            &mut world,
            &library,
            Side::Top,
            &FORMAT,
            config,
            cypcb_export::stamp::Stamp::UNIX_EPOCH,
        )
        .unwrap();
        Plot::read(&file)
    }
}

/// What a Gerber file makes dark, in millimetres: the shapes a viewer draws.
#[derive(Debug)]
enum Mark {
    Disc {
        centre: (f64, f64),
        radius: f64,
    },
    Box {
        centre: (f64, f64),
        half: (f64, f64),
    },
    Line {
        from: (f64, f64),
        to: (f64, f64),
        radius: f64,
    },
    Region(Vec<(f64, f64)>),
}

#[derive(Debug)]
struct Plot {
    marks: Vec<Mark>,
    text: String,
}

#[derive(Clone, Copy)]
enum Aperture {
    Circle(f64),
    Rect(f64, f64),
}

impl Plot {
    /// Read the flashes, the round draws and the regions; any other aperture
    /// fails the test rather than being skipped, so nothing goes unread.
    fn read(file: &str) -> Plot {
        let mut apertures = std::collections::HashMap::new();
        let mut current: Option<Aperture> = None;
        let mut pen = (0.0, 0.0);
        let mut region: Option<Vec<(f64, f64)>> = None;
        let mut marks = Vec::new();
        let number = |text: &str| text.parse::<f64>().unwrap();
        for line in file.lines() {
            if let Some(rest) = line.strip_prefix("%ADD") {
                let body = rest.trim_end_matches("*%");
                let split = body.find(|c: char| !c.is_ascii_digit()).unwrap();
                let (code, shape) = body.split_at(split);
                let aperture = if let Some(d) = shape.strip_prefix("C,") {
                    Aperture::Circle(number(d))
                } else if let Some(size) = shape.strip_prefix("R,") {
                    let (w, h) = size.split_once('X').unwrap();
                    Aperture::Rect(number(w), number(h))
                } else {
                    panic!("an aperture this reader does not draw: {line}");
                };
                apertures.insert(code.to_string(), aperture);
            } else if line == "G36*" {
                region = Some(Vec::new());
            } else if line == "G37*" {
                marks.push(Mark::Region(region.take().unwrap()));
            } else if let Some(code) = line.strip_prefix('D').and_then(|l| l.strip_suffix('*')) {
                current = Some(*apertures.get(code).unwrap_or_else(|| panic!("no D{code}")));
            } else if let Some(rest) = line.strip_prefix('X') {
                let (x, rest) = rest.split_once('Y').unwrap();
                let (y, op) = rest.split_at(rest.find('D').unwrap());
                let point = (number(x) / 1e6, number(y) / 1e6);
                match (op, region.as_mut()) {
                    ("D02*", Some(ring)) => {
                        assert!(ring.is_empty(), "one ring per region: {file}");
                        ring.push(point);
                    }
                    ("D01*", Some(ring)) => ring.push(point),
                    ("D02*", None) => {}
                    ("D01*", None) => match current {
                        Some(Aperture::Circle(d)) => marks.push(Mark::Line {
                            from: pen,
                            to: point,
                            radius: d / 2.0,
                        }),
                        _ => panic!("a draw without a round aperture: {line}"),
                    },
                    ("D03*", None) => match current {
                        Some(Aperture::Circle(d)) => marks.push(Mark::Disc {
                            centre: point,
                            radius: d / 2.0,
                        }),
                        Some(Aperture::Rect(w, h)) => marks.push(Mark::Box {
                            centre: point,
                            half: (w / 2.0, h / 2.0),
                        }),
                        None => panic!("a flash without an aperture"),
                    },
                    _ => panic!("an operation this reader does not draw: {line}"),
                }
                pen = point;
            }
        }
        Plot {
            marks,
            text: file.to_string(),
        }
    }

    fn dark(&self, x: f64, y: f64) -> bool {
        self.marks.iter().any(|mark| match mark {
            Mark::Disc { centre, radius } => (x - centre.0).hypot(y - centre.1) <= *radius,
            Mark::Box { centre, half } => {
                (x - centre.0).abs() <= half.0 && (y - centre.1).abs() <= half.1
            }
            Mark::Line { from, to, radius } => {
                let (dx, dy) = (to.0 - from.0, to.1 - from.1);
                let length = dx * dx + dy * dy;
                let t = if length == 0.0 {
                    0.0
                } else {
                    (((x - from.0) * dx + (y - from.1) * dy) / length).clamp(0.0, 1.0)
                };
                (x - from.0 - t * dx).hypot(y - from.1 - t * dy) <= *radius
            }
            Mark::Region(ring) => {
                let mut inside = false;
                for (i, a) in ring.iter().enumerate() {
                    let b = ring[(i + 1) % ring.len()];
                    if (a.1 > y) != (b.1 > y) && x < a.0 + (y - a.1) * (b.0 - a.0) / (b.1 - a.1) {
                        inside = !inside;
                    }
                }
                inside
            }
        })
    }

    fn assert_dark(&self, x: f64, y: f64) {
        assert!(self.dark(x, y), "({x}, {y}) should be dark:\n{}", self.text);
    }

    fn assert_clear(&self, x: f64, y: f64) {
        assert!(
            !self.dark(x, y),
            "({x}, {y}) should be clear:\n{}",
            self.text
        );
    }
}

#[test]
fn the_bar_drawn_on_a_pad_is_copper() {
    let copper = Part::with(vec![bar()]).copper();
    copper.assert_dark(10.0, 10.0);
    copper.assert_dark(11.2, 10.0);
    copper.assert_dark(11.45, 10.15);
    // Control: 0.1mm past the end of the bar, and beside it.
    copper.assert_clear(11.6, 10.0);
    copper.assert_clear(11.0, 10.3);
}

#[test]
fn the_bar_turns_with_its_part() {
    let mut part = Part::with(vec![bar()]);
    part.turn = 90.0;
    let copper = part.copper();
    copper.assert_dark(10.0, 11.2);
    copper.assert_clear(10.0, 11.6);
    copper.assert_clear(11.2, 10.0);
}

#[test]
fn a_pad_off_the_part_s_middle_and_turned_in_it_takes_its_bar_along() {
    // The pad sits 1mm right of the part's middle and is turned a quarter in
    // the footprint; the part is turned a quarter on the board. The pad lands
    // 1mm above the part and faces left, so the bar runs left from it.
    let mut part = Part::with(vec![bar()]);
    part.place = at(1.0, 0.0);
    part.own = 90.0;
    part.turn = 90.0;
    let copper = part.copper();
    copper.assert_dark(10.0, 11.0);
    copper.assert_dark(9.0, 11.0);
    copper.assert_clear(8.4, 11.0);
    copper.assert_clear(11.2, 11.0);
    copper.assert_clear(10.0, 12.2);
    copper.assert_clear(9.0, 10.0);
}

#[test]
fn a_plane_of_another_net_keeps_its_distance_from_the_bar() {
    // Measured 2026-12-23 on a KiCad board: a plane of another net was laid
    // over a solder jumper's bar, kept off its anchor alone. With the bar in
    // the file that is the two nets joined on the board that gets made.
    let copper = Part::with(vec![bar()]).poured(0.25);
    copper.assert_clear(11.0, 10.3);
    copper.assert_clear(11.0, 9.7);
    copper.assert_clear(11.6, 10.0);
    copper.assert_clear(11.65, 10.15);
    // The plane is there beyond the distance, and well away from the part.
    copper.assert_dark(11.0, 10.5);
    copper.assert_dark(11.8, 10.0);
    copper.assert_dark(5.0, 5.0);
}

#[test]
fn a_plane_keeps_its_distance_from_the_edge_of_a_drawn_line() {
    // A line 0.2mm wide, 1mm above the anchor: the distance is from its
    // edge, 0.1mm off its middle, not from its middle.
    let copper = Part::with(vec![DrawnCopper::Stroke {
        path: vec![at(0.0, 1.0), at(1.0, 1.0)],
        width: Nm::from_mm(0.2),
    }])
    .poured(0.25);
    copper.assert_clear(10.5, 11.3);
    copper.assert_clear(10.5, 10.7);
    copper.assert_clear(11.3, 11.0);
    copper.assert_dark(10.5, 11.6);
    copper.assert_dark(12.0, 11.0);
}

#[test]
fn a_stroke_and_a_dot_drawn_on_a_pad_are_copper() {
    let copper = Part::with(vec![
        DrawnCopper::Stroke {
            path: vec![at(0.0, 0.5), at(1.0, 0.5), at(1.0, 1.5)],
            width: Nm::from_mm(0.2),
        },
        DrawnCopper::Dot {
            centre: at(-1.0, 0.0),
            radius: Nm::from_mm(0.25),
        },
    ])
    .copper();
    copper.assert_dark(10.5, 10.59);
    copper.assert_clear(10.5, 10.63);
    // Round at the corner and at the end, the way a pen draws it.
    copper.assert_dark(11.06, 10.44);
    copper.assert_dark(11.0, 11.59);
    copper.assert_clear(11.0, 11.63);
    copper.assert_dark(9.0, 10.24);
    copper.assert_clear(9.0, 10.27);
}

#[test]
fn the_mask_opens_round_the_bar_by_the_board_s_margin() {
    let mask = Part::with(vec![bar()]).mask(&MaskPasteConfig::default());
    // The default margin is 0.05mm.
    mask.assert_dark(11.53, 10.0);
    mask.assert_dark(11.0, 10.23);
    mask.assert_clear(11.58, 10.0);
    mask.assert_clear(11.0, 10.28);
}

#[test]
fn the_mask_opens_round_the_bar_by_the_pad_s_own_margin() {
    let mut part = Part::with(vec![bar()]);
    part.mask_margin = Some(Nm::from_mm(0.15));
    let mask = part.mask(&MaskPasteConfig::default());
    mask.assert_dark(11.63, 10.0);
    mask.assert_dark(11.6, 10.3);
    mask.assert_clear(11.68, 10.0);
    // Rounded at the corner by the margin, not squared.
    mask.assert_clear(11.63, 10.33);
}

#[test]
fn the_paste_prints_the_bar_only_when_the_pad_asks_for_paste() {
    // A solder jumper lists copper and mask: no paste on the anchor or the bar.
    let none = Part::with(vec![bar()]).paste(&MaskPasteConfig::default());
    none.assert_clear(10.0, 10.0);
    none.assert_clear(11.2, 10.0);

    let paste = Part::pasted(vec![bar()]).paste(&MaskPasteConfig::default());
    paste.assert_dark(10.0, 10.0);
    paste.assert_dark(11.45, 10.0);
    paste.assert_clear(11.55, 10.0);
}

#[test]
fn the_paste_shrinks_the_bar_toward_the_pad_by_its_ratio() {
    let paste =
        Part::pasted(vec![bar()]).paste(&MaskPasteConfig::default().with_paste_reduction(0.5));
    // Half the bar: it ends 0.75mm from the pad's middle and is 0.2mm wide.
    paste.assert_dark(10.72, 10.0);
    paste.assert_clear(10.78, 10.0);
    paste.assert_dark(10.5, 10.09);
    paste.assert_clear(10.5, 10.12);
}

#[test]
fn the_paste_shrinks_a_stroke_s_width_with_it() {
    let paste = Part::pasted(vec![DrawnCopper::Stroke {
        path: vec![at(0.0, 0.5), at(1.0, 0.5)],
        width: Nm::from_mm(0.4),
    }])
    .paste(&MaskPasteConfig::default().with_paste_reduction(0.5));
    // The line moves to 0.25mm above the pad's middle and is 0.2mm wide.
    paste.assert_dark(10.25, 10.34);
    paste.assert_clear(10.25, 10.37);
    paste.assert_clear(10.25, 10.5);
}

#[test]
fn a_round_drawn_land_is_written_as_one_region() {
    // 64 corners on a circle of 0.5mm: cut into triangles it was 62 regions.
    let round: Vec<Point> = (0..64)
        .map(|i| {
            let a = f64::from(i) * std::f64::consts::TAU / 64.0;
            at(1.0 + 0.5 * a.cos(), 0.5 * a.sin())
        })
        .collect();
    let copper = Part::with(vec![DrawnCopper::Filled(round)]).copper();
    assert_eq!(copper.text.matches("G36*").count(), 1, "{}", copper.text);
    copper.assert_dark(11.0, 10.0);
    copper.assert_dark(11.45, 10.0);
    copper.assert_clear(11.55, 10.0);
}
