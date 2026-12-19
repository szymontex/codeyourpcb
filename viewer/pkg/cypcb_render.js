/* @ts-self-types="./cypcb_render.d.ts" */

/**
 * PCB Engine - main interface for JavaScript.
 *
 * Maintains the board state and provides methods for loading source,
 * getting snapshots, and querying the board.
 */
export class PcbEngine {
    __destroy_into_raw() {
        const ptr = this.__wbg_ptr;
        this.__wbg_ptr = 0;
        PcbEngineFinalization.unregister(this);
        return ptr;
    }
    free() {
        const ptr = this.__destroy_into_raw();
        wasm.__wbg_pcbengine_free(ptr, 0);
    }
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
     * @param {string} net_name
     * @param {string} layer_str
     * @param {bigint} width_nm
     * @param {BigInt64Array} segments_flat
     * @returns {number}
     */
    add_trace(net_name, layer_str, width_nm, segments_flat) {
        const ptr0 = passStringToWasm0(net_name, wasm.__wbindgen_export, wasm.__wbindgen_export2);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(layer_str, wasm.__wbindgen_export, wasm.__wbindgen_export2);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passArray64ToWasm0(segments_flat, wasm.__wbindgen_export);
        const len2 = WASM_VECTOR_LEN;
        const ret = wasm.pcbengine_add_trace(this.__wbg_ptr, ptr0, len0, ptr1, len1, width_nm, ptr2, len2);
        return ret >>> 0;
    }
    /**
     * Add a trace from a JSON segments string (WASM-friendly).
     *
     * `segments_json` is a JSON array of flat coordinates:
     * `[x1, y1, x2, y2, x3, y3, x4, y4, ...]` (4 values per segment).
     *
     * Returns the entity index (u32) on success, or u32::MAX on error.
     * @param {string} net_name
     * @param {string} layer_str
     * @param {bigint} width_nm
     * @param {string} segments_json
     * @returns {number}
     */
    add_trace_json(net_name, layer_str, width_nm, segments_json) {
        const ptr0 = passStringToWasm0(net_name, wasm.__wbindgen_export, wasm.__wbindgen_export2);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(layer_str, wasm.__wbindgen_export, wasm.__wbindgen_export2);
        const len1 = WASM_VECTOR_LEN;
        const ptr2 = passStringToWasm0(segments_json, wasm.__wbindgen_export, wasm.__wbindgen_export2);
        const len2 = WASM_VECTOR_LEN;
        const ret = wasm.pcbengine_add_trace_json(this.__wbg_ptr, ptr0, len0, ptr1, len1, width_nm, ptr2, len2);
        return ret >>> 0;
    }
    /**
     * Route the current board once, as `cypcb route --fast` does.
     *
     * Clears existing autorouted traces, routes all unrouted nets,
     * applies the results, and rebuilds the spatial index.
     *
     * Returns a JSON status string: `{"ok":true,"routed":N,"unrouted":N}` on success,
     * or `{"ok":false,"error":"..."}` on failure.
     * @returns {string}
     */
    auto_route() {
        let deferred1_0;
        let deferred1_1;
        try {
            const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
            wasm.pcbengine_auto_route(retptr, this.__wbg_ptr);
            var r0 = getDataViewMemory0().getInt32(retptr + 4 * 0, true);
            var r1 = getDataViewMemory0().getInt32(retptr + 4 * 1, true);
            deferred1_0 = r0;
            deferred1_1 = r1;
            return getStringFromWasm0(r0, r1);
        } finally {
            wasm.__wbindgen_add_to_stack_pointer(16);
            wasm.__wbindgen_export4(deferred1_0, deferred1_1, 1);
        }
    }
    /**
     * Generate multiple routing variants with different strategies/configs,
     * rank them by composite score, and auto-apply the best.
     *
     * Run routing with debug output — returns JSON with intermediate pipeline stages.
     * @param {string} params_json
     * @returns {string}
     */
    auto_route_debug(params_json) {
        let deferred2_0;
        let deferred2_1;
        try {
            const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
            const ptr0 = passStringToWasm0(params_json, wasm.__wbindgen_export, wasm.__wbindgen_export2);
            const len0 = WASM_VECTOR_LEN;
            wasm.pcbengine_auto_route_debug(retptr, this.__wbg_ptr, ptr0, len0);
            var r0 = getDataViewMemory0().getInt32(retptr + 4 * 0, true);
            var r1 = getDataViewMemory0().getInt32(retptr + 4 * 1, true);
            deferred2_0 = r0;
            deferred2_1 = r1;
            return getStringFromWasm0(r0, r1);
        } finally {
            wasm.__wbindgen_add_to_stack_pointer(16);
            wasm.__wbindgen_export4(deferred2_0, deferred2_1, 1);
        }
    }
    /**
     * Returns a JSON array of variant results:
     * `[{ "name": "...", "score": { ... }, "routes": [...], "vias": [...] }]`
     *
     * The best variant (lowest composite score) is auto-applied to the world.
     * On error, returns `{"ok":false,"error":"..."}`.
     * @returns {string}
     */
    auto_route_variants() {
        let deferred1_0;
        let deferred1_1;
        try {
            const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
            wasm.pcbengine_auto_route_variants(retptr, this.__wbg_ptr);
            var r0 = getDataViewMemory0().getInt32(retptr + 4 * 0, true);
            var r1 = getDataViewMemory0().getInt32(retptr + 4 * 1, true);
            deferred1_0 = r0;
            deferred1_1 = r1;
            return getStringFromWasm0(r0, r1);
        } finally {
            wasm.__wbindgen_add_to_stack_pointer(16);
            wasm.__wbindgen_export4(deferred1_0, deferred1_1, 1);
        }
    }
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
     * @param {string} params_json
     * @returns {string}
     */
    auto_route_with_params(params_json) {
        let deferred2_0;
        let deferred2_1;
        try {
            const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
            const ptr0 = passStringToWasm0(params_json, wasm.__wbindgen_export, wasm.__wbindgen_export2);
            const len0 = WASM_VECTOR_LEN;
            wasm.pcbengine_auto_route_with_params(retptr, this.__wbg_ptr, ptr0, len0);
            var r0 = getDataViewMemory0().getInt32(retptr + 4 * 0, true);
            var r1 = getDataViewMemory0().getInt32(retptr + 4 * 1, true);
            deferred2_0 = r0;
            deferred2_1 = r1;
            return getStringFromWasm0(r0, r1);
        } finally {
            wasm.__wbindgen_add_to_stack_pointer(16);
            wasm.__wbindgen_export4(deferred2_0, deferred2_1, 1);
        }
    }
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
     * @param {string} text
     * @returns {string}
     */
    copper_to_save(text) {
        let deferred2_0;
        let deferred2_1;
        try {
            const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
            const ptr0 = passStringToWasm0(text, wasm.__wbindgen_export, wasm.__wbindgen_export2);
            const len0 = WASM_VECTOR_LEN;
            wasm.pcbengine_copper_to_save(retptr, this.__wbg_ptr, ptr0, len0);
            var r0 = getDataViewMemory0().getInt32(retptr + 4 * 0, true);
            var r1 = getDataViewMemory0().getInt32(retptr + 4 * 1, true);
            deferred2_0 = r0;
            deferred2_1 = r1;
            return getStringFromWasm0(r0, r1);
        } finally {
            wasm.__wbindgen_add_to_stack_pointer(16);
            wasm.__wbindgen_export4(deferred2_0, deferred2_1, 1);
        }
    }
    /**
     * The whole board as a `.cypcb` design - the text `from-kicad` writes.
     *
     * A KiCad board is saved as a design of this language, beside the file it
     * came from and never over it: the importer does not carry everything a
     * `.kicad_pcb` holds, so writing the board back as KiCad would lose what
     * it drops, and splicing trace blocks onto the KiCad text lost the copper.
     * @returns {string}
     */
    design_as_dsl() {
        let deferred1_0;
        let deferred1_1;
        try {
            const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
            wasm.pcbengine_design_as_dsl(retptr, this.__wbg_ptr);
            var r0 = getDataViewMemory0().getInt32(retptr + 4 * 0, true);
            var r1 = getDataViewMemory0().getInt32(retptr + 4 * 1, true);
            deferred1_0 = r0;
            deferred1_1 = r1;
            return getStringFromWasm0(r0, r1);
        } finally {
            wasm.__wbindgen_add_to_stack_pointer(16);
            wasm.__wbindgen_export4(deferred1_0, deferred1_1, 1);
        }
    }
    /**
     * What [`Self::design_as_dsl`] cannot write, one line per kind, joined by
     * newlines: `2 zone(s) not written: ...`. Empty when the design is the
     * whole board.
     *
     * A person who saves a KiCad board as a design believes they have their
     * board, so what the file leaves out is shown to them, not left in it.
     * @returns {string}
     */
    design_not_written() {
        let deferred1_0;
        let deferred1_1;
        try {
            const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
            wasm.pcbengine_design_not_written(retptr, this.__wbg_ptr);
            var r0 = getDataViewMemory0().getInt32(retptr + 4 * 0, true);
            var r1 = getDataViewMemory0().getInt32(retptr + 4 * 1, true);
            deferred1_0 = r0;
            deferred1_1 = r1;
            return getStringFromWasm0(r0, r1);
        } finally {
            wasm.__wbindgen_add_to_stack_pointer(16);
            wasm.__wbindgen_export4(deferred1_0, deferred1_1, 1);
        }
    }
    /**
     * The table the board is checked against, named as `cypcb check` names
     * it after "against", so the status can say what the count is measured by.
     * @returns {string}
     */
    drc_table() {
        let deferred1_0;
        let deferred1_1;
        try {
            const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
            wasm.pcbengine_drc_table(retptr, this.__wbg_ptr);
            var r0 = getDataViewMemory0().getInt32(retptr + 4 * 0, true);
            var r1 = getDataViewMemory0().getInt32(retptr + 4 * 1, true);
            deferred1_0 = r0;
            deferred1_1 = r1;
            return getStringFromWasm0(r0, r1);
        } finally {
            wasm.__wbindgen_add_to_stack_pointer(16);
            wasm.__wbindgen_export4(deferred1_0, deferred1_1, 1);
        }
    }
    /**
     * Give a trace other segments and leave everything else about it alone:
     * its id, net, layer, width, lock and neck.
     *
     * `segments_json` is a flat array of five numbers a segment, in
     * nanometres: `[x1,y1,x2,y2,width, ...]`, the width 0 where the segment
     * runs at the trace's own. Returns a ticket for [`Self::restore_trace`],
     * or `u32::MAX` when there is no such trace or the array does not read;
     * the trace is then as it was.
     * @param {number} trace_id
     * @param {string} segments_json
     * @returns {number}
     */
    edit_trace(trace_id, segments_json) {
        const ptr0 = passStringToWasm0(segments_json, wasm.__wbindgen_export, wasm.__wbindgen_export2);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.pcbengine_edit_trace(this.__wbg_ptr, trace_id, ptr0, len0);
        return ret >>> 0;
    }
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
     * @returns {string}
     */
    export_traces_as_dsl() {
        let deferred1_0;
        let deferred1_1;
        try {
            const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
            wasm.pcbengine_export_traces_as_dsl(retptr, this.__wbg_ptr);
            var r0 = getDataViewMemory0().getInt32(retptr + 4 * 0, true);
            var r1 = getDataViewMemory0().getInt32(retptr + 4 * 1, true);
            deferred1_0 = r0;
            deferred1_1 = r1;
            return getStringFromWasm0(r0, r1);
        } finally {
            wasm.__wbindgen_add_to_stack_pointer(16);
            wasm.__wbindgen_export4(deferred1_0, deferred1_1, 1);
        }
    }
    /**
     * Get the last load's diagnostics as JSON, with the line each one is on.
     *
     * `load_source` returns the messages as one string, and the editor used to
     * recover a line from them by scanning for the word "line" followed by a
     * number. No parse or sync error writes that - the location lives in a
     * span - so every squiggle landed on line 1 whatever line the fault was
     * on. The span is carried across as a line and column here instead.
     * @returns {string}
     */
    get_diagnostics_json() {
        let deferred1_0;
        let deferred1_1;
        try {
            const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
            wasm.pcbengine_get_diagnostics_json(retptr, this.__wbg_ptr);
            var r0 = getDataViewMemory0().getInt32(retptr + 4 * 0, true);
            var r1 = getDataViewMemory0().getInt32(retptr + 4 * 1, true);
            deferred1_0 = r0;
            deferred1_1 = r1;
            return getStringFromWasm0(r0, r1);
        } finally {
            wasm.__wbindgen_add_to_stack_pointer(16);
            wasm.__wbindgen_export4(deferred1_0, deferred1_1, 1);
        }
    }
    /**
     * Get the minimum copper clearance in nanometers.
     *
     * Returns the clearance value from the active design rules (default preset).
     * Used by the JS routing engine to enforce clearance during interactive routing.
     * @returns {bigint}
     */
    get_min_clearance_nm() {
        const ret = wasm.pcbengine_get_min_clearance_nm(this.__wbg_ptr);
        return ret;
    }
    /**
     * Get a snapshot of the current board state for rendering (WASM version).
     *
     * Returns a JsValue that can be used directly in JavaScript.
     * @returns {any}
     */
    get_snapshot() {
        const ret = wasm.pcbengine_get_snapshot(this.__wbg_ptr);
        return takeObject(ret);
    }
    /**
     * Query for a trace entity at a given point with tolerance.
     *
     * Returns the trace entity index if found, or u32::MAX if not.
     * Tolerance is in nanometers — the point is expanded into a
     * query rectangle of `2*tolerance` side length.
     * @param {bigint} x_nm
     * @param {bigint} y_nm
     * @param {bigint} tolerance_nm
     * @returns {number}
     */
    get_trace_at_point(x_nm, y_nm, tolerance_nm) {
        const ret = wasm.pcbengine_get_trace_at_point(this.__wbg_ptr, x_nm, y_nm, tolerance_nm);
        return ret >>> 0;
    }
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
     * @returns {string}
     */
    get_violations_json() {
        let deferred1_0;
        let deferred1_1;
        try {
            const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
            wasm.pcbengine_get_violations_json(retptr, this.__wbg_ptr);
            var r0 = getDataViewMemory0().getInt32(retptr + 4 * 0, true);
            var r1 = getDataViewMemory0().getInt32(retptr + 4 * 1, true);
            deferred1_0 = r0;
            deferred1_1 = r1;
            return getStringFromWasm0(r0, r1);
        } finally {
            wasm.__wbindgen_add_to_stack_pointer(16);
            wasm.__wbindgen_export4(deferred1_0, deferred1_1, 1);
        }
    }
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
     * @param {string} source
     * @returns {string}
     */
    load_kicad(source) {
        let deferred2_0;
        let deferred2_1;
        try {
            const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
            const ptr0 = passStringToWasm0(source, wasm.__wbindgen_export, wasm.__wbindgen_export2);
            const len0 = WASM_VECTOR_LEN;
            wasm.pcbengine_load_kicad(retptr, this.__wbg_ptr, ptr0, len0);
            var r0 = getDataViewMemory0().getInt32(retptr + 4 * 0, true);
            var r1 = getDataViewMemory0().getInt32(retptr + 4 * 1, true);
            deferred2_0 = r0;
            deferred2_1 = r1;
            return getStringFromWasm0(r0, r1);
        } finally {
            wasm.__wbindgen_add_to_stack_pointer(16);
            wasm.__wbindgen_export4(deferred2_0, deferred2_1, 1);
        }
    }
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
     * @param {string} ses
     * @returns {string}
     */
    load_ses(ses) {
        let deferred2_0;
        let deferred2_1;
        try {
            const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
            const ptr0 = passStringToWasm0(ses, wasm.__wbindgen_export, wasm.__wbindgen_export2);
            const len0 = WASM_VECTOR_LEN;
            wasm.pcbengine_load_ses(retptr, this.__wbg_ptr, ptr0, len0);
            var r0 = getDataViewMemory0().getInt32(retptr + 4 * 0, true);
            var r1 = getDataViewMemory0().getInt32(retptr + 4 * 1, true);
            deferred2_0 = r0;
            deferred2_1 = r1;
            return getStringFromWasm0(r0, r1);
        } finally {
            wasm.__wbindgen_add_to_stack_pointer(16);
            wasm.__wbindgen_export4(deferred2_0, deferred2_1, 1);
        }
    }
    /**
     * Load a pre-parsed board snapshot (WASM mode).
     *
     * This method receives a BoardSnapshot that was parsed in JavaScript
     * and populates the internal world state for queries.
     *
     * Returns an empty string on success, or an error message on failure.
     * @param {any} snapshot_js
     * @returns {string}
     */
    load_snapshot(snapshot_js) {
        let deferred1_0;
        let deferred1_1;
        try {
            const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
            wasm.pcbengine_load_snapshot(retptr, this.__wbg_ptr, addHeapObject(snapshot_js));
            var r0 = getDataViewMemory0().getInt32(retptr + 4 * 0, true);
            var r1 = getDataViewMemory0().getInt32(retptr + 4 * 1, true);
            deferred1_0 = r0;
            deferred1_1 = r1;
            return getStringFromWasm0(r0, r1);
        } finally {
            wasm.__wbindgen_add_to_stack_pointer(16);
            wasm.__wbindgen_export4(deferred1_0, deferred1_1, 1);
        }
    }
    /**
     * @param {string} source
     * @returns {string}
     */
    load_source(source) {
        let deferred2_0;
        let deferred2_1;
        try {
            const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
            const ptr0 = passStringToWasm0(source, wasm.__wbindgen_export, wasm.__wbindgen_export2);
            const len0 = WASM_VECTOR_LEN;
            wasm.pcbengine_load_source(retptr, this.__wbg_ptr, ptr0, len0);
            var r0 = getDataViewMemory0().getInt32(retptr + 4 * 0, true);
            var r1 = getDataViewMemory0().getInt32(retptr + 4 * 1, true);
            deferred2_0 = r0;
            deferred2_1 = r1;
            return getStringFromWasm0(r0, r1);
        } finally {
            wasm.__wbindgen_add_to_stack_pointer(16);
            wasm.__wbindgen_export4(deferred2_0, deferred2_1, 1);
        }
    }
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
     * @param {string} source
     * @param {string} files_json
     * @returns {string}
     */
    load_source_with_imports(source, files_json) {
        let deferred3_0;
        let deferred3_1;
        try {
            const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
            const ptr0 = passStringToWasm0(source, wasm.__wbindgen_export, wasm.__wbindgen_export2);
            const len0 = WASM_VECTOR_LEN;
            const ptr1 = passStringToWasm0(files_json, wasm.__wbindgen_export, wasm.__wbindgen_export2);
            const len1 = WASM_VECTOR_LEN;
            wasm.pcbengine_load_source_with_imports(retptr, this.__wbg_ptr, ptr0, len0, ptr1, len1);
            var r0 = getDataViewMemory0().getInt32(retptr + 4 * 0, true);
            var r1 = getDataViewMemory0().getInt32(retptr + 4 * 1, true);
            deferred3_0 = r0;
            deferred3_1 = r1;
            return getStringFromWasm0(r0, r1);
        } finally {
            wasm.__wbindgen_add_to_stack_pointer(16);
            wasm.__wbindgen_export4(deferred3_0, deferred3_1, 1);
        }
    }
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
     * @param {number} current_ma
     * @returns {number}
     */
    min_trace_width_for_current_ma(current_ma) {
        const ret = wasm.pcbengine_min_trace_width_for_current_ma(this.__wbg_ptr, current_ma);
        return ret;
    }
    /**
     * Create a new PcbEngine instance.
     */
    constructor() {
        const ret = wasm.pcbengine_new();
        this.__wbg_ptr = ret >>> 0;
        PcbEngineFinalization.register(this, this.__wbg_ptr, this);
        return this;
    }
    /**
     * Read a KiCad board and say what the reader found wrong, and do nothing
     * else: the parse-only call for `.kicad_pcb`, as `load_kicad` is for
     * `load_source`. Empty when the text reads.
     * @param {string} source
     * @returns {string}
     */
    parse_kicad_only(source) {
        let deferred2_0;
        let deferred2_1;
        try {
            const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
            const ptr0 = passStringToWasm0(source, wasm.__wbindgen_export, wasm.__wbindgen_export2);
            const len0 = WASM_VECTOR_LEN;
            wasm.pcbengine_parse_kicad_only(retptr, this.__wbg_ptr, ptr0, len0);
            var r0 = getDataViewMemory0().getInt32(retptr + 4 * 0, true);
            var r1 = getDataViewMemory0().getInt32(retptr + 4 * 1, true);
            deferred2_0 = r0;
            deferred2_1 = r1;
            return getStringFromWasm0(r0, r1);
        } finally {
            wasm.__wbindgen_add_to_stack_pointer(16);
            wasm.__wbindgen_export4(deferred2_0, deferred2_1, 1);
        }
    }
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
     * @param {string} source
     * @returns {string}
     */
    parse_only(source) {
        let deferred2_0;
        let deferred2_1;
        try {
            const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
            const ptr0 = passStringToWasm0(source, wasm.__wbindgen_export, wasm.__wbindgen_export2);
            const len0 = WASM_VECTOR_LEN;
            wasm.pcbengine_parse_only(retptr, this.__wbg_ptr, ptr0, len0);
            var r0 = getDataViewMemory0().getInt32(retptr + 4 * 0, true);
            var r1 = getDataViewMemory0().getInt32(retptr + 4 * 1, true);
            deferred2_0 = r0;
            deferred2_1 = r1;
            return getStringFromWasm0(r0, r1);
        } finally {
            wasm.__wbindgen_add_to_stack_pointer(16);
            wasm.__wbindgen_export4(deferred2_0, deferred2_1, 1);
        }
    }
    /**
     * Query components at a specific point.
     *
     * Returns reference designator strings.
     * @param {bigint} x_nm
     * @param {bigint} y_nm
     * @returns {string[]}
     */
    query_point(x_nm, y_nm) {
        try {
            const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
            wasm.pcbengine_query_point(retptr, this.__wbg_ptr, x_nm, y_nm);
            var r0 = getDataViewMemory0().getInt32(retptr + 4 * 0, true);
            var r1 = getDataViewMemory0().getInt32(retptr + 4 * 1, true);
            var v1 = getArrayJsValueFromWasm0(r0, r1).slice();
            wasm.__wbindgen_export4(r0, r1 * 4, 4);
            return v1;
        } finally {
            wasm.__wbindgen_add_to_stack_pointer(16);
        }
    }
    /**
     * Record which 3D model a package uses.
     *
     * Takes plain strings, so the same method serves both targets. Like
     * [`register_footprint`](Self::register_footprint), this exists because
     * the fact arrives from a supplier after the source was written, and the
     * engine has to own it for the viewer to stop keeping its own copy of the
     * board model.
     * @param {string} _package
     * @param {string} model
     */
    register_3d_model(_package, model) {
        const ptr0 = passStringToWasm0(_package, wasm.__wbindgen_export, wasm.__wbindgen_export2);
        const len0 = WASM_VECTOR_LEN;
        const ptr1 = passStringToWasm0(model, wasm.__wbindgen_export, wasm.__wbindgen_export2);
        const len1 = WASM_VECTOR_LEN;
        wasm.pcbengine_register_3d_model(this.__wbg_ptr, ptr0, len0, ptr1, len1);
    }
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
     * @param {string} name
     * @param {any} pads_js
     * @param {any} silk_js
     * @returns {string}
     */
    register_footprint(name, pads_js, silk_js) {
        let deferred2_0;
        let deferred2_1;
        try {
            const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
            const ptr0 = passStringToWasm0(name, wasm.__wbindgen_export, wasm.__wbindgen_export2);
            const len0 = WASM_VECTOR_LEN;
            wasm.pcbengine_register_footprint(retptr, this.__wbg_ptr, ptr0, len0, addHeapObject(pads_js), addHeapObject(silk_js));
            var r0 = getDataViewMemory0().getInt32(retptr + 4 * 0, true);
            var r1 = getDataViewMemory0().getInt32(retptr + 4 * 1, true);
            deferred2_0 = r0;
            deferred2_1 = r1;
            return getStringFromWasm0(r0, r1);
        } finally {
            wasm.__wbindgen_add_to_stack_pointer(16);
            wasm.__wbindgen_export4(deferred2_0, deferred2_1, 1);
        }
    }
    /**
     * Remove a trace by entity index.
     *
     * Returns `true` if the trace was found and removed, `false` otherwise.
     * @param {number} trace_id
     * @returns {boolean}
     */
    remove_trace(trace_id) {
        const ret = wasm.pcbengine_remove_trace(this.__wbg_ptr, trace_id);
        return ret !== 0;
    }
    /**
     * Put a trace back as it stood when the ticket was given.
     *
     * Returns the trace's id, or `u32::MAX` when the ticket is from a board
     * that is no longer loaded.
     * @param {number} ticket
     * @returns {number}
     */
    restore_trace(ticket) {
        const ret = wasm.pcbengine_restore_trace(this.__wbg_ptr, ticket);
        return ret >>> 0;
    }
    /**
     * Rotate a component by delta millidegrees.
     *
     * Finds the component by reference designator and applies the rotation.
     * Returns `true` on success, `false` if the component was not found.
     * @param {string} refdes
     * @param {number} delta_mdeg
     * @returns {boolean}
     */
    rotate_component(refdes, delta_mdeg) {
        const ptr0 = passStringToWasm0(refdes, wasm.__wbindgen_export, wasm.__wbindgen_export2);
        const len0 = WASM_VECTOR_LEN;
        const ret = wasm.pcbengine_rotate_component(this.__wbg_ptr, ptr0, len0, delta_mdeg);
        return ret !== 0;
    }
    /**
     * Run DRC and return violation count.
     *
     * This runs a full DRC check (incremental optimization deferred)
     * and updates the internal violation list.
     * @returns {number}
     */
    run_drc_incremental() {
        const ret = wasm.pcbengine_run_drc_incremental(this.__wbg_ptr);
        return ret >>> 0;
    }
    /**
     * Set the board outline size in nanometers.
     *
     * Returns `true` on success, `false` if no board entity exists.
     * @param {bigint} width_nm
     * @param {bigint} height_nm
     * @returns {boolean}
     */
    set_board_size(width_nm, height_nm) {
        const ret = wasm.pcbengine_set_board_size(this.__wbg_ptr, width_nm, height_nm);
        return ret !== 0;
    }
    /**
     * Take a trace off the board so that it can be put back.
     *
     * Returns a ticket for [`Self::restore_trace`], or `u32::MAX` when there is
     * no such trace. [`Self::remove_trace`] is for copper nobody will ask for
     * again: a trace rebuilt from its net, its layer and one width comes back
     * unlocked, without its neck, its curve or the widths of its segments.
     * @param {number} trace_id
     * @returns {number}
     */
    take_trace(trace_id) {
        const ret = wasm.pcbengine_take_trace(this.__wbg_ptr, trace_id);
        return ret >>> 0;
    }
    /**
     * Get the number of trace entities in the world.
     * @returns {number}
     */
    trace_count() {
        const ret = wasm.pcbengine_trace_count(this.__wbg_ptr);
        return ret >>> 0;
    }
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
     * @param {number} current_ma
     * @returns {string}
     */
    trace_width_notes_for_current_ma(current_ma) {
        let deferred1_0;
        let deferred1_1;
        try {
            const retptr = wasm.__wbindgen_add_to_stack_pointer(-16);
            wasm.pcbengine_trace_width_notes_for_current_ma(retptr, this.__wbg_ptr, current_ma);
            var r0 = getDataViewMemory0().getInt32(retptr + 4 * 0, true);
            var r1 = getDataViewMemory0().getInt32(retptr + 4 * 1, true);
            deferred1_0 = r0;
            deferred1_1 = r1;
            return getStringFromWasm0(r0, r1);
        } finally {
            wasm.__wbindgen_add_to_stack_pointer(16);
            wasm.__wbindgen_export4(deferred1_0, deferred1_1, 1);
        }
    }
}
if (Symbol.dispose) PcbEngine.prototype[Symbol.dispose] = PcbEngine.prototype.free;

