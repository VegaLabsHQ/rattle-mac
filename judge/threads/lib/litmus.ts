/* Runs the programs of `src/litmus.rs`: first the controls, which have to go wrong, and then those that may not. */
import { writeFileSync } from 'node:fs';
import { availableParallelism } from 'node:os';
import { join } from 'node:path';
import { addCounts, type Allowed, canShow, expectedNames, type Outcomes, readOutcomes, REORDERED, type Tally, tallyOf } from './outcomes.ts';
import { capture, WORK } from './programs.ts';

/** How many forbidden outcomes of a control say well enough how often one comes. From one or two, nobody could tell how often the real program
 * has to run. */
const SETTLED = 5;

/** How many forbidden outcomes the real program would have had, if it went wrong as often as its control. Then none at all comes by
 * chance in less than one of a hundred programs. */
export const EXPECTED = 5;

/** ARM orders all accesses of a thread to one address, also those that ask for nothing. */
const ORDERED_BY_ARM = ['read-coherence', 'write-coherence'];

/** How long one run of a program is, in seconds. After each, the programs that need more get more. */
const STRETCH = 20;

/** The programs of a control that went wrong, and those that ran. */
export type Tallies = ReadonlyMap<string, Tally>;

/** Which control showed that a test can see an access in the wrong order, and how often it did. */
export interface Control {
  readonly kind: 'weak' | 'swapped';
  readonly tally: Tally;
}

/** Runs the programs that have a weight on all cores. */
async function runFor(program: string, seconds: number, weights: ReadonlyMap<string, number>): Promise<Outcomes> {
  const file = `${program}-weights.txt`;
  writeFileSync(file, [...weights].map(([name, weight]) => `${name} ${weight}\n`).join(''));
  // One thread is for noise. The programs of four threads are fewer, but only seldom do four run at the same time.
  const cores = availableParallelism() - 1;
  const quads = Math.max(1, Math.floor(cores / 7));
  const pairs = Math.max(1, Math.floor((cores - 4 * quads) / 2));
  const output = await capture(program, [...[Math.ceil(seconds), pairs, quads, 1].map(String), file]);
  return new Map([...readOutcomes(output)].filter(([name]) => weights.has(name)));
}

/** The names of all programs, which a run of no time prints. Throws if they aren't those that the interpreter was asked about. */
export async function programNames(program: string, allowed: Allowed): Promise<string[]> {
  const names = [...readOutcomes(await capture(program, ['0', '1', '1', '0'])).keys()];
  const expected = expectedNames(allowed);
  const missing = [...expected].filter((name) => !names.includes(name));
  const more = names.filter((name) => !expected.has(name));
  if (missing.length + more.length > 0) throw new Error(`${program} lacks ${missing.length} programs (${missing.slice(0, 3).join(', ')}) and has ${more.length} more (${more.slice(0, 3).join(', ')})`);
  return names;
}

const evenly = (names: readonly string[]): Map<string, number> => new Map(names.map((name) => [name, 1]));

const tallies = (allowed: Allowed, found: Outcomes, isControl: boolean): Map<string, Tally> => new Map([...found].map(([name, counts]) => [name, tallyOf(allowed, name, counts, isControl)]));

/** Runs a control until each program has gone wrong often enough, or until the time is over. */
export async function runControl(program: string, names: readonly string[], allowed: Allowed, minutes: number): Promise<Tallies> {
  const end = performance.now() + minutes * 60_000;
  let found: Outcomes = new Map();
  let left = [...names];
  while (left.length > 0 && performance.now() < end) {
    found = addCounts([found, await runFor(program, Math.min(STRETCH, (end - performance.now()) / 1000), evenly(left))]);
    const all = tallies(allowed, found, true);
    left = names.filter((name) => (all.get(name)?.forbidden ?? 0) < SETTLED);
    const none = names.filter((name) => (all.get(name)?.forbidden ?? 0) === 0);
    console.log(`${program}: ${names.length - left.length} of ${names.length} programs are settled, and ${none.length} never went wrong. ${Math.max(0, Math.round((end - performance.now()) / 1000))} s are left`);
  }
  return tallies(allowed, found, true);
}

