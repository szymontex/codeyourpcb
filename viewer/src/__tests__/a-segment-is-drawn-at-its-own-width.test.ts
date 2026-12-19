/**
 * A trace whose segments run at several widths is drawn and picked at each.
 */
import { describe, expect, it } from 'vitest';
import { byWidth, segmentWidth } from '../trace-width';
import type { TraceInfo } from '../types';

const line = (from: number, to: number, width?: number) => ({
  start_x: from, start_y: 0, end_x: to, end_y: 0, ...(width === undefined ? {} : { width }),
});

const trace = (segments: ReturnType<typeof line>[]): TraceInfo => ({
  id: 7, segments, width: 1000, layer: 'Top', net_name: 'A', locked: false,
});

describe('a trace of several widths', () => {
  it('is drawn as one piece for each run of one width', () => {
    const pieces = byWidth(trace([line(0, 1, 200), line(1, 2), line(2, 3), line(3, 4, 200)]));
    expect(pieces.map((piece) => [piece.width, piece.segments.length])).toEqual([
      [200, 1], [1000, 2], [200, 1],
    ]);
    expect(pieces.every((piece) => piece.id === 7)).toBe(true);
  });

  it('is handed back untouched when it has one width', () => {
    const plain = trace([line(0, 1), line(1, 2)]);
    expect(byWidth(plain)).toEqual([plain]);
    expect(segmentWidth(plain, plain.segments[0])).toBe(1000);
  });
});
