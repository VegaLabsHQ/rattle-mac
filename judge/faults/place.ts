/* The place where a fault is planted: a copy of a commit with a home folder of its own. Nothing that runs there can write anywhere else,
 * and what takes too much of the computer is ended. A wrong translator or runtime may do anything that a program can, and what `vrc`
 * keeps is named by hashes that a fault may make wrong. */
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { closeSync, copyFileSync, existsSync, mkdirSync, openSync, readdirSync, readFileSync, renameSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { cloneFolder } from '../../chain/lib/folder.ts';
import { IS_KEEPING, KEPT } from '../../chain/lib/kept.ts';
import { run } from '../../chain/lib/run.ts';
import { isObject, readObject } from '../lib/json.ts';
import { lastLines, readOutcome } from '../lib/result.ts';
import { compileProgram } from '../suite/run.ts';
import { type Edit, withEdit } from './plant.ts';
import { fileOf, type Rung } from './ladder.ts';

/** What all programs of a rung may have at once: threads, processes, and MiB of memory and of files that are written by those that run.
 * macOS panics at 6,144 threads, and this computer has 24 GB, which others use too. */
const MOST: readonly string[] = ['1500', '600', '6144', '32768'];
/** What the guard exits with if it has ended them. */
const ENDED_BY_GUARD = 125;

/** A rung with a fault may take this many times as long as without, and at least so many seconds. Others may use the computer. */
const TIMES_AS_LONG = 4;
const LEAST_SECONDS = 180;
/** How long a rung may take without a fault, in seconds. Then it isn't known yet how long it takes. */
const MOST_CLEAN = 7200;
/** How long the guard may take to end all, in milliseconds. */
const MOST_ENDING = 20_000;

/** What of `~/.cache/vega` is only read: the tools and the official source. */
const READ_ONLY = /^(?:llvm-|rattle-official-|rattle-ref-)/;
/** What of the home folder is only read. */
const LINKS = ['.cargo', '.rustup', '.gitconfig', '.vega/toolchains'];
const STORE = '.cache/vega/rattle-store';
/** What is in the store that no translator has made: the library that the compiler itself uses for proofs. */
const ANTT = 'antt';
/** The folder in the store of the runs that use it now. */
const RUNNING = 'running';
/** What names a module by its text. If one of them is wrong, a name may be that of another text, so nothing is there that has a name. */
const NAMING: ReadonlySet<string> = new Set(['translate/src/modules.rs', 'translate/src/sha256.rs']);
const CRASH_REPORTS = 'Library/Logs/DiagnosticReports';

/** What a rung does with what was made without a fault. One `without` makes all itself, and so does one that `keeps` what it makes. Only one
 * with a fault `takes` it, since nothing else may tell how long the work takes. */
type Reuse = 'without' | 'keeps' | 'takes';

/** How a rung has ended. */
export interface Climb {
  readonly rung: string;
  readonly seconds: number;
  /** `pass`, or what it found: `wrong` if it says so itself, and `limit` if it took too much */
  readonly end: 'pass' | 'wrong' | 'limit';
  /** What it said, if it didn't pass */
  readonly what: string;
}

/** Finds in an output what is wrong. */
export function findReason(output: string, errors: string): string {
  const lines = `${output}\n${errors}`.split('\n');
  const failed = lines.flatMap((line) => /^test (\S+)(?: - should panic)? \.\.\. FAILED$/.exec(line)?.[1] ?? /^\s*\u{2716} (.+?) \([\d.]+ms\)$/u.exec(line)?.[1] ?? []);
  if (failed.length > 0) return `failed: ${[...new Set(failed)].slice(0, 5).join(', ')}${failed.length > 5 ? ` and others` : ''}`;
  const error = lines.find((line) => /^(?:error|fatal|guard)\b/.test(line));
  return error ?? lines.findLast((line) => line.trim() !== '') ?? 'it said nothing';
}

/** Calls `end` once a program has had its time, and gives what keeps it from that. */
export type Alarm = (seconds: number, end: () => void) => () => void;

export const byClock: Alarm = (seconds, end) => {
  const timer = setTimeout(end, seconds * 1000);
  return () => clearTimeout(timer);
};

/** The most of a reason that is kept. */
const MOST_SAID = 400;

export class Place {
  readonly #folder: string;
  readonly #tree: string;
  readonly #home: string;
  /** What is without a fault: the folder `build`, what is compiled, and what is known of each rung. No fault can write there */
  readonly #clean: string;
  /** The store of the home folder, and what was stored there without a fault */
  readonly #store: string;
  readonly #cleanStore: string;
  /** What `chain/lib/kept.ts` keeps */
  readonly #kept: string;
  readonly #outputs: string;
  /** Why no fault can be judged, if something fails without one */
  readonly #problem: string;
  readonly #most: readonly string[];
  readonly #alarm: Alarm;

  /** Other limits than `MOST` and `byClock` are for tests. */
  constructor(folder: string, most: readonly string[] = MOST, alarm: Alarm = byClock) {
    this.#folder = folder;
    this.#tree = join(folder, 'tree');
    this.#home = join(folder, 'home');
    this.#clean = join(folder, 'clean');
    this.#store = join(this.#home, STORE);
    this.#cleanStore = join(this.#clean, 'store');
    this.#kept = join(this.#clean, 'kept');
    this.#outputs = join(folder, 'output');
    this.#problem = join(folder, 'problem');
    this.#most = most;
    this.#alarm = alarm;
  }

  /** What keeps all faults from being judged, or nothing. */
  problem(): string | undefined {
    return existsSync(this.#problem) ? readFileSync(this.#problem, 'utf8') : undefined;
  }

  /** Lets a rung that didn't pass without a fault try again. */
  forgetProblem(): void {
    rmSync(this.#problem, { force: true });
  }

  /** Makes the home folder and builds all tools without a fault. Does nothing if that is done. */
  async prepare(): Promise<void> {
    mkdirSync(this.#outputs, { recursive: true });
    if (existsSync(join(this.#clean, 'build'))) return;
    rmSync(this.#home, { recursive: true, force: true });
    for (const folder of ['.vega', STORE, 'Library/Logs']) mkdirSync(join(this.#home, folder), { recursive: true });
    for (const link of [...LINKS, CRASH_REPORTS]) if (existsSync(join(homedir(), link))) symlinkSync(join(homedir(), link), join(this.#home, link));
    const cache = join(homedir(), '.cache/vega');
    for (const entry of readdirSync(cache).filter((name) => READ_ONLY.test(name))) symlinkSync(join(cache, entry), join(this.#home, '.cache/vega', entry));
    const antt = join(homedir(), STORE, ANTT);
    if (existsSync(antt)) cloneFolder(antt, join(this.#store, ANTT));
    for (const folder of [this.#kept, this.#cleanStore]) mkdirSync(folder, { recursive: true });
    compileProgram(join(this.#tree, 'judge/suite/guard.c'), join(this.#folder, 'guard'));
    const build: Rung = { name: 'build', command: [process.execPath, 'judge/faults/run.ts', '--build'], inputs: [], readsCrashReports: false, isCertain: true };
    this.#restoreSources();
    const { end, what } = await this.#climb(build, MOST_CLEAN, 'keeps');
    if (end !== 'pass') this.#stop([`the compiler could not be built: ${what}`]);
    this.#keepBuild();
  }

  /** Runs a rung with a fault. Gives nothing if that says nothing of the fault, since the rung doesn't pass now without it either. */
  async climb(rung: Rung, fault: Edit): Promise<Climb | undefined> {
    const problem = this.problem();
    if (problem !== undefined) throw new Error(problem);
    if (this.#cleanSeconds(rung) === undefined) {
      const wrong = await this.#climbClean(rung);
      if (wrong !== undefined) this.#stop([wrong]);
      this.plant(fault);
    }
    const seconds = this.#cleanSeconds(rung) ?? 0;
    const limit = Math.max(LEAST_SECONDS, seconds * TIMES_AS_LONG);
    const climbed = await this.#climb(rung, limit, 'takes');
    if (climbed.end === 'pass' || (climbed.end === 'wrong' && rung.isCertain)) return climbed;
    // What has only waited for others would take too long without the fault too.
    const isRight = await this.#passesNow(rung, fault, climbed.end === 'limit' ? limit : MOST_CLEAN);
    return isRight ? climbed : undefined;
  }

  /** Puts everything back, and plants a fault. */
  plant(fault: Edit): void {
    this.#restoreSources();
    this.#restoreBuild();
    if (!NAMING.has(fault.file)) for (const kind of readdirSync(this.#cleanStore)) cloneFolder(join(this.#cleanStore, kind), join(this.#store, kind));
    const file = join(this.#tree, fault.file);
    writeFileSync(file, withEdit(readFileSync(file, 'utf8'), fault));
  }

  #restoreSources(): void {
    // This leaves the time of each file that is right already, so cargo compiles only what has changed.
    run('git', ['-C', this.#tree, 'checkout', '--quiet', '--', 'translate', 'runtime']);
  }

  /** Puts back what was built without a fault, and empties the store. */
  #restoreBuild(): void {
    const build = join(this.#tree, 'build');
    rmSync(build, { recursive: true, force: true });
    cloneFolder(join(this.#clean, 'build'), build);
    for (const entry of readdirSync(this.#store).filter((name) => name !== ANTT)) rmSync(join(this.#store, entry), { recursive: true, force: true });
  }

  /** Keeps the folder `build` as it is now, and what is new in the store. */
  #keepBuild(): void {
    const kinds = readdirSync(this.#store, { withFileTypes: true }).filter((entry) => entry.isDirectory() && entry.name !== ANTT && entry.name !== RUNNING);
    for (const { name: kind } of kinds) {
      const [from, to] = [join(this.#store, kind), join(this.#cleanStore, kind)];
      mkdirSync(to, { recursive: true });
      const there = new Set(readdirSync(to));
      const added = readdirSync(from).filter((entry) => !there.has(entry));
      // If this is cut off, `vrc` sees that an entry isn't whole, and makes it anew.
      if (added.length > 0) run('cp', ['-c', '-R', ...added, to], { cwd: from });
    }
    const [kept, partial, old] = ['build', 'build.partial', 'build.old'].map((name) => join(this.#clean, name));
    if (kept === undefined || partial === undefined || old === undefined) throw new Error('unreachable');
    for (const left of [partial, old]) rmSync(left, { recursive: true, force: true });
    cloneFolder(join(this.#tree, 'build'), partial);
    if (existsSync(kept)) renameSync(kept, old);
    renameSync(partial, kept);
    rmSync(old, { recursive: true, force: true });
  }

  /** How long a rung took without a fault, if it has run so. */
  #cleanSeconds(rung: Rung): number | undefined {
    const file = fileOf(this.#clean, rung, 'json');
    const seconds = existsSync(file) ? readObject(file)['seconds'] : undefined;
    return typeof seconds === 'number' ? seconds : undefined;
  }

  /** Runs a rung without a fault for the first time, and says what is wrong if it doesn't pass. What it leaves in `build` is there for all
   * faults. */
  async #climbClean(rung: Rung): Promise<string | undefined> {
    this.#restoreSources();
    this.#restoreBuild();
    const climbed = await this.#climb(rung, MOST_CLEAN, 'keeps');
    if (climbed.end !== 'pass') return `${rung.name} doesn't pass without a fault: ${climbed.what}`;
    this.#keepBuild();
    writeFileSync(fileOf(this.#clean, rung, 'json'), `${JSON.stringify(climbed)}\n`);
    return undefined;
  }

  /** Keeps all faults from being judged. */
  #stop(problems: readonly string[]): never {
    this.#keepProblem(problems);
    throw new Error(problems.join('\n'));
  }

  #keepProblem(problems: readonly string[]): void {
    writeFileSync(this.#problem, problems.join('\n'));
  }

  /** Runs each rung without a fault that hasn't passed so yet. If one doesn't pass, no fault is judged. That shows here, and not after the
   * days that it may take until a fault gets that far. `problem` has each at once, while the other rungs still run. */
  async checkRungs(rungs: readonly Rung[]): Promise<void> {
    const problems: string[] = [];
    for (const rung of rungs.filter((it) => this.#cleanSeconds(it) === undefined)) {
      const wrong = await this.#climbClean(rung);
      console.log(wrong ?? `${rung.name} passes without a fault, after ${this.#cleanSeconds(rung)} s`);
      if (wrong === undefined) continue;
      problems.push(wrong);
      this.#keepProblem(problems);
    }
    if (problems.length > 0) this.#stop(problems);
  }

  /** The rungs that have passed without a fault. */
  checked(rungs: readonly Rung[]): Rung[] {
    return rungs.filter((rung) => this.#cleanSeconds(rung) !== undefined);
  }

  async #passesNow(rung: Rung, fault: Edit, seconds: number): Promise<boolean> {
    const [output, kept] = ['out', 'found'].map((ending) => fileOf(this.#outputs, rung, ending));
    if (output === undefined || kept === undefined) throw new Error('unreachable');
    copyFileSync(output, kept);
    this.#restoreSources();
    this.#restoreBuild();
    const { end, what } = await this.#climb(rung, seconds, 'without');
    if (end !== 'pass') console.log(`${rung.name} doesn't pass without the fault now either: ${what}`);
    this.plant(fault);
    return end === 'pass';
  }

  /** Runs a rung on what is there now. */
  async #climb(rung: Rung, seconds: number, reuse: Reuse): Promise<Climb> {
    // Whoever runs this has files in the other folder for temporary ones.
    const temporary = join(this.#folder, 'tmp-rung');
    rmSync(temporary, { recursive: true, force: true });
    mkdirSync(temporary);
    const [output, errors] = [fileOf(this.#outputs, rung, 'out'), fileOf(this.#outputs, rung, 'err')];
    const profile = [
      '(version 1)',
      '(allow default)',
      '(deny file-write*)',
      `(allow file-write* (subpath "/dev") (subpath "${this.#folder}") (subpath "${join(homedir(), CRASH_REPORTS)}"))`,
      `(deny file-write* (subpath "${this.#clean}"))`,
      ...(reuse === 'keeps' ? [`(allow file-write* (subpath "${this.#kept}"))`] : []),
      // The app of `platform/ios` asks macOS for the folder for temporary files, which doesn't look at `TMPDIR`.
      '(allow file-write* (regex #"^/private/var/folders/[^/]+/[^/]+/T/vega-check-[0-9]+$"))',
      // `diff` copies what is no plain file, such as `/dev/null`, to `/tmp` first, and doesn't look at `TMPDIR` either.
      '(allow file-write* (regex #"^/private/tmp/diff[.][0-9A-Za-z]+$"))',
      // macOS runs a program that has the rights of its owner only outside of a sandbox. This one only reads.
      '(allow process-exec (literal "/bin/ps") (with no-sandbox))',
    ].join('');
    const words = [...(rung.readsCrashReports ? ['--crash-reports'] : []), ...this.#most, '/usr/bin/sandbox-exec', '-p', profile, ...rung.command];
    const env = { PATH: process.env['PATH'], USER: process.env['USER'], HOME: this.#home, TMPDIR: temporary, RUSTUP_HOME: join(homedir(), '.rustup'), CARGO_NET_OFFLINE: 'true', ...(reuse !== 'without' && { [KEPT]: this.#kept }), ...(reuse === 'keeps' && { [IS_KEEPING]: 'yes' }) };
    const files = [openSync(output, 'w'), openSync(errors, 'w')] as const;
    const start = performance.now();
    let isOverLimit = false;
    try {
      const guard = spawn(join(this.#folder, 'guard'), words, { cwd: this.#tree, env, stdio: ['ignore', ...files], detached: true });
      const ended = once(guard, 'exit');
      // The guard ends all that it has started. It does this too if this process ends.
      const cancel = this.#alarm(seconds, () => {
        isOverLimit = true;
        guard.kill('SIGTERM');
        setTimeout(() => guard.kill('SIGKILL'), MOST_ENDING).unref();
      });
      const [status]: (number | null)[] = await ended;
      cancel();
      const took = Math.round((performance.now() - start) / 100) / 10;
      const climbed = (end: Climb['end'], what: string): Climb => ({ rung: rung.name, seconds: took, end, what: what.slice(0, MOST_SAID) });
      if (isOverLimit) return climbed('limit', `it took longer than ${Math.round(seconds)} s`);
      if (status === ENDED_BY_GUARD) return climbed('limit', lastLines(errors, 1)[0] ?? '');
      if (status === 0) return climbed('pass', '');
      const { outcome, isGiven } = readOutcome({ status: status ?? null, isOverLimit, isOverMemory: false, seconds: took, groupBytes: 0, usage: null }, output, errors);
      return climbed('wrong', isGiven && outcome.result !== 'pass' ? outcome.reason : findReason(readFileSync(output, 'utf8'), readFileSync(errors, 'utf8')));
    } finally {
      for (const file of files) closeSync(file);
    }
  }
}

/** Reads what a file says of a rung. */
export function checkClimb(value: unknown): Climb {
  if (!isObject(value)) throw new Error('it is no result of a rung');
  const { rung, seconds, end, what } = value;
  if (typeof rung !== 'string' || typeof seconds !== 'number' || (end !== 'pass' && end !== 'wrong' && end !== 'limit') || typeof what !== 'string') throw new Error(`it is no result of a rung: ${JSON.stringify(value)}`);
  return { rung, seconds, end, what };
}
