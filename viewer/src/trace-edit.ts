/**
 * Trace segment/corner editing — faithful port of KiCad's pns_line.cpp
 */

import type { BoardSnapshot, TraceInfo, TraceSegmentInfo } from './types';
import { pointToSegmentDistance } from './geometry';
import { segmentWidth } from './trace-width';
import {
  type Vec2, Dir45,
  dirFromSeg, isDiagonal, buildInitialTrace,
  angleBetween, AngleType,
} from './direction45';

// ---------------------------------------------------------------------------
// Hit-test
// ---------------------------------------------------------------------------

export interface TraceSegmentHit {
  traceId: number;
  trace: TraceInfo;
  segmentIndex: number;
  /** The end of that segment under the pointer, when it is an end. */
  corner?: SegmentEnd;
}

export type SegmentEnd = 'start' | 'end';

/** What a drag makes of a trace. */
export interface TraceEdit {
  /** The whole trace afterwards. */
  segments: TraceSegmentInfo[];
  /** The stretch of it that moved. */
  moved: TraceSegmentInfo[];
}

export function hitTestTraceSegment(
  snapshot: BoardSnapshot | null, worldX: number, worldY: number, toleranceNm: number,
): TraceSegmentHit | null {
  if (!snapshot?.traces) return null;
  let bestDist = Infinity;
  let bestHit: TraceSegmentHit | null = null;
  for (const trace of snapshot.traces) {
    trace.segments.forEach((seg, segmentIndex) => {
      const width = Number(segmentWidth(trace, seg));
      const cornerR = Math.max(width, toleranceNm);
      const toStart = Math.hypot(worldX - Number(seg.start_x), worldY - Number(seg.start_y));
      const toEnd = Math.hypot(worldX - Number(seg.end_x), worldY - Number(seg.end_y));
      const toCorner = Math.min(toStart, toEnd);
      if (toCorner <= cornerR) {
        if (toCorner < bestDist) {
          bestDist = toCorner;
          bestHit = { traceId: trace.id, trace, segmentIndex, corner: toStart <= toEnd ? 'start' : 'end' };
        }
        return;
      }
      const d = pointToSegmentDistance(worldX, worldY, Number(seg.start_x), Number(seg.start_y), Number(seg.end_x), Number(seg.end_y));
      if (d <= toleranceNm + width / 2 && d < bestDist) {
        bestDist = d;
        bestHit = { traceId: trace.id, trace, segmentIndex };
      }
    });
  }
  return bestHit;
}

// ---------------------------------------------------------------------------
// Runs: a trace is every segment a net has on a layer, not one line
// ---------------------------------------------------------------------------

/**
 * The stretches of a trace that are one line each, as [from, to) indices.
 *
 * A trace holds a whole net's copper on one layer, so its segments are a set
 * of branches. A run goes on while a segment starts where the last one ended,
 * at the same width, with nothing else joined at that point.
 */
export function runsOf(segments: TraceSegmentInfo[]): [number, number][] {
  const joined = new Map<string, number>();
  const at = (x: number, y: number) => `${Number(x)},${Number(y)}`;
  for (const s of segments) {
    for (const key of [at(s.start_x, s.start_y), at(s.end_x, s.end_y)]) {
      joined.set(key, (joined.get(key) ?? 0) + 1);
    }
  }
  const runs: [number, number][] = [];
  segments.forEach((s, i) => {
    const last = segments[i - 1];
    const here = at(s.start_x, s.start_y);
    const goesOn = last !== undefined
      && at(last.end_x, last.end_y) === here
      && last.width === s.width
      && joined.get(here) === 2;
    if (goesOn) runs[runs.length - 1][1] = i + 1;
    else runs.push([i, i + 1]);
  });
  return runs;
}

/** The points of one run, which is a line: each segment starts where the last ended. */
export function runVertices(run: TraceSegmentInfo[]): Vec2[] {
  if (!run.length) return [];
  const pts: Vec2[] = [{ x: Number(run[0].start_x), y: Number(run[0].start_y) }];
  for (const s of run) pts.push({ x: Number(s.end_x), y: Number(s.end_y) });
  return pts;
}

/**
 * Whether copper of this trace that met the run [from, to) no longer meets it
 * once the run goes where `moved` goes. A branch left behind is an open net.
 */
export function leavesABranchBehind(
  trace: TraceInfo, from: number, to: number, moved: TraceSegmentInfo[],
): boolean {
  const { segments } = trace;
  const half = Number(segmentWidth(trace, segments[from])) / 2;
  const meets = (line: TraceSegmentInfo[], x: number, y: number) => line.some((s) =>
    pointToSegmentDistance(x, y, Number(s.start_x), Number(s.start_y), Number(s.end_x), Number(s.end_y)) <= half);
  const run = segments.slice(from, to);
  return [...segments.slice(0, from), ...segments.slice(to)]
    .flatMap((s) => [[Number(s.start_x), Number(s.start_y)], [Number(s.end_x), Number(s.end_y)]])
    .some(([x, y]) => meets(run, x, y) && !meets(moved, x, y));
}

