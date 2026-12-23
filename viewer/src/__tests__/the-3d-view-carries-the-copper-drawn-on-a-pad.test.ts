import { describe, it, expect } from 'vitest';
import { drawnTriangles, padTriangles } from '../renderer3d';
import type { PadInfo } from '../types';

/**
 * The 3D view built a pad from its anchor alone, so a solder jumper's 3mm
 * half moon showed as a 0.3mm square of copper on a view whose job is to show
 * the board as it comes back from the fab. What is checked here is the
 * geometry the mesh is built from: where the triangles land and how much
 * copper they cover.
 */
const PAD: PadInfo = {
  number: '1',
  x_nm: 1_000_000,
  y_nm: 0,
  width_nm: 300_000,
  height_nm: 300_000,
  shape: 'rect',
  layer_mask: 0x01,
  drill_nm: null,
};

function area(triangles: number[][]): number {
  return triangles.reduce(
    (sum, [x0, y0, x1, y1, x2, y2]) => sum + Math.abs((x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0)) / 2,
    0,
  );
}

function bounds(triangles: number[][]) {
  const xs = triangles.flatMap((t) => [t[0], t[2], t[4]]);
  const ys = triangles.flatMap((t) => [t[1], t[3], t[5]]);
  return { minX: Math.min(...xs), maxX: Math.max(...xs), minY: Math.min(...ys), maxY: Math.max(...ys) };
}

/** A 16-sided disc, the way the view draws a round end. */
const DISC = (r: number) => 8 * r * r * Math.sin((2 * Math.PI) / 16);

describe('the copper drawn on a pad in the 3D view', () => {
  it('lays a bar down as its two triangles, beside the part', () => {
    const bar = { core: [[1_000_000, -200_000], [4_000_000, -200_000], [4_000_000, 200_000], [1_000_000, 200_000]] as [number, number][], radius_nm: 0 };
    const triangles = drawnTriangles({ ...PAD, drawn: [bar] }, 10, 20, 0);
    expect(triangles.length).toBe(2);
    expect(area(triangles)).toBeCloseTo(1.2, 9);
    const b = bounds(triangles);
    expect([b.minX, b.maxX, b.minY, b.maxY].map((v) => +v.toFixed(9))).toEqual([11, 14, 19.8, 20.2]);
  });

  it('widens a line by its radius and rounds its ends', () => {
    const line = { core: [[1_000_000, 0], [1_000_000, 2_000_000]] as [number, number][], radius_nm: 100_000 };
    const triangles = drawnTriangles({ ...PAD, drawn: [line] }, 0, 0, 0);
    expect(area(triangles)).toBeCloseTo(2 * 0.2 + 2 * DISC(0.1), 9);
  });

  it('fills a dot as a disc of its radius', () => {
    const dot = { core: [[0, 0]] as [number, number][], radius_nm: 250_000 };
    expect(area(drawnTriangles({ ...PAD, drawn: [dot] }, 0, 0, 0))).toBeCloseTo(DISC(0.25), 9);
  });

  it('turns the pieces with the part', () => {
    // A part turned 90 degrees: the bar that ran along x runs along y.
    const bar = { core: [[1_000_000, -200_000], [4_000_000, -200_000], [4_000_000, 200_000], [1_000_000, 200_000]] as [number, number][], radius_nm: 0 };
    const b = bounds(drawnTriangles({ ...PAD, drawn: [bar] }, 10, 20, Math.PI / 2));
    expect([b.minX, b.maxX, b.minY, b.maxY].map((v) => +v.toFixed(9))).toEqual([9.8, 10.2, 21, 24]);
  });

  it('turns a piece off the axis the way the part turns', () => {
    // A dot half a millimetre above the part's origin: a part turned 90
    // degrees counterclockwise carries it half a millimetre to the left.
    const dot = { core: [[0, 500_000]] as [number, number][], radius_nm: 100_000 };
    const b = bounds(drawnTriangles({ ...PAD, drawn: [dot] }, 10, 20, Math.PI / 2));
    expect(+((b.minX + b.maxX) / 2).toFixed(9)).toBe(9.5);
    expect(+((b.minY + b.maxY) / 2).toFixed(9)).toBe(20);
  });

  it('builds the pad mesh from its shape and the copper drawn beside it', () => {
    const bar = { core: [[1_000_000, -200_000], [4_000_000, -200_000], [4_000_000, 200_000], [1_000_000, 200_000]] as [number, number][], radius_nm: 0 };
    const plain = padTriangles(PAD, 0, 0, 0);
    const drawn = padTriangles({ ...PAD, drawn: [bar] }, 0, 0, 0);
    expect(area(plain)).toBeCloseTo(0.09, 9);
    expect(area(drawn)).toBeCloseTo(0.09 + 1.2, 9);
  });

  it('lays nothing for a pad with nothing drawn on it', () => {
    expect(drawnTriangles(PAD, 0, 0, 0)).toEqual([]);
  });
});
