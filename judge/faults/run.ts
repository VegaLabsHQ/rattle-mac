/* Judges the judge: plants faults into the translator and the runtime, one at a time, and sees which item finds each.
 * usage: node judge/faults/run.ts --count COUNT
 *          judges the first faults of `list.json`, here and now. The same command goes on where it was
 *        node judge/faults/run.ts --background
 *          starts a run of days that judges all of them. It goes on after this has ended
 *        node judge/faults/run.ts --status|--read|--resume
 *          says how far the last run is, gives its result, or starts it again after something has ended it
 *        node judge/faults/run.ts --read --of-now
 *          does the same, but the run must have judged what is here now
 *        node judge/faults/run.ts --list ID
 *          shows a fault, and what the last run knows of it
 * All of them judge a copy of the commit that is here now, in a folder of `~/.cache/vega/faults/`. The last line of the output of `--count`
 * and `--read` is the result, which `judge/run.ts` reads. */
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { runText } from '../../chain/lib/run.ts';
import { type Background, backgroundOf, newestBackground, prepareBackground, recordOf, runInFolder, runnerOf, startBackground } from '../lib/background.ts';
import { readItems } from '../lib/items.ts';
import { readObject } from '../lib/json.ts';
import { endedBatches, runBatches, whyPaused } from '../lib/machine.ts';
import { keepTools } from '../mir/lib/tools.ts';
import { type Counts, giveOutcome, type Outcome } from '../lib/result.ts';
import { REPOSITORY } from '../lib/steps.ts';
import { buildToolchain } from '../lib/toolchain.ts';
import { ladder, rungsFor } from './ladder.ts';
import { checkClimb, type Climb, Place } from './place.ts';
import { type Fault, KINDS, readFaults } from './plant.ts';

const USAGE = 'usage: node judge/faults/run.ts --count COUNT | --background | --status | --read [--of-now] | --resume | --list ID';

/** The name of the folder below `~/.cache/vega` that has the runs. */
const KIND = 'faults';

/** The most memory that a fault takes with all that it runs, in bytes. Only one runs at a time. */
const FAULT_BYTES = 6e9;
/** The most seconds that a fault takes if nothing finds it, and each rung is slow. */
const FAULT_SECONDS = 10 * 3600;

/** How many of a hundred faults have to be found. */
const ENOUGH = 95;

/** What is known of a fault. */
export interface Judged {
  readonly id: string;
  /** Each rung that ran, in this order. Only the last one can have found it */
  readonly climbs: readonly Climb[];
  /** The rungs that said nothing, since they didn't pass without the fault either */
  readonly unsure: readonly string[];
}

/** The rung that found a fault, or nothing if none did. */
export function finder({ climbs }: Judged): Climb | undefined {
  const last = climbs.at(-1);
  return last === undefined || last.end === 'pass' ? undefined : last;
}

function fileFor(folder: string, id: string): string {
  return join(folder, 'results', `${id}.json`);
}

/** Reads what is known of the faults of a run that have ended. */
export function readResults(folder: string, faults: readonly Fault[]): Map<string, Judged> {
  const results = new Map<string, Judged>();
  for (const { id } of faults.filter((fault) => existsSync(fileFor(folder, fault.id)))) {
    const { climbs, unsure } = readObject(fileFor(folder, id));
    if (!Array.isArray(climbs) || !Array.isArray(unsure) || !unsure.every((name) => typeof name === 'string')) throw new Error(`${fileFor(folder, id)} is no result`);
    results.set(id, { id, climbs: climbs.map(checkClimb), unsure });
  }
  return results;
}

/** Plants a fault and climbs until a rung finds it. */
async function judgeFault(folder: string, fault: Fault): Promise<Outcome> {
  const place = new Place(folder);
  await place.prepare();
  const [climbs, unsure]: [Climb[], string[]] = [[], []];
  place.plant(fault);
  console.log(`${fault.id}: ${fault.file}:${fault.line}\n  - ${fault.before.trim()}\n  + ${fault.after.trim()}`);
  for (const rung of rungsFor(fault.file, ladder())) {
    const climb = await place.climb(rung, fault);
    if (climb === undefined) unsure.push(rung.name);
    else {
      climbs.push(climb);
      console.log(`${rung.name}: ${climb.end} after ${climb.seconds} s ${climb.what}`);
      if (climb.end !== 'pass') break;
    }
  }
  const judged: Judged = { id: fault.id, climbs, unsure };
  mkdirSync(join(folder, 'results'), { recursive: true });
  const partial = `${fileFor(folder, fault.id)}.partial`;
  writeFileSync(partial, `${JSON.stringify(judged, null, 2)}\n`);
  renameSync(partial, fileFor(folder, fault.id));
  return { result: 'pass', counts: { faults: 1, found: finder(judged) === undefined ? 0 : 1 } };
}