/**
 * Change the run `segIndex` is in, and nothing else. Null when the change is
 * not possible or would leave a branch of the net behind.
 */
function editRun(
  trace: TraceInfo, segIndex: number,
  change: (run: TraceSegmentInfo[], index: number) => TraceSegmentInfo[] | null,
): TraceEdit | null {
  const { segments } = trace;
  const range = runsOf(segments).find(([from, to]) => segIndex >= from && segIndex < to);
  if (!range) return null;
  const [from, to] = range;
  const run = segments.slice(from, to);
  const changed = change(run, segIndex - from);
  if (!changed || changed.length === 0) return null;
  const { width } = run[0];
  const moved = width === undefined ? changed : changed.map((s) => ({ ...s, width }));

  if (leavesABranchBehind(trace, from, to, moved)) return null;
  return { segments: [...segments.slice(0, from), ...moved, ...segments.slice(to)], moved };
}

/** Drag a segment of a trace to run through `newPos`. */
export function dragSegment(trace: TraceInfo, segIndex: number, newPos: Vec2): TraceEdit | null {
  return editRun(trace, segIndex, (run, index) => dragRunSegment(run, index, newPos));
}

/** Drag one end of a segment, and whatever is joined there, to `newPos`. */
export function dragCorner(
  trace: TraceInfo, segIndex: number, end: SegmentEnd, newPos: Vec2,
): TraceEdit | null {
  return editRun(trace, segIndex, (run, index) =>
    dragRunCorner(run, end === 'start' ? index : index + 1, newPos));
}

/** Split the segment at `at`, which is on it, so that a trace can join there. */
export function splitAt(trace: TraceInfo, segIndex: number, at: Vec2): TraceSegmentInfo[] | null {
  const seg = trace.segments[segIndex];
  if (!seg) return null;
  const x = Math.round(at.x), y = Math.round(at.y);
  const near = (px: number, py: number) => Math.abs(x - Number(px)) < 100 && Math.abs(y - Number(py)) < 100;
  if (near(seg.start_x, seg.start_y) || near(seg.end_x, seg.end_y)) return null;
  return [
    ...trace.segments.slice(0, segIndex),
    { ...seg, end_x: x, end_y: y },
    { ...seg, start_x: x, start_y: y },
    ...trace.segments.slice(segIndex + 1),
  ];
}

function v2s(pts: Vec2[]): TraceSegmentInfo[] {
  const r: TraceSegmentInfo[] = [];
  for (let i = 0; i < pts.length - 1; i++) {
    const a = pts[i], b = pts[i + 1];
    if (Math.abs(a.x - b.x) < 1 && Math.abs(a.y - b.y) < 1) continue;
    r.push({ start_x: Math.round(a.x), start_y: Math.round(a.y), end_x: Math.round(b.x), end_y: Math.round(b.y) });
  }
  return r;
}

// ---------------------------------------------------------------------------
// Direction vector (45° unit vectors)
// ---------------------------------------------------------------------------

/** Infinite line intersection: (p1 + t*d1) ∩ (p2 + u*d2) */
function lli(p1: Vec2, d1: Vec2, p2: Vec2, d2: Vec2): Vec2 | null {
  const cross = d1.x * d2.y - d1.y * d2.x;
  if (Math.abs(cross) < 0.001) return null;
  const t = ((p2.x - p1.x) * d2.y - (p2.y - p1.y) * d2.x) / cross;
  return { x: p1.x + t * d1.x, y: p1.y + t * d1.y };
}


// ---------------------------------------------------------------------------
// dragSegment45 — 1:1 port of KiCad LINE::dragSegment45
// ---------------------------------------------------------------------------

function dragRunSegment(
  segments: TraceSegmentInfo[],
  segIndex: number,
  newPos: Vec2,
): TraceSegmentInfo[] | null {
  if (!segments.length || segIndex < 0 || segIndex >= segments.length) return null;

  const pts = runVertices(segments);
  if (pts.length < 3) return null;

  // If dragged segment is first or last (one end is a pad with no adjacent segment),
  // convert to a corner drag on the junction point instead.
  // This gives KiCad behavior: skos shortens/lengthens without changing angle.
  if (segIndex === 0) {
    // First segment: drag corner at pts[1] (junction with next segment)
    return dragRunCorner(segments, 1, newPos);
  }
  if (segIndex === segments.length - 1) {
    // Last segment: drag corner at pts[segIndex] (junction with prev segment)
    return dragRunCorner(segments, segIndex, newPos);
  }

  // Middle segment: slide junctions along adjacent segment lines
  const A = pts[segIndex];
  const B = pts[segIndex + 1];
  const dragDx = B.x - A.x;
  const dragDy = B.y - A.y;
  if (Math.abs(dragDx) < 1 && Math.abs(dragDy) < 1) return null;

  const result = pts.map(p => ({ ...p }));
  const mDir: Vec2 = { x: dragDx, y: dragDy };

  // Slide start junction along prev segment line
  const P = pts[segIndex - 1];
  const prevDir: Vec2 = { x: A.x - P.x, y: A.y - P.y };
  const ip1 = lli(P, prevDir, newPos, mDir);
  if (ip1) result[segIndex] = ip1;

  // Slide end junction along next segment line
  const N = pts[segIndex + 2];
  const nextDir: Vec2 = { x: B.x - N.x, y: B.y - N.y };
  const ip2 = lli(N, nextDir, newPos, mDir);
  if (ip2) result[segIndex + 1] = ip2;

  return v2s(result);
}

