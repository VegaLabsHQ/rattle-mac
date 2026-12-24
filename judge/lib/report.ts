/* What the judge shows of the items that it ran. */
import type { Tier } from './items.ts';
import type { Usage } from './process.ts';
import type { Outcome } from './result.ts';

/** How an item ended. */
export interface Row {
  readonly id: string;
  readonly outcome: Outcome;
  /** Whether this is the pass of an earlier run with the same inputs. */
  readonly isStored: boolean;
  /** The time that it took when it ran. */
  readonly seconds: number;
  readonly usage: Usage | null;
}

/** How long the items of a tier may take together, in seconds. */
const BUDGETS: Readonly<Partial<Record<Tier, number>>> = { quick: 5 * 60, change: 25 * 60 };
/** How many items are named when they take longer. */
const NAMED_ITEMS = 3;

function clock(seconds: number): string {
  const whole = Math.round(seconds);
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, '0')}`;
}

/** Writes a row for a reader. The names are as wide as the longest. */
export function describeRow({ id, outcome, isStored, seconds, usage }: Row, width: number): string {
  const result = isStored ? `${outcome.result} (stored)` : outcome.result;
  const counts = Object.entries(outcome.counts).map(([name, count]) => `${name} ${count}`);
  const detail = [...(outcome.result === 'pass' ? [] : [outcome.reason]), ...counts].join(', ');
  return `${id.padEnd(width)}  ${result.padEnd(13)}  ${clock(seconds).padStart(6)}  CPU ${(usage === null ? '?' : clock(usage.cpuSeconds)).padStart(6)}  ${detail}`;
}

/** Names the items to look at if a tier took longer than it should. No item gets smaller for that. */
export function describeBudget(tier: Tier, rows: readonly Row[]): string[] {
  const ran = rows.filter(({ isStored }) => !isStored).toSorted((a, b) => b.seconds - a.seconds);
  const total = ran.reduce((sum, { seconds }) => sum + seconds, 0);
  const budget = BUDGETS[tier];
  if (budget === undefined || total <= budget) return [];
  const longest = ran.slice(0, NAMED_ITEMS).map(({ id, seconds }) => `${id} ${clock(seconds)}`);
  return [`the items took ${clock(total)}, and those of ${tier} should take less than ${clock(budget)}. The longest: ${longest.join(', ')}`];
}
