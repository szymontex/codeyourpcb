//! BoardWorld - High-level API for PCB board entities.
//!
//! Provides a clean wrapper around bevy_ecs::World with PCB-specific
//! operations for creating boards, spawning components, and querying.
//!
//! # Example
//!
//! ```
//! use cypcb_world::{BoardWorld, RefDes, Value, Position, Rotation, FootprintRef, NetConnections};
//! use cypcb_core::Nm;
//!
//! // Create a new board world
//! let mut world = BoardWorld::new();
//!
//! // Set up the board
//! let board = world.set_board("MyBoard".to_string(), (Nm::from_mm(100.0), Nm::from_mm(80.0)), 4);
//!
//! // Intern net names
//! let vcc = world.intern_net("VCC");
//! let gnd = world.intern_net("GND");
//!
//! // Spawn components
//! let r1 = world.spawn_component(
//!     RefDes::new("R1"),
//!     Value::new("10k"),
//!     Position::from_mm(10.0, 20.0),
//!     Rotation::ZERO,
//!     FootprintRef::new("0402"),
//!     NetConnections::new(),
//! );
//!
//! // Query the world
//! assert_eq!(world.component_count(), 1);
//! ```

use bevy_ecs::prelude::*;

use cypcb_core::{Nm, Point, Rect};

use crate::components::*;
use crate::registry::NetRegistry;
use crate::spatial::{SpatialEntry, SpatialIndex};

/// High-level wrapper around bevy_ecs::World for PCB board operations.
///
/// BoardWorld provides a clean, type-safe API for:
/// - Creating and configuring the board
/// - Spawning component entities
/// - Interning net names
/// - Spatial queries
/// - Direct ECS access when needed
///
/// # Architecture
///
/// Internally uses bevy_ecs::World with two resources:
/// - [`NetRegistry`]: For interning net names to integer IDs
/// - [`SpatialIndex`]: For efficient region-based queries
///
/// # Example
///
/// ```
/// use cypcb_world::BoardWorld;
/// use cypcb_core::Nm;
///
/// let mut world = BoardWorld::new();
///
/// // Create a 100x80mm 4-layer board
/// world.set_board("MyPCB".to_string(), (Nm::from_mm(100.0), Nm::from_mm(80.0)), 4);
///
/// // Get board info
/// if let Some((size, layers)) = world.board_info() {
///     println!("Board: {}x{}, {} layers", size.width, size.height, layers.count);
/// }
/// ```
pub struct BoardWorld {
    /// The underlying bevy_ecs World.
    world: World,
    /// Entity ID of the board (if set).
    board_entity: Option<Entity>,
    /// Claims the design makes about itself.
    assertions: Vec<cypcb_parser::ast::AssertDef>,
    accepted: Vec<cypcb_parser::ast::AcceptDef>,
    diff_pairs: Vec<cypcb_parser::ast::DiffPairDef>,
}

impl BoardWorld {
    /// Create a new empty BoardWorld.
    ///
    /// Initializes the ECS world with:
    /// - Empty [`SpatialIndex`] resource
    /// - Empty [`NetRegistry`] resource
    ///
    /// # Example
    ///
    /// ```
    /// use cypcb_world::BoardWorld;
    ///
    /// let world = BoardWorld::new();
    /// assert!(world.is_empty());
    /// ```
    pub fn new() -> Self {
        let mut world = World::new();
        world.insert_resource(SpatialIndex::new());
        world.insert_resource(NetRegistry::new());
        world.insert_resource(crate::footprint::FootprintLibrary::new());
        BoardWorld {
            world,
            board_entity: None,
            assertions: Vec::new(),
            accepted: Vec::new(),
            diff_pairs: Vec::new(),
        }
    }

    // ========================================================================
    // Board Management
    // ========================================================================

    /// Set the board properties, creating or updating the board entity.
    ///
    /// There can only be one board entity. Calling this multiple times
    /// will update the existing board entity.
    ///
    /// # Arguments
    ///
    /// * `name` - Board name/identifier
    /// * `size` - Board dimensions as (width, height) in nanometers
    /// * `layers` - Number of copper layers (2-32)
    ///
    /// # Returns
    ///
    /// The board entity ID.
    ///
    /// # Example
    ///
    /// ```
    /// use cypcb_world::BoardWorld;
    /// use cypcb_core::Nm;
    ///
    /// let mut world = BoardWorld::new();
    /// let board = world.set_board(
    ///     "TestBoard".to_string(),
    ///     (Nm::from_mm(100.0), Nm::from_mm(80.0)),
    ///     4,
    /// );
    /// ```
    pub fn set_board(&mut self, name: String, size: (Nm, Nm), layers: u8) -> Entity {
        let board_size = BoardSize::new(size.0, size.1);
        let layer_stack = LayerStack::new_clamped(layers);
        let name_component = crate::components::metadata::Name(name);

        if let Some(entity) = self.board_entity {
            // Update existing board
            let mut entity_mut = self.world.entity_mut(entity);
            entity_mut.insert((Board, board_size, layer_stack, name_component));
            entity
        } else {
            // Create new board
            let entity = self
                .world
                .spawn((Board, board_size, layer_stack, name_component))
                .id();
            self.board_entity = Some(entity);
            entity
        }
    }

    /// Record the layers a fabricator is expected to press together.
    ///
    /// Separate from `set_board` because a stackup is optional and most
    /// designs do not state one - the checker asks the fab preset otherwise.
    /// Returns false when there is no board to attach it to.
    pub fn set_stackup(&mut self, stackup: crate::components::Stackup) -> bool {
        let Some(entity) = self.board_entity else {
            return false;
        };
        self.world.entity_mut(entity).insert(stackup);
        true
    }

    /// Record which fabricator the design named.
    ///
    /// Separate from `set_board` for the reason a stackup is: most designs do
    /// not state one, and a board that says nothing must stay distinguishable
    /// from a board that named this project's default out loud. Returns false
    /// when there is no board to attach it to.
    pub fn set_fab(&mut self, fab: crate::components::Fab) -> bool {
        let Some(entity) = self.board_entity else {
            return false;
        };
        self.world.entity_mut(entity).insert(fab);
        true
    }

