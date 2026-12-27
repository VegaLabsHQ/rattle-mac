/* How the judge shares a computer with other work. Heavy work runs one at a time (`chain/lib/heavy.ts`). Work of days runs in
 * batches next to everything else, starts no batch while others need the computer, and goes on after a restart. */
import { appendFileSync, existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { isAbsolute, join } from 'node:path';
import { HEAVY_LOCK, isStillRunning, LOOK_AGAIN, lockOwner, prepareHeavy, readLock, readWrapper, waitFor, waitForMemory, withHeavyLock } from '../../chain/lib/heavy.ts';
import { inParallel } from '../../chain/lib/measure.ts';
import { isObject } from './json.ts';
import { checkUsage, runProcess, type Usage } from './process.ts';
import { checkOutcome, type Counts, type Outcome, readOutcome } from './result.ts';

/** The locks and programs of a computer. */
export interface Machine {
  readonly heavyLock: string;
  /** What heavy programs are started with, as `chain/lib/heavy.ts` reads it. */
  readonly wrapper: readonly string[];
  /** The locks of other projects. No batch starts while one is held. */
  readonly pauseLocks: readonly string[];
  /** The lock of work that takes days. Two at once would take twice what one may. */
  readonly longLock: string;
  /** How long to wait between two looks at a lock, in milliseconds. */
  readonly lookAgain: number;
  /** What work of days may use at once, in processes and in bytes. */
  readonly mostProcesses: number;
  readonly mostBytes: number;
}

/** The locks of other projects on this computer, as a list of paths in JSON. Without the file there are none. */
const PAUSE_LOCKS = join(homedir(), '.vega/pause-locks.json');

/** Reads a list of locks. */
export function readPauseLocks(file: string): readonly string[] {
  if (!existsSync(file)) return [];
  const locks: unknown = JSON.parse(readFileSync(file, 'utf8'));
  if (!Array.isArray(locks) || !locks.every((lock) => typeof lock === 'string' && isAbsolute(lock))) throw new Error(`${file} must be a list of absolute paths`);
  return locks;
}

/** This computer. */
export const THIS_MACHINE: Machine = {
  heavyLock: HEAVY_LOCK,
  wrapper: readWrapper(),
  pauseLocks: readPauseLocks(PAUSE_LOCKS),
  longLock: join(homedir(), '.cache/vega/background.lock'),
  lookAgain: LOOK_AGAIN,
  mostProcesses: 10,
  mostBytes: 6e9,
};

/** One part of a long run. Its command gives a result as an item does. */
export interface Batch {
  readonly id: string;
  readonly command: readonly string[];
}

/** Work of days. */
export interface LongRun {
  /** What the lock says. */
  readonly name: string;
  /** The hash of all that the results depend on. With another one, the run starts over. */
  readonly key: string;
  /** The file that keeps what has ended. */
  readonly record: string;
  readonly batches: readonly Batch[];
  /** The most memory that one batch may take, in bytes. macOS ends a program that takes more, but doesn't count what it starts. */
  readonly bytes: number;
  /** The most seconds that one batch may take. */
  readonly seconds: number;
  /** Where the commands run. */
  readonly cwd: string;
}

/** A batch that has ended with a result. */
export interface EndedBatch {
  readonly outcome: Outcome;
  readonly seconds: number;
  readonly usage: Usage | null;
}

/** Does something with what goes before a command that needs this much memory, while no other heavy work runs. */
export function withHeavyPrefix<Result>(what: string, bytes: number, action: (prefix: readonly string[]) => Promise<Result>, machine: Machine = THIS_MACHINE): Promise<Result> {
  const { heavyLock, wrapper, lookAgain } = machine;
  const prepared = async (): Promise<Result> => {
    await prepareHeavy(bytes, wrapper, lookAgain);
    return action(wrapper);
  };
  return withHeavyLock(what, prepared, heavyLock, lookAgain);
}

/** Why no batch may start now, or nothing if one may. */
export function whyPaused({ pauseLocks, heavyLock }: Machine = THIS_MACHINE): string | undefined {
  for (const lock of pauseLocks) {
    // The target is `PID|START|WHAT`, with the start as `ps -o lstart` writes it.
    const owner = readLock(lock);
    const [pid, start = ''] = (owner ?? '').split('|');
    if (owner !== undefined && isStillRunning(Number(pid), Date.parse(start) / 1000)) return `no new batch while ${lock} is held: ${owner}`;
  }
  const heavy = lockOwner(heavyLock);
  return heavy && `no new batch while heavy work runs: ${heavy}`;
}

/** Reads what a run has recorded. With a key, only if it was for the same one. */
export function endedBatches(record: string, key?: string): Map<string, EndedBatch> {
  const ended = new Map<string, EndedBatch>();
  if (!existsSync(record)) return ended;
  // What follows the last line end was cut off while it was written.
  const [first = '{}', ...lines] = readFileSync(record, 'utf8').split('\n').slice(0, -1);
  const head: unknown = JSON.parse(first);
  if (!isObject(head) || (key !== undefined && head['key'] !== key)) return ended;
  for (const line of lines) {
    const batch: unknown = JSON.parse(line);
    if (!isObject(batch) || typeof batch['id'] !== 'string' || typeof batch['seconds'] !== 'number') throw new Error(`${record} has a line that is no batch: ${line}`);
    ended.set(batch['id'], { outcome: checkOutcome(batch['outcome']), seconds: batch['seconds'], usage: checkUsage(batch['usage']) });
  }
  return ended;
}

function recordLine(id: string, batch: EndedBatch): string {
  return `${JSON.stringify({ id, ...batch })}\n`;
}

/** Writes a record anew, with only what counts of the one before. */
function startRecord(record: string, key: string, ended: ReadonlyMap<string, EndedBatch>): void {
  const partial = `${record}.partial`;
  writeFileSync(partial, `${JSON.stringify({ key })}\n${[...ended].map(([id, batch]) => recordLine(id, batch)).join('')}`);
  renameSync(partial, record);
}

function sumCounts(all: readonly Counts[]): Counts {
  const sum: Record<string, number> = {};
  for (const counts of all) for (const [name, count] of Object.entries(counts)) sum[name] = (sum[name] ?? 0) + count;
  return sum;
}

/** Puts the results of batches together. */
export function sumOutcomes(outcomes: readonly (readonly [string, Outcome])[]): Outcome {
  const counts = { ...sumCounts(outcomes.map(([, outcome]) => outcome.counts)), batches: outcomes.length };
  const bad = outcomes.flatMap(([id, outcome]) => (outcome.result === 'pass' ? [] : [`${id}: ${outcome.reason}`]));
  if (bad.length === 0) return checkOutcome({ result: 'pass', counts });
  return { result: 'fail', reason: `${bad.length} of ${outcomes.length} batches did not pass. The first is ${bad[0]}`, counts };
}

/** How many batches that take this much memory run at once. */
export function countAtOnce(bytes: number, { mostProcesses, mostBytes }: Machine = THIS_MACHINE): number {
  return Math.min(mostProcesses, Math.floor(mostBytes / bytes));
}

/** Runs all batches that haven't ended yet, and gives the result of all. The same call goes on where the one before was ended. */
export function runBatches(run: LongRun, machine: Machine = THIS_MACHINE): Promise<Outcome> {
  const { name, key, record, batches, bytes, seconds, cwd } = run;
  const atOnce = countAtOnce(bytes, machine);
  if (atOnce < 1) throw new Error(`a batch of ${name} takes ${bytes / 1e9} GB, and all of them together may take ${machine.mostBytes / 1e9}`);
  if (new Set(batches.map(({ id }) => id)).size !== batches.length) throw new Error(`two batches of ${name} have the same name`);
  const outputs = `${record}.output`;
  // The limit holds only for the program that `taskpolicy` itself becomes.
  const politely = ['/usr/sbin/taskpolicy', '-c', 'utility', '-m', String(Math.floor(bytes / 2 ** 20))];

  const waitForRoom = async (): Promise<void> => {
    // Others may have come while this waited for memory.
    do {
      await waitFor(() => whyPaused(machine), machine.lookAgain);
      await waitForMemory(bytes, machine.lookAgain);
    } while (whyPaused(machine) !== undefined);
  };
  let pause: Promise<void> | undefined;
  /** Waits until a batch may start. All that wait share one look at the locks, and one message. */
  const mayStart = (): Promise<void> => {
    pause ??= waitForRoom().finally(() => {
      pause = undefined;
    });
    return pause;
  };

  const runAll = async (): Promise<Outcome> => {
    const ended = endedBatches(record, key);
    mkdirSync(outputs, { recursive: true });
    startRecord(record, key, ended);
    const outcomes = await inParallel(batches, atOnce, async ({ id, command }): Promise<readonly [string, Outcome]> => {
      const before = ended.get(id);
      if (before !== undefined) return [id, before.outcome];
      await mayStart();
      const [output, errors] = [join(outputs, `${id}.out`), join(outputs, `${id}.err`)];
      const end = await runProcess({ command: [...politely, ...command], prefix: [], cwd, seconds, output, errors });
      const { outcome, isGiven } = readOutcome(end, output, errors);
      // One that something else ended, such as a restart, runs again next time.
      if (isGiven) appendFileSync(record, recordLine(id, { outcome, seconds: end.seconds, usage: end.usage }));
      if (end.usage !== null && end.usage.bytes > bytes) console.log(`${name}: the batch ${id} took ${end.usage.bytes / 1e9} GB, and it may take ${bytes / 1e9} GB`);
      if (outcome.result === 'pass') for (const file of [output, errors]) rmSync(file);
      return [id, outcome];
    });
    return sumOutcomes(outcomes);
  };
  return withHeavyLock(name, runAll, machine.longLock, machine.lookAgain);
}
