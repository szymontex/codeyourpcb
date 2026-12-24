//! Footprint library with data structures and lookup.

use std::collections::HashMap;

use bevy_ecs::prelude::Resource;

use cypcb_core::{Nm, Point, Rect};

use crate::components::{place_pad, rotate_about_origin, Layer, PadShape, Rotation};

/// A single pad definition within a footprint.
///
/// Pads define the conductive areas where components connect to the PCB.
/// Each pad has a number/name, shape, position relative to the footprint
/// origin, size, optional drill (for through-hole), and layer information.
///
/// # Examples
///
/// ```
/// use cypcb_world::footprint::PadDef;
/// use cypcb_world::components::{PadShape, Layer, Rotation};
/// use cypcb_core::{Nm, Point};
///
/// // SMD pad (no drill)
/// let smd_pad = PadDef {
///     number: "1".into(),
///     shape: PadShape::Rect,
///     position: Point::from_mm(-0.5, 0.0),
///     size: (Nm::from_mm(0.6), Nm::from_mm(0.5)),
///     drill: None,
///     slot: None,
///     layers: vec![Layer::TopCopper, Layer::TopPaste, Layer::TopMask],
///     mask_margin: None,
///     paste: Default::default(),
///     clearance: None,
///     drawn: Vec::new(),
///     rotation: Rotation::ZERO,
///     hole_offset: None,
/// };
///
/// // Through-hole pad (with drill)
/// let tht_pad = PadDef {
///     number: "1".into(),
///     shape: PadShape::Circle,
///     position: Point::from_mm(0.0, 0.0),
///     size: (Nm::from_mm(1.8), Nm::from_mm(1.8)),
///     drill: Some(Nm::from_mm(1.0)),
///     slot: None,
///     layers: vec![Layer::TopCopper, Layer::BottomCopper],
///     mask_margin: None,
///     paste: Default::default(),
///     clearance: None,
///     drawn: Vec::new(),
///     rotation: Rotation::ZERO,
///     hole_offset: None,
/// };
/// ```
#[derive(Debug, Clone)]
pub struct PadDef {
    /// Pad number/name (e.g., "1", "2", "A1", "VCC").
    pub number: String,
    /// Pad shape.
    pub shape: PadShape,
    /// Position relative to footprint origin.
    pub position: Point,
    /// Pad size as (width, height) in nanometers.
    pub size: (Nm, Nm),
    /// Drill diameter for through-hole pads (None for SMD).
    ///
    /// For a slot this is the narrow dimension, which is what every rule
    /// about a drill means: the smallest bit the fab has to own, the width
    /// the plating has to reach down, the wall a router bit can break into.
    pub drill: Option<Nm>,
    /// The hole's full size when it is a slot rather than a round hole.
    ///
    /// `(width, height)` in the pad's own frame, exactly as KiCad writes
    /// `(drill oval 2.4 1.0)`, so the pair survives a round trip. `None` is a
    /// round hole, which is nearly every hole on nearly every board.
    ///
    /// A slot is milled rather than drilled, and it is not a detail: a USB
    /// connector, a barrel jack and a latching header all hold themselves to
    /// the board through one. A slot delivered as a round hole is a part that
    /// does not fit and a board that is scrap, so nothing downstream may
    /// quietly round it - the drill file writes the routed path and the KiCad
    /// file writes the oval back.
    pub slot: Option<(Nm, Nm)>,
    /// Layers this pad appears on.
    pub layers: Vec<Layer>,
    /// How far the solder mask opening runs past this pad's copper, when the
    /// pad states its own figure.
    ///
    /// `None` is the ordinary case: the opening is the board's expansion, one
    /// figure from the fabricator's table for every pad on it. A pad states
    /// its own when the part needs one - KiCad writes
    /// `(solder_mask_margin 0.1016)` inside the pad, which is 4 mil, and a
    /// through-hole connector's pads carry it so the mask does not creep onto
    /// copper a hand-soldered joint has to wet.
    ///
    /// Measured 2026-08-31 across the KiCad files in this repository: **124
    /// pads of 2623 state one**, all of them in the footprint library under
    /// `viewer/svg-pcb/kicad-components`. Dropped until now, so those pads
    /// were exported with the board's figure instead of their own.
    pub mask_margin: Option<Nm>,
    /// How far the solder paste opening runs past this pad's copper, as far
    /// as the pad, or its part for it, states; see
    /// [`PasteMargin`](crate::components::PasteMargin). Nothing stated is the
    /// ordinary case, and the board's figure or the fabricator's decides.
    pub paste: crate::components::PasteMargin,
    /// How far other copper has to keep from this pad, when the pad or its
    /// footprint states its own figure.
    ///
    /// `None` is the ordinary case: the pad asks what its net asks, and the
    /// board's floor below that. KiCad writes `(clearance 0.25)` inside a pad,
    /// or inside a footprint for every pad that states none, and the figure
    /// stands in for the net's: "a blank pad clearance will cause the pad
    /// clearance to be inherited from any clearance override set on the
    /// footprint, or the board's design rules and netclass rules if the
    /// footprint clearance is also empty" (KiCad 9 manual, pad properties).
    /// Two pieces of copper keep the larger of what each asks, and no figure
    /// goes under the board's floor.
    ///
    /// Measured 2026-12-22 on the 132 KiCad boards the checker is compared
    /// on: 12 state one on a footprint, 16 on 69 pads.
    pub clearance: Option<Nm>,
    /// Copper drawn on the pad beside its shape, in the pad's own frame.
    ///
    /// Empty is nearly every pad: the shape is all the copper there is. KiCad's
    /// `custom` pad is an anchor with copper drawn on it, and the drawn copper
    /// is copper the fabricator etches; see [`DrawnCopper`].
    pub drawn: Vec<super::DrawnCopper>,
    /// How far this pad is turned inside its footprint, before the part is
    /// turned on the board.
    ///
    /// `ZERO` is nearly every pad. A pad states one when the part holds a pad
    /// across its own axes: a pin header drawn with its pads long in y, a
    /// module whose castellations run down one edge. KiCad writes it as the
    /// third number of the pad's `(at x y angle)`, and dropping it lays the
    /// pad down across its neighbours - `fab-1X04` imported without it put
    /// four 1.524 by 3.048 pads 2.54 apart lying long in x, each one running
    /// 0.508 into the next (measured 2026-09-26).
    pub rotation: Rotation,
    /// Where the hole is in the pad, as its centre minus the pad's centre,
    /// in the pad's own frame before the pad's turn - the frame the slot is
    /// stated in. `None` is the hole in the middle of its copper, which is
    /// nearly every hole.
    ///
    /// Not every land has its hole in the middle: a TO-92 for hand soldering
    /// puts the hole 0.4mm off the middle of a 1.1 by 1.8mm land, and the
    /// hole is what the drill, the annular ring and the neighbouring hole
    /// all measure from. EasyEDA states it as `holeCenter`, the hole's own
    /// coordinates (the format document, read 2026-10-11). KiCad states the
    /// opposite thing, the copper's offset from the hole: `(drill 0.75
    /// (offset 0 0.4))` leaves the hole at the pad's `(at)` and puts the copper
    /// at `at` plus the offset turned by the pad's angle (`PAD::ShapePos`,
    /// `pcbnew/pad.cpp`; KiCad master, read 2026-10-11), so the importer keeps
    /// the copper where it stands and records this as the offset negated.
    /// Dropped by both importers until now: the Gerber copper of a KiCad pad
    /// with one landed on the hole, 0.4mm from where the board has it, and
    /// the drill file of an EasyEDA one put the hole in the middle of the pad.
    pub hole_offset: Option<Point>,
}

