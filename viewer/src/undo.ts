/**
 * Undo/Redo system using the command pattern.
 *
 * Each board mutation is wrapped in a BoardCommand that knows how to
 * execute and reverse itself. The UndoStack manages a linear history
 * with a maximum depth of 100.
 *
 * Debug surface: window.__undoStack exposes { canUndo, canRedo, depth, lastCommand }
 */

import type { TraceSegmentInfo } from './types';
import type { PcbEngine } from './wasm';

// ---------------------------------------------------------------------------
// Command interface
// ---------------------------------------------------------------------------

export interface BoardCommand {
  /** Human-readable description for logs and debug */
  description: string;
  /** Perform the mutation */
  execute(): void;
  /** Reverse the mutation */
  undo(): void;
}

// ---------------------------------------------------------------------------
// UndoStack
// ---------------------------------------------------------------------------

const MAX_DEPTH = 100;

export class UndoStack {
  private history: BoardCommand[] = [];
  /** Points to the next slot to write into — commands before this index are undoable */
  private cursor = 0;

  get canUndo(): boolean {
    return this.cursor > 0;
  }

  get canRedo(): boolean {
    return this.cursor < this.history.length;
  }

  get depth(): number {
    return this.history.length;
  }

  get lastCommand(): string | null {
    if (this.cursor === 0) return null;
    return this.history[this.cursor - 1].description;
  }

  /**
   * Execute a command and push it onto the stack.
   * Clears any redo history beyond the current cursor.
   */
  push(cmd: BoardCommand): void {
    cmd.execute();
    console.log(`[Undo] Execute: ${cmd.description}`);

    // Truncate redo tail
    this.history.length = this.cursor;

    this.history.push(cmd);
    this.cursor++;

    // Enforce max depth — drop oldest
    if (this.history.length > MAX_DEPTH) {
      this.history.shift();
      this.cursor--;
    }
  }

  /**
   * Undo the last executed command. No-op if nothing to undo.
   */
  undo(): void {
    if (!this.canUndo) {
      console.warn('[Undo] Nothing to undo');
      return;
    }
    this.cursor--;
    const cmd = this.history[this.cursor];
    cmd.undo();
    console.log(`[Undo] Undo: ${cmd.description}`);
  }

  /**
   * Redo the last undone command. No-op if nothing to redo.
   */
  redo(): void {
    if (!this.canRedo) {
      console.warn('[Undo] Nothing to redo');
      return;
    }
    const cmd = this.history[this.cursor];
    cmd.execute();
    console.log(`[Undo] Redo: ${cmd.description}`);
    this.cursor++;
  }

  /**
   * Clear all history (e.g. on file load).
   */
  clear(): void {
    this.history.length = 0;
    this.cursor = 0;
    console.log('[Undo] Stack cleared');
  }
}

// ---------------------------------------------------------------------------
// Trace commands
// ---------------------------------------------------------------------------

/** What the engine answers when there is no such trace. */
const NO_TRACE = 0xFFFFFFFF;

export interface AddTraceArgs {
  netName: string;
  layer: string;
  width: number;
  /** Flat segment array [x1,y1,x2,y2, ...] */
  segments: number[];
}

/**
 * Command: add a trace to the board.
 *
 * On execute, calls engine.add_trace and stores the returned ID.
 * On undo, calls engine.remove_trace with that ID.
 */
export class AddTraceCommand implements BoardCommand {
  description: string;
  private traceId: number = 0xFFFFFFFF;

  constructor(
    private engine: PcbEngine,
    private args: AddTraceArgs,
    private refreshSnapshot: () => void,
  ) {
    this.description = `Add trace: ${args.netName} on ${args.layer}`;
  }

  execute(): void {
    this.traceId = this.engine.add_trace(
      this.args.netName,
      this.args.layer,
      this.args.width,
      this.args.segments,
    );
    if (this.traceId === 0xFFFFFFFF) {
      console.warn(`[Undo] AddTraceCommand: engine.add_trace failed for net=${this.args.netName}`);
    }
    this.engine.run_drc_incremental();
    this.refreshSnapshot();
  }

  undo(): void {
    if (this.traceId !== 0xFFFFFFFF) {
      this.engine.remove_trace(this.traceId);
      this.engine.run_drc_incremental();
    }
    this.refreshSnapshot();
  }
}

/**
 * Command: remove a trace from the board.
 *
 * Undo puts back the trace that was taken, with its lock, its neck, its curve
 * and the width of each segment, under the id it had. When the board has been
 * loaded again since, that trace is gone and one is built from `args`.
 */
export class RemoveTraceCommand implements BoardCommand {
  description: string;
  private ticket: number = NO_TRACE;

  constructor(
    private engine: PcbEngine,
    private traceId: number,
    private args: AddTraceArgs,
    private refreshSnapshot: () => void,
  ) {
    this.description = `Remove trace: ${args.netName} (id=${traceId})`;
  }