    /// Ask for the fillets where tracks meet pads.
    ///
    /// Separate from `set_board` for the reason the fab is: a board that says
    /// nothing has to stay distinguishable from one that named this project's
    /// default out loud. Returns false when there is no board to attach it to.
    pub fn set_teardrops(&mut self, teardrops: crate::components::Teardrops) -> bool {
        let Some(entity) = self.board_entity else {
            return false;
        };
        self.world.entity_mut(entity).insert(teardrops);
        true
    }

    /// Say how far the mask opens past every pad that does not state its own.
    /// Returns false when there is no board to attach it to.
    pub fn set_mask_margin(&mut self, margin: crate::components::MaskMargin) -> bool {
        let Some(entity) = self.board_entity else {
            return false;
        };
        self.world.entity_mut(entity).insert(margin);
        true
    }

    /// How far the mask opens past a pad that states nothing, if the board
    /// said.
    pub fn mask_margin(&self) -> Option<cypcb_core::Nm> {
        self.board_entity
            .and_then(|entity| self.world.get::<crate::components::MaskMargin>(entity))
            .map(|margin| margin.0)
    }

    /// Say how far paste opens past every pad that, with its part, does not
    /// state its own. Returns false when there is no board to attach it to.
    pub fn set_paste_margin(&mut self, margin: crate::components::PasteMargin) -> bool {
        let Some(entity) = self.board_entity else {
            return false;
        };
        self.world.entity_mut(entity).insert(margin);
        true
    }

    /// How far paste opens past a pad that states nothing, as far as the
    /// board said; nothing stated when it said nothing.
    pub fn paste_margin(&self) -> crate::components::PasteMargin {
        self.board_entity
            .and_then(|entity| self.world.get::<crate::components::PasteMargin>(entity))
            .copied()
            .unwrap_or_default()
    }

    /// The teardrops the design asked for, if it asked.
    pub fn teardrops(&self) -> Option<crate::components::Teardrops> {
        self.board_entity
            .and_then(|entity| self.world.get::<crate::components::Teardrops>(entity))
            .copied()
    }

    /// The fabricator the design named, if it named one.
    pub fn fab(&self) -> Option<&str> {
        self.board_entity
            .and_then(|entity| self.world.get::<crate::components::Fab>(entity))
            .map(|fab| fab.0.as_str())
    }

    /// The stackup the design declared, if it declared one.
    pub fn stackup(&self) -> Option<&crate::components::Stackup> {
        self.board_entity
            .and_then(|entity| self.world.get::<crate::components::Stackup>(entity))
    }

    /// Get the board entity ID if one has been set.
    pub fn board_entity(&self) -> Option<Entity> {
        self.board_entity
    }

    /// Get board size and layer stack if a board has been set.
    ///
    /// # Returns
    ///
    /// Tuple of (BoardSize, LayerStack) if board exists, None otherwise.
    pub fn board_info(&self) -> Option<(BoardSize, LayerStack)> {
        let entity = self.board_entity?;
        let size = self.world.get::<BoardSize>(entity)?;
        let layers = self.world.get::<LayerStack>(entity)?;
        Some((*size, *layers))
    }

    /// The copper layers of the board, outer two first, then the inner ones.
    ///
    /// A world with no board is read as a two-layer one, as `LayerStack` is by
    /// default.
    pub fn copper_layers(&self) -> Vec<Layer> {
        self.board_info()
            .map(|(_, stack)| stack)
            .unwrap_or_default()
            .copper_layers()
    }

    /// Get the board name if one has been set.
    pub fn board_name(&self) -> Option<&str> {
        let entity = self.board_entity?;
        self.world
            .get::<crate::components::metadata::Name>(entity)
            .map(|n| n.0.as_str())
    }

    // ========================================================================
    // Component Spawning
    // ========================================================================

    /// Spawn a new component entity.
    ///
    /// # Arguments
    ///
    /// * `refdes` - Reference designator (R1, C1, U1, etc.)
    /// * `value` - Component value (10k, 100nF, etc.)
    /// * `position` - Position on board
    /// * `rotation` - Rotation angle
    /// * `footprint` - Footprint reference
    /// * `nets` - Net connections for each pin
    ///
    /// # Returns
    ///
    /// The spawned entity ID.
    ///
    /// # Example
    ///
    /// ```
    /// use cypcb_world::{BoardWorld, RefDes, Value, Position, Rotation, FootprintRef, NetConnections};
    ///
    /// let mut world = BoardWorld::new();
    /// let r1 = world.spawn_component(
    ///     RefDes::new("R1"),
    ///     Value::new("10k"),
    ///     Position::from_mm(10.0, 20.0),
    ///     Rotation::ZERO,
    ///     FootprintRef::new("0402"),
    ///     NetConnections::new(),
    /// );
    /// ```
    pub fn spawn_component(
        &mut self,
        refdes: RefDes,
        value: Value,
        position: Position,
        rotation: Rotation,
        footprint: FootprintRef,
        nets: NetConnections,
    ) -> Entity {
        self.world
            .spawn((refdes, value, position, rotation, footprint, nets))
            .id()
    }

    /// Spawn a component with a source span for error reporting.
    ///
    /// Same as [`spawn_component`](Self::spawn_component) but also attaches
    /// a [`SourceSpan`] for linking back to source file locations.
    #[allow(clippy::too_many_arguments)] // ECS component spawn — each arg is a distinct component
    pub fn spawn_component_with_span(
        &mut self,
        refdes: RefDes,
        value: Value,
        position: Position,
        rotation: Rotation,
        footprint: FootprintRef,
        nets: NetConnections,
        span: SourceSpan,
    ) -> Entity {
        self.world
            .spawn((refdes, value, position, rotation, footprint, nets, span))
            .id()
    }

    /// Spawn an entity with arbitrary components.
    ///
    /// Use this for custom entity types not covered by [`spawn_component`](Self::spawn_component).
    ///
    /// # Example
    ///
    /// ```
    /// use cypcb_world::{BoardWorld, RefDes, Position};
    ///
    /// let mut world = BoardWorld::new();
    /// let entity = world.spawn_entity((
    ///     RefDes::new("J1"),
    ///     Position::from_mm(5.0, 5.0),
    /// ));
    /// ```
    pub fn spawn_entity<B: Bundle>(&mut self, bundle: B) -> Entity {
        self.world.spawn(bundle).id()
    }