/// One pad as it lands on the board: where, what shape, and how big along the
/// board's own axes.
///
/// A footprint states its pads in its own frame; a part is placed turned. The
/// Gerber writers, the checker and the viewer all need the turned pad, and
/// each used to turn it - or not - by itself. The Gerber writers did not:
/// they flashed an 0805 turned 90 degrees with the aperture of the unturned
/// part, 1.0 wide and 1.45 tall where the copper is 1.45 wide and 1.0 tall,
/// while the checker swapped the two and passed a board nobody was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PadOutline {
    /// The pad's centre on the board.
    pub centre: Point,
    /// The pad's shape.
    pub shape: PadShape,
    /// Width along the board's x, height along its y, once every quarter turn
    /// of the part is taken up by swapping the pad's own two sides.
    pub size: (Nm, Nm),
    /// The whole turn that stood the pad up: the part's and the pad's own
    /// added together. The sides above have the quarter turns of it absorbed
    /// by their swap; this carries the angle itself, because a rectangle
    /// stood at, say, 30 degrees is not any width by any height a plain
    /// aperture can flash - the copper lands tilted, and a writer that drops
    /// the angle draws a pad the board never had (measured 2026-10-07: a
    /// 2 by 1mm pad at 30 degrees exports 46 percent of its copper in the
    /// wrong place).
    pub turn: Rotation,
}

impl PadDef {
    /// The convex pieces of the copper drawn on the pad, placed for a part at
    /// `position` turned `degrees`: each point the way the corners of the
    /// pad's own shape are placed, by the part's turn and then the pad's.
    /// Empty for nearly every pad. The checker, the index and the router all
    /// place drawn copper through here.
    pub fn placed_drawn(&self, position: Point, degrees: f64) -> Vec<super::ConvexPiece> {
        self.placed(position, degrees, super::DrawnCopper::convex_pieces)
    }

    /// The same copper in as few convex pieces as it allows
    /// ([`super::DrawnCopper::convex_parts`]): what the files and the pour's
    /// cut are written from.
    pub fn placed_drawn_parts(&self, position: Point, degrees: f64) -> Vec<super::ConvexPiece> {
        self.placed(position, degrees, super::DrawnCopper::convex_parts)
    }

    fn placed(
        &self,
        position: Point,
        degrees: f64,
        pieces: fn(&super::DrawnCopper) -> Vec<super::ConvexPiece>,
    ) -> Vec<super::ConvexPiece> {
        if self.drawn.is_empty() {
            return Vec::new();
        }
        let rotation = Rotation::from_degrees(degrees);
        let centre = place_pad(position, self.position, rotation);
        let turn = Rotation(rotation.0 + self.rotation.0);
        self.drawn
            .iter()
            .flat_map(pieces)
            .map(|piece| super::ConvexPiece {
                core: piece
                    .core
                    .iter()
                    .map(|&corner| place_pad(centre, corner, turn))
                    .collect(),
                radius: piece.radius,
            })
            .collect()
    }

    /// Check if this is an SMD pad (no drill hole).
    #[inline]
    pub fn is_smd(&self) -> bool {
        self.drill.is_none()
    }

    /// Check if this is a through-hole pad (has drill hole).
    #[inline]
    pub fn is_through_hole(&self) -> bool {
        self.drill.is_some()
    }

    /// A drilled hole with no copper on any layer: a mounting hole, a tooling
    /// hole, a slot for a connector's latch.
    ///
    /// This is not a flag somebody has to remember to set. A hole with copper
    /// around it is plated by definition and a hole without copper cannot be,
    /// so the geometry already says which it is. KiCad calls it
    /// `np_thru_hole`; the importer drops the copper layers off such a pad and
    /// this reads the result back.
    ///
    /// It matters to three places that would otherwise get it wrong: the drill
    /// file, which must list it separately or the fabricator plates it - an
    /// M3 hole comes back a tenth of a millimetre narrower and shorted to
    /// whatever copper it touches; the copper layers, which must not flash a
    /// pad there; and the router, which must still treat it as solid, because
    /// a hole with no copper is still a hole.
    #[inline]
    pub fn is_non_plated(&self) -> bool {
        self.drill.is_some() && !self.layers.iter().any(|layer| layer.is_copper())
    }

    /// Every copper layer this pad has copper on, in the bits
    /// [`Layer::to_copper_mask`] uses.
    ///
    /// A plated hole is copper on every layer it is drilled through, and a
    /// pad's hole goes through the whole board, so a through-hole pad is
    /// copper on every copper layer the board has - the same answer
    /// [`Via::copper_mask`](crate::components::trace::Via::copper_mask) gives
    /// a Top-to-Bottom via. KiCad writes such a pad `(layers "*.Cu" ...)`,
    /// which its file format documents as "all of the copper layers", and the
    /// importer can only spell that as `TopCopper` and `BottomCopper` because
    /// it does not know the layer count. Every question about where a pad's
    /// copper is - the router's grid, the checks, the copper files - is
    /// answered here; until 2026-09-25 each read `layers` itself, the router
    /// ended traces on an inner layer at a through-hole pad and the checks
    /// reported the pin as reached by nothing.
    ///
    /// An SMD pad is the copper layers it lists. A hole with no copper is
    /// none. The layers a board does not have hold no copper for these bits
    /// to meet.
    pub fn copper_mask(&self) -> u32 {
        if self.is_non_plated() {
            return 0;
        }
        if self.is_through_hole() {
            return Layer::TopCopper.to_copper_mask()
                | Layer::BottomCopper.to_copper_mask()
                | (0u8..30).fold(0, |mask, n| mask | Layer::Inner(n).to_copper_mask());
        }
        self.layers
            .iter()
            .fold(0, |mask, layer| mask | layer.to_copper_mask())
    }

    /// Whether this pad is on `layer`: for a copper layer, by
    /// [`PadDef::copper_mask`]; for any other layer, by the list.
    pub fn is_on(&self, layer: Layer) -> bool {
        match layer.to_copper_mask() {
            0 => self.layers.contains(&layer),
            bit => self.copper_mask() & bit != 0,
        }
    }

    /// Whether this hole is a slot: milled along its length, not drilled.
    ///
    /// A pair that is square is a round hole written the long way, so it is
    /// not one - `(drill oval 1.0 1.0)` is a 1mm drill and saying otherwise
    /// would send a routing path to the fab for a hole a bit makes in one hit.
    #[inline]
    pub fn is_slot(&self) -> bool {
        matches!(self.slot, Some((width, height)) if width != height)
    }

    /// This pad as it lands on the board, for a part at `at` turned `rotation`.
    ///
    /// The one place a pad is turned: the position through [`place_pad`] by
    /// the part's turn alone, since the pad turns about its own centre; the
    /// sides swapped for every odd quarter turn of the part's turn and the
    /// pad's own [`rotation`](Self::rotation) added together, and the whole
    /// of that turn kept in [`PadOutline::turn`]. A writer that can only
    /// flash an axis-aligned figure reads `size` and is done - the swap has
    /// already taken up its quarter turns. A writer that can stand a figure
    /// at an angle - the Gerber aperture macro - reads `turn` too and tilts
    /// the pad by the turn left over above its quarter turns.
    pub fn outline(&self, at: Point, rotation: Rotation) -> PadOutline {
        let turn = (rotation.0 + self.rotation.0).rem_euclid(360_000);
        let (width, height) = self.size;
        let size = if (turn / 90_000) % 2 == 1 {
            (height, width)
        } else {
            (width, height)
        };
        PadOutline {
            centre: place_pad(at, self.position, rotation),
            shape: self.shape,
            size,
            turn: Rotation::from_millidegrees(turn),
        }
    }

