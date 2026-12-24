/* Tests of the patches of the compiler, and of how `chain/patched.ts` finds what they reach. Whole builds are compared by
 * `node chain/patched.ts --compare`. The tests of what the compiler does need the toolchain that this command makes, and are
 * skipped without it. `judge/patched` makes one first, and lets none of them be skipped. */
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { readPins } from '../../pins/pins.ts';
import { crateSources, officialCrates } from '../crates.ts';
import { asWrittenBy, writerOf } from '../lib/compiler-line.ts';
import { applyPatch } from '../lib/folder.ts';
import { compileModules, linkProgram } from '../lib/clang.ts';
import { compileToMir } from '../lib/mir.ts';
import { run, runText } from '../lib/run.ts';
import { ensureTranslator, translateModules } from '../lib/translator.ts';
import { checkReasons } from '../origins.ts';
import { packFolder } from '../pack.ts';
import { compilerPatches, patchSources, reachOf, sourceHash } from '../patched.ts';
import { buildProgram } from '../../judge/lib/build.ts';
import { developmentToolchain, LIBRARY_CRATES, runtimeObjects, type Toolchain } from '../toolchain.ts';
import { writeAll } from './lib/files.ts';
import { compile, type Outcome, PASSED, PROGRAMS, Proofs, type RunStep, startProofs } from './lib/proofs.ts';

const work = mkdtempSync(join(tmpdir(), 'vega-patched-test-'));
after(() => rmSync(work, { recursive: true }));

const REPOSITORY = join(import.meta.dirname, '../..');

/** Where the crate with the hash of the source has that, from the folder of the generated sources. */
const HASH_FILE = 'cli/source-hash/src/lib.rt';

/** The three kinds of conditions that rustc has and the official compiler lacks, for any target. */
const LACKING = /^target_(feature|has_atomic_primitive_alignment)=|^target_has_atomic="128"$/;

/** The toolchain of this worktree, or why the tests that need it can't run. */
function findToolchain(): Toolchain | string {
  try {
    return developmentToolchain();
  } catch (error) {
    return String(error);
  }
}

const found = findToolchain();
const needsCompiler = { skip: typeof found === 'string' && found };

function toolchain(): Toolchain {
  if (typeof found === 'string') throw new Error(found);
  return found;
}

/** The conditions that hold for a target, as rustc prints them. */
function rustcConditions(target: string): string[] {
  // Its version is the one of this repository's `rust-toolchain.toml`.
  return runText('/bin/sh', ['-c', 'cd "$1" && rustc -C panic=abort --print cfg --target "$2"', 'sh', REPOSITORY, target]).split('\n');
}

/** Those of some conditions that hold in a `.rs` crate. Each is on a function, whose name is in the interface if it is there. */
function conditionsHeld(conditions: readonly string[], options: readonly string[]): string[] {
  const root = join(work, 'conditions.rs');
  const output = join(work, 'conditions.interface');
  writeFileSync(root, conditions.map((condition, index) => `#[cfg(${condition})]\npub fn holds_${index}_() {}\n`).join(''));
  const library = LIBRARY_CRATES.flatMap((crate) => ['--interface', join(toolchain().library, `${crate}.interface`)]);
  assert.deepEqual(compile(toolchain().rattle, ['interface', '--crate-name', 'conditions', '--output', output, ...options, ...library, root]), PASSED);
  const names = readFileSync(output, 'latin1');
  return conditions.filter((_, index) => names.includes(`holds_${index}_`));
}

let runStep: RunStep | undefined;
let usual: Proofs | undefined;

function newProofs(name: string, options: readonly string[]): Proofs {
  runStep ??= startProofs(toolchain().rattle, join(work, 'logic'));
  return new Proofs(runStep, join(work, name), options);
}

/** The proofs without options, which most tests share. */
function proofs(): Proofs {
  usual ??= newProofs('proofs', []);
  return usual;
}

function rootOf(crate: string): string {
  return join(PROGRAMS, crate, 'src/main.rt');
}

