//! Zone components for keepouts and copper pours.
//!
//! Zones define rectangular regions on the board with special properties:
//! - Keepouts prevent copper from being placed in the region
//! - Copper pours fill the region with copper connected to a net

use crate::components::{NetId, Rotation};
use bevy_ecs::prelude::*;
use cypcb_core::Rect;

/// Zone type (keepout vs copper pour).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Component)]
pub enum ZoneKind {
    /// No copper allowed in this region.
    Keepout,
    /// Copper fill zone (pour) - connected to a net.
    CopperPour,
    /// The part of the board that bends.
    ///
    /// A rigid-flex board is one panel with rigid sections and a flexible
    /// ribbon between them. The ribbon is not a keepout - copper crosses it,
    /// that is what it is for - and it is not a pour. What it is, is an area
    /// the board is bent in during service, and a plated hole in a bend
    /// cracks: the barrel is copper and the laminate around it moves.
    Flex,
    /// A named area and nothing else.
    ///
    /// The other three kinds each carry a meaning, and a rigid end of a
    /// rigid-flex board has none of them: it is not poured, nothing is kept
    /// out of it, and it does not bend. What it needs is a name, so a stackup
    /// layer can say `core 1mm covers rigid_left` - a build with a second core
    /// on one end only, which is an ordinary rigid-flex order and was
    /// unsayable while the only nameable area was the ribbon.
    ///
    /// Nothing here draws or fills one. Every reader of a zone asks for the
    /// kind it wants, and none of them ask for this.
    Region,
}

/// A zone entity (keepout or copper pour).
///
/// Zones define rectangular regions with special properties.
/// The layer_mask indicates which layers the zone applies to.
///
/// # Examples
///
/// ```rust
/// use cypcb_world::components::zone::{Zone, ZoneKind};
/// use cypcb_core::{Rect, Point, Nm};
///
/// // Create a keepout zone on all layers
/// let bounds = Rect::new(
///     Point::from_mm(10.0, 10.0),
///     Point::from_mm(20.0, 20.0),
/// );
/// let keepout = Zone::keepout(bounds, 0b11); // Top and bottom
///
/// assert!(keepout.is_keepout());
/// assert!(keepout.contains(Point::from_mm(15.0, 15.0)));
/// ```
#[derive(Debug, Clone, Component)]
pub struct Zone {
    /// Zone bounds in nanometers.
    pub bounds: Rect,
    /// Zone type (keepout or copper pour).
    pub kind: ZoneKind,
    /// Layer mask (which layers this zone applies to).
    /// Bit 0 = top copper, bit 1 = bottom copper, etc.
    pub layer_mask: u32,
    /// Optional name for reference.
    pub name: Option<String>,
    /// Net this zone is poured to. Always `None` for a keepout.
    ///
    /// A pour without a net is not a pour: it cannot be filled, it cannot be
    /// checked against foreign copper, and the pads it swallows are not
    /// connected to anything.
    pub net: Option<NetId>,
}

/// What a keepout forbids. KiCad's rule area states each of these on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeepoutKind {
    /// Tracks, arcs included.
    Tracks,
    /// Vias of every span.
    Vias,
    /// Pads.
    Pads,
    /// Copper pour: the fill is cut away from the area.
    Pour,
    /// Footprints.
    Footprints,
}

impl KeepoutKind {
    /// Every kind, in the order KiCad lists them.
    pub const ALL: [KeepoutKind; 5] = [
        KeepoutKind::Tracks,
        KeepoutKind::Vias,
        KeepoutKind::Pads,
        KeepoutKind::Pour,
        KeepoutKind::Footprints,
    ];

    const fn bit(self) -> u8 {
        match self {
            KeepoutKind::Tracks => 1,
            KeepoutKind::Vias => 2,
            KeepoutKind::Pads => 4,
            KeepoutKind::Pour => 8,
            KeepoutKind::Footprints => 16,
        }
    }
}

/// Which kinds of thing a keepout forbids.
///
/// A component on the zone's own entity rather than a field of [`Zone`], for
/// the reason [`StitchPitch`] is one: a keepout that forbids everything is the
/// ordinary case, and thirty-five places in this workspace build a `Zone`
/// literally. **A keepout without this component forbids all five kinds**, which
/// is what the language's `keepout` means and what every keepout meant before
/// KiCad's rule areas could be carried one kind at a time. Use
/// [`KeepoutKinds::of`] to read it; reading the component alone would take a
/// missing one for a keepout that forbids nothing.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeepoutKinds(u8);

