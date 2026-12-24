//! A net is whole where the copper of its pour is, not where its outline runs.
//!
//! `cargo test -p cypcb-drc --test a_net_is_whole_where_its_copper_is`
//!
//! A pour is drawn as an outline and made as what is left of it round the
//! copper of other nets. `net-split` and `unrouted-pin` asked the outline, so
//! two ground pads on the two sides of a track that cuts the plane from edge to
//! edge were one net to them, and two pieces of copper to KiCad and to the fab.

use cypcb_core::{Nm, Point, Rect};
use cypcb_drc::rules::{DrcRule, NetSplitRule};
use cypcb_drc::{run_drc, DesignRules, ViolationKind};
use cypcb_world::components::trace::{Trace, TraceSegment, Via};
use cypcb_world::components::zone::{PourFill, PourJoins, SpokesRun, Zone, ZoneKind, ZoneOutline};
use cypcb_world::components::{
    FootprintRef, Hatch, Islands, Layer, NetConnections, PadShape, PinConnection,
};
use cypcb_world::footprint::{Footprint, FootprintLibrary, PadDef};
use cypcb_world::{BoardWorld, Entity, Position, RefDes, Rotation, Value};

fn mm(v: f64) -> Nm {
    Nm::from_mm(v)
}

fn p(x: f64, y: f64) -> Point {
    Point::from_mm(x, y)
}

struct Board {
    world: BoardWorld,
    pour: Entity,
}

/// A ground pour from 5 to 35 mm both ways on the top, with one pad of 1 mm in
/// the lower half of it and one in the upper.
fn board(as_ring: bool) -> Board {
    board_of(as_ring, PadShape::Rect, Rotation::ZERO)
}