/** A program that calls the function of `axiom`, with more items and with something more at the start of `main`. */
function variant(name: string, items: string, start: string): string {
  const root = join(work, `${name}.rt`);
  const text = readFileSync(rootOf('axiom'), 'utf8');
  const changed = text.replace('fn main()', `${items}\n\nfn main()`).replace('    if arc4random_uniform', `    ${start}\n    if arc4random_uniform`);
  assert.equal(changed.length, text.length + items.length + start.length + 2 + 5);
  writeFileSync(root, changed);
  return root;
}

/** An import that takes two arrays of this many bytes, and a function that calls it. */
function takeTwo(count: string): string {
  const declared = `#[repr(C)]\nstruct Bytes {\n    all: [u8; ${count}],\n}\n\nunsafe extern "C" {\n    #[total]\n    safe fn take(a: Bytes, b: Bytes);\n}`;
  return `${declared}\n\nfn pass_on(a: Bytes, b: Bytes) {\n    take(a, b);\n}`;
}

/** Proves a program that calls no foreign function, over the files of `core`. */
function provePlain(own: Proofs): void {
  const root = join(work, 'plain.rt');
  writeFileSync(root, 'fn main() -> u8 {\n    42\n}\n');
  assert.deepEqual(own.run('theorem', 'app', [...own.interfaces(), '--contracts', own.file('core.contracts'), root]), PASSED);
}

/** The entry of an item in a file with MIR: its id, its name, and its packed form after the length of that. */
function entryOf(file: Buffer, name: string): Buffer {
  const at = file.indexOf(Buffer.concat([Buffer.of(name.length), Buffer.from(name)]));
  assert.notEqual(at, -1, `the file has ${name}`);
  const end = at + 1 + name.length;
  return file.subarray(at - 8, end + 4 + file.readUInt32LE(end));
}

function axiomsIn(list: Buffer | undefined): string[] {
  return list?.toString().match(/^axiom .*$/gm) ?? [];
}

/** What the crate with the hash of a source has. */
function hashFile(hash: string): string {
  return `#![dialect(Rust)]\npub const HASH: &[u8] = b"${hash}";\n`;
}

/** The lines of a build file that name libraries. */
function buildFile(...libraries: readonly string[]): string {
  return libraries.map((library) => `        "//library/${library}",\n`).join('');
}

/** A patch that changes the one line of a file. */
function lineChange(path: string): string {
  return `--- a/${path}\n+++ b/${path}\n@@ -1 +1 @@\n-one\n+two\n`;
}

function refusal(reason: string): Outcome {
  return { status: 1, said: `error: ${reason}\n` };
}

/** What a step says of a file that was made with other options for a crate. */
function otherOptions(crate: string): RegExp {
  return new RegExp(`was made with another \`--feature\`, .*\`--env\` or \`--cfg-target\` for \`${crate}\` than this step has`);
}

test('the hash of the official source is the one that the official build wrote', () => {
  assert.equal(readFileSync(join(packFolder(), 'generated', HASH_FILE), 'utf8'), hashFile(sourceHash(crateSources())));
});

test('the patches give the pinned source, and reach ten crates', () => {
  const patched = patchSources(join(work, 'source'), compilerPatches());
  const { sourceHash: pinned } = readPins().patched;
  assert.equal(sourceHash(patched), pinned);
  assert.equal(readFileSync(join(patched.generated, HASH_FILE), 'utf8'), hashFile(pinned));
  assert.deepEqual(reachOf(crateSources(), patched), {
    changed: ['cli', 'compiler_source', 'driver', 'expansion', 'prover', 'rattle'],
    above: ['elaborate', 'link_versions', 'resolve', 'typeck'],
  });
  assert.equal(officialCrates(patched).length, 209);
});

