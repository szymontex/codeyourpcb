//! The router keeps its distance from a word in copper, as it does from a
//! track on no net.
//!
//! `cargo test -p cypcb-autoroute --test the_router_sees_words_in_copper`
//!
//! A word etched into a copper layer is copper of no net: the Gerber draws it,
//! the pour keeps clear of it and `check` measures it. The grid did not mark
//! it, so a route could run through the letters. One `I`, 4 mm tall in 0.4 mm
//! strokes, on the bottom of a two-layer board. The points are taken across
//! its longest stroke, at its middle.

use cypcb_autoroute::clearance_field::ClearanceField;
use cypcb_autoroute::grid::{RoutingGrid, CELL_TRACE};
use cypcb_core::{Nm, Point};
use cypcb_rules::presets::{PresetRuleSet, RulesPreset};
use cypcb_world::components::{BoardText, Layer};
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::BoardWorld;

fn board() -> (BoardWorld, FootprintLibrary, u32) {
    let mut world = BoardWorld::new();
    world.set_board("t".to_string(), (Nm::from_mm(30.0), Nm::from_mm(20.0)), 2);
    let library = FootprintLibrary::new();
    world.set_footprints(library.clone());
    let net = world.intern_net("A");
    world.spawn_entity(BoardText {
        content: "I".to_string(),
        position: Point::from_mm(10.0, 10.0),
        layer: Layer::BottomCopper,
        height: Nm::from_mm(4.0),
        copper: Some(Nm::from_mm(0.4)),
    });
    world.rebuild_spatial_index_from_library(&library);
    (world, library, net.id())
}

fn rules() -> PresetRuleSet {
    PresetRuleSet::new(RulesPreset::from_name("jlcpcb").expect("the preset"))
}

/// A fine grid, so a cell stands for a point of the board.
const RESOLUTION: i64 = 50_000;

/// The middle of the word's longest stroke, and the unit vector across it.
fn across_the_stroke(world: &mut BoardWorld) -> ((f64, f64), (f64, f64)) {
    let strokes = cypcb_world::silk_text::copper_letters(world, Layer::BottomCopper);
    let (start, end, width) = strokes
        .into_iter()
        .max_by_key(|(start, end, _)| {
            let (dx, dy) = (end.x.raw() - start.x.raw(), end.y.raw() - start.y.raw());
            dx * dx + dy * dy
        })
        .expect("the word has strokes");
    assert_eq!(width, Nm::from_mm(0.4), "each stroke is as wide as it says");
    let (x0, y0) = (start.x.to_mm(), start.y.to_mm());
    let (dx, dy) = (end.x.to_mm() - x0, end.y.to_mm() - y0);
    let length = (dx * dx + dy * dy).sqrt();
    assert!(
        length > 2.0,
        "a stroke long enough to stand beside: {length}"
    );
    ((x0 + dx / 2.0, y0 + dy / 2.0), (-dy / length, dx / length))
}

/// The cell `off` mm across the stroke from its middle.
fn cell(grid: &RoutingGrid, world: &mut BoardWorld, off: f64) -> (u32, u32) {
    let ((x, y), (nx, ny)) = across_the_stroke(world);
    (
        grid.nm_to_grid_x(Nm::from_mm(x + nx * off).raw()),
        grid.nm_to_grid_y(Nm::from_mm(y + ny * off).raw()),
    )
}

#[test]
fn the_grid_blocks_the_word_and_its_clearance_on_its_own_layer() {
    let (mut world, library, _) = board();
    let grid = RoutingGrid::from_board(&mut world, &library, &rules(), RESOLUTION).expect("a grid");
    let blocked = |at: (u32, u32), layer: usize| grid.cell(at.0, at.1, layer) & CELL_TRACE != 0;

    let on = cell(&grid, &mut world, 0.0);
    assert!(blocked(on, 1), "the stroke itself is copper");
    assert!(!blocked(on, 0), "the top has no word");

    // 0.3 mm from the middle of a 0.4 mm stroke is 0.1 mm off its copper:
    // inside the clearance a track needs, so still shut to a route.
    let near = cell(&grid, &mut world, 0.3);
    assert!(blocked(near, 1), "the clearance around the stroke is shut");

    let far = cell(&grid, &mut world, 1.0);
    assert!(!blocked(far, 1), "0.8 mm off the copper is open");
}

#[test]
fn the_word_belongs_to_no_net() {
    let (mut world, library, net) = board();
    let grid = RoutingGrid::from_board(&mut world, &library, &rules(), RESOLUTION).expect("a grid");
    let on = cell(&grid, &mut world, 0.0);
    let owner = grid.fixed_owner(on.0, on.1, 1);
    assert!(owner.is_some(), "the stroke is copper already on the board");
    assert_ne!(owner, Some(net), "and no net may run over it as its own");
    assert!(!grid.is_own_fixed_copper(on.0, on.1, 1, net));
}

#[test]
fn the_clearance_field_has_copper_in_the_stroke() {
    let (mut world, library, _) = board();
    let grid = RoutingGrid::from_board(&mut world, &library, &rules(), RESOLUTION).expect("a grid");
    let field = ClearanceField::from_board(&mut world, &library, &grid);
    let on = cell(&grid, &mut world, 0.0);
    assert!(field.is_copper(on.0, on.1, 1), "the stroke is copper");
    assert!(!field.is_copper(on.0, on.1, 0), "the top has no word");
    // The field holds the metal, with no clearance grown on it.
    let near = cell(&grid, &mut world, 0.3);
    assert!(!field.is_copper(near.0, near.1, 1));
}
