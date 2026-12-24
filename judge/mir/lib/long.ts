/* Judges so many seeds that it takes days: in batches that other work can pause, and that are recorded in a folder. */
import { existsSync, mkdirSync, readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { waitForMemory } from '../../../chain/lib/heavy.ts';
import { type Background, recordOf, runInFolder, runnerOf } from '../../lib/background.ts';
import { countAtOnce, type EndedBatch, endedBatches, runBatches, sumOutcomes, whyPaused } from '../../lib/machine.ts';
import { failure, type Outcome } from '../../lib/result.ts';
import { REPOSITORY } from '../../lib/steps.ts';
import { PROBLEM } from './batch.ts';
import type { Way } from './programs.ts';
import { countSeeds, describeRange, parseSeeds, type Range, splitRanges } from './seeds.ts';
import { ensureTools, resultKey } from './tools.ts';

/** The most programs in one executable. The linker needs memory for the code of all. */
export const MOST_PROGRAMS = 250;

/** The most memory of one batch with all that it starts, in bytes. */
const BATCH_BYTES = 6e8;

/** The most seconds for one batch, when all others want the computer too. */
export const BATCH_SECONDS = 3 * 3600;

/** What building the tools takes, in bytes. */
const TOOLS_BYTES = 4e9;

/** The command that judges some seeds in a process of its own. */
export function batchCommand(range: Range, ways: readonly Way[]): string[] {
  return [process.execPath, join(import.meta.dirname, '../run.ts'), '--batch', describeRange(range), '--levels', ways.join(',')];
}

/** Judges the programs of seeds in batches, and records in a folder those that have ended. The same call goes on after them. */
export function judgeLong(folder: string, ranges: readonly Range[], ways: readonly Way[]): Promise<Outcome> {
  mkdirSync(folder, { recursive: true });
  return runInFolder(folder, async () => {
    // What an earlier process left when something ended it.
    rmSync(join(REPOSITORY, 'build/mir/work'), { recursive: true, force: true });
    await waitForMemory(TOOLS_BYTES);
    await ensureTools();
    const batches = splitRanges(ranges, MOST_PROGRAMS).map((range) => ({ id: describeRange(range), command: batchCommand(range, ways) }));
    return runBatches({ name: `mir ${ranges.map(describeRange).join(',')}`, key: resultKey(ways), record: recordOf(folder), batches, bytes: BATCH_BYTES, seconds: BATCH_SECONDS, cwd: REPOSITORY });
  });
}

/** The lines that tell of problems in the output of a batch. */
export function problemLines(output: string): string[] {
  return existsSync(output) ? readFileSync(output, 'utf8').split('\n').filter((line) => line.startsWith(PROBLEM)) : [];
}

/** How far a run is. */
interface Progress {
  readonly ended: ReadonlyMap<string, EndedBatch>;
  readonly programs: number;
  readonly all: number;
}

function progressOf({ folder, command }: Background): Progress {
  const { seeds = '' } = parseArgs({ args: command.slice(1), options: { seeds: { type: 'string' }, levels: { type: 'string' } } }).values;
  const ended = endedBatches(recordOf(folder));
  const programs = [...ended.values()].reduce((sum, { outcome }) => sum + (outcome.counts['programs'] ?? 0), 0);
  return { ended, programs, all: countSeeds(parseSeeds(seeds)) };
}

/** Gives the result of a run. It passes only if all its programs are done and none is wrong. */
export function readLong(background: Background): Outcome {
  const { ended, programs, all } = progressOf(background);
  const outcome = sumOutcomes([...ended].map(([id, batch]) => [id, batch.outcome]));
  if (programs === all) return outcome;
  const left = `${all - programs} of ${all} programs are left`;
  return { ...failure(outcome.result === 'pass' || ended.size === 0 ? left : `${outcome.reason}. ${left}`), counts: outcome.counts };
}

/** Says how far a run is, a line for each thing. */
export function describeLong(background: Background, now: Date): string[] {
  const { ended, programs, all } = progressOf(background);
  const { folder, commit, command, started } = background;
  const runner = runnerOf(background);
  const spent = [...ended.values()].reduce((sum, { seconds }) => sum + seconds, 0);
  const cpu = [...ended.values()].reduce((sum, { usage }) => sum + (usage?.cpuSeconds ?? 0), 0);
  const lines = [`${command.slice(1).join(' ')}, commit ${commit}, started ${new Date(started).toLocaleString('sv')}`, `folder: ${folder}`];
  const bad = [...ended].filter(([, { outcome }]) => outcome.result !== 'pass');
  for (const [id] of bad) lines.push(`${id} did not pass:`, ...problemLines(join(`${recordOf(folder)}.output`, `${id}.out`)).map((line) => `  ${line}`));
  lines.push(`${programs} of ${all} programs are done, in ${(cpu / 3600).toFixed(1)} hours of processor time. ${all - programs} are left`);
  if (programs === all) return lines;
  if (runner === undefined) lines.push('it is not running. To go on: node judge/mir/run.ts --resume');
  else lines.push(whyPaused() ?? `it is running: ${runner}`);
  if (programs > 0) {
    const hours = ((spent / programs) * (all - programs)) / countAtOnce(BATCH_BYTES) / 3600;
    lines.push(`that takes about ${hours.toFixed(1)} hours if nothing pauses it, until ${new Date(now.getTime() + hours * 3_600_000).toLocaleString('sv').slice(0, -3)}`);
  }
  return lines;
}