test('a crate is reached by a change of its sources or its build file, and so are all above it', () => {
  const files = {
    'library/core/BUILD.bazel': '',
    'library/core/src/lib.rt': 'core',
    'library/low/BUILD.bazel': '',
    'library/low/src/lib.rt': 'low',
    'library/middle/BUILD.bazel': buildFile('low'),
    'library/middle/src/lib.rt': 'middle',
    'library/other/BUILD.bazel': '',
    'library/other/src/lib.rt': 'other',
    'compiler/cli/rattle/BUILD.bazel': buildFile('middle', 'other'),
    'compiler/cli/rattle/src/main.rt': 'top',
  };
  const tree = (name: string, changes: Readonly<Record<string, string>>): { rattle: string; generated: string } => {
    writeAll(join(work, name), { ...files, ...changes });
    return { rattle: join(work, name), generated: join(work, 'nothing') };
  };
  const official = tree('official', {});
  assert.deepEqual(reachOf(official, tree('same', {})), { changed: [], above: [] });
  assert.deepEqual(reachOf(official, tree('source', { 'library/low/src/deep/more.rt': 'new' })), { changed: ['low'], above: ['middle', 'rattle'] });
  assert.deepEqual(reachOf(official, tree('build', { 'library/other/BUILD.bazel': buildFile('low') })), { changed: ['other'], above: ['rattle'] });
  assert.deepEqual(reachOf(official, tree('notes', { 'library/low/src/notes.md': 'not compiled' })), { changed: [], above: [] });
});

test('a patch is applied to a folder that is in a repository too, or is refused', () => {
  const repository = join(work, 'repository');
  const patch = join(work, 'own.patch');
  writeAll(repository, { 'build/copy/own/file.txt': 'one\n', 'official/file.txt': 'one\n' });
  run('git', ['init', '--quiet', repository]);
  const copy = join(repository, 'build/copy');
  symlinkSync(join(repository, 'official'), join(copy, 'linked'));
  writeFileSync(patch, lineChange('own/file.txt'));
  applyPatch(copy, patch);
  assert.equal(readFileSync(join(copy, 'own/file.txt'), 'utf8'), 'two\n');
  assert.throws(() => applyPatch(copy, patch), /patch does not apply/);
  writeFileSync(patch, lineChange('linked/file.txt'));
  assert.throws(() => applyPatch(copy, patch), /beyond a symbolic link/);
  assert.equal(readFileSync(join(repository, 'official/file.txt'), 'utf8'), 'one\n');
});

test('each official file that a patch changes needs one reason below the heading of that patch', () => {
  const heading = '### `1.patch`\n\n';
  const patch = 'A reason.\n\ndiff --git a/rattle/a.rt b/rattle/a.rt\n--- a/rattle/a.rt\ndiff --git a/rattle/b.rt b/rattle/b.rt\n';
  const other = 'diff --git a/rattle/b.rt b/rattle/b.rt\n';
  const reasons = `${heading}- \`rattle/a.rt\`: one\n- \`rattle/b.rt\`: two\n`;
  assert.equal(checkReasons(reasons, { '1.patch': patch }), 2);
  assert.equal(checkReasons(`${reasons}\n### \`2.patch\`\n\n- \`rattle/b.rt\`: three\n`, { '1.patch': patch, '2.patch': other }), 3);
  assert.throws(() => checkReasons(reasons, { '1.patch': patch, '2.patch': other }), /:\nno reason: 2\.patch: rattle\/b\.rt$/);
  assert.throws(() => checkReasons(`${heading}- \`rattle/a.rt\`: one\n- \`rattle/b.rt\`: \n`, { '1.patch': patch }), /:\nno reason: 1\.patch: rattle\/b\.rt$/);
  assert.throws(() => checkReasons(`${reasons}- \`rattle/c.rt\`: three\n`, { '1.patch': patch }), /:\nno such change, or twice: 1\.patch: rattle\/c\.rt$/);
  assert.throws(() => checkReasons(`${reasons}- \`rattle/a.rt\`: again\n`, { '1.patch': patch }), /:\nno such change, or twice: 1\.patch: rattle\/a\.rt$/);
});

