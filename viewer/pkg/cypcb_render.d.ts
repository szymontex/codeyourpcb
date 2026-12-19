/* tslint:disable */
/* eslint-disable */

/**
 * PCB Engine - main interface for JavaScript.
 *
 * Maintains the board state and provides methods for loading source,
 * getting snapshots, and querying the board.
 */
export class PcbEngine {
    free(): void;
    [Symbol.dispose](): void;
    /**
     * Add a trace to the board.
     *
     * Creates a Manual Trace entity with the given parameters,
     * updates the spatial index, and returns the entity index.
     *
     * `segments_json` is a JSON array of `[x1, y1, x2, y2, ...]` coordinate
     * pairs in nanometers (flat array, 4 values per segment).
     *
     * Returns the entity index (u32) on success, or u32::MAX on error.
     */
    add_trace(net_name: string, layer_str: string, width_nm: bigint, segments_flat: BigInt64Array): number;
    /**
     * Add a trace from a JSON segments string (WASM-friendly).
     *
     * `segments_json` is a JSON array of flat coordinates:
     * `[x1, y1, x2, y2, x3, y3, x4, y4, ...]` (4 values per segment).
     *
     * Returns the entity index (u32) on success, or u32::MAX on error.
     */
    add_trace_json(net_name: string, layer_str: string, width_nm: bigint, segments_json: string): number;
    /**
     * Route the current board once, as `cypcb route --fast` does.
     *
     * Clears existing autorouted traces, routes all unrouted nets,
     * applies the results, and rebuilds the spatial index.
     *
     * Returns a JSON status string: `{"ok":true,"routed":N,"unrouted":N}` on success,
     * or `{"ok":false,"error":"..."}` on failure.
     */
    auto_route(): string;
    /**
     * Generate multiple routing variants with different strategies/configs,
     * rank them by composite score, and auto-apply the best.
     *
     * Run routing with debug output — returns JSON with intermediate pipeline stages.
     */
    auto_route_debug(params_json: string): string;
    /**
     * Returns a JSON array of variant results:
     * `[{ "name": "...", "score": { ... }, "routes": [...], "vias": [...] }]`
     *
     * The best variant (lowest composite score) is auto-applied to the world.
     * On error, returns `{"ok":false,"error":"..."}`.
     */
    auto_route_variants(): string;
    /**
     * Run the autorouter with user-specified tuning parameters.
     *
     * `params_json` is a JSON string with fields:
     * - `via_cost`: f64 (0.1–10.0, default 1.0) — higher = fewer vias
     * - `layer_preference`: f64 (-1.0–1.0, default 0.0) — layer bias
     * - `roundness`: f64 (0.0–1.0, default 0.5) — chamfer aggressiveness
     * - `density`: f64 (0.5–2.0, default 1.0) — grid density multiplier
     *
     * Missing fields use defaults. Values are clamped to valid ranges.
     *
     * Returns a JSON status string: `{"ok":true,"routed":N,"unrouted":N}` on success,
     * or `{"ok":false,"error":"..."}` on failure.
     */
    auto_route_with_params(params_json: string): string;
    /**
     * What to write so that `text` becomes the board on the screen.
     *
     * Answers `{"source": ..., "traces": ...}`: the text without the `trace`
     * blocks whose copper has been moved or deleted here, and blocks for the
     * copper the rest of it does not state. The host puts the second in its
     * own section of the first.
     *
     * [`Self::export_traces_as_dsl`] is every trace there is, and a host that
     * put those beside the text wrote each hand-written trace again on every
     * save, and found a deleted one back on the next load.
     */
    copper_to_save(text: string): string;
    /**
     * The whole board as a `.cypcb` design - the text `from-kicad` writes.
     *
     * A KiCad board is saved as a design of this language, beside the file it
     * came from and never over it: the importer does not carry everything a
     * `.kicad_pcb` holds, so writing the board back as KiCad would lose what
     * it drops, and splicing trace blocks onto the KiCad text lost the copper.
     */
    design_as_dsl(): string;
    /**
     * What [`Self::design_as_dsl`] cannot write, one line per kind, joined by
     * newlines: `2 zone(s) not written: ...`. Empty when the design is the
     * whole board.
     *
     * A person who saves a KiCad board as a design believes they have their
     * board, so what the file leaves out is shown to them, not left in it.
     */
    design_not_written(): string;
    /**
     * The table the board is checked against, named as `cypcb check` names
     * it after "against", so the status can say what the count is measured by.
     */
    drc_table(): string;
    /**
     * Give a trace other segments and leave everything else about it alone:
     * its id, net, layer, width, lock and neck.
     *
     * `segments_json` is a flat array of five numbers a segment, in
     * nanometres: `[x1,y1,x2,y2,width, ...]`, the width 0 where the segment
     * runs at the trace's own. Returns a ticket for [`Self::restore_trace`],
     * or `u32::MAX` when there is no such trace or the array does not read;
     * the trace is then as it was.
     */
    edit_trace(trace_id: number, segments_json: string): number;
    /**
     * Export all traces and vias as DSL `trace` blocks.
     *
     * Iterates all Trace and Via entities in the ECS, groups them by net,
     * and emits properly formatted DSL trace blocks with `path` coordinates.
     *
     * Coordinates use 6 decimal places in mm for deterministic round-trip:
     * nm → mm string → parse → nm gives exactly the original value.
     *
     * Returns an empty string if there are no traces.
     */
    export_traces_as_dsl(): string;
    /**
     * Get the last load's diagnostics as JSON, with the line each one is on.
     *
     * `load_source` returns the messages as one string, and the editor used to
     * recover a line from them by scanning for the word "line" followed by a
     * number. No parse or sync error writes that - the location lives in a
     * span - so every squiggle landed on line 1 whatever line the fault was
     * on. The span is carried across as a line and column here instead.
     */
    get_diagnostics_json(): string;
    /**
     * Get the minimum copper clearance in nanometers.
     *
     * Returns the clearance value from the active design rules (default preset).
     * Used by the JS routing engine to enforce clearance during interactive routing.
     */
    get_min_clearance_nm(): bigint;
    /**
     * Get a snapshot of the current board state for rendering (WASM version).
     *
     * Returns a JsValue that can be used directly in JavaScript.
     */
    get_snapshot(): any;
    /**
     * Query for a trace entity at a given point with tolerance.
     *
     * Returns the trace entity index if found, or u32::MAX if not.
     * Tolerance is in nanometers — the point is expanded into a
     * query rectangle of `2*tolerance` side length.
     */
    get_trace_at_point(x_nm: bigint, y_nm: bigint, tolerance_nm: bigint): number;
    /**
     * Get the last check's DRC violations as JSON.
     *
     * This is the rule's own report: one entry per place the clearance rule
     * put in fault - one unbroken run of a trace too close to one pad, via or
     * other net's trace - so a pair of features in fault at two separate
     * places is two entries. The reading is grouped by contact
     * where it is shown - `cypcb check`, the language server and the viewer's
     * error panel all do that - and the count here stays as the rule made it.
     *
     * One body, not two: this was written twice, once behind
     * `#[cfg(target_arch = "wasm32")]` and once behind its negation, with the
     * same code in both. The impl block is already `cfg_attr`'d onto
     * `wasm_bindgen`, so the split bought nothing.
     */
    get_violations_json(): string;
    /**
     * Load a KiCad board.
     *
     * The viewer could open the project's own `.cypcb` and nothing else,
     * while the command line learned to read, check, route and write KiCad
     * boards. A user with a `.kicad_pcb` had no way to look at it here.
     *
     * Returns an empty string on success and the reader's own message
     * otherwise. Anything the importer would not carry - a pour whose outline
     * it will not approximate - comes back as a diagnostic rather than
     * disappearing, the same way the CLI prints it.
     */
    load_kicad(source: string): string;
    /**
     * Put the routes of a Specctra session file on the board.
     *
     * The routes a server router sent back, or a `.ses` file the user opened,
     * used to go into the viewer's copy of the board only: the engine never
     * held them, so the ratsnest was worked out a second time in TypeScript
     * and the checker did not see the copper at all. They now land in the
     * world, as the FreeRouting runner puts them there, and the ratsnest and
     * the violations come back from the engine like any other copper. The
     * host writes them into the design with `export_traces_as_dsl`.
     *
     * Autorouted copper already on the board is cleared first. Returns an
     * empty string on success, or what went wrong.
     */
    load_ses(ses: string): string;
    /**
     * Load a pre-parsed board snapshot (WASM mode).
     *
     * This method receives a BoardSnapshot that was parsed in JavaScript
     * and populates the internal world state for queries.
     *
     * Returns an empty string on success, or an error message on failure.
     */
    load_snapshot(snapshot_js: any): string;
    load_source(source: string): string;
    /**
     * Parse `.cypcb` source and load it into the board model.
     *
     * Available wherever the tree-sitter parser is compiled in, which includes
     * wasm32 - the parser builds for that target and the resulting module is
     * no larger than one that leaves parsing to JavaScript.
     *
     * Returns an empty string on success, or the collected parse and semantic
     * errors joined by newlines. The board state is updated even when there are
     * errors, so partial results stay visible. DRC runs afterwards either way.
     * Load a design whose imports the host has already fetched.
     *
     * `files_json` is a JSON object mapping each path an `import` writes to
     * its text: `{"lib/blocks.cypcb": "module Divider { ... }"}`. A browser
     * tab has no filesystem, so the engine cannot open `lib/blocks.cypcb`
     * itself; before this, a design split across files loaded in the viewer
     * as `unknown module` for every block it imports, while the same file
     * checks on the command line.
     *
     * Paths are resolved the way they are on disk - relative to the importing
     * file, cycles refused, `import A, B from` taking only what it names - so
     * a library may be built from libraries as long as the host supplies each
     * of them. Anything the host did not supply comes back as the same
     * unreadable-import error, saying what it did supply.
     */
    load_source_with_imports(source: string, files_json: string): string;
    /**
     * Minimum trace width for a current, in nanometers.
     *
     * IPC-2221 for an external layer, 10C rise, 1 oz copper - the same
     * defaults the router and the language server use, because all three go
     * through `cypcb-calc`. The viewer carried three copies of this
     * arithmetic and the language server a fourth, and they had already
     * drifted apart on how thick an ounce of copper is.
     *
     * Returns 0 for a current of zero or less: no constraint to check.
     */
    min_trace_width_for_current_ma(current_ma: number): number;
    /**
     * Create a new PcbEngine instance.
     */
    constructor();
    /**
     * Read a KiCad board and say what the reader found wrong, and do nothing
     * else: the parse-only call for `.kicad_pcb`, as `load_kicad` is for
     * `load_source`. Empty when the text reads.
     */
    parse_kicad_only(source: string): string;
    /**
     * Read a `.cypcb` design and say what the reader found wrong, and do
     * nothing else.
     *
     * `load_source` is parse, imports, board model and the whole DRC in one
     * call, so a host that wants to know only whether a text reads - or how
     * long reading it takes - had no way to ask. This is the first step of
     * `load_source` on its own: no import is resolved, no board is built and
     * the engine keeps the board, the diagnostics and the violations it had.
     *
     * Returns an empty string when the text reads, and the reader's messages
     * joined by newlines otherwise, the form `load_source` answers in.
     */
    parse_only(source: string): string;
    /**
     * Query components at a specific point.
     *
     * Returns reference designator strings.
     */
    query_point(x_nm: bigint, y_nm: bigint): string[];
    /**
     * Record which 3D model a package uses.
     *
     * Takes plain strings, so the same method serves both targets. Like
     * [`register_footprint`](Self::register_footprint), this exists because
     * the fact arrives from a supplier after the source was written, and the
     * engine has to own it for the viewer to stop keeping its own copy of the
     * board model.
     */
    register_3d_model(_package: string, model: string): void;
    /**
     * Register a footprint the host fetched at runtime (WASM version).
     *
     * A `.cypcb` file names a package - "LQFP-48" - without describing its
     * pads, and for a part that is not in the built-in library the viewer
     * fetches the geometry from a supplier after the fact. Registering it here
     * puts it in the same library the parser resolves against, so the next
     * `load_source` places real copper instead of an empty outline.
     *
     * This is what lets the engine own parsing. Without it the viewer has to
     * keep its own parser purely so it can consult its own footprint registry.
     *
     * Registrations survive re-parsing: a footprint the design file defines
     * itself still wins while it exists, and this one comes back when it goes.
     *
     * Returns an empty string on success, or the deserialisation error.
     */
    register_footprint(name: string, pads_js: any, silk_js: any): string;
    /**
     * Remove a trace by entity index.
     *
     * Returns `true` if the trace was found and removed, `false` otherwise.
     */
    remove_trace(trace_id: number): boolean;
    /**
     * Put a trace back as it stood when the ticket was given.
     *
     * Returns the trace's id, or `u32::MAX` when the ticket is from a board
     * that is no longer loaded.
     */
    restore_trace(ticket: number): number;
    /**
     * Rotate a component by delta millidegrees.
     *
     * Finds the component by reference designator and applies the rotation.
     * Returns `true` on success, `false` if the component was not found.
     */
    rotate_component(refdes: string, delta_mdeg: number): boolean;
    /**
     * Run DRC and return violation count.
     *
     * This runs a full DRC check (incremental optimization deferred)
     * and updates the internal violation list.
     */
    run_drc_incremental(): number;
    /**
     * Set the board outline size in nanometers.
     *
     * Returns `true` on success, `false` if no board entity exists.
     */
    set_board_size(width_nm: bigint, height_nm: bigint): boolean;
    /**
     * Take a trace off the board so that it can be put back.
     *
     * Returns a ticket for [`Self::restore_trace`], or `u32::MAX` when there is
     * no such trace. [`Self::remove_trace`] is for copper nobody will ask for
     * again: a trace rebuilt from its net, its layer and one width comes back
     * unlocked, without its neck, its curve or the widths of its segments.
     */
    take_trace(trace_id: number): number;
    /**
     * Get the number of trace entities in the world.
     */
    trace_count(): number;
    /**
     * What IPC-2221 says about its own answer for this current.
     *
     * The width above is a number and nothing else, which is how the viewer
     * came to apply a 48mm auto-width to a 40A net without a word. The
     * calculator has always known when its answer is off the end of the data
     * it was fitted to - `cypcb-calc` reports current past 35A, a temperature
     * rise outside 10C to 100C, a width past 10mm - and every caller in this
     * workspace dropped that until the checker and the language server
     * started reading it.
     *
     * One sentence, already joined, or an empty string when there is nothing
     * to say - which is the ordinary case for an ordinary net.
     */
    trace_width_notes_for_current_ma(current_ma: number): string;
}

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly __wbg_pcbengine_free: (a: number, b: number) => void;
    readonly pcbengine_add_trace: (a: number, b: number, c: number, d: number, e: number, f: bigint, g: number, h: number) => number;
    readonly pcbengine_add_trace_json: (a: number, b: number, c: number, d: number, e: number, f: bigint, g: number, h: number) => number;
    readonly pcbengine_auto_route: (a: number, b: number) => void;
    readonly pcbengine_auto_route_debug: (a: number, b: number, c: number, d: number) => void;
    readonly pcbengine_auto_route_variants: (a: number, b: number) => void;
    readonly pcbengine_auto_route_with_params: (a: number, b: number, c: number, d: number) => void;
    readonly pcbengine_copper_to_save: (a: number, b: number, c: number, d: number) => void;
    readonly pcbengine_design_as_dsl: (a: number, b: number) => void;
    readonly pcbengine_design_not_written: (a: number, b: number) => void;
    readonly pcbengine_drc_table: (a: number, b: number) => void;
    readonly pcbengine_edit_trace: (a: number, b: number, c: number, d: number) => number;
    readonly pcbengine_export_traces_as_dsl: (a: number, b: number) => void;
    readonly pcbengine_get_diagnostics_json: (a: number, b: number) => void;
    readonly pcbengine_get_min_clearance_nm: (a: number) => bigint;
    readonly pcbengine_get_snapshot: (a: number) => number;
    readonly pcbengine_get_trace_at_point: (a: number, b: bigint, c: bigint, d: bigint) => number;
    readonly pcbengine_get_violations_json: (a: number, b: number) => void;
    readonly pcbengine_load_kicad: (a: number, b: number, c: number, d: number) => void;
    readonly pcbengine_load_ses: (a: number, b: number, c: number, d: number) => void;
    readonly pcbengine_load_snapshot: (a: number, b: number, c: number) => void;
    readonly pcbengine_load_source: (a: number, b: number, c: number, d: number) => void;
    readonly pcbengine_load_source_with_imports: (a: number, b: number, c: number, d: number, e: number, f: number) => void;
    readonly pcbengine_min_trace_width_for_current_ma: (a: number, b: number) => number;
    readonly pcbengine_new: () => number;
    readonly pcbengine_parse_kicad_only: (a: number, b: number, c: number, d: number) => void;
    readonly pcbengine_parse_only: (a: number, b: number, c: number, d: number) => void;
    readonly pcbengine_query_point: (a: number, b: number, c: bigint, d: bigint) => void;
    readonly pcbengine_register_3d_model: (a: number, b: number, c: number, d: number, e: number) => void;
    readonly pcbengine_register_footprint: (a: number, b: number, c: number, d: number, e: number, f: number) => void;
    readonly pcbengine_remove_trace: (a: number, b: number) => number;
    readonly pcbengine_restore_trace: (a: number, b: number) => number;
    readonly pcbengine_rotate_component: (a: number, b: number, c: number, d: number) => number;
    readonly pcbengine_run_drc_incremental: (a: number) => number;
    readonly pcbengine_set_board_size: (a: number, b: bigint, c: bigint) => number;
    readonly pcbengine_take_trace: (a: number, b: number) => number;
    readonly pcbengine_trace_count: (a: number) => number;
    readonly pcbengine_trace_width_notes_for_current_ma: (a: number, b: number, c: number) => void;
    readonly __wbindgen_export: (a: number, b: number) => number;
    readonly __wbindgen_export2: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_export3: (a: number) => void;
    readonly __wbindgen_export4: (a: number, b: number, c: number) => void;
    readonly __wbindgen_add_to_stack_pointer: (a: number) => number;
}

export type SyncInitInput = BufferSource | WebAssembly.Module;

/**
 * Instantiates the given `module`, which can either be bytes or
 * a precompiled `WebAssembly.Module`.
 *
 * @param {{ module: SyncInitInput }} module - Passing `SyncInitInput` directly is deprecated.
 *
 * @returns {InitOutput}
 */
export function initSync(module: { module: SyncInitInput } | SyncInitInput): InitOutput;

/**
 * If `module_or_path` is {RequestInfo} or {URL}, makes a request and
 * for everything else, calls `WebAssembly.instantiate` directly.
 *
 * @param {{ module_or_path: InitInput | Promise<InitInput> }} module_or_path - Passing `InitInput` directly is deprecated.
 *
 * @returns {Promise<InitOutput>}
 */
export default function __wbg_init (module_or_path?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>): Promise<InitOutput>;
