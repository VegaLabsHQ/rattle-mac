/* Builds and runs the tests that the proof checker AnTT has of its own, for `node judge/proof/run.ts antt`. The source is the official
 * one, with the patch of the library that the compiler links and with `antt-tests.patch`, which only these tests get. */
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, lstatSync, mkdirSync, readFileSync, readlinkSync, rmSync, symlinkSync, unlinkSync, writeFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { anttCargoArgs, officialFolder } from '../../chain/fetch.ts';
import { nightlyTools } from '../../chain/lib/crates.ts';
import { applyPatch, cloneFolder } from '../../chain/lib/folder.ts';
import { runHeavy, withHeavyLock } from '../../chain/lib/heavy.ts';
import { describeCost } from '../../chain/lib/measure.ts';
import { run, runText } from '../../chain/lib/run.ts';
import { sha256 } from '../../chain/lib/sha256.ts';
import { appleTools, ensurePinnedApple } from '../../pins/apple.ts';
import { readPins } from '../../pins/pins.ts';
import { isObject } from '../lib/json.ts';
import type { Counts } from '../lib/result.ts';
import { REPOSITORY } from '../lib/steps.ts';
import { type Ran, runDocumentTests, runWithRetry, type TestProgram, type Variables } from './antt-programs.ts';
import { compareFailures, compareFiles, compareIgnored, readSkipped } from './antt-results.ts';

const PATCHES = [join(REPOSITORY, 'patches/antt-macos.patch'), join(import.meta.dirname, 'antt-tests.patch')];
const SKIPPED = join(import.meta.dirname, 'antt-skipped.json');

/** What the build takes. The tests inside the elaborator are one program, whose compilation has nearly all of it. */
const BUILD_BYTES = 9.5e9;
const BUILD_JOBS = '4';

/** The size of the disk for the files that tests write. It only takes the space of what is in it. */
const DISK_SIZE = '10g';

/** Ends a program after some seconds, as the `timeout` of Linux does, which some tests start. */
const TIMEOUT = `#!/bin/sh\nexec /usr/bin/perl -e 'alarm shift; exec { $ARGV[0] } @ARGV' "$@"\n`;

/** Waits until the process that started it closes the pipe on file 3 or ends, then removes a disk and its image, and writes `removed`. The
 * work is done by a child that the shell leaves behind: its parent is then the first process of the system, so ending the tree of
 * processes that the tests run in, as a stopped task does, doesn't reach it, and it lets signals that end programs pass. The pipe isn't
 * the input of the shell, as Node closes that when the shell ends, which is at once. */
const REMOVE_DISK = '(trap "" HUP INT TERM; read -r nothing <&3; /usr/bin/hdiutil detach -quiet -force "$1" && rm -f "$2" && rmdir "$1" && echo removed) &';

/** Makes a copy of the sources with the patches, unless the folder has one already. A new one is built from nothing: the files of a copy
 * are as old as the official ones, so cargo would take a file that a patch no longer changes for one that it has already compiled. */
function layOut(folder: string): void {
  const noted = join(folder, 'made-from.txt');
  // (programs of tests have the path of the folder where cargo builds in them, from when they were compiled)
  const key = [readPins().official.tree, ...PATCHES.map((patch) => sha256(readFileSync(patch))), targetLink(folder)].join('\n');
  if (existsSync(noted) && readFileSync(noted, 'utf8') === key) return;
  rmSync(noted, { force: true });
  for (const old of ['antt', 'x86-model', 'target']) rmSync(join(folder, old), { recursive: true, force: true });
  for (const part of ['antt', 'x86-model']) {
    cloneFolder(join(officialFolder(), part), join(folder, part));
  }
  for (const patch of PATCHES) applyPatch(folder, patch);
  writeFileSync(noted, key);
}

/** The folder where cargo builds, by a short path: a link in /private/tmp to `target` of `folder`. Tests print paths under it in lines of
 * at most 200 characters, and some look for words that stay on one line only where the path is as short as on the machines that test AnTT:
 * the test of advice in `cli_summary` fails in a folder of this repository's worktrees. */
function targetLink(folder: string): string {
  return `/private/tmp/antt-target-${sha256(folder).slice(0, 12)}`;
}