function __wbg_get_imports() {
    const import0 = {
        __proto__: null,
        __wbg_Error_8c4e43fe74559d73: function(arg0, arg1) {
            const ret = Error(getStringFromWasm0(arg0, arg1));
            return addHeapObject(ret);
        },
        __wbg_Number_04624de7d0e8332d: function(arg0) {
            const ret = Number(getObject(arg0));
            return ret;
        },
        __wbg_String_8f0eb39a4a4c2f66: function(arg0, arg1) {
            const ret = String(getObject(arg1));
            const ptr1 = passStringToWasm0(ret, wasm.__wbindgen_export, wasm.__wbindgen_export2);
            const len1 = WASM_VECTOR_LEN;
            getDataViewMemory0().setInt32(arg0 + 4 * 1, len1, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, ptr1, true);
        },
        __wbg___wbindgen_bigint_get_as_i64_8fcf4ce7f1ca72a2: function(arg0, arg1) {
            const v = getObject(arg1);
            const ret = typeof(v) === 'bigint' ? v : undefined;
            getDataViewMemory0().setBigInt64(arg0 + 8 * 1, isLikeNone(ret) ? BigInt(0) : ret, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, !isLikeNone(ret), true);
        },
        __wbg___wbindgen_boolean_get_bbbb1c18aa2f5e25: function(arg0) {
            const v = getObject(arg0);
            const ret = typeof(v) === 'boolean' ? v : undefined;
            return isLikeNone(ret) ? 0xFFFFFF : ret ? 1 : 0;
        },
        __wbg___wbindgen_debug_string_0bc8482c6e3508ae: function(arg0, arg1) {
            const ret = debugString(getObject(arg1));
            const ptr1 = passStringToWasm0(ret, wasm.__wbindgen_export, wasm.__wbindgen_export2);
            const len1 = WASM_VECTOR_LEN;
            getDataViewMemory0().setInt32(arg0 + 4 * 1, len1, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, ptr1, true);
        },
        __wbg___wbindgen_in_47fa6863be6f2f25: function(arg0, arg1) {
            const ret = getObject(arg0) in getObject(arg1);
            return ret;
        },
        __wbg___wbindgen_is_bigint_31b12575b56f32fc: function(arg0) {
            const ret = typeof(getObject(arg0)) === 'bigint';
            return ret;
        },
        __wbg___wbindgen_is_function_0095a73b8b156f76: function(arg0) {
            const ret = typeof(getObject(arg0)) === 'function';
            return ret;
        },
        __wbg___wbindgen_is_null_ac34f5003991759a: function(arg0) {
            const ret = getObject(arg0) === null;
            return ret;
        },
        __wbg___wbindgen_is_object_5ae8e5880f2c1fbd: function(arg0) {
            const val = getObject(arg0);
            const ret = typeof(val) === 'object' && val !== null;
            return ret;
        },
        __wbg___wbindgen_is_undefined_9e4d92534c42d778: function(arg0) {
            const ret = getObject(arg0) === undefined;
            return ret;
        },
        __wbg___wbindgen_jsval_eq_11888390b0186270: function(arg0, arg1) {
            const ret = getObject(arg0) === getObject(arg1);
            return ret;
        },
        __wbg___wbindgen_jsval_loose_eq_9dd77d8cd6671811: function(arg0, arg1) {
            const ret = getObject(arg0) == getObject(arg1);
            return ret;
        },
        __wbg___wbindgen_number_get_8ff4255516ccad3e: function(arg0, arg1) {
            const obj = getObject(arg1);
            const ret = typeof(obj) === 'number' ? obj : undefined;
            getDataViewMemory0().setFloat64(arg0 + 8 * 1, isLikeNone(ret) ? 0 : ret, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, !isLikeNone(ret), true);
        },
        __wbg___wbindgen_string_get_72fb696202c56729: function(arg0, arg1) {
            const obj = getObject(arg1);
            const ret = typeof(obj) === 'string' ? obj : undefined;
            var ptr1 = isLikeNone(ret) ? 0 : passStringToWasm0(ret, wasm.__wbindgen_export, wasm.__wbindgen_export2);
            var len1 = WASM_VECTOR_LEN;
            getDataViewMemory0().setInt32(arg0 + 4 * 1, len1, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, ptr1, true);
        },
        __wbg___wbindgen_throw_be289d5034ed271b: function(arg0, arg1) {
            throw new Error(getStringFromWasm0(arg0, arg1));
        },
        __wbg_call_389efe28435a9388: function() { return handleError(function (arg0, arg1) {
            const ret = getObject(arg0).call(getObject(arg1));
            return addHeapObject(ret);
        }, arguments); },
        __wbg_done_57b39ecd9addfe81: function(arg0) {
            const ret = getObject(arg0).done;
            return ret;
        },
        __wbg_entries_58c7934c745daac7: function(arg0) {
            const ret = Object.entries(getObject(arg0));
            return addHeapObject(ret);
        },
        __wbg_error_7534b8e9a36f1ab4: function(arg0, arg1) {
            let deferred0_0;
            let deferred0_1;
            try {
                deferred0_0 = arg0;
                deferred0_1 = arg1;
                console.error(getStringFromWasm0(arg0, arg1));
            } finally {
                wasm.__wbindgen_export4(deferred0_0, deferred0_1, 1);
            }
        },
        __wbg_getRandomValues_1c61fac11405ffdc: function() { return handleError(function (arg0, arg1) {
            globalThis.crypto.getRandomValues(getArrayU8FromWasm0(arg0, arg1));
        }, arguments); },
        __wbg_get_9b94d73e6221f75c: function(arg0, arg1) {
            const ret = getObject(arg0)[arg1 >>> 0];
            return addHeapObject(ret);
        },
        __wbg_get_b3ed3ad4be2bc8ac: function() { return handleError(function (arg0, arg1) {
            const ret = Reflect.get(getObject(arg0), getObject(arg1));
            return addHeapObject(ret);
        }, arguments); },
        __wbg_get_with_ref_key_1dc361bd10053bfe: function(arg0, arg1) {
            const ret = getObject(arg0)[getObject(arg1)];
            return addHeapObject(ret);
        },
        __wbg_instanceof_ArrayBuffer_c367199e2fa2aa04: function(arg0) {
            let result;
            try {
                result = getObject(arg0) instanceof ArrayBuffer;
            } catch (_) {
                result = false;
            }
            const ret = result;
            return ret;
        },
        __wbg_instanceof_Map_53af74335dec57f4: function(arg0) {
            let result;
            try {
                result = getObject(arg0) instanceof Map;
            } catch (_) {
                result = false;
            }
            const ret = result;
            return ret;
        },
        __wbg_instanceof_Uint8Array_9b9075935c74707c: function(arg0) {
            let result;
            try {
                result = getObject(arg0) instanceof Uint8Array;
            } catch (_) {
                result = false;
            }
            const ret = result;
            return ret;
        },
        __wbg_isArray_d314bb98fcf08331: function(arg0) {
            const ret = Array.isArray(getObject(arg0));
            return ret;
        },
        __wbg_isSafeInteger_bfbc7332a9768d2a: function(arg0) {
            const ret = Number.isSafeInteger(getObject(arg0));
            return ret;
        },
        __wbg_iterator_6ff6560ca1568e55: function() {
            const ret = Symbol.iterator;
            return addHeapObject(ret);
        },
        __wbg_length_32ed9a279acd054c: function(arg0) {
            const ret = getObject(arg0).length;
            return ret;
        },
        __wbg_length_35a7bace40f36eac: function(arg0) {
            const ret = getObject(arg0).length;
            return ret;
        },
        __wbg_new_361308b2356cecd0: function() {
            const ret = new Object();
            return addHeapObject(ret);
        },
        __wbg_new_3eb36ae241fe6f44: function() {
            const ret = new Array();
            return addHeapObject(ret);
        },
        __wbg_new_8a6f238a6ece86ea: function() {
            const ret = new Error();
            return addHeapObject(ret);
        },
        __wbg_new_dd2b680c8bf6ae29: function(arg0) {
            const ret = new Uint8Array(getObject(arg0));
            return addHeapObject(ret);
        },
        __wbg_next_3482f54c49e8af19: function() { return handleError(function (arg0) {
            const ret = getObject(arg0).next();
            return addHeapObject(ret);
        }, arguments); },
        __wbg_next_418f80d8f5303233: function(arg0) {
            const ret = getObject(arg0).next;
            return addHeapObject(ret);
        },
        __wbg_prototypesetcall_bdcdcc5842e4d77d: function(arg0, arg1, arg2) {
            Uint8Array.prototype.set.call(getArrayU8FromWasm0(arg0, arg1), getObject(arg2));
        },
        __wbg_set_3f1d0b984ed272ed: function(arg0, arg1, arg2) {
            getObject(arg0)[takeObject(arg1)] = takeObject(arg2);
        },
        __wbg_set_f43e577aea94465b: function(arg0, arg1, arg2) {
            getObject(arg0)[arg1 >>> 0] = takeObject(arg2);
        },
        __wbg_stack_0ed75d68575b0f3c: function(arg0, arg1) {
            const ret = getObject(arg1).stack;
            const ptr1 = passStringToWasm0(ret, wasm.__wbindgen_export, wasm.__wbindgen_export2);
            const len1 = WASM_VECTOR_LEN;
            getDataViewMemory0().setInt32(arg0 + 4 * 1, len1, true);
            getDataViewMemory0().setInt32(arg0 + 4 * 0, ptr1, true);
        },
        __wbg_value_0546255b415e96c1: function(arg0) {
            const ret = getObject(arg0).value;
            return addHeapObject(ret);
        },
        __wbindgen_cast_0000000000000001: function(arg0) {
            // Cast intrinsic for `F64 -> Externref`.
            const ret = arg0;
            return addHeapObject(ret);
        },
        __wbindgen_cast_0000000000000002: function(arg0) {
            // Cast intrinsic for `I64 -> Externref`.
            const ret = arg0;
            return addHeapObject(ret);
        },
        __wbindgen_cast_0000000000000003: function(arg0, arg1) {
            // Cast intrinsic for `Ref(String) -> Externref`.
            const ret = getStringFromWasm0(arg0, arg1);
            return addHeapObject(ret);
        },
        __wbindgen_cast_0000000000000004: function(arg0) {
            // Cast intrinsic for `U64 -> Externref`.
            const ret = BigInt.asUintN(64, arg0);
            return addHeapObject(ret);
        },
        __wbindgen_object_clone_ref: function(arg0) {
            const ret = getObject(arg0);
            return addHeapObject(ret);
        },
        __wbindgen_object_drop_ref: function(arg0) {
            takeObject(arg0);
        },
    };
    return {
        __proto__: null,
        "./cypcb_render_bg.js": import0,
    };
}

