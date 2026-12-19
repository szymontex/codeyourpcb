/**
 * A trace states a width and a segment may state its own: a neck into a pad,
 * or a net of a KiCad board that runs at several widths on one layer.
 */
import type { TraceInfo, TraceSegmentInfo } from './types';

/** The width one segment of a trace runs at. */
export function segmentWidth(trace: TraceInfo, segment: TraceSegmentInfo): number {
  return segment.width ?? trace.width;
}

/**
 * The trace as pieces of one width each, in order, so a drawing that strokes a
 * trace with one pen can draw any. A trace of one width is handed back as is.
 */
export function byWidth(trace: TraceInfo): TraceInfo[] {
  if (trace.segments.every((segment) => segmentWidth(trace, segment) === trace.width)) {
    return [trace];
  }
  const pieces: TraceInfo[] = [];
  for (const segment of trace.segments) {
    const width = segmentWidth(trace, segment);
    const last = pieces[pieces.length - 1];
    if (last && last.width === width) {
      last.segments.push(segment);
    } else {
      pieces.push({ ...trace, width, segments: [segment] });
    }
  }
  return pieces;
}