/** Makes the link of [`targetLink`] lead to `target` of `folder`, and gives it. */
export function shortTarget(folder: string): string {
  const target = join(folder, 'target');
  mkdirSync(target, { recursive: true });
  const link = targetLink(folder);
  const there = lstatSync(link, { throwIfNoEntry: false });
  if (there?.isSymbolicLink() === true && readlinkSync(link) === target) return link;
  if (there !== undefined && !there.isSymbolicLink()) throw new Error(`${link} is in the way of the link to ${target}`);
  if (there !== undefined) unlinkSync(link);
  symlinkSync(target, link);
  return link;
}

/** The program and the variables with which cargo builds the tests. */
function cargoOf(folder: string): { readonly cargo: string; readonly env: Variables } {
  const { cargo, env } = nightlyTools();
  const { clang, bin, sdk } = appleTools(ensurePinnedApple().folder);
  const apple = { CC: clang, AR: join(bin, 'ar'), SDKROOT: sdk, CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER: clang, MACOSX_DEPLOYMENT_TARGET: readPins().tools.minimumMacos };
  return { cargo, env: { ...env, ...apple, RUSTC_WRAPPER: '', CARGO_INCREMENTAL: '0', CARGO_TERM_COLOR: 'never', CARGO_TARGET_DIR: shortTarget(folder) } };
}

/** Reads which programs of tests cargo has built, from the messages that it writes as JSON. */
function readPrograms(messages: string): TestProgram[] {
  return messages.split('\n').flatMap((line) => {
    const message: unknown = line.startsWith('{') ? JSON.parse(line) : undefined;
    if (!isObject(message) || message['reason'] !== 'compiler-artifact') return [];
    const { executable, manifest_path: manifest, package_id: id, profile, target } = message;
    if (typeof executable !== 'string' || !isObject(profile) || profile['test'] !== true) return [];
    if (typeof manifest !== 'string' || typeof id !== 'string' || !isObject(target)) throw new Error(`cargo wrote a message of another form: ${line}`);
    // `path+file:///FOLDER#NAME@VERSION`, or without the name if the folder has it
    const own = /#(.+)@/.exec(id)?.[1] ?? basename(dirname(manifest));
    return [{ name: `${own}:${String(target['name'])}`, file: executable, folder: dirname(manifest) }];
  });
}

/** Throws unless cargo has built a program for each target that has tests, as the manifests say. */
function requirePrograms(programs: readonly TestProgram[], metadata: string): void {
  const { packages }: { readonly packages?: unknown } = JSON.parse(metadata);
  if (!Array.isArray(packages)) throw new Error('cargo gave no packages');
  const wanted = packages.flatMap((it: unknown) => {
    if (!isObject(it) || !Array.isArray(it['targets'])) throw new Error('cargo gave a package without targets');
    return it['targets'].filter((target: unknown) => isObject(target) && target['test'] === true).map((target) => `${it['name']}:${target.name}`);
  });
  const names = programs.map(({ name }) => name);
  const differ = [...wanted.filter((name) => !names.includes(name)), ...names.filter((name) => !wanted.includes(name))];
  if (differ.length > 0 || names.length !== wanted.length) throw new Error(`cargo built ${names.length} programs for ${wanted.length} targets with tests. These differ: ${differ.join(', ')}`);
}

/** Does something with a new disk that tells `a` from `A` in the names of files, as those of Linux do and this Mac's doesn't. Gives it the
 * folder of the disk. Its path is short, since macOS takes no socket whose path has more than 103 bytes. The disk is removed however
 * this process ends. */
export async function withLinuxNames<Result>(image: string, action: (folder: string) => Promise<Result>): Promise<Result> {
  const folder = run('/usr/bin/mktemp', ['-d', '/private/tmp/antt-XXXXXX']).toString().trim();
  rmSync(image, { force: true });
  run('/usr/bin/hdiutil', ['create', '-quiet', '-type', 'SPARSE', '-size', DISK_SIZE, '-fs', 'Case-sensitive APFS', '-volname', 'antt-tests', image]);
  run('/usr/bin/hdiutil', ['attach', '-quiet', '-nobrowse', '-mountpoint', folder, image]);
  // It has a session of its own, so what ends this process or its group doesn't end it.
  const remover = spawn('/bin/sh', ['-c', REMOVE_DISK, 'sh', folder, image], { stdio: ['ignore', 'pipe', 'inherit', 'pipe'], detached: true });
  const said: Buffer[] = [];
  remover.stdout.on('data', (part: Buffer) => said.push(part));
  // The output ends when the child that removes the disk ends, not when the shell that left it does.
  const removed = once(remover.stdout, 'end');
  try {
    return await action(folder);
  } finally {
    remover.stdio[3]?.end();
    await removed;
    if (Buffer.concat(said).toString() !== 'removed\n') console.error(`the disk ${folder} could not be removed. Do it by hand: hdiutil detach -force ${folder}`);
  }
}

