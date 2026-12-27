/* Tests of the patch that writes which parameters are references beside the MIR, from the source to the LLVM IR and to what the
 * program does. The tests of the translator have the types that LLVM is told nothing of. */
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { crateSources, officialCrates } from '../crates.ts';
import { compileModules, type Level, linkProgram } from '../lib/clang.ts';
import { runMeasured } from '../lib/measure.ts';
import { compileInterface, compileToMir, type CrateInterface } from '../lib/mir.ts';
import { runText } from '../lib/run.ts';
import { ensureTranslator, translateModules } from '../lib/translator.ts';
import { LIBRARY_CRATES, runtimeObjects } from '../toolchain.ts';
import { needsCompiler, toolchain } from './lib/compiler.ts';
import { compile, type Outcome, PROGRAMS } from './lib/proofs.ts';

const work = mkdtempSync(join(tmpdir(), 'vega-references-test-'));
after(() => rmSync(work, { recursive: true }));

const ROOT = 'src/main.rs';

/** The MIR of a crate, and what is beside it. */
interface Compiled {
  readonly bodies: string;
  readonly references: string;
}

const optionsFor = (name: string): string[] => ['--cfg-target', 'aarch64-macos', '--edition', `${name}/2024`];

async function compileCrate(name: string, folder: string, root: string, crates: readonly CrateInterface[] = []): Promise<Compiled> {
  const compiled = { bodies: join(work, `${name}.bodies`), references: join(work, `${name}.references`) };
  await compileToMir(toolchain(), { name, folder, root, options: optionsFor(name), crates, ...compiled });
  return compiled;
}

/** Compiles a crate of one file, which may use others. */
function compileText(name: string, text: string, crates: readonly CrateInterface[] = []): Promise<Compiled> {
  writeFileSync(join(work, `${name}.rs`), text);
  return compileCrate(name, work, `${name}.rs`, crates);
}

/** Where the file says whether the crate has the word `unsafe`: after the first line and the checksum of the MIR. */
const wordAt = (file: Buffer): number => file.indexOf('\n') + 1 + 8;

function hasUnsafe({ references }: Compiled): boolean {
  const file = readFileSync(references);
  const word = file[wordAt(file)];
  assert.ok(word === 0 || word === 1);
  return word === 1;
}

/** Makes LLVM IR of a program with the standard library, in a new folder. */
async function translateProgram(name: string, files: readonly string[], folder: string): Promise<string> {
  const library = LIBRARY_CRATES.map((crate) => join(toolchain().library, `${crate}.bodies`));
  await translateModules(ensureTranslator(), name, folder, [...library, ...files]);
  return folder;
}

async function outputAt(level: Level, name: string, modules: string): Promise<string> {
  const { objects } = await compileModules(modules, level, `${modules}-${level}`);
  const out = `${modules}-${level}.out`;
  await linkProgram({ name, inputs: [...objects, ...runtimeObjects(toolchain())], level, out });
  return runText(out, []);
}

/** What the parameters of each function of a crate have in LLVM IR, but for their types, their names and what every parameter may
 * have. */
function wordsIn(modules: string, crate: string): Map<string, string[]> {
  const text = readdirSync(modules).filter((file) => file.endsWith('.ll')).map((file) => readFileSync(join(modules, file), 'utf8')).join('\n');
  const defined = text.matchAll(new RegExp(`^define [^@]*@"[0-9a-f]+\\.${crate}::([^"]+)"\\((.*?)\\) nounwind`, 'gm'));
  return new Map([...defined].map(([, name = '', parameters = '']) => [name, parameters.split(', ').map((one) => one.split(' ').slice(1, -1).filter((said) => !USUAL.has(said)).join(' '))]));
}

/** These follow from the types in MIR. */
const USUAL = new Set(['noundef', 'nonnull', 'zeroext', 'signext']);

/** The two ways that a pointer to a type of this size and alignment is told of. */
const unique = (size: number, align: number): string => `noalias dereferenceable(${size}) align ${align}`;
const shared = (size: number, align: number): string => `noalias readonly dereferenceable(${size}) align ${align}`;