    // ========================================================================
    // Net Registry
    // ========================================================================

    /// Intern a net name, returning its unique NetId.
    ///
    /// If the name has already been interned, returns the existing ID.
    ///
    /// # Example
    ///
    /// ```
    /// use cypcb_world::BoardWorld;
    ///
    /// let mut world = BoardWorld::new();
    /// let vcc = world.intern_net("VCC");
    /// let vcc2 = world.intern_net("VCC");
    /// assert_eq!(vcc, vcc2); // Same ID
    /// ```
    pub fn intern_net(&mut self, name: &str) -> NetId {
        self.world.resource_mut::<NetRegistry>().intern(name)
    }

    /// Get the name for a NetId.
    ///
    /// Returns None if the ID is invalid.
    pub fn net_name(&self, id: NetId) -> Option<&str> {
        self.world.resource::<NetRegistry>().name(id)
    }

    /// Look up a NetId by name without interning.
    ///
    /// Returns None if the name has not been interned.
    pub fn get_net(&self, name: &str) -> Option<NetId> {
        self.world.resource::<NetRegistry>().get(name)
    }

    /// Get the number of interned nets.
    pub fn net_count(&self) -> usize {
        self.world.resource::<NetRegistry>().len()
    }

    /// Iterate over all interned nets.
    pub fn nets(&self) -> impl Iterator<Item = (NetId, &str)> {
        self.world.resource::<NetRegistry>().iter()
    }

    // ========================================================================
    // Spatial Index
    // ========================================================================

    /// Get a reference to the spatial index.
    ///
    /// Use this for direct spatial queries, iteration, or DRC checks.
    ///
    /// # Note
    ///
    /// The spatial index must be rebuilt after component changes
    /// using [`rebuild_spatial_index`](Self::rebuild_spatial_index).
    ///
    /// # Example
    ///
    /// ```
    /// use cypcb_world::BoardWorld;
    ///
    /// let world = BoardWorld::new();
    /// let spatial = world.spatial();
    /// assert!(spatial.is_empty());
    /// ```
    pub fn spatial(&self) -> &SpatialIndex {
        self.world.resource::<SpatialIndex>()
    }

    /// Rebuild the spatial index from current component positions.
    ///
    /// Call this after modifying component positions or spawning
    /// components to update the spatial index for efficient queries.
    ///
    /// # Arguments
    ///
    /// * `footprint_bounds` - Function to get bounds for a footprint name.
    ///   Used to calculate entity bounding boxes, turned with the part and
    ///   moved to it by [`place_box`].
    ///
    /// # Example
    ///
    /// ```
    /// use cypcb_world::BoardWorld;
    /// use cypcb_core::{Nm, Rect, Point};
    ///
    /// let mut world = BoardWorld::new();
    /// // ... spawn components ...
    ///
    /// // Rebuild with simple bounds
    /// world.rebuild_spatial_index(|_| Rect::from_center_size(
    ///     Point::ORIGIN,
    ///     (Nm::from_mm(1.0), Nm::from_mm(1.0)),
    /// ));
    /// ```
    pub fn rebuild_spatial_index<F>(&mut self, footprint_bounds: F)
    where
        F: Fn(&str) -> Rect,
    {
        let mut entries = Vec::new();

        // Query all positioned entities with footprints
        for (entity, position, footprint, rotation) in
            in_build_order::<(Entity, &Position, &FootprintRef, Option<&Rotation>)>(&mut self.world)
        {
            // The footprint's box turned with the part and moved to it
            let placed = place_box(
                position.0,
                footprint_bounds(footprint.as_str()),
                rotation.copied().unwrap_or(Rotation::ZERO),
            );

            // Default to all layers for now (could be refined with pad layer info)
            let layer_mask = 0xFFFFFFFF;

            entries.push(SpatialEntry::new(
                entity, placed.min, placed.max, layer_mask,
            ));
        }

        self.world.resource_mut::<SpatialIndex>().rebuild(entries);
    }

    /// Rebuild the spatial index from current components, traces, and vias.
    ///
    /// Extends [`rebuild_spatial_index`](Self::rebuild_spatial_index) by also indexing:
    /// - **Trace segments**: Each segment gets an AABB expanded by half the trace width.
    /// - **Vias**: Indexed as circular AABBs using `outer_diameter / 2` as the radius.
    ///
    /// Layer masks are derived from `Layer::to_copper_mask()`.
    ///
    /// # Arguments
    ///
    /// * `footprint_bounds` - Function to get bounds for a footprint name (for components).
    pub fn rebuild_spatial_index_with_traces<F>(&mut self, footprint_bounds: F)
    where
        F: Fn(&str) -> Rect,
    {
        let mut entries = Vec::new();

        // Index components (same as rebuild_spatial_index)
        {
            for (entity, position, footprint, rotation) in
                in_build_order::<(Entity, &Position, &FootprintRef, Option<&Rotation>)>(
                    &mut self.world,
                )
            {
                let placed = place_box(
                    position.0,
                    footprint_bounds(footprint.as_str()),
                    rotation.copied().unwrap_or(Rotation::ZERO),
                );
                let layer_mask = 0xFFFFFFFF;
                entries.push(SpatialEntry::new(
                    entity, placed.min, placed.max, layer_mask,
                ));
            }
        }

        // Index trace segments
        {
            for (entity, trace) in
                in_build_order::<(Entity, &crate::components::trace::Trace)>(&mut self.world)
            {
                let layer_mask = trace.layer.to_copper_mask();
                for (seg, width) in trace.strokes() {
                    let half_width = width.0 / 2;
                    let min_x = seg.start.x.0.min(seg.end.x.0) - half_width;
                    let min_y = seg.start.y.0.min(seg.end.y.0) - half_width;
                    let max_x = seg.start.x.0.max(seg.end.x.0) + half_width;
                    let max_y = seg.start.y.0.max(seg.end.y.0) + half_width;
                    entries.push(SpatialEntry::from_raw(
                        entity, min_x, min_y, max_x, max_y, layer_mask,
                    ));
                }
            }
        }

        // Index vias
        {
            for (entity, via) in
                in_build_order::<(Entity, &crate::components::trace::Via)>(&mut self.world)
            {
                let radius = via.outer_diameter.0 / 2;
                let cx = via.position.x.0;
                let cy = via.position.y.0;
                // Every layer the hole is drilled through, not only its ends
                let layer_mask = via.copper_mask();
                entries.push(SpatialEntry::from_raw(
                    entity,
                    cx - radius,
                    cy - radius,
                    cx + radius,
                    cy + radius,
                    layer_mask,
                ));
            }
        }

        // Index teardrops: the box around each polygon, on the layer it is on
        {
            for (entity, copper) in
                in_build_order::<(Entity, &crate::teardrop::TeardropCopper)>(&mut self.world)
            {
                let bounds = copper.bounds();
                entries.push(SpatialEntry::from_raw(
                    entity,
                    bounds.min.x.0,
                    bounds.min.y.0,
                    bounds.max.x.0,
                    bounds.max.y.0,
                    copper.layer.to_copper_mask(),
                ));
            }
        }

        self.world.resource_mut::<SpatialIndex>().rebuild(entries);
    }