/** Picks a program's control. The one without order is better, since the processor itself reorders its accesses. But it has to have gone wrong
 * often enough to say how often it does. */
export function pickControl(weak: Tally | undefined, swapped: Tally | undefined): Control | undefined {
  if (weak !== undefined && weak.forbidden >= SETTLED) return { kind: 'weak', tally: weak };
  return swapped !== undefined && swapped.forbidden > 0 ? { kind: 'swapped', tally: swapped } : undefined;
}

/** The controls of all programs that can show something. The first control is the same program without the order of its atomic
 * operations. Where that didn't go wrong often enough, the second one makes two accesses in the wrong order itself. */
export async function runControls({ weak, swapped }: { readonly weak: string; readonly swapped: string }, names: readonly string[], allowed: Allowed, minutes: number): Promise<Map<string, Control>> {
  const shown = names.filter((name) => canShow(allowed, name));
  const first = await runControl(weak, shown.filter((name) => !ORDERED_BY_ARM.some((shape) => name.startsWith(`${shape}/`))), allowed, minutes);
  const second = await runControl(swapped, shown.filter((name) => pickControl(first.get(name), undefined) === undefined), allowed, minutes);
  const controls = new Map<string, Control>();
  for (const name of shown) {
    const control = pickControl(first.get(name), second.get(name));
    if (control !== undefined) controls.set(name, control);
  }
  return controls;
}

/** How often a program has to run so that it would show what its control has shown. */
export function neededRuns({ tally }: Control): number {
  return Math.ceil((EXPECTED * tally.runs) / tally.forbidden);
}

/** Gives a program weight by the part of the runs that it still lacks. */
export function weightOf(runs: number, needed: number): number {
  return 1 + Math.round(9 * Math.max(0, 1 - runs / Math.max(1, needed)));
}

/** The weights of the next run of the real programs. Those that never ran come first, since a run may end before it has come to all. */
export function nextWeights(names: readonly string[], runs: (name: string) => number, needed: (name: string) => number): Map<string, number> {
  const left = names.filter((name) => runs(name) === 0);
  return left.length > 0 ? evenly(left) : new Map(names.map((name) => [name, weightOf(runs(name), needed(name))]));
}

/** Runs the real programs for a time. Those that have run too little for what their controls showed get more of it. Stops at the first
 * forbidden outcome, since no later one would tell more. */
export async function runReal(program: string, names: readonly string[], allowed: Allowed, controls: ReadonlyMap<string, Control>, minutes: number): Promise<{ readonly outcomes: Outcomes; readonly tallies: Tallies }> {
  const end = performance.now() + minutes * 60_000;
  const needs = new Map([...controls].map(([name, control]) => [name, neededRuns(control)]));
  const needed = (name: string): number => needs.get(name) ?? 0;
  const runs = (name: string): number => all.get(name)?.runs ?? 0;
  let outcomes: Outcomes = new Map();
  let all: Tallies = new Map();
  while (performance.now() < end) {
    const weights = nextWeights(names, runs, needed);
    outcomes = addCounts([outcomes, await runFor(program, Math.min(STRETCH, (end - performance.now()) / 1000), weights)]);
    all = tallies(allowed, outcomes, false);
    const short = names.filter((name) => runs(name) < Math.max(1, needed(name)));
    const wrong = [...all.values()].filter(({ forbidden }) => forbidden > 0).length;
    console.log(`${program}: ${wrong} of ${names.length} programs did what they may not, and ${short.length} have to run more. ${Math.max(0, Math.round((end - performance.now()) / 1000))} s are left`);
    if (wrong > 0) break;
  }
  return { outcomes, tallies: all };
}

/** What a shape came to with an order. */
interface Row {
  readonly shape: string;
  readonly order: string;
  programs: number;
  runs: number;
  weak: number;
  swapped: number;
  silent: number;
  free: number;
  /** How many ran as often as their controls ask for */
  enough: number;
  least: number;
}