    /// The hole's centre in the footprint's frame: the pad's position, moved
    /// by [`hole_offset`](Self::hole_offset) turned by the pad's own
    /// [`rotation`](Self::rotation). The one place the offset is applied - the
    /// drill writers, the documents that place a hole and the checker all read
    /// it from here, directly or through [`hole`](Self::hole).
    #[inline]
    pub fn hole_centre(&self) -> Point {
        match self.hole_offset {
            None => self.position,
            Some(offset) => {
                let turned = rotate_about_origin(offset, self.rotation.to_degrees());
                Point::new(
                    Nm(self.position.x.0 + turned.x.0),
                    Nm(self.position.y.0 + turned.y.0),
                )
            }
        }
    }

    /// Half the distance the milling bit travels, in the footprint's frame.
    ///
    /// A slot `(w, h)` is cut with a bit the width of its narrow dimension
    /// moving along the long one, so the bit's centre stops half a bit short
    /// of each end and the travel is `long - narrow`, along the pad's own
    /// axes turned by the pad's own [`rotation`](Self::rotation). The two ends
    /// of the hole are the pad's position plus and minus this.
    ///
    /// `None` for a round hole, whose two ends are the same point. It lives
    /// here rather than in the drill writer because the checker needs the same
    /// two ends: a hole measured at its centre is up to its own length wrong
    /// about how close it is to anything.
    #[inline]
    pub fn slot_half_travel(&self) -> Option<Point> {
        Some(rotate_about_origin(
            self.slot_half_travel_in_the_pad_frame()?,
            self.rotation.to_degrees(),
        ))
    }

    /// The same half travel along the pad's own axes, before the pad's own
    /// turn: the frame [`hole_offset`](Self::hole_offset) and the pad's size
    /// are stated in.
    pub fn slot_half_travel_in_the_pad_frame(&self) -> Option<Point> {
        let (width, height) = self.slot?;
        if width == height {
            return None;
        }
        Some(if width > height {
            Point::new(Nm((width.0 - height.0) / 2), Nm(0))
        } else {
            Point::new(Nm(0), Nm((height.0 - width.0) / 2))
        })
    }

    /// The hole as the path of the bit's centre, in the footprint's frame,
    /// and the bit's radius: the pad's position twice for a round hole, the
    /// two ends of the travel for a slot. `None` for a pad with no hole.
    ///
    /// The checker's hole-to-hole rule and the router's via optimizer both
    /// read a pin's hole here, so the two cannot disagree on where it is or
    /// how wide it is. The optimizer used to know pads only as copper, and
    /// moved a via 0.40mm from a pin's hole the checker then reported.
    pub fn hole(&self) -> Option<(Point, Point, Nm)> {
        let drill = self.drill?;
        let half = self.slot_half_travel().unwrap_or(Point::ORIGIN);
        let centre = self.hole_centre();
        let (x, y) = (centre.x.0, centre.y.0);
        Some((
            Point::new(Nm(x - half.x.0), Nm(y - half.y.0)),
            Point::new(Nm(x + half.x.0), Nm(y + half.y.0)),
            Nm(drill.0 / 2),
        ))
    }
}

impl Footprint {
    /// The box the spatial index holds the part by: its courtyard, grown to
    /// take in the copper drawn on its pads where that reaches past it.
    ///
    /// A courtyard a file states, or one derived from the pads' own shapes,
    /// need not cover a bar drawn out from an anchor; two parts whose drawn
    /// copper meets beyond both courtyards were never put to the checker as a
    /// pair.
    pub fn indexed_box(&self) -> Rect {
        self.pads.iter().fold(self.courtyard, |acc, pad| {
            pad.placed_drawn(Point::ORIGIN, 0.0)
                .into_iter()
                .fold(acc, |acc, piece| {
                    piece.core.iter().fold(acc, |acc, &at| {
                        acc.union(&Rect::from_center_half_size(at, piece.radius, piece.radius))
                    })
                })
        })
    }

    /// Whether this footprint is mechanical: a mounting hole, a tooling hole,
    /// a fiducial-free bracket cutout - something the board carries but nobody
    /// solders.
    ///
    /// True when it has no copper anywhere. Such a part must not reach a bill
    /// of materials, where it becomes a line somebody is asked to buy, and
    /// must not reach a placement file, where a machine is asked to put a hole
    /// on the board.
    pub fn is_mechanical(&self) -> bool {
        !self.pads.is_empty()
            && self
                .pads
                .iter()
                .all(|pad| !pad.layers.iter().any(|layer| layer.is_copper()))
    }
}

/// A piece of silkscreen artwork, in footprint coordinates.
///
/// What a fabricator prints as the legend: outlines, polarity marks, pin-one
/// dots. Held per footprint because that is where it comes from - a courtyard
/// outline is what the exporter can derive, artwork is what a real footprint
/// carries.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SilkShape {
    /// A straight line of the given width.
    Segment {
        /// One end.
        start: Point,
        /// The other end.
        end: Point,
        /// Stroke width.
        width: Nm,
    },
    /// A circle outline of the given stroke width.
    Circle {
        /// Centre.
        centre: Point,
        /// Radius to the centre of the stroke.
        radius: Nm,
        /// Stroke width.
        width: Nm,
    },
}

impl SilkShape {
    /// The stroke width, whatever the shape.
    #[inline]
    pub fn width(&self) -> Nm {
        match self {
            SilkShape::Segment { width, .. } | SilkShape::Circle { width, .. } => *width,
        }
    }
}

/// A complete footprint definition.
///
/// A footprint represents the physical landing pattern for a component,
/// including all pads, their positions, and bounding boxes.
///
/// # Examples
///
/// ```
/// use cypcb_world::footprint::FootprintLibrary;
///
/// let lib = FootprintLibrary::new();
/// let fp = lib.get("0402").unwrap();
///
/// println!("Footprint: {}", fp.name);
/// println!("Description: {}", fp.description);
/// println!("Pads: {}", fp.pads.len());
/// ```
#[derive(Debug, Clone)]
pub struct Footprint {
    /// Footprint name/identifier (e.g., "0402", "DIP-8", "SOIC-8").
    pub name: String,
    /// Human-readable description.
    pub description: String,
    /// Pad definitions.
    pub pads: Vec<PadDef>,
    /// Bounding box of the component body.
    pub bounds: Rect,
    /// Assembly courtyard: everything the placed part occupies, plus the
    /// excess a placement machine needs to work.
    ///
    /// Per IPC-7351 that is the body **and the land pattern** - the pads are
    /// part of what the part occupies. Build it with
    /// [`Footprint::with_ipc_courtyard`] rather than by hand; a courtyard
    /// derived from the body alone is smaller than the copper it is supposed
    /// to enclose, and everything that reasons about the space a part takes
    /// reads this rectangle.
    pub courtyard: Rect,
    /// Silkscreen artwork, in footprint coordinates.
    ///
    /// Empty means the footprint says nothing about its legend, and the only
    /// ink the exporter draws is the courtyard outline. A part fetched from a
    /// supplier arrives with real artwork, and this is where it survives.
    pub silk: Vec<SilkShape>,
    /// The point a pick-and-place file gives for this part, when the
    /// footprint says which and does not leave it to the kind of part.
    ///
    /// `None` is what nearly every footprint has: a surface-mount part is
    /// placed by its origin and a through-hole part by the middle of its pads
    /// (see [`Footprint::placement_centre`]). A footprint that states one is
    /// placed by that, whichever kind it is.
    pub placement_origin: Option<PlacementOrigin>,
}

