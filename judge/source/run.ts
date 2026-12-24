/* Compares our compiler with rustc on random programs of the official generator, and with the official interpreter.
 * usage: node judge/source/run.ts --programs COUNT --seed FIRST [--topics NAME,...] [--jobs COUNT] [--record FOLDER]
 *        node judge/source/run.ts --dialect [--jobs COUNT]
 * Each program has 100 cases and the seed after the one before, which also decides its topic. `--dialect` takes the official programs in
 * the dialect that rustc accepts. A program that was judged before with the same compiler isn't judged again. With `--record`, programs
 * run in batches that others can pause, and the folder keeps which have ended. The last line of the output is the result, which
 * `judge/run.ts` reads. It needs the toolchain of this worktree. */
import { existsSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { inParallel } from '../../chain/lib/measure.ts';
import { runText } from '../../chain/lib/run.ts';
import { sha256 } from '../../chain/lib/sha256.ts';
import { developmentVrc, runtimeObjects } from '../../chain/toolchain.ts';
import { recordOf, runInFolder } from '../lib/background.ts';
import { runBatches } from '../lib/machine.ts';
import { giveOutcome, type Outcome } from '../lib/result.ts';
import { REPOSITORY } from '../lib/steps.ts';
import { classifyAlone, type Entry, readEntries, type Reduced } from './classify.ts';
import { type Builds, rustc } from './lib/compilers.ts';
import { type DialectVerdict, judgeOfficial, officialPrograms } from './lib/dialect.ts';
import { checkEntries } from './lib/entries.ts';
import { judgeProgram, type Subject, TOPICS, type Topic, type Verdict, withBuilds } from './lib/judge.ts';
import { type Goal, reduce } from './lib/reduce.ts';
import { summarize, summarizeOfficial } from './lib/report.ts';
import { ensureTools, type Tools, WORK } from './lib/tools.ts';

const USAGE = 'usage: node judge/source/run.ts --programs COUNT --seed FIRST [--topics NAME,...] [--jobs COUNT] [--record FOLDER] | --dialect [--jobs COUNT]';

/** How many programs are judged at once. Each has up to four compilers at work, which take 1.5 GB together. */
const JOBS = 3;

/** The programs of one batch, the memory of all that it starts, in bytes, and the most seconds for it. */
const BATCH_PROGRAMS = 5;
const BATCH_BYTES = 2e9;
const BATCH_SECONDS = 4 * 3600;

const text = { type: 'string' } as const;
const { values } = parseArgs({ options: { programs: text, seed: text, topics: text, jobs: text, record: text, dialect: { type: 'boolean', default: false } } });

function readCount(name: string, given: string | undefined): number {
  const count = Number(given);
  if (given === undefined || !Number.isSafeInteger(count) || count < 1) throw new Error(`--${name} must be a number of 1 or more\n${USAGE}`);
  return count;
}

const jobs = values.jobs === undefined ? JOBS : readCount('jobs', values.jobs);

/** The topics that a seed picks from. */
const wanted: Topic[] = TOPICS.filter((topic) => values.topics === undefined || values.topics.split(',').includes(topic));

function subjectOf(seed: number): Subject {
  const topic = wanted[seed % wanted.length];
  if (topic === undefined) throw new Error(`there is no such topic\n${USAGE}`);
  return { topic, seed };
}

/** The files of `lib/` that decide nothing about what comes of a program. */
const NO_PART = ['dialect.ts', 'entries.ts', 'report.ts'];

/** The folder of what came of each program, for this compiler and this judge. What is known of differences is looked up anew each time. */
function verdictsFolder(tools: Tools, vrc: string): string {
  const own = import.meta.dirname;
  const sources = ['blank.ts', ...readdirSync(join(own, 'lib')).filter((file) => !NO_PART.includes(file)).map((file) => `lib/${file}`)];
  // The name of the folder with the tools stands for the parts in C and the program of the interpreter.
  const files = [vrc, tools.toolchain.rattle, ...runtimeObjects(tools.toolchain), join(own, '../lib/build.ts'), ...sources.map((file) => join(own, file))];
  return join(WORK, 'verdicts', hashOf(files, `${tools.end.object} ${rustc()}`));
}

/** A hash of some text and of what files have, which is short enough for a name. */
function hashOf(files: readonly string[], more = ''): string {
  return sha256(`${more} ${files.map((file) => sha256(readFileSync(file))).join('')}`).slice(0, 16);
}

/** Writes a file that others may read at any time. */
function writeWhole(file: string, contents: string): void {
  const partial = `${file}.partial-${process.pid}`;
  writeFileSync(partial, contents);
  renameSync(partial, file);
}

/** Judges programs side by side, but for those whose verdicts are there already. */
async function judgeAll(subjects: readonly Subject[], tools: Tools, vrc: string): Promise<Verdict[]> {
  const folder = verdictsFolder(tools, vrc);
  mkdirSync(folder, { recursive: true });
  return await inParallel(subjects, jobs, async (subject): Promise<Verdict> => {
    const file = join(folder, `${subject.topic}-${subject.seed}.json`);
    if (existsSync(file)) return JSON.parse(readFileSync(file, 'utf8'));
    const start = performance.now();
    const verdict = await judgeProgram(subject, tools, vrc);
    writeWhole(file, JSON.stringify(verdict));
    console.log(`${subject.topic} ${subject.seed}: ${verdict.compared} of ${verdict.cases} cases ran, ${verdict.differences.length} differences, ${((performance.now() - start) / 1000).toFixed(0)} s`);
    return verdict;
  });
}

/** Does something with several folders at once, in each of which a program can be built. */
function withFolders<Result>(count: number, tools: Tools, vrc: string, action: (folders: readonly Builds[]) => Promise<Result>, folders: readonly Builds[] = []): Promise<Result> {
  if (folders.length === count) return action(folders);
  return withBuilds(`smaller-${folders.length}`, tools, vrc, (builds) => withFolders(count, tools, vrc, action, [...folders, builds]));
}

/** Makes the cases that differ small, but for those that were made so before. */
async function reduceAll(verdicts: readonly Verdict[], entries: readonly Entry[], tools: Tools, vrc: string): Promise<(goal: Goal) => Reduced> {
  const folder = join(verdictsFolder(tools, vrc), 'reduced');
  mkdirSync(folder, { recursive: true });
  const fileOf = ({ group, hunk, lines }: Goal): string => join(folder, sha256(JSON.stringify([group, hunk, lines])).slice(0, 32));
  const goals = verdicts.flatMap(({ differences }) => differences).filter((goal) => classifyAlone(goal, entries) === undefined && !existsSync(fileOf(goal)));
  if (goals.length > 0) {
    const smallest = await withFolders(Math.min(jobs, goals.length), tools, vrc, (folders) => reduce(folders, tools, goals));
    // One that doesn't show its hunk again stays as it is.
    for (const goal of goals) writeWhole(fileOf(goal), (smallest.get(goal) ?? goal.lines).join('\n'));
  }
  return (goal) => ({ group: goal.group, hunk: goal.hunk, source: existsSync(fileOf(goal)) ? readFileSync(fileOf(goal), 'utf8') : goal.lines.join('\n') });
}

/** Judges programs with seeds in a row, and says what came of them. */
async function judgeSeeds(seeds: readonly number[]): Promise<Outcome> {
  const vrc = developmentVrc();
  const tools = await ensureTools(vrc);
  const entries = readEntries();
  await checkEntries(entries, tools, vrc);
  const verdicts = await judgeAll(seeds.map(subjectOf), tools, vrc);
  const { lines, outcome } = summarize(verdicts, await reduceAll(verdicts, entries, tools, vrc), entries);
  for (const line of lines) console.log(line);
  return outcome;
}

/** Removes the folders of programs whose process something has ended. Their names end with its number. */
function removeLeftWork(): void {
  const parent = join(WORK, 'work');
  for (const name of existsSync(parent) ? readdirSync(parent) : []) {
    if (runText('/bin/ps', ['-Ao', 'pid=']).split(/\s+/).includes(name.split('-').at(-1) ?? '')) continue;
    rmSync(join(parent, name), { recursive: true, force: true });
  }
}

/** Judges so many programs that it takes days. */
function judgeLong(folder: string, seeds: readonly number[]): Promise<Outcome> {
  mkdirSync(folder, { recursive: true });
  return runInFolder(folder, async () => {
    removeLeftWork();
    const vrc = developmentVrc();
    // What is known decides whether a batch passes.
    const known = hashOf(['differences.json', 'classify.ts', 'lib/report.ts', 'lib/entries.ts'].map((file) => join(import.meta.dirname, file)), wanted.join(','));
    const key = `${verdictsFolder(await ensureTools(vrc), vrc)} ${known}`;
    const batches = Array.from({ length: Math.ceil(seeds.length / BATCH_PROGRAMS) }, (_, index) => {
      const own = seeds.slice(index * BATCH_PROGRAMS, (index + 1) * BATCH_PROGRAMS);
      return { id: `${own[0]}..${own.at(-1)}`, command: [process.execPath, import.meta.filename, '--programs', String(own.length), '--seed', String(own[0]), '--topics', wanted.join(','), '--jobs', '1'] };
    });
    return runBatches({ name: `source ${batches[0]?.id}`, key, record: recordOf(folder), batches, bytes: BATCH_BYTES, seconds: BATCH_SECONDS, cwd: REPOSITORY });
  });
}

/** Compares the official programs in the dialect, but for those whose verdicts are there already. */
async function judgeDialect(): Promise<Outcome> {
  const vrc = developmentVrc();
  const tools = await ensureTools(vrc);
  const entries = readEntries();
  await checkEntries(entries, tools, vrc);
  const all = officialPrograms();
  const own = ['lib/dialect.ts', 'dialect_programs.py'].map((file) => sha256(readFileSync(join(import.meta.dirname, file))).slice(0, 8));
  const folder = join(verdictsFolder(tools, vrc), `dialect-${own.join('-')}`);
  const store = join(WORK, `store-${process.pid}`);
  mkdirSync(folder, { recursive: true });
  try {
    const verdicts = await inParallel(all.programs, jobs, async (program): Promise<DialectVerdict> => {
      const file = join(folder, `${program.label.replace(/\W+/g, '-')}.json`);
      if (existsSync(file)) return JSON.parse(readFileSync(file, 'utf8'));
      const verdict = await judgeOfficial(all, program, tools, vrc, store);
      writeWhole(file, JSON.stringify(verdict));
      if (verdict.result === 'different') console.log(`${program.label} differs`);
      return verdict;
    });
    const { lines, outcome } = summarizeOfficial(all, verdicts, entries);
    for (const line of lines) console.log(line);
    return outcome;
  } finally {
    rmSync(store, { recursive: true, force: true });
  }
}

if (values.programs !== undefined) {
  const first = readCount('seed', values.seed);
  const seeds = Array.from({ length: readCount('programs', values.programs) }, (_, index) => first + index);
  giveOutcome(values.record === undefined ? await judgeSeeds(seeds) : await judgeLong(resolve(values.record), seeds));
} else if (values.dialect) giveOutcome(await judgeDialect());
else throw new Error(USAGE);
