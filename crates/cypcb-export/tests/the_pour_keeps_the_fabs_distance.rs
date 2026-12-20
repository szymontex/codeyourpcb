//! A poured plane keeps the distance its fabricator publishes.
//!
//! `cargo test -p cypcb-export --test the_pour_keeps_the_fabs_distance`
//!
//! `export_copper_layer`'s own doc comment has said since it was written that
//! `ExportJob` passes the fab's clearance through `export_copper_layer_with`.
//! **No caller ever did.** Every exported pour was filled with
//! `PourOptions::default()`, whose 0.3mm is deliberately generous rather than
//! published - so on a JLCPCB board, which publishes 0.254mm, every plane
//! shipped 0.046mm smaller on every edge than the house allows.
//!
//! Harmless in direction and wrong in kind: the number in the fabrication
//! files was not the number the board was checked against, and the comment
//! describing where it came from described something that did not happen.
//!
//! Measured on `examples/pour-island.cypcb` through the real command: same
//! region count, same draw count, and one region edge moving from
//! `Y19600000` to `Y19646000` - the 0.046mm.

use cypcb_core::{Nm, Point, Rect};
use cypcb_export::coords::CoordinateFormat;
use cypcb_export::gerber::export_copper_layer_with;
use cypcb_export::pour::PourOptions;
use cypcb_export::presets::from_name;
use cypcb_world::components::zone::{Zone, ZoneKind};
use cypcb_world::components::{
    FootprintRef, Layer, NetConnections, PadShape, Position, RefDes, Rotation, Value,
};
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::BoardWorld;

/// A ground plane with one pad of a different net inside it.
fn board() -> (BoardWorld, FootprintLibrary) {
    let mut world = BoardWorld::new();
    world.set_board(
        "planed".to_string(),
        (Nm::from_mm(30.0), Nm::from_mm(20.0)),
        2,
    );
    let gnd = world.intern_net("GND");
    world.intern_net("SIG");

    world.spawn_component(
        RefDes::new("R1"),
        Value::new("10k"),
        Position::from_mm(15.0, 10.0),
        Rotation::ZERO,
        FootprintRef::new("0402"),
        NetConnections::new(),
    );

    world.spawn_entity((Zone {
        bounds: Rect::new(Point::from_mm(2.0, 2.0), Point::from_mm(28.0, 18.0)),
        kind: ZoneKind::CopperPour,
        layer_mask: 0b01,
        name: Some("gnd_pour".to_string()),
        net: Some(gnd),
    },));

    (world, FootprintLibrary::new())
}

/// Every region the top copper draws, in nanometres.
fn regions(gerber: &str) -> Vec<Vec<Point>> {
    let point = |line: &str| {
        let (x, rest) = line.strip_prefix('X')?.split_once('Y')?;
        let y = rest.split('D').next()?;
        Some(Point::new(Nm(x.parse().ok()?), Nm(y.parse().ok()?)))
    };
    gerber
        .split("G36*")
        .skip(1)
        .map(|region| region.split("G37*").next().unwrap_or(""))
        .map(|body| body.lines().filter_map(point).collect())
        .collect()
}

