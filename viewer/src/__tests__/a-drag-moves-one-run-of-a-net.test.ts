/**
 * A trace is a net's copper on one layer: several branches, each at a width.
 * Editing one branch leaves the others as they are.
 *
 * The drag read the segments as one line, from the end of each to the end of
 * the next, so moving one branch laid copper between the ends of two others.
 */
import { describe, expect, it } from 'vitest';
import {
  dragCorner, dragSegment, hitTestTraceSegment, runsOf, splitAt,
} from '../trace-edit';
import { optimizeTrace } from '../trace-optimize';
import { AddTraceCommand, EditTraceCommand, RemoveTraceCommand, UndoStack } from '../undo';
import { MockPcbEngine } from '../wasm';
import type { BoardSnapshot, TraceInfo, TraceSegmentInfo } from '../types';

const MM = 1_000_000;

const seg = (x1: number, y1: number, x2: number, y2: number, width?: number): TraceSegmentInfo => ({
  start_x: x1 * MM, start_y: y1 * MM, end_x: x2 * MM, end_y: y2 * MM,
  ...(width === undefined ? {} : { width: width * MM }),
});

const trace = (segments: TraceSegmentInfo[]): TraceInfo => ({
  id: 7, segments, width: 0.2 * MM, layer: 'Top', net_name: 'A', locked: false,
});

/** A staircase of three, and a branch of the same net a long way off. */
const stairs = [seg(0, 0, 10, 0), seg(10, 0, 10, 10), seg(10, 10, 20, 10)];
const far = [seg(0, 30, 10, 30, 0.5), seg(10, 30, 20, 30, 0.5)];

describe('the runs of a trace', () => {
  it('end where the line breaks, where the width changes and where a branch joins', () => {
    expect(runsOf([...stairs, ...far])).toEqual([[0, 3], [3, 5]]);
    expect(runsOf([seg(0, 0, 10, 0), seg(10, 0, 20, 0, 0.5)])).toEqual([[0, 1], [1, 2]]);
    // The second starts where the third ends, which is not where the first did.
    expect(runsOf([seg(0, 0, 10, 0), seg(50, 0, 60, 0), seg(40, 0, 50, 0)])).toEqual([[0, 1], [1, 2], [2, 3]]);
    expect(runsOf([...stairs, seg(10, 0, 30, 0)])).toEqual([[0, 1], [1, 3], [3, 4]]);
  });
});

describe('dragging a net with two branches', () => {
  it('moves the segment under the pointer and leaves the other branch alone', () => {
    const edit = dragSegment(trace([...stairs, ...far]), 1, { x: 12 * MM, y: 5 * MM });
    expect(edit?.moved).toEqual([seg(0, 0, 12, 0), seg(12, 0, 12, 10), seg(12, 10, 20, 10)]);
    expect(edit?.segments).toEqual([...edit!.moved, ...far]);
  });

  it('keeps the width of the branch it moves', () => {
    const edit = dragCorner(trace([...stairs, ...far]), 4, 'start', { x: 10 * MM, y: 31 * MM });
    expect(edit?.segments.slice(0, 3)).toEqual(stairs);
    expect(edit?.moved.every((s) => s.width === 0.5 * MM)).toBe(true);
    // The corner went where the pointer is, and the end of the branch stayed.
    expect(edit?.moved.some((s) => s.end_x === 10 * MM && s.end_y === 31 * MM)).toBe(true);
    expect(edit?.moved.slice(-1)[0]).toMatchObject({ end_x: 20 * MM, end_y: 30 * MM });
  });

  it('does not leave a branch behind', () => {
    // The branch meets the riser in its middle, not at a corner.
    const tee = trace([...stairs, seg(10, 5, 30, 5)]);
    expect(dragSegment(tee, 1, { x: 12 * MM, y: 5 * MM })).toBeNull();
  });
});

describe('the pointer', () => {
  it('finds the start of a branch, which no segment ends at', () => {
    const board = { traces: [trace([...stairs, ...far])] } as unknown as BoardSnapshot;
    const hit = hitTestTraceSegment(board, 0, 30 * MM, 1000);
    expect([hit?.segmentIndex, hit?.corner]).toEqual([3, 'start']);
  });
});

describe('other edits of a net with two branches', () => {
  it('simplifies each branch on its own', () => {
    const shorter = optimizeTrace(trace([...stairs, ...far]));
    expect(shorter).toEqual([seg(0, 0, 20, 10), seg(0, 30, 20, 30, 0.5)]);
  });

  it('simplifies no run away from a branch that meets it', () => {
    const tee = [...stairs, seg(10, 2, 30, 2)];
    expect(optimizeTrace(trace(tee))).toEqual(tee);
  });

  it('splits one segment for a trace to join', () => {
    const split = splitAt(trace([...stairs, ...far]), 3, { x: 4 * MM, y: 30 * MM });
    expect(split).toEqual([...stairs, seg(0, 30, 4, 30, 0.5), seg(4, 30, 10, 30, 0.5), far[1]]);
    expect(splitAt(trace(stairs), 0, { x: 0, y: 0 })).toBeNull();
  });
});

describe('undoing', () => {
  it('walks back through an edit and a removal to the empty board', () => {
    const engine = new MockPcbEngine();
    const traces = () => engine.get_snapshot().traces;
    const none = traces().length;
    const stack = new UndoStack();
    const refresh = () => {};
    const args = { netName: 'A', layer: 'Top', width: 200_000, segments: [0, 0, 10 * MM, 0] };
    stack.push(new AddTraceCommand(engine, args, refresh));
    const { id } = traces()[none];
    stack.push(new EditTraceCommand(engine, id, 'A', far, refresh));
    expect(traces()[none]).toMatchObject({ id, segments: far });
    stack.push(new RemoveTraceCommand(engine, id, args, refresh));
    expect(traces()).toHaveLength(none);
    stack.undo();
    expect(traces()[none]).toMatchObject({ id, segments: far });
    stack.undo();
    expect(traces()[none].segments).toEqual([seg(0, 0, 10, 0)]);
    stack.undo();
    expect(traces()).toHaveLength(none);
  });
});