/// Which point of a footprint a pick-and-place file places the part by.
///
/// The two answers the Fabrication Toolkit for KiCad lets a footprint give in
/// its `FT Origin` field (`plugins/process.py` at commit 642b069c, read
/// 2026-10-12): `Anchor` and `Center`. The plugin takes the field's text
/// stripped and capitalised, so `center`, `CENTER` and ` Center ` all count,
/// and anything else is ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementOrigin {
    /// The footprint's origin, whatever the pads are doing.
    Anchor,
    /// The middle of the box the pads span.
    PadsCentre,
}

impl PlacementOrigin {
    /// The origin a field's text asks for, if it asks for one.
    ///
    /// Read the way the plugin reads it: stripped, then compared as
    /// `Anchor` or `Center` once capitalised.
    pub fn from_field(text: &str) -> Option<PlacementOrigin> {
        let text = text.trim().to_lowercase();
        match text.as_str() {
            "anchor" => Some(PlacementOrigin::Anchor),
            "center" => Some(PlacementOrigin::PadsCentre),
            _ => None,
        }
    }

    /// The field text that states this origin, as the plugin spells it.
    pub fn field_text(self) -> &'static str {
        match self {
            PlacementOrigin::Anchor => "Anchor",
            PlacementOrigin::PadsCentre => "Center",
        }
    }
}

/// Courtyard excess per side, per IPC-7351B nominal density.
///
/// The clearance a placement machine needs around everything the part
/// occupies, measured from the outside of the land pattern rather than from
/// the body.
pub const IPC_COURTYARD_EXCESS: Nm = Nm(250_000);

impl Footprint {
    /// Set the courtyard to enclose the body and every pad, plus
    /// [`IPC_COURTYARD_EXCESS`].
    ///
    /// The built-in footprints each derived their own courtyard from the body,
    /// which is smaller than the land pattern on every two-terminal chip part
    /// there is: an 0805's body is 2.0mm wide and its pads span 2.9mm, so the
    /// courtyard stopped 0.2mm inside its own copper on each side. Two
    /// consumers were reading that box and believing it - `courtyard-clearance`
    /// as the space a part needs, and `silk_text` as the height a designator
    /// has to clear - so both under-reported by the same 0.2mm.
    ///
    /// A footprint with no pads keeps a courtyard around its body alone, which
    /// is all a mechanical part has.
    #[must_use]
    pub fn with_ipc_courtyard(mut self) -> Self {
        let mut min_x = self.bounds.min.x.raw();
        let mut min_y = self.bounds.min.y.raw();
        let mut max_x = self.bounds.max.x.raw();
        let mut max_y = self.bounds.max.y.raw();

        for pad in &self.pads {
            let half_width = pad.size.0.raw() / 2;
            let half_height = pad.size.1.raw() / 2;
            min_x = min_x.min(pad.position.x.raw() - half_width);
            min_y = min_y.min(pad.position.y.raw() - half_height);
            max_x = max_x.max(pad.position.x.raw() + half_width);
            max_y = max_y.max(pad.position.y.raw() + half_height);
        }

        let excess = IPC_COURTYARD_EXCESS.raw();
        self.courtyard = Rect::new(
            Point::new(Nm(min_x - excess), Nm(min_y - excess)),
            Point::new(Nm(max_x + excess), Nm(max_y + excess)),
        );
        self
    }

    /// The point a pick-and-place file gives for this part, in footprint
    /// coordinates.
    ///
    /// The assembler asks for "the component centroid" and does not define
    /// it; for KiCad files it points at the Fabrication Toolkit plugin
    /// (guide read 2026-09-26), so this follows that plugin
    /// (`plugins/process.py` at commit 642b069c, read 2026-09-26):
    ///
    /// - "if attributes & pcbnew.FP_SMD: origin_type = 'Anchor'" - a
    ///   surface-mount part is placed by its origin. KLC F6.2 (read
    ///   2026-09-26) puts that origin on the body: "For most standard
    ///   components, the anchor should generally be located on the centroid
    ///   of the component body."
    /// - "else: origin_type = 'Center'", and the centre is the pads'
    ///   bounding box: "get bounding box based on pads only to ignore
    ///   non-copper layers" ... "position = bbox.GetCenter()". A
    ///   through-hole part's origin sits on pin 1 (KLC F7.2), not in its
    ///   middle.
    /// - With no pads the plugin falls back to the origin.
    /// - A footprint can override both: "origin_type_override" is read from
    ///   its `FT Origin` field (then `Origin`) and applied "if
    ///   origin_type_override in ['Anchor', 'Center']". That is
    ///   [`Footprint::placement_origin`], and it wins over the kind of part.
    ///   The plugin's `FT Position Offset` field, which moves the point by a
    ///   figure, is not carried.
    ///
    /// Which kind a part is comes from [`Footprint::is_surface_mount`], not
    /// from a stored attribute. The box is every pad's `size` rectangle about
    /// its centre, holes without copper included, as the plugin's `Pads()`
    /// includes them.
    pub fn placement_centre(&self) -> Point {
        let by_pads = match self.placement_origin {
            Some(PlacementOrigin::Anchor) => false,
            Some(PlacementOrigin::PadsCentre) => true,
            None => !self.is_surface_mount(),
        };
        if by_pads {
            self.pads_centre()
        } else {
            Point::ORIGIN
        }
    }

    /// The middle of the box every pad's `size` rectangle spans, about its
    /// centre; the origin when there are no pads.
    fn pads_centre(&self) -> Point {
        if self.pads.is_empty() {
            return Point::ORIGIN;
        }
        let mut min_x = i64::MAX;
        let mut min_y = i64::MAX;
        let mut max_x = i64::MIN;
        let mut max_y = i64::MIN;
        for pad in &self.pads {
            let half_width = pad.size.0.raw() / 2;
            let half_height = pad.size.1.raw() / 2;
            min_x = min_x.min(pad.position.x.raw() - half_width);
            min_y = min_y.min(pad.position.y.raw() - half_height);
            max_x = max_x.max(pad.position.x.raw() + half_width);
            max_y = max_y.max(pad.position.y.raw() + half_height);
        }
        Point::new(Nm((min_x + max_x) / 2), Nm((min_y + max_y) / 2))
    }

    /// Whether this part is surface-mount: it has a copper pad without a
    /// hole and no plated hole.
    ///
    /// Read from the pads the way KiCad derives a footprint's likely type
    /// (`FOOTPRINT::GetLikelyAttribute`, read 2026-09-26): a plated hole makes
    /// the part through-hole even beside surface pads - "Footprints with
    /// plated through-hole pads should usually be marked through hole even if
    /// they also have SMD" - and a hole with no copper, a locating peg,
    /// counts for neither.
    pub fn is_surface_mount(&self) -> bool {
        let plated_hole = self
            .pads
            .iter()
            .any(|pad| pad.drill.is_some() && !pad.is_non_plated());
        let surface_pad = self
            .pads
            .iter()
            .any(|pad| pad.drill.is_none() && pad.layers.iter().any(|layer| layer.is_copper()));
        surface_pad && !plated_hole
    }