/** The batch that runs all rungs without a fault, before any fault is judged. */
const CHECK = 'check';

/** Judges some faults in the folder of a run, one after the other, and records those that have ended. */
function judgeAll(folder: string, faults: readonly Fault[], commit: string): Promise<Outcome> {
  return runInFolder(folder, async () => {
    new Place(folder).forgetProblem();
    const batch = (id: string, ...args: string[]) => ({ id, command: [process.execPath, join(import.meta.dirname, 'run.ts'), ...args, '--record', folder] });
    const run = { name: `faults of ${commit.slice(0, 12)}`, key: commit, record: recordOf(folder), bytes: FAULT_BYTES, seconds: FAULT_SECONDS, cwd: REPOSITORY };
    const check = batch(CHECK, '--check');
    const { result } = await runBatches({ ...run, batches: [check] });
    // Without this, each fault would start only to say the same.
    if (result === 'pass') await runBatches({ ...run, batches: [check, ...faults.map(({ id }) => batch(id, '--fault', id))] });
    return resultOf(folder, faults);
  });
}

/** What came out for some faults: a pass if all have ended and enough of them were found. */
export function resultOf(folder: string, faults: readonly Fault[]): Outcome {
  const results = readResults(folder, faults);
  const found = [...results.values()].filter((judged) => finder(judged) !== undefined).length;
  const counts: Counts = { faults: results.size, found };
  const problem = new Place(folder).problem();
  const left = faults.length - results.size;
  if (left > 0) return { result: 'fail', reason: `${left} of ${faults.length} faults are left${problem === undefined ? '' : `, since ${problem}`}`, counts };
  if (found * 100 < faults.length * ENOUGH) return { result: 'fail', reason: `the judge found ${found} of ${faults.length} faults, and it has to find ${Math.ceil(faults.length * ENOUGH / 100)}`, counts };
  return { result: 'pass', counts };
}

/** Says what was found, a line for each kind, for each rung that found something, and for each fault that nothing found. */
export function describeResults(results: ReadonlyMap<string, Judged>, faults: readonly Fault[]): string[] {
  const ended = faults.flatMap((fault) => {
    const judged = results.get(fault.id);
    return judged === undefined ? [] : [{ fault, by: finder(judged)?.rung, unsure: judged.unsure }];
  });
  const count = (all: readonly unknown[]): string => String(all.length).padStart(4);
  const kinds = KINDS.map((kind) => {
    const own = ended.filter(({ fault }) => fault.kind === kind);
    return `${kind.padEnd(18)}${count(own)} ended${count(own.filter(({ by }) => by !== undefined))} found`;
  });
  const rungs = [...new Set(ladder().map(({ name }) => name))].map((name) => ({ name, own: ended.filter(({ by }) => by === name) }));
  const survivors = ended.filter(({ by }) => by === undefined);
  return [
    ...kinds,
    '',
    ...rungs.filter(({ own }) => own.length > 0).map(({ name, own }) => `${name.padEnd(18)}${count(own)} found first`),
    '',
    ...survivors.map(({ fault: { id, file, line, before, after } }) => `${id} was not found: ${file}:${line}\n  - ${before.trim()}\n  + ${after.trim()}`),
    ...ended.filter(({ unsure }) => unsure.length > 0).map(({ fault, unsure }) => `${fault.id}: these didn't pass without the fault either: ${unsure.join(', ')}`),
  ];
}

function hours(seconds: number): string {
  return seconds < 5400 ? `${Math.round(seconds / 60)} minutes` : `${(seconds / 3600).toFixed(1)} hours`;
}

/** Says how far a run is. */
function describeRun(background: Background, faults: readonly Fault[]): string[] {
  const { folder, commit, started } = background;
  const [results, runner, problem] = [readResults(folder, faults), runnerOf(background), new Place(folder).problem()];
  const spent = [...endedBatches(recordOf(folder))].filter(([id]) => id !== CHECK).reduce((sum, [, { seconds }]) => sum + seconds, 0);
  const [rungs, checked] = [ladder(), new Place(folder).checked(ladder())];
  const left = faults.length - results.size;
  const state = runner === undefined ? 'nobody runs it now. To go on: node judge/faults/run.ts --resume' : `it is running: ${runner}`;
  return [
    `commit ${commit}, started ${new Date(started).toLocaleString('sv')}`,
    `folder: ${folder}`,
    left === 0 ? 'all have ended' : state,
    ...(problem === undefined ? [] : [`it can't go on: ${problem}`]),
    ...(runner !== undefined && whyPaused() !== undefined ? [String(whyPaused())] : []),
    ...(checked.length < rungs.length ? [`${checked.length} of ${rungs.length} rungs have passed without a fault`] : []),
    `${results.size} of ${faults.length} faults have ended after ${hours(spent)}`,
    ...(results.size === 0 || left === 0 ? [] : [`the other ${left} take about ${hours(spent / results.size * left)} more`]),
    '',
    ...describeResults(results, faults),
  ];
}

