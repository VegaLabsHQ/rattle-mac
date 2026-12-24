/* Judges the translator, the runtime and clang with the programs of the official tests of code generators, on ARM64.
 * usage: node judge/vectors/run.ts --programs vectors|all|TEST [--planted] [--levels LIST] [--jobs COUNT]
 *          judges the 26 programs of the test `codegen/optimizing/tests/vectors`, those of all tests and `alignment.rs`, or those of a
 *          test that is named by its folder below the official `compiler/backend`. Only the last judges a program with an open defect
 *        node judge/vectors/run.ts --count
 *          compares the executables that the official source has expectations for with those that are judged or don't apply
 *        node judge/vectors/run.ts --write | --pin
 *          builds the tests and has them write their programs again, and compares those with `programs.json`, or changes that
 *        node judge/vectors/run.ts --planted
 *          puts faults into copies of the translator, one after the other, and sees whether the programs show them. With `--programs`,
 *          it does this after those are judged
 * The levels are `O1`, `O3` and `llvm-O3`, and all of them without `--levels`. The last line of the output is the result, which
 * `judge/run.ts` reads. */
import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { availableParallelism } from 'node:os';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { crateSources } from '../../chain/crates.ts';
import { readLedger } from '../lib/ledger.ts';
import { failure, giveOutcome, type Outcome } from '../lib/result.ts';
import { REPOSITORY } from '../lib/steps.ts';
import { buildFaulty } from '../mir/lib/planted.ts';
import { type Way, WAYS } from '../mir/lib/programs.ts';
import { ALIGNMENT, judgeAlignment } from './lib/alignment.ts';
import { checkCounts, NEED_TAIL_CALLS, readNotApplicable, readOpen, waysFor } from './lib/counts.ts';
import { countFunctions, type Executable, groupPrograms, judgeGroups, outcomeOf } from './lib/judge.ts';
import { PLANTED } from './lib/planted.ts';
import { countExecutables, executableId, findTests, type OfficialTest } from './lib/tests.ts';
import { comparePrograms, findStored, type Programs, readPinned, sourcesHash, writeAll, writePinned } from './lib/written.ts';

const USAGE = 'usage: node judge/vectors/run.ts --programs vectors|all|TEST [--planted] [--levels O1,O3,llvm-O3] [--jobs COUNT] | --count | --write | --pin | --planted';

/** The test with the most vector operations, which has a name of its own. */
const VECTORS = 'codegen/optimizing/tests/vectors';

const WORK = join(REPOSITORY, 'build/vectors');

function parseWays(text: string): Way[] {
  return text.split(',').map((name) => {
    const way = WAYS.find((it) => it === name);
    if (way === undefined) throw new Error(USAGE);
    return way;
  });
}