    /// This footprint with its courtyard grown, only if it has to, until it
    /// holds every pad.
    ///
    /// For a footprint a test builds by hand, whose courtyard was never
    /// written to enclose anything: the box the test happened to draw is kept
    /// when it already holds its pads, and widened by no more than the copper
    /// needs when it does not. It is not [`Footprint::with_ipc_courtyard`],
    /// which also adds the excess and so changes a courtyard that was fine;
    /// a test that stands on a courtyard's size asserts on the one it drew.
    pub fn with_courtyard_holding_its_pads(mut self) -> Self {
        let mut court = self.courtyard;
        for pad in &self.pads {
            let (width, height) = pad.outline(Point::ORIGIN, Rotation::ZERO).size;
            court = court.union(&Rect::from_center_size(pad.position, (width, height)));
        }
        self.courtyard = court;
        self
    }

    /// This footprint, after checking that no pad leaves its courtyard.
    ///
    /// For a footprint a test builds. The tests of this repository define a
    /// good many by hand, and the corpus that reads every footprint the
    /// repository holds in a file cannot see those; a test that builds one
    /// through this says so at the line that builds it, and
    /// `every_footprint_a_test_defines_is_accounted_for` fails on a literal
    /// that goes through neither this nor [`Footprint::pads_outside_courtyard_because`].
    ///
    /// # Panics
    ///
    /// Naming the footprint and each pad that reaches past the courtyard.
    #[track_caller]
    pub fn expect_pads_in_courtyard(self) -> Self {
        let outside: Vec<String> = self
            .pads_outside_courtyard()
            .iter()
            .map(|(pad, reach)| format!("pad {} by {} nm", pad.number, reach.raw()))
            .collect();
        assert!(
            outside.is_empty(),
            "footprint {:?} has pads outside its courtyard: {}",
            self.name,
            outside.join(", ")
        );
        self
    }

    /// This footprint, for a test whose courtyard is wrong on purpose, after
    /// checking that it still is.
    ///
    /// The reason is the test's own account of why the courtyard is not
    /// enclosing the copper - usually that the rule under test is the one that
    /// reports it. Checking that a pad does reach out keeps the account true:
    /// a courtyard someone later corrects fails here, and the exemption goes
    /// with it instead of staying behind as a claim nothing reads.
    ///
    /// # Panics
    ///
    /// When the reason is empty, or when no pad leaves the courtyard.
    #[track_caller]
    pub fn pads_outside_courtyard_because(self, reason: &str) -> Self {
        assert!(
            !reason.trim().is_empty(),
            "footprint {:?}: an exemption without a reason",
            self.name
        );
        assert!(
            !self.pads_outside_courtyard().is_empty(),
            "footprint {:?} is exempt because {reason:?}, but every pad is inside its courtyard now",
            self.name
        );
        self
    }

    /// Pads whose copper reaches past the courtyard, each with how far it
    /// reaches, in pad order.
    ///
    /// The courtyard is everything the part occupies, and per IPC-7351 that
    /// includes the land pattern. A pad outside it is copper that no reader of
    /// the courtyard knows about: the spatial index, `courtyard-clearance` and
    /// the placer all take the box at its word. A pad is measured as the
    /// rectangle `size` wide and high about its centre. That holds a round or
    /// oblong pad and is exact for a square one, with its sides taken along
    /// the footprint's axes once the pad's own turn is taken up.
    pub fn pads_outside_courtyard(&self) -> Vec<(&PadDef, Nm)> {
        let court = self.courtyard;
        self.pads
            .iter()
            .filter_map(|pad| {
                let (width, height) = pad.outline(Point::ORIGIN, Rotation::ZERO).size;
                let half_w = width.raw() / 2;
                let half_h = height.raw() / 2;
                let x = pad.position.x.raw();
                let y = pad.position.y.raw();
                let reach = [
                    court.min.x.raw() - (x - half_w),
                    (x + half_w) - court.max.x.raw(),
                    court.min.y.raw() - (y - half_h),
                    (y + half_h) - court.max.y.raw(),
                ]
                .into_iter()
                .max()
                .unwrap_or(0);
                (reach > 0).then_some((pad, Nm(reach)))
            })
            .collect()
    }

    /// The number `number` was drawn with: `1` for the `_1_2` of a pad that
    /// shares its number with others and not its net.
    ///
    /// A net is on a pin name here, and KiCad puts it on the pad. Pads drawn
    /// with one number on several nets are told apart on the way in, the first
    /// net's keeping the number and the others' named `_1_2`, `_1_3`. To KiCad
    /// they are still one pad (`PAD::SameLogicalPadAs`, `pad.h`): drawn over each
    /// other they are one land, and no web is missing between them. A name whose
    /// number no pad of the footprint has is nobody's second.
    pub fn drawn_number<'a>(&self, number: &'a str) -> &'a str {
        let parts = number.strip_prefix('_').and_then(|n| n.rsplit_once('_'));
        match parts {
            Some((shared, nth))
                if nth.parse::<usize>().is_ok() && self.get_pad(shared).is_some() =>
            {
                shared
            }
            _ => number,
        }
    }

    /// Get a pad by its number/name.
    pub fn get_pad(&self, number: &str) -> Option<&PadDef> {
        self.pads.iter().find(|p| p.number == number)
    }

    /// Get the number of pads.
    #[inline]
    pub fn pad_count(&self) -> usize {
        self.pads.len()
    }
}

/// Library of known footprints.
///
/// The library is pre-populated with common SMD and through-hole footprints.
/// Custom footprints can be registered using [`register`](FootprintLibrary::register).
///
/// # Examples
///
/// ```
/// use cypcb_world::footprint::FootprintLibrary;
///
/// let lib = FootprintLibrary::new();
///
/// // Look up built-in footprints
/// assert!(lib.get("0402").is_some());
/// assert!(lib.get("0603").is_some());
/// assert!(lib.get("DIP-8").is_some());
///
/// // Iterate over all footprints
/// for (name, fp) in lib.iter() {
///     println!("{}: {} pads", name, fp.pads.len());
/// }
/// ```
/// Stored in the board world as a resource so every consumer - DRC rules,
/// export, the renderer - resolves pads through the same table, including the
/// footprints a design defines inline.
#[derive(Debug, Default, Clone, Resource)]
pub struct FootprintLibrary {
    footprints: HashMap<String, Footprint>,
    /// Footprints registered from a design source, mapped to whatever entry they
    /// shadowed, so [`clear_design`](FootprintLibrary::clear_design) can undo them.
    design_defined: HashMap<String, Option<Footprint>>,
    /// Names a source was asked for and could not be read, with why. The sync
    /// reports these instead of an unknown footprint: the name may well be in
    /// a file nobody could open.
    unreadable: HashMap<String, String>,
    /// Names a source holds more than once, with each one it could mean.
    /// The sync reports these: the source does not pick one for the design.
    ambiguous: HashMap<String, Vec<String>>,
    /// Names a source resolved, with the full name of what it found, when
    /// the design wrote it shorter.
    spelled_out: HashMap<String, String>,
}

impl FootprintLibrary {
    /// Create a new footprint library with built-in footprints.
    pub fn new() -> Self {
        let mut lib = Self::default();
        lib.register_builtin_smd();
        lib.register_builtin_tht();
        lib.register_builtin_gullwing();
        lib.register_builtin_mounting();
        lib
    }

    /// Look up a footprint by name.
    ///
    /// Returns `None` if the footprint is not found.
    pub fn get(&self, name: &str) -> Option<&Footprint> {
        self.footprints.get(name)
    }

    /// Register a new footprint in the library.
    ///
    /// If a footprint with the same name already exists, it is replaced.
    pub fn register(&mut self, footprint: Footprint) {
        self.footprints.insert(footprint.name.clone(), footprint);
    }