/** What LLVM is told of the functions of `patches/tests/references`. */
const TOLD: Readonly<Record<string, readonly string[]>> = {
  unique_number: [unique(4, 4)],
  shared_number: [shared(4, 4)],
  unique_pair: [unique(16, 8)],
  shared_array: [shared(6, 2)],
  unique_vec: [unique(24, 8)],
  shared_box_of_cell: [shared(8, 8)],
  shared_unique: [shared(8, 8)],
  unique_slice: ['noalias align 4', ''],
  shared_slice: ['noalias readonly align 8', ''],
  shared_text: ['noalias readonly align 1', ''],
  second: ['', unique(1, 1), ''],
  'impl-Shape-for-Pair::grow': [unique(16, 8), ''],
  'impl-Shape-for-Pair::size': [shared(16, 8)],
  // Its first parameter is what the closure has captured. The others come as one tuple, which is no reference.
  'main::closure-1::FnMut::call_mut': [unique(8, 8), ''],
};

/** Those of which it is told nothing. */
const UNTOLD = ['shared_cell', 'unique_cell', 'shared_ref_cell', 'shared_variant', 'shared_cells', 'shared_atomic', 'shared_mutex', 'unique_pinned', 'in_pin', 'unique_future', 'shared_waker', 'shared_unit', 'in_struct', 'unique_dyn', 'raw'];

test('LLVM is told of each reference in a crate, and of nothing else', needsCompiler, async () => {
  const folder = join(PROGRAMS, 'references');
  const compiled = await compileCrate('references', folder, ROOT);
  assert.equal(hasUnsafe(compiled), false);
  const without = join(work, 'without.bodies');
  await compileToMir(toolchain(), { name: 'references', folder, root: ROOT, options: optionsFor('references'), bodies: without });
  assert.deepEqual(readFileSync(without), readFileSync(compiled.bodies), 'the MIR is the same with that file');

  const modules = await translateProgram('references', [compiled.bodies, compiled.references], join(work, 'references'));
  const words = wordsIn(modules, 'references');
  for (const [name, expected] of Object.entries(TOLD)) assert.deepEqual(words.get(name), expected, name);
  for (const name of UNTOLD) assert.ok(words.get(name)?.every((said) => said === ''), `${name}: ${String(words.get(name))}`);
  assert.ok([unique(4, 4), unique(2, 2)].includes(words.get('unique_any')?.[0] ?? ''), 'a generic function has the size of its argument');

  const byRustc = join(work, 'by-rustc');
  runText('rustc', ['--edition', '2024', '-o', byRustc, join(folder, ROOT)]);
  const expected = runText(byRustc, []);
  assert.equal(await outputAt('O1', 'references', modules), expected);
  assert.equal(await outputAt('O3', 'references', modules), expected);
});

test('a crate has the word if any code that is compiled has it', needsCompiler, async () => {
  const makes = 'macro_rules! make { ($it:expr) => { unsafe { $it } } }\n';
  const cases: Readonly<Record<string, readonly [has: boolean, text: string]>> = {
    block: [true, 'pub fn f(it: *const u8) -> u8 { unsafe { *it } }'],
    function: [true, 'pub unsafe fn f() {}'],
    implementation: [true, 'pub struct Own(*const u8);\nunsafe impl Send for Own {}'],
    attribute: [true, '#[unsafe(no_mangle)]\npub extern "C" fn vega_own() {}'],
    foreign: [true, 'unsafe extern "C" { pub safe fn abs(it: i32) -> i32; }'],
    inside: [true, 'pub mod a { pub mod b { pub fn f(it: *const u8) -> u8 { unsafe { *it } } } }'],
    macro_in_a_body: [true, `${makes}pub fn f(it: *const u8) -> u8 { make!(*it) }`],
    macro_of_items: [true, 'macro_rules! make { () => { pub unsafe fn f() {} } }\nmake!();'],
    macro_in_a_macro: [true, `${makes}macro_rules! outer { ($it:expr) => { make!($it) } }\npub fn f(it: *const u8) -> u8 { outer!(*it) }`],
    thread_local: [true, 'use std::cell::Cell;\nthread_local! { static OWN: Cell<u32> = Cell::new(1); }\npub fn f() -> u32 { OWN.get() }'],
    macro_that_nothing_calls: [true, `${makes}pub fn f() {}`],
    condition_that_fails: [false, '#[cfg(target_os = "linux")]\npub fn f(it: *const u8) -> u8 { unsafe { *it } }\npub fn g() {}'],
    comment_and_text: [false, '/// unsafe\npub fn f() -> &\'static str { /* unsafe */ "unsafe" }'],
    longer_word: [false, 'pub fn unsafe_not() {}'],
    macros_of_the_library: [false, 'pub fn f(it: u32) -> Vec<String> { assert!(it > 0); println!("{it}"); vec![format!("{it}")] }'],
    derived: [false, '#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]\npub struct Own { a: u8, b: u64 }'],
    // The compiler gives each program an allocator, which has the word.
    program: [false, 'fn main() {}'],
    program_with_a_block: [true, 'fn main() { let it = 1; println!("{}", unsafe { *&raw const it }); }'],
  };
  const said = await Promise.all(Object.entries(cases).map(async ([name, [, text]]) => [name, hasUnsafe(await compileText(name, text))]));
  assert.deepEqual(Object.fromEntries(said), Object.fromEntries(Object.entries(cases).map(([name, [has]]) => [name, has])));
});

