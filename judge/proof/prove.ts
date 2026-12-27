/* Checks `vrc prove` with the real compiler: that the standard library and an official program are proved, that what is false or
 * damaged is refused, that a program which calls C is proved only from the contracts that someone has accepted, and that an edit is
 * checked again quickly. */
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { officialFolder } from '../../chain/fetch.ts';
import { ensureTranslator } from '../../chain/lib/translator.ts';
import type { Counts } from '../lib/result.ts';
import { REPOSITORY } from '../lib/steps.ts';
import { currentVrc } from '../lib/toolchain.ts';

const WORK = join(REPOSITORY, 'build/proof');
const FIXTURES = join(import.meta.dirname, 'fixtures');

/** The words that go with everything that is proved. */
const STATEMENT = 'proved to MIR; tested below it';

/** The most memory that a step of the library may take, in gigabytes. */
const MOST_GIGABYTES = 14;

/** The most seconds until a crate of 2,000 lines is proved again after an edit in a body. */
const MOST_SECONDS = 30;

/** How often the crate is edited. Others use this computer too, so the fastest one counts. */
const EDITS = 3;

/** How many bytes of a checked program are changed, one at a time, spread over the file. */
const CHANGES = 200;

const vrc = await currentVrc();

/** How a program ended, and all that it wrote. */
interface Ended {
  readonly status: number | null;
  readonly said: string;
}

function run(command: string, args: readonly string[], cwd: string): Ended {
  const { status, stdout, stderr, error } = spawnSync(command, args, { cwd, encoding: 'utf8', maxBuffer: 1 << 26 });
  if (error !== undefined) throw error;
  return { status, said: `${stdout}${stderr}` };
}

/** Proves something that has to be right, and gives what `vrc` said. */
function prove(cwd: string, ...args: readonly string[]): string {
  const { status, said } = run(vrc, ['prove', ...args], cwd);
  process.stdout.write(said);
  assert.equal(status, 0, `vrc prove ${args.join(' ')} failed`);
  assert.ok(said.includes(STATEMENT), 'it says how far the proof goes');
  return said;
}

/** An empty folder to work in. */
function newFolder(name: string): string {
  const folder = join(WORK, name);
  rmSync(folder, { recursive: true, force: true });
  mkdirSync(folder, { recursive: true });
  return folder;
}

/** A copy of a fixture, in which files may be changed. */
function fixture(name: string): string {
  const folder = newFolder(name);
  cpSync(join(FIXTURES, name), folder, { recursive: true });
  return folder;
}

/** Changes some text that a file has once. */
function edit(file: string, before: string | RegExp, after: string): void {
  const text = readFileSync(file, 'utf8');
  assert.equal(text.split(before).length, 2, `${file} has ${before} once`);
  writeFileSync(file, text.replace(before, after));
}

/** Proves the standard library if that wasn't done yet with this compiler. */
function library(): Counts {
  const said = prove(REPOSITORY, '--library');
  const steps = [...said.matchAll(/^(\w+)(?: (\w+))?: ([\d.]+) s, at most ([\d.]+) GB$/gm)];
  const [, seconds, gigabytes] = /^the standard library .*took ([\d.]+) s, at most ([\d.]+) GB$/m.exec(said) ?? [];
  // Two logics, and three steps for each of the seven crates.
  assert.equal(steps.length, 2 + 3 * 7);
  assert.ok(Number(gigabytes) < MOST_GIGABYTES, `it takes ${gigabytes} GB, and may take ${MOST_GIGABYTES}`);
  return { steps: steps.length, seconds: Number(seconds), gigabytes: Number(gigabytes) };
}

/** Proves the official program that copies its input to its output, and gives the folder. */
function proveCat(): string {
  const folder = newFolder('cat');
  symlinkSync(join(officialFolder(), 'rattle/tests/programs/cat'), join(folder, 'cat'));
  const own = { name: 'cat', root: 'cat/src/main.rt', dependencies: ['core', 'std'], edition: 2024, features: [], env: {}, debugAssertions: true, library: false };
  const link = { c: [], frameworks: [], archives: [], bundle: null };
  writeFileSync(join(folder, 'vrc.json'), JSON.stringify({ format: 1, program: 'cat', target: 'aarch64-macos', minimumSystem: '14.4', crates: [own], link, axioms: [] }));
  prove(folder, '--program', 'cat');
  return folder;
}

