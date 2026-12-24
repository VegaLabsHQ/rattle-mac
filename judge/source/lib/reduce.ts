/* Makes the cases that differ small. Each step tries many smaller forms of all cases at once, since they all fit into one program. */
import { inParallel } from '../../../chain/lib/measure.ts';
import { closedRange, depthsOf, splitStatements } from '../blank.ts';
import { differenceOf, type Group, type Hunk, shapeOf } from './compare.ts';
import { type Builds, RUST_LEVELS } from './compilers.ts';
import { readProgram, startOf } from './program.ts';
import { pruneAndBuild } from './prune.ts';
import { runAll, type Way, WAYS } from './runs.ts';
import type { Tools } from './tools.ts';

/** A hunk of a case, which its smaller forms have to show too. */
export interface Goal {
  readonly group: Group;
  readonly hunk: Hunk;
  /** The lines of the case, with those of its modules */
  readonly lines: readonly string[];
  /** Whether the interpreter can run it */
  readonly isInterpreted: boolean;
}

/** One smaller form. */
interface Form {
  readonly goal: Goal;
  readonly lines: readonly string[];
}

/** The most cases in one program. */
const MOST_FORMS = 400;

/** How often all lines of a case are tried. Each time but the last at least one goes. */
const MOST_STEPS = 40;

/** The ways to build that tell whether a difference of a group is still there. */
const WAYS_OF: Readonly<Record<Group, readonly Way[]>> = {
  ours: ['O1', 'O3', 'interpret'],
  'rustc-levels': RUST_LEVELS,
  unsettled: RUST_LEVELS,
  undefined: ['O1', 'interpret'],
  'front-end': ['rustc-O0', 'O1'],
};

/** Gives a case another number, in all names that have it. */
function renumber(lines: readonly string[], id: number): string[] {
  const own = lines.map(startOf).find((start) => start !== undefined)?.id;
  if (own === undefined) throw new Error('a case starts with one of its modules');
  return lines.map((line) => line.replace(new RegExp(`\\b(part|case|exported|foreign|f)${own}\\b`, 'g'), `$1${id}`));
}

/** Forms that are run in the same ways. */
interface Batch {
  readonly forms: readonly Form[];
  readonly ways: readonly Way[];
}

/** Builds the program of some forms, runs it and says which of them still show their hunk. */
async function stillShow(builds: Builds, tools: Tools, { forms, ways }: Batch): Promise<boolean[]> {
  const whole = readProgram(forms.flatMap(({ lines }, index) => renumber(lines, index + 1)).join('\n'));
  const { program, programs } = await pruneAndBuild(builds, whole, 'cases', ways);
  const ids = program.cases.map(({ id }) => id);
  const shown = forms.map(() => false);
  if (ids.length === 0) return shown;
  const all = await runAll(builds, tools, programs, ids, ways.includes('interpret'));
  for (const id of ids) {
    const goal = forms[id - 1]?.goal;
    const difference = differenceOf(new Map([...all].flatMap(([way, runs]) => {
      const run = runs.get(id);
      return run === undefined ? [] : [[way, run] as const];
    })));
    shown[id - 1] = goal !== undefined && difference?.group === goal.group && difference.hunks.some((hunk) => shapeOf(hunk) === shapeOf(goal.hunk));
  }
  return shown;
}

/** A part of a case that may go: some lines, by their positions. */
type Removal = readonly number[];

function without(lines: readonly string[], removals: readonly Removal[]): string[] {
  const gone = new Set(removals.flat());
  return lines.map((line, at) => (gone.has(at) ? '' : line));
}

/** All parts of a case that may go, the largest first: what is between two brackets with the lines of these, and those lines alone. */
export function removalsOf(lines: readonly string[]): Removal[] {
  const depths = depthsOf(lines);
  const found = new Map<string, Removal>();
  const add = (removal: Removal): void => {
    if (removal.some((at) => lines[at]?.trim() !== '')) found.set(removal.join(','), removal);
  };
  let first = 0;
  for (const [at, line] of lines.entries()) {
    // The brackets of a module stay.
    if (startOf(line) !== undefined) first = at + 1;
    else if (line.trim() === '') continue;
    const next = lines.findIndex((other, index) => index > at && startOf(other) !== undefined);
    const range = closedRange(depths, at, { first, last: (next === -1 ? lines.length : next) - 1 });
    // Without the function that runs the case, there is nothing to run.
    if (range === undefined || lines.slice(range.first, range.last + 1).some((one) => /^ *pub fn run\(\)/.test(one))) continue;
    add(Array.from({ length: range.last - range.first + 1 }, (_, index) => range.first + index));
    if (range.last > range.first) add([range.first, range.last]);
  }
  return [...found.values()].toSorted((a, b) => b.length - a.length);
}

