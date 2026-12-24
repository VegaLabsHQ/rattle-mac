/* What the tests of the judge share: small repositories with items that are shell scripts, and waiting for processes. */
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { startOf } from '../../../chain/lib/heavy.ts';
import { runText } from '../../../chain/lib/run.ts';
import { writeAll } from '../../../chain/test/lib/files.ts';

/** An item whose program is a shell script, and what its `item.json` has besides the usual. */
export interface FakeItem {
  readonly script: string;
  readonly fields?: Readonly<Record<string, unknown>>;
}

/** The end of a script that passes. */
export const PASS = `echo '{"result": "pass", "counts": {"cases": 3}}'`;

const JUDGE = join(import.meta.dirname, '../../run.ts');
/** So little memory is always there. */
const GIGABYTES = 0.001;
const DEADLINE = 30_000;

/** Runs git in a folder. */
export function git(folder: string, ...args: string[]): string {
  return runText('git', ['-C', folder, '-c', 'user.name=Test', '-c', 'user.email=test@example.com', ...args]);
}

/** Makes a repository with these items, all of them committed. */
export function fakeRepository(folder: string, items: Readonly<Record<string, FakeItem>>): string {
  const files: Record<string, string> = { '.gitignore': '/build/\n/judge/results/\n', 'source/a.txt': 'one\n' };
  for (const [id, { script, fields }] of Object.entries(items)) {
    const item = { id, command: ['/bin/sh', `judge/${id}/run.sh`], tiers: { quick: ['quickly'] }, seconds: 60, gigabytes: GIGABYTES, inputs: ['source/'], ...fields };
    files[`judge/${id}/item.json`] = JSON.stringify(item);
    files[`judge/${id}/run.sh`] = `${script}\n`;
  }
  writeAll(folder, files);
  git(folder, 'init', '--quiet');
  git(folder, 'add', '--all');
  git(folder, 'commit', '--quiet', '--message', 'Items');
  return folder;
}

/** What `judge/run.ts` did in a repository. */
export interface Judged {
  readonly status: number | null;
  readonly output: string;
  /** The lines of the items, in their order: the name and the result. */
  readonly results: readonly string[];
}

/** The command that judges a repository. */
export function judgeCommand(repository: string, ...args: readonly string[]): string[] {
  return [JUDGE, ...(args.length === 0 ? ['quick'] : args), '--repository', repository];
}

/** Runs `judge/run.ts` in a repository, in the tier `quick` unless there are other arguments. */
export function judge(repository: string, ...args: readonly string[]): Judged {
  const { status, stdout, stderr } = spawnSync(process.execPath, judgeCommand(repository, ...args), { encoding: 'utf8' });
  const results = [...stdout.matchAll(/^(\S+) +(pass|fail|not-run)( \(stored\))? +\d+:\d\d /gm)].map(([, id, result, stored = '']) => `${id} ${result}${stored}`);
  return { status, output: stdout + stderr, results };
}

/** Waits until something is so. */
export async function until(isSo: () => boolean, what: string): Promise<void> {
  for (const end = performance.now() + DEADLINE; !isSo(); await sleep(10)) assert.ok(performance.now() < end, `waited too long for this: ${what}`);
}

/** Reads the process number that a script writes to a file, once it is there. */
export async function readPid(file: string): Promise<number> {
  await until(() => existsSync(file) && readFileSync(file, 'utf8').endsWith('\n'), `${file} has a process number`);
  return Number(readFileSync(file, 'utf8'));
}

/** Whether a process has not ended. */
export function runs(pid: number): boolean {
  return startOf(pid) !== undefined;
}