test('only the hash in the first line of a file says which compiler wrote it', () => {
  const [one, two] = ['0123456789abcdef', 'fedcba9876543210'];
  const file = Buffer.concat([Buffer.from(`rattle ${one} codegen-interface\n`), Buffer.of(0xff, 0), Buffer.from(`rattle ${one} bodies\n`), Buffer.alloc(100, 0xe9)]);
  const other = asWrittenBy(two, file);
  assert.deepEqual([writerOf(file), writerOf(other)], [one, two]);
  assert.deepEqual(other, Buffer.concat([Buffer.from(`rattle ${two}`), file.subarray(`rattle ${one}`.length)]));
  for (const text of ['', 'rattle', `rattle ${one}`, `rattle ${one}bodies\n`, `\nrattle ${one} bodies\n`, '\x7fELF']) {
    assert.deepEqual([asWrittenBy(two, Buffer.from(text)).toString(), writerOf(Buffer.from(text))], [text, undefined]);
  }
});

test('a toolchain is refused if its compiler lacks a patch', () => {
  const { sourceHash: pinned } = readPins().patched;
  const folder = join(work, 'toolchain');
  assert.throws(() => developmentToolchain(folder), /toolchain is missing\. Run: node chain\/patched\.ts$/);
  writeAll(folder, { 'library/core.interface': 'rattle 178810e5606b0129 interface\n' });
  assert.throws(() => developmentToolchain(folder), new RegExp(`the compiler of the source 178810e5606b0129, and not of ${pinned}, which pins\\.json has\\. Run: node chain/patched\\.ts$`));
  writeAll(folder, { 'library/core.interface': `rattle ${pinned} interface\n` });
  assert.equal(developmentToolchain(folder).rattle, join(folder, 'bin/rattle'));
});

test('each cfg of a target says what rustc says, but for three kinds that the compiler lacks', needsCompiler, () => {
  const [mac, linux] = ['aarch64-apple-darwin', 'x86_64-unknown-linux-gnu'].map(rustcConditions);
  assert.ok(mac !== undefined && linux !== undefined);
  const all = [...new Set([...mac, ...linux, 'windows', 'target_os = "ios"', 'target_vendor = "pc"', 'target_arch = "wasm32"'])];
  const held = conditionsHeld(all, ['--cfg-target', 'aarch64-macos']);
  assert.deepEqual(held.toSorted(), mac.filter((condition) => !LACKING.test(condition)).toSorted());
  assert.ok(['target_os="macos"', 'target_arch="aarch64"', 'target_vendor="apple"', 'unix'].every((condition) => held.includes(condition)));
  // The official compiler is for no libc.
  const official = linux.filter((condition) => !LACKING.test(condition)).map((condition) => (condition === 'target_env="gnu"' ? 'target_env=""' : condition));
  for (const options of [[], ['--cfg-target', 'x86_64-linux'], ['--cfg-target', 'aarch64-macos', '--cfg-target', 'x86_64-linux']]) {
    assert.deepEqual(conditionsHeld(all, options).toSorted(), official.toSorted());
  }
});

test('a cfg asks for the same target wherever it is, and a program has that of its manifest', needsCompiler, async () => {
  const [source, folder] = [join(PROGRAMS, 'cfg'), join(work, 'cfg')];
  mkdirSync(folder);
  const [byRustc, byVrc, forLinux] = ['by-rustc', 'by-vrc', 'for-linux'].map((name) => join(folder, name));
  assert.ok(byRustc !== undefined && byVrc !== undefined && forLinux !== undefined);
  runText('/bin/sh', ['-c', 'cd "$1" && rustc --edition 2024 -o "$2" "$3"', 'sh', REPOSITORY, byRustc, join(source, 'src/main.rs')]);
  await buildProgram({ manifest: join(source, 'vrc.json'), level: 'O1', out: byVrc });
  assert.equal(runText(byVrc, []), runText(byRustc, []));

  // No manifest has the other target. The code runs here all the same.
  const { library } = toolchain();
  const [name, bodies, modules] = ['conditions', join(folder, 'bodies'), join(folder, 'modules')];
  await compileToMir(toolchain(), { name, folder: source, root: 'src/main.rs', options: ['--cfg-target', 'x86_64-linux'], bodies });
  await translateModules(ensureTranslator(), name, modules, [...LIBRARY_CRATES.map((crate) => join(library, `${crate}.bodies`)), bodies]);
  const { objects } = await compileModules(modules, 'O1', join(folder, 'objects'));
  await linkProgram({ name, inputs: [...objects, ...runtimeObjects(toolchain())], level: 'O1', out: forLinux });
  assert.equal(runText(forLinux, []), 'linux x86_64 unknown false');
});