    /// Record what the design requires of a net.
    pub fn set_net_constraints(&mut self, id: NetId, constraints: crate::registry::NetConstraints) {
        self.world
            .resource_mut::<NetRegistry>()
            .set_constraints(id, constraints);
    }

    /// Claims the design makes about itself, from its `assert` statements.
    ///
    /// Held as written rather than pre-evaluated: an assertion is about the
    /// finished board, so it has to be checked after everything else is in
    /// place, which is what the checker is for.
    pub fn assertions(&self) -> &[cypcb_parser::ast::AssertDef] {
        &self.assertions
    }

    /// Record the design's assertions.
    /// The differential pairs the design declares.
    pub fn diff_pairs(&self) -> &[cypcb_parser::ast::DiffPairDef] {
        &self.diff_pairs
    }

    /// Record the design's differential pairs.
    pub fn set_diff_pairs(&mut self, pairs: Vec<cypcb_parser::ast::DiffPairDef>) {
        self.diff_pairs = pairs;
    }

    pub fn set_assertions(&mut self, assertions: Vec<cypcb_parser::ast::AssertDef>) {
        self.assertions = assertions;
    }

    /// The findings the design accepts, from its `accept` statements.
    pub fn accepted(&self) -> &[cypcb_parser::ast::AcceptDef] {
        &self.accepted
    }

    /// Record the findings the design accepts.
    pub fn set_accepted(&mut self, accepted: Vec<cypcb_parser::ast::AcceptDef>) {
        self.accepted = accepted;
    }

    /// What the design requires of a net, if its block said anything.
    ///
    /// Empty for every net until `sync_ast_to_world` has run: these come from
    /// the source file, not from the fab preset.
    pub fn net_constraints(&self, id: NetId) -> Option<crate::registry::NetConstraints> {
        self.world
            .resource::<NetRegistry>()
            .constraints(id)
            .copied()
    }

    /// Put the teardrops the board asks for into the board as copper.
    ///
    /// Every [`TeardropCopper`](crate::teardrop::TeardropCopper) there is gets
    /// removed and the ones the tracks and pads give now get spawned, so the
    /// copper is always the copper of the tracks as they stand. A board that
    /// asks for none ends with none. This is the one place a teardrop is made;
    /// the Gerber writer, the checker and the router read what it leaves.
    ///
    /// Called by [`rebuild_spatial_index_from_library`](Self::rebuild_spatial_index_from_library),
    /// which every caller already runs after it changes a track.
    pub fn rebuild_teardrops(&mut self, library: &crate::footprint::FootprintLibrary) {
        // The copper the builder made. A teardrop read from a file has no land
        // and stays: its polygon is the file's.
        let old: Vec<Entity> =
            in_build_order::<(Entity, &crate::teardrop::TeardropCopper)>(&mut self.world)
                .into_iter()
                .filter(|(_, copper)| copper.land.is_some())
                .map(|(entity, _)| entity)
                .collect();
        for entity in old {
            self.world.despawn(entity);
        }
        let Some(asked) = self.teardrops() else {
            return;
        };
        let ratios = crate::teardrop::TeardropRatios {
            length: asked.length,
            width: asked.width,
        };
        for (copper, net) in crate::teardrop::teardrops_of(self, library, ratios) {
            self.world.spawn((copper, net));
        }
    }

    /// Rebuild the spatial index, sizing every component from its footprint.
    ///
    /// This is the correct way to build the index before running DRC. The index
    /// is the checker's broad phase, and a component boxed smaller than its real
    /// extent hides every violation on the pads that fall outside that box - a
    /// fixed 1mm box misses most of an LQFP. Measured on the multi_ic benchmark:
    /// 64 violations reported through a 1mm box against 127 through real
    /// courtyards, on byte-identical routing. The box is the courtyard grown to
    /// the copper drawn on the pads (`Footprint::indexed_box`).
    ///
    /// A footprint the library does not know still falls back to a 1mm box,
    /// because there is nothing better to say about it.
    pub fn rebuild_spatial_index_from_library(
        &mut self,
        library: &crate::footprint::FootprintLibrary,
    ) {
        self.rebuild_teardrops(library);
        self.rebuild_spatial_index_with_traces(|name| {
            library
                .get(name)
                .map(|footprint| footprint.indexed_box())
                .unwrap_or_else(|| {
                    Rect::from_center_size(Point::ORIGIN, (Nm::from_mm(1.0), Nm::from_mm(1.0)))
                })
        });
    }

    /// Query entities in a rectangular region.
    ///
    /// Returns all entities whose bounding boxes intersect the given bounds.
    ///
    /// # Note
    ///
    /// The spatial index must be rebuilt after component changes
    /// using [`rebuild_spatial_index`](Self::rebuild_spatial_index).
    pub fn query_region(&self, bounds: Rect) -> Vec<Entity> {
        self.world
            .resource::<SpatialIndex>()
            .query_region(bounds.min, bounds.max)
            .collect()
    }

    /// Query entities at a specific point.
    ///
    /// Returns all entities whose bounding boxes contain the point.
    pub fn query_point(&self, point: Point) -> Vec<Entity> {
        self.world
            .resource::<SpatialIndex>()
            .query_point(point)
            .collect()
    }