impl KeepoutKinds {
    /// Nothing forbidden. A rule area like this keeps nothing out and is not a
    /// keepout at all.
    pub const NONE: KeepoutKinds = KeepoutKinds(0);
    /// All five kinds.
    pub const ALL: KeepoutKinds = KeepoutKinds(31);

    /// These kinds and no others.
    pub fn of_kinds(kinds: &[KeepoutKind]) -> KeepoutKinds {
        KeepoutKinds(kinds.iter().fold(0, |bits, kind| bits | kind.bit()))
    }

    /// Whether this kind is forbidden.
    pub const fn forbids(self, kind: KeepoutKind) -> bool {
        self.0 & kind.bit() != 0
    }

    /// Whether nothing is forbidden.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether all five are forbidden.
    pub const fn is_all(self) -> bool {
        self.0 == KeepoutKinds::ALL.0
    }

    /// The kinds a keepout entity forbids: its component, or all five when it
    /// has none.
    pub fn of(component: Option<&KeepoutKinds>) -> KeepoutKinds {
        component.copied().unwrap_or(KeepoutKinds::ALL)
    }
}

/// The pitch of the via field that ties a pour's two sides together.
///
/// A component on the zone's own entity rather than a field of [`Zone`]: a
/// pour that says nothing is the ordinary case, and thirty-five places in this
/// workspace build a `Zone` literally. What a stitched pour has, and a plain
/// one does not, is this.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct StitchPitch(pub cypcb_core::Nm);

/// How tightly the board is folded where it bends.
///
/// A component beside the zone rather than a field of [`Zone`], for the reason
/// [`StitchPitch`] is one: a region that says nothing is the ordinary case,
/// and this is what a folded one has that a flat one does not.
///
/// A fact about the product rather than about the outline. The same ribbon is
/// folded flat in one case and round a battery in another, and a fabricator
/// refuses the first: a flex board has a minimum bend radius, stated as a
/// multiple of its own thickness.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct BendRadius(pub cypcb_core::Nm);

/// Which pour keeps the ground two of them are drawn over: the higher one.
///
/// A component beside the zone for the reason [`StitchPitch`] is one; a pour
/// without it has priority 0. The number is KiCad's zone priority: the higher
/// pour is filled as if the lower were not there, and the lower keeps its
/// clearance from it. Two pours of one priority on different nets are a short
/// nobody has decided, and the checker says so.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct PourPriority(pub u32);

/// How a board file says one pour is to be filled.
///
/// A component beside the zone for the reason [`StitchPitch`] is one. A pour
/// without it is filled by the figures of the house. The router asks it, and
/// the rules and the ratsnest that ask whether a net is whole, to know where
/// the copper of the pour is once the tracks are down. No language word states
/// it yet, so it is on the pours of a board read from a KiCad file alone, where
/// the figures stand.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct PourFill {
    /// What the pour keeps from copper of another net. Two nets that keep more
    /// than this keep more here too.
    pub clearance: cypcb_core::Nm,
    /// Copper narrower than this is not poured.
    pub min_width: cypcb_core::Nm,
    /// The gap round a pad of its own net that spokes cross.
    pub thermal_gap: cypcb_core::Nm,
    /// How wide each of those spokes is.
    pub spoke_width: cypcb_core::Nm,
    /// How its own pads are joined to it.
    pub joins: PourJoins,
    /// Which way the spokes of a pad run.
    pub spokes: SpokesRun,
    /// What becomes of a piece of it that no copper of its net reaches.
    pub islands: Islands,
}

/// What becomes of a piece of a pour that no copper of its net reaches, as a
/// KiCad zone's `(island_removal_mode ...)` says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Islands {
    /// It stays, and `pour-island` reports it.
    Kept,
    /// It is taken out, which is what KiCad does when a zone says nothing.
    Removed,
    /// It is taken out when it is smaller than this many square micrometres.
    RemovedBelow(u64),
}

/// The figures of its fill a pour in a `.cypcb` states, word by word: `None`
/// is one it leaves to the house.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PourStated {
    /// `clearance 0.5mm`.
    pub clearance: Option<cypcb_core::Nm>,
    /// `min_width 0.25mm`.
    pub min_width: Option<cypcb_core::Nm>,
    /// `thermal 0.5mm spoke 0.5mm`: the gap, then the width of a spoke.
    pub thermal: Option<(cypcb_core::Nm, cypcb_core::Nm)>,
    /// `pads spokes`.
    pub joins: Option<PourJoins>,
    /// `islands removed`.
    pub islands: Option<Islands>,
}

