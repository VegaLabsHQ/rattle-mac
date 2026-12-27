/* Judges the translator, the runtime and clang with random programs of the official generator, against the official interpreter.
 * usage: node judge/mir/run.ts --seeds LIST [--known] [--levels LIST] [--jobs COUNT]
 *          judges the programs of these seeds, such as `1..500,1000001..1000200`. With `--known`, also those of the seeds that
 *          showed a defect which is fixed now
 *        node judge/mir/run.ts --seeds LIST [--levels LIST] --background
 *          starts a run of days that judges the commit which is here now. It goes on after this has ended
 *        node judge/mir/run.ts --status|--read|--resume
 *          says how far the last such run is, gives its result, or starts it again after something has ended it
 *        node judge/mir/run.ts --seeds LIST [--levels LIST] --record FOLDER
 *          does what `--background` starts, here and now, and records it in a folder. The same command goes on where it was
 *        node judge/mir/run.ts --planted
 *          puts faults into copies of the translator, finds them with random programs, and makes those small
 * The levels are `O1`, `O3` and `llvm-O3`. The last line of the output is the result, which `judge/run.ts` reads. */
import { mkdirSync } from 'node:fs';
import { availableParallelism } from 'node:os';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { inParallel } from '../../chain/lib/measure.ts';
import { newestBackground, prepareBackground, startBackground } from '../lib/background.ts';
import { readLedger } from '../lib/ledger.ts';
import { runProcess } from '../lib/process.ts';
import { failure, giveOutcome, type Outcome, readOutcome } from '../lib/result.ts';
import { REPOSITORY } from '../lib/steps.ts';
import { judgeSeeds } from './lib/batch.ts';
import { BATCH_SECONDS, batchCommand, describeLong, judgeLong, MOST_PROGRAMS, problemLines, readLong } from './lib/long.ts';
import { judgePlanted } from './lib/planted.ts';
import { type Way, WAYS } from './lib/programs.ts';
import { countSeeds, describeRange, knownSeeds, parseSeeds, type Range, splitRanges } from './lib/seeds.ts';
import { ensureTools } from './lib/tools.ts';

const USAGE = 'usage: node judge/mir/run.ts --seeds LIST [--known] [--levels O1,O3,llvm-O3] [--jobs COUNT | --background | --record FOLDER] | --status | --read | --resume | --planted';

/** The name of the folder below `~/.cache/vega` that has the runs of days. */
const KIND = 'mir';

function parseWays(text: string): Way[] {
  return text.split(',').map((name) => {
    const way = WAYS.find((it) => it === name);
    if (way === undefined) throw new Error(USAGE);
    return way;
  });
}

/** Runs batches side by side, prints what is wrong with their programs, and puts the results together. */
async function judgeAll(ranges: readonly Range[], ways: readonly Way[], jobs: number): Promise<Outcome> {
  const outputs = join(REPOSITORY, 'build/mir/output');
  mkdirSync(outputs, { recursive: true });
  const most = Math.max(1, Math.min(MOST_PROGRAMS, Math.ceil(countSeeds(ranges) / jobs)));
  const batches = splitRanges(ranges, most);
  const counts: Record<string, number> = {};
  const problems: string[] = [];
  await inParallel(batches, jobs, async (range) => {
    const [output, errors] = [join(outputs, `${describeRange(range)}.out`), join(outputs, `${describeRange(range)}.err`)];
    const ended = await runProcess({ command: batchCommand(range, ways), prefix: [], cwd: REPOSITORY, seconds: BATCH_SECONDS, output, errors });
    const { outcome } = readOutcome(ended, output, errors);
    for (const [name, count] of Object.entries(outcome.counts)) counts[name] = (counts[name] ?? 0) + count;
    if (outcome.result === 'pass') return;
    problems.push(outcome.reason);
    console.log([`${describeRange(range)}: ${outcome.reason}`, ...problemLines(output)].join('\n'));
  });
  const [first] = problems;
  return first === undefined ? { result: 'pass', counts } : { ...failure(`${counts['wrong'] ?? 0} programs are wrong. ${first}`), counts };
}

const flag = { type: 'boolean', default: false } as const;
const text = { type: 'string' } as const;
const { values } = parseArgs({
  options: { seeds: text, known: flag, levels: { ...text, default: 'O1,O3' }, jobs: text, batch: text, record: text, background: flag, status: flag, read: flag, resume: flag, planted: flag },
});
const ways = parseWays(values.levels);
const jobs = Number(values.jobs ?? Math.min(10, availableParallelism()));
if (!Number.isInteger(jobs) || jobs < 1) throw new Error(USAGE);

if (values.batch !== undefined) {
  const [seeds] = parseSeeds(values.batch);
  if (seeds === undefined) throw new Error(USAGE);
  giveOutcome(await judgeSeeds({ tools: await ensureTools(), seeds, ways, jobs: 1 }));
} else if (values.seeds !== undefined) {
  const given = parseSeeds(values.seeds);
  const ranges = [...given, ...(values.known ? knownSeeds(readLedger(REPOSITORY), given) : [])];
  if (values.background) {
    const background = prepareBackground(KIND, REPOSITORY, ['judge/mir/run.ts', '--seeds', values.seeds, '--levels', ways.join(',')]);
    await startBackground(background);
    console.log(`it runs in ${background.folder}. To see how far it is: node judge/mir/run.ts --status`);
  } else if (values.record !== undefined) giveOutcome(await judgeLong(resolve(values.record), ranges, ways));
  else {
    await ensureTools();
    giveOutcome(await judgeAll(ranges, ways, jobs));
  }
} else if (values.status) console.log(describeLong(newestBackground(KIND), new Date()).join('\n'));
else if (values.read) giveOutcome(readLong(newestBackground(KIND)));
else if (values.resume) await startBackground(newestBackground(KIND));
else if (values.planted) giveOutcome(await judgePlanted(jobs));
else throw new Error(USAGE);