test('a build of all crates at once has the target too', needsCompiler, () => {
  const root = join(work, 'built.rs');
  const output = join(work, 'built');
  // Only a program for a Mac has the call of a macro that is not there.
  writeFileSync(root, '#[cfg(target_os = "macos")]\nmac_only!();\n\nfn main() {}\n');
  const build = (options: readonly string[]): Outcome => compile(toolchain().rattle, ['build', '--unproved', '--crate-name', 'app', '--output', output, ...options, `app=${root}`]);
  assert.equal(build([]).status, 0);
  assert.equal(build(['--cfg-target', 'x86_64-linux']).status, 0);
  const { status, said } = build(['--cfg-target', 'aarch64-macos']);
  assert.equal(status, 1);
  assert.match(said, /^error: no macro named `mac_only` is in scope\n/);
});

test('another target is refused', needsCompiler, () => {
  for (const target of ['aarch64-linux', 'macos', '']) {
    const outcome = compile(toolchain().rattle, ['interface', '--crate-name', 'a', '--output', join(work, 'a'), '--cfg-target', target, 'a.rs']);
    assert.deepEqual(outcome, refusal(`expected x86_64-linux or aarch64-macos, and found \`${target}\``));
  }
});

test('a program that calls no foreign function takes no axiom for one, and has its MIR without', needsCompiler, () => {
  const own = proofs();
  provePlain(own);
  const refused = refusal('the program calls no foreign function, so it takes no `--image`, and no `--axiom` for foreign code\n\nfound 1 error');
  assert.deepEqual(own.verdict(['--mir', '--axiom', 'app']), refused);
  assert.deepEqual([own.written('app.verdict'), own.written('app.verdict.axioms')], [undefined, undefined]);
  assert.deepEqual(own.verdict(['--mir']), PASSED);
  assert.ok(own.written('app.verdict')?.includes('\x09app::main'));
});