    /// Query entities in a region, filtered by layer.
    ///
    /// # Arguments
    ///
    /// * `bounds` - The query region
    /// * `layer_mask` - Bit mask of layers to include
    pub fn query_region_on_layers(&self, bounds: Rect, layer_mask: u32) -> Vec<Entity> {
        self.world
            .resource::<SpatialIndex>()
            .query_region_on_layers(bounds.min, bounds.max, layer_mask)
            .collect()
    }

    // ========================================================================
    // Entity Queries
    // ========================================================================

    /// Get the number of component entities (excluding board).
    pub fn component_count(&mut self) -> usize {
        in_build_order::<&RefDes>(&mut self.world).len()
    }

    /// Check if the world is empty (no entities).
    pub fn is_empty(&self) -> bool {
        self.world.entities().len() == 0
    }

    /// Get a component from an entity.
    ///
    /// # Example
    ///
    /// ```
    /// use cypcb_world::{BoardWorld, RefDes, Value, Position, Rotation, FootprintRef, NetConnections};
    ///
    /// let mut world = BoardWorld::new();
    /// let r1 = world.spawn_component(
    ///     RefDes::new("R1"),
    ///     Value::new("10k"),
    ///     Position::from_mm(10.0, 20.0),
    ///     Rotation::ZERO,
    ///     FootprintRef::new("0402"),
    ///     NetConnections::new(),
    /// );
    ///
    /// let refdes = world.get::<RefDes>(r1);
    /// assert_eq!(refdes.map(|r| r.as_str()), Some("R1"));
    /// ```
    pub fn get<T: Component>(&self, entity: Entity) -> Option<&T> {
        self.world.get::<T>(entity)
    }