  execute(): void {
    this.ticket = this.engine.take_trace(this.traceId);
    this.engine.run_drc_incremental();
    this.refreshSnapshot();
  }

  undo(): void {
    let restored = this.engine.restore_trace(this.ticket);
    if (restored === NO_TRACE) {
      restored = this.engine.add_trace(
        this.args.netName,
        this.args.layer,
        this.args.width,
        this.args.segments,
      );
    }
    if (restored === NO_TRACE) {
      console.warn(`[Undo] RemoveTraceCommand.undo: re-add failed for net=${this.args.netName}`);
    } else {
      this.traceId = restored;
    }
    this.engine.run_drc_incremental();
    this.refreshSnapshot();
  }
}

// ---------------------------------------------------------------------------
// Rotation command
// ---------------------------------------------------------------------------

/**
 * Command: rotate a component by delta millidegrees.
 *
 * On execute, rotates by +delta. On undo, rotates by -delta.
 */
export class RotateComponentCommand implements BoardCommand {
  description: string;

  constructor(
    private engine: PcbEngine,
    private refdes: string,
    private deltaMdeg: number,
    private refreshSnapshot: () => void,
  ) {
    const degrees = deltaMdeg / 1000;
    const sign = degrees > 0 ? '+' : '';
    this.description = `Rotate ${refdes} ${sign}${degrees}°`;
  }

  execute(): void {
    const ok = this.engine.rotate_component(this.refdes, this.deltaMdeg);
    if (!ok) {
      console.warn(`[Undo] RotateComponentCommand: ${this.refdes} not found`);
    }
    this.refreshSnapshot();
  }

  undo(): void {
    const ok = this.engine.rotate_component(this.refdes, -this.deltaMdeg);
    if (!ok) {
      console.warn(`[Undo] RotateComponentCommand.undo: ${this.refdes} not found`);
    }
    this.refreshSnapshot();
  }
}

// ---------------------------------------------------------------------------
// Board resize command
// ---------------------------------------------------------------------------

/**
 * Command: resize the board outline.
 *
 * Stores old and new dimensions. Execute sets new, undo restores old.
 */
export class ResizeBoardCommand implements BoardCommand {
  description: string;

  constructor(
    private engine: PcbEngine,
    private oldWidth: number,
    private oldHeight: number,
    private newWidth: number,
    private newHeight: number,
    private refreshSnapshot: () => void,
  ) {
    const owMm = (oldWidth / 1e6).toFixed(1);
    const ohMm = (oldHeight / 1e6).toFixed(1);
    const nwMm = (newWidth / 1e6).toFixed(1);
    const nhMm = (newHeight / 1e6).toFixed(1);
    this.description = `Resize board: ${owMm}×${ohMm}mm → ${nwMm}×${nhMm}mm`;
  }

  execute(): void {
    const ok = this.engine.set_board_size(this.newWidth, this.newHeight);
    if (!ok) {
      console.warn('[Undo] ResizeBoardCommand: set_board_size failed');
    }
    this.refreshSnapshot();
  }

  undo(): void {
    const ok = this.engine.set_board_size(this.oldWidth, this.oldHeight);
    if (!ok) {
      console.warn('[Undo] ResizeBoardCommand.undo: set_board_size failed');
    }
    this.refreshSnapshot();
  }
}

// ---------------------------------------------------------------------------
// Edit trace command (segment/corner drag)
// ---------------------------------------------------------------------------

/**
 * Command: give a trace other segments (a drag, a split, a simplification).
 *
 * The trace stays the one it was: same id, net, layer, lock and neck. Undo
 * puts back what it held before.
 */
export class EditTraceCommand implements BoardCommand {
  description: string;
  private ticket: number = NO_TRACE;

  constructor(
    private engine: PcbEngine,
    private traceId: number,
    netName: string,
    private segments: TraceSegmentInfo[],
    private refreshSnapshot: () => void,
  ) {
    this.description = `Edit trace: ${netName} (id=${traceId})`;
  }

  execute(): void {
    this.ticket = this.engine.edit_trace(this.traceId, this.segments);
    if (this.ticket === NO_TRACE) {
      console.warn(`[Undo] EditTraceCommand: no trace with id ${this.traceId}`);
    }
    this.engine.run_drc_incremental();
    this.refreshSnapshot();
  }

  undo(): void {
    if (this.engine.restore_trace(this.ticket) === NO_TRACE) {
      console.warn(`[Undo] EditTraceCommand.undo: trace ${this.traceId} is from a board no longer loaded`);
    }
    this.engine.run_drc_incremental();
    this.refreshSnapshot();
  }
}

// ---------------------------------------------------------------------------
// Debug surface
// ---------------------------------------------------------------------------

/**
 * Install the debug surface on window.__undoStack.
 */
export function installDebugSurface(stack: UndoStack): void {
  (window as any).__undoStack = {
    get canUndo() { return stack.canUndo; },
    get canRedo() { return stack.canRedo; },
    get depth() { return stack.depth; },
    get lastCommand() { return stack.lastCommand; },
  };
}