test('a verdict writes the MIR of a program that calls C, and lists its one axiom', needsCompiler, () => {
  const own = proofs();
  provePlain(own);
  assert.deepEqual(own.verdict(['--mir']), PASSED);
  const official = own.written('app.verdict') ?? Buffer.of();
  const root = rootOf('axiom');
  assert.deepEqual(own.prove(root), PASSED);
  const { status, said } = own.verdict(['--mir', '--axiom', 'app']);
  assert.equal(status, 0, said);
  const list = own.written('app.verdict.axioms');
  assert.equal(said, `note: ${String(list)}`);
  assert.deepEqual(axiomsIn(list), ['axiom app::arc4random_uniform, of the symbol `arc4random_uniform`']);
  assert.match(said, /\/\/ Its type is `fn\(u32\) -> u32`\.\n[^]* requires \{ 0 < bound \}\n +ensures \{ result < bound \};\n/);

  assert.deepEqual(own.run('mir', 'app', [...own.interfaces(), root]), PASSED);
  const plain = own.written('app.mir') ?? Buffer.of();
  const main = entryOf(plain, 'app::main');
  const imported = entryOf(plain, 'app::arc4random_uniform');
  const crossing = entryOf(plain, /generated_[0-9a-f]{16}/.exec(plain.toString('latin1'))?.[0] ?? 'the crossing');
  assert.ok(crossing.includes('\x12arc4random_uniform'), 'the crossing has the symbol');
  // First come the limit on types and the id of `main`. Then there are three crates, each with a list of functions and one of
  // declarations: this one, `core` of which nothing is left, and the imports.
  const crates = Buffer.concat([Buffer.of(128, 0, 0, 0), main.subarray(0, 8), Buffer.of(3), Buffer.of(1), main, Buffer.of(0), Buffer.of(0, 0), Buffer.of(1), imported, Buffer.of(1), crossing]);
  const mir = own.written('app.verdict') ?? Buffer.of();
  assert.deepEqual(mir.subarray(0, crates.length), crates);
  // The rest is an empty list of hints, as in a verdict that the patches leave alone, and the checksum of the file.
  const [rest, checksum] = [mir.subarray(crates.length), 8];
  assert.ok(rest.length > checksum && rest.length < 64);
  assert.deepEqual(rest.subarray(0, -checksum), official.subarray(-rest.length, -checksum));

  // With `--bodies` it has the hints that are in that file. Only those have the name of the adapter.
  assert.deepEqual(own.run('bodies', 'app', [...own.interfaces(), root]), PASSED);
  assert.equal(own.verdict(['--mir', '--axiom', 'app', '--bodies', own.file('app.bodies')]).status, 0);
  const hinted = own.written('app.verdict') ?? Buffer.of();
  assert.deepEqual(hinted.subarray(0, crates.length), crates);
  assert.deepEqual([mir, hinted].map((file) => file.includes('app::arc4random_uniform::adapter')), [false, true]);
});

