//! A pour cut by many parts asks work in step with the parts, not with their
//! square.
//!
//! `cargo test -p cypcb-world --test a_pour_cut_by_many_parts_asks_work_in_step_with_them`
//!
//! Each piece of foreign copper was cut out of every piece of the pour in turn,
//! so a plane sixteen times as crowded asked 256 times the questions: `check`
//! took 44 to 70 s on `vme-wren`, KiCad's demo board, and 42 s of it were the
//! pour's fill for `pour-island`. A piece only meets the holes near it.
//!
//! The same slanted plane is filled with a square of parts `side` across and
//! with one four times as wide, sixteen times the parts. The work is the
//! pieces the cut is handed, counted by `pieces_asked`: a clock on a host
//! running the whole suite measures the host as much as the fill.

use std::time::{Duration, Instant};

use cypcb_core::pour::PourOptions;
use cypcb_core::pour_shape::pieces_asked;
use cypcb_core::{Nm, Point, Rect};
use cypcb_world::components::zone::{Zone, ZoneOutline};
use cypcb_world::components::{
    FootprintRef, Layer, NetConnections, PinConnection, Position, RefDes, Rotation, Value,
};
use cypcb_world::copper::{fill_outlined_zone, outlined_pours};
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::BoardWorld;

/// A plane on a 100 mm board, with a square of 0402 parts `side` across on a
/// 1.5 mm pitch, every other one on the plane's own net.
fn board(side: usize) -> BoardWorld {
    let mut world = BoardWorld::new();
    world.set_board("b".to_string(), (Nm::from_mm(100.0), Nm::from_mm(100.0)), 2);
    let gnd = world.intern_net("GND");
    let ring = ZoneOutline::new(vec![
        Point::from_mm(2.0, 3.0),
        Point::from_mm(97.0, 2.0),
        Point::from_mm(98.0, 96.0),
        Point::from_mm(3.0, 97.0),
    ])
    .expect("a slanted square");
    world.spawn_outlined_zone(
        Zone::copper_pour_for_net(Rect::default(), Layer::TopCopper.to_copper_mask(), gnd),
        ring,
    );
    for i in 0..side * side {
        let (col, row) = (i % side, i / side);
        let net = if i % 2 == 0 {
            gnd
        } else {
            world.intern_net(&format!("N{i}"))
        };
        let mut nets = NetConnections::new();
        nets.add(PinConnection::new("1", net));
        world.spawn_component(
            RefDes::new(format!("R{}", i + 1)),
            Value::new("10k"),
            Position::from_mm(5.0 + 1.5 * col as f64, 5.0 + 1.5 * row as f64),
            Rotation::ZERO,
            FootprintRef::new("0402"),
            nets,
        );
    }
    world
}

/// One fill of the board's plane: the pieces the cut was handed, the time it
/// took, and the pieces it made.
fn fill_work(side: usize) -> (u64, Duration, usize) {
    let mut world = board(side);
    let library = FootprintLibrary::new();
    let rows = outlined_pours(&mut world, Layer::TopCopper);
    let (_, zone, outline) = rows[0].clone();
    let asked = pieces_asked();
    let start = Instant::now();
    let filled = fill_outlined_zone(
        &mut world,
        &library,
        Layer::TopCopper,
        &zone,
        &outline,
        &PourOptions::default(),
    );
    (pieces_asked() - asked, start.elapsed(), filled.shapes.len())
}

#[test]
fn sixteen_times_the_parts_ask_less_than_thirty_two_times_the_work() {
    let (small, small_time, small_pieces) = fill_work(12);
    let (large, large_time, large_pieces) = fill_work(48);
    let ratio = large as f64 / small as f64;
    println!(
        "12 x 12: {small} asked, {small_time:?}, {small_pieces} pieces; 48 x 48: {large} \
         asked, {large_time:?}, {large_pieces} pieces; ratio {ratio:.2}"
    );
    assert!(
        large_pieces > 12 * small_pieces,
        "the larger square cuts the plane into more pieces: {small_pieces} -> {large_pieces}"
    );
    assert!(
        ratio < 32.0,
        "sixteen times the parts asked {ratio:.2} times the work: {small} -> {large}"
    );
}