/// The same with pads of this shape, on parts turned this way.
fn board_of(as_ring: bool, shape: PadShape, turn: Rotation) -> Board {
    let mut world = BoardWorld::new();
    world.set_board("t".to_string(), (mm(40.0), mm(40.0)), 2);
    let gnd = world.intern_net("GND");
    let mut library = FootprintLibrary::new();
    library.register(
        Footprint {
            placement_origin: None,
            name: "PAD1".into(),
            description: String::new(),
            bounds: Rect::new(Point::ORIGIN, Point::ORIGIN),
            courtyard: Rect::new(Point::ORIGIN, Point::ORIGIN),
            silk: Vec::new(),
            pads: vec![PadDef {
                hole_offset: None,
                number: "1".into(),
                shape,
                position: Point::ORIGIN,
                size: (mm(1.0), mm(1.0)),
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
        .with_courtyard_holding_its_pads(),
    );
    world.set_footprints(library);
    for (name, at) in [("J1", p(20.0, 10.0)), ("J2", p(20.0, 30.0))] {
        let mut nets = NetConnections::new();
        nets.add(PinConnection::new("1", gnd));
        world.spawn_component(
            RefDes::new(name),
            Value::new(""),
            Position(at),
            turn,
            FootprintRef::new("PAD1"),
            nets,
        );
    }
    let bounds = Rect::new(p(5.0, 5.0), p(35.0, 35.0));
    let pour = world.spawn_entity(Zone {
        bounds,
        kind: ZoneKind::CopperPour,
        layer_mask: Layer::TopCopper.to_copper_mask(),
        name: Some("gnd".to_string()),
        net: Some(gnd),
    });
    if as_ring {
        let ring = vec![p(5.0, 5.0), p(35.0, 5.0), p(35.0, 35.0), p(5.0, 35.0)];
        let outline = ZoneOutline::new(ring).expect("a rectangle");
        world.ecs_mut().entity_mut(pour).insert(outline);
    }
    Board { world, pour }
}

impl Board {
    fn track(&mut self, net: &str, from: Point, to: Point) {
        let net = self.world.intern_net(net);
        let mut trace = Trace::new(net);
        trace.layer = Layer::TopCopper;
        trace.width = mm(0.2);
        trace.add_segment(TraceSegment::new(from, to));
        self.world.ecs_mut().spawn((trace, net));
    }

    fn via(&mut self, net: &str, at: Point) {
        self.via_of(0.6, net, at);
    }

    fn small_via(&mut self, net: &str, at: Point) {
        self.via_of(0.2, net, at);
    }

    fn via_of(&mut self, diameter: f64, net: &str, at: Point) {
        let net = self.world.intern_net(net);
        let mut via = Via::new(at, net);
        via.outer_diameter = mm(diameter);
        self.world.ecs_mut().spawn((via, net));
    }

    fn filled_by(&mut self, fill: PourFill) {
        self.world.ecs_mut().entity_mut(self.pour).insert(fill);
    }

    /// How many breaks `net-split` finds in GND, and how many pins no copper
    /// reaches.
    fn open(&mut self) -> (usize, usize) {
        let library = self.world.footprints().clone();
        self.world.rebuild_spatial_index_from_library(&library);
        let rows = run_drc(&mut self.world, &DesignRules::jlcpcb_2layer()).violations;
        let of = |kind| rows.iter().filter(|row| row.kind == kind).count();
        (of(ViolationKind::NetSplit), of(ViolationKind::UnroutedPin))
    }
}

/// What the house asks of a pour: 0.254 mm to the copper of another net, and
/// 0.127 mm as the least width of copper.
const HOUSE: PourFill = PourFill {
    clearance: Nm(254_000),
    min_width: Nm(127_000),
    thermal_gap: Nm(254_000),
    spoke_width: Nm(254_000),
    joins: PourJoins::Spokes,
    spokes: SpokesRun::ByTheBoard,
    islands: Islands::Kept,
};

#[test]
fn a_plane_nothing_crosses_joins_its_pads() {
    for as_ring in [false, true] {
        assert_eq!(board(as_ring).open(), (0, 0));
    }
}

#[test]
fn a_track_from_edge_to_edge_leaves_two_nets_of_one() {
    for as_ring in [false, true] {
        let mut cut = board(as_ring);
        cut.track("SIG", p(2.0, 20.0), p(38.0, 20.0));
        assert_eq!(cut.open(), (1, 0), "ring: {as_ring}");

        // The same track at a slant.
        let mut cut = board(as_ring);
        cut.track("SIG", p(2.0, 15.0), p(38.0, 25.0));
        assert_eq!(cut.open(), (1, 0), "ring: {as_ring}");

        // One that stops short of the edge leaves a way round it.
        let mut round = board(as_ring);
        round.track("SIG", p(2.0, 20.0), p(30.0, 20.0));
        assert_eq!(round.open(), (0, 0), "ring: {as_ring}");
    }
}

/// The plane is joined again where its own net crosses the cut on copper.
#[test]
fn a_track_of_the_net_joins_the_two_sheets() {
    let mut mended = board(false);
    mended.track("SIG", p(2.0, 20.0), p(30.0, 20.0));
    mended.track("SIG", p(30.8, 20.0), p(38.0, 20.0));
    // 0.8 mm between the ends of the lines, 0.6 between their copper: less than
    // two clearances and the least width.
    assert_eq!(mended.open(), (1, 0));
    mended.track("GND", p(30.4, 18.0), p(30.4, 22.0));
    assert_eq!(mended.open(), (0, 0));
}

/// What is left between two tracks joins the halves only when it is as wide as
/// copper can be made.
#[test]
fn a_neck_thinner_than_the_least_width_joins_nothing() {
    // Between the ends of two tracks on one line, which are round: 0.2 of
    // copper and 0.508 of clearance, and the rest is the neck.
    for (neck, whole) in [(0.10, false), (0.16, true)] {
        for as_ring in [false, true] {
            let mut board = board(as_ring);
            board.filled_by(HOUSE);
            board.track("SIG", p(2.0, 20.0), p(20.0, 20.0));
            board.track("SIG", p(20.0 + 0.708 + neck, 20.0), p(38.0, 20.0));
            let expected = if whole { (0, 0) } else { (1, 0) };
            assert_eq!(board.open(), expected, "a neck of {neck} mm, {as_ring}");
        }
    }
}

/// A plane passes between two vias that stand corner to corner: what they take
/// from it is two discs, and their boxes would meet.
#[test]
fn a_plane_passes_between_two_round_things() {
    for as_ring in [false, true] {
        let mut board = board(as_ring);
        board.filled_by(HOUSE);
        // 0.9 mm both ways is 1.273 between the middles, and each disc reaches
        // 0.554: 0.165 of copper between them. The boxes are 0.21 into each
        // other.
        board.track("SIG", p(2.0, 20.0), p(20.0, 20.0));
        board.via("SIG", p(20.0, 20.0));
        board.via("SIG", p(20.9, 20.9));
        board.track("SIG", p(20.9, 20.9), p(38.0, 20.9));
        assert_eq!(board.open(), (0, 0), "ring: {as_ring}");
    }
}

/// The pour of a file is made by the figures the file states.
#[test]
fn a_pour_is_asked_by_its_own_figures() {
    let tracks = |board: &mut Board| {
        board.track("SIG", p(2.0, 20.0), p(20.0, 20.0));
        board.track("SIG", p(20.6, 20.0), p(38.0, 20.0));
    };
    let mut house = board(false);
    tracks(&mut house);
    assert_eq!(
        house.open(),
        (1, 0),
        "0.4 mm of gap, and the house wants 0.254"
    );

    let mut close = board(false);
    tracks(&mut close);
    close.filled_by(PourFill {
        clearance: mm(0.1),
        ..HOUSE
    });
    assert_eq!(close.open(), (0, 0), "0.2 mm of copper between two of 0.1");
}

/// A pad the pour is told to stay off is reached by nothing.
#[test]
fn a_pour_that_joins_no_pad_leaves_both_open() {
    for (joins, open) in [
        (PourJoins::Nothing, (0, 2)),
        (PourJoins::Solid, (0, 0)),
        (PourJoins::SpokesToDrilled, (0, 0)),
        (PourJoins::Spokes, (0, 0)),
    ] {
        let mut board = board(false);
        board.filled_by(PourFill { joins, ..HOUSE });
        assert_eq!(board.open(), open, "{joins:?}");
    }
}

/// The rules of one run share one fill of the pours. The next run is asked of
/// the board as it is then.
#[test]
fn a_board_changed_between_two_runs_is_filled_again() {
    let mut board = board(false);
    let rules = DesignRules::jlcpcb_2layer();
    let open = |board: &mut Board| {
        let found = run_drc(&mut board.world, &rules).violations;
        found
            .iter()
            .filter(|v| v.kind == ViolationKind::NetSplit)
            .count()
    };
    assert_eq!(open(&mut board), 0, "a whole plane joins its pads");
    board.track("SIG", p(2.0, 20.0), p(38.0, 20.0));
    // A rule asked on its own is asked of the board, and not of the last run.
    let alone = NetSplitRule.check(&mut board.world, &rules).len();
    assert_eq!(alone, 1, "a track cuts the plane in two");
    assert_eq!(open(&mut board), 1, "and the next run says so");
}

/// The board with the pour 0.5 mm round the pad in its upper half and no more.
fn small_pour() -> Board {
    let mut board = board(false);
    let mut zone = board.world.ecs_mut().get_mut::<Zone>(board.pour);
    zone.as_mut().expect("the pour").bounds = Rect::new(p(19.0, 29.0), p(21.0, 31.0));
    board
}

/// A rim of plane round a pad is there only when the gap round the pad leaves
/// it, and the gap is the one the zone states.
#[test]
fn the_gap_round_a_pad_is_the_one_its_zone_states() {
    for (thermal_gap, open) in [(0.254, (0, 0)), (0.6, (0, 1))] {
        let mut board = small_pour();
        board.filled_by(PourFill {
            thermal_gap: mm(thermal_gap),
            ..HOUSE
        });
        // From the lower pad into the corner of the pour, 0.46 mm off the pad.
        board.track("GND", p(20.0, 10.0), p(19.1, 10.0));
        board.track("GND", p(19.1, 10.0), p(19.1, 29.1));
        assert_eq!(board.open(), open, "a gap of {thermal_gap} mm");
    }
}

/// A track joins a pour where its copper meets the copper of the pour, at the
/// rim as in the middle.
#[test]
fn a_track_that_meets_the_rim_of_a_pour_joins_it() {
    // The round end of the track reaches 0.1 mm on, to 19.02 and to 18.98.
    for (end, open) in [(18.92, (0, 0)), (18.88, (1, 0))] {
        let mut board = small_pour();
        board.filled_by(HOUSE);
        board.track("GND", p(20.0, 10.0), p(end, 10.0));
        board.track("GND", p(end, 10.0), p(end, 30.0));
        assert_eq!(board.open(), open, "a track that ends at {end}");
    }
}

/// Four vias stand where the spokes of a pad would end. Spokes of 0.254 mm end
/// in their clearance, joined to nothing, and the pad is reached by nothing.
/// Spokes of 1 mm pass beside them.
#[test]
fn a_spoke_is_as_wide_as_its_zone_states() {
    for (spoke_width, open) in [(0.254, (0, 1)), (1.0, (0, 0))] {
        let mut board = board(false);
        board.filled_by(PourFill {
            clearance: mm(0.1),
            spoke_width: mm(spoke_width),
            ..HOUSE
        });
        for (x, y) in [(0.95, 0.0), (-0.95, 0.0), (0.0, 0.95), (0.0, -0.95)] {
            board.small_via("SIG", p(20.0 + x, 30.0 + y));
        }
        assert_eq!(board.open(), open, "spokes of {spoke_width} mm");
    }
}

/// The gap round the lower pad ends in a hole of the mesh on all four sides,
/// and its spokes run on to the lines.
#[test]
fn a_pad_in_a_hole_of_a_mesh_is_joined_to_its_lines() {
    let mut board = board(false);
    board.filled_by(HOUSE);
    board.world.ecs_mut().entity_mut(board.pour).insert(Hatch {
        width: mm(0.3),
        pitch: mm(2.7),
    });
    assert_eq!(board.open(), (0, 0));
}

/// Copper of another net stands beside a pad on its four sides, as the pads of
/// a header do. KiCad lays the spokes of a round pad at 45 degrees and those of
/// a turned one along its own sides, between them; square to the board they
/// end in the clearance.
#[test]
fn the_spokes_of_a_kicad_zone_run_by_the_pad() {
    let turned = Rotation::from_degrees(45.0);
    for (shape, turn) in [(PadShape::Circle, Rotation::ZERO), (PadShape::Rect, turned)] {
        for as_ring in [false, true] {
            for (spokes, open) in [
                (SpokesRun::ByThePad, (0, 0)),
                (SpokesRun::ByTheBoard, (0, 1)),
            ] {
                let mut board = board_of(as_ring, shape, turn);
                board.filled_by(PourFill {
                    clearance: mm(0.1),
                    spokes,
                    ..HOUSE
                });
                for (x, y) in [(0.95, 0.0), (-0.95, 0.0), (0.0, 0.95), (0.0, -0.95)] {
                    board.small_via("SIG", p(20.0 + x, 30.0 + y));
                }
                assert_eq!(board.open(), open, "{shape:?}, {spokes:?}, ring: {as_ring}");
            }
        }
    }
}

/// An area that keeps a pour out takes its part of a slanted spoke as of any
/// copper of the pour. These stand in the gap round the pad, between it and the
/// plane, and leave both ends of each spoke.
#[test]
fn an_area_without_pour_cuts_a_slanted_spoke() {
    for (as_ring, kept_out) in [(false, true), (true, true), (false, false), (true, false)] {
        let mut board = board_of(as_ring, PadShape::Circle, Rotation::ZERO);
        board.filled_by(PourFill {
            clearance: mm(0.1),
            spokes: SpokesRun::ByThePad,
            ..HOUSE
        });
        for (x, y) in [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
            if kept_out {
                let corner = |out: f64| p(20.0 + x * out, 30.0 + y * out);
                board.world.spawn_entity(Zone {
                    bounds: Rect::from_points(corner(0.36), corner(0.5)),
                    kind: ZoneKind::Keepout,
                    layer_mask: Layer::TopCopper.to_copper_mask(),
                    name: None,
                    net: None,
                });
            }
        }
        let open = if kept_out { (0, 1) } else { (0, 0) };
        assert_eq!(board.open(), open, "ring: {as_ring}, kept out: {kept_out}");
    }
}
