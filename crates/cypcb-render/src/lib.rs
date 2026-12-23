//! CodeYourPCB WASM Rendering Bridge
//!
//! This crate provides the interface for the CodeYourPCB web viewer.
//! It bridges Rust board data to JavaScript, enabling the web UI to:
//!
//! - Load and parse `.cypcb` source files (native mode)
//! - Load pre-parsed JSON snapshots (WASM mode)
//! - Retrieve structured board snapshots for rendering
//! - Query components at specific coordinates
//!
//! # Feature Flags
//!
//! - `native` (default): Full parsing support with tree-sitter
//! - `wasm`: WASM-compatible build without tree-sitter (parsing done in JavaScript)
//!
//! # Architecture
//!
//! The rendering happens in JavaScript/Canvas - this crate only provides data.
//! The `PcbEngine` struct maintains the board state and provides query methods.
//!
//! In native mode, `load_source()` parses the .cypcb source directly.
//! In WASM mode, `load_snapshot()` receives pre-parsed JSON from JavaScript.

mod snapshot;

pub use snapshot::*;

/// The byte range a diagnostic's first label covers, or the start of the file.
///
/// Both `ParseError` and `SyncError` carry their location as a miette label,
/// and this is the one place that has to know it.
fn first_label(diagnostic: &dyn miette::Diagnostic) -> (usize, usize) {
    diagnostic
        .labels()
        .and_then(|mut labels| labels.next())
        .map(|label| (label.offset(), label.offset() + label.len()))
        .unwrap_or((0, 0))
}

/// Where a board block wrote its `fab`, so an unknown name is underlined on the
/// line that wrote it rather than at the top of the file.
fn fab_span(file: &cypcb_parser::ast::SourceFile) -> Option<(usize, usize)> {
    let fab = file.board()?.fab.as_ref()?;
    Some((fab.span.start, fab.span.end))
}

use cypcb_core::{Nm, Point};
use cypcb_drc::{run_drc, DesignRules, DrcViolation};
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::{
    components::trace::{Trace, Via},
    BoardWorld, Entity, FootprintRef, Layer, NetConnections, NetId, PadInstance, PadShape,
    PinConnection, Position, RefDes, Rotation, Value,
};

// Both builds parse now. Native uses the tree-sitter parser; the browser build
// uses the Rust reader, which needs no C and is checked against the other one
// in `cypcb-parser/tests/differential.rs`.
#[cfg(any(feature = "native", feature = "wasm"))]
use cypcb_world::sync_ast_to_world;

/// The name a design goes by when it has no path.
///
/// A browser tab has no filesystem, so an import is resolved against the
/// design's own directory - which is nothing - and `lib/blocks.cypcb` stays
/// `lib/blocks.cypcb`. That is the key the host is asked for.
#[cfg(any(feature = "native", feature = "wasm"))]
const DESIGN_ORIGIN: &str = "design.cypcb";

/// Read `.cypcb` with whichever parser this build has.
#[cfg(any(feature = "native", feature = "wasm"))]
fn parse_source_text(source: &str) -> cypcb_parser::ParseResult<cypcb_parser::SourceFile> {
    #[cfg(feature = "native")]
    {
        cypcb_parser::parse(source)
    }
    #[cfg(all(not(feature = "native"), feature = "wasm"))]
    {
        cypcb_parser::reader::read(source)
    }
}

// WASM-specific imports (only when targeting wasm32)
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

/// PCB Engine - main interface for JavaScript.
///
/// Maintains the board state and provides methods for loading source,
/// getting snapshots, and querying the board.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct PcbEngine {
    world: BoardWorld,
    /// The library of the design loaded now: built from scratch by every load
    /// and published on the world, so sync, the checker and the router all
    /// resolve pads through the same table.
    footprint_lib: FootprintLibrary,
    /// Footprints the host fetched, by name. They outlive a load - the host
    /// registers once and re-parses many times - and every load starts from
    /// them and the built-ins.
    fetched_footprints: std::collections::HashMap<String, cypcb_world::footprint::Footprint>,
    source: String,
    /// DRC violations from the last load.
    violations: Vec<DrcViolation>,
    /// What the design accepts out of the last check.
    accepted: Vec<cypcb_drc::Accepted>,
    /// `accept` statements the last check found nothing for.
    unmatched: Vec<cypcb_drc::Unmatched>,
    /// Parse and sync errors from the last load, with the line each is on.
    diagnostics: Vec<SourceDiagnostic>,
    /// Time taken for last DRC run in milliseconds.
    drc_duration_ms: u64,
    /// Package name -> 3D model identifier, supplied by the host.
    ///
    /// The same story as a fetched footprint: nothing in a `.cypcb` file says
    /// which 3D model a package has, and the viewer learns it from a supplier
    /// at runtime.
    model_3d: std::collections::HashMap<String, String>,
    /// Traces as they stood before an edit, by ticket. Every load forgets
    /// them: a ticket names an entity of the board it was taken from.
    remembered: Vec<TraceState>,
    /// The files the host gave for the imports of the design on the board.
    imported: std::collections::HashMap<String, String>,
}

/// A trace as it stood before an edit, with everything the board holds about
/// it, so undoing the edit gives back the same copper.
struct TraceState {
    entity: Entity,
    trace: cypcb_world::components::trace::Trace,
    net: Option<cypcb_world::NetId>,
    neck: Option<cypcb_world::components::trace::TraceNeck>,
    curve: Option<cypcb_world::components::trace::Curve>,
}