    /// Get a mutable reference to a component.
    pub fn get_mut<T: Component>(&mut self, entity: Entity) -> Option<Mut<'_, T>> {
        self.world.get_mut::<T>(entity)
    }

    /// Check if an entity has a specific component.
    pub fn has<T: Component>(&self, entity: Entity) -> bool {
        self.world.get::<T>(entity).is_some()
    }

    /// Find an entity by its reference designator.
    ///
    /// # Example
    ///
    /// ```
    /// use cypcb_world::{BoardWorld, RefDes, Value, Position, Rotation, FootprintRef, NetConnections};
    ///
    /// let mut world = BoardWorld::new();
    /// let r1 = world.spawn_component(
    ///     RefDes::new("R1"),
    ///     Value::new("10k"),
    ///     Position::from_mm(10.0, 20.0),
    ///     Rotation::ZERO,
    ///     FootprintRef::new("0402"),
    ///     NetConnections::new(),
    /// );
    ///
    /// assert_eq!(world.find_by_refdes("R1"), Some(r1));
    /// assert_eq!(world.find_by_refdes("R2"), None);
    /// ```
    pub fn find_by_refdes(&mut self, refdes: &str) -> Option<Entity> {
        in_build_order::<(Entity, &RefDes)>(&mut self.world)
            .into_iter()
            .find(|(_, r)| r.as_str() == refdes)
            .map(|(e, _)| e)
    }

    /// Iterate over all components (entities with RefDes).
    ///
    /// Returns a vector of (Entity, RefDes clone, Position clone) tuples.
    /// Uses clones to avoid lifetime issues with the query.
    pub fn components(&mut self) -> Vec<(Entity, RefDes, Position)> {
        in_build_order::<(Entity, &RefDes, &Position)>(&mut self.world)
            .into_iter()
            .map(|(e, r, p)| (e, r.clone(), *p))
            .collect()
    }

    /// Iterate over the zones that are rectangles.
    ///
    /// Returns a vector of (Entity, Zone clone) tuples.
    /// Uses clones to avoid lifetime issues with the query.
    ///
    /// A zone with a [`ZoneOutline`] is not here. Its `bounds` is the box round
    /// its corners, which is not the zone, and a caller that reads `bounds`
    /// would put copper - or take it away - where the shape was drawn to do
    /// neither. [`BoardWorld::outlined_zones`] is the call that asks for those,
    /// and a reader that has not been taught the outline does not see them:
    /// the same as before the model could hold one.
    pub fn zones(&mut self) -> Vec<(Entity, Zone)> {
        in_build_order::<(Entity, &Zone, Option<&ZoneOutline>)>(&mut self.world)
            .into_iter()
            .filter(|(_, _, outline)| outline.is_none())
            .map(|(e, z, _)| (e, z.clone()))
            .collect()
    }

    /// What a keepout entity forbids: its [`KeepoutKinds`], or all five kinds
    /// when it has none.
    pub fn keepout_kinds(&self, entity: Entity) -> crate::components::KeepoutKinds {
        crate::components::KeepoutKinds::of(
            self.world.get::<crate::components::KeepoutKinds>(entity),
        )
    }

    /// Whether this zone is a keepout that forbids `kind`.
    ///
    /// The one question every reader of a keepout asks. A zone that is not a
    /// keepout forbids nothing.
    pub fn forbids(
        &self,
        entity: Entity,
        zone: &Zone,
        kind: crate::components::KeepoutKind,
    ) -> bool {
        zone.is_keepout() && self.keepout_kinds(entity).forbids(kind)
    }

    /// Iterate over the zones that are not rectangles, with their outlines.
    ///
    /// The zone's `bounds` is the box round the outline.
    pub fn outlined_zones(&mut self) -> Vec<(Entity, Zone, ZoneOutline)> {
        in_build_order::<(Entity, &Zone, &ZoneOutline)>(&mut self.world)
            .into_iter()
            .map(|(e, z, outline)| (e, z.clone(), outline.clone()))
            .collect()
    }

    /// Give each pour the figures its own file states for its fill, which the
    /// rules, the router and the screen then fill it by.
    pub fn fill_pours_by(&mut self, fills: &[(Entity, crate::components::PourFill)]) {
        for (pour, fill) in fills {
            self.ecs_mut().entity_mut(*pour).insert(*fill);
        }
    }

    /// Every zone, rectangle or not, with its outline when it has one.
    ///
    /// For a writer that must carry the whole board: `zones` leaves the
    /// outlined ones out on purpose.
    pub fn all_zones(&mut self) -> Vec<(Entity, Zone, Option<ZoneOutline>)> {
        in_build_order::<(Entity, &Zone, Option<&ZoneOutline>)>(&mut self.world)
            .into_iter()
            .map(|(e, z, outline)| (e, z.clone(), outline.cloned()))
            .collect()
    }

    /// Add a zone that is the ring of corners, not a rectangle.
    ///
    /// The zone's `bounds` is set to the box round the corners, so the two
    /// never disagree. Only a keepout or a copper pour has an outline: a flex
    /// region or a named area is drawn as a rectangle, and the checks that read
    /// those do not look for an outline.
    ///
    /// # Panics
    ///
    /// When the zone is a flex region or a named area.
    pub fn spawn_outlined_zone(&mut self, mut zone: Zone, outline: ZoneOutline) -> Entity {
        assert!(
            matches!(zone.kind, ZoneKind::Keepout | ZoneKind::CopperPour),
            "only a keepout or a copper pour has an outline, not {:?}",
            zone.kind
        );
        zone.bounds = outline.bounds();
        self.world.spawn((zone, outline)).id()
    }

    // ========================================================================
    // Mutation API
    // ========================================================================

    /// Rotate a component by delta millidegrees.
    ///
    /// Finds the component by reference designator, adds `delta_mdeg` to its
    /// current rotation, and normalizes to [0, 360000). Returns `false` if
    /// the component is not found.
    ///
    /// # Example
    ///
    /// ```
    /// use cypcb_world::{BoardWorld, RefDes, Value, Position, Rotation, FootprintRef, NetConnections};
    ///
    /// let mut world = BoardWorld::new();
    /// world.spawn_component(
    ///     RefDes::new("R1"),
    ///     Value::new("10k"),
    ///     Position::from_mm(10.0, 20.0),
    ///     Rotation::ZERO,
    ///     FootprintRef::new("0402"),
    ///     NetConnections::new(),
    /// );
    ///
    /// assert!(world.rotate_component("R1", 90_000));
    /// ```
    pub fn rotate_component(&mut self, refdes: &str, delta_mdeg: i32) -> bool {
        let entity = match self.find_by_refdes(refdes) {
            Some(e) => e,
            None => return false,
        };
        match self.get_mut::<Rotation>(entity) {
            Some(mut rot) => {
                rot.0 = (rot.0 + delta_mdeg).rem_euclid(360_000);
                true
            }
            None => false,
        }
    }

    /// Set the board size.
    ///
    /// Updates the board entity's [`BoardSize`] component with the given
    /// dimensions in nanometers. Returns `false` if no board entity exists.
    ///
    /// # Example
    ///
    /// ```
    /// use cypcb_world::BoardWorld;
    /// use cypcb_core::Nm;
    ///
    /// let mut world = BoardWorld::new();
    /// world.set_board("Test".to_string(), (Nm::from_mm(50.0), Nm::from_mm(30.0)), 2);
    ///
    /// assert!(world.set_board_size(Nm(100_000_000), Nm(80_000_000)));
    /// ```
    pub fn set_board_size(&mut self, width_nm: Nm, height_nm: Nm) -> bool {
        let entity = match self.board_entity {
            Some(e) => e,
            None => return false,
        };
        match self.get_mut::<BoardSize>(entity) {
            Some(mut size) => {
                size.width = width_nm;
                size.height = height_nm;
                true
            }
            None => false,
        }
    }

    // ========================================================================
    // Direct ECS Access
    // ========================================================================

    /// Get direct access to the underlying bevy_ecs World.
    ///
    /// Use this for advanced queries not covered by the BoardWorld API.
    pub fn ecs(&self) -> &World {
        &self.world
    }

    /// Get mutable access to the underlying bevy_ecs World.
    ///
    /// Use this for advanced operations not covered by the BoardWorld API.
    pub fn ecs_mut(&mut self) -> &mut World {
        &mut self.world
    }

    // ========================================================================
    // Serialization Helpers
    // ========================================================================

    /// Clear all entities and reset resources.
    pub fn clear(&mut self) {
        self.world.clear_entities();
        self.world.insert_resource(SpatialIndex::new());
        self.world.insert_resource(NetRegistry::new());
        // The footprint table is not entity state; a re-sync refreshes it.
        self.board_entity = None;
    }

    /// The footprint table this board resolves pads through.
    ///
    /// Populated by [`sync_ast_to_world`](crate::sync_ast_to_world), so it holds
    /// the built-ins plus whatever the source defined inline.
    pub fn footprints(&self) -> &crate::footprint::FootprintLibrary {
        self.world.resource::<crate::footprint::FootprintLibrary>()
    }

    /// Replace the footprint table.
    pub fn set_footprints(&mut self, library: crate::footprint::FootprintLibrary) {
        self.world.insert_resource(library);
    }
}

impl Default for BoardWorld {
    fn default() -> Self {
        Self::new()
    }
}