test('what a macro of another crate writes is in the crate that calls it', needsCompiler, async () => {
  // The other tests have the macro in the same file, whose own text has the word.
  const macros = '#[macro_export]\nmacro_rules! read { ($it:expr) => { unsafe { *$it } } }\n#[macro_export]\nmacro_rules! same { ($it:expr) => { $it } }\n#[macro_export]\nmacro_rules! item { () => { pub unsafe fn made() {} } }\n';
  writeFileSync(join(work, 'made.rs'), macros);
  const made: CrateInterface = { types: join(work, 'made.rti'), layouts: join(work, 'made.rtc') };
  await compileInterface(toolchain(), { name: 'made', folder: work, root: 'made.rs', options: optionsFor('made') }, made);
  const cases: Readonly<Record<string, readonly [has: boolean, text: string]>> = {
    from_function: [true, 'pub fn f(it: *const u8) -> u8 { made::read!(it) }'],
    from_generic: [true, 'pub fn f<T: Copy>(it: *const T) -> T { made::read!(it) }'],
    from_method: [true, 'pub struct Own(u8);\nimpl Own { pub fn f(&self, it: *const u8) -> u8 { made::read!(it) + self.0 } }'],
    from_default_method: [true, 'pub trait Own { fn f(&self, it: *const u8) -> u8 { made::read!(it) } }'],
    from_closure: [true, 'pub fn f(it: *const u8) -> u8 { let read = |it: *const u8| made::read!(it); read(it) }'],
    from_inner_function: [true, 'pub fn f(it: *const u8) -> u8 { fn read(it: *const u8) -> u8 { made::read!(it) } read(it) }'],
    from_coroutine: [true, 'pub async fn f(it: &u8) -> u8 { made::read!(&raw const *it) }'],
    from_constant: [true, 'pub const OWN: u8 = { let it = 1u8; made::read!(&raw const it) };'],
    from_array_length: [true, 'pub fn f() -> [u8; { let it = 1usize; made::read!(&raw const it) }] { [1] }'],
    from_other_macro: [true, 'pub fn f(it: *const u8) -> String { format!("{}", made::read!(it)) }'],
    from_item: [true, 'made::item!();'],
    without_the_word: [false, 'pub fn f(it: u8) -> u8 { made::same!(it) }'],
  };
  const said = await Promise.all(Object.entries(cases).map(async ([name, [, text]]) => [name, hasUnsafe(await compileText(name, text, [made]))]));
  assert.deepEqual(Object.fromEntries(said), Object.fromEntries(Object.entries(cases).map(([name, [has]]) => [name, has])));
});

/** Runs a crate with the official interpreter, which looks at no file but the MIR, and gives what the program prints. */
async function interpret(name: string, folder: string, root: string): Promise<string> {
  const { rattle, library } = toolchain();
  const sources = crateSources();
  const own = join(work, `${name}-mir`);
  mkdirSync(own);
  const step = async (crate: string, dependencies: readonly string[], options: readonly string[], file: string, cwd: string): Promise<string> => {
    const output = join(own, `${crate}.mir`);
    const used = dependencies.flatMap((it) => ['--interface', join(library, `${it}.interface`), '--codegen-interface', join(library, `${it}.codegen-interface`)]);
    await runMeasured(rattle, ['mir', '--library-crates', LIBRARY_CRATES.join(','), '--crate-name', crate, '--output', output, ...options, ...used, file], { cwd });
    return output;
  };
  const standard = officialCrates(sources, 'library/std').map((crate) => step(crate.name, crate.dependencies, [], crate.root, sources.rattle));
  const files = await Promise.all([...standard, step(name, ['core', 'std'], ['--edition', `${name}/2024`], root, folder)]);
  return runText(rattle, ['interpret', '--crate-name', name, '--output', join(own, 'ended'), ...files]);
}