// WASM-exposed methods
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl PcbEngine {
    /// Create a new PcbEngine instance.
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen(constructor))]
    pub fn new() -> PcbEngine {
        console_error_panic_hook::set_once();
        PcbEngine {
            world: BoardWorld::new(),
            footprint_lib: FootprintLibrary::new(),
            fetched_footprints: std::collections::HashMap::new(),
            source: String::new(),
            violations: Vec::new(),
            accepted: Vec::new(),
            unmatched: Vec::new(),
            diagnostics: Vec::new(),
            drc_duration_ms: 0,
            #[cfg(any(feature = "native", feature = "wasm"))]
            model_3d: std::collections::HashMap::new(),
            remembered: Vec::new(),
            imported: std::collections::HashMap::new(),
        }
    }

    /// Load a pre-parsed board snapshot (WASM mode).
    ///
    /// This method receives a BoardSnapshot that was parsed in JavaScript
    /// and populates the internal world state for queries.
    ///
    /// Returns an empty string on success, or an error message on failure.
    #[cfg(target_arch = "wasm32")]
    pub fn load_snapshot(&mut self, snapshot_js: wasm_bindgen::JsValue) -> String {
        // Deserialize the snapshot from JavaScript
        let snapshot: Result<BoardSnapshot, _> = serde_wasm_bindgen::from_value(snapshot_js);
        match snapshot {
            Ok(snap) => {
                self.populate_from_snapshot(&snap);
                // Run DRC after populating world
                self.run_drc_internal();
                String::new()
            }
            Err(e) => format!("Failed to deserialize snapshot: {}", e),
        }
    }

    /// Load a pre-parsed board snapshot from JSON (native mode).
    ///
    /// The browser hands the engine a snapshot as a `JsValue`; natively the
    /// same thing arrives as JSON, so the path a viewer takes can be tested
    /// without a browser. Without this the only proof that a zone sent in
    /// comes back as filled copper would be someone opening the page.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_snapshot_json(&mut self, snapshot_json: &str) -> String {
        match serde_json::from_str::<BoardSnapshot>(snapshot_json) {
            Ok(snapshot) => {
                self.populate_from_snapshot(&snapshot);
                self.run_drc_internal();
                String::new()
            }
            Err(e) => format!("Failed to deserialize snapshot: {}", e),
        }
    }

    /// Get a snapshot of the current board state for rendering (WASM version).
    ///
    /// Returns a JsValue that can be used directly in JavaScript.
    #[cfg(target_arch = "wasm32")]
    pub fn get_snapshot(&mut self) -> wasm_bindgen::JsValue {
        let snapshot = self.build_snapshot();
        serde_wasm_bindgen::to_value(&snapshot).unwrap_or(wasm_bindgen::JsValue::NULL)
    }

    /// Get a snapshot of the current board state for rendering (native version).
    ///
    /// Returns a JSON string for non-WASM targets.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn get_snapshot(&mut self) -> String {
        let snapshot = self.build_snapshot();
        serde_json::to_string(&snapshot).unwrap_or_else(|_| "{}".to_string())
    }

    /// Register a footprint the host fetched at runtime (WASM version).
    ///
    /// A `.cypcb` file names a package - "LQFP-48" - without describing its
    /// pads, and for a part that is not in the built-in library the viewer
    /// fetches the geometry from a supplier after the fact. Registering it here
    /// puts it in the same library the parser resolves against, so the next
    /// `load_source` places real copper instead of an empty outline.
    ///
    /// This is what lets the engine own parsing. Without it the viewer has to
    /// keep its own parser purely so it can consult its own footprint registry.
    ///
    /// Registrations survive re-parsing: a footprint the design file defines
    /// itself still wins while it exists, and this one comes back when it goes.
    ///
    /// Returns an empty string on success, or the deserialisation error.
    #[cfg(target_arch = "wasm32")]
    pub fn register_footprint(
        &mut self,
        name: &str,
        pads_js: wasm_bindgen::JsValue,
        silk_js: wasm_bindgen::JsValue,
    ) -> String {
        let pads = match serde_wasm_bindgen::from_value::<Vec<PadInfo>>(pads_js) {
            Ok(pads) => pads,
            Err(e) => return format!("Failed to deserialize pads: {}", e),
        };
        // Silk is optional: a footprint may arrive with pads and no legend.
        let silk = if silk_js.is_undefined() || silk_js.is_null() {
            Vec::new()
        } else {
            match serde_wasm_bindgen::from_value::<Vec<SilkInfo>>(silk_js) {
                Ok(silk) => silk,
                Err(e) => return format!("Failed to deserialize silk: {}", e),
            }
        };
        self.register_footprint_pads(name, &pads, &silk);
        String::new()
    }

    /// Register a footprint the host fetched at runtime (native version).
    ///
    /// Takes the pads as a JSON array. See the WASM counterpart for why this
    /// exists.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn register_footprint(&mut self, name: &str, pads_json: &str, silk_json: &str) -> String {
        let pads = match serde_json::from_str::<Vec<PadInfo>>(pads_json) {
            Ok(pads) => pads,
            Err(e) => return format!("Failed to deserialize pads: {}", e),
        };
        let silk = if silk_json.trim().is_empty() {
            Vec::new()
        } else {
            match serde_json::from_str::<Vec<SilkInfo>>(silk_json) {
                Ok(silk) => silk,
                Err(e) => return format!("Failed to deserialize silk: {}", e),
            }
        };
        self.register_footprint_pads(name, &pads, &silk);
        String::new()
    }

    /// What IPC-2221 says about its own answer for this current.
    ///
    /// The width above is a number and nothing else, which is how the viewer
    /// came to apply a 48mm auto-width to a 40A net without a word. The
    /// calculator has always known when its answer is off the end of the data
    /// it was fitted to - `cypcb-calc` reports current past 35A, a temperature
    /// rise outside 10C to 100C, a width past 10mm - and every caller in this
    /// workspace dropped that until the checker and the language server
    /// started reading it.
    ///
    /// One sentence, already joined, or an empty string when there is nothing
    /// to say - which is the ordinary case for an ordinary net.
    pub fn trace_width_notes_for_current_ma(&self, current_ma: f64) -> String {
        if current_ma <= 0.0 {
            return String::new();
        }
        // The same parameters `min_trace_width_for_current_ma` uses, so the
        // notes describe the number beside them: external, 1oz, a 10C rise.
        let params = cypcb_calc::TraceWidthParams::new(current_ma / 1000.0);
        cypcb_calc::TraceWidthCalculator::calculate(&params)
            .warnings
            .iter()
            .map(|warning| warning.to_string())
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// Minimum trace width for a current, in nanometers.
    ///
    /// IPC-2221 for an external layer, 10C rise, 1 oz copper - the same
    /// defaults the router and the language server use, because all three go
    /// through `cypcb-calc`. The viewer carried three copies of this
    /// arithmetic and the language server a fourth, and they had already
    /// drifted apart on how thick an ounce of copper is.
    ///
    /// Returns 0 for a current of zero or less: no constraint to check.
    pub fn min_trace_width_for_current_ma(&self, current_ma: f64) -> f64 {
        if current_ma <= 0.0 {
            return 0.0;
        }
        cypcb_calc::TraceWidthCalculator::min_width_for_current(current_ma / 1000.0, true).0 as f64
    }

    /// Record which 3D model a package uses.
    ///
    /// Takes plain strings, so the same method serves both targets. Like
    /// [`register_footprint`](Self::register_footprint), this exists because
    /// the fact arrives from a supplier after the source was written, and the
    /// engine has to own it for the viewer to stop keeping its own copy of the
    /// board model.
    pub fn register_3d_model(&mut self, package: &str, model: &str) {
        self.model_3d.insert(package.to_string(), model.to_string());
    }

    /// Parse `.cypcb` source and load it into the board model.
    ///
    /// Available wherever the tree-sitter parser is compiled in, which includes
    /// wasm32 - the parser builds for that target and the resulting module is
    /// no larger than one that leaves parsing to JavaScript.
    ///
    /// Returns an empty string on success, or the collected parse and semantic
    /// errors joined by newlines. The board state is updated even when there are
    /// errors, so partial results stay visible. DRC runs afterwards either way.
    /// Load a design whose imports the host has already fetched.
    ///
    /// `files_json` is a JSON object mapping each path an `import` writes to
    /// its text: `{"lib/blocks.cypcb": "module Divider { ... }"}`. A browser
    /// tab has no filesystem, so the engine cannot open `lib/blocks.cypcb`
    /// itself; before this, a design split across files loaded in the viewer
    /// as `unknown module` for every block it imports, while the same file
    /// checks on the command line.
    ///
    /// Paths are resolved the way they are on disk - relative to the importing
    /// file, cycles refused, `import A, B from` taking only what it names - so
    /// a library may be built from libraries as long as the host supplies each
    /// of them. Anything the host did not supply comes back as the same
    /// unreadable-import error, saying what it did supply.
    #[cfg(any(feature = "native", feature = "wasm"))]
    #[must_use = "the errors of a board that did not load are in this string"]
    pub fn load_source_with_imports(&mut self, source: &str, files_json: &str) -> String {
        let files: std::collections::HashMap<String, String> =
            match serde_json::from_str(files_json) {
                Ok(files) => files,
                Err(reason) => {
                    return format!(
                        "the imported files are not a JSON object of path to text: {reason}"
                    );
                }
            };
        self.imported = files.clone();
        self.load_source_resolving(source, &cypcb_parser::FromMemory::new(files))
    }

    #[cfg(any(feature = "native", feature = "wasm"))]
    #[must_use = "the errors of a board that did not load are in this string"]
    pub fn load_source(&mut self, source: &str) -> String {
        // No host files: an import then reports that nothing was supplied,
        // which is a truer answer than the `unknown module` the design used to
        // come back with.
        self.imported.clear();
        self.load_source_resolving(
            source,
            &cypcb_parser::FromMemory::new(std::collections::HashMap::new()),
        )
    }

    /// Read a `.cypcb` design and say what the reader found wrong, and do
    /// nothing else.
    ///
    /// `load_source` is parse, imports, board model and the whole DRC in one
    /// call, so a host that wants to know only whether a text reads - or how
    /// long reading it takes - had no way to ask. This is the first step of
    /// `load_source` on its own: no import is resolved, no board is built and
    /// the engine keeps the board, the diagnostics and the violations it had.
    ///
    /// Returns an empty string when the text reads, and the reader's messages
    /// joined by newlines otherwise, the form `load_source` answers in.
    #[cfg(any(feature = "native", feature = "wasm"))]
    #[must_use = "the errors of a text that did not read are in this string"]
    pub fn parse_only(&self, source: &str) -> String {
        parse_source_text(source)
            .errors
            .iter()
            .map(|e| format!("{e}"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Read a KiCad board and say what the reader found wrong, and do nothing
    /// else: the parse-only call for `.kicad_pcb`, as `load_kicad` is for
    /// `load_source`. Empty when the text reads.
    #[cfg(any(feature = "native", feature = "wasm"))]
    #[must_use = "the reader's message for a text that did not read is in this string"]
    pub fn parse_kicad_only(&self, source: &str) -> String {
        match cypcb_kicad::pcb_parser::parse_kicad_pcb_str(source) {
            Ok(_) => String::new(),
            Err(e) => format!("{e}"),
        }
    }

    #[cfg(any(feature = "native", feature = "wasm"))]
    fn load_source_resolving(
        &mut self,
        source: &str,
        imports: &dyn cypcb_parser::ImportSource,
    ) -> String {
        self.source = source.to_string();
        self.world.clear();
        self.remembered.clear();
        self.violations.clear();
        self.accepted.clear();
        self.unmatched.clear();
        self.drc_duration_ms = 0;

        // Parse the source
        let parse_result = parse_source_text(source);

        // Collect parse errors. The message goes to the caller as before; the
        // span goes with it now, because the editor cannot recover a line from
        // a sentence and used to guess line 1.
        self.diagnostics.clear();
        let mut errors: Vec<String> = Vec::new();
        for e in &parse_result.errors {
            let message = format!("{e}");
            let (start, end) = first_label(e);
            self.diagnostics.push(SourceDiagnostic::from_span(
                message.clone(),
                source,
                start,
                end,
            ));
            errors.push(message);
        }

        // What this design imports, resolved against whatever the host could
        // give us. A design that imports nothing costs one walk of its own
        // definitions.
        let mut import_errors = Vec::new();
        let resolved = cypcb_parser::resolve_imports_from(
            &parse_result.value,
            std::path::Path::new(DESIGN_ORIGIN),
            imports,
            &mut import_errors,
        );
        for err in &import_errors {
            let message = format!("{err}");
            self.diagnostics
                .push(SourceDiagnostic::from_span(message.clone(), source, 0, 0));
            errors.push(message);
        }

        // Sync AST to world, from a library nothing earlier brought in. Sync
        // publishes it on the world itself.
        self.footprint_lib = self.library_to_load_into();
        let sync_result =
            sync_ast_to_world(&resolved, source, &mut self.world, &mut self.footprint_lib);

        // Collect sync errors, spans included. An error raised inside an
        // imported file carries that file's offsets, which name nothing in the
        // text on screen, so it is reported at the start of the design rather
        // than at a position invented for it.
        for err in &sync_result.errors {
            let message = format!("{err}");
            let (start, end) = first_label(err);
            let (start, end) = if end <= source.len() {
                (start, end)
            } else {
                (0, 0)
            };
            self.diagnostics.push(SourceDiagnostic::from_span(
                message.clone(),
                source,
                start,
                end,
            ));
            errors.push(message);
        }

        // A fab name this tool does not have. The CLI refuses one outright;
        // the editor cannot, because it still has to draw the board - so it
        // falls back to JLCPCB and says so here rather than grading the design
        // against a table nobody asked for and looking correct while it does.
        if let (fallback, Some(unknown)) = cypcb_drc::table_for_editor(&self.world) {
            let named = &unknown.name;
            let available: Vec<&str> = cypcb_rules::presets::RulesPreset::all()
                .iter()
                .map(|preset| preset.name())
                .collect();
            let message = format!(
                "The board asks for fab '{}', which is not a preset this tool has. \
                 Checking against {} instead. Available presets: {}",
                named,
                fallback.name(),
                available.join(", ")
            );
            let (start, end) = fab_span(&resolved).unwrap_or((0, 0));
            self.diagnostics
                .push(SourceDiagnostic::from_span(message, source, start, end));
        }

        // And what the board did not say, which the browser never showed at
        // all - the CLI learned to print these on 2026-08-08.
        for warning in &sync_result.warnings {
            let message = format!("{warning}");
            let (start, end) = (
                warning.span.offset(),
                warning.span.offset() + warning.span.len(),
            );
            self.diagnostics
                .push(SourceDiagnostic::from_span(message, source, start, end));
        }

        // Run DRC after sync (even if there were parse/sync errors, check what we have)
        self.run_drc_internal();

        if errors.is_empty() {
            String::new()
        } else {
            errors.join("\n")
        }
    }

    /// Load a KiCad board.
    ///
    /// The viewer could open the project's own `.cypcb` and nothing else,
    /// while the command line learned to read, check, route and write KiCad
    /// boards. A user with a `.kicad_pcb` had no way to look at it here.
    ///
    /// Returns an empty string on success and the reader's own message
    /// otherwise. Anything the importer would not carry - a pour whose outline
    /// it will not approximate - comes back as a diagnostic rather than
    /// disappearing, the same way the CLI prints it.
    #[cfg(any(feature = "native", feature = "wasm"))]
    pub fn load_kicad(&mut self, source: &str) -> String {
        self.source = source.to_string();
        self.world.clear();
        self.remembered.clear();
        self.violations.clear();
        self.accepted.clear();
        self.unmatched.clear();
        self.diagnostics.clear();
        self.drc_duration_ms = 0;

        let parsed = match cypcb_kicad::pcb_parser::parse_kicad_pcb_str(source) {
            Ok(parsed) => parsed,
            Err(e) => {
                let message = format!("{e}");
                self.diagnostics
                    .push(SourceDiagnostic::from_span(message.clone(), source, 0, 0));
                return message;
            }
        };

        for refusal in parsed
            .metadata
            .zone_refusals
            .iter()
            .chain(parsed.metadata.text_refusals.iter())
        {
            self.diagnostics
                .push(SourceDiagnostic::from_span(refusal.clone(), source, 0, 0));
        }

        for note in &parsed.metadata.placement_notes {
            self.diagnostics
                .push(SourceDiagnostic::from_span(note.clone(), source, 0, 0));
        }

        self.world = parsed.world;
        self.remembered.clear();
        self.footprint_lib = parsed.library;
        self.world.set_footprints(self.footprint_lib.clone());
        self.world
            .rebuild_spatial_index_from_library(&self.footprint_lib);
        // As `check` reads the file: what is open is asked of the copper KiCad
        // fills, and KiCad fills a zone by what the zone states.
        self.world.fill_pours_by(&parsed.pour_fills);

        // The copper the file already carries. Without it a routed board opens
        // as an unrouted one.
        //
        // Drawn by hand, as `from-kicad` marks it: the person drew it in KiCad,
        // and the router's own copper is what a reroute clears. Marked as the
        // router's, a KiCad board's copper was ripped up by the first autoroute
        // in the viewer and not by the same run on the command line, and a save
        // reported it as routed copper written down as drawn by hand.
        if let Some(routes) = parsed.reference_routes {
            cypcb_router::apply_routes_as(
                &mut self.world,
                &routes,
                cypcb_world::components::trace::TraceSource::Manual,
            );
            self.world
                .rebuild_spatial_index_from_library(&self.footprint_lib);
        }

        self.run_drc_internal();
        String::new()
    }

    /// Query components at a specific point.
    ///
    /// Returns reference designator strings.
    pub fn query_point(&mut self, x_nm: i64, y_nm: i64) -> Vec<String> {
        let point: Point = Point::new(Nm(x_nm), Nm(y_nm));
        let entities: Vec<Entity> = self.world.query_point(point);

        let mut refdes_list: Vec<String> = Vec::new();
        for entity in entities {
            let maybe_refdes: Option<&RefDes> = self.world.get::<RefDes>(entity);
            if let Some(refdes) = maybe_refdes {
                let s: String = refdes.as_str().to_string();
                refdes_list.push(s);
            }
        }

        refdes_list
    }

    // ========================================================================
    // Trace Mutation API
    // ========================================================================

    /// Add a trace to the board.
    ///
    /// Creates a Manual Trace entity with the given parameters,
    /// updates the spatial index, and returns the entity index.
    ///
    /// `segments_json` is a JSON array of `[x1, y1, x2, y2, ...]` coordinate
    /// pairs in nanometers (flat array, 4 values per segment).
    ///
    /// Returns the entity index (u32) on success, or u32::MAX on error.
    pub fn add_trace(
        &mut self,
        net_name: &str,
        layer_str: &str,
        width_nm: i64,
        segments_flat: &[i64],
    ) -> u32 {
        use cypcb_world::components::trace::{Trace as TraceComp, TraceSegment, TraceSource};

        // Parse layer
        let layer = match parse_layer(layer_str) {
            Ok(l) => l,
            Err(_) => return u32::MAX,
        };

        // Segments come as flat array: [x1, y1, x2, y2, x1, y1, x2, y2, ...]
        if segments_flat.len() < 4 || !segments_flat.len().is_multiple_of(4) {
            return u32::MAX;
        }

        let mut segments = Vec::with_capacity(segments_flat.len() / 4);
        for chunk in segments_flat.chunks_exact(4) {
            segments.push(TraceSegment::new(
                Point::new(Nm(chunk[0]), Nm(chunk[1])),
                Point::new(Nm(chunk[2]), Nm(chunk[3])),
            ));
        }

        // Intern the net name
        let net_id = self.world.intern_net(net_name);

        let trace = TraceComp {
            segments,
            width: Nm(width_nm),
            layer,
            net_id: Some(net_id),
            locked: false,
            source: TraceSource::Manual,
        };

        let entity = self.world.spawn_entity((trace, net_id));

        // Rebuild spatial index to include the new trace
        self.rebuild_spatial_index_full();

        entity.index()
    }

    /// Add a trace from a JSON segments string (WASM-friendly).
    ///
    /// `segments_json` is a JSON array of flat coordinates:
    /// `[x1, y1, x2, y2, x3, y3, x4, y4, ...]` (4 values per segment).
    ///
    /// Returns the entity index (u32) on success, or u32::MAX on error.
    #[cfg(target_arch = "wasm32")]
    pub fn add_trace_json(
        &mut self,
        net_name: &str,
        layer_str: &str,
        width_nm: i64,
        segments_json: &str,
    ) -> u32 {
        let coords: Vec<i64> = match serde_json::from_str(segments_json) {
            Ok(v) => v,
            Err(_) => return u32::MAX,
        };
        self.add_trace(net_name, layer_str, width_nm, &coords)
    }

    /// Remove a trace by entity index.
    ///
    /// Returns `true` if the trace was found and removed, `false` otherwise.
    pub fn remove_trace(&mut self, trace_id: u32) -> bool {
        // Find the actual entity with this index among trace entities
        let entity_to_remove = self.find_trace_entity(trace_id);

        if let Some(entity) = entity_to_remove {
            self.world.ecs_mut().despawn(entity);
            self.rebuild_spatial_index_full();
            true
        } else {
            false
        }
    }

    /// Take a trace off the board so that it can be put back.
    ///
    /// Returns a ticket for [`Self::restore_trace`], or `u32::MAX` when there is
    /// no such trace. [`Self::remove_trace`] is for copper nobody will ask for
    /// again: a trace rebuilt from its net, its layer and one width comes back
    /// unlocked, without its neck, its curve or the widths of its segments.
    pub fn take_trace(&mut self, trace_id: u32) -> u32 {
        use cypcb_world::components::trace::{Curve, Trace as TraceComp, TraceNeck};

        let Some(ticket) = self.remember_trace(trace_id) else {
            return u32::MAX;
        };
        let entity = self.remembered[ticket].entity;
        // The entity stays, empty, so the trace comes back under the id every
        // earlier step of the undo history knows it by.
        self.world
            .ecs_mut()
            .entity_mut(entity)
            .remove::<(TraceComp, TraceNeck, Curve, cypcb_world::NetId)>();
        self.rebuild_spatial_index_full();
        u32::try_from(ticket).unwrap_or(u32::MAX)
    }

    /// Give a trace other segments and leave everything else about it alone:
    /// its id, net, layer, width, lock and neck.
    ///
    /// `segments_json` is a flat array of five numbers a segment, in
    /// nanometres: `[x1,y1,x2,y2,width, ...]`, the width 0 where the segment
    /// runs at the trace's own. Returns a ticket for [`Self::restore_trace`],
    /// or `u32::MAX` when there is no such trace or the array does not read;
    /// the trace is then as it was.
    pub fn edit_trace(&mut self, trace_id: u32, segments_json: &str) -> u32 {
        use cypcb_world::components::trace::{
            Curve, Trace as TraceComp, TraceSegment, TraceSource,
        };

        let Ok(numbers) = serde_json::from_str::<Vec<i64>>(segments_json) else {
            return u32::MAX;
        };
        if numbers.is_empty() || !numbers.len().is_multiple_of(5) {
            return u32::MAX;
        }
        let segments: Vec<TraceSegment> = numbers
            .chunks_exact(5)
            .map(|chunk| {
                let mut segment = TraceSegment::new(
                    Point::new(Nm(chunk[0]), Nm(chunk[1])),
                    Point::new(Nm(chunk[2]), Nm(chunk[3])),
                );
                segment.width = (chunk[4] > 0).then_some(Nm(chunk[4]));
                segment
            })
            .collect();

        let Some(ticket) = self.remember_trace(trace_id) else {
            return u32::MAX;
        };
        let state = &self.remembered[ticket];
        let (entity, mut trace) = (state.entity, state.trace.clone());
        trace.segments = segments;
        trace.source = TraceSource::Manual;
        let mut on_board = self.world.ecs_mut().entity_mut(entity);
        // Copper somebody moved by hand is no longer the arc it was drawn as.
        on_board.insert::<TraceComp>(trace).remove::<Curve>();
        self.rebuild_spatial_index_full();
        u32::try_from(ticket).unwrap_or(u32::MAX)
    }

    /// Put a trace back as it stood when the ticket was given.
    ///
    /// Returns the trace's id, or `u32::MAX` when the ticket is from a board
    /// that is no longer loaded.
    pub fn restore_trace(&mut self, ticket: u32) -> u32 {
        use cypcb_world::components::trace::{Curve, TraceNeck};

        let Some(state) = self.remembered.get(ticket as usize) else {
            return u32::MAX;
        };
        let Ok(mut on_board) = self.world.ecs_mut().get_entity_mut(state.entity) else {
            return u32::MAX;
        };
        on_board.insert(state.trace.clone());
        if let Some(net) = state.net {
            on_board.insert(net);
        }
        match state.neck {
            Some(neck) => on_board.insert(neck),
            None => on_board.remove::<TraceNeck>(),
        };
        match state.curve {
            Some(curve) => on_board.insert(curve),
            None => on_board.remove::<Curve>(),
        };
        let id = state.entity.index();
        self.rebuild_spatial_index_full();
        id
    }

    /// Query for a trace entity at a given point with tolerance.
    ///
    /// Returns the trace entity index if found, or u32::MAX if not.
    /// Tolerance is in nanometers — the point is expanded into a
    /// query rectangle of `2*tolerance` side length.
    pub fn get_trace_at_point(&mut self, x_nm: i64, y_nm: i64, tolerance_nm: i64) -> u32 {
        use cypcb_core::Rect;
        use cypcb_world::components::trace::Trace as TraceComp;

        let query_rect = Rect::new(
            Point::new(Nm(x_nm - tolerance_nm), Nm(y_nm - tolerance_nm)),
            Point::new(Nm(x_nm + tolerance_nm), Nm(y_nm + tolerance_nm)),
        );

        let candidates = self.world.query_region(query_rect);
        let query_point = Point::new(Nm(x_nm), Nm(y_nm));

        // Find the closest trace among candidates
        let mut best_entity: Option<u32> = None;
        let mut best_dist: i64 = i64::MAX;

        for entity in candidates {
            let trace_opt: Option<&TraceComp> = self.world.get::<TraceComp>(entity);
            if let Some(trace) = trace_opt {
                // Check point-to-segment distance for each segment
                for (seg, width) in trace.strokes() {
                    let half_width = width.0 / 2;
                    let dist = point_to_segment_distance(query_point, seg.start, seg.end);
                    // If within the copper width, it's a hit
                    if dist <= half_width + tolerance_nm && dist < best_dist {
                        best_dist = dist;
                        best_entity = Some(entity.index());
                    }
                }
            }
        }

        best_entity.unwrap_or(u32::MAX)
    }

    /// Run DRC and return violation count.
    ///
    /// This runs a full DRC check (incremental optimization deferred)
    /// and updates the internal violation list.
    pub fn run_drc_incremental(&mut self) -> usize {
        self.run_drc_internal();
        self.violations.len()
    }

    /// Rotate a component by delta millidegrees.
    ///
    /// Finds the component by reference designator and applies the rotation.
    /// Returns `true` on success, `false` if the component was not found.
    pub fn rotate_component(&mut self, refdes: &str, delta_mdeg: i32) -> bool {
        let ok = self.world.rotate_component(refdes, delta_mdeg);
        if ok {
            self.rebuild_spatial_index_full();
            self.run_drc_internal();
        }
        ok
    }

    /// Set the board outline size in nanometers.
    ///
    /// Returns `true` on success, `false` if no board entity exists.
    pub fn set_board_size(&mut self, width_nm: i64, height_nm: i64) -> bool {
        let ok = self.world.set_board_size(Nm(width_nm), Nm(height_nm));
        if ok {
            self.run_drc_internal();
        }
        ok
    }

    /// Get the number of trace entities in the world.
    pub fn trace_count(&mut self) -> usize {
        let ecs = self.world.ecs_mut();
        let mut query = ecs.query::<&cypcb_world::components::trace::Trace>();
        query.iter(ecs).count()
    }

    /// Export all traces and vias as DSL `trace` blocks.
    ///
    /// Iterates all Trace and Via entities in the ECS, groups them by net,
    /// and emits properly formatted DSL trace blocks with `path` coordinates.
    ///
    /// Coordinates use 6 decimal places in mm for deterministic round-trip:
    /// nm → mm string → parse → nm gives exactly the original value.
    ///
    /// Returns an empty string if there are no traces.
    pub fn export_traces_as_dsl(&mut self) -> String {
        cypcb_world::dsl::traces_as_dsl(&mut self.world)
    }

    /// What to write so that `text` becomes the board on the screen.
    ///
    /// Answers `{"source": ..., "traces": ...}`: the text without the `trace`
    /// blocks whose copper has been moved or deleted here, and blocks for the
    /// copper the rest of it does not state. The host puts the second in its
    /// own section of the first.
    ///
    /// [`Self::export_traces_as_dsl`] is every trace there is, and a host that
    /// put those beside the text wrote each hand-written trace again on every
    /// save, and found a deleted one back on the next load.
    #[cfg(any(feature = "native", feature = "wasm"))]
    pub fn copper_to_save(&mut self, text: &str) -> String {
        let mut stated = self.world_of(text);
        let mut loaded = self.world_of(&self.source);
        let beside = cypcb_world::dsl::copper_beside(&mut self.world, &mut stated, &mut loaded);
        let mut source = text.to_string();
        for (start, end) in beside.outdated.into_iter().rev() {
            let end = end + usize::from(source[end..].starts_with('\n'));
            // A block between two blank lines leaves one of them.
            let alone = source[..start].ends_with("\n\n") && source[end..].starts_with('\n');
            source.replace_range(start..end + usize::from(alone), "");
        }
        serde_json::json!({ "source": source, "traces": beside.written }).to_string()
    }

    /// The whole board as a `.cypcb` design - the text `from-kicad` writes.
    ///
    /// A KiCad board is saved as a design of this language, beside the file it
    /// came from and never over it: the importer does not carry everything a
    /// `.kicad_pcb` holds, so writing the board back as KiCad would lose what
    /// it drops, and splicing trace blocks onto the KiCad text lost the copper.
    pub fn design_as_dsl(&mut self) -> String {
        cypcb_world::dsl::board_as_dsl(&mut self.world)
    }

    /// What [`Self::design_as_dsl`] cannot write, one line per kind, joined by
    /// newlines: `2 zone(s) not written: ...`. Empty when the design is the
    /// whole board.
    ///
    /// A person who saves a KiCad board as a design believes they have their
    /// board, so what the file leaves out is shown to them, not left in it.
    pub fn design_not_written(&mut self) -> String {
        cypcb_world::dsl::board_as_dsl_reporting(&mut self.world)
            .not_written
            .join("\n")
    }

    /// Get the minimum copper clearance in nanometers.
    ///
    /// Returns the clearance value from the active design rules (default preset).
    /// Used by the JS routing engine to enforce clearance during interactive routing.
    pub fn get_min_clearance_nm(&self) -> i64 {
        self.preset().constraints().min_clearance.0
    }

    /// Get the last load's diagnostics as JSON, with the line each one is on.
    ///
    /// `load_source` returns the messages as one string, and the editor used to
    /// recover a line from them by scanning for the word "line" followed by a
    /// number. No parse or sync error writes that - the location lives in a
    /// span - so every squiggle landed on line 1 whatever line the fault was
    /// on. The span is carried across as a line and column here instead.
    pub fn get_diagnostics_json(&self) -> String {
        // The statements that accept nothing are read from the last check and
        // not from the load: copper drawn since can give one its finding.
        let unmatched = self.unmatched.iter().map(|unmatched| {
            SourceDiagnostic::from_span(
                format!("This accepts nothing: {}", unmatched.why),
                &self.source,
                unmatched.span.start,
                unmatched.span.end,
            )
        });
        let all: Vec<SourceDiagnostic> =
            self.diagnostics.iter().cloned().chain(unmatched).collect();
        serde_json::to_string(&all).unwrap_or_else(|_| "[]".to_string())
    }

    /// The table the board is checked against, named as `cypcb check` names
    /// it after "against", so the status can say what the count is measured by.
    pub fn drc_table(&self) -> String {
        self.preset().name().to_string()
    }

    /// Get the last check's DRC violations as JSON.
    ///
    /// This is the rule's own report: one entry per place the clearance rule
    /// put in fault - one unbroken run of a trace too close to one pad, via or
    /// other net's trace - so a pair of features in fault at two separate
    /// places is two entries. The reading is grouped by contact
    /// where it is shown - `cypcb check`, the language server and the viewer's
    /// error panel all do that - and the count here stays as the rule made it.
    ///
    /// One body, not two: this was written twice, once behind
    /// `#[cfg(target_arch = "wasm32")]` and once behind its negation, with the
    /// same code in both. The impl block is already `cfg_attr`'d onto
    /// `wasm_bindgen`, so the split bought nothing.
    pub fn get_violations_json(&self) -> String {
        let violations: Vec<ViolationInfo> = self
            .violations
            .iter()
            .map(|v| ViolationInfo::from_drc_located(v, &self.world, &self.source))
            .collect();
        serde_json::to_string(&violations).unwrap_or_else(|_| "[]".to_string())
    }

    /// Route the current board once, as `cypcb route --fast` does.
    ///
    /// Clears existing autorouted traces, routes all unrouted nets,
    /// applies the results, and rebuilds the spatial index.
    ///
    /// Returns a JSON status string: `{"ok":true,"routed":N,"unrouted":N}` on success,
    /// or `{"ok":false,"error":"..."}` on failure.
    pub fn auto_route(&mut self) -> String {
        use cypcb_autoroute::{route_board, AutorouteConfig};
        use cypcb_router::apply_routes;

        // Clear existing autorouted traces first
        self.clear_autorouted_traces();

        let preset = self.preset();
        let rules = cypcb_drc::ruleset_for_world(preset, &self.world);
        let config = AutorouteConfig::one_run();

        let result = route_board(&mut self.world, &self.footprint_lib, &rules, &config);

        let routed = result.route_count();

        if result.status.is_failed() {
            let reason = match &result.status {
                cypcb_router::RoutingStatus::Failed { reason } => reason.clone(),
                _ => "Unknown routing error".into(),
            };
            format!(
                r#"{{"ok":false,"error":"{}"}}"#,
                reason.replace('"', r#"\""#)
            )
        } else {
            let unrouted = match &result.status {
                cypcb_router::RoutingStatus::Partial { unrouted_count } => *unrouted_count,
                _ => 0,
            };
            apply_routes(&mut self.world, &result);
            self.rebuild_spatial_index_full();
            self.run_drc_internal();
            format!(
                r#"{{"ok":true,"routed":{},"unrouted":{}}}"#,
                routed, unrouted
            )
        }
    }

    /// Run the autorouter with user-specified tuning parameters.
    ///
    /// `params_json` is a JSON string with fields:
    /// - `via_cost`: f64 (0.1–10.0, default 1.0) — higher = fewer vias
    /// - `layer_preference`: f64 (-1.0–1.0, default 0.0) — layer bias
    /// - `roundness`: f64 (0.0–1.0, default 0.5) — chamfer aggressiveness
    /// - `density`: f64 (0.5–2.0, default 1.0) — grid density multiplier
    ///
    /// Missing fields use defaults. Values are clamped to valid ranges.
    ///
    /// Returns a JSON status string: `{"ok":true,"routed":N,"unrouted":N}` on success,
    /// or `{"ok":false,"error":"..."}` on failure.
    pub fn auto_route_with_params(&mut self, params_json: String) -> String {
        use cypcb_autoroute::{route_board, AutorouteConfig, AutorouteParams};
        use cypcb_router::apply_routes;

        // Deserialize params
        let params: AutorouteParams = match serde_json::from_str(&params_json) {
            Ok(p) => {
                let clamped = AutorouteParams::clamped(&p);
                tracing::info!(
                    via_cost = clamped.via_cost,
                    layer_preference = clamped.layer_preference,
                    roundness = clamped.roundness,
                    density = clamped.density,
                    "auto_route_with_params: received params"
                );
                clamped
            }
            Err(e) => {
                return format!(
                    r#"{{"ok":false,"error":"Invalid params JSON: {}"}}"#,
                    e.to_string().replace('"', r#"\""#)
                );
            }
        };

        // Clear existing autorouted traces first
        self.clear_autorouted_traces();

        let preset = self.preset();
        let rules = cypcb_drc::ruleset_for_world(preset, &self.world);
        let config = AutorouteConfig {
            params,
            ..AutorouteConfig::default()
        };

        let result = route_board(&mut self.world, &self.footprint_lib, &rules, &config);

        let routed = result.route_count();

        if result.status.is_failed() {
            let reason = match &result.status {
                cypcb_router::RoutingStatus::Failed { reason } => reason.clone(),
                _ => "Unknown routing error".into(),
            };
            format!(
                r#"{{"ok":false,"error":"{}"}}"#,
                reason.replace('"', r#"\""#)
            )
        } else {
            let unrouted = match &result.status {
                cypcb_router::RoutingStatus::Partial { unrouted_count } => *unrouted_count,
                _ => 0,
            };
            apply_routes(&mut self.world, &result);
            self.rebuild_spatial_index_full();
            self.run_drc_internal();
            format!(
                r#"{{"ok":true,"routed":{},"unrouted":{}}}"#,
                routed, unrouted
            )
        }
    }

    /// Generate multiple routing variants with different strategies/configs,
    /// rank them by composite score, and auto-apply the best.
    ///
    /// Run routing with debug output — returns JSON with intermediate pipeline stages.
    pub fn auto_route_debug(&mut self, params_json: String) -> String {
        use cypcb_autoroute::debug_route::route_with_debug;
        use cypcb_autoroute::AutorouteConfig;

        let params: cypcb_autoroute::AutorouteParams =
            serde_json::from_str(&params_json).unwrap_or_default();

        let preset = self.preset();
        let rules = cypcb_drc::ruleset_for_world(preset, &self.world);
        let mut config = AutorouteConfig::default();
        config.params = params.clamped();
        config.via_cost_multiplier = config.params.via_cost;

        let debug_output = route_with_debug(&mut self.world, &self.footprint_lib, &rules, &config);

        serde_json::to_string(&debug_output)
            .unwrap_or_else(|e| format!(r#"{{"ok":false,"error":"serialize: {}"}}"#, e))
    }

    /// Returns a JSON array of variant results:
    /// `[{ "name": "...", "score": { ... }, "routes": [...], "vias": [...] }]`
    ///
    /// The best variant (lowest composite score) is auto-applied to the world.
    /// On error, returns `{"ok":false,"error":"..."}`.
    pub fn auto_route_variants(&mut self) -> String {
        use cypcb_autoroute::variant::{default_variant_configs, generate_variants};
        use cypcb_drc::DesignRules;

        // Clear existing autorouted traces first
        self.clear_autorouted_traces();

        let preset = self.preset();
        let rules = cypcb_drc::ruleset_for_world(preset, &self.world);
        // The fab this board is for, asked for rather than assumed.
        // `DesignRules::default()` is `jlcpcb_2layer`, which matched the preset
        // above only because the preset above is hard-coded to jlcpcb. Two
        // coincidences agreeing is not the same as one source.
        let design_rules = DesignRules::from_constraints(&preset.constraints());
        let configs = default_variant_configs();

        let results = generate_variants(
            &mut self.world,
            &self.footprint_lib,
            &rules,
            &design_rules,
            &configs,
        );

        if results.is_empty() {
            return r#"{"ok":false,"error":"All variants failed"}"#.to_string();
        }

        // Rebuild spatial index and run DRC after best variant is applied
        self.rebuild_spatial_index_full();
        self.run_drc_internal();

        serde_json::to_string(&results).unwrap_or_else(|e| {
            format!(
                r#"{{"ok":false,"error":"Serialization failed: {}"}}"#,
                e.to_string().replace('"', r#"\""#)
            )
        })
    }

    /// Put the routes of a Specctra session file on the board.
    ///
    /// The routes a server router sent back, or a `.ses` file the user opened,
    /// used to go into the viewer's copy of the board only: the engine never
    /// held them, so the ratsnest was worked out a second time in TypeScript
    /// and the checker did not see the copper at all. They now land in the
    /// world, as the FreeRouting runner puts them there, and the ratsnest and
    /// the violations come back from the engine like any other copper. The
    /// host writes them into the design with `export_traces_as_dsl`.
    ///
    /// Autorouted copper already on the board is cleared first. Returns an
    /// empty string on success, or what went wrong.
    pub fn load_ses(&mut self, ses: &str) -> String {
        let nets: std::collections::HashMap<String, cypcb_world::NetId> = self
            .world
            .nets()
            .map(|(id, name)| (name.to_string(), id))
            .collect();
        let result = match cypcb_router::import_ses_from_str(ses, &nets) {
            Ok(result) => result,
            Err(error) => return format!("The session file was not read: {error}"),
        };
        self.clear_autorouted_traces();
        cypcb_router::apply_routes(&mut self.world, &result);
        self.rebuild_spatial_index_full();
        self.run_drc_internal();
        String::new()
    }
}

// Internal methods (not exposed to WASM)
impl PcbEngine {
    /// The fab table this board is checked and routed against.
    ///
    /// `cypcb_drc::table_for_editor`, the choice `cypcb check` and the
    /// language server read: the board's fab, JLCPCB when it names none, each
    /// for the board's layer count. Four routing entry points and the checker
    /// used to reach for JLCPCB by name, and after that for the two-layer table
    /// of whatever the board named, so the editor graded a four-layer board
    /// against a table the command line had already stopped using.
    ///
    /// A name this tool does not have falls back rather than failing: the
    /// editor has to keep drawing a board it cannot fully understand. The
    /// fallback is not silent - `load_source` reports the unknown name as a
    /// diagnostic on the line that wrote it.
    fn preset(&self) -> cypcb_rules::presets::RulesPreset {
        cypcb_drc::table_for_editor(&self.world).0
    }

    /// Run DRC against the fab the board named.
    fn run_drc_internal(&mut self) {
        let rules = DesignRules::from_constraints(&self.preset().constraints());
        let result = run_drc(&mut self.world, &rules);
        self.violations = result.violations;
        self.accepted = result.accepted;
        self.unmatched = result.unmatched;
        self.drc_duration_ms = result.duration_ms;
    }

    /// Load routes from a .routes file content string.
    ///
    /// This parses the routes file format and adds Trace/Via entities
    /// to the world. Existing autorouted traces are cleared first.
    ///
    /// Returns an empty string on success, or error message on failure.
    #[cfg(feature = "native")]
    pub fn load_routes(&mut self, routes_content: &str) -> String {
        let mut errors: Vec<String> = Vec::new();

        // Clear existing autorouted traces and vias
        self.clear_autorouted_traces();

        // Parse routes file
        for line in routes_content.lines() {
            let line = line.trim();

            // Skip comments and empty lines
            if line.is_empty() || line.starts_with('#') {
                continue;
            }

            // Parse segment: net_id layer width_nm x1 y1 x2 y2
            if line.starts_with("segment ") {
                if let Err(e) = self.parse_route_segment(line) {
                    errors.push(format!("Invalid segment: {} - {}", line, e));
                }
            }
            // Parse via: net_id x y drill_nm start_layer end_layer
            else if line.starts_with("via ") {
                if let Err(e) = self.parse_route_via(line) {
                    errors.push(format!("Invalid via: {} - {}", line, e));
                }
            }
            // Skip other lines (version, metrics, etc.)
        }

        // Rebuild spatial index to include newly loaded traces/vias
        self.rebuild_spatial_index_full();

        if errors.is_empty() {
            String::new()
        } else {
            errors.join("\n")
        }
    }

    /// Rebuild the spatial index after an edit, with the builder the world
    /// uses when a design is loaded.
    ///
    /// The checker reads parts from the index as their courtyards, with pad
    /// copper looked up per part. A second builder here indexed pad entities
    /// that a loaded design never spawns and parts on no layer, so after the
    /// first trace was drawn two pads closer than the rule allows stopped
    /// reading as too close.
    fn rebuild_spatial_index_full(&mut self) {
        self.world
            .rebuild_spatial_index_from_library(&self.footprint_lib);
    }

    /// Clear autorouted traces and vias from the world.
    fn clear_autorouted_traces(&mut self) {
        use cypcb_world::components::trace::{RouterPlaced, Trace, TraceSource, Via};

        // Collect entities to remove
        let entities_to_remove: Vec<Entity> = {
            let ecs = self.world.ecs_mut();
            let mut trace_query = ecs.query::<(Entity, &Trace)>();
            let trace_entities: Vec<Entity> = trace_query
                .iter(ecs)
                .filter(|(_, trace)| trace.source == TraceSource::Autorouted && !trace.locked)
                .map(|(entity, _)| entity)
                .collect();
            trace_entities
        };

        // Vias this router put down, and only those, as in `apply_routes`: a
        // via the file declares is not the router's to delete.
        let via_entities_to_remove: Vec<Entity> = {
            let ecs = self.world.ecs_mut();
            let mut via_query = ecs.query::<(Entity, &Via, &RouterPlaced)>();
            let via_entities: Vec<Entity> = via_query
                .iter(ecs)
                .filter(|(_, via, _)| !via.locked)
                .map(|(entity, _, _)| entity)
                .collect();
            via_entities
        };

        // Remove entities
        let ecs = self.world.ecs_mut();
        for entity in entities_to_remove {
            ecs.despawn(entity);
        }
        for entity in via_entities_to_remove {
            ecs.despawn(entity);
        }
    }

    /// Parse a segment line from routes file.
    #[cfg(feature = "native")]
    fn parse_route_segment(&mut self, line: &str) -> Result<(), String> {
        use cypcb_world::components::trace::{Trace, TraceSegment, TraceSource};

        // segment net_id layer width_nm x1 y1 x2 y2
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() != 8 {
            return Err(format!("expected 8 parts, got {}", parts.len()));
        }

        let net_id_num: u32 = parts[1].parse().map_err(|e| format!("net_id: {}", e))?;
        let layer_str = parts[2];
        let width: i64 = parts[3].parse().map_err(|e| format!("width: {}", e))?;
        let x1: i64 = parts[4].parse().map_err(|e| format!("x1: {}", e))?;
        let y1: i64 = parts[5].parse().map_err(|e| format!("y1: {}", e))?;
        let x2: i64 = parts[6].parse().map_err(|e| format!("x2: {}", e))?;
        let y2: i64 = parts[7].parse().map_err(|e| format!("y2: {}", e))?;

        // Parse layer
        let layer = parse_layer(layer_str)?;

        // Create trace
        let trace = Trace {
            segments: vec![TraceSegment::new(
                Point::new(Nm(x1), Nm(y1)),
                Point::new(Nm(x2), Nm(y2)),
            )],
            width: Nm(width),
            layer,
            net_id: Some(NetId::new(net_id_num)),
            locked: false,
            source: TraceSource::Autorouted,
        };

        self.world.spawn_entity((trace, NetId::new(net_id_num)));
        Ok(())
    }

    /// Parse a via line from routes file.
    #[cfg(feature = "native")]
    fn parse_route_via(&mut self, line: &str) -> Result<(), String> {
        use cypcb_world::components::trace::{RouterPlaced, Via};

        // via net_id x y drill_nm start_layer end_layer
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() != 7 {
            return Err(format!("expected 7 parts, got {}", parts.len()));
        }

        let net_id_num: u32 = parts[1].parse().map_err(|e| format!("net_id: {}", e))?;
        let x: i64 = parts[2].parse().map_err(|e| format!("x: {}", e))?;
        let y: i64 = parts[3].parse().map_err(|e| format!("y: {}", e))?;
        let drill: i64 = parts[4].parse().map_err(|e| format!("drill: {}", e))?;
        let start_layer_str = parts[5];
        let end_layer_str = parts[6];

        let start_layer = parse_layer(start_layer_str)?;
        let end_layer = parse_layer(end_layer_str)?;

        let via = Via {
            position: Point::new(Nm(x), Nm(y)),
            drill: Nm(drill),
            outer_diameter: Nm(drill * 2), // Default annular ring
            start_layer,
            end_layer,
            net_id: Some(NetId::new(net_id_num)),
            locked: false,
        };

        // A routes file is router output, so the next clear may take it back.
        self.world
            .spawn_entity((via, NetId::new(net_id_num), RouterPlaced));
        Ok(())
    }

    /// Find a trace entity by its index.
    ///
    /// Searches all trace entities and returns the one whose entity index
    /// matches the given id. This is needed because `Entity::from_raw(id)`
    /// may not match the actual generation of the entity.
    fn find_trace_entity(&mut self, trace_id: u32) -> Option<Entity> {
        let ecs = self.world.ecs_mut();
        let mut query = ecs.query::<(Entity, &cypcb_world::components::trace::Trace)>();
        query
            .iter(ecs)
            .map(|(entity, _)| entity)
            .find(|&entity| entity.index() == trace_id)
    }

    /// The board a text makes, with the footprints and the imported files of the
    /// one loaded now. What is wrong with the text is said when it is loaded.
    #[cfg(any(feature = "native", feature = "wasm"))]
    fn world_of(&self, text: &str) -> BoardWorld {
        let resolved = cypcb_parser::resolve_imports_from(
            &parse_source_text(text).value,
            std::path::Path::new(DESIGN_ORIGIN),
            &cypcb_parser::FromMemory::new(self.imported.clone()),
            &mut Vec::new(),
        );
        let mut world = BoardWorld::new();
        let _ = sync_ast_to_world(
            &resolved,
            text,
            &mut world,
            &mut self.library_to_load_into(),
        );
        world
    }

    /// Keep a trace as it stands now, and say where it is kept.
    fn remember_trace(&mut self, trace_id: u32) -> Option<usize> {
        let entity = self.find_trace_entity(trace_id)?;
        let state = TraceState {
            entity,
            trace: self
                .world
                .get::<cypcb_world::components::trace::Trace>(entity)?
                .clone(),
            net: self.world.get(entity).copied(),
            neck: self.world.get(entity).copied(),
            curve: self.world.get(entity).copied(),
        };
        self.remembered.push(state);
        Some(self.remembered.len() - 1)
    }

    /// Get the number of DRC violations from the last load.
    pub fn violation_count(&self) -> usize {
        self.violations.len()
    }

    /// Get the time taken for the last DRC run in milliseconds.
    pub fn drc_duration_ms(&self) -> u64 {
        self.drc_duration_ms
    }

    /// Populate the world from a BoardSnapshot.
    #[allow(dead_code)] // Reserved for snapshot-based rendering path
    fn populate_from_snapshot(&mut self, snapshot: &BoardSnapshot) {
        self.world.clear();
        self.remembered.clear();
        self.violations.clear();
        self.accepted.clear();
        self.unmatched.clear();

        // Create board entity if present
        if let Some(board) = &snapshot.board {
            self.world.set_board(
                board.name.clone(),
                (Nm(board.width_nm), Nm(board.height_nm)),
                board.layer_count,
            );
        }

        // Zones the host parsed. Without these the engine has no idea a ground
        // plane was declared, so it computes no copper for one and the screen
        // shows a board nobody will be sent.
        for zone in &snapshot.zones {
            use cypcb_world::components::zone::{Zone, ZoneKind};
            let net = if zone.net.is_empty() {
                None
            } else {
                Some(self.world.intern_net(&zone.net))
            };
            self.world.spawn_entity(Zone {
                bounds: cypcb_core::Rect {
                    min: Point::new(Nm(zone.bounds[0]), Nm(zone.bounds[1])),
                    max: Point::new(Nm(zone.bounds[2]), Nm(zone.bounds[3])),
                },
                kind: match zone.kind.as_str() {
                    "pour" => ZoneKind::CopperPour,
                    "flex" => ZoneKind::Flex,
                    // A named area carries no meaning of its own, and the
                    // fallback below is the one that would have given it one:
                    // an unnamed kind arriving here becomes a keepout, which
                    // is copper nothing may enter.
                    "region" => ZoneKind::Region,
                    _ => ZoneKind::Keepout,
                },
                layer_mask: zone.layer_mask,
                name: if zone.name.is_empty() {
                    None
                } else {
                    Some(zone.name.clone())
                },
                net,
            });
        }

        // Build map of component.pin -> net_id from snapshot.nets
        // This is needed to populate NetConnections for each component (for DRC)
        let mut pin_to_net: std::collections::HashMap<String, NetId> =
            std::collections::HashMap::new();
        for net in &snapshot.nets {
            // Intern the net name to get a NetId
            let net_id = self.world.intern_net(&net.name);
            for conn in &net.connections {
                let key = format!("{}.{}", conn.component, conn.pin);
                pin_to_net.insert(key, net_id);
            }
        }

        // Register footprints from snapshot data (needed for DRC)
        // If snapshot has pads, use those. Otherwise use builtin library.
        // Note: JS parser doesn't populate pads, so we fall back to builtin library.
        // The library starts from nothing a previous load brought in, and the
        // world gets the same one: the checker reads the world's, the router
        // this engine's.
        let mut library = self.library_to_load_into();
        let mut registered: std::collections::HashSet<String> = std::collections::HashSet::new();
        for comp in &snapshot.components {
            if !comp.footprint.is_empty() && !registered.contains(&comp.footprint) {
                if !comp.pads.is_empty() {
                    // Use pads from snapshot (custom footprint)
                    library.register(self.footprint_from_pads(&comp.footprint, &comp.pads));
                }
                // If pads are empty, the builtin library should have it
                registered.insert(comp.footprint.clone());
            }
        }
        self.footprint_lib = library;
        self.world.set_footprints(self.footprint_lib.clone());

        // Create component entities with proper NetConnections
        for comp in &snapshot.components {
            let refdes = RefDes::new(&comp.refdes);
            let value = Value::new(&comp.value);
            let position = Position(Point::new(Nm(comp.x_nm), Nm(comp.y_nm)));
            let rotation = Rotation(comp.rotation_mdeg);
            let footprint_ref = FootprintRef::new(&comp.footprint);

            // Build NetConnections from pin_to_net map.
            // We iterate over the pin_to_net map (built from snapshot.nets)
            // and match entries belonging to this component's refdes.
            // This works regardless of whether the footprint library has pads.
            let mut nets = NetConnections::new();
            let prefix = format!("{}.", comp.refdes);
            for (key, &net_id) in &pin_to_net {
                if let Some(pin) = key.strip_prefix(&prefix) {
                    nets.add(PinConnection::new(pin, net_id));
                }
            }

            let comp_entity =
                self.world
                    .spawn_component(refdes, value, position, rotation, footprint_ref, nets);

            // Spawn individual pad entities for per-pad DRC clearance checking.
            // Each pad gets its own entity with NetId + PadInstance marker so the
            // clearance checker can do precise same-net exemption per pad, not per
            // component (which would incorrectly exempt all nets on the component).
            if let Some(fp) = self.footprint_lib.get(&comp.footprint) {
                for pad_def in &fp.pads {
                    // Look up which net this specific pad is on
                    let pad_key = format!("{}.{}", comp.refdes, pad_def.number);
                    if let Some(&net_id) = pin_to_net.get(&pad_key) {
                        // Spawn pad entity with NetId for per-pad DRC
                        let pad_marker = PadInstance::new(comp_entity);
                        let pad_pos = Position(cypcb_world::components::place_pad(
                            Point::new(Nm(comp.x_nm), Nm(comp.y_nm)),
                            pad_def.position,
                            rotation,
                        ));
                        self.world.spawn_entity((pad_marker, net_id, pad_pos));
                    }
                }
            }
        }

        // Rebuild spatial index for DRC queries (includes traces and vias)
        self.rebuild_spatial_index_full();
    }

    /// Create a Footprint from PadInfo data.
    #[allow(dead_code)] // Reserved for snapshot-based rendering path
    /// Put a host-supplied footprint into the library the parser resolves
    /// against.
    fn register_footprint_pads(&mut self, name: &str, pads: &[PadInfo], silk: &[SilkInfo]) {
        let mut footprint = self.footprint_from_pads(name, pads);
        footprint.silk = silk.iter().flat_map(SilkInfo::to_shapes).collect();
        self.fetched_footprints
            .insert(name.to_string(), footprint.clone());
        self.footprint_lib.register_beneath_design(footprint);
        self.world.set_footprints(self.footprint_lib.clone());
    }

    /// The library a load starts from: the built-ins and what the host
    /// fetched, and nothing an earlier load brought in.
    fn library_to_load_into(&self) -> FootprintLibrary {
        let mut library = FootprintLibrary::new();
        for footprint in self.fetched_footprints.values() {
            library.register(footprint.clone());
        }
        library
    }

    fn footprint_from_pads(
        &self,
        name: &str,
        pads: &[PadInfo],
    ) -> cypcb_world::footprint::Footprint {
        use cypcb_world::footprint::{Footprint, PadDef};

        let pad_defs: Vec<PadDef> = pads.iter().map(PadInfo::to_pad_def).collect();

        // Calculate bounds from pads
        let mut min_x = i64::MAX;
        let mut min_y = i64::MAX;
        let mut max_x = i64::MIN;
        let mut max_y = i64::MIN;

        for pad in &pad_defs {
            // Its sides along the footprint's axes, once its own turn is taken up.
            let (width, height) = pad.outline(Point::ORIGIN, Rotation::ZERO).size;
            let half_w = width.0 / 2;
            let half_h = height.0 / 2;
            min_x = min_x.min(pad.position.x.0 - half_w);
            min_y = min_y.min(pad.position.y.0 - half_h);
            max_x = max_x.max(pad.position.x.0 + half_w);
            max_y = max_y.max(pad.position.y.0 + half_h);
        }

        use cypcb_core::Rect;
        let bounds = if min_x <= max_x && min_y <= max_y {
            Rect::new(
                Point::new(Nm(min_x), Nm(min_y)),
                Point::new(Nm(max_x), Nm(max_y)),
            )
        } else {
            Rect::new(Point::new(Nm(0), Nm(0)), Point::new(Nm(0), Nm(0)))
        };

        // Courtyard is bounds with margin.
        //
        // Taken from `bounds`, not from the running minima: a footprint with
        // no pads - a logo, a mark, a fiducial drawn as ink - leaves them at
        // `i64::MAX` and `i64::MIN`, and a margin added to those is a
        // courtyard the width of the number line. Placing it overflowed in a
        // debug build and, in a release one, wrapped into a box that put an
        // edge-clearance violation on a part in the middle of the board. The
        // KiCad reader derives a pad-less part's courtyard the same way, from
        // the empty box about the origin.
        let margin = Nm(250_000); // 0.25mm margin
        let courtyard = Rect::new(
            Point::new(Nm(bounds.min.x.0 - margin.0), Nm(bounds.min.y.0 - margin.0)),
            Point::new(Nm(bounds.max.x.0 + margin.0), Nm(bounds.max.y.0 + margin.0)),
        );

        Footprint {
            placement_origin: None,
            name: name.to_string(),
            description: format!("Reconstructed from snapshot: {}", name),
            pads: pad_defs,
            bounds,
            courtyard,
            // A snapshot carries pads, not artwork; the host registers silk
            // separately when it has any.
            silk: Vec::new(),
        }
    }

    /// Build a BoardSnapshot from the current world state.
    pub fn build_snapshot(&mut self) -> BoardSnapshot {
        // Build board info
        let board: Option<BoardInfo> = match self.world.board_info() {
            Some((size, layers)) => {
                let name: String = self.world.board_name().unwrap_or("").to_string();
                let outline = self
                    .world
                    .board_entity()
                    .and_then(|entity| {
                        self.world
                            .ecs()
                            .get::<cypcb_world::components::BoardOutline>(entity)
                    })
                    .map(|outline| {
                        outline
                            .points
                            .iter()
                            .map(|point| [point.x.0, point.y.0])
                            .collect()
                    });
                Some(BoardInfo {
                    name,
                    width_nm: size.width.0,
                    height_nm: size.height.0,
                    layer_count: layers.count,
                    outline,
                })
            }
            None => None,
        };

        // Build component info
        let component_data: Vec<(Entity, RefDes, Position)> = self.world.components();
        let mut components: Vec<ComponentInfo> = Vec::with_capacity(component_data.len());

        for tuple in component_data {
            let entity: Entity = tuple.0;
            let refdes: RefDes = tuple.1;
            let position: Position = tuple.2;

            // Get value
            let value: String = match self.world.get::<Value>(entity) {
                Some(v) => v.as_str().to_string(),
                None => String::new(),
            };

            // Get rotation
            let rotation: i32 = match self.world.get::<Rotation>(entity) {
                Some(r) => r.0,
                None => 0,
            };

            // Get footprint name
            let footprint_name: String = match self.world.get::<FootprintRef>(entity) {
                Some(f) => f.as_str().to_string(),
                None => String::new(),
            };

            // Get pad info and body dimensions from footprint library
            let mut pads: Vec<PadInfo> = Vec::new();
            let mut body_width_nm: i64 = 0;
            let mut body_height_nm: i64 = 0;
            if let Some(fp) = self.footprint_lib.get(&footprint_name) {
                // Body dimensions from footprint bounds
                body_width_nm = fp.bounds.width().0;
                body_height_nm = fp.bounds.height().0;

                for pad in &fp.pads {
                    let layer_mask: u32 = pad.copper_mask();
                    let drill_nm: Option<i64> = pad.drill.map(|d| d.0);
                    // The viewer turns a pad with its part only, so it is
                    // handed the pad's sides - and its slot's - along the
                    // footprint's axes, its own turn already taken up.
                    let (width, height) = pad.outline(Point::ORIGIN, Rotation::ZERO).size;
                    let stood_up = width != pad.size.0 || height != pad.size.1;
                    pads.push(PadInfo {
                        number: pad.number.clone(),
                        x_nm: pad.position.x.0,
                        y_nm: pad.position.y.0,
                        width_nm: width.0,
                        height_nm: height.0,
                        shape: pad_shape_to_string(&pad.shape),
                        layer_mask,
                        drill_nm,
                        slot_nm: pad
                            .slot
                            .map(|(w, h)| if stood_up { (h.0, w.0) } else { (w.0, h.0) }),
                        // From the pad's middle to its hole, in the footprint's
                        // frame: the pad's own turn is taken up like its sides.
                        hole_offset_nm: pad.hole_offset.map(|_| {
                            let hole = pad.hole_centre();
                            (hole.x.0 - pad.position.x.0, hole.y.0 - pad.position.y.0)
                        }),
                        drawn: pad
                            .placed_drawn_parts(Point::ORIGIN, 0.0)
                            .into_iter()
                            .map(|piece| DrawnPieceInfo {
                                core: piece.core.iter().map(|at| [at.x.0, at.y.0]).collect(),
                                radius_nm: piece.radius.0,
                            })
                            .collect(),
                    });
                }
            }

            // Fallback: compute body dimensions from pad bounding box if bounds are zero
            if body_width_nm == 0 && body_height_nm == 0 && !pads.is_empty() {
                let mut min_x = i64::MAX;
                let mut min_y = i64::MAX;
                let mut max_x = i64::MIN;
                let mut max_y = i64::MIN;
                for pad in &pads {
                    let hw = pad.width_nm / 2;
                    let hh = pad.height_nm / 2;
                    min_x = min_x.min(pad.x_nm - hw);
                    min_y = min_y.min(pad.y_nm - hh);
                    max_x = max_x.max(pad.x_nm + hw);
                    max_y = max_y.max(pad.y_nm + hh);
                }
                body_width_nm = max_x - min_x;
                body_height_nm = max_y - min_y;
            }

            // The legend the engine holds, so the host does not need its own
            // copy of the footprint to draw one.
            let silk: Vec<SilkInfo> = self
                .footprint_lib
                .get(&footprint_name)
                .map(|fp| fp.silk.iter().map(SilkInfo::from_shape).collect())
                .unwrap_or_default();

            let refdes_str: String = refdes.as_str().to_string();
            let lcsc = self
                .world
                .get::<cypcb_world::components::LcscPart>(entity)
                .map(|part| part.0.clone());
            let side =
                self.world
                    .get::<cypcb_world::components::Side>(entity)
                    .map(|side| match side {
                        cypcb_world::components::Side::Bottom => "bottom".to_string(),
                        cypcb_world::components::Side::Top => "top".to_string(),
                    });
            components.push(ComponentInfo {
                refdes: refdes_str,
                lcsc,
                side,
                silk,
                value,
                x_nm: position.0.x.0,
                y_nm: position.0.y.0,
                rotation_mdeg: rotation,
                footprint: footprint_name,
                pads,
                body_width_nm,
                body_height_nm,
                model_3d: None,
            });
        }

        // Attach 3D models. Done after the loop above, whose ECS query holds a
        // borrow of the world for its whole body.
        for component in &mut components {
            component.model_3d = self.model_3d.get(&component.footprint).cloned();
        }

        // Build net info - collect nets first to avoid borrow issues
        let mut net_list: Vec<(NetId, String)> = Vec::new();
        for pair in self.world.nets() {
            let id: NetId = pair.0;
            let name: &str = pair.1;
            net_list.push((id, name.to_string()));
        }

        let mut nets: Vec<NetInfo> = Vec::with_capacity(net_list.len());

        for (net_id, net_name) in net_list {
            // Find all connections to this net
            let mut connections: Vec<PinRef> = Vec::new();

            let components_for_net: Vec<(Entity, RefDes, Position)> = self.world.components();
            for tuple in components_for_net {
                let entity: Entity = tuple.0;
                let refdes: RefDes = tuple.1;

                let net_conns_opt: Option<&NetConnections> =
                    self.world.get::<NetConnections>(entity);
                if let Some(net_conns) = net_conns_opt {
                    for conn in net_conns.iter() {
                        let conn: &PinConnection = conn;
                        if conn.net == net_id {
                            let comp_str: String = refdes.as_str().to_string();
                            connections.push(PinRef {
                                component: comp_str,
                                pin: conn.pin.clone(),
                            });
                        }
                    }
                }
            }

            // What the design says about this net, from the model rather than
            // from a cache built by walking the AST.
            //
            // Until 2026-08-08 this read a side map that `load_source` filled
            // and that only the native build looked at - the browser filled it
            // and then hardcoded `(None, None, None)`, a one-word `cfg`
            // mismatch. So the viewer never saw a net's width, clearance or
            // current, and `interaction.ts` picked a routing width from
            // `ipc2221MinWidthNm(net.current_ma)` on a field that was always
            // absent. The world is the answer: `sync_ast_to_world` stores what
            // a net declares and what its netclass fills in, which the AST walk
            // could not see.
            let constraints = self.world.net_constraints(net_id);
            let width_nm = constraints.and_then(|c| c.width).map(|w| w.0);
            let clearance_nm = constraints.and_then(|c| c.clearance).map(|c| c.0);
            let current_ma = constraints.and_then(|c| c.current_ma);

            nets.push(NetInfo {
                name: net_name,
                id: net_id.0,
                connections,
                width_nm,
                clearance_nm,
                current_ma,
            });
        }

        // The stack the design states, if it states one. Flattened here rather
        // than in the host: this is the crate that holds the model, and a
        // second flattener in TypeScript would be a second place for the
        // vocabulary to drift.
        let stackup = self.world.stackup().map(|stackup| StackupInfo {
            layers: stackup
                .layers
                .iter()
                .map(|layer| StackupLayerInfo {
                    kind: layer.kind.as_str().to_string(),
                    name: layer.name.clone().unwrap_or_default(),
                    thickness_nm: layer.thickness.map(|nm| nm.raw()),
                    sheets_nm: layer
                        .thickness
                        .into_iter()
                        .chain(layer.sheets.iter().filter_map(|sheet| sheet.thickness))
                        .map(|nm| nm.raw())
                        .collect(),
                    slot_thickness_nm: layer.slot_thickness().map(|nm| nm.raw()),
                    material: layer.material.clone().unwrap_or_default(),
                    color: layer.color.clone().unwrap_or_default(),
                    dk_x1000: layer.dk_x1000,
                    df_x1000000: layer.df_x1000000,
                    coverage_region: layer
                        .coverage
                        .as_ref()
                        .map(|coverage| coverage.region().to_string())
                        .unwrap_or_default(),
                    coverage_covers: layer
                        .coverage
                        .as_ref()
                        .is_some_and(|coverage| coverage.includes_region()),
                })
                .collect(),
            finish: stackup.finish.clone().unwrap_or_default(),
            edges_plated: stackup.edges_plated,
            castellated_pads: stackup.castellated_pads,
            edge_connector: match stackup.edge_connector {
                Some(cypcb_world::components::EdgeConnector::Plain) => "plain".to_string(),
                Some(cypcb_world::components::EdgeConnector::Bevelled) => "bevelled".to_string(),
                None => String::new(),
            },
            impedance_controlled: stackup.impedance_controlled,
            areas: stackup
                .areas()
                .into_iter()
                .map(|area| {
                    // By index rather than by value: a reader wants to know
                    // which rows of the table are in this build, and the rows
                    // are already on the way.
                    let present = stackup.layers_in_area(&area);
                    let layers = stackup
                        .layers
                        .iter()
                        .enumerate()
                        .filter(|(_, layer)| {
                            present.iter().any(|there| std::ptr::eq(*there, *layer))
                        })
                        .map(|(index, _)| index)
                        .collect();
                    crate::snapshot::StackupAreaInfo {
                        thickness_nm: stackup.thickness_in_area(&area).map(|nm| nm.raw()),
                        name: area,
                        layers,
                    }
                })
                .collect(),
            drill_pairs: stackup
                .drill_pairs
                .iter()
                .map(|pair| [pair.start.to_string(), pair.end.to_string()])
                .collect(),
            total_thickness_nm: stackup.total_thickness().map(|nm| nm.raw()),
        });

        // Build violations info
        let violations: Vec<ViolationInfo> = self
            .violations
            .iter()
            .map(|v| ViolationInfo::from_drc_located(v, &self.world, &self.source))
            .collect();

        let accepted = self
            .accepted
            .iter()
            .map(|accepted| AcceptedInfo {
                finding: ViolationInfo::from_drc_located(
                    &accepted.violation,
                    &self.world,
                    &self.source,
                ),
                reason: accepted.reason.clone(),
            })
            .collect();

        // Build trace info
        let traces = self.collect_traces();

        // Build via info
        let vias = self.collect_vias();

        // Build ratsnest info (unrouted connections)
        let ratsnest = self.collect_ratsnest();

        // Build the copper the pours actually become
        let pours = self.collect_pours();

        // And the teardrops the board holds, each as the polygon it is
        let teardrops = self.collect_teardrops();

        // And the zones as written, so a host that sent them gets them back
        // rather than losing them on the round trip.
        let zones = self.collect_zones();

        BoardSnapshot {
            board,
            components,
            nets,
            violations,
            accepted,
            traces,
            vias,
            ratsnest,
            pours,
            teardrops,
            zones,
            stackup,
        }
    }

    /// Collect the teardrops: the copper the checker measures, as polygons.
    fn collect_teardrops(&mut self) -> Vec<TeardropInfo> {
        let held = cypcb_world::teardrop::teardrop_copper(&mut self.world);
        held.into_iter()
            .map(|(_, copper, net)| TeardropInfo {
                net: self
                    .world
                    .net_name(net)
                    .map(|name| name.to_string())
                    .unwrap_or_default(),
                layer_mask: copper.layer.to_copper_mask(),
                points: copper.outline.iter().map(|p| [p.x.0, p.y.0]).collect(),
            })
            .collect()
    }

    /// Collect the zones as the design states them.
    fn collect_zones(&mut self) -> Vec<ZoneInfo> {
        use cypcb_world::components::zone::ZoneKind;

        // The zones that are rectangles first, then the ones drawn as a polygon.
        let outlined = self.world.outlined_zones();
        let rows: Vec<_> = self
            .world
            .zones()
            .into_iter()
            .map(|(_, zone)| (zone, None))
            .chain(
                outlined
                    .into_iter()
                    .map(|(_, zone, outline)| (zone, Some(outline))),
            )
            .collect();

        rows.into_iter()
            .map(|(zone, outline)| ZoneInfo {
                name: zone.name.clone().unwrap_or_default(),
                kind: match zone.kind {
                    ZoneKind::CopperPour => "pour".to_string(),
                    // A flexible region is not a keepout, and calling one that
                    // here would have turned every bend into an area nothing
                    // may enter on the way through a snapshot.
                    ZoneKind::Flex => "flex".to_string(),
                    ZoneKind::Region => "region".to_string(),
                    ZoneKind::Keepout => "keepout".to_string(),
                },
                layer_mask: zone.layer_mask,
                net: zone
                    .net
                    .and_then(|id| self.world.net_name(id).map(|n| n.to_string()))
                    .unwrap_or_default(),
                bounds: [
                    zone.bounds.min.x.0,
                    zone.bounds.min.y.0,
                    zone.bounds.max.x.0,
                    zone.bounds.max.y.0,
                ],
                outline: outline
                    .map(|outline| outline.corners().iter().map(|c| [c.x.0, c.y.0]).collect()),
            })
            .collect()
    }

    /// Collect every copper pour, as the copper it becomes.
    ///
    /// A zone as written is a rectangle; the copper made from it is that
    /// rectangle minus the clearance around everything else on the layer. The
    /// exporter has always sent the fabricator the second one, so a viewer
    /// drawing the first shows a board nobody will be sent - it hides exactly
    /// the mistakes a pour causes: a plane swallowing a pad, an island cut off
    /// from the net it is supposed to be.
    fn collect_pours(&mut self) -> Vec<PourInfo> {
        use cypcb_world::components::zone::ZoneKind;

        let zones: Vec<_> = self
            .world
            .zones()
            .into_iter()
            .filter(|(_, zone)| zone.kind == ZoneKind::CopperPour)
            .collect();

        // The fab's three numbers, not the pour's own defaults. Those defaults
        // are 0.3mm clearance with a 0.254mm relief, and until 2026-09-13 the
        // screen drew every board with them whatever house it was for - so a
        // designer on JLCPCB's advanced process saw a plane 0.1mm short of its
        // neighbours and a relief 0.054mm too wide, and nothing said so. The
        // checker and the exporter both read these from the rule set already;
        // this was the third reader and the only one a person looks at.
        let rules = DesignRules::from_constraints(&self.preset().constraints());
        let options = cypcb_core::pour::PourOptions {
            clearance: rules.min_copper_pour_clearance,
            edge_clearance: rules.min_edge_clearance,
            thermal_gap: rules.thermal_relief_gap,
            spoke_width: rules.thermal_relief_spoke_width,
        };
        let mut pours = Vec::new();
        // Every copper layer of the board: a pour on an inner layer reaches the
        // Gerber, so it reaches the screen too.
        let layers = self.world.copper_layers();

        for (entity, zone) in zones {
            let net = zone
                .net
                .and_then(|id| self.world.net_name(id).map(|name| name.to_string()))
                .unwrap_or_default();

            // A zone can span several layers, and what obstructs it differs on
            // each, so each layer is filled on its own.
            for &layer in &layers {
                if zone.layer_mask & layer.to_copper_mask() == 0 {
                    continue;
                }
                let library = self.footprint_lib.clone();
                let hatch = self
                    .world
                    .ecs()
                    .get::<cypcb_world::components::Hatch>(entity)
                    .copied();
                let filled = cypcb_world::copper::fill_pour(
                    &mut self.world,
                    &library,
                    layer,
                    entity,
                    (&zone, None, hatch),
                    &options,
                );
                let rects: Vec<[i64; 4]> = filled
                    .all()
                    .map(|r| [r.min.x.0, r.min.y.0, r.max.x.0, r.max.y.0])
                    .collect();
                // A pour a rule area cuts at a slant comes back as convex pieces.
                let polygons: Vec<Vec<[i64; 2]>> = filled
                    .all_shapes()
                    .map(|shape| shape.iter().map(|c| [c.x.0, c.y.0]).collect())
                    .collect();
                if rects.is_empty() && polygons.is_empty() {
                    continue;
                }
                pours.push(PourInfo {
                    net: net.clone(),
                    layer_mask: layer.to_copper_mask(),
                    rects,
                    polygons,
                });
            }
        }

        // The pours drawn as a polygon, as the convex pieces the filler laid down.
        for &layer in &layers {
            let library = self.footprint_lib.clone();
            for (entity, zone, outline) in
                cypcb_world::copper::outlined_pours(&mut self.world, layer)
            {
                let net = zone
                    .net
                    .and_then(|id| self.world.net_name(id).map(|name| name.to_string()))
                    .unwrap_or_default();
                let filled = cypcb_world::copper::fill_pour(
                    &mut self.world,
                    &library,
                    layer,
                    entity,
                    (&zone, Some(&outline), None),
                    &options,
                );
                let polygons: Vec<Vec<[i64; 2]>> = filled
                    .all_shapes()
                    .map(|shape| shape.iter().map(|c| [c.x.0, c.y.0]).collect())
                    .collect();
                if polygons.is_empty() {
                    continue;
                }
                pours.push(PourInfo {
                    net,
                    layer_mask: layer.to_copper_mask(),
                    rects: Vec::new(),
                    polygons,
                });
            }
        }

        pours
    }

    /// Collect all traces from the world.
    fn collect_traces(&mut self) -> Vec<TraceInfo> {
        // Collect trace data with entity IDs (cloning to avoid borrow issues)
        // The curve comes with the copper: the viewer can draw an arc in one
        // call, and a dozen chords look like a dozen chords at a high zoom.
        type RenderedTrace = (u32, Trace, Option<cypcb_world::components::trace::Curve>);
        let trace_data: Vec<RenderedTrace> = {
            let world_ref = self.world.ecs_mut();
            let mut query = world_ref.query::<(
                Entity,
                &Trace,
                Option<&cypcb_world::components::trace::Curve>,
            )>();
            query
                .iter(world_ref)
                .map(|(e, t, c)| (e.index(), t.clone(), c.copied()))
                .collect()
        };

        // Now process with net names
        let mut traces: Vec<TraceInfo> = Vec::new();
        for (entity_id, trace, curve) in trace_data {
            let layer_name = match trace.layer {
                Layer::TopCopper => "Top".to_string(),
                Layer::BottomCopper => "Bottom".to_string(),
                // The DSL calls the first inner layer `Inner1`, and this
                // said `Inner0` for the same copper - the same layer with two
                // names depending on which way it travelled.
                Layer::Inner(n) => format!("Inner{}", n + 1),
                _ => "Top".to_string(),
            };

            let net_name = trace
                .net_id
                .and_then(|net| self.world.net_name(net))
                .unwrap_or("(no net)")
                .to_string();

            let segments: Vec<TraceSegmentInfo> = trace
                .segments
                .iter()
                .map(|seg| TraceSegmentInfo {
                    start_x: seg.start.x.0 as f64,
                    start_y: seg.start.y.0 as f64,
                    end_x: seg.end.x.0 as f64,
                    end_y: seg.end.y.0 as f64,
                    width: seg.width.map(|width| width.0 as f64),
                })
                .collect();

            // Where the curve starts is read off the copper rather than
            // stored twice: the first chord begins on the arc.
            let curve = curve.and_then(|curve| {
                let first = trace.segments.first()?;
                let dx = (first.start.x.0 - curve.centre.x.0) as f64;
                let dy = (first.start.y.0 - curve.centre.y.0) as f64;
                Some(crate::snapshot::CurveInfo {
                    centre_x: curve.centre.x.0 as f64,
                    centre_y: curve.centre.y.0 as f64,
                    radius: (dx * dx + dy * dy).sqrt(),
                    start_degrees: dy.atan2(dx).to_degrees(),
                    sweep_degrees: curve.sweep_millideg as f64 / 1000.0,
                })
            });

            traces.push(TraceInfo {
                id: entity_id,
                segments,
                width: trace.width.0 as f64,
                layer: layer_name,
                net_name,
                locked: trace.locked,
                curve,
            });
        }

        traces
    }

    /// Collect all vias from the world.
    fn collect_vias(&mut self) -> Vec<ViaInfo> {
        // Collect via data with entity IDs (copying to avoid borrow issues)
        let via_data: Vec<(u32, Via)> = {
            let world_ref = self.world.ecs_mut();
            let mut query = world_ref.query::<(Entity, &Via)>();
            query
                .iter(world_ref)
                .map(|(e, v)| (e.index(), *v))
                .collect()
        };

        // Now process with net names
        let mut vias: Vec<ViaInfo> = Vec::new();
        for (entity_id, via) in via_data {
            let net_name = via
                .net_id
                .and_then(|net| self.world.net_name(net))
                .unwrap_or("(no net)")
                .to_string();

            vias.push(ViaInfo {
                id: entity_id,
                x: via.position.x.0 as f64,
                y: via.position.y.0 as f64,
                drill: via.drill.0 as f64,
                outer_diameter: via.outer_diameter.0 as f64,
                net_name,
                start_layer: layer_name(via.start_layer),
                end_layer: layer_name(via.end_layer),
            });
        }

        vias
    }

    /// The ratsnest: one line for each connection the copper still lacks.
    ///
    /// The pieces come from [`cypcb_drc::rules::copper_pieces_filled`], the
    /// function `check` reports `net-split` from, so a pad joined by a
    /// hand-drawn trace draws no line and a pad nothing reaches draws one, and
    /// so does a pad on the far side of a track that cuts its plane. This used to
    /// skip every net with a trace on it: a net wired by hand from R1 to C1
    /// showed no line to R2, which `check` still reported unrouted.
    ///
    /// The pieces of a net that hold a pad are joined by a shortest spanning
    /// tree over the nearest pads of each two pieces: one line fewer than
    /// there are pieces.
    fn collect_ratsnest(&mut self) -> Vec<RatsnestInfo> {
        let mut ratsnest: Vec<RatsnestInfo> = Vec::new();
        let rules = DesignRules::from_constraints(&self.preset().constraints());
        for net in cypcb_drc::rules::copper_pieces_filled(&mut self.world, &rules) {
            let pieces: Vec<Vec<Point>> = net
                .pieces_with_pads()
                .map(|piece| piece.pins.iter().map(|pin| pin.at).collect())
                .collect();
            for (from, to) in spanning_links(&pieces) {
                ratsnest.push(RatsnestInfo {
                    start_x: from.x.0 as f64,
                    start_y: from.y.0 as f64,
                    end_x: to.x.0 as f64,
                    end_y: to.y.0 as f64,
                    net_name: net.name.clone(),
                });
            }
        }
        ratsnest
    }
}

/// The shortest links that join every piece into one: Prim's tree over the
/// pieces, each link between the nearest two pads of the pieces it joins.
/// One fewer link than pieces.
fn spanning_links(pieces: &[Vec<Point>]) -> Vec<(Point, Point)> {
    let nearest = |a: &[Point], b: &[Point]| -> (i128, Point, Point) {
        let mut best = (i128::MAX, Point::ORIGIN, Point::ORIGIN);
        for &p in a {
            for &q in b {
                let (dx, dy) = ((p.x.0 - q.x.0) as i128, (p.y.0 - q.y.0) as i128);
                let d = dx * dx + dy * dy;
                if d < best.0 {
                    best = (d, p, q);
                }
            }
        }
        best
    };
    let mut links = Vec::new();
    if pieces.len() < 2 {
        return links;
    }
    let mut joined = vec![false; pieces.len()];
    joined[0] = true;
    for _ in 1..pieces.len() {
        let mut best: Option<(i128, Point, Point, usize)> = None;
        for (i, inside) in pieces.iter().enumerate() {
            for (j, outside) in pieces.iter().enumerate() {
                if !joined[i] || joined[j] {
                    continue;
                }
                let (d, p, q) = nearest(inside, outside);
                if best.is_none_or(|(bd, ..)| d < bd) {
                    best = Some((d, p, q, j));
                }
            }
        }
        let Some((_, p, q, j)) = best else { break };
        joined[j] = true;
        links.push((p, q));
    }
    links
}

impl Default for PcbEngine {
    fn default() -> Self {
        Self::new()
    }
}

/// Compute the shortest distance from a point to a line segment.
///
/// Returns the perpendicular distance if the projection falls on the segment,
/// otherwise the distance to the nearest endpoint.
fn point_to_segment_distance(p: Point, a: Point, b: Point) -> i64 {
    let dx = b.x.0 - a.x.0;
    let dy = b.y.0 - a.y.0;
    let len_sq = (dx as i128) * (dx as i128) + (dy as i128) * (dy as i128);

    if len_sq == 0 {
        // Degenerate segment (a == b), distance to point
        let ex = (p.x.0 - a.x.0) as i128;
        let ey = (p.y.0 - a.y.0) as i128;
        return ((ex * ex + ey * ey) as f64).sqrt() as i64;
    }

    // Project p onto line ab, compute parameter t
    let apx = (p.x.0 - a.x.0) as i128;
    let apy = (p.y.0 - a.y.0) as i128;
    let dot = apx * (dx as i128) + apy * (dy as i128);

    // Clamp t to [0, 1]
    let t = (dot as f64) / (len_sq as f64);
    let t = t.clamp(0.0, 1.0);

    // Closest point on segment
    let cx = a.x.0 as f64 + t * dx as f64;
    let cy = a.y.0 as f64 + t * dy as f64;

    let ex = p.x.0 as f64 - cx;
    let ey = p.y.0 as f64 - cy;

    (ex * ex + ey * ey).sqrt() as i64
}

/// Convert PadShape enum to string for JS serialization.
fn pad_shape_to_string(shape: &PadShape) -> String {
    match shape {
        PadShape::Circle => "circle".to_string(),
        PadShape::Rect => "rect".to_string(),
        PadShape::RoundRect { .. } => "roundrect".to_string(),
        PadShape::Oblong => "oblong".to_string(),
    }
}

/// Parse layer string from routes file format.
/// A layer as the DSL writes it, which is what the viewer reads.
fn layer_name(layer: Layer) -> String {
    match layer {
        Layer::TopCopper => "Top".to_string(),
        Layer::BottomCopper => "Bottom".to_string(),
        Layer::Inner(n) => format!("Inner{}", n + 1),
        other => format!("{:?}", other),
    }
}

fn parse_layer(layer_str: &str) -> Result<Layer, String> {
    match layer_str {
        "TopCopper" | "Top" => Ok(Layer::TopCopper),
        "BottomCopper" | "Bottom" => Ok(Layer::BottomCopper),
        _ if layer_str.starts_with("Inner(") && layer_str.ends_with(")") => {
            let inner = &layer_str[6..layer_str.len() - 1];
            let num: u8 = inner
                .parse()
                .map_err(|e| format!("Invalid inner layer: {}", e))?;
            Ok(Layer::Inner(num))
        }
        // `Inner1` is the first inner layer, as the DSL writes it, and it is
        // `Layer::Inner(0)` in the model. `Inner(0)` above is the debug form,
        // which is already zero-based - both spellings arrive here from
        // different callers.
        _ if layer_str.starts_with("Inner") => {
            let num_str = &layer_str[5..];
            let num: u8 = num_str
                .parse()
                .map_err(|e| format!("Invalid inner layer: {}", e))?;
            // `Inner0` is a name nothing writes, and saturating the subtraction
            // read it as the first inner layer instead of refusing it. The
            // KiCad reader has always refused `In0.Cu` for the same reason.
            num.checked_sub(1)
                .map(Layer::Inner)
                .ok_or_else(|| "Inner layers count from one: Inner0 is not a layer".to_string())
        }
        _ => Err(format!("Unknown layer: {}", layer_str)),
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    /// The routes file writes the layer with `{:?}`, so the debug spelling is
    /// a wire format too.
    ///
    /// `cypcb route` writes `segment {net} {layer:?} ...` and the viewer reads
    /// the file back through `load_routes`. That is a second pair on the same
    /// parser: `Inner(0)` counts from zero where `Inner1` counts from one, and
    /// the arm that reads each has to keep them apart.
    #[test]
    fn the_debug_spelling_the_routes_file_writes_reads_back_too() {
        let mut checked = 0;
        for layer in [Layer::TopCopper, Layer::BottomCopper]
            .into_iter()
            .chain((0..30u8).map(Layer::Inner))
        {
            let written = format!("{layer:?}");
            assert_eq!(
                parse_layer(&written),
                Ok(layer),
                "{written} is what the routes file holds and it did not read back"
            );
            checked += 1;
        }
        assert_eq!(
            checked, 32,
            "the round trip covered {checked} layers, not 32"
        );
    }

    /// A layer written out and read back is the layer it started on.
    ///
    /// `layer_name` writes `Layer::Inner(0)` as `Inner1` and `parse_layer`
    /// reads it back, and the two counts meet here: the enum from zero, the
    /// name from one. The KiCad reader's prose records what the other
    /// direction cost when it was wrong - every imported inner trace one layer
    /// deeper than the file said, exported under the next layer's name.
    #[test]
    fn a_layer_written_out_reads_back_as_the_layer_it_was() {
        let mut checked = 0;
        for layer in [Layer::TopCopper, Layer::BottomCopper]
            .into_iter()
            .chain((0..30u8).map(Layer::Inner))
        {
            let written = layer_name(layer);
            assert_eq!(
                parse_layer(&written),
                Ok(layer),
                "{written} did not read back as the layer that wrote it"
            );
            checked += 1;
        }
        assert_eq!(
            checked, 32,
            "the round trip covered {checked} layers, not 32"
        );

        // The debug spelling arrives from other callers and is already
        // zero-based, so it is not the same string as the name.
        assert_eq!(parse_layer("Inner(0)"), Ok(Layer::Inner(0)));

        // A name nothing writes is refused rather than rounded into the first
        // inner layer, which is what the KiCad reader does with `In0.Cu`.
        assert!(parse_layer("Inner0").is_err());
    }

    /// A board that named a fab was still checked and routed against JLCPCB,
    /// because five places in this file reached for that preset by name.
    ///
    /// Measured on `get_min_clearance_nm`, which is the number the interactive
    /// router in the browser enforces while a person drags a trace: JLCPCB
    /// images 0.127mm and OSHPark 6mil, so the two answers cannot be confused
    /// with each other. OSHPark read 0.150mm here until its table was checked
    /// against its own published page - 6mil is 0.1524mm, and the value had
    /// been disagreeing with the comment beside it.
    #[test]
    fn the_editor_uses_the_fab_the_board_named() {
        fn engine_for(fab_line: &str) -> PcbEngine {
            let source = format!(
                "version 1\n\n\
                 board b {{\n    size 30mm x 20mm\n    layers 2\n{fab_line}}}\n\n\
                 component R1 resistor \"0402\" {{\n    value \"10k\"\n    at 10mm, 10mm\n}}\n"
            );
            let mut engine = PcbEngine::new();
            let report = engine.load_source(&source);
            assert!(report.is_empty(), "the source has to parse: {report}");
            engine
        }

        assert_eq!(
            engine_for("    fab oshpark\n").get_min_clearance_nm(),
            152_400,
            "the board asked for OSHPark, which publishes 6mil"
        );
        assert_eq!(
            engine_for("").get_min_clearance_nm(),
            127_000,
            "a board naming no fab keeps the default this project has always had"
        );
    }

    /// The CLI refuses a fab it does not know. The editor cannot - it still has
    /// to draw the board - so it falls back and has to say that it did.
    #[test]
    fn a_fab_the_editor_does_not_know_is_reported_rather_than_ignored() {
        let source = "version 1\n\n\
                      board b {\n    size 30mm x 20mm\n    layers 2\n    fab jlpcb\n}\n";
        let mut engine = PcbEngine::new();
        let loaded = engine.load_source(source);
        assert!(
            loaded.is_empty(),
            "the board in this test does not load: {loaded}"
        );

        let diagnostics = engine.get_diagnostics_json();
        assert!(
            diagnostics.contains("not a preset this tool has"),
            "the fallback has to be visible: {diagnostics}"
        );
        assert!(
            diagnostics.contains("oshpark_2layer"),
            "and it has to list what this tool does have: {diagnostics}"
        );
        assert_eq!(
            engine.get_min_clearance_nm(),
            127_000,
            "an unknown name falls back to the default rather than to nothing"
        );
    }

    /// The editor routes through `PcbEngine`, and until `ruleset_for_world`
    /// was wired in here it built the fab preset and nothing else - so a design
    /// stating what a net needs was obeyed by `cypcb route` on the command line
    /// and ignored by the same router inside the viewer.
    ///
    /// This measures **clearance** and not width on purpose. A stated width
    /// reaches the emitted trace through `pathfinder_v2.rs:174`, which reads
    /// the world directly and never consults the rule set - so a width
    /// assertion here passes whether the wiring exists or not, which was
    /// checked by writing one and watching the mutation survive. Clearance has
    /// no such second path: the rule set is the only way it reaches the router.
    #[test]
    fn the_editor_routes_on_the_clearance_the_design_states() {
        /// Two resistors to connect, and a third net in the way, with whatever
        /// the caller wants said about the net being watched.
        fn board(vcc_constraint: &str) -> String {
            format!(
                "version 1\n\n\
                 board b {{\n    size 40mm x 20mm\n    layers 2\n}}\n\n\
                 component R1 resistor \"0402\" {{\n    value \"10k\"\n    at 8mm, 10mm\n}}\n\n\
                 component R2 resistor \"0402\" {{\n    value \"10k\"\n    at 32mm, 10mm\n}}\n\n\
                 component R3 resistor \"0402\" {{\n    value \"10k\"\n    at 20mm, 10mm\n}}\n\n\
                 net VCC{vcc_constraint} {{\n    R1.1\n    R2.1\n}}\n\n\
                 net SIG {{\n    R3.1\n    R3.2\n}}\n"
            )
        }

        /// How the router left the board: how many traces, and how much copper.
        fn route_and_measure(source: &str) -> (usize, i64) {
            use cypcb_world::components::trace::Trace as TraceComp;

            let mut engine = PcbEngine::new();
            assert_eq!(engine.load_source(source), "", "the source has to parse");
            let status = engine.auto_route();
            assert!(status.contains(r#""ok":true"#), "{status}");

            let ecs = engine.world.ecs_mut();
            let mut query = ecs.query::<&TraceComp>();
            let mut count = 0;
            let mut copper = 0i64;
            for trace in query.iter(ecs) {
                count += 1;
                for segment in &trace.segments {
                    let dx = segment.end.x.raw() - segment.start.x.raw();
                    let dy = segment.end.y.raw() - segment.start.y.raw();
                    copper += ((dx * dx + dy * dy) as f64).sqrt() as i64;
                }
            }
            (count, copper)
        }

        let quiet = route_and_measure(&board(""));
        let demanding = route_and_measure(&board(" [clearance 4mm]"));

        assert_ne!(
            quiet, demanding,
            "a net demanding 4mm of space routed identically to one that said \
             nothing, so the rule set the editor builds is not carrying it"
        );
    }

    #[test]
    fn test_engine_new() {
        let engine = PcbEngine::new();
        assert!(engine.source.is_empty());
    }

    #[test]
    fn a_fetched_footprint_reaches_the_parser() {
        // A package the built-in library has never heard of, with geometry that
        // only exists because the host went and got it.
        let pads = r#"[
            {"number":"1","x_nm":-500000,"y_nm":0,"width_nm":300000,
             "height_nm":400000,"shape":"rect","layer_mask":1,"drill_nm":null},
            {"number":"2","x_nm":500000,"y_nm":0,"width_nm":300000,
             "height_nm":400000,"shape":"rect","layer_mask":1,"drill_nm":null}
        ]"#;

        let source = "version 1\n\nboard b {\n    size 20mm x 20mm\n    layers 2\n}\n\n\
                      component U1 ic \"XKCD-2\" {\n    value \"part\"\n    at 10mm, 10mm\n}\n";

        let mut without = PcbEngine::new();
        assert!(
            without.load_source(source).contains("unknown footprint"),
            "the engine cannot place a package it has never been given"
        );

        let mut with = PcbEngine::new();
        assert_eq!(with.register_footprint("XKCD-2", pads, ""), "");
        assert_eq!(
            with.load_source(source),
            "",
            "the same source parses cleanly once the footprint has been handed over"
        );

        let after = with.get_snapshot();
        assert!(
            after.contains("\"number\":\"1\"") && after.contains("\"number\":\"2\""),
            "the fetched pads must reach the snapshot: {after}"
        );
    }

    #[test]
    fn a_fetched_footprint_survives_reparsing() {
        let pads = r#"[{"number":"1","x_nm":0,"y_nm":0,"width_nm":300000,
                        "height_nm":300000,"shape":"rect","layer_mask":1,"drill_nm":null}]"#;
        let source = "version 1\n\nboard b {\n    size 20mm x 20mm\n    layers 2\n}\n\n\
                      component U1 ic \"XKCD-1\" {\n    value \"part\"\n    at 10mm, 10mm\n}\n";

        let mut engine = PcbEngine::new();
        assert_eq!(engine.register_footprint("XKCD-1", pads, ""), "");

        // Every keystroke in the editor re-parses. The fetch happened once.
        for _ in 0..3 {
            assert_eq!(engine.load_source(source), "");
            assert!(
                engine.get_snapshot().contains("\"number\":\"1\""),
                "re-parsing must not drop a footprint the host registered"
            );
        }
    }

    #[test]
    fn a_current_past_the_standards_data_reaches_the_browser() {
        // The viewer applies this width to the trace a person is drawing. At
        // 40A that is 48mm of copper from a formula fitted to data up to about
        // 35A, and the engine had no way to say either thing.
        let engine = PcbEngine::new();

        let notes = engine.trace_width_notes_for_current_ma(40_000.0);
        assert!(
            notes.contains("accuracy degrades"),
            "40A is past the data IPC-2221 was fitted to: {notes}"
        );
        assert!(
            notes.contains("multiple parallel traces"),
            "and the width it produces is a bus bar: {notes}"
        );

        // The ordinary case is silence, which is what keeps the line above
        // worth reading.
        assert_eq!(engine.trace_width_notes_for_current_ma(1000.0), "");
        assert_eq!(engine.trace_width_notes_for_current_ma(0.0), "");
        assert_eq!(engine.trace_width_notes_for_current_ma(-5.0), "");
    }

    #[test]
    fn trace_width_for_current_comes_from_the_calculator() {
        let engine = PcbEngine::new();

        assert_eq!(engine.min_trace_width_for_current_ma(0.0), 0.0);
        assert_eq!(engine.min_trace_width_for_current_ma(-5.0), 0.0);

        let one_amp = engine.min_trace_width_for_current_ma(1000.0);
        assert_eq!(
            one_amp,
            cypcb_calc::TraceWidthCalculator::min_width_for_current(1.0, true).0 as f64,
            "the engine must not do its own arithmetic"
        );

        // The number the copies disagreed about: 1 oz copper as 1.378 mils
        // against the language server's 1.37.
        println!("1A external, 10C rise: {:.4}mm", one_amp / 1_000_000.0);
        let with_old_constant = one_amp * 1.378 / 1.37;
        println!(
            "same current at 1.37 mils/oz: {:.4}mm, a {:.2}% difference",
            with_old_constant / 1_000_000.0,
            (with_old_constant - one_amp) / one_amp * 100.0
        );

        // More current needs more copper, monotonically.
        assert!(engine.min_trace_width_for_current_ma(2000.0) > one_amp);
    }

    #[test]
    fn a_registered_3d_model_reaches_the_snapshot() {
        let source = "version 1\n\nboard b {\n    size 20mm x 20mm\n    layers 2\n}\n\n\
                      component U1 ic \"SOIC-8\" {\n    value \"part\"\n    at 10mm, 10mm\n}\n";

        let mut engine = PcbEngine::new();
        assert_eq!(engine.load_source(source), "");
        assert!(
            engine.get_snapshot().contains("\"model_3d\":null"),
            "nothing in the source names a 3D model"
        );

        engine.register_3d_model("SOIC-8", "abc123");
        assert_eq!(engine.load_source(source), "");
        assert!(
            engine.get_snapshot().contains("\"model_3d\":\"abc123\""),
            "the registered model must reach the component it belongs to"
        );

        // A package nobody registered stays empty rather than borrowing one.
        engine.register_3d_model("QFN-24", "def456");
        assert_eq!(engine.load_source(source), "");
        let snapshot = engine.get_snapshot();
        assert!(snapshot.contains("\"model_3d\":\"abc123\""));
        assert!(!snapshot.contains("def456"));
    }

    /// A pasted em dash used to panic inside the reader, and in the browser a
    /// panic in the engine takes the whole viewer with it. It is a diagnostic
    /// on the dash now, at the line and column the editor shows.
    #[test]
    fn a_stray_em_dash_is_a_diagnostic_not_a_dead_engine() {
        let mut engine = PcbEngine::new();
        let said = engine.load_source("board x { size 10mm x 10mm \u{2014} }\n");
        assert!(said.contains("unexpected character"), "{said}");
        let diagnostics = engine.get_diagnostics_json();
        assert!(
            diagnostics.contains("\"line\":1,\"column\":28,\"end_line\":1,\"end_column\":29"),
            "{diagnostics}"
        );
        assert!(engine.get_snapshot().starts_with('{'));
    }

    #[test]
    fn load_source_produces_a_snapshot_with_traces() {
        // The viewer keeps its own board model because the engine's snapshot
        // "would have empty traces". That is true of the load_snapshot path,
        // where JavaScript only ever hands over components and the board. It
        // is not true of load_source, and the difference is what decides
        // whether the duplicate model in the viewer can go.
        let source = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../examples/uat-routing-locked.cypcb"),
        )
        .expect("fixture");

        let mut engine = PcbEngine::new();
        assert_eq!(engine.load_source(&source), "");

        let snapshot = engine.get_snapshot();
        assert!(
            snapshot.contains("\"net_name\":\"VCC\""),
            "the trace block in the source must reach the snapshot: {snapshot}"
        );
        assert!(
            !snapshot.contains("\"traces\":[]"),
            "traces must not be empty"
        );
    }

    #[test]
    fn a_footprint_with_no_pads_has_a_small_courtyard_about_its_origin() {
        // No pads, so no extremes: the box is the empty one at the origin and
        // the courtyard is its margin, 0.25mm each way. It was a box between
        // `i64::MAX` and `i64::MIN` with the margin added.
        let engine = PcbEngine::new();
        let footprint = engine.footprint_from_pads("MARK", &[]);
        assert_eq!(footprint.bounds.min, Point::new(Nm(0), Nm(0)));
        assert_eq!(footprint.bounds.max, Point::new(Nm(0), Nm(0)));
        assert_eq!(
            footprint.courtyard.min,
            Point::new(Nm(-250_000), Nm(-250_000))
        );
        assert_eq!(
            footprint.courtyard.max,
            Point::new(Nm(250_000), Nm(250_000))
        );
    }

    #[test]
    fn control_a_footprint_with_pads_keeps_its_courtyard() {
        // Two 1mm square pads 4mm apart: the bounds hold both, and the
        // courtyard is 0.25mm outside them, as it was before.
        let pads: Vec<PadInfo> = serde_json::from_str(
            r#"[{"number":"1","x_nm":-2000000,"y_nm":0,"width_nm":1000000,
                 "height_nm":1000000,"shape":"rect","layer_mask":1,"drill_nm":null},
                {"number":"2","x_nm":2000000,"y_nm":0,"width_nm":1000000,
                 "height_nm":1000000,"shape":"rect","layer_mask":1,"drill_nm":null}]"#,
        )
        .unwrap();
        let engine = PcbEngine::new();
        let footprint = engine.footprint_from_pads("TWO", &pads);
        assert_eq!(
            footprint.bounds.min,
            Point::new(Nm(-2_500_000), Nm(-500_000))
        );
        assert_eq!(footprint.bounds.max, Point::new(Nm(2_500_000), Nm(500_000)));
        assert_eq!(
            footprint.courtyard.min,
            Point::new(Nm(-2_750_000), Nm(-750_000))
        );
        assert_eq!(
            footprint.courtyard.max,
            Point::new(Nm(2_750_000), Nm(750_000))
        );
    }

    #[test]
    fn a_fetched_footprint_can_bring_its_legend() {
        // A supplier's footprint arrives with artwork as well as copper. Until
        // the engine could take it, that artwork had nowhere to go.
        let pads = r#"[{"number":"1","x_nm":0,"y_nm":0,"width_nm":300000,
                        "height_nm":300000,"shape":"rect","layer_mask":1,"drill_nm":null}]"#;
        let silk = r#"[
            {"type":"segment","x1":-500000,"y1":0,"x2":500000,"y2":0,"width":150000},
            {"type":"circle","cx":0,"cy":600000,"radius":100000,"width":150000},
            {"type":"arc","cx":0,"cy":0,"radius":100000,"width":150000,
             "startAngle":0.0,"endAngle":0.0}
        ]"#;

        let mut engine = PcbEngine::new();
        assert_eq!(engine.register_footprint("XKCD-3", pads, silk), "");

        let stored = engine
            .footprint_lib
            .get("XKCD-3")
            .expect("registered")
            .silk
            .clone();

        // The segment and the circle survive as themselves. The arc has no
        // shape in the model, so it arrives as ink: 32 segments to the turn,
        // and this one ends where it starts, which means all the way round.
        assert_eq!(
            stored.len(),
            2 + 32,
            "the arc has to become segments rather than disappear"
        );
        assert_eq!(
            stored
                .iter()
                .filter(|shape| matches!(shape, cypcb_world::footprint::SilkShape::Circle { .. }))
                .count(),
            1,
            "the circle stays a circle - only the arc is approximated"
        );
    }

    #[test]
    fn malformed_silk_is_reported_not_swallowed() {
        let pads = r#"[{"number":"1","x_nm":0,"y_nm":0,"width_nm":300000,
                        "height_nm":300000,"shape":"rect","layer_mask":1,"drill_nm":null}]"#;
        let mut engine = PcbEngine::new();
        let error = engine.register_footprint("XKCD-4", pads, "not json");
        assert!(
            error.starts_with("Failed to deserialize silk"),
            "got {error}"
        );
    }

    #[test]
    fn malformed_pads_are_reported_not_swallowed() {
        let mut engine = PcbEngine::new();
        let error = engine.register_footprint("BROKEN", "not json", "");
        assert!(
            error.starts_with("Failed to deserialize pads"),
            "got {error}"
        );
    }

    #[test]
    fn test_load_source_success() {
        let mut engine = PcbEngine::new();
        let error = engine.load_source(
            r#"
            version 1
            board test {
                size 100mm x 80mm
                layers 2
            }
            "#,
        );
        assert!(error.is_empty(), "Unexpected error: {}", error);
    }

    #[test]
    fn test_load_source_with_component() {
        let mut engine = PcbEngine::new();
        let error = engine.load_source(
            r#"
            version 1
            board test {
                size 100mm x 80mm
                layers 2
            }
            component R1 resistor "0402" {
                value "10k"
                at 10mm, 10mm
            }
            "#,
        );
        assert!(error.is_empty(), "Unexpected error: {}", error);

        let snapshot = engine.build_snapshot();
        assert!(snapshot.board.is_some());
        assert_eq!(snapshot.components.len(), 1);
        assert_eq!(snapshot.components[0].refdes, "R1");
        assert_eq!(snapshot.components[0].value, "10k");
    }

    #[test]
    fn test_load_source_parse_error() {
        let mut engine = PcbEngine::new();
        let error = engine.load_source("invalid { syntax");
        assert!(!error.is_empty());
    }

    #[test]
    fn test_build_snapshot_empty() {
        let mut engine = PcbEngine::new();
        let snapshot = engine.build_snapshot();
        assert!(snapshot.board.is_none());
        assert!(snapshot.components.is_empty());
        assert!(snapshot.nets.is_empty());
    }

    #[test]
    fn test_snapshot_with_nets() {
        let mut engine = PcbEngine::new();
        let error = engine.load_source(
            r#"
            version 1
            board test { size 50mm x 30mm layers 2 }
            component R1 resistor "0402" { at 10mm, 10mm }
            component R2 resistor "0402" { at 20mm, 10mm }
            net VCC {
                R1.1
                R2.1
            }
            "#,
        );
        assert!(error.is_empty(), "Unexpected error: {}", error);

        let snapshot = engine.build_snapshot();
        assert_eq!(snapshot.nets.len(), 1);
        assert_eq!(snapshot.nets[0].name, "VCC");
        assert_eq!(snapshot.nets[0].connections.len(), 2);
    }

    #[test]
    fn test_drc_detects_clearance_violations() {
        // Test clearance violation detection using native source parsing
        let mut engine = PcbEngine::new();
        let error = engine.load_source(
            r#"
            version 1
            board drc_test { size 30mm x 30mm layers 2 }
            component R1 resistor "0402" {
                value "10k"
                at 10mm, 15mm
            }
            component R2 resistor "0402" {
                value "10k"
                at 10.5mm, 15mm
            }
            "#,
        );
        assert!(error.is_empty(), "Unexpected error: {}", error);

        // With components 0.5mm apart and 0402 footprints (1.5mm courtyard),
        // the courtyards overlap significantly, so clearance should be violated
        let violations = engine.violation_count();
        assert!(
            violations > 0,
            "Expected clearance violations but found {}",
            violations
        );
    }

    #[test]
    fn test_drc_from_snapshot_detects_violations() {
        // Simulate WASM mode by creating a snapshot and loading it
        use crate::snapshot::*;

        let snapshot = BoardSnapshot {
            board: Some(BoardInfo {
                name: "drc_test".to_string(),
                width_nm: 30_000_000,  // 30mm
                height_nm: 30_000_000, // 30mm
                layer_count: 2,
                outline: None,
            }),
            components: vec![
                ComponentInfo {
                    refdes: "R1".to_string(),
                    value: "10k".to_string(),
                    x_nm: 10_000_000, // 10mm
                    y_nm: 15_000_000, // 15mm
                    rotation_mdeg: 0,
                    footprint: "0402".to_string(),
                    pads: vec![], // Empty - should use builtin library
                    body_width_nm: 0,
                    body_height_nm: 0,
                    lcsc: None,
                    side: None,
                    model_3d: None,
                    silk: Vec::new(),
                },
                ComponentInfo {
                    refdes: "R2".to_string(),
                    value: "10k".to_string(),
                    x_nm: 10_500_000, // 10.5mm (0.5mm from R1)
                    y_nm: 15_000_000, // 15mm
                    rotation_mdeg: 0,
                    footprint: "0402".to_string(),
                    pads: vec![], // Empty - should use builtin library
                    body_width_nm: 0,
                    body_height_nm: 0,
                    lcsc: None,
                    side: None,
                    model_3d: None,
                    silk: Vec::new(),
                },
            ],
            nets: vec![],
            violations: vec![],
            accepted: vec![],
            traces: vec![],
            vias: vec![],
            ratsnest: vec![],
            pours: vec![],
            teardrops: vec![],
            zones: vec![],
            stackup: None,
        };

        let mut engine = PcbEngine::new();
        engine.populate_from_snapshot(&snapshot);
        engine.run_drc_internal();

        // Check spatial index was built
        let spatial_count = engine.world.spatial().len();
        assert_eq!(
            spatial_count, 2,
            "Spatial index should have 2 entries, found {}",
            spatial_count
        );

        // Check for violations
        let violations = engine.violation_count();
        assert!(
            violations > 0,
            "Expected clearance violations but found {} - spatial entries: {}",
            violations,
            spatial_count
        );
    }

    // ====================================================================
    // Trace Mutation API tests
    // ====================================================================

    #[test]
    fn test_trace_add_returns_valid_id() {
        let mut engine = PcbEngine::new();
        let loaded = engine.load_source(
            r#"
            version 1
            board test { size 50mm x 30mm layers 2 }
            "#,
        );
        assert!(
            loaded.is_empty(),
            "the board in this test does not load: {loaded}"
        );

        // Add a horizontal trace: (5mm,5mm) → (20mm,5mm)
        let segments = [5_000_000i64, 5_000_000, 20_000_000, 5_000_000];
        let id = engine.add_trace("VCC", "Top", 200_000, &segments);
        assert_ne!(id, u32::MAX, "add_trace should return a valid entity id");
        assert_eq!(engine.trace_count(), 1);
    }

    #[test]
    fn test_trace_add_multiple() {
        let mut engine = PcbEngine::new();
        let loaded = engine.load_source(
            r#"
            version 1
            board test { size 50mm x 30mm layers 2 }
            "#,
        );
        assert!(
            loaded.is_empty(),
            "the board in this test does not load: {loaded}"
        );

        let seg1 = [5_000_000i64, 5_000_000, 20_000_000, 5_000_000];
        let seg2 = [5_000_000i64, 10_000_000, 20_000_000, 10_000_000];
        let id1 = engine.add_trace("VCC", "Top", 200_000, &seg1);
        let id2 = engine.add_trace("GND", "Bottom", 250_000, &seg2);

        assert_ne!(id1, id2);
        assert_eq!(engine.trace_count(), 2);
    }

    #[test]
    fn test_trace_add_appears_in_snapshot() {
        let mut engine = PcbEngine::new();
        let loaded = engine.load_source(
            r#"
            version 1
            board test { size 50mm x 30mm layers 2 }
            "#,
        );
        assert!(
            loaded.is_empty(),
            "the board in this test does not load: {loaded}"
        );

        let segments = [5_000_000i64, 5_000_000, 20_000_000, 5_000_000];
        let id = engine.add_trace("VCC", "Top", 200_000, &segments);

        let snapshot = engine.build_snapshot();
        assert_eq!(snapshot.traces.len(), 1);
        assert_eq!(snapshot.traces[0].id, id);
        assert_eq!(snapshot.traces[0].net_name, "VCC");
        assert_eq!(snapshot.traces[0].layer, "Top");
        assert_eq!(snapshot.traces[0].width, 200_000.0);
        assert!(!snapshot.traces[0].locked);
    }

    #[test]
    fn copper_on_no_net_is_shown_on_no_net() {
        // The first net on the board is what copper on no net used to be
        // shown on.
        let mut engine = PcbEngine::new();
        let loaded = engine.load_source(
            r#"
            version 1
            board test { size 50mm x 30mm layers 2 }
            "#,
        );
        assert!(loaded.is_empty(), "{loaded}");
        engine.world.intern_net("FIRST");
        let mut trace = Trace::new(cypcb_world::NetId::new(0));
        trace.net_id = None;
        trace.add_segment(cypcb_world::components::trace::TraceSegment::new(
            Point::from_mm(5.0, 5.0),
            Point::from_mm(20.0, 5.0),
        ));
        engine.world.spawn_entity((trace,));
        let mut via = Via::new(Point::from_mm(10.0, 10.0), cypcb_world::NetId::new(0));
        via.net_id = None;
        engine.world.spawn_entity((via,));

        let snapshot = engine.build_snapshot();
        assert_eq!(snapshot.traces.len(), 1);
        assert_eq!(snapshot.traces[0].net_name, "(no net)");
        assert_eq!(snapshot.vias.len(), 1);
        assert_eq!(snapshot.vias[0].net_name, "(no net)");
    }

    #[test]
    fn test_trace_remove() {
        let mut engine = PcbEngine::new();
        let loaded = engine.load_source(
            r#"
            version 1
            board test { size 50mm x 30mm layers 2 }
            "#,
        );
        assert!(
            loaded.is_empty(),
            "the board in this test does not load: {loaded}"
        );

        let segments = [5_000_000i64, 5_000_000, 20_000_000, 5_000_000];
        let id = engine.add_trace("VCC", "Top", 200_000, &segments);
        assert_eq!(engine.trace_count(), 1);

        let removed = engine.remove_trace(id);
        assert!(
            removed,
            "remove_trace should return true for existing trace"
        );
        assert_eq!(engine.trace_count(), 0);

        // Snapshot should be empty
        let snapshot = engine.build_snapshot();
        assert!(snapshot.traces.is_empty());
    }

    #[test]
    fn test_trace_remove_nonexistent() {
        let mut engine = PcbEngine::new();
        let removed = engine.remove_trace(9999);
        assert!(
            !removed,
            "remove_trace should return false for nonexistent trace"
        );
    }

    #[test]
    fn test_trace_get_at_point_hit() {
        let mut engine = PcbEngine::new();
        let loaded = engine.load_source(
            r#"
            version 1
            board test { size 50mm x 30mm layers 2 }
            "#,
        );
        assert!(
            loaded.is_empty(),
            "the board in this test does not load: {loaded}"
        );

        // Horizontal trace from (5mm,10mm) to (25mm,10mm), 0.2mm wide
        let segments = [5_000_000i64, 10_000_000, 25_000_000, 10_000_000];
        let id = engine.add_trace("SIG", "Top", 200_000, &segments);

        // Query right on the trace centerline
        let found = engine.get_trace_at_point(15_000_000, 10_000_000, 100_000);
        assert_eq!(found, id, "Should find the trace at its centerline");
    }

    #[test]
    fn test_trace_get_at_point_near() {
        let mut engine = PcbEngine::new();
        let loaded = engine.load_source(
            r#"
            version 1
            board test { size 50mm x 30mm layers 2 }
            "#,
        );
        assert!(
            loaded.is_empty(),
            "the board in this test does not load: {loaded}"
        );

        // Horizontal trace at y=10mm, 0.2mm wide (so copper extends 0.1mm above/below)
        let segments = [5_000_000i64, 10_000_000, 25_000_000, 10_000_000];
        let id = engine.add_trace("SIG", "Top", 200_000, &segments);

        // Query 0.05mm above centerline — within copper width
        let found = engine.get_trace_at_point(15_000_000, 10_050_000, 10_000);
        assert_eq!(found, id, "Should find trace slightly off-center");
    }

    #[test]
    fn test_trace_get_at_point_miss() {
        let mut engine = PcbEngine::new();
        let loaded = engine.load_source(
            r#"
            version 1
            board test { size 50mm x 30mm layers 2 }
            "#,
        );
        assert!(
            loaded.is_empty(),
            "the board in this test does not load: {loaded}"
        );

        let segments = [5_000_000i64, 10_000_000, 25_000_000, 10_000_000];
        engine.add_trace("SIG", "Top", 200_000, &segments);

        // Query 2mm above trace — outside copper + tolerance
        let found = engine.get_trace_at_point(15_000_000, 12_000_000, 100_000);
        assert_eq!(found, u32::MAX, "Should not find trace 2mm away");
    }

    #[test]
    fn test_trace_add_remove_add_cycle() {
        let mut engine = PcbEngine::new();
        let loaded = engine.load_source(
            r#"
            version 1
            board test { size 50mm x 30mm layers 2 }
            "#,
        );
        assert!(
            loaded.is_empty(),
            "the board in this test does not load: {loaded}"
        );

        // Add → remove → add again
        let seg = [5_000_000i64, 5_000_000, 20_000_000, 5_000_000];
        let id1 = engine.add_trace("VCC", "Top", 200_000, &seg);
        assert_eq!(engine.trace_count(), 1);

        engine.remove_trace(id1);
        assert_eq!(engine.trace_count(), 0);

        let seg2 = [10_000_000i64, 10_000_000, 30_000_000, 10_000_000];
        let id2 = engine.add_trace("GND", "Bottom", 250_000, &seg2);
        assert_eq!(engine.trace_count(), 1);
        assert_ne!(id2, u32::MAX);

        // The new trace should be queryable
        let found = engine.get_trace_at_point(20_000_000, 10_000_000, 100_000);
        assert_eq!(found, id2);
    }

    #[test]
    fn test_trace_add_bad_segments() {
        let mut engine = PcbEngine::new();

        // Too few coordinates
        let id = engine.add_trace("VCC", "Top", 200_000, &[1, 2, 3]);
        assert_eq!(id, u32::MAX, "Should reject segments with < 4 coords");

        // Empty
        let id = engine.add_trace("VCC", "Top", 200_000, &[]);
        assert_eq!(id, u32::MAX, "Should reject empty segments");
    }

    #[test]
    fn test_trace_add_bad_layer() {
        let mut engine = PcbEngine::new();
        let seg = [0i64, 0, 10_000_000, 0];
        let id = engine.add_trace("VCC", "InvalidLayer", 200_000, &seg);
        assert_eq!(id, u32::MAX, "Should reject invalid layer name");
    }

    #[test]
    fn test_trace_multi_segment() {
        let mut engine = PcbEngine::new();
        let loaded = engine.load_source(
            r#"
            version 1
            board test { size 50mm x 30mm layers 2 }
            "#,
        );
        assert!(
            loaded.is_empty(),
            "the board in this test does not load: {loaded}"
        );

        // L-shaped trace: (5mm,5mm)→(15mm,5mm)→(15mm,15mm)
        let segments = [
            5_000_000i64,
            5_000_000,
            15_000_000,
            5_000_000, // horizontal
            15_000_000,
            5_000_000,
            15_000_000,
            15_000_000, // vertical
        ];
        let id = engine.add_trace("SIG", "Top", 200_000, &segments);
        assert_ne!(id, u32::MAX);

        let snapshot = engine.build_snapshot();
        assert_eq!(snapshot.traces.len(), 1);
        assert_eq!(snapshot.traces[0].segments.len(), 2);

        // Hit-test on horizontal segment
        let h = engine.get_trace_at_point(10_000_000, 5_000_000, 100_000);
        assert_eq!(h, id);

        // Hit-test on vertical segment
        let v = engine.get_trace_at_point(15_000_000, 10_000_000, 100_000);
        assert_eq!(v, id);
    }

    #[test]
    fn test_run_drc_incremental() {
        let mut engine = PcbEngine::new();
        let loaded = engine.load_source(
            r#"
            version 1
            board test { size 50mm x 30mm layers 2 }
            "#,
        );
        assert!(
            loaded.is_empty(),
            "the board in this test does not load: {loaded}"
        );

        let count = engine.run_drc_incremental();
        // Empty board should have no violations
        assert_eq!(count, 0);
    }

    #[test]
    fn test_component_body_dimensions_from_footprint() {
        let mut engine = PcbEngine::new();
        let loaded = engine.load_source(
            r#"
            version 1
            board test { size 50mm x 30mm layers 2 }
            component R1 resistor "0402" {
                value "10k"
                at 10mm, 10mm
            }
            "#,
        );
        assert!(
            loaded.is_empty(),
            "the board in this test does not load: {loaded}"
        );

        let snapshot = engine.build_snapshot();
        assert_eq!(snapshot.components.len(), 1);
        let comp = &snapshot.components[0];
        assert_eq!(comp.refdes, "R1");
        // 0402 footprint should have non-zero body dimensions from bounds
        assert!(
            comp.body_width_nm > 0,
            "body_width_nm should be > 0, got {}",
            comp.body_width_nm
        );
        assert!(
            comp.body_height_nm > 0,
            "body_height_nm should be > 0, got {}",
            comp.body_height_nm
        );
        assert!(comp.model_3d.is_none());
    }

    #[test]
    fn test_point_to_segment_distance_on_segment() {
        // Point directly on segment midpoint
        let p = Point::from_mm(5.0, 0.0);
        let a = Point::from_mm(0.0, 0.0);
        let b = Point::from_mm(10.0, 0.0);
        let dist = point_to_segment_distance(p, a, b);
        assert_eq!(dist, 0, "Point on segment should have distance 0");
    }

    #[test]
    fn test_point_to_segment_distance_perpendicular() {
        // Point 3mm above segment midpoint
        let p = Point::from_mm(5.0, 3.0);
        let a = Point::from_mm(0.0, 0.0);
        let b = Point::from_mm(10.0, 0.0);
        let dist = point_to_segment_distance(p, a, b);
        // Should be ~3mm = 3_000_000 nm
        assert!(
            (dist - 3_000_000).abs() < 100,
            "Expected ~3mm, got {} nm",
            dist
        );
    }

    #[test]
    fn test_point_to_segment_distance_endpoint() {
        // Point beyond segment end
        let p = Point::from_mm(15.0, 0.0);
        let a = Point::from_mm(0.0, 0.0);
        let b = Point::from_mm(10.0, 0.0);
        let dist = point_to_segment_distance(p, a, b);
        // Should be 5mm = 5_000_000 nm
        assert!(
            (dist - 5_000_000).abs() < 100,
            "Expected ~5mm, got {} nm",
            dist
        );
    }

    // ====================================================================
    // Trace Persistence Tests
    // ====================================================================

    #[test]
    fn test_export_traces_empty() {
        let mut engine = PcbEngine::new();
        let loaded =
            engine.load_source("version 1\nboard t {\n    size 50mm x 30mm\n    layers 2\n}");
        assert!(
            loaded.is_empty(),
            "the board in this test does not load: {loaded}"
        );
        let dsl = engine.export_traces_as_dsl();
        assert!(dsl.is_empty(), "Expected empty export, got: {}", dsl);
    }

    #[test]
    fn test_export_traces_basic() {
        let mut engine = PcbEngine::new();
        let loaded = engine.load_source(
            "version 1\nboard t {\n    size 50mm x 30mm\n    layers 2\n}\nnet VCC { }",
        );
        assert!(
            loaded.is_empty(),
            "the board in this test does not load: {loaded}"
        );

        // Add a trace manually via the API
        let segments = [
            5_000_000i64,
            10_000_000,
            15_000_000,
            10_000_000, // seg1: (5,10) -> (15,10)
            15_000_000,
            10_000_000,
            15_000_000,
            20_000_000, // seg2: (15,10) -> (15,20)
        ];
        let id = engine.add_trace("VCC", "Top", 250_000, &segments);
        assert_ne!(id, u32::MAX, "add_trace failed");

        let dsl = engine.export_traces_as_dsl();
        assert!(dsl.contains("trace VCC"), "Missing net name: {}", dsl);
        assert!(dsl.contains("layer Top"), "Missing layer: {}", dsl);
        assert!(dsl.contains("width 0.250000mm"), "Missing width: {}", dsl);
        assert!(dsl.contains("path "), "Missing path: {}", dsl);
        assert!(
            dsl.contains("5.000000mm,10.000000mm"),
            "Missing start coord: {}",
            dsl
        );
        assert!(
            dsl.contains("15.000000mm,20.000000mm"),
            "Missing end coord: {}",
            dsl
        );
    }

    #[test]
    fn test_trace_round_trip_determinism() {
        // Phase 1: create engine, add traces, export to DSL
        let mut engine1 = PcbEngine::new();
        let loaded = engine1.load_source(
            "version 1\nboard t { size 60mm x 40mm\nlayers 2 }\nnet VCC { }\nnet GND { }",
        );
        assert!(
            loaded.is_empty(),
            "the board in this test does not load: {loaded}"
        );

        // Add traces with various coordinate values (including tricky float cases)
        let segs_vcc = [
            3_731_260i64,
            19_999_960,
            4_879_340,
            19_999_960,
            4_879_340,
            19_999_960,
            10_000_001,
            15_555_555,
        ];
        let segs_gnd = [1_000_000i64, 2_000_000, 30_000_000, 2_000_000];
        engine1.add_trace("VCC", "Top", 203_200, &segs_vcc);
        engine1.add_trace("GND", "Bottom", 150_000, &segs_gnd);

        let dsl1 = engine1.export_traces_as_dsl();

        // Phase 2: load the exported DSL into a fresh engine, export again
        let source2 = format!(
            "version 1\nboard t {{ size 60mm x 40mm\nlayers 2 }}\nnet VCC {{ }}\nnet GND {{ }}\n{}",
            dsl1
        );
        let mut engine2 = PcbEngine::new();
        let err = engine2.load_source(&source2);
        assert!(err.is_empty(), "Load error on round-trip: {}", err);

        let dsl2 = engine2.export_traces_as_dsl();

        // Phase 3: the two exports must be IDENTICAL (determinism)
        assert_eq!(
            dsl1, dsl2,
            "Round-trip NOT deterministic!\n--- First export ---\n{}\n--- Second export ---\n{}",
            dsl1, dsl2
        );

        // Phase 4: verify coordinates survived exactly
        let snapshot = engine2.build_snapshot();
        let vcc_traces: Vec<_> = snapshot
            .traces
            .iter()
            .filter(|t| t.net_name == "VCC")
            .collect();
        assert_eq!(vcc_traces.len(), 1, "Expected 1 VCC trace");
        let vcc = &vcc_traces[0];
        assert_eq!(vcc.segments.len(), 2, "Expected 2 segments");

        // Check exact nm values survived
        assert_eq!(vcc.segments[0].start_x as i64, 3_731_260);
        assert_eq!(vcc.segments[0].start_y as i64, 19_999_960);
        assert_eq!(vcc.segments[1].end_x as i64, 10_000_001);
        assert_eq!(vcc.segments[1].end_y as i64, 15_555_555);
    }

    #[test]
    fn test_export_traces_locked() {
        let mut engine = PcbEngine::new();
        let loaded = engine.load_source(
            "version 1\nboard t {\n    size 50mm x 30mm\n    layers 2\n}\nnet VCC { }\ntrace VCC {\n    layer Top\n    width 0.25mm\n    path 5mm,10mm -> 15mm,10mm\n    locked\n}",
        );
        assert!(
            loaded.is_empty(),
            "the board in this test does not load: {loaded}"
        );

        let dsl = engine.export_traces_as_dsl();
        assert!(dsl.contains("locked"), "Missing locked flag: {}", dsl);
    }

    #[test]
    fn test_export_traces_multi_layer() {
        let mut engine = PcbEngine::new();
        let loaded = engine.load_source(
            "version 1\nboard t {\n    size 50mm x 30mm\n    layers 2\n}\nnet SIG { }",
        );
        assert!(
            loaded.is_empty(),
            "the board in this test does not load: {loaded}"
        );

        // Add traces on both layers
        let seg_top = [5_000_000i64, 10_000_000, 15_000_000, 10_000_000];
        let seg_bot = [15_000_000i64, 10_000_000, 25_000_000, 10_000_000];
        engine.add_trace("SIG", "Top", 200_000, &seg_top);
        engine.add_trace("SIG", "Bottom", 200_000, &seg_bot);

        let dsl = engine.export_traces_as_dsl();
        assert!(dsl.contains("layer Top"), "Missing Top layer: {}", dsl);
        assert!(
            dsl.contains("layer Bottom"),
            "Missing Bottom layer: {}",
            dsl
        );
    }
}