/** Runs the program that was built from the MIR of the verdict. Its functions have to be those that a build has too. */
function cat(): Counts {
  const folder = proveCat();
  const compared = /: (\d+) items have the MIR that `vrc build` makes of them/.exec(prove(folder, '--program', 'cat', '--compare'));
  const program = join(folder, 'build/proved/cat');
  // More than its buffer of 4,096 bytes, with each value of a byte.
  const input = Buffer.from(Array.from({ length: 100_000 }, (_, index) => (index * 31 + (index >> 8)) & 0xff));
  for (const part of [input, input.subarray(0, 0), input.subarray(0, 4096), input.subarray(0, 4097)]) {
    const { status, stdout } = spawnSync(program, { input: part, maxBuffer: 1 << 26 });
    assert.equal(status, 0);
    assert.ok(stdout.equals(part), `it copies ${part.length} bytes`);
  }
  assert.equal(run('/bin/sh', ['-c', '"$1" < "$1" >&-', 'sh', program], folder).status, 1, 'it says that it could not write');
  return { items: Number(compared?.[1]) };
}

/** A contract that is false gets no theorem, and a file whose bytes were changed gets no program. */
function refuse(): Counts {
  const folder = fixture('contract');
  prove(folder, '--program', 'contract');
  const program = join(folder, 'build/proved/contract');
  assert.equal(run(program, [], folder).status, 7);
  const cases: [before: string, after: string, reason: RegExp][] = [
    ['result ≤ limit', 'result < limit', /error: `clamped` has goals that its tactic doesn't prove\n --> src\/main\.rt:4:1\n[^]*the goal does not follow/],
    ['result ≡ 7', 'result ≡ 8', /error: `main` has goals that its tactic doesn't prove/],
    ['if value > limit { limit }', 'if value > limit { value }', /error: `clamped` has goals that its tactic doesn't prove/],
  ];
  for (const [before, after, reason] of cases) {
    edit(join(folder, 'src/main.rt'), before, after);
    const { status, said } = run(vrc, ['prove', '--program', 'contract'], folder);
    assert.equal(status, 1, `${after} is refused`);
    assert.match(said, reason);
    assert.ok(!said.includes(STATEMENT), 'it claims nothing');
    edit(join(folder, 'src/main.rt'), after, before);
  }
  prove(folder, '--program', 'contract');

  const verdict = readFileSync(join(proveCat(), 'build/proofs/cat.verdict'));
  const translator = ensureTranslator();
  const translate = (bytes: Buffer): Ended => {
    const file = join(WORK, 'changed.verdict');
    writeFileSync(file, bytes);
    return run(translator, ['ir', 'cat', newFolder('modules'), file], WORK);
  };
  assert.deepEqual(translate(verdict), { status: 0, said: '' });
  for (let change = 0; change < CHANGES; change += 1) {
    const changed = Buffer.from(verdict);
    const at = Math.floor((change * (verdict.length - 1)) / (CHANGES - 1));
    changed[at] = (changed[at] ?? 0) ^ (1 << change % 8);
    const { status, said } = translate(changed);
    assert.equal(status, 1, `a change of byte ${at} is refused`);
    assert.match(said, /it changed since it was written/);
  }
  return { contracts: cases.length, bytes: CHANGES };
}

/** Proves programs that call functions of macOS. The verdict of the first takes the contracts of two, and those of the others are
 * refused, each for a reason of its own. */
function foreign(): Counts {
  const folder = newFolder('foreign');
  cpSync(join(import.meta.dirname, 'foreign'), folder, { recursive: true });
  mkdirSync(join(folder, 'src'));
  const program = join(folder, 'build/proved/foreign');
  const use = (name: string): void => {
    cpSync(join(folder, 'programs', `${name}.rt`), join(folder, 'src/main.rt'));
    rmSync(program, { force: true });
  };
  const refused = (...args: readonly string[]): string => {
    const { status, said } = run(vrc, ['prove', '--program', 'foreign', ...args], folder);
    process.stdout.write(said);
    assert.equal(status, 1, 'it is refused');
    assert.ok(!said.includes(STATEMENT) && !existsSync(program), 'it claims nothing, and makes no program');
    return said;
  };

  use('calls');
  const said = prove(folder, '--program', 'foreign', '--compare');
  const axioms = [...said.matchAll(/^axiom (\S+), of the symbol `(\S+)`\n {4}\/\/ Its type is `(.+)`\.$/gm)].map((found) => found.slice(1));
  assert.deepEqual(axioms, [
    ['system::process_id', 'getpid', 'fn() -> i32'],
    ['system::clock::nanoseconds', 'clock_gettime_nsec_np', 'fn(u32) -> u64'],
  ]);
  assert.match(said, /^this is only true if the contracts of these foreign functions are, .*: system::process_id, system::clock::nanoseconds$/m);
  // Node reads the same clock.
  const before = process.hrtime.bigint();
  const { pid, status, stdout } = spawnSync(program, { encoding: 'utf8' });
  const after = process.hrtime.bigint();
  const [id, time] = stdout.trimEnd().split(' ');
  assert.deepEqual([status, id], [0, String(pid)]);
  assert.ok(before < BigInt(time ?? 0) && BigInt(time ?? 0) < after, `${time} is between ${before} and ${after}`);

  const cases: [name: string, reasons: readonly RegExp[]][] = [
    ['unlisted', [
      /^error: the program takes the contract of `foreign::parent_id` as an axiom, .*\n +--> src\/main\.rt:8:13\nnote: .* add `foreign::parent_id` to `axioms`/m,
      /^error: the program takes the contract of `foreign::user_id` as an axiom, .*\n +--> src\/main\.rt:12:13\nnote: .* add `foreign::user_id` to `axioms`/m,
    ]],
    ['callback', [/^error: .* can't have `foreign::callback`, since foreign code may call it, .*\n +--> src\/main\.rt:5:15$/m]],
    ['pointer', [/^error: .* can't have `core::\S+::ExternFn`, since a pointer to a C function has no contract$/m, /^error: .* can't have `foreign::atexit`, since .*\n +--> src\/main\.rt:7:13$/m]],
    ['false_contract', [/^error: `own_id` has goals that its tactic doesn't prove\n +--> src\/main\.rt:6:1$/m]],
  ];
  for (const [name, reasons] of cases) {
    use(name);
    const said = refused();
    for (const reason of reasons) assert.match(said, reason);
  }

  // The same program as the first, but someone has accepted another contract.
  use('calls');
  const [list, manifest] = [join(folder, 'axioms.txt'), join(folder, 'vrc.json')];
  const accepted = readFileSync(list, 'utf8');
  edit(list, 'ensures { pos 0 ', 'ensures { pos 1 ');
  assert.match(refused(), /^error: this verdict takes other axioms than axioms\.txt has[^]*\n- +ensures \{ pos 1 .*\n\+ +ensures \{ pos 0 /m);
  refused('--accept');
  assert.equal(readFileSync(list, 'utf8'), accepted);
  edit(manifest, /"axioms": \[.+\]/, '"axioms": []');
  assert.match(refused(), /^error: the program needs `system::process_id`, which is foreign /m);
  return { axioms: axioms.length, refused: cases.length + 2 };
}

/** Changes a number in a body of the larger fixture, and proves it again. */
function edits(): Counts {
  const folder = fixture('edit');
  prove(folder, 'edited_crate');
  const seconds: number[] = [];
  for (let number = 0; number < EDITS; number += 1) {
    edit(join(folder, 'src/lib.rs'), /let own_step: u64 = \d+;/, `let own_step: u64 = ${4 + number};`);
    const start = performance.now();
    const said = prove(folder, 'edited_crate');
    assert.match(said, /^vrc: theorem of `edited_crate`: /m, 'the crate was proved again');
    seconds.push((performance.now() - start) / 1000);
  }
  const fastest = Math.min(...seconds);
  assert.ok(fastest < MOST_SECONDS, `it takes ${fastest.toFixed(1)} s to prove the crate again, and may take ${MOST_SECONDS}`);
  return { edits: EDITS, seconds: Math.round(fastest * 10) / 10 };
}

/** What can be checked, by the name that `run.ts` takes. */
export const PARTS: ReadonlyMap<string, () => Counts> = new Map([
  ['library', library],
  ['cat', cat],
  ['refuse', refuse],
  ['foreign', foreign],
  ['edit', edits],
]);