impl PourStated {
    /// Every figure of `fill`, so a pour read from a KiCad zone is written down
    /// with all it states.
    pub fn all_of(fill: PourFill) -> Self {
        PourStated {
            clearance: Some(fill.clearance),
            min_width: Some(fill.min_width),
            thermal: Some((fill.thermal_gap, fill.spoke_width)),
            joins: Some(fill.joins),
            islands: Some(fill.islands),
        }
    }

    /// The fill of a pour that states this, with the figures of `house` where
    /// it states none.
    ///
    /// Its spokes run by the pad, as those of every pour filled by the figures
    /// of its own file do: a pour read from KiCad and saved is filled the same
    /// way after it is read back.
    pub fn over(self, house: PourFill) -> PourFill {
        let (thermal_gap, spoke_width) = self
            .thermal
            .unwrap_or((house.thermal_gap, house.spoke_width));
        PourFill {
            clearance: self.clearance.unwrap_or(house.clearance),
            min_width: self.min_width.unwrap_or(house.min_width),
            thermal_gap,
            spoke_width,
            joins: self.joins.unwrap_or(house.joins),
            spokes: SpokesRun::ByThePad,
            islands: self.islands.unwrap_or(house.islands),
        }
    }
}

/// Which way the spokes of a pad run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpokesRun {
    /// Along the axes of the board, whatever the pad.
    ByTheBoard,
    /// Along the sides of the pad as it is turned, and at 45 degrees to them
    /// from a round one, which is where KiCad lays them. In a pin header the
    /// ways between the pads are the slanted ones.
    ByThePad,
}

impl SpokesRun {
    /// How a pour that joins its pads by `joins` joins one that states
    /// `stated` itself. Only a pour filled by the figures of its file asks it.
    pub fn joined_by(self, stated: Option<PourJoins>, joins: PourJoins) -> PourJoins {
        match self {
            SpokesRun::ByThePad => stated.unwrap_or(joins),
            SpokesRun::ByTheBoard => joins,
        }
    }

    /// The way the first spoke of a pad turned by `turn` runs. The others
    /// follow it a quarter of a turn apart.
    pub fn first_spoke(self, turn: Rotation, round: bool) -> Rotation {
        const EIGHTH: i32 = 45_000;
        match self {
            SpokesRun::ByThePad => Rotation(turn.0 + if round { EIGHTH } else { 0 }),
            SpokesRun::ByTheBoard => Rotation(0),
        }
    }
}

/// How the pads of one part say a pour is to join them, by their place in the
/// footprint: `None` for one that leaves it to the pour.
///
/// KiCad states it on a pad, and it goes before what the zone says. It is asked
/// of a pour that is filled by the figures of its own file, and of no other.
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct PadsJoinedBy(pub Vec<Option<PourJoins>>);

/// How a pour is joined to the pads of its own net.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PourJoins {
    /// By spokes across a gap.
    Spokes,
    /// Drilled pads by spokes, the others by solid copper.
    SpokesToDrilled,
    /// By solid copper.
    Solid,
    /// Not at all.
    Nothing,
}

/// Fill this pour as a mesh rather than as a sheet.
///
/// A component beside the zone for the reason [`StitchPitch`] is one: a pour
/// that says nothing is the ordinary case, and this is what a hatched one has
/// that a solid one does not.
///
/// IPC-2223 asks for a hatched polygon in a flex area - a sheet of copper over
/// a fold takes the strain across an unbroken surface and cracks where the
/// fold begins - and a hatch is also how a plane is kept light on a board that
/// has to flex or lose weight.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hatch {
    /// How wide each line of copper is.
    pub width: cypcb_core::Nm,
    /// Centre to centre between lines.
    pub pitch: cypcb_core::Nm,
}

/// A via this tool placed to stitch a pour, rather than one a person put there.
///
/// The writer skips these. A stitched pour states a rule and the vias are what
/// the rule produces; writing them back as copper would turn one line into a
/// hundred holes that the next reader cannot tell from hand-placed ones, and a
/// second round trip would stitch the stitching.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stitched;

