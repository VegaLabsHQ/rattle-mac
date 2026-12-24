/* Runs a program in a process group of its own, and ends the whole group: when the program ends, when it takes longer or more memory
 * than its limit, and when this process ends, however that happens. */
import { type ChildProcess, spawn } from 'node:child_process';
import { once } from 'node:events';
import { closeSync, mkdtempSync, openSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Writable } from 'node:stream';
import { setTimeout as sleep } from 'node:timers/promises';
import { runText } from '../../chain/lib/run.ts';
import { isObject } from './json.ts';

/** What to run, and where its output goes. */
export interface ProcessRequest {
  readonly command: readonly string[];
  /** Programs that start the command, each with its arguments, such as `nice`. The time that they wait doesn't count. */
  readonly prefix: readonly string[];
  readonly cwd: string;
  /** The most seconds it may take, or nothing for no limit. */
  readonly seconds: number | undefined;
  /** The most memory that all its processes may have at once, or nothing for no limit. macOS itself only limits one process. This is a guard
   * and no exact measure: it looks twice a second, and a process that is ending may be missed. */
  readonly bytes?: number;
  /** The files for its standard output and its standard error. */
  readonly output: string;
  readonly errors: string;
}

/** What a program took, with all that it waited for. */
export interface Usage {
  readonly cpuSeconds: number;
  /** The most memory of any one process. */
  readonly bytes: number;
}

/** How a program ended. */
export interface Ended {
  /** The exit code, or nothing if a signal ended it. */
  readonly status: number | null;
  readonly isOverLimit: boolean;
  /** Whether its processes had more memory than they may */
  readonly isOverMemory: boolean;
  readonly seconds: number;
  /** The most memory that all its processes had at once, or 0 if it has no limit */
  readonly groupBytes: number;
  /** Nothing if it was killed, since then nobody has counted. */
  readonly usage: Usage | null;
}

/** Waits for a line on one pipe, says on another that the command starts now, and becomes the command. The line comes once the watcher is
 * there. If this process ends before that, nothing would end the command, so then the pipe closes and the command never starts. */
const START = 'read -r go <&4 || exit 1; echo >&3; exec "$@" 3>&- 4<&-';

/** Waits until the process that started it has ended, which closes the pipe, and then kills the group. */
const KILL_AFTER = 'read -r nothing; kill -KILL -- "-$1"';

const LOOK_AGAIN = 20;
/** How often the memory of a group is looked at, in milliseconds. */
const LOOK_AT_MEMORY = 500;
/** How long the system may take to end processes that are killed. */
const MOST_ENDING = 10_000;

/** Whether a process of this group has not ended. One that nobody has asked how it ended is a Z. */
function groupRuns(group: number): boolean {
  return runText('/bin/ps', ['-Ao', 'pgid=,stat=']).split('\n').some((line) => {
    const [id, state = 'Z'] = line.trim().split(/\s+/);
    return Number(id) === group && !state.startsWith('Z');
  });
}

/** Prints the sum of the physical footprints of the processes of a group, in bytes: what macOS counts as the memory of a process, with the
 * pages that it has compressed, as Activity Monitor shows it. Node reads it of no other process, so Python reads it through libproc. The
 * resident size that `ps` gives leaves the compressed pages out, and when memory is short macOS compresses most of what is not in use: a
 * process that holds 360 MB then has 40 MB of it resident. A process that ends between the list and the reading holds nothing. */
const FOOTPRINT = `
import ctypes, sys
proc = ctypes.CDLL('/usr/lib/libproc.dylib')
class Usage(ctypes.Structure):
    _fields_ = [('uuid', ctypes.c_uint8 * 16)] + [(name, ctypes.c_uint64) for name in
        ('user', 'system', 'idle_wakeups', 'interrupt_wakeups', 'pageins', 'wired', 'resident', 'footprint', 'start', 'exit')]
pids = (ctypes.c_int * 4096)()
count = proc.proc_listpgrppids(int(sys.argv[1]), pids, ctypes.sizeof(pids))
if count < 0 or count == len(pids):
    sys.exit('cannot list the processes of the group')
total = 0
for pid in pids[:count]:
    usage = Usage()
    if proc.proc_pid_rusage(pid, 0, ctypes.byref(usage)) == 0:
        total += usage.footprint
print(total)
`;

/** How much memory the processes of a group have now, in bytes. */
function memoryOf(group: number): number {
  return Number(runText('/usr/bin/python3', ['-I', '-c', FOOTPRINT, String(group)]));
}