/** The hash that ends each part of a file, for a part shorter than 32 bytes. `translate/src/file.rs` has all of it. */
function shortChecksum(part: Buffer): Buffer {
  const [forWord, forState] = [0xd6b1_4c93_7e25_a8f7n, 0x8f3a_d52c_69e4_1b7dn];
  const mix = (state: bigint, word: bigint): bigint => {
    const mixed = state ^ BigInt.asUintN(64, word * forWord);
    return BigInt.asUintN(64, (BigInt.asUintN(64, mixed << 29n) | (mixed >> 35n)) * forState);
  };
  assert.ok(part.length < 32);
  const padded = Buffer.concat([part, Buffer.alloc(32 - part.length)]);
  const lanes = [0, 8, 16, 24].map((at) => mix(forState, padded.readBigUInt64LE(at)));
  const sum = Buffer.alloc(8);
  sum.writeBigUInt64LE(lanes.reduce(mix, BigInt(part.length)));
  return sum;
}

test('two `&mut` to one place do in each build what they do in the official interpreter', needsCompiler, async () => {
  const folder = join(PROGRAMS, 'overlapping');
  const expected = await interpret('overlapping', folder, ROOT);
  assert.match(expected, /^2 \d+ \[.+\]$/);
  const compiled = await compileCrate('overlapping', folder, ROOT);
  assert.ok(hasUnsafe(compiled));
  const modules = await translateProgram('overlapping', [compiled.bodies, compiled.references], join(work, 'overlapping'));
  for (const said of [...wordsIn(modules, 'overlapping').values()].flat()) assert.doesNotMatch(said, /noalias|readonly/);
  assert.equal(await outputAt('O1', 'overlapping', modules), expected);
  assert.equal(await outputAt('O3', 'overlapping', modules), expected);

  // The same file, but for the word. LLVM is told what isn't so, and the program does something else. If it didn't, the above
  // would show nothing.
  const file = readFileSync(compiled.references);
  const [line, word] = [file.indexOf('\n') + 1, wordAt(file)];
  assert.deepEqual(shortChecksum(file.subarray(line, word + 1)), file.subarray(word + 1, word + 9));
  file[word] = 0;
  shortChecksum(file.subarray(line, word + 1)).copy(file, word + 1);
  const wrong = join(work, 'wrong.references');
  writeFileSync(wrong, file);
  const told = await translateProgram('overlapping', [compiled.bodies, wrong], join(work, 'wrong'));
  assert.deepEqual(wordsIn(told, 'overlapping').get('write_both'), [unique(4, 4), unique(4, 4)]);
  assert.notEqual(await outputAt('O3', 'overlapping', told), expected);
});

test('the file has a name of its own, and only one step writes it', needsCompiler, () => {
  const root = join(work, 'options.rs');
  writeFileSync(root, 'pub fn f(it: &mut u8) { *it = 1; }\n');
  const output = join(work, 'options.bodies');
  const own = join(work, 'options.references');
  const step = (name: string, to: string, references: string): Outcome => compile(toolchain().rattle, [name, '--crate-name', 'options', '--output', to, '--references-output', references, root]);
  const refusal = (reason: string): Outcome => ({ status: 1, said: `error: ${reason}\n` });
  assert.deepEqual(step('interface', output, own), refusal('only `bodies` takes `--references-output`'));
  assert.deepEqual(step('mir', output, own), refusal('only `bodies` takes `--references-output`'));
  assert.deepEqual(step('bodies', output, output), refusal(`${output} doesn't end in \`.references\``));
  assert.deepEqual(step('bodies', own, own), refusal(`two outputs are ${own}`));
  const input = join(work, 'input.references');
  writeFileSync(input, readFileSync(root));
  const overwritten = compile(toolchain().rattle, ['bodies', '--crate-name', 'options', '--output', output, '--references-output', input, input]);
  assert.deepEqual(overwritten, refusal(`writing ${input} would overwrite an input`));
  assert.deepEqual(readFileSync(input), readFileSync(root));
});