/// The corners of a zone that is not a rectangle.
///
/// A component on the zone's own entity rather than a field of [`Zone`], for
/// the reason [`StitchPitch`] is one: a zone that is a rectangle is the
/// ordinary case, and a good many places in this workspace build a `Zone`
/// literally. A rectangle has no outline component and is its `bounds`; a zone
/// with one is the ring of corners, and its `bounds` is the box that holds
/// them.
///
/// What that box is not is the zone. A pour read as its box is copper where
/// the shape was drawn to avoid it, so a reader of `Zone` that does not ask for
/// the outline has to leave such a zone out and not take the box:
/// [`BoardWorld::zones`](crate::world::BoardWorld::zones) hands out the
/// rectangles only, and
/// [`BoardWorld::outlined_zones`](crate::world::BoardWorld::outlined_zones) is
/// the call that asks for the others.
///
/// Only a keepout or a copper pour has one. The corners are the ring open: the
/// first corner is not named again at the end.
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct ZoneOutline(Vec<cypcb_core::Point>);

impl ZoneOutline {
    /// The outline of these corners, or `None` when they do not enclose an
    /// area: fewer than three distinct corners, or all of them on one line.
    ///
    /// A first corner named again at the end is dropped, and the rest are kept
    /// as given, in the order given.
    pub fn new(corners: Vec<cypcb_core::Point>) -> Option<Self> {
        let mut ring = corners;
        if ring.len() > 1 && ring.first() == ring.last() {
            ring.pop();
        }
        let twice_area: i128 = (0..ring.len())
            .map(|i| {
                let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                i128::from(a.x.0) * i128::from(b.y.0) - i128::from(b.x.0) * i128::from(a.y.0)
            })
            .sum();
        (ring.len() >= 3 && twice_area != 0).then_some(ZoneOutline(ring))
    }

    /// The corners, in order, the ring open.
    pub fn corners(&self) -> &[cypcb_core::Point] {
        &self.0
    }

    /// The box that holds every corner.
    pub fn bounds(&self) -> Rect {
        cypcb_core::outline::bounds(&self.0).expect("an outline has corners")
    }

    /// Whether no edge of the outline crosses, touches or runs along another.
    ///
    /// Copper is cut from a simple outline only: one that crosses itself has no
    /// one area to cut it from.
    pub fn is_simple(&self) -> bool {
        cypcb_core::outline::is_simple(&self.0)
    }

    /// Whether the point is inside the outline or on its edge.
    pub fn contains(&self, point: cypcb_core::Point) -> bool {
        cypcb_core::outline::contains(&self.0, point)
    }

    /// Whether the outline and the rectangle share a point, a touch included.
    pub fn meets(&self, rect: Rect) -> bool {
        cypcb_core::outline::meets_rect(&self.0, rect)
    }
}

impl Zone {
    /// Create a new keepout zone.
    ///
    /// # Arguments
    ///
    /// * `bounds` - The rectangular bounds of the zone
    /// * `layer_mask` - Bit mask of layers this zone applies to
    ///
    /// # Examples
    ///
    /// ```rust
    /// use cypcb_world::components::zone::Zone;
    /// use cypcb_core::{Rect, Point};
    ///
    /// let bounds = Rect::from_center_size(
    ///     Point::from_mm(15.0, 15.0),
    ///     (cypcb_core::Nm::from_mm(10.0), cypcb_core::Nm::from_mm(10.0)),
    /// );
    /// let zone = Zone::keepout(bounds, 0b11);
    /// assert!(zone.is_keepout());
    /// ```
    pub fn keepout(bounds: Rect, layer_mask: u32) -> Self {
        Zone {
            net: None,
            bounds,
            kind: ZoneKind::Keepout,
            layer_mask,
            name: None,
        }
    }

    /// Create a flexible region: the part of the board that bends.
    pub fn flex(bounds: Rect, layer_mask: u32) -> Self {
        Zone {
            net: None,
            bounds,
            kind: ZoneKind::Flex,
            layer_mask,
            name: None,
        }
    }

    /// Create a new copper pour zone.
    ///
    /// # Arguments
    ///
    /// * `bounds` - The rectangular bounds of the zone
    /// * `layer_mask` - Bit mask of layers this zone applies to
    pub fn copper_pour(bounds: Rect, layer_mask: u32) -> Self {
        Zone {
            net: None,
            bounds,
            kind: ZoneKind::CopperPour,
            layer_mask,
            name: None,
        }
    }