/** Sums up the programs of each shape and order. */
export function sumUp(names: readonly string[], allowed: Allowed, controls: ReadonlyMap<string, Control>, real: Tallies): Row[] {
  const rows = new Map<string, Row>();
  for (const name of names) {
    const parts = name.split('/');
    const [shape = '', order = ''] = [parts[0], parts[3]];
    const row = rows.get(`${shape} ${order}`) ?? { shape, order, programs: 0, runs: 0, weak: 0, swapped: 0, silent: 0, free: 0, enough: 0, least: Number.POSITIVE_INFINITY };
    rows.set(`${shape} ${order}`, row);
    const [control, runs] = [controls.get(name), real.get(name)?.runs ?? 0];
    row.programs++;
    row.runs += runs;
    if (!canShow(allowed, name)) row.free++;
    else if (control === undefined) row.silent++;
    else {
      row[control.kind]++;
      if (runs >= neededRuns(control)) row.enough++;
      row.least = Math.min(row.least, (runs * control.tally.forbidden) / control.tally.runs);
    }
  }
  const order = Object.keys(REORDERED);
  return [...rows.values()].toSorted((one, other) => order.indexOf(one.shape) - order.indexOf(other.shape));
}

/** Says why a run doesn't show that the programs are right. With `isEach`, each program needs a control that went wrong, and enough runs for
 * how seldom that did. Without it, one such program for each shape and order is enough. */
export function problemsOf(names: readonly string[], allowed: Allowed, controls: ReadonlyMap<string, Control>, real: Tallies, isEach: boolean): string[] {
  const wrong = [...real].filter(([, { forbidden }]) => forbidden > 0).map(([name, tally]) => `${name} did what it may not ${tally.forbidden} times (${tally.outcomes.join(', ')})`);
  if (wrong.length > 0) return wrong;
  const list = (all: readonly string[]): string => `${all.slice(0, 5).join(', ')}${all.length > 5 ? ', ...' : ''}`;
  const problems: string[] = [];
  const never = names.filter((name) => (real.get(name)?.runs ?? 0) === 0);
  if (never.length > 0) problems.push(`${never.length} programs never ran: ${list(never)}`);
  const rows = sumUp(names, allowed, controls, real);
  const silent = rows.filter((row) => row.silent > 0 && (isEach || row.weak + row.swapped === 0)).map((row) => `${row.silent} of ${row.shape} ${row.order}`);
  if (silent.length > 0) problems.push(`no control went wrong, so these programs say nothing: ${silent.join(', ')}`);
  const short = isEach
    ? [...controls].filter(([name, control]) => (real.get(name)?.runs ?? 0) < neededRuns(control)).map(([name]) => name)
    : rows.filter((row) => row.weak + row.swapped > 0 && row.enough === 0).map((row) => `all of ${row.shape} ${row.order}`);
  if (short.length > 0) problems.push(`these ran too little for how seldom their controls went wrong: ${list(short)}`);
  return problems;
}

/** A table for a reader. */
export function tableOf(rows: readonly Row[]): string {
  const line = (cells: ReadonlyArray<string | number>): string => `| ${cells.join(' | ')} |`;
  const head = ['shape', 'order', 'programs', 'runs, million', 'control without order', 'control in the wrong order', 'no control showed it', 'any outcome is allowed', 'least expected'];
  const body = rows.map((row) => line([row.shape, row.order, row.programs, (row.runs / 1e6).toFixed(0), row.weak, row.swapped, row.silent, row.free, Number.isFinite(row.least) ? row.least.toFixed(1) : '-']));
  return [line(head), line(head.map(() => '---')), ...body].join('\n');
}

/** Writes all counts to a file, for whoever wants to know more than the table has. */
export function writeCounts(controls: ReadonlyMap<string, Control>, outcomes: Outcomes): string {
  const file = join(WORK, 'litmus-counts.json');
  const all = [...outcomes].map(([name, counts]) => [name, { real: Object.fromEntries(counts), control: controls.get(name) ?? null }]);
  writeFileSync(file, `${JSON.stringify(Object.fromEntries(all), null, 1)}\n`);
  return file;
}