/** Does something in a new folder, and removes that. */
async function inWork<Result>(action: (folder: string) => Promise<Result>): Promise<Result> {
  mkdirSync(WORK, { recursive: true });
  const folder = mkdtempSync(join(WORK, 'run-'));
  try {
    return await action(folder);
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

/** Gives the hashes in `programs.json`, once each program is kept on this computer. If one isn't, all tests are built and run. */
async function ensurePrograms(tests: readonly OfficialTest[], rattle: string, jobs: number): Promise<Programs> {
  const { sources, programs } = readPinned();
  if (sources !== sourcesHash()) throw new Error('programs.json is for other patches or another official source. Run: node judge/vectors/run.ts --pin');
  const missing = [...programs.values()].filter((hash) => findStored(hash) === undefined).length;
  if (missing === 0) return programs;
  console.log(`${missing} programs aren't kept on this computer. The official tests are built to write them again, which takes minutes`);
  const differences = comparePrograms(programs, await writeAll(tests, rattle, join(WORK, 'writers'), jobs));
  // A program that was compiled wrongly may write something else, and so may one of a patch that has changed.
  if (differences.length > 0) throw new Error(`the tests write other programs than those of programs.json: ${differences.join(', ')}`);
  return programs;
}

/** The path of a program that has to be kept here. */
function storedPath(programs: Programs, id: string): string {
  const hash = programs.get(id);
  const file = hash === undefined ? undefined : findStored(hash);
  if (file === undefined) throw new Error(`there is no MIR for ${id}. Run: node judge/vectors/run.ts --write`);
  return file;
}

/** The executables of some tests that have a program, each with the ways in which it is judged. */
function executablesOf(tests: readonly OfficialTest[], programs: Programs, waysOf: (id: string) => readonly Way[]): Executable[] {
  return tests.flatMap((test) =>
    test.expected.flatMap((expected) => {
      const id = executableId(test, expected.name);
      const own = notApplicable.has(id) ? [] : waysOf(id);
      return own.length === 0 ? [] : [{ id, expected, mir: storedPath(programs, id), ways: own }];
    }),
  );
}

/** Judges the programs of some tests, or of all and `alignment.rs`. */
async function judgeTests(wanted: string): Promise<Outcome> {
  const isAll = wanted === 'all';
  const some = isAll ? tests : tests.filter(({ id }) => id === wanted);
  if (some.length === 0) throw new Error(`the official source has no test ${wanted}`);
  const programs = await ensurePrograms(tests, rattle, jobs);
  const listed = checkCounts(tests, programs, notApplicable, open);
  if (listed.result !== 'pass') return listed;
  const passedOver = isAll ? open : new Map();
  for (const [id, { number, ways: own }] of passedOver) console.log(`${id} isn't judged as ${own.join(', ')}, since judge/ledger/${number}.json is open`);
  const waysOf = (id: string): readonly Way[] => waysFor(id, ways, passedOver);
  for (const id of NEED_TAIL_CALLS) if (some.some((test) => id.startsWith(`${test.id}/`))) console.log(`${id} is only judged as ${waysOf(id).join(', ') || 'nothing'}, since it needs calls that take the place of their callers`);
  const executables = executablesOf(some, programs, waysOf);
  const groups = groupPrograms(executables);
  if (groups.length === 0) return { result: 'not-run', reason: `no program of ${wanted} can be judged in these ways`, counts: {} };
  return inWork(async (work) => {
    const { judged, wrong } = await judgeGroups(groups, { jobs, work });
    const all = isAll ? [...wrong, ...(await judgeAlignment(storedPath(programs, ALIGNMENT), { ways, jobs, work }))] : wrong;
    return outcomeOf(all, {
      executables: executables.length,
      programs: groups.length,
      builds: judged.length,
      functions: groups.reduce((sum, { mir }) => sum + countFunctions(mir), 0),
      ...(isAll && { 'open defects': open.size }),
      wrong: new Set(all.map(({ id }) => id)).size,
    });
  });
}

/** Puts faults into copies of the translator, one after the other, and sees whether the programs show them. */
async function judgePlanted(): Promise<Outcome> {
  const programs = await ensurePrograms(tests, rattle, jobs);
  const executables = executablesOf(tests, programs, () => ['O1']);
  const missed: string[] = [];
  for (const { fault, program } of PLANTED) {
    const wrong = await inWork(async (work) => {
      const request = { jobs, work, translate: buildFaulty(fault) };
      if (program === ALIGNMENT) return judgeAlignment(storedPath(programs, ALIGNMENT), { ...request, ways: ['O1'] });
      return (await judgeGroups(groupPrograms(executables.filter(({ id }) => id === program)), request)).wrong;
    });
    for (const { id, what } of wrong) console.log(`${fault.name}: ${id} is ${what}`);
    // One that isn't translated or compiled at all shows nothing of what the programs find.
    if (!wrong.some(({ what }) => what.startsWith('wrong: '))) missed.push(`${program} doesn't show the fault ${fault.name}`);
  }
  const counts = { faults: PLANTED.length, shown: PLANTED.length - missed.length };
  return missed.length === 0 ? { result: 'pass', counts } : { ...failure(missed.join('. ')), counts };
}

/** Has the tests write all programs, and pins their hashes or compares them with those that are pinned. */
async function writePrograms(pins: boolean): Promise<Outcome> {
  const sources = sourcesHash();
  const programs = await writeAll(tests, rattle, join(WORK, 'writers'), jobs);
  if (sourcesHash() !== sources) throw new Error('a patch or alignment.rs changed while the tests were built. Run this again');
  if (pins) writePinned({ sources, programs });
  const differences = comparePrograms(readPinned().programs, programs);
  for (const line of differences) console.log(`problem: ${line}`);
  const counts = { executables: countExecutables(tests), written: programs.size, different: differences.length };
  return differences.length === 0 ? { result: 'pass', counts } : { ...failure(`${differences.length} programs differ, the first: ${differences[0]}`), counts };
}

const flag = { type: 'boolean', default: false } as const;
const text = { type: 'string' } as const;
const { values } = parseArgs({ options: { programs: text, levels: { ...text, default: WAYS.join(',') }, jobs: text, count: flag, write: flag, pin: flag, planted: flag } });
const ways = parseWays(values.levels);
const jobs = Number(values.jobs ?? Math.min(9, availableParallelism()));
if (!Number.isInteger(jobs) || jobs < 1) throw new Error(USAGE);

const { rattle } = crateSources();
const tests = findTests(rattle);
const notApplicable = readNotApplicable();
const open = readOpen(readLedger(REPOSITORY));

if (values.programs !== undefined) {
  const outcome = await judgeTests(values.programs === 'vectors' ? VECTORS : values.programs);
  const planted = values.planted && outcome.result === 'pass' ? await judgePlanted() : undefined;
  giveOutcome(planted === undefined ? outcome : { ...planted, counts: { ...outcome.counts, ...planted.counts } });
} else if (values.count) giveOutcome(checkCounts(tests, readPinned().programs, notApplicable, open));
else if (values.write || values.pin) giveOutcome(await writePrograms(values.pin));
else if (values.planted) giveOutcome(await judgePlanted());
else throw new Error(USAGE);
