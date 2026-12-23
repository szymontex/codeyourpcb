//! A drilled pad opens the mask on both faces, whoever wrote it.
//!
//! `cargo test -p cypcb-cli --test a_drilled_pad_opens_the_mask_on_both_faces`
//!
//! The mask files now open the pads that list a mask layer, as `kicad-cli`
//! plots them. A pad the tool makes itself states its own: a drilled pad in
//! the language, and a KiCad through-hole pad whose file lists no layers,
//! which KiCad itself gives `*.Cu *.Mask`. Without the mask layers either of
//! them would be covered on both faces, a joint nobody can solder.

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("the crate sits two levels below the repo root")
        .to_path_buf()
}

const WRITTEN: &str = r#"version 1

board holes {
    size 20mm x 20mm
    layers 2
    fab jlcpcb
}

footprint ONE {
    description "one hole"
    courtyard 3mm x 3mm
    pad 1 circle at 0mm, 0mm size 1.7mm x 1.7mm drill 1mm
}

component J1 connector "ONE" {
    value "hole"
    at 10mm, 10mm
}
"#;

const READ: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user) (39 "F.Mask" user) (38 "B.Mask" user))
  (net 0 "")
  (footprint "ONE" (layer "F.Cu") (at 10 10)
    (property "Reference" "J1")
    (pad "1" thru_hole circle (at 0 0) (size 1.7 1.7) (drill 1)))
  (gr_rect (start 0 0) (end 20 20) (layer "Edge.Cuts") (stroke (width 0.05) (type solid)))
)
"#;

/// The top and bottom mask files of `text` saved as `file`, exported.
fn masks(who: &str, file: &str, text: &str) -> (String, String) {
    let dir = cypcb_fixtures::scratch_dir(&format!("cypcb-drilled-mask-{who}"));
    let board = dir.join(file);
    std::fs::write(&board, text).expect("the fixture is writable");
    let out = dir.join("out");
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .arg("export")
        .arg(&board)
        .arg("-o")
        .arg(&out)
        .current_dir(repo_root())
        .output()
        .expect("the binary runs");
    let said = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}");
    let stem = Path::new(file)
        .file_stem()
        .unwrap()
        .to_string_lossy()
        .to_string();
    let read = |layer: &str| {
        std::fs::read_to_string(out.join("gerber").join(format!("{stem}-{layer}.gbr")))
            .unwrap_or_else(|e| panic!("{layer}: {e}\n{said}"))
    };
    (read("F_Mask"), read("B_Mask"))
}

#[test]
fn a_drilled_pad_written_in_the_language_opens_both_faces() {
    let (top, bottom) = masks("written", "board.cypcb", WRITTEN);
    assert_eq!(top.matches("D03*").count(), 1, "{top}");
    assert_eq!(bottom.matches("D03*").count(), 1, "{bottom}");
}

#[test]
fn a_through_hole_pad_whose_file_lists_no_layers_opens_both_faces() {
    let (top, bottom) = masks("read", "board.kicad_pcb", READ);
    assert_eq!(top.matches("D03*").count(), 1, "{top}");
    assert_eq!(bottom.matches("D03*").count(), 1, "{bottom}");
}