    /// Register a footprint that came from the design source rather than the
    /// built-in set.
    ///
    /// Design-defined footprints are tracked so that [`clear_design`](FootprintLibrary::clear_design)
    /// can undo them on the next sync. Without that, a footprint deleted from the
    /// source would keep resolving from a previous sync, and one that shadowed a
    /// built-in would hide it forever.
    ///
    /// # Examples
    ///
    /// ```
    /// use cypcb_world::footprint::{Footprint, FootprintLibrary};
    /// use cypcb_core::{Point, Rect};
    ///
    /// let empty = Rect::new(Point::ORIGIN, Point::ORIGIN);
    /// let mut lib = FootprintLibrary::new();
    /// lib.register_design(Footprint {
    ///     placement_origin: None,
    ///     name: "MY_PART".to_string(),
    ///     description: String::new(),
    ///     pads: Vec::new(),
    ///     bounds: empty,
    ///     courtyard: empty,
    ///     silk: Vec::new(),
    /// });
    /// assert!(lib.contains("MY_PART"));
    ///
    /// lib.clear_design();
    /// assert!(!lib.contains("MY_PART"));
    /// assert!(lib.contains("0402")); // built-ins are untouched
    /// ```
    pub fn register_design(&mut self, footprint: Footprint) {
        let name = footprint.name.clone();
        let shadowed = self.footprints.insert(name.clone(), footprint);
        // Only the first registration records what was shadowed - re-registering
        // the same name must not snapshot the design footprint over the built-in.
        self.design_defined.entry(name).or_insert(shadowed);
    }

    /// Register a footprint from outside the design - one the host fetched -
    /// beneath any the design defines under the same name.
    ///
    /// The design's own definition is what its author wrote, so it wins while
    /// it exists; this one takes its place when
    /// [`clear_design`](FootprintLibrary::clear_design) removes it.
    pub fn register_beneath_design(&mut self, footprint: Footprint) {
        match self.design_defined.get_mut(&footprint.name) {
            Some(shadowed) => *shadowed = Some(footprint),
            None => self.register(footprint),
        }
    }

    /// Drop every footprint added by [`register_design`](FootprintLibrary::register_design),
    /// restoring any built-in they shadowed.
    pub fn clear_design(&mut self) {
        for (name, shadowed) in self.design_defined.drain() {
            match shadowed {
                Some(builtin) => self.footprints.insert(name, builtin),
                None => self.footprints.remove(&name),
            };
        }
    }

    /// Iterate over all footprints in the library.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Footprint)> {
        self.footprints.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Get the number of footprints in the library.
    #[inline]
    pub fn len(&self) -> usize {
        self.footprints.len()
    }

    /// Check if the library is empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.footprints.is_empty()
    }

    /// Check if a footprint exists in the library.
    #[inline]
    pub fn contains(&self, name: &str) -> bool {
        self.footprints.contains_key(name)
    }

    /// Record that `name` was asked of a source that could not be read.
    pub fn mark_unreadable(&mut self, name: impl Into<String>, why: impl Into<String>) {
        self.unreadable.insert(name.into(), why.into());
    }

    /// Why `name` is missing, when it was asked of a source that could not
    /// be read.
    pub fn why_unreadable(&self, name: &str) -> Option<&str> {
        self.unreadable.get(name).map(String::as_str)
    }

    /// Record that a source holds `name` more than once, and what each one
    /// is called in full.
    pub fn mark_ambiguous(&mut self, name: impl Into<String>, candidates: Vec<String>) {
        self.ambiguous.insert(name.into(), candidates);
    }

    /// Every footprint `name` could mean, in full, when its source holds it
    /// more than once.
    pub fn candidates_for(&self, name: &str) -> Option<&[String]> {
        self.ambiguous.get(name).map(Vec::as_slice)
    }

    /// Record that the footprint registered as `name` is called `full` by
    /// its source.
    pub fn spell_out(&mut self, name: impl Into<String>, full: impl Into<String>) {
        self.spelled_out.insert(name.into(), full.into());
    }

    /// The full name of the footprint registered as `name`: what its source
    /// calls it, or `name` itself.
    pub fn full_name<'a>(&'a self, name: &'a str) -> &'a str {
        self.spelled_out.get(name).map_or(name, String::as_str)
    }

    /// Register all built-in SMD footprints.
    fn register_builtin_smd(&mut self) {
        use super::smd::*;

        self.register(chip_0402());
        self.register(chip_0603());
        self.register(chip_0805());
        self.register(chip_1206());
        self.register(chip_2512());
    }

    /// Register all built-in through-hole footprints.
    fn register_builtin_tht(&mut self) {
        use super::tht::*;

        self.register(axial_300mil());
        self.register(dip8());
        self.register(pin_header_1x2());
    }

    /// Register the built-in mounting holes.
    fn register_builtin_mounting(&mut self) {
        use super::mounting::*;

        self.register(mount_m2());
        self.register(mount_m2_5());
        self.register(mount_m3());
        self.register(mount_m4());
    }

    /// Register all built-in gull-wing IC footprints.
    fn register_builtin_gullwing(&mut self) {
        use super::gullwing::*;

        self.register(soic8());
        self.register(soic14());
        self.register(sot23());
        self.register(sot23_5());
        self.register(tqfp32());
    }
}

/// The same footprint, soldered to the other face of the board.
///
/// A part is flipped over, not moved: seen from above - which is how every
/// coordinate in this project is written - its local x axis reverses, so a pad
/// at +1mm ends up at -1mm, and every layer it touches moves to the matching
/// layer on the other side. Nothing else changes; the pads keep their numbers,
/// their sizes and their drills.
///
/// This exists so the flip happens once. The checker, the four Gerber writers,
/// the drill file, the renderer and the pick-and-place list all read a
/// footprint out of the library and place it themselves, and a mirror
/// implemented six times is a board where the copper and the solder mask
/// disagree about which side a part is on.
pub fn mirrored_to_bottom(footprint: &Footprint) -> Footprint {
    Footprint {
        // A mirror turns the part over; it is still placed by the same point.
        placement_origin: footprint.placement_origin,
        name: bottom_name(&footprint.name),
        description: format!("{} (bottom side)", footprint.description),
        pads: footprint
            .pads
            .iter()
            .map(|pad| PadDef {
                number: pad.number.clone(),
                shape: pad.shape,
                position: mirror_point(pad.position),
                size: pad.size,
                drill: pad.drill,
                // The slot and the mask opening are the pad's own, in its own
                // frame, and the flip does not change them. Dropped here, a
                // slotted pad on the bottom was drilled round and a pad that
                // asked for its own opening got the board's.
                slot: pad.slot,
                layers: pad.layers.iter().map(|layer| flip(*layer)).collect(),
                mask_margin: pad.mask_margin,
                paste: Default::default(),
                // What other copper keeps from the pad does not change with
                // the side it is on.
                clearance: pad.clearance,
                // Drawn copper is mirrored in the pad's own frame, the way the
                // pad's turn is run the other way.
                drawn: pad.drawn.iter().map(mirror_drawn).collect(),
                // A mirror runs a turn the other way.
                rotation: Rotation((-pad.rotation.0).rem_euclid(360_000)),
                // The flip runs the offset the same way it runs the position.
                hole_offset: pad.hole_offset.map(mirror_point),
            })
            .collect(),
        bounds: mirror_rect(footprint.bounds),
        courtyard: mirror_rect(footprint.courtyard),
        silk: footprint
            .silk
            .iter()
            .map(|shape| match *shape {
                SilkShape::Segment { start, end, width } => SilkShape::Segment {
                    start: mirror_point(start),
                    end: mirror_point(end),
                    width,
                },
                SilkShape::Circle {
                    centre,
                    radius,
                    width,
                } => SilkShape::Circle {
                    centre: mirror_point(centre),
                    radius,
                    width,
                },
            })
            .collect(),
    }
}

