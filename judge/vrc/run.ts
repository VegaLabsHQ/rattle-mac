/* What `vrc` does with the real compiler: it runs the official unit tests, links C code and frameworks, finds planted mistakes with
 * the sanitizers, and builds in two folders at once.
 * usage: node judge/vrc/run.ts [official|runner|link|sanitize|crash|side]...
 * With names, it does only these. It needs the toolchain of this worktree. The last line of the output is the result, which `judge/run.ts` reads. */
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { developmentVrc } from '../../chain/toolchain.ts';
import type { Counts } from '../lib/result.ts';
import { REPOSITORY, runSteps, type Step } from '../lib/steps.ts';
import { type Edit, EDITS, PROGRAM, SEED, writeSample } from '../sample/gen.ts';
import { checkReports, runUnitTests } from '../suite/unit.ts';

/** How a program ended, and what it wrote. */
interface Ended {
  readonly status: number | null;
  readonly output: string;
  readonly errors: string;
}

const WORK = join(REPOSITORY, 'build/vrc');
const PROBES = join(REPOSITORY, 'probes');
const LEVELS: readonly (readonly string[])[] = [[], ['--release']];

/** How a program ends in which a sanitizer has found something. */
const REPORTED = 66;

/** How often two builds run at once. */
const ROUNDS = 10;

/** Where macOS writes a report of each program that a signal has ended, and the longest that this may take. */
const CRASH_REPORTS = join(homedir(), 'Library/Logs/DiagnosticReports');
const MOST_WAITING = 60_000;

async function runVrc(words: readonly string[]): Promise<Ended> {
  const child = spawn(developmentVrc(), words, { cwd: WORK, stdio: ['ignore', 'pipe', 'pipe'] });
  const texts = { output: '', errors: '' };
  child.stdout.on('data', (part: Buffer) => (texts.output += part.toString()));
  child.stderr.on('data', (part: Buffer) => (texts.errors += part.toString()));
  const [status]: (number | null)[] = await once(child, 'close');
  return { status: status ?? null, ...texts };
}

/** Builds a program of `probes` and runs it. */
function runProbe(name: string, options: readonly string[]): Promise<Ended> {
  return runVrc(['run', '--manifest', join(PROBES, name, 'vrc.json'), '--out', join(WORK, name, options.join(''), 'program'), ...options]);
}

/** Runs the program that calls AppKit, Metal, C and C++. */
async function checkLink(): Promise<Counts> {
  let lines = 0;
  for (const level of LEVELS) {
    const { status, output, errors } = await runProbe('link', level);
    assert.equal(status, 0, errors);
    // 8 bits for each of three colors, (1.5 + 2) * 4, and `one two  three`. Only the name of the device depends on the computer.
    assert.match(output, /^AppKit: 24 bits per pixel\nMetal: Apple .+\nC: 14\nC\+\+: 3 words\n$/);
    lines += output.trimEnd().split('\n').length;
  }
  return { lines };
}