/// Every row a query matches, in the order the board was built.
///
/// A bevy query walks its archetypes in the order of a hash map whose seed is
/// drawn once per process. Rows of one kind that do not all carry the same
/// components - parts with and without a `spec` block, traces with and without
/// a curve - sit in more than one archetype, so one run of the program met them
/// in one order and the next run in another, and every file written from that
/// walk came out different. Sorting by entity puts the rows back in the order
/// they were spawned, which is the order of the source.
///
/// A writer whose file follows the order of a query asks through this.
pub fn in_build_order<D: bevy_ecs::query::ReadOnlyQueryData>(
    world: &mut World,
) -> Vec<bevy_ecs::query::ROQueryItem<'_, D>> {
    let mut state = world.query::<(Entity, D)>();
    let mut rows: Vec<_> = state.iter(world).collect();
    rows.sort_by_key(|(entity, _)| *entity);
    rows.into_iter().map(|(_, row)| row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_world_with_no_board_has_the_two_outer_copper_layers() {
        let world = BoardWorld::new();
        assert_eq!(
            world.copper_layers(),
            vec![Layer::TopCopper, Layer::BottomCopper]
        );
    }

    #[test]
    fn the_copper_layers_of_a_world_are_those_of_its_board() {
        let mut world = BoardWorld::new();
        world.set_board("b".to_string(), (Nm(10_000_000), Nm(10_000_000)), 4);
        assert_eq!(
            world.copper_layers(),
            vec![
                Layer::TopCopper,
                Layer::BottomCopper,
                Layer::Inner(0),
                Layer::Inner(1)
            ]
        );
    }

    #[test]
    fn test_new_world_is_empty() {
        let mut world = BoardWorld::new();
        assert!(world.is_empty());
        assert_eq!(world.component_count(), 0);
        assert_eq!(world.net_count(), 0);
    }

    #[test]
    fn test_set_board() {
        let mut world = BoardWorld::new();
        let board = world.set_board(
            "TestBoard".to_string(),
            (Nm::from_mm(100.0), Nm::from_mm(80.0)),
            4,
        );

        assert_eq!(world.board_entity(), Some(board));
        assert_eq!(world.board_name(), Some("TestBoard"));

        let (size, layers) = world.board_info().unwrap();
        assert_eq!(size.width, Nm::from_mm(100.0));
        assert_eq!(size.height, Nm::from_mm(80.0));
        assert_eq!(layers.count, 4);
    }

    #[test]
    fn test_spawn_component() {
        let mut world = BoardWorld::new();
        let r1 = world.spawn_component(
            RefDes::new("R1"),
            Value::new("10k"),
            Position::from_mm(10.0, 20.0),
            Rotation::ZERO,
            FootprintRef::new("0402"),
            NetConnections::new(),
        );

        assert_eq!(world.component_count(), 1);
        assert_eq!(world.get::<RefDes>(r1).map(|r| r.as_str()), Some("R1"));
        assert_eq!(world.get::<Value>(r1).map(|v| v.as_str()), Some("10k"));
    }

    #[test]
    fn test_intern_net() {
        let mut world = BoardWorld::new();

        let vcc = world.intern_net("VCC");
        let gnd = world.intern_net("GND");
        let vcc2 = world.intern_net("VCC");

        assert_eq!(vcc, vcc2);
        assert_ne!(vcc, gnd);
        assert_eq!(world.net_name(vcc), Some("VCC"));
        assert_eq!(world.net_count(), 2);
    }

    #[test]
    fn test_find_by_refdes() {
        let mut world = BoardWorld::new();

        let r1 = world.spawn_component(
            RefDes::new("R1"),
            Value::new("10k"),
            Position::from_mm(10.0, 20.0),
            Rotation::ZERO,
            FootprintRef::new("0402"),
            NetConnections::new(),
        );

        let r2 = world.spawn_component(
            RefDes::new("R2"),
            Value::new("4.7k"),
            Position::from_mm(20.0, 20.0),
            Rotation::ZERO,
            FootprintRef::new("0402"),
            NetConnections::new(),
        );

        assert_eq!(world.find_by_refdes("R1"), Some(r1));
        assert_eq!(world.find_by_refdes("R2"), Some(r2));
        assert_eq!(world.find_by_refdes("R3"), None);
    }

    #[test]
    fn test_spatial_index() {
        let mut world = BoardWorld::new();

        // Spawn some components at known positions
        world.spawn_component(
            RefDes::new("R1"),
            Value::new("10k"),
            Position::from_mm(10.0, 10.0),
            Rotation::ZERO,
            FootprintRef::new("0402"),
            NetConnections::new(),
        );

        world.spawn_component(
            RefDes::new("R2"),
            Value::new("10k"),
            Position::from_mm(50.0, 50.0),
            Rotation::ZERO,
            FootprintRef::new("0402"),
            NetConnections::new(),
        );

        // Rebuild with simple 1mm x 1mm bounds
        world.rebuild_spatial_index(|_| {
            Rect::from_center_size(Point::ORIGIN, (Nm::from_mm(1.0), Nm::from_mm(1.0)))
        });

        // Query near R1
        let found = world.query_region(Rect::from_points(
            Point::from_mm(9.0, 9.0),
            Point::from_mm(11.0, 11.0),
        ));
        assert_eq!(found.len(), 1);

        // Query near R2
        let found = world.query_region(Rect::from_points(
            Point::from_mm(49.0, 49.0),
            Point::from_mm(51.0, 51.0),
        ));
        assert_eq!(found.len(), 1);

        // Query covering both
        let found = world.query_region(Rect::from_points(
            Point::from_mm(0.0, 0.0),
            Point::from_mm(100.0, 100.0),
        ));
        assert_eq!(found.len(), 2);

        // Query empty area
        let found = world.query_region(Rect::from_points(
            Point::from_mm(200.0, 200.0),
            Point::from_mm(300.0, 300.0),
        ));
        assert!(found.is_empty());
    }

    #[test]
    fn test_clear() {
        let mut world = BoardWorld::new();

        world.set_board(
            "Test".to_string(),
            (Nm::from_mm(100.0), Nm::from_mm(100.0)),
            2,
        );
        world.intern_net("VCC");
        world.spawn_component(
            RefDes::new("R1"),
            Value::new("10k"),
            Position::from_mm(10.0, 10.0),
            Rotation::ZERO,
            FootprintRef::new("0402"),
            NetConnections::new(),
        );

        world.clear();

        assert!(world.is_empty());
        assert_eq!(world.board_entity(), None);
        assert_eq!(world.net_count(), 0);
    }

    #[test]
    fn test_components_iterator() {
        let mut world = BoardWorld::new();

        world.spawn_component(
            RefDes::new("R1"),
            Value::new("10k"),
            Position::from_mm(10.0, 10.0),
            Rotation::ZERO,
            FootprintRef::new("0402"),
            NetConnections::new(),
        );

        world.spawn_component(
            RefDes::new("C1"),
            Value::new("100nF"),
            Position::from_mm(20.0, 20.0),
            Rotation::ZERO,
            FootprintRef::new("0402"),
            NetConnections::new(),
        );

        let components = world.components();
        assert_eq!(components.len(), 2);
    }

    #[test]
    fn test_rotate_component() {
        let mut world = BoardWorld::new();
        world.spawn_component(
            RefDes::new("R1"),
            Value::new("10k"),
            Position::from_mm(10.0, 20.0),
            Rotation::ZERO,
            FootprintRef::new("0402"),
            NetConnections::new(),
        );

        // Rotate 90°
        assert!(world.rotate_component("R1", 90_000));
        let entity = world.find_by_refdes("R1").unwrap();
        assert_eq!(world.get::<Rotation>(entity).unwrap().0, 90_000);

        // Rotate another 180° → 270°
        assert!(world.rotate_component("R1", 180_000));
        assert_eq!(world.get::<Rotation>(entity).unwrap().0, 270_000);

        // Rotate 180° more → wraps to 90°
        assert!(world.rotate_component("R1", 180_000));
        assert_eq!(world.get::<Rotation>(entity).unwrap().0, 90_000);

        // Negative rotation: -180° → 270°
        assert!(world.rotate_component("R1", -180_000));
        assert_eq!(world.get::<Rotation>(entity).unwrap().0, 270_000);

        // Non-existent component returns false
        assert!(!world.rotate_component("R99", 90_000));
    }

    #[test]
    fn test_set_board_size() {
        let mut world = BoardWorld::new();
        // No board → false
        assert!(!world.set_board_size(Nm(100_000_000), Nm(80_000_000)));

        // Set board, then resize
        world.set_board(
            "Test".to_string(),
            (Nm::from_mm(50.0), Nm::from_mm(30.0)),
            2,
        );
        assert!(world.set_board_size(Nm(100_000_000), Nm(80_000_000)));

        let (size, _) = world.board_info().unwrap();
        assert_eq!(size.width.0, 100_000_000);
        assert_eq!(size.height.0, 80_000_000);
    }

    #[test]
    fn test_spatial_index_with_traces() {
        use crate::components::trace::{Trace, TraceSegment, TraceSource};

        let mut world = BoardWorld::new();

        // Spawn a trace entity on top layer
        let trace = Trace {
            segments: vec![TraceSegment::new(
                Point::from_mm(0.0, 0.0),
                Point::from_mm(10.0, 0.0),
            )],
            width: Nm::from_mm(0.2),
            layer: Layer::TopCopper,
            net_id: Some(NetId::new(0)),
            locked: false,
            source: TraceSource::Manual,
        };
        let trace_entity = world.spawn_entity(trace);

        // Rebuild spatial index with traces
        world.rebuild_spatial_index_with_traces(|_| {
            Rect::from_center_size(Point::ORIGIN, (Nm::from_mm(1.0), Nm::from_mm(1.0)))
        });

        // Spatial index should have the trace entry
        assert_eq!(
            world.spatial().len(),
            1,
            "Spatial index should have 1 trace entry"
        );

        // Query at trace center should return the trace entity
        let found = world.query_point(Point::from_mm(5.0, 0.0));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0], trace_entity);

        // Query off to the side should find nothing
        let found = world.query_point(Point::from_mm(50.0, 50.0));
        assert!(found.is_empty());
    }

    #[test]
    fn test_spatial_index_with_vias() {
        use crate::components::trace::Via;

        let mut world = BoardWorld::new();

        // Spawn a via entity
        let via = Via::new(Point::from_mm(5.0, 5.0), NetId::new(0));
        let via_entity = world.spawn_entity(via);

        world.rebuild_spatial_index_with_traces(|_| {
            Rect::from_center_size(Point::ORIGIN, (Nm::from_mm(1.0), Nm::from_mm(1.0)))
        });

        assert_eq!(
            world.spatial().len(),
            1,
            "Spatial index should have 1 via entry"
        );

        // Query at via center
        let found = world.query_point(Point::from_mm(5.0, 5.0));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0], via_entity);
    }

    #[test]
    fn test_spatial_index_traces_and_components() {
        use crate::components::trace::{Trace, TraceSegment, TraceSource};

        let mut world = BoardWorld::new();

        // Spawn a component
        world.spawn_component(
            RefDes::new("R1"),
            Value::new("10k"),
            Position::from_mm(10.0, 10.0),
            Rotation::ZERO,
            FootprintRef::new("0402"),
            NetConnections::new(),
        );

        // Spawn a trace
        let trace = Trace {
            segments: vec![TraceSegment::new(
                Point::from_mm(0.0, 0.0),
                Point::from_mm(10.0, 0.0),
            )],
            width: Nm::from_mm(0.2),
            layer: Layer::TopCopper,
            net_id: Some(NetId::new(0)),
            locked: false,
            source: TraceSource::Manual,
        };
        world.spawn_entity(trace);

        world.rebuild_spatial_index_with_traces(|_| {
            Rect::from_center_size(Point::ORIGIN, (Nm::from_mm(1.0), Nm::from_mm(1.0)))
        });

        // Should have 2 entries: 1 component + 1 trace segment
        assert_eq!(
            world.spatial().len(),
            2,
            "Should have component + trace in spatial index"
        );
    }

    #[test]
    fn test_spatial_index_trace_layer_mask() {
        use crate::components::trace::{Trace, TraceSegment, TraceSource};

        let mut world = BoardWorld::new();

        // Spawn trace on bottom layer
        let trace = Trace {
            segments: vec![TraceSegment::new(
                Point::from_mm(0.0, 0.0),
                Point::from_mm(10.0, 0.0),
            )],
            width: Nm::from_mm(0.2),
            layer: Layer::BottomCopper,
            net_id: Some(NetId::new(0)),
            locked: false,
            source: TraceSource::Manual,
        };
        world.spawn_entity(trace);

        world.rebuild_spatial_index_with_traces(|_| {
            Rect::from_center_size(Point::ORIGIN, (Nm::from_mm(1.0), Nm::from_mm(1.0)))
        });

        // Query on top layer should find nothing
        let found = world.query_region_on_layers(
            Rect::from_points(Point::from_mm(-1.0, -1.0), Point::from_mm(11.0, 1.0)),
            Layer::TopCopper.to_copper_mask(),
        );
        assert!(
            found.is_empty(),
            "Bottom trace should not appear in top layer query"
        );

        // Query on bottom layer should find it
        let found = world.query_region_on_layers(
            Rect::from_points(Point::from_mm(-1.0, -1.0), Point::from_mm(11.0, 1.0)),
            Layer::BottomCopper.to_copper_mask(),
        );
        assert_eq!(
            found.len(),
            1,
            "Bottom trace should appear in bottom layer query"
        );
    }
}
