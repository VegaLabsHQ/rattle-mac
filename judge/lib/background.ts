/* Runs of days that go on after the session that has started them. Each has a folder with a copy of one commit, so that nobody who
 * works in the repository changes what it judges, and with all that it finds. */
import { spawn } from 'node:child_process';
import { closeSync, existsSync, mkdirSync, openSync, readdirSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { lockOwner, withHeavyLock } from '../../chain/lib/heavy.ts';
import { run, runText } from '../../chain/lib/run.ts';
import { readObject } from './json.ts';
import { lastLines } from './result.ts';

/** A run, and what was asked of it. */
export interface Background {
  /** Its folder. There is a copy of the commit in `tree`, what the program says in `log`, and what has ended in `record`. */
  readonly folder: string;
  readonly commit: string;
  /** The program, by its path in the repository, and its arguments */
  readonly command: readonly string[];
  /** When it was started for the first time, as JSON has a date */
  readonly started: string;
}

/** The folder with a folder for each kind of run. */
const PARENT = join(homedir(), '.cache/vega');

/** How much of the id of a commit is in the name of a folder. */
const SHORT = 12;

/** How long a program may take until it has the lock of its folder, in milliseconds. */
const MOST_STARTING = 30_000;
const LOOK_AGAIN = 50;

/** How much of what a program said is in an error. */
const SHOWN_LINES = 20;

/** The file that keeps what has ended. */
export function recordOf(folder: string): string {
  return join(folder, 'record');
}

function lockOf(folder: string): string {
  return join(folder, 'lock');
}

/** Who runs in a folder now, as a lock has it, or nothing if it is no longer running. */
export function runnerOf({ folder }: Background): string | undefined {
  return lockOwner(lockOf(folder));
}

/** Does the work of a run. Nobody else does it in the same folder meanwhile. */
export function runInFolder<Result>(folder: string, action: () => Promise<Result>): Promise<Result> {
  return withHeavyLock('judge', action, lockOf(folder));
}

/** Makes the folder of a run of the commit that a repository is at. Each commit has one run of each kind. */
export function prepareBackground(kind: string, repository: string, command: readonly string[], parent: string = PARENT): Background {
  const git = (...args: string[]): string => runText('git', ['-C', repository, ...args]);
  const changed = git('status', '--porcelain');
  if (changed !== '') throw new Error(`a run judges a commit, and these files have changes that aren't in one:\n${changed}`);
  const commit = git('rev-parse', 'HEAD');
  const folder = join(parent, kind, commit.slice(0, SHORT));
  if (existsSync(folder)) throw new Error(`there is a run of this commit already. Remove its folder to start over: ${folder}`);
  const tree = join(folder, 'tree');
  mkdirSync(folder, { recursive: true });
  run('git', ['clone', '--quiet', '--no-checkout', repository, tree]);
  run('git', ['-C', tree, 'checkout', '--quiet', '--detach', commit]);
  const about = { commit, command, started: new Date().toISOString() };
  writeFileSync(join(folder, 'run.json'), `${JSON.stringify(about)}\n`);
  return { folder, ...about };
}

/** Starts the program of a run, or starts it again. It goes on when this process has ended. Its last arguments are
 * `--record FOLDER`, and it must use `runInFolder`. */
export async function startBackground(background: Background): Promise<void> {
  const { folder, command } = background;
  const runner = runnerOf(background);
  if (runner !== undefined) throw new Error(`it is running already: ${runner}`);
  const [log, temporary] = [join(folder, 'log'), join(folder, 'tmp')];
  mkdirSync(temporary, { recursive: true });
  const output = openSync(log, 'a');
  // The folder for temporary files that this process has may be gone tomorrow.
  const child = spawn(process.execPath, [...command, '--record', folder], { cwd: join(folder, 'tree'), env: { ...process.env, TMPDIR: temporary }, stdio: ['ignore', output, output], detached: true });
  closeSync(output);
  child.unref();
  for (const end = performance.now() + MOST_STARTING; runnerOf(background) === undefined; await sleep(LOOK_AGAIN)) {
    if (child.exitCode !== null || child.signalCode !== null || performance.now() > end) throw new Error([`${command.join(' ')} did not start. The end of ${log}:`, ...lastLines(log, SHOWN_LINES)].join('\n  '));
  }
}

/** Gives all runs of a kind that are there, from the oldest to the newest. */
function allBackgrounds(kind: string, parent: string): Background[] {
  const all = join(parent, kind);
  const folders = existsSync(all) ? readdirSync(all).map((name) => join(all, name)).filter((folder) => existsSync(join(folder, 'run.json'))) : [];
  const runs = folders.map((folder): Background => {
    const { commit, command, started } = readObject(join(folder, 'run.json'));
    if (typeof commit !== 'string' || typeof started !== 'string' || !Array.isArray(command) || !command.every((word) => typeof word === 'string')) throw new Error(`${folder} has a run.json that is no run`);
    return { folder, commit, command, started };
  });
  return runs.toSorted((a, b) => a.started.localeCompare(b.started));
}

/** Gives the run of a kind that was started last. */
export function newestBackground(kind: string, parent: string = PARENT): Background {
  const newest = allBackgrounds(kind, parent).at(-1);
  if (newest === undefined) throw new Error(`no such run was started: there is none in ${join(parent, kind)}`);
  return newest;
}

/** Gives the run of a kind that judges a commit, or nothing if there is none. */
export function backgroundOf(kind: string, commit: string, parent: string = PARENT): Background | undefined {
  return allBackgrounds(kind, parent).find((run) => run.commit === commit);
}