const PcbEngineFinalization = (typeof FinalizationRegistry === 'undefined')
    ? { register: () => {}, unregister: () => {} }
    : new FinalizationRegistry(ptr => wasm.__wbg_pcbengine_free(ptr >>> 0, 1));

function addHeapObject(obj) {
    if (heap_next === heap.length) heap.push(heap.length + 1);
    const idx = heap_next;
    heap_next = heap[idx];

    heap[idx] = obj;
    return idx;
}

function debugString(val) {
    // primitive types
    const type = typeof val;
    if (type == 'number' || type == 'boolean' || val == null) {
        return  `${val}`;
    }
    if (type == 'string') {
        return `"${val}"`;
    }
    if (type == 'symbol') {
        const description = val.description;
        if (description == null) {
            return 'Symbol';
        } else {
            return `Symbol(${description})`;
        }
    }
    if (type == 'function') {
        const name = val.name;
        if (typeof name == 'string' && name.length > 0) {
            return `Function(${name})`;
        } else {
            return 'Function';
        }
    }
    // objects
    if (Array.isArray(val)) {
        const length = val.length;
        let debug = '[';
        if (length > 0) {
            debug += debugString(val[0]);
        }
        for(let i = 1; i < length; i++) {
            debug += ', ' + debugString(val[i]);
        }
        debug += ']';
        return debug;
    }
    // Test for built-in
    const builtInMatches = /\[object ([^\]]+)\]/.exec(toString.call(val));
    let className;
    if (builtInMatches && builtInMatches.length > 1) {
        className = builtInMatches[1];
    } else {
        // Failed to match the standard '[object ClassName]'
        return toString.call(val);
    }
    if (className == 'Object') {
        // we're a user defined class or Object
        // JSON.stringify avoids problems with cycles, and is generally much
        // easier than looping through ownProperties of `val`.
        try {
            return 'Object(' + JSON.stringify(val) + ')';
        } catch (_) {
            return 'Object';
        }
    }
    // errors
    if (val instanceof Error) {
        return `${val.name}: ${val.message}\n${val.stack}`;
    }
    // TODO we could test for more things here, like `Set`s and `Map`s.
    return className;
}