/// What the flipped copy of a footprint is called in the library.
///
/// The suffix is not a legal footprint name a design could write, which is
/// deliberate: these entries are derived, and a design naming one directly
/// would be asking for a part whose mirroring nobody decided.
pub fn bottom_name(name: &str) -> String {
    format!("{name}@bottom")
}

/// The footprint a derived bottom-side entry was made from.
///
/// The mirrored copy is this project's own arrangement. Anything writing a
/// file for somebody else - a KiCad board, a library reference - wants the
/// name the design asked for, and its own convention for saying which face the
/// part is on.
pub fn base_name(name: &str) -> &str {
    name.strip_suffix("@bottom").unwrap_or(name)
}

/// Mirror about the footprint's own y axis.
fn mirror_point(point: Point) -> Point {
    Point::new(Nm(-point.x.0), point.y)
}

/// Drawn copper turned over with its pad.
fn mirror_drawn(drawn: &super::DrawnCopper) -> super::DrawnCopper {
    use super::DrawnCopper;
    match drawn {
        DrawnCopper::Filled(corners) => {
            DrawnCopper::Filled(corners.iter().copied().map(mirror_point).collect())
        }
        DrawnCopper::Stroke { path, width } => DrawnCopper::Stroke {
            path: path.iter().copied().map(mirror_point).collect(),
            width: *width,
        },
        DrawnCopper::Dot { centre, radius } => DrawnCopper::Dot {
            centre: mirror_point(*centre),
            radius: *radius,
        },
    }
}

/// A rectangle mirrored is still a rectangle, with its corners swapped in x.
fn mirror_rect(rect: Rect) -> Rect {
    Rect::new(
        Point::new(Nm(-rect.max.x.0), rect.min.y),
        Point::new(Nm(-rect.min.x.0), rect.max.y),
    )
}