    /// Create a copper pour tied to a net.
    ///
    /// This is what a ground plane is. The pads of that net which fall inside
    /// the pour are connected by it, so the router does not have to reach them
    /// and the checker must not read them as shorts.
    pub fn copper_pour_for_net(bounds: Rect, layer_mask: u32, net: NetId) -> Self {
        Zone {
            net: Some(net),
            ..Zone::copper_pour(bounds, layer_mask)
        }
    }

    /// Set the zone name.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use cypcb_world::components::zone::Zone;
    /// use cypcb_core::{Rect, Point};
    ///
    /// let bounds = Rect::new(Point::ORIGIN, Point::from_mm(10.0, 10.0));
    /// let zone = Zone::keepout(bounds, 0b11).with_name("antenna_clearance");
    /// assert_eq!(zone.name.as_deref(), Some("antenna_clearance"));
    /// ```
    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Check if this is a keepout zone.
    #[inline]
    pub fn is_keepout(&self) -> bool {
        self.kind == ZoneKind::Keepout
    }

    /// Check if this is a copper pour zone.
    #[inline]
    pub fn is_copper_pour(&self) -> bool {
        self.kind == ZoneKind::CopperPour
    }

    /// Check if this is a flexible region: the part of the board that bends.
    #[inline]
    pub fn is_flex(&self) -> bool {
        self.kind == ZoneKind::Flex
    }

    /// Check if this is a named area and nothing else.
    #[inline]
    pub fn is_region(&self) -> bool {
        self.kind == ZoneKind::Region
    }

    /// Check if a point is inside the zone bounds.
    #[inline]
    pub fn contains(&self, point: cypcb_core::Point) -> bool {
        self.bounds.contains(point)
    }

    /// Check if this zone applies to a specific layer.
    ///
    /// # Arguments
    ///
    /// * `layer` - Layer index (0 = top, 1 = bottom, etc.)
    #[inline]
    pub fn on_layer(&self, layer: u8) -> bool {
        self.layer_mask & (1 << layer) != 0
    }

    /// Check if this zone shares any layers with the given mask.
    #[inline]
    pub fn layers_overlap(&self, mask: u32) -> bool {
        self.layer_mask & mask != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cypcb_core::Point;

    fn make_bounds() -> Rect {
        Rect::new(Point::from_mm(10.0, 10.0), Point::from_mm(20.0, 20.0))
    }

    #[test]
    fn test_keepout_zone() {
        let zone = Zone::keepout(make_bounds(), 0b11);
        assert!(zone.is_keepout());
        assert!(!zone.is_copper_pour());
        assert_eq!(zone.kind, ZoneKind::Keepout);
    }

    #[test]
    fn test_copper_pour_zone() {
        let zone = Zone::copper_pour(make_bounds(), 0b01);
        assert!(!zone.is_keepout());
        assert!(zone.is_copper_pour());
        assert_eq!(zone.kind, ZoneKind::CopperPour);
    }

    #[test]
    fn test_with_name() {
        let zone = Zone::keepout(make_bounds(), 0b11).with_name("antenna_clearance");
        assert_eq!(zone.name.as_deref(), Some("antenna_clearance"));
    }

    #[test]
    fn test_contains() {
        let zone = Zone::keepout(make_bounds(), 0b11);

        // Point inside
        assert!(zone.contains(Point::from_mm(15.0, 15.0)));

        // Point outside
        assert!(!zone.contains(Point::from_mm(5.0, 5.0)));
        assert!(!zone.contains(Point::from_mm(25.0, 25.0)));

        // Point on boundary
        assert!(zone.contains(Point::from_mm(10.0, 10.0)));
    }

    #[test]
    fn test_on_layer() {
        let zone = Zone::keepout(make_bounds(), 0b101); // Layers 0 and 2

        assert!(zone.on_layer(0));
        assert!(!zone.on_layer(1));
        assert!(zone.on_layer(2));
        assert!(!zone.on_layer(3));
    }

    #[test]
    fn test_layers_overlap() {
        let zone = Zone::keepout(make_bounds(), 0b101); // Layers 0 and 2

        assert!(zone.layers_overlap(0b001)); // Overlaps with layer 0
        assert!(!zone.layers_overlap(0b010)); // No overlap with layer 1
        assert!(zone.layers_overlap(0b111)); // Overlaps with layers 0 and 2
    }

    #[test]
    fn test_all_layers() {
        let zone = Zone::keepout(make_bounds(), 0xFFFFFFFF);

        for layer in 0..32 {
            assert!(zone.on_layer(layer), "should be on layer {}", layer);
        }
    }
}
