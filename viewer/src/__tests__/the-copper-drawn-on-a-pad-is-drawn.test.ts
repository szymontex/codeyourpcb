import { describe, it, expect } from 'vitest';
import { drawPad } from '../renderer';
import { createLayerVisibility, type LayerVisibility } from '../layers';
import type { PadInfo } from '../types';
import type { Viewport } from '../viewport';

/**
 * A custom pad is an anchor and the copper drawn beside it. The gerbers carry
 * both and the pour keeps its distance from both, but the renderer drew the
 * anchor alone - a solder jumper's 3mm half moon appeared as a 0.3mm square,
 * and a designer routing by eye sees room the board does not have.
 */
function recordingContext() {
  const calls: { method: string; args: unknown[] }[] = [];
  const target: Record<string, unknown> = {};
  const ctx = new Proxy(target, {
    get(_t, prop: string) {
      if (prop in target) return target[prop];
      return (...args: unknown[]) => {
        calls.push({ method: prop, args });
      };
    },
    set(_t, prop: string, value) {
      target[prop] = value;
      calls.push({ method: `set:${prop}`, args: [value] });
      return true;
    },
  }) as unknown as CanvasRenderingContext2D;
  return { ctx, calls };
}

const VIEWPORT: Viewport = {
  centerX: 10_000_000,
  centerY: 10_000_000,
  scale: 0.00002, // 20 screen px per millimetre
  width: 800,
  height: 600,
};

const TOP_VISIBLE: LayerVisibility = { ...createLayerVisibility(), topCopper: true };

/** A 0.3mm anchor 1mm right of its part's origin, with one piece of each kind. */
const JUMPER_PAD: PadInfo = {
  number: '1',
  x_nm: 1_000_000,
  y_nm: 0,
  width_nm: 300_000,
  height_nm: 300_000,
  shape: 'rect',
  layer_mask: 0x01,
  drill_nm: null,
  drawn: [
    // A 3mm by 0.4mm bar, in the footprint's frame, y up.
    { core: [[1_000_000, -200_000], [4_000_000, -200_000], [4_000_000, 200_000], [1_000_000, 200_000]], radius_nm: 0 },
    // A line 2mm up from the pad's middle, 0.2mm wide.
    { core: [[1_000_000, 0], [1_000_000, 2_000_000]], radius_nm: 100_000 },
    // A dot 1mm left of the pad's middle.
    { core: [[0, 0]], radius_nm: 250_000 },
  ],
};

function draw(pad: PadInfo) {
  const { ctx, calls } = recordingContext();
  drawPad(ctx, VIEWPORT, 10_000_000, 10_000_000, 0, pad, TOP_VISIBLE, false, {} as never, null, 'U1', new Map(), 'full' as never);
  return calls;
}

/** A call with its numbers rounded to a millionth of a pixel, past float noise. */
function near(call: { method: string; args: unknown[] }) {
  return { method: call.method, args: call.args.map((a) => (typeof a === 'number' ? Math.round(a * 1e6) / 1e6 + 0 : a)) };
}

function after(calls: { method: string; args: unknown[] }[], method: string, from: number) {
  return calls.findIndex((call, i) => i > from && call.method === method);
}

describe('the copper drawn on a pad', () => {
  it('fills the bar beside the anchor, measured from the pad on a canvas running y down', () => {
    const calls = draw(JUMPER_PAD);
    const start = calls.findIndex((c) => c.method === 'moveTo' && near(c).args[0] === 0 && near(c).args[1] === 4);
    expect(start, JSON.stringify(calls)).toBeGreaterThan(-1);
    expect(near(calls[start + 1])).toEqual({ method: 'lineTo', args: [60, 4] });
    expect(near(calls[start + 2])).toEqual({ method: 'lineTo', args: [60, -4] });
    expect(near(calls[start + 3])).toEqual({ method: 'lineTo', args: [0, -4] });
    expect(calls[start + 4].method).toBe('closePath');
    expect(calls[start + 5].method).toBe('fill');
  });

  it('strokes the line round at its ends, as wide as it is drawn', () => {
    const calls = draw(JUMPER_PAD);
    const start = calls.findIndex((c) => c.method === 'moveTo' && near(c).args[0] === 0 && near(c).args[1] === 0);
    expect(start).toBeGreaterThan(-1);
    // 2mm up the page is 40px toward the top of the canvas.
    expect(near(calls[start + 1])).toEqual({ method: 'lineTo', args: [0, -40] });
    const width = after(calls, 'set:lineWidth', start);
    expect(calls[width].args).toEqual([4]);
    expect(after(calls, 'stroke', width)).toBe(width + 1);
    // A line is stroked, never filled: filled, its path closes on itself.
    expect(calls.slice(start, width).map((c) => c.method)).not.toContain('fill');
    expect(calls.some((c) => c.method === 'set:lineCap' && c.args[0] === 'round')).toBe(true);
  });

  it('fills the dot as a disc of its radius', () => {
    const calls = draw(JUMPER_PAD);
    expect(calls.some((c) => c.method === 'arc' && JSON.stringify(near(c).args.slice(0, 3)) === '[-20,0,5]')).toBe(true);
  });

  it('draws the copper in the colour of the pad it is drawn on', () => {
    const calls = draw(JUMPER_PAD);
    const fill = calls.find((c) => c.method === 'set:fillStyle');
    const stroke = calls.find((c) => c.method === 'set:strokeStyle');
    expect(stroke?.args).toEqual(fill?.args);
  });

  it('draws nothing more for a pad with nothing drawn on it', () => {
    const calls = draw({ ...JUMPER_PAD, drawn: undefined });
    expect(calls.filter((c) => c.method === 'moveTo' || c.method === 'stroke' || c.method === 'arc')).toEqual([]);
  });
});