function dropObject(idx) {
    if (idx < 132) return;
    heap[idx] = heap_next;
    heap_next = idx;
}

function getArrayJsValueFromWasm0(ptr, len) {
    ptr = ptr >>> 0;
    const mem = getDataViewMemory0();
    const result = [];
    for (let i = ptr; i < ptr + 4 * len; i += 4) {
        result.push(takeObject(mem.getUint32(i, true)));
    }
    return result;
}

function getArrayU8FromWasm0(ptr, len) {
    ptr = ptr >>> 0;
    return getUint8ArrayMemory0().subarray(ptr / 1, ptr / 1 + len);
}

let cachedBigUint64ArrayMemory0 = null;
function getBigUint64ArrayMemory0() {
    if (cachedBigUint64ArrayMemory0 === null || cachedBigUint64ArrayMemory0.byteLength === 0) {
        cachedBigUint64ArrayMemory0 = new BigUint64Array(wasm.memory.buffer);
    }
    return cachedBigUint64ArrayMemory0;
}

let cachedDataViewMemory0 = null;
function getDataViewMemory0() {
    if (cachedDataViewMemory0 === null || cachedDataViewMemory0.buffer.detached === true || (cachedDataViewMemory0.buffer.detached === undefined && cachedDataViewMemory0.buffer !== wasm.memory.buffer)) {
        cachedDataViewMemory0 = new DataView(wasm.memory.buffer);
    }
    return cachedDataViewMemory0;
}

