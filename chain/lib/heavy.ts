/* The lock for work that takes more than 5 GB of memory. A computer has room for one such thing at a time, and other programs
 * need memory too. The lock is a symbolic link whose target is `PID|START|WHAT`. START is when the
 * process of the owner started, in seconds since 1970, so a later process with the same number isn't taken for the owner. */
import { spawnSync } from 'node:child_process';
import { existsSync, lstatSync, readFileSync, readlinkSync, rmSync, symlinkSync } from 'node:fs';
import { homedir } from 'node:os';
import { isAbsolute, join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { type Cost, type MeasureOptions, runMeasured } from './measure.ts';
import { run, runText } from './run.ts';

/** The lock of heavy work on this computer. */
export const HEAVY_LOCK: string = join(homedir(), '.cache/vega/heavy.lock');

/** What heavy programs are started with on this computer, as a list of words in JSON: a program and its arguments, before those of the heavy
 * one. It can make them wait for other large work, for example. Without the file they are started as they are. */
const WRAPPER_FILE = join(homedir(), '.vega/heavy-wrapper.json');

/** How long to wait between two looks at what is waited for, in milliseconds. */
export const LOOK_AGAIN = 15_000;

/** How many programs are named when memory is short. */
const NAMED_PROGRAMS = 5;

function hasCode(error: unknown, code: string): boolean {
  return error instanceof Error && 'code' in error && error.code === code;
}

/** When a process started, in seconds since 1970, or nothing if it has ended. */
export function startOf(pid: number): number | undefined {
  // `ps` fails if there is no such process.
  const { stdout, error } = spawnSync('/bin/ps', ['-o', 'stat=,lstart=', '-p', String(pid)], { env: { ...process.env, LC_ALL: 'C' }, encoding: 'utf8' });
  if (error !== undefined) throw error;
  const [, state, start] = /^(\S+)\s+(.+?)\s*$/.exec(stdout) ?? [];
  // One that has ended stays in the list as a Z until its parent asks how.
  return state === undefined || start === undefined || state.startsWith('Z') ? undefined : Date.parse(start) / 1000;
}

/** Whether the process that wrote its number into a lock still runs. It had started by this time, in seconds since 1970. */
export function isStillRunning(pid: number, startedBy: number): boolean {
  if (!Number.isSafeInteger(pid) || Number.isNaN(startedBy)) throw new Error(`a lock names no process and start: ${pid}, ${startedBy}`);
  const start = startOf(pid);
  return start !== undefined && start <= startedBy;
}

/** What a lock says, or nothing if nobody has it. */
export function readLock(lock: string): string | undefined {
  for (;;) {
    try {
      return readlinkSync(lock);
    } catch (error) {
      if (hasCode(error, 'ENOENT')) return undefined;
      // macOS says that it is no link while another process makes or removes it. It says the same of any other file.
      const isOther = lstatSync(lock, { throwIfNoEntry: false })?.isSymbolicLink() === false;
      if (isOther || !hasCode(error, 'EINVAL')) throw error;
    }
  }
}

function ownerRuns(owner: string): boolean {
  const [pid, start] = owner.split('|');
  return isStillRunning(Number(pid), Number(start));
}

/** Who has the lock of heavy work now. An owner that is gone doesn't have it. */
export function lockOwner(lock: string = HEAVY_LOCK): string | undefined {
  const owner = readLock(lock);
  return owner !== undefined && ownerRuns(owner) ? owner : undefined;
}

/** What this process writes into a lock. */
function ownText(what: string): string {
  return `${process.pid}|${startOf(process.pid)}|${what}`;
}

/** Removes the lock of an owner that is gone, if it is still there. Of several that see it at once, a slow one must not remove the lock that a fast one
 * has taken since, so they look and remove one after the other. The system frees `lockf` however its process ends. */
export function removeLeftLock(lock: string, owner: string): void {
  run('/usr/bin/lockf', ['-k', `${lock}.clearing`, '/bin/sh', '-c', '[ "$(readlink "$1")" != "$2" ] || rm "$1"', 'sh', lock, owner]);
}

/** Takes the lock, or gives who has it. Takes it over from an owner that is gone. */
export function takeLock(what: string, lock: string = HEAVY_LOCK): string | undefined {
  for (;;) {
    try {
      symlinkSync(ownText(what), lock);
      return undefined;
    } catch (error) {
      if (!hasCode(error, 'EEXIST')) throw error;
    }
    const owner = readLock(lock);
    if (owner === undefined) continue;
    if (ownerRuns(owner)) return owner;
    console.log(`the owner of ${lock} is gone, so this takes it over: ${owner}`);
    removeLeftLock(lock, owner);
  }
}

/** How much memory programs could still get, as `vm_stat` counts it: pages that are free, and pages that macOS can take back. */
export function availableBytes(text: string): number {
  const pageSize = Number(/page size of (\d+) bytes/.exec(text)?.[1]);
  const pages = ['free', 'inactive', 'purgeable', 'speculative'].map((kind) => Number(new RegExp(`^Pages ${kind}: +(\\d+)\\.$`, 'm').exec(text)?.[1]));
  const bytes = pages.reduce((sum, count) => sum + count, 0) * pageSize;
  if (Number.isNaN(bytes)) throw new Error(`vm_stat gave no counts: ${text}`);
  return bytes;
}

/** Waits until there is no more reason to, and says each new reason once. */
export async function waitFor(reason: () => string | undefined, lookAgain: number = LOOK_AGAIN): Promise<void> {
  for (let said = ''; ; await sleep(lookAgain)) {
    const now = reason();
    if (now === undefined) return;
    if (now !== said) console.log(now);
    said = now;
  }
}

/** The programs that have the most memory now, a line for each. */
function largestPrograms(): string {
  const lines = runText('/bin/ps', ['-Amo', 'rss=,pid=,comm=']).split('\n').slice(0, NAMED_PROGRAMS);
  return lines
    .map((line) => {
      const [, kilobytes, pid, name] = /^\s*(\d+)\s+(\d+)\s+(.*)$/.exec(line) ?? [];
      return `  ${((Number(kilobytes) * 1024) / 1e9).toFixed(1)} GB: ${name} (${pid})`;
    })
    .join('\n');
}

/** Waits until programs could get this much memory. If they can't yet, says once which programs have the most. */
export async function waitForMemory(bytes: number, lookAgain: number = LOOK_AGAIN): Promise<void> {
  let reason: string | undefined;
  await waitFor(() => {
    if (availableBytes(runText('vm_stat', [])) >= bytes) return undefined;
    reason ??= `waiting for ${(bytes / 1e9).toFixed(1)} GB of memory. These have the most:\n${largestPrograms()}`;
    return reason;
  }, lookAgain);
}

/** Does something while no other heavy work runs on this computer. */
export async function withHeavyLock<Result>(what: string, action: () => Promise<Result>, lock: string = HEAVY_LOCK, lookAgain: number = LOOK_AGAIN): Promise<Result> {
  await waitFor(() => {
    const owner = takeLock(what, lock);
    return owner && `waiting for ${lock}, which this has: ${owner}`;
  }, lookAgain);
  try {
    return await action();
  } finally {
    // Someone may have removed it by hand, and it may be another's by now.
    if (readLock(lock) === ownText(what)) rmSync(lock);
  }
}

/** Reads what heavy programs are started with. */
export function readWrapper(file: string = WRAPPER_FILE): readonly string[] {
  if (!existsSync(file)) return [];
  const words: unknown = JSON.parse(readFileSync(file, 'utf8'));
  if (!Array.isArray(words) || !words.every((word) => typeof word === 'string') || !isAbsolute(words[0] ?? '')) throw new Error(`${file} must be a list of words that starts with the absolute path of a program`);
  return words;
}

/** Returns once there is this much memory. The caller has the lock. Throws if the wrapper can't start a program. */
export async function prepareHeavy(bytes: number, wrapper: readonly string[] = readWrapper(), lookAgain: number = LOOK_AGAIN): Promise<void> {
  const [program, ...words] = wrapper;
  if (program !== undefined) {
    try {
      await runMeasured(program, [...words, '/usr/bin/true']);
    } catch (cause) {
      throw new Error(`what heavy programs are started with can't start one: ${wrapper.join(' ')}`, { cause });
    }
  }
  await waitForMemory(bytes, lookAgain);
}

/** Runs a program that needs this much memory once there is room for it. The caller has the lock. */
export async function runHeavy(bytes: number, command: string, args: readonly string[], options: MeasureOptions, wrapper: readonly string[] = readWrapper()): Promise<Cost> {
  await prepareHeavy(bytes, wrapper);
  const [first = command, ...rest] = [...wrapper, command, ...args];
  return runMeasured(first, rest, options);
}