/** Builds the tests, and gives their programs. */
async function buildPrograms(folder: string, cargo: string, env: NodeJS.ProcessEnv, args: readonly string[]): Promise<TestProgram[]> {
  const build = ['test', '--quiet', '--no-run', '--jobs', BUILD_JOBS, ...args];
  return withHeavyLock('antt tests', async () => {
    console.log(`the programs of AnTT's tests are built: ${describeCost(await runHeavy(BUILD_BYTES, cargo, build, { cwd: folder, env, isQuiet: true }))}`);
    return readPrograms(runText(cargo, [...build, '--message-format=json'], { env }));
  });
}

/** Runs all tests of AnTT. Those that can't pass on macOS, and those that AnTT itself leaves out, are in a list with the reason. Throws if
 * the list and what happened differ in anything. */
async function testAll(folder: string): Promise<Counts> {
  const start = performance.now();
  const skipped = readSkipped(SKIPPED);
  layOut(folder);
  const { cargo, env: building } = cargoOf(folder);
  const args = ['--locked', '--offline', '--workspace', '--manifest-path', join(folder, 'antt/Cargo.toml'), ...anttCargoArgs()];
  const programs = await buildPrograms(folder, cargo, { ...process.env, ...building }, args);
  requirePrograms(programs, runText(cargo, ['metadata', '--no-deps', '--format-version', '1', ...args.filter((arg) => arg !== '--workspace')], { env: { ...process.env, ...building } }));

  const at = (name: string): string => join(folder, name);
  for (const made of ['bin', 'outputs', 'cache'].map(at)) {
    rmSync(made, { recursive: true, force: true });
    mkdirSync(made);
  }
  writeFileSync(at('bin/timeout'), TIMEOUT, { mode: 0o755 });

  const problems = compareFiles(at('antt'), skipped);
  const all: Ran[] = [];
  await withLinuxNames(at('tests.sparseimage'), async (disk) => {
    const env = { PATH: `${at('bin')}:${process.env['PATH']}`, TMPDIR: disk, ANTT_CACHE_DIR: at('cache') };
    const attempt = async (action: () => Promise<Ran>): Promise<void> => {
      try {
        all.push(await action());
      } catch (error) {
        if (!(error instanceof Error)) throw error;
        problems.push(error.message);
      }
    };
    for (const program of programs) await attempt(() => runWithRetry(program, env, at('outputs')));
    await attempt(() => runDocumentTests({ name: 'antt:documents', file: cargo, folder: at('antt') }, ['test', '--doc', ...args], { ...building, ...env }, at('outputs')));
  });
  problems.push(...compareFailures(new Map(all.flatMap(({ failed }) => [...failed])), skipped.tests), ...compareIgnored(all.flatMap(({ ignored }) => ignored), skipped.ignored));
  if (problems.length > 0) throw new Error(`${problems.length} problems with the tests of AnTT:\n${problems.join('\n\n')}`);
  const sum = (count: (ran: Ran) => number): number => all.reduce((total, ran) => total + count(ran), 0);
  return {
    programs: programs.length,
    passed: sum(({ passed }) => passed),
    failed: skipped.tests.length,
    ignored: skipped.ignored.length,
    retried: sum(({ retried }) => retried),
    seconds: Math.round((performance.now() - start) / 1000),
    gigabytes: Math.max(...all.map(({ bytes }) => Math.round(bytes / 1e8) / 10)),
  };
}

/** Runs all tests of AnTT in a folder, which keeps the build. One run at a time may use it. */
export function testAntt(folder: string): Promise<Counts> {
  mkdirSync(folder, { recursive: true });
  return withHeavyLock('antt tests', () => testAll(folder), join(folder, 'lock'));
}