function commitOfNow(): string {
  return runText('git', ['-C', REPOSITORY, 'rev-parse', 'HEAD']);
}

/** Gives the run of the commit that is here now, which is made if there is none. */
function runOfNow(): Background {
  return backgroundOf(KIND, commitOfNow()) ?? prepareBackground(KIND, REPOSITORY, ['judge/faults/run.ts']);
}

/** Gives the files that are no longer what they were in a commit, of those that decide what is found. */
export function changedSince(commit: string, inputs: readonly string[], repository: string = REPOSITORY): string[] {
  return runText('git', ['-C', repository, 'diff', '--name-only', commit, '--', ...inputs, ':!*.md']).split('\n').filter((file) => file !== '');
}

/** Judges the first faults in the copy of this commit, and waits for the end. */
async function judgeFirst(count: number): Promise<void> {
  const { folder } = runOfNow();
  const temporary = join(folder, 'tmp-run');
  mkdirSync(temporary, { recursive: true });
  console.log(`it runs in ${folder}`);
  const child = spawn(process.execPath, ['judge/faults/run.ts', '--count', String(count), '--record', folder], { cwd: join(folder, 'tree'), env: { ...process.env, TMPDIR: temporary }, stdio: ['ignore', 'inherit', 'inherit'] });
  const [status]: unknown[] = await once(child, 'exit');
  process.exitCode = status === 0 ? 0 : 1;
}

async function main(): Promise<void> {
  const flag = { type: 'boolean', default: false } as const;
  const text = { type: 'string' } as const;
  const { values } = parseArgs({ options: { count: text, background: flag, status: flag, read: flag, resume: flag, 'of-now': flag, list: text, fault: text, record: text, build: flag, check: flag } });
  const all = readFaults();
  const count = Number(values.count ?? all.length);
  if (!Number.isInteger(count) || count < 1 || count > all.length) throw new Error(USAGE);
  const faults = all.slice(0, count);

  if (values.build) {
    await buildToolchain();
    await keepTools();
  } else if (values.check) {
    if (values.record === undefined) throw new Error(USAGE);
    const place = new Place(resolve(values.record));
    await place.prepare();
    await place.checkRungs(ladder());
    giveOutcome({ result: 'pass', counts: { rungs: ladder().length } });
  } else if (values.fault !== undefined) {
    const fault = all.find(({ id }) => id === values.fault);
    if (fault === undefined || values.record === undefined) throw new Error(USAGE);
    giveOutcome(await judgeFault(resolve(values.record), fault));
  } else if (values.record !== undefined) {
    const folder = resolve(values.record);
    const outcome = await judgeAll(folder, faults, commitOfNow());
    console.log(describeResults(readResults(folder, faults), faults).join('\n'));
    giveOutcome(outcome);
  } else if (values.count !== undefined) await judgeFirst(count);
  else if (values.background) {
    const run = runOfNow();
    await startBackground(run);
    console.log(`it runs in ${run.folder}. To see how far it is: node judge/faults/run.ts --status`);
  } else if (values.resume) await startBackground(newestBackground(KIND));
  else if (values.status) console.log(describeRun(newestBackground(KIND), all).join('\n'));
  else if (values.read) {
    // Another run may have started since that of this commit.
    const { folder, commit } = backgroundOf(KIND, commitOfNow()) ?? newestBackground(KIND);
    const planted = readFaults(join(folder, 'tree/judge/faults/list.json'));
    console.log(describeResults(readResults(folder, planted), planted).join('\n'));
    const { inputs } = readItems(REPOSITORY).find(({ id }) => id === KIND) ?? { inputs: [] };
    const changed = changedSince(commit, inputs);
    console.log(`\nThis is of the commit ${commit}. Since then ${changed.length} files have changed that may matter`);
    giveOutcome(values['of-now'] && changed.length > 0 ? { result: 'fail', reason: `the last run judged the commit ${commit}, and ${changed.length} files have changed since, such as ${changed[0]}. Start another: node judge/faults/run.ts --background`, counts: {} } : resultOf(folder, planted));
  } else if (values.list !== undefined) {
    const { folder } = newestBackground(KIND);
    const [fault, file] = [all.find(({ id }) => id === values.list), fileFor(folder, values.list)];
    if (fault === undefined) throw new Error(`there is no fault ${values.list}`);
    console.log(`${fault.file}:${fault.line}\n- ${fault.before}\n+ ${fault.after}\n${existsSync(file) ? readFileSync(file, 'utf8') : 'It has not ended yet.'}`);
  } else throw new Error(USAGE);
}

if (import.meta.main) await main();