/** Runs forms in programs that aren't too large, in all folders at once, and gives which of them still show their hunk, by the goal. */
async function tryForms(folders: readonly Builds[], tools: Tools, forms: readonly Form[], waysOf: (goal: Goal) => readonly Way[] = ({ group }) => WAYS_OF[group]): Promise<Map<Goal, boolean[]>> {
  const shown = new Map<Form, boolean>();
  const batches = [...Map.groupBy(forms, ({ goal }) => waysOf(goal).join(' ')).values()].flatMap((own) =>
    Array.from({ length: Math.ceil(own.length / MOST_FORMS) }, (_, index): Batch => {
      const some = own.slice(index * MOST_FORMS, (index + 1) * MOST_FORMS);
      return { forms: some, ways: some[0] === undefined ? [] : waysOf(some[0].goal) };
    }),
  );
  const queue = batches.values();
  await inParallel(folders, folders.length, async (builds) => {
    // They share the queue, so each batch goes to one of them.
    for (const batch of queue) {
      const results = await stillShow(builds, tools, batch);
      for (const [index, form] of batch.forms.entries()) shown.set(form, results[index] ?? false);
    }
  });
  const byGoal = Map.groupBy(forms, ({ goal }) => goal);
  return new Map([...byGoal].map(([goal, own]) => [goal, own.map((form) => shown.get(form) ?? false)]));
}

/** Makes cases as small as they get while each still shows its hunk. Gives their lines, or nothing for one that doesn't show it again.
 * Each of the folders is for a program that is built at the same time as the others. */
export async function reduce(folders: readonly Builds[], tools: Tools, goals: readonly Goal[]): Promise<Map<Goal, readonly string[]>> {
  const smallest = new Map(goals.map((goal) => [goal, splitStatements(goal.lines)] as const));
  const linesFor = (goal: Goal): readonly string[] => smallest.get(goal) ?? goal.lines;
  const first = await tryForms(folders, tools, goals.map((goal) => ({ goal, lines: linesFor(goal) })));
  for (const goal of goals) if (first.get(goal)?.[0] !== true) smallest.delete(goal);
  let left = [...smallest.keys()];
  for (let step = 0; left.length > 0 && step < MOST_STEPS; step += 1) {
    const removals = new Map(left.map((goal) => [goal, removalsOf(linesFor(goal))] as const));
    const single = await tryForms(folders, tools, left.flatMap((goal) => (removals.get(goal) ?? []).map((removal) => ({ goal, lines: without(linesFor(goal), [removal]) }))));
    // Those that can each go alone may not all go at once. So this tries the first of them, the first two and so on.
    const alone = new Map(left.map((goal) => [goal, (removals.get(goal) ?? []).filter((_, index) => single.get(goal)?.[index] === true)] as const));
    left = left.filter((goal) => (alone.get(goal)?.length ?? 0) > 0);
    const together = await tryForms(folders, tools, left.flatMap((goal) => (alone.get(goal) ?? []).map((_, index, all) => ({ goal, lines: without(linesFor(goal), all.slice(0, index + 1)) }))));
    for (const goal of left) {
      const most = (together.get(goal) ?? []).lastIndexOf(true);
      smallest.set(goal, without(linesFor(goal), (alone.get(goal) ?? []).slice(0, most + 1)).filter((line) => line.trim() !== ''));
    }
    console.log(`making ${goals.length} cases smaller: step ${step + 1}, ${left.length} still get smaller`);
  }
  // The steps ran them only in the ways that show the hunk. In the others, a small form may show that something else is wrong too.
  const last = await tryForms(folders, tools, [...smallest].map(([goal, lines]) => ({ goal, lines })), ({ isInterpreted }) => WAYS.filter((way) => way !== 'interpret' || isInterpreted));
  for (const goal of goals) if (last.get(goal)?.[0] === false) smallest.delete(goal);
  return smallest;
}