// ---------------------------------------------------------------------------
// dragCorner
// ---------------------------------------------------------------------------

function dragCornerInternal(pts: Vec2[], target: Vec2): TraceSegmentInfo[] | null {
  if (!pts.length) return null;
  if (pts.length === 1) return v2s(buildInitialTrace(pts[0], target, Dir45.UNDEFINED));
  if (pts.length === 2) {
    const d = dirFromSeg(pts[1], pts[0]);
    return v2s(buildInitialTrace(pts[0], target, Dir45.UNDEFINED, isDiagonal(d)));
  }
  for (let i = pts.length - 2; i >= 0; i--) {
    const segDir = dirFromSeg(pts[i], pts[i + 1]);
    for (let j = 0; j < 2; j++) {
      const path = buildInitialTrace(pts[i], target, Dir45.UNDEFINED, j === 1);
      if (path.length < 2) continue;
      if (dirFromSeg(path[0], path[1]) === segDir) {
        return [...v2s(pts.slice(0, i + 1)), ...v2s(path)];
      }
    }
    const pd = i > 0 ? dirFromSeg(pts[i-1], pts[i]) : Dir45.UNDEFINED;
    for (let j = 0; j < 2; j++) {
      const path = buildInitialTrace(pts[i], target, Dir45.UNDEFINED, j === 1);
      if (path.length < 2) continue;
      const fd = dirFromSeg(path[0], path[1]);
      if (pd !== Dir45.UNDEFINED) {
        const a = angleBetween(fd, pd);
        if (a === AngleType.ANG_OBTUSE || a === AngleType.ANG_STRAIGHT) {
          return [...v2s(pts.slice(0, i + 1)), ...v2s(path)];
        }
      }
    }
  }
  return v2s(buildInitialTrace(pts[0], target, Dir45.UNDEFINED, isDiagonal(dirFromSeg(pts[pts.length-2], pts[pts.length-1]))));
}

function dragRunCorner(segments: TraceSegmentInfo[], cornerIndex: number, newPos: Vec2): TraceSegmentInfo[] | null {
  if (!segments.length) return null;
  const pts = runVertices(segments);
  if (cornerIndex < 0 || cornerIndex >= pts.length) return null;
  if (cornerIndex === 0) return dragCornerInternal(pts, newPos);
  if (cornerIndex === pts.length - 1) {
    const r = dragCornerInternal([...pts].reverse(), newPos);
    return r ? r.map(s => ({ start_x: s.end_x, start_y: s.end_y, end_x: s.start_x, end_y: s.start_y })).reverse() : null;
  }
  const lr = dragCornerInternal(pts.slice(0, cornerIndex + 1), newPos);
  const rr = dragCornerInternal([...pts.slice(cornerIndex)].reverse(), newPos);
  if (!lr || !rr) { const p = [...pts]; p[cornerIndex] = {x:Math.round(newPos.x),y:Math.round(newPos.y)}; return v2s(p); }
  return [...lr, ...rr.map(s => ({start_x:s.end_x,start_y:s.end_y,end_x:s.start_x,end_y:s.start_y})).reverse()];
}

// ---------------------------------------------------------------------------
// Rectangle selection
// ---------------------------------------------------------------------------

export function tracesInRect(snap: BoardSnapshot|null, x1: number, y1: number, x2: number, y2: number): number[] {
  if (!snap?.traces) return [];
  const [mnX,mxX,mnY,mxY] = [Math.min(x1,x2),Math.max(x1,x2),Math.min(y1,y2),Math.max(y1,y2)];
  return snap.traces.filter(t => t.segments.length > 0 && t.segments.every(s => {
    const [sx,sy,ex,ey] = [Number(s.start_x),Number(s.start_y),Number(s.end_x),Number(s.end_y)];
    return sx>=mnX&&sx<=mxX&&sy>=mnY&&sy<=mxY&&ex>=mnX&&ex<=mxX&&ey>=mnY&&ey<=mxY;
  })).map(t => t.id);
}

export function componentsInRect(snap: BoardSnapshot|null, x1: number, y1: number, x2: number, y2: number): string[] {
  if (!snap?.components) return [];
  const [mnX,mxX,mnY,mxY] = [Math.min(x1,x2),Math.max(x1,x2),Math.min(y1,y2),Math.max(y1,y2)];
  return snap.components.filter(c => { const [cx,cy]=[Number(c.x_nm),Number(c.y_nm)]; return cx>=mnX&&cx<=mxX&&cy>=mnY&&cy<=mxY; }).map(c => c.refdes);
}
