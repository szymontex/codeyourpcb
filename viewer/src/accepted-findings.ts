/**
 * The words the error panel uses for a finding the design accepts.
 *
 * `accept "courtyard-clearance" on J1, J2 because "one shroud covers both"`
 * takes a finding out of the violations. It does not take it off the board, so
 * the panel still names it, says it is accepted, and gives the reason.
 */
import type { AcceptedInfo } from './types';
import { describeViolationKind } from './violation-kinds';

export function describeAccepted(accepted: AcceptedInfo): {
  title: string;
  finding: string;
  reason: string;
} {
  return {
    title: `Accepted: ${describeViolationKind(accepted.finding.kind).label}`,
    finding: accepted.finding.message,
    reason: `because ${accepted.reason}`,
  };
}