/** The programs with a planted mistake, and what a report of it says. The functions of all of these are named in the sources. */
const PLANTED = [
  {
    name: 'write',
    sanitizer: 'address',
    expected: [
      /ERROR: AddressSanitizer: heap-buffer-overflow on address/,
      /^WRITE of size 1 at .*\n +#0 0x\w+ in write::write_at \(/m,
      /^allocated by thread T0 here:\n(?: +#.*\n)* +#\d+ 0x\w+ in write::main \(/m,
      /^SUMMARY: AddressSanitizer: heap-buffer-overflow in write::write_at \(/m,
    ],
  },
  {
    name: 'race',
    sanitizer: 'thread',
    expected: [
      /WARNING: ThreadSanitizer: data race/,
      // One of the two threads is the first one, and either may be told of first.
      /^ +\w+ of size 8 at 0x\w+ by [^\n]+:\n +#0 race::add_one \([^]*\n +Previous \w+ of size 8 at 0x\w+ by [^\n]+:\n +#0 race::add_one \(/m,
      /^SUMMARY: ThreadSanitizer: data race in race::add_one \(/m,
    ],
  },
] as const;

/** Runs the programs with a planted mistake, and one without. */
async function checkSanitizers(): Promise<Counts> {
  let found = 0;
  for (const level of LEVELS) {
    const usual = await runProbe('sanitize/right', level);
    assert.equal(usual.status, 0, usual.errors);
    for (const { name, sanitizer, expected } of PLANTED) {
      const options = [...level, '--sanitize', sanitizer];
      const { status, errors } = await runProbe(`sanitize/${name}`, options);
      assert.equal(status, REPORTED, errors);
      for (const part of expected) assert.match(errors, part);
      found += 1;
      const right = await runProbe('sanitize/right', options);
      assert.deepEqual([right.status, right.output], [0, usual.output], right.errors);
      assert.doesNotMatch(right.errors, /Sanitizer/);
    }
  }
  return { found };
}

function crashReports(program: string): string[] {
  return readdirSync(CRASH_REPORTS).filter((file) => file.startsWith(program));
}

/** Checks that a test which panics leaves no crash report, unless that is asked for. */
async function checkCrashReports(): Promise<Counts> {
  // The name of the program is that of the crate, and no other run has the same.
  const name = `quiet_${process.pid}`;
  const folder = join(WORK, 'quiet');
  mkdirSync(folder, { recursive: true });
  writeFileSync(join(folder, 'lib.rs'), '#[test]\n#[should_panic(expected = "on purpose")]\nfn panics() {\n    panic!("on purpose");\n}\n');
  const crate = { name, root: 'lib.rs', dependencies: ['core', 'std'], edition: 2024, features: [], env: {}, debugAssertions: true, library: true };
  const link = { c: [], frameworks: [], archives: [], bundle: null };
  const manifest = join(folder, 'vrc.json');
  writeFileSync(manifest, JSON.stringify({ format: 1, program: name, target: 'aarch64-macos', minimumSystem: '14.4', crates: [crate], link, axioms: [] }));
  const words = ['test', name, '--manifest', manifest];
  const [quiet, loud] = [await runVrc(words), await runVrc([...words, '--signals'])];
  for (const { status, errors } of [quiet, loud]) assert.equal(status, 0, errors);
  const deadline = performance.now() + MOST_WAITING;
  // macOS writes them in the order in which the programs ended. So once this one is there, one of the first run would be too.
  while (crashReports(name).length === 0) {
    assert.ok(performance.now() < deadline, 'a panic that ended a test by its signal has left no crash report');
    await sleep(100);
  }
  const reports = crashReports(name);
  for (const report of reports) rmSync(join(CRASH_REPORTS, report));
  assert.equal(reports.length, 1);
  return { reports: reports.length };
}

/** Changes the number in the line of an edit. */
function edit(folder: string, { file, before }: Edit, value: number): void {
  const path = join(folder, file);
  const [head, tail, ...others] = readFileSync(path, 'utf8').split(before);
  if (head === undefined || tail === undefined || others.length > 0) throw new Error(`${file} doesn't have \`${before}\` once`);
  writeFileSync(path, `${head}${before}${tail.replace(/^\d+/, String(value))}`);
}

/** Builds two copies of a program of 200,000 lines at the same time, as two worktrees do that share a store. */
async function buildSideBySide(): Promise<Counts> {
  const side = join(WORK, 'side');
  rmSync(side, { recursive: true, force: true });
  const folders = ['one', 'other'].map((name) => join(side, name));
  for (const folder of folders) writeSample(folder, SEED);
  const build = async (folder: string, store: string, out: string): Promise<Buffer> => {
    const program = join(folder, out, PROGRAM);
    const { status, errors } = await runVrc(['build', '--manifest', join(folder, 'vrc.json'), '--store', join(side, store), '--out', program]);
    assert.equal(status, 0, errors);
    assert.doesNotMatch(errors, /waiting/);
    return readFileSync(program);
  };
  const [ownEdit, sharedEdit] = EDITS;
  if (ownEdit === undefined || sharedEdit === undefined) throw new Error('the sample has no edits');
  for (let round = 1; round <= ROUNDS; round++) {
    // Both compile the same large crate anew, and each a crate that the other has another version of.
    folders.forEach((folder, index) => {
      edit(folder, sharedEdit, 1000 + round);
      edit(folder, ownEdit, 1000 * (index + 2) + round);
    });
    const together = await Promise.all(folders.map((folder) => build(folder, 'store', 'together')));
    assert.ok(together[0]?.equals(together[1] ?? Buffer.alloc(0)) === false, 'the two programs differ in an edit');
    for (const [index, folder] of folders.entries()) {
      const alone = await build(folder, `store-of-${index}`, 'alone');
      assert.ok(together[index]?.equals(alone), `round ${round}: ${folder} has other bytes than when it is built alone`);
    }
  }
  return { rounds: ROUNDS };
}

const STEPS: readonly Step[] = [
  { name: 'official', check: () => runUnitTests() },
  { name: 'runner', check: checkReports },
  { name: 'link', check: checkLink },
  { name: 'sanitize', check: checkSanitizers },
  { name: 'crash', check: checkCrashReports },
  { name: 'side', check: buildSideBySide },
];

const asked = process.argv.slice(2);
const steps = STEPS.filter(({ name }) => asked.length === 0 || asked.includes(name));
if (steps.length < asked.length) throw new Error(`usage: node judge/vrc/run.ts [${STEPS.map(({ name }) => name).join('|')}]...`);
mkdirSync(WORK, { recursive: true });
await runSteps(steps);