/// The layer on the other face of the board.
///
/// Inner layers are untouched: a part has no pads on them, and a footprint
/// that somehow named one is describing something this function has no opinion
/// about.
fn flip(layer: Layer) -> Layer {
    match layer {
        Layer::TopCopper => Layer::BottomCopper,
        Layer::BottomCopper => Layer::TopCopper,
        Layer::TopMask => Layer::BottomMask,
        Layer::BottomMask => Layer::TopMask,
        Layer::TopPaste => Layer::BottomPaste,
        Layer::BottomPaste => Layer::TopPaste,
        Layer::TopSilk => Layer::BottomSilk,
        Layer::BottomSilk => Layer::TopSilk,
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_pads_name_holds_the_number_of_the_first() {
        let library = FootprintLibrary::new();
        let mut footprint = library.get("0402").expect("a built-in").clone();
        footprint.pads[1].number = "_1_2".into();
        assert_eq!(footprint.drawn_number("_1_2"), "1");
        assert_eq!(footprint.drawn_number("_1_12"), "1");
        for own in ["1", "_7_2", "_1_x", "1_2", "_1"] {
            assert_eq!(footprint.drawn_number(own), own);
        }
    }

    #[test]
    fn test_library_has_builtin_footprints() {
        let lib = FootprintLibrary::new();

        // SMD footprints
        assert!(lib.contains("0402"));
        assert!(lib.contains("0603"));
        assert!(lib.contains("0805"));
        assert!(lib.contains("1206"));
        assert!(lib.contains("2512"));

        // THT footprints
        assert!(lib.contains("AXIAL-300"));
        assert!(lib.contains("DIP-8"));
        assert!(lib.contains("PIN-HDR-1x2"));
    }

    #[test]
    fn test_footprint_lookup() {
        let lib = FootprintLibrary::new();

        let fp = lib.get("0402").expect("0402 should exist");
        assert_eq!(fp.name, "0402");
        assert_eq!(fp.pads.len(), 2);
    }

    #[test]
    fn test_custom_footprint_registration() {
        let mut lib = FootprintLibrary::new();
        let initial_count = lib.len();

        let custom = Footprint {
            placement_origin: None,
            name: "CUSTOM-1".into(),
            description: "Custom test footprint".into(),
            pads: vec![],
            bounds: Rect::default(),
            silk: Vec::new(),
            courtyard: Rect::default(),
        }
        .expect_pads_in_courtyard();

        lib.register(custom);
        assert_eq!(lib.len(), initial_count + 1);
        assert!(lib.contains("CUSTOM-1"));
    }

    #[test]
    fn test_clear_design_removes_only_design_footprints() {
        let mut lib = FootprintLibrary::new();
        let initial_count = lib.len();

        lib.register_design(
            Footprint {
                placement_origin: None,
                name: "DESIGN-1".into(),
                description: String::new(),
                pads: vec![],
                bounds: Rect::default(),
                silk: Vec::new(),
                courtyard: Rect::default(),
            }
            .expect_pads_in_courtyard(),
        );
        lib.register(
            Footprint {
                placement_origin: None,
                name: "MANUAL-1".into(),
                description: String::new(),
                pads: vec![],
                bounds: Rect::default(),
                silk: Vec::new(),
                courtyard: Rect::default(),
            }
            .expect_pads_in_courtyard(),
        );
        assert_eq!(lib.len(), initial_count + 2);

        lib.clear_design();
        assert!(
            !lib.contains("DESIGN-1"),
            "design footprint must be dropped"
        );
        assert!(lib.contains("MANUAL-1"), "manual registration must survive");
        assert!(lib.contains("0402"), "built-ins must survive");
        assert_eq!(lib.len(), initial_count + 1);
    }

    #[test]
    fn test_clear_design_restores_shadowed_builtin() {
        let mut lib = FootprintLibrary::new();
        let builtin_pads = lib.get("0402").expect("0402 is built in").pads.len();
        assert_ne!(builtin_pads, 0);

        // A design may redefine a built-in name. Dropping the design footprint
        // has to bring the built-in back, not delete it.
        lib.register_design(
            Footprint {
                placement_origin: None,
                name: "0402".into(),
                description: "redefined by the design".into(),
                pads: vec![],
                bounds: Rect::default(),
                silk: Vec::new(),
                courtyard: Rect::default(),
            }
            .expect_pads_in_courtyard(),
        );
        assert_eq!(lib.get("0402").unwrap().pads.len(), 0);

        lib.clear_design();
        assert_eq!(lib.get("0402").unwrap().pads.len(), builtin_pads);
    }

    #[test]
    fn test_register_design_twice_keeps_original_shadowed_entry() {
        let mut lib = FootprintLibrary::new();
        let builtin_pads = lib.get("0603").expect("0603 is built in").pads.len();

        for description in ["first", "second"] {
            lib.register_design(
                Footprint {
                    placement_origin: None,
                    name: "0603".into(),
                    description: description.into(),
                    pads: vec![],
                    bounds: Rect::default(),
                    silk: Vec::new(),
                    courtyard: Rect::default(),
                }
                .expect_pads_in_courtyard(),
            );
        }

        lib.clear_design();
        assert_eq!(lib.get("0603").unwrap().pads.len(), builtin_pads);
    }

    #[test]
    fn test_pad_def_is_smd() {
        let smd = PadDef {
            hole_offset: None,
            number: "1".into(),
            shape: PadShape::Rect,
            position: Point::ORIGIN,
            size: (Nm::from_mm(0.5), Nm::from_mm(0.5)),
            drill: None,
            slot: None,
            layers: vec![Layer::TopCopper],
            mask_margin: None,
            paste: Default::default(),
            clearance: None,
            drawn: Vec::new(),
            rotation: Rotation::ZERO,
        };
        assert!(smd.is_smd());
        assert!(!smd.is_through_hole());

        let tht = PadDef {
            hole_offset: None,
            number: "1".into(),
            shape: PadShape::Circle,
            position: Point::ORIGIN,
            size: (Nm::from_mm(1.5), Nm::from_mm(1.5)),
            drill: Some(Nm::from_mm(0.8)),
            slot: None,
            layers: vec![Layer::TopCopper, Layer::BottomCopper],
            mask_margin: None,
            paste: Default::default(),
            clearance: None,
            drawn: Vec::new(),
            rotation: Rotation::ZERO,
        };
        assert!(!tht.is_smd());
        assert!(tht.is_through_hole());
    }

    #[test]
    fn test_footprint_get_pad() {
        let lib = FootprintLibrary::new();
        let fp = lib.get("0402").unwrap();

        assert!(fp.get_pad("1").is_some());
        assert!(fp.get_pad("2").is_some());
        assert!(fp.get_pad("3").is_none());
    }

    #[test]
    fn test_library_has_gullwing_footprints() {
        let lib = FootprintLibrary::new();

        // SOIC footprints
        assert!(lib.contains("SOIC-8"));
        assert!(lib.contains("SOIC-14"));

        // SOT footprints
        assert!(lib.contains("SOT-23"));
        assert!(lib.contains("SOT-23-5"));

        // QFP footprints
        assert!(lib.contains("TQFP-32"));
    }

    #[test]
    fn test_soic8_from_library() {
        let lib = FootprintLibrary::new();
        let fp = lib.get("SOIC-8").expect("SOIC-8 should exist");

        assert_eq!(fp.pads.len(), 8);
        assert!(fp.get_pad("1").is_some());
        assert!(fp.get_pad("8").is_some());
    }

    #[test]
    fn test_sot23_from_library() {
        let lib = FootprintLibrary::new();
        let fp = lib.get("SOT-23").expect("SOT-23 should exist");

        assert_eq!(fp.pads.len(), 3);
        assert!(fp.get_pad("1").is_some());
        assert!(fp.get_pad("2").is_some());
        assert!(fp.get_pad("3").is_some());
    }

    #[test]
    fn test_tqfp32_from_library() {
        let lib = FootprintLibrary::new();
        let fp = lib.get("TQFP-32").expect("TQFP-32 should exist");

        assert_eq!(fp.pads.len(), 32);

        // Check first and last pins
        assert!(fp.get_pad("1").is_some());
        assert!(fp.get_pad("32").is_some());

        // Check pins at each side boundary
        assert!(fp.get_pad("8").is_some()); // End of bottom side
        assert!(fp.get_pad("9").is_some()); // Start of right side
        assert!(fp.get_pad("16").is_some()); // End of right side
        assert!(fp.get_pad("17").is_some()); // Start of top side
        assert!(fp.get_pad("24").is_some()); // End of top side
        assert!(fp.get_pad("25").is_some()); // Start of left side
    }

    /// A header pad drawn long in y and turned a quarter inside its
    /// footprint, the way `fab-1X04` states its pads.
    fn header_pad(rotation: Rotation) -> PadDef {
        PadDef {
            hole_offset: None,
            number: "1".into(),
            shape: PadShape::Oblong,
            position: Point::from_mm(2.54, 0.0),
            size: (Nm::from_mm(1.524), Nm::from_mm(3.048)),
            drill: Some(Nm::from_mm(1.0)),
            slot: None,
            layers: vec![Layer::TopCopper, Layer::BottomCopper],
            mask_margin: None,
            paste: Default::default(),
            clearance: None,
            drawn: Vec::new(),
            rotation,
        }
    }

    #[test]
    fn a_pad_turned_in_its_footprint_lands_turned() {
        let pad = header_pad(Rotation::DEG_90);
        let outline = pad.outline(Point::from_mm(10.0, 10.0), Rotation::ZERO);
        assert_eq!(outline.size, (Nm::from_mm(3.048), Nm::from_mm(1.524)));
        assert_eq!(outline.centre, Point::from_mm(12.54, 10.0));
    }

    #[test]
    fn a_turned_pad_on_a_turned_part_adds_the_two_turns() {
        let pad = header_pad(Rotation::DEG_90);
        let outline = pad.outline(Point::from_mm(10.0, 10.0), Rotation::DEG_90);
        assert_eq!(outline.size, (Nm::from_mm(1.524), Nm::from_mm(3.048)));
        let unturned =
            header_pad(Rotation::ZERO).outline(Point::from_mm(10.0, 10.0), Rotation::DEG_90);
        assert_eq!(outline.centre, unturned.centre);
    }

    #[test]
    fn a_pad_turned_on_the_top_turns_the_other_way_on_the_bottom() {
        let footprint = Footprint {
            placement_origin: None,
            name: "HDR".into(),
            description: String::new(),
            pads: vec![header_pad(Rotation::DEG_90)],
            bounds: Rect::from_points(Point::ORIGIN, Point::ORIGIN),
            courtyard: Rect::from_points(Point::ORIGIN, Point::ORIGIN),
            silk: Vec::new(),
        }
        .with_courtyard_holding_its_pads();
        let bottom = mirrored_to_bottom(&footprint);
        assert_eq!(bottom.pads[0].rotation, Rotation::DEG_270);
    }

    #[test]
    fn copper_drawn_on_a_pad_is_mirrored_with_the_part_and_keeps_its_figure() {
        use super::super::DrawnCopper;
        let mut pad = header_pad(Rotation::ZERO);
        pad.clearance = Some(Nm::from_mm(0.5));
        pad.drawn = vec![
            DrawnCopper::Filled(vec![
                Point::from_mm(0.5, 0.0),
                Point::from_mm(2.0, 0.0),
                Point::from_mm(2.0, 1.0),
            ]),
            DrawnCopper::Stroke {
                path: vec![Point::from_mm(1.0, 0.5), Point::from_mm(3.0, 0.5)],
                width: Nm::from_mm(0.2),
            },
            DrawnCopper::Dot {
                centre: Point::from_mm(1.5, -1.0),
                radius: Nm::from_mm(0.3),
            },
        ];
        let footprint = Footprint {
            placement_origin: None,
            name: "HDR".into(),
            description: String::new(),
            pads: vec![pad],
            bounds: Rect::from_points(Point::ORIGIN, Point::ORIGIN),
            courtyard: Rect::from_points(Point::ORIGIN, Point::ORIGIN),
            silk: Vec::new(),
        }
        .with_courtyard_holding_its_pads();
        let bottom = mirrored_to_bottom(&footprint);
        assert_eq!(bottom.pads[0].clearance, Some(Nm::from_mm(0.5)));
        assert_eq!(
            bottom.pads[0].drawn,
            vec![
                DrawnCopper::Filled(vec![
                    Point::from_mm(-0.5, 0.0),
                    Point::from_mm(-2.0, 0.0),
                    Point::from_mm(-2.0, 1.0),
                ]),
                DrawnCopper::Stroke {
                    path: vec![Point::from_mm(-1.0, 0.5), Point::from_mm(-3.0, 0.5)],
                    width: Nm::from_mm(0.2),
                },
                DrawnCopper::Dot {
                    centre: Point::from_mm(-1.5, -1.0),
                    radius: Nm::from_mm(0.3),
                },
            ]
        );
    }
}