/// How near the plane comes to a land of R1, in nanometres: the least distance
/// between an edge of a region and an edge of a land.
fn nearest(gerber: &str) -> f64 {
    let library = FootprintLibrary::new();
    let pads = &library.get("0402").expect("built in").pads;
    let regions = regions(gerber);
    assert!(regions.len() > 1, "the pads split the plane");
    let to_segment = |p: Point, a: Point, b: Point| {
        let v = |p: Point| (p.x.0 as f64, p.y.0 as f64);
        let ((px, py), (ax, ay), (bx, by)) = (v(p), v(a), v(b));
        let (dx, dy) = (bx - ax, by - ay);
        let along = ((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy).max(1.0);
        let along = along.clamp(0.0, 1.0);
        (px - ax - along * dx).hypot(py - ay - along * dy)
    };
    let mut best = f64::MAX;
    for pad in pads {
        assert_eq!(pad.shape, PadShape::Rect);
        let middle = Point::from_mm(15.0 + pad.position.x.to_mm(), 10.0 + pad.position.y.to_mm());
        let (w, h) = (pad.size.0 .0 / 2, pad.size.1 .0 / 2);
        let at = |x: i64, y: i64| Point::new(Nm(middle.x.0 + x), Nm(middle.y.0 + y));
        let land = [at(-w, -h), at(w, -h), at(w, h), at(-w, h)];
        for region in &regions {
            for i in 0..region.len() {
                let (a, b) = (region[i], region[(i + 1) % region.len()]);
                for k in 0..4 {
                    let (c, d) = (land[k], land[(k + 1) % 4]);
                    let gap = to_segment(a, c, d).min(to_segment(c, a, b));
                    best = best.min(gap);
                }
            }
        }
    }
    best
}

fn poured(clearance_mm: f64) -> String {
    let (mut world, library) = board();
    let options = PourOptions {
        clearance: Nm::from_mm(clearance_mm),
        ..Default::default()
    };
    export_copper_layer_with(
        &mut world,
        &library,
        Layer::TopCopper,
        &CoordinateFormat::FORMAT_MM_2_6,
        &options,
        cypcb_export::stamp::Stamp::UNIX_EPOCH,
    )
    .expect("the layer exports")
}

#[test]
fn the_preset_states_what_its_fab_publishes() {
    // Both houses publish 0.254mm. The cross-check against each one's design
    // rules lives in `cypcb-cli`, where both tables are visible.
    for name in ["jlcpcb", "pcbway"] {
        let preset = from_name(name).expect("the preset is there");
        assert_eq!(
            preset.pour_clearance,
            Nm::from_mm(0.254),
            "{name} keeps a different distance"
        );
    }
}

#[test]
fn a_tighter_clearance_leaves_more_copper() {
    // The whole point: the number reaches the geometry. At 0.254mm the plane
    // comes 0.046mm closer to the foreign pad than at 0.3mm, on every edge
    // that faces one.
    let generous = nearest(&poured(0.3));
    let published = nearest(&poured(0.254));
    assert!((generous - 300_000.0).abs() < 1.0, "{generous} nm");
    assert!((published - 254_000.0).abs() < 1.0, "{published} nm");
}

#[test]
fn the_pour_still_clears_the_foreign_pad() {
    // The direction that matters: tightening the clearance must not put copper
    // on the pad, at a corner of it as little as beside it.
    let gap = nearest(&poured(0.254));
    assert!(
        gap >= 254_000.0,
        "the plane comes within {gap} nm of the pad"
    );
}

/// The same board as an IPC-2581 document, filled to `clearance_mm`.
///
/// `now` is fixed so the two documents differ only where the pour does - a
/// timestamp would make any two runs differ and turn the comparison below into
/// a test of the clock.
fn handed_off(clearance_mm: f64) -> String {
    let (mut world, library) = board();
    let options = PourOptions {
        clearance: Nm::from_mm(clearance_mm),
        ..Default::default()
    };
    let (document, _warnings) = cypcb_export::ipc2581::export_ipc2581_with(
        &mut world,
        &library,
        cypcb_export::ipc2581::HouseTolerances::default(),
        cypcb_export::stamp::Stamp::UNIX_EPOCH,
        &options,
    );
    document
}

/// **The handoff document poured to the default whatever house it was for.**
/// The Gerber path has taken the fab's clearance since `ExportJob` started
/// passing it and the viewer since 2026-09-13; this was the third reader and
/// the only one a fabricator receives.
#[test]
fn the_handoff_document_pours_to_the_fabs_distance() {
    let tight = handed_off(0.254);
    let generous = handed_off(0.3);

    // The control, and it has to come first: with the stamp fixed, the same
    // clearance has to give the same document twice. Without it, "these two
    // differ" says nothing about the pour.
    assert_eq!(
        handed_off(0.254),
        tight,
        "two runs at one clearance disagree, so this comparison is measuring something else"
    );

    assert_ne!(
        tight, generous,
        "0.254mm and 0.3mm produced the same handoff document, so the figure passed in is \
         reaching no copper"
    );
}

/// **No production path may take the default, and today none does.**
///
/// Three readers of the pour's three numbers were fixed one at a time over
/// three days - `ExportJob`, then the viewer, then the IPC-2581 handoff - and
/// each looked exactly like this one before somebody read it: an entry point
/// with a documented default and a comment saying the real caller passes the
/// fab's figures. The comment on `export_copper_layer` said that for months
/// while no caller did.
///
/// So the defaulting entry point is held to having no caller outside a test.
/// The control matters more than the claim: a scan that had stopped reading
/// files would report zero callers and look exactly like a clean tree, which is
/// why the `_with` form has to be found in the same pass.
#[test]
fn no_shipping_path_pours_to_the_default() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|crates| crates.parent())
        .expect("the crate sits two levels below the repo root")
        .to_path_buf();

    fn walk(root: &std::path::Path, found: &mut Vec<(String, usize, String)>, with: &mut usize) {
        for path in cypcb_fixtures::tree::tracked_under(root.join("crates")) {
            let in_src = path
                .strip_prefix(root)
                .ok()
                .and_then(|relative| relative.components().nth(2))
                .is_some_and(|part| part.as_os_str() == "src");
            if !in_src || path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let Ok(source) = std::fs::read_to_string(&path) else {
                continue;
            };
            // Everything from `#[cfg(test)]` on is a test module, and a test
            // calling the defaulting form is the point of having one.
            let shipping = source.split("#[cfg(test)]").next().unwrap_or(&source);
            for (number, line) in shipping.lines().enumerate() {
                let text = line.trim_start();
                if text.starts_with("//") {
                    continue;
                }
                // The definition is not a call. The first run of this check
                // reported `pub fn export_copper_layer(` as a shipping caller,
                // which is the function itself.
                if text.starts_with("fn ") || text.starts_with("pub fn ") {
                    continue;
                }
                if line.contains("export_copper_layer_with(") {
                    *with += 1;
                } else if line.contains("export_copper_layer(") {
                    found.push((
                        path.display().to_string(),
                        number + 1,
                        line.trim().to_string(),
                    ));
                }
            }
        }
    }

    let mut calling_the_default = Vec::new();
    let mut calling_the_other = 0usize;
    walk(&root, &mut calling_the_default, &mut calling_the_other);

    eprintln!(
        "shipping calls to the defaulting form: {}; to the one that takes the fab's figures: \
         {calling_the_other}",
        calling_the_default.len()
    );

    assert!(
        calling_the_other > 0,
        "this scan found no call to export_copper_layer_with anywhere under crates/*/src, so it \
         has stopped reading the tree and its other answer means nothing"
    );

    assert!(
        calling_the_default.is_empty(),
        "a shipping path pours to the default instead of the fabricator's figures: \
         {calling_the_default:#?}\n\
         \n  The default is for a caller who does not know the house. A path that has a preset \
         in hand and takes it anyway ships a plane smaller on every edge than the house asked \
         for, and says nothing."
    );
}