test('the axioms of the logic are in the list too, and there is no list without the MIR', needsCompiler, () => {
  const own = proofs();
  assert.deepEqual(own.prove(rootOf('axiom')), PASSED);
  assert.equal(own.verdict(['--mir', '--axiom', 'app', '--axiom', 'Prim.Axiom.lem']).status, 0);
  assert.deepEqual(axiomsIn(own.written('app.verdict.axioms')), ['axiom app::arc4random_uniform, of the symbol `arc4random_uniform`', 'axiom Prim.Axiom.lem, in antt itself']);
  // The list comes first, so it has to go again if the MIR can't be written. The last `--output` counts.
  mkdirSync(own.file('folder'));
  const { status, said } = own.verdict(['--mir', '--axiom', 'app', '--output', own.file('folder')]);
  assert.equal(status, 1);
  assert.match(said, /^note: [^]*\naxiom app::arc4random_uniform, [^]*\nerror: can't write \S+\/folder: Is a directory/);
  assert.equal(own.written('folder.axioms'), undefined);
});

test('a contract that the axioms do not give is refused', needsCompiler, () => {
  const { status, said } = proofs().prove(rootOf('false_contract'));
  assert.equal(status, 1);
  assert.match(said, /the goal does not follow[^]*`known\.arc4random_uniform\.result` = `9`/);
});

test('each import needs an axiom, and is known by its symbol', needsCompiler, () => {
  const own = proofs();
  assert.deepEqual(own.prove(rootOf('unlisted')), PASSED);
  const refused = own.verdict(['--mir', '--axiom', 'app::arc4random_uniform']);
  assert.deepEqual(refused, refusal('the program takes the contract of `app::process_id` as an axiom, and no `--axiom` allows that'));
  assert.deepEqual([own.written('app.verdict'), own.written('app.verdict.axioms')], [undefined, undefined]);
  assert.match(own.verdict(['--mir']).said, /^error: the program needs `app::arc4random_uniform`, which is foreign/);
  assert.equal(own.verdict(['--mir', '--axiom', 'app::arc4random_uniform', '--axiom', 'app::process_id']).status, 0);
  const all = ['axiom app::arc4random_uniform, of the symbol `arc4random_uniform`', 'axiom app::process_id, of the symbol `getpid`'];
  assert.deepEqual(axiomsIn(own.written('app.verdict.axioms')), all);
  assert.ok(own.written('app.verdict')?.includes('\x06getpid'), 'the crossing has the symbol');
});

test('what a verdict with an image refuses is refused without one, in the same words', needsCompiler, () => {
  const own = proofs();
  const pointer = 'unsafe extern "C" {\n    #[total]\n    safe fn atexit(f: extern "C" fn()) -> i32;\n}\n\nfn register(f: extern "C" fn()) -> i32 {\n    atexit(f)\n}';
  const macro = 'macro_rules! import {\n    ($name:ident) => { unsafe extern "C" { #[total] safe fn $name() -> i32; } };\n}\n\nimport!(getpid);';
  const cases: [name: string, items: string, start: string, reason: RegExp][] = [
    ['entry', 'extern "C" fn callback(_x: u8) {}', 'callback(1);', /can't have `app::callback`, since foreign code may call it/],
    ['pointer', pointer, 'let _x = 1u8;', /can't have `core::ExternFn`, since a pointer to a C function has no contract/],
    ['macro', macro, 'let _x = getpid();', /can't have `app::getpid`, since a macro wrote it/],
  ];
  for (const [name, items, start, reason] of cases) {
    assert.deepEqual(own.prove(variant(name, items, start)), PASSED, name);
    const refused = own.verdict(['--mir', '--axiom', 'app']);
    assert.equal(refused.status, 1, name);
    assert.match(refused.said, reason);
    assert.deepEqual(own.verdict(['--image', join(packFolder(), 'image'), '--axiom', 'app']), refused);
    assert.equal(own.written('app.verdict'), undefined);
  }
});

test('an import whose values no call can pass is refused, though the file has no adapter', needsCompiler, () => {
  const own = proofs();
  // Each of the two values may be as large as this, but not both of them.
  assert.deepEqual(own.prove(variant('large', takeTwo('6000000000000000000'), 'let _x = 1u8;')), PASSED);
  assert.deepEqual(own.verdict(['--mir', '--axiom', 'app']), refusal('a value that `app::take` passes to or from foreign code is too large'));
  assert.deepEqual(own.prove(variant('small', takeTwo('600'), 'let _x = 1u8;')), PASSED);
  assert.equal(own.verdict(['--mir', '--axiom', 'app']).status, 0);
});

test('options that a step would not use are refused', needsCompiler, () => {
  const own = proofs();
  const noAxiom = refusal('only a verdict with an `--image` or `--mir` takes an `--axiom` for foreign code');
  assert.deepEqual(own.verdict(['--axiom', 'app']), noAxiom);
  assert.deepEqual(own.prove(rootOf('axiom'), ['--mir', '--axiom', 'app']), noAxiom);
  assert.deepEqual(own.verdict(['--mir', '--image', 'image', '--axiom', 'app']), refusal('only a verdict with no `--image` takes `--mir`'));
  const processor = ['--processor', 'x86-64-v4+vbmi2+vnni+vpopcntdq'];
  assert.deepEqual(own.verdict(['--mir', '--axiom', 'app', ...processor]), refusal('only `theorem`, and a `verdict` with no foreign code, take this `--processor`'));
});

test('a proof is only for the target that it was made for', needsCompiler, () => {
  const target = ['--cfg-target', 'aarch64-macos'];
  const [official, mac] = [proofs(), newProofs('for-mac', target)];
  for (const own of [official, mac]) assert.deepEqual(own.prove(rootOf('axiom')), PASSED);
  assert.match(official.run('verdict', 'app', ['--mir', '--axiom', 'app', ...target, official.file('app.theorem')]).said, otherOptions('app'));
  assert.equal(official.verdict(['--mir', '--axiom', 'app', '--cfg-target', 'x86_64-linux']).status, 0);
  assert.equal(mac.verdict(['--mir', '--axiom', 'app']).status, 0);
  // The program has no `.rs` file, so its MIR is the same for both.
  assert.deepEqual(mac.written('app.verdict'), official.written('app.verdict'));
  // A step that is refused leaves no old output, so this is last.
  assert.match(official.prove(rootOf('axiom'), target).said, otherOptions('core'));
});
