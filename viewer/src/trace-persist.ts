/**
 * Trace persistence — merge exported DSL trace blocks into .cypcb source.
 *
 * Uses section markers to identify the auto-generated trace region:
 *   // --- Routed traces (auto-generated) ---
 *   ... trace blocks ...
 *   // --- End routed traces ---
 *
 * Traces outside the marked section (hand-written) are preserved.
 */

import type { PcbEngine } from './wasm';

const SECTION_START = '// --- Routed traces (auto-generated) ---';
const SECTION_END = '// --- End routed traces ---';

/**
 * Merge exported trace DSL into a .cypcb source string.
 *
 * - If `exportedTraces` is empty and no section exists, returns source unchanged.
 * - If `exportedTraces` is empty and a section exists, removes the section.
 * - If a section already exists, replaces its content.
 * - If no section exists, appends after the last top-level block.
 *
 * @param originalSource  The current .cypcb file content
 * @param exportedTraces  DSL trace blocks from engine.export_traces_as_dsl()
 * @returns               Merged source string
 */
export function mergeTracesIntoDsl(
  originalSource: string,
  exportedTraces: string,
): string {
  const startIdx = originalSource.indexOf(SECTION_START);
  const endIdx = originalSource.indexOf(SECTION_END);

  const hasSection = startIdx !== -1 && endIdx !== -1 && endIdx > startIdx;
  const tracesEmpty = !exportedTraces || exportedTraces.trim().length === 0;

  if (tracesEmpty && !hasSection) {
    // Nothing to add, nothing to remove
    return originalSource;
  }

  if (tracesEmpty && hasSection) {
    // Remove existing section (including markers and surrounding blank lines)
    const before = originalSource.substring(0, startIdx).replace(/\n+$/, '\n');
    const after = originalSource.substring(endIdx + SECTION_END.length).replace(/^\n+/, '');
    return before + after;
  }

  // Build the new section
  const newSection = `${SECTION_START}\n${exportedTraces.trim()}\n${SECTION_END}\n`;

  if (hasSection) {
    // Replace existing section
    const before = originalSource.substring(0, startIdx);
    const after = originalSource.substring(endIdx + SECTION_END.length);
    // The line after the section is already in `after`: adding the section's own
    // put one more blank line into the file on every save.
    return before + newSection.trimEnd() + (after || '\n');
  }

  // No existing section — append after the last content
  // Ensure there's a blank line separator
  const trimmed = originalSource.replace(/\s+$/, '');
  return trimmed + '\n\n' + newSection;
}

/**
 * Check if a source string contains the routed traces section.
 */
export function hasRoutedTracesSection(source: string): boolean {
  return source.includes(SECTION_START) && source.includes(SECTION_END);
}

/** What the engine makes of a text: see `copper_to_save`. */
interface CopperToSave {
  source: string;
  traces: string;
}

/**
 * The copper on the board that `source` does not state outside its section,
 * and `source` without the hand-written blocks the board no longer agrees with.
 *
 * The section's own blocks are taken out first, so that the engine reads only
 * what a person wrote. Its markers stay: they are comments, and they hold the
 * place the new section goes into.
 */
export function copperToSave(engine: Pick<PcbEngine, 'copper_to_save'>, source: string): CopperToSave {
  const startIdx = source.indexOf(SECTION_START);
  const endIdx = source.indexOf(SECTION_END);
  const byHand = startIdx !== -1 && endIdx > startIdx
    ? `${source.substring(0, startIdx + SECTION_START.length)}\n${source.substring(endIdx)}`
    : source;
  return JSON.parse(engine.copper_to_save(byHand)) as CopperToSave;
}

/** `source` as it has to read to be the board on the screen. */
export function withTracesOf(engine: Pick<PcbEngine, 'copper_to_save'>, source: string): string {
  const copper = copperToSave(engine, source);
  return mergeTracesIntoDsl(copper.source, copper.traces);
}

/**
 * Make a Monaco editor read `text`, touching only the stretch that differs, so
 * that the cursor and the undo history stay where they are.
 *
 * Wrapped in `suppressSync` to prevent a parse and render loop.
 *
 * @returns true if the editor was modified, false if it read that already
 */
export function replaceWhatDiffers(
  editor: any,           // Monaco IStandaloneCodeEditor
  text: string,
  suppressSync: { value: boolean },
): boolean {
  const model = editor.getModel();
  if (!model) return false;
  const now: string = model.getValue();
  if (now === text) return false;

  const shorter = Math.min(now.length, text.length);
  let start = 0;
  while (start < shorter && now[start] === text[start]) start++;
  let same = 0;
  while (same < shorter - start && now[now.length - 1 - same] === text[text.length - 1 - same]) same++;

  const from = model.getPositionAt(start);
  const to = model.getPositionAt(now.length - same);
  suppressSync.value = true;
  editor.executeEdits('trace-persist', [{
    range: {
      startLineNumber: from.lineNumber,
      startColumn: from.column,
      endLineNumber: to.lineNumber,
      endColumn: to.column,
    },
    text: text.substring(start, text.length - same),
  }]);
  suppressSync.value = false;
  return true;
}