function getStringFromWasm0(ptr, len) {
    ptr = ptr >>> 0;
    return decodeText(ptr, len);
}

let cachedUint8ArrayMemory0 = null;
function getUint8ArrayMemory0() {
    if (cachedUint8ArrayMemory0 === null || cachedUint8ArrayMemory0.byteLength === 0) {
        cachedUint8ArrayMemory0 = new Uint8Array(wasm.memory.buffer);
    }
    return cachedUint8ArrayMemory0;
}

function getObject(idx) { return heap[idx]; }

function handleError(f, args) {
    try {
        return f.apply(this, args);
    } catch (e) {
        wasm.__wbindgen_export3(addHeapObject(e));
    }
}

let heap = new Array(128).fill(undefined);
heap.push(undefined, null, true, false);

let heap_next = heap.length;

function isLikeNone(x) {
    return x === undefined || x === null;
}

function passArray64ToWasm0(arg, malloc) {
    const ptr = malloc(arg.length * 8, 8) >>> 0;
    getBigUint64ArrayMemory0().set(arg, ptr / 8);
    WASM_VECTOR_LEN = arg.length;
    return ptr;
}

function passStringToWasm0(arg, malloc, realloc) {
    if (realloc === undefined) {
        const buf = cachedTextEncoder.encode(arg);
        const ptr = malloc(buf.length, 1) >>> 0;
        getUint8ArrayMemory0().subarray(ptr, ptr + buf.length).set(buf);
        WASM_VECTOR_LEN = buf.length;
        return ptr;
    }

    let len = arg.length;
    let ptr = malloc(len, 1) >>> 0;

    const mem = getUint8ArrayMemory0();

    let offset = 0;

    for (; offset < len; offset++) {
        const code = arg.charCodeAt(offset);
        if (code > 0x7F) break;
        mem[ptr + offset] = code;
    }
    if (offset !== len) {
        if (offset !== 0) {
            arg = arg.slice(offset);
        }
        ptr = realloc(ptr, len, len = offset + arg.length * 3, 1) >>> 0;
        const view = getUint8ArrayMemory0().subarray(ptr + offset, ptr + len);
        const ret = cachedTextEncoder.encodeInto(arg, view);

        offset += ret.written;
        ptr = realloc(ptr, len, offset, 1) >>> 0;
    }

    WASM_VECTOR_LEN = offset;
    return ptr;
}

