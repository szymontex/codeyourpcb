/**
 * A finding the design accepts leaves the violations and stays in sight, with
 * the reason the design gives for it.
 */
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { describeAccepted } from '../accepted-findings';

describe('a finding the design accepts', () => {
  it('is named by its kind, its message and its reason', () => {
    const said = describeAccepted({
      finding: {
        kind: 'courtyard-clearance',
        message: 'J1 ↔ J2: Courtyard overlap: 0.00mm actual, 0.25mm required',
        x_nm: 0,
        y_nm: 0,
      },
      reason: 'one shroud covers both',
    });
    expect(said.title).toMatch(/^Accepted: \S/);
    expect(said.finding).toContain('J1 ↔ J2');
    expect(said.reason).toBe('because one shroud covers both');
  });

  it('is listed whether or not the board has violations too', () => {
    const main = readFileSync(resolve(__dirname, '../main.ts'), 'utf8');
    const panel = main.slice(main.indexOf('function populateErrorList'));
    const body = panel.slice(0, panel.indexOf('function listAccepted'));
    expect(body.match(/listAccepted\(/g)).toHaveLength(2);
  });
});
