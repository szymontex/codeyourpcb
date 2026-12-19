/**
 * Saving writes the board once, however often it is saved.
 *
 * Asked of the real engine: the mock cannot write copper as text. Before this,
 * every save wrote each hand-written trace again into the section at the end
 * of the file, and a deleted one came back with the next load.
 */
import { beforeAll, describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { initSync, PcbEngine as RawEngine } from '../../pkg/cypcb_render.js';
import { WasmPcbEngineAdapter } from '../wasm';
import { hasRoutedTracesSection, replaceWhatDiffers, withTracesOf } from '../trace-persist';

const BY_HAND = `// by hand
trace A {
    layer Top
    width 1mm
    path 5mm,5mm -> 30mm,5mm
}
`;

const TEXT = `version 1
board b {
    size 40mm x 20mm
    layers 2
}
net A
net B
${BY_HAND}`;

beforeAll(() => {
  initSync({ module: readFileSync(new URL('../../pkg/cypcb_render_bg.wasm', import.meta.url)) });
});

function loaded(text: string): WasmPcbEngineAdapter {
  const engine = new WasmPcbEngineAdapter(new RawEngine());
  expect(engine.load_source(text)).toBe('');
  return engine;
}

describe('saving a board', () => {
  it('leaves a text that already says everything as it is', () => {
    expect(withTracesOf(loaded(TEXT), TEXT)).toBe(TEXT);
  });

  it('gives the same text however often it is saved and loaded', () => {
    const engine = loaded(TEXT);
    engine.add_trace('B', 'Top', 200_000, [5_000_000, 10_000_000, 30_000_000, 10_000_000]);
    const once = withTracesOf(engine, TEXT);
    expect(once.match(/^trace /gm)).toHaveLength(2);
    expect(withTracesOf(engine, once)).toBe(once);
    const again = loaded(once);
    expect(again.trace_count()).toBe(2);
    expect(withTracesOf(again, once)).toBe(once);
  });

  it('keeps the section where it stands in the file', () => {
    const engine = loaded(TEXT);
    engine.add_trace('B', 'Top', 200_000, [5_000_000, 10_000_000, 30_000_000, 10_000_000]);
    const text = `${withTracesOf(engine, TEXT)}\n// after it\n`;
    expect(withTracesOf(loaded(text), text)).toBe(text);
  });

  it('takes a deleted trace out of the text and puts it back on undo', () => {
    const engine = loaded(TEXT);
    const ticket = engine.take_trace(engine.get_trace_at_point(10_000_000, 5_000_000, 1000));
    const without = withTracesOf(engine, TEXT);
    expect(without).not.toContain('trace A');
    expect(hasRoutedTracesSection(without)).toBe(false);
    expect(loaded(without).trace_count()).toBe(0);
    engine.restore_trace(ticket);
    expect(loaded(withTracesOf(engine, without)).trace_count()).toBe(1);
  });
});

describe('the editor', () => {
  it('is changed only where the text differs', () => {
    const text = 'one\ntwo\nthree\nfour\n';
    const edits: { text: string; range: Record<string, number> }[] = [];
    const editor = {
      getModel: () => ({
        getValue: () => text,
        getPositionAt: (offset: number) => {
          const lines = text.substring(0, offset).split('\n');
          return { lineNumber: lines.length, column: lines[lines.length - 1].length + 1 };
        },
      }),
      executeEdits: (_: string, made: typeof edits) => edits.push(...made),
    };
    const during = { value: false };
    expect(replaceWhatDiffers(editor, text, during)).toBe(false);
    expect(replaceWhatDiffers(editor, 'one\ntwo\n3\nfour\n', during)).toBe(true);
    expect(edits).toEqual([{
      text: '3',
      range: { startLineNumber: 3, startColumn: 1, endLineNumber: 3, endColumn: 6 },
    }]);
    expect(during.value).toBe(false);
  });
});