function takeObject(idx) {
    const ret = getObject(idx);
    dropObject(idx);
    return ret;
}

let cachedTextDecoder = new TextDecoder('utf-8', { ignoreBOM: true, fatal: true });
cachedTextDecoder.decode();
const MAX_SAFARI_DECODE_BYTES = 2146435072;
let numBytesDecoded = 0;
function decodeText(ptr, len) {
    numBytesDecoded += len;
    if (numBytesDecoded >= MAX_SAFARI_DECODE_BYTES) {
        cachedTextDecoder = new TextDecoder('utf-8', { ignoreBOM: true, fatal: true });
        cachedTextDecoder.decode();
        numBytesDecoded = len;
    }
    return cachedTextDecoder.decode(getUint8ArrayMemory0().subarray(ptr, ptr + len));
}

const cachedTextEncoder = new TextEncoder();

if (!('encodeInto' in cachedTextEncoder)) {
    cachedTextEncoder.encodeInto = function (arg, view) {
        const buf = cachedTextEncoder.encode(arg);
        view.set(buf);
        return {
            read: arg.length,
            written: buf.length
        };
    };
}

let WASM_VECTOR_LEN = 0;

let wasmModule, wasm;
function __wbg_finalize_init(instance, module) {
    wasm = instance.exports;
    wasmModule = module;
    cachedBigUint64ArrayMemory0 = null;
    cachedDataViewMemory0 = null;
    cachedUint8ArrayMemory0 = null;
    return wasm;
}