function signalGroup(group: number): void {
  try {
    process.kill(-group, 'SIGKILL');
  } catch (error) {
    const code = error instanceof Error && 'code' in error ? error.code : undefined;
    // macOS refuses a signal to a group in which every process is already ending. The caller looks whether they do.
    if (code !== 'ESRCH' && code !== 'EPERM') throw error;
  }
}

/** Kills what is left of a group and waits until it is gone. */
async function endGroup(group: number): Promise<void> {
  const deadline = performance.now() + MOST_ENDING;
  for (signalGroup(group); groupRuns(group); signalGroup(group)) {
    if (performance.now() > deadline) throw new Error(`the processes of group ${group} were killed and still run`);
    await sleep(LOOK_AGAIN);
  }
}

/** Starts a shell that kills a group once this process has ended. It is in a session of its own, so what ends this process doesn't end it. */
function killAfterDeath(group: number): ChildProcess {
  const watcher = spawn('/bin/sh', ['-c', KILL_AFTER, 'sh', String(group)], { stdio: ['pipe', 'ignore', 'ignore'], detached: true });
  watcher.unref();
  return watcher;
}

/** Reads the report of `/usr/bin/time -l`. */
function readUsage(report: string): Usage | null {
  const [, user, system] = / real +([\d.]+) user +([\d.]+) sys/.exec(report) ?? [];
  const bytes = /^ +(\d+) +maximum resident set size$/m.exec(report)?.[1];
  return user === undefined || system === undefined || bytes === undefined ? null : { cpuSeconds: Number(user) + Number(system), bytes: Number(bytes) };
}

/** Checks what a program took, as a file has it. */
export function checkUsage(value: unknown): Usage | null {
  if (!isObject(value)) return null;
  const { cpuSeconds, bytes } = value;
  return typeof cpuSeconds === 'number' && typeof bytes === 'number' ? { cpuSeconds, bytes } : null;
}

/** Runs a program to its end, or to its limit. When this returns, nothing of its process group runs any more. */
export async function runProcess({ command, prefix, cwd, seconds, bytes, output, errors }: ProcessRequest): Promise<Ended> {
  const work = mkdtempSync(join(tmpdir(), 'vega-judge-'));
  const report = join(work, 'time');
  // It stays empty if `time` is killed too.
  writeFileSync(report, '');
  const files = [openSync(output, 'w'), openSync(errors, 'w')] as const;
  try {
    const child = spawn('/usr/bin/time', ['-l', '-o', report, ...prefix, '/bin/sh', '-c', START, 'sh', ...command], { cwd, stdio: ['ignore', ...files, 'pipe', 'pipe'], detached: true });
    const ended = once(child, 'exit');
    const { pid } = child;
    if (pid === undefined) {
      await ended;
      throw new Error('/usr/bin/time has no process number');
    }
    const watcher = killAfterDeath(pid);
    const go = child.stdio[4];
    if (!(go instanceof Writable)) throw new Error('/usr/bin/time has no pipe for the start');
    // A prefix that fails has closed its end already. How it ended says that.
    go.on('error', () => {});
    go.end('\n');
    let start = performance.now();
    let [isOverLimit, isOverMemory, groupBytes] = [false, false, 0];
    let limit: NodeJS.Timeout | undefined;
    child.stdio[3]?.once('data', () => {
      start = performance.now();
      if (seconds === undefined) return;
      limit = setTimeout(() => {
        isOverLimit = true;
        signalGroup(pid);
      }, seconds * 1000);
    });
    const look = (most: number): void => {
      groupBytes = Math.max(groupBytes, memoryOf(pid));
      if (groupBytes <= most) return;
      isOverMemory = true;
      signalGroup(pid);
    };
    const looks = bytes === undefined ? undefined : setInterval(look, LOOK_AT_MEMORY, bytes);
    const [status]: (number | null)[] = await ended;
    const took = (performance.now() - start) / 1000;
    clearTimeout(limit);
    clearInterval(looks);
    await endGroup(pid);
    // The number may soon be another group's.
    watcher.kill('SIGKILL');
    return { status: status ?? null, isOverLimit, isOverMemory, seconds: took, groupBytes, usage: readUsage(readFileSync(report, 'utf8')) };
  } finally {
    for (const file of files) closeSync(file);
    rmSync(work, { recursive: true });
  }
}