async function __wbg_load(module, imports) {
    if (typeof Response === 'function' && module instanceof Response) {
        if (typeof WebAssembly.instantiateStreaming === 'function') {
            try {
                return await WebAssembly.instantiateStreaming(module, imports);
            } catch (e) {
                const validResponse = module.ok && expectedResponseType(module.type);

                if (validResponse && module.headers.get('Content-Type') !== 'application/wasm') {
                    console.warn("`WebAssembly.instantiateStreaming` failed because your server does not serve Wasm with `application/wasm` MIME type. Falling back to `WebAssembly.instantiate` which is slower. Original error:\n", e);

                } else { throw e; }
            }
        }

        const bytes = await module.arrayBuffer();
        return await WebAssembly.instantiate(bytes, imports);
    } else {
        const instance = await WebAssembly.instantiate(module, imports);

        if (instance instanceof WebAssembly.Instance) {
            return { instance, module };
        } else {
            return instance;
        }
    }

    function expectedResponseType(type) {
        switch (type) {
            case 'basic': case 'cors': case 'default': return true;
        }
        return false;
    }
}

function initSync(module) {
    if (wasm !== undefined) return wasm;


    if (module !== undefined) {
        if (Object.getPrototypeOf(module) === Object.prototype) {
            ({module} = module)
        } else {
            console.warn('using deprecated parameters for `initSync()`; pass a single object instead')
        }
    }

    const imports = __wbg_get_imports();
    if (!(module instanceof WebAssembly.Module)) {
        module = new WebAssembly.Module(module);
    }
    const instance = new WebAssembly.Instance(module, imports);
    return __wbg_finalize_init(instance, module);
}

async function __wbg_init(module_or_path) {
    if (wasm !== undefined) return wasm;


    if (module_or_path !== undefined) {
        if (Object.getPrototypeOf(module_or_path) === Object.prototype) {
            ({module_or_path} = module_or_path)
        } else {
            console.warn('using deprecated parameters for the initialization function; pass a single object instead')
        }
    }

    if (module_or_path === undefined) {
        module_or_path = new URL('cypcb_render_bg.wasm', import.meta.url);
    }
    const imports = __wbg_get_imports();

    if (typeof module_or_path === 'string' || (typeof Request === 'function' && module_or_path instanceof Request) || (typeof URL === 'function' && module_or_path instanceof URL)) {
        module_or_path = fetch(module_or_path);
    }

    const { instance, module } = await __wbg_load(await module_or_path, imports);

    return __wbg_finalize_init(instance, module);
}

export { initSync, __wbg_init as default };
