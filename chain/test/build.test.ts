/* Tests of the parts of the compiler's build. The whole is checked by `node chain/native.ts first-programs`. */
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, readlinkSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { after, test } from 'node:test';
import { appleTools } from '../../pins/apple.ts';
import { readPins } from '../../pins/pins.ts';
import { anttInputs, anttKey, type AnttSources } from '../antt.ts';
import { crateSources, officialCrates } from '../crates.ts';
import { officialFolder } from '../fetch.ts';
import { compileC, compileModules, inBatches, linkProgram } from '../lib/clang.ts';
import { availableBytes, readWrapper, runHeavy, takeLock, withHeavyLock } from '../lib/heavy.ts';
import { inParallel, measureTogether, runMeasured, splitReport } from '../lib/measure.ts';
import { runText } from '../lib/run.ts';
import { LIBRARY_CRATES, writeToolchain } from '../toolchain.ts';
import { writeAll } from './lib/files.ts';

const work = mkdtempSync(join(tmpdir(), 'vega-build-test-'));
after(() => rmSync(work, { recursive: true }));

/** The lines of a lock file that say where a crate comes from, and with which checksum. */
function originsIn(lockFile: string): string[] {
  return readFileSync(lockFile, 'utf8').split('\n').filter((line) => /^(source|checksum) = /.test(line));
}

/** The settings of a manifest's profile for a release, without the comments and without the profile of build scripts. */
function profileOf(file: string): string[] {
  const own = /^\[profile\.release\]\n([^[]*)/m.exec(readFileSync(file, 'utf8'))?.[1] ?? '';
  return own.split('\n').filter((line) => line !== '' && !line.startsWith('#'));
}

test('a measured program gives its time and memory, and only what it wrote itself', async () => {
  const cost = await runMeasured('/bin/sleep', ['0.2']);
  assert.ok(cost.seconds >= 0.2 && cost.seconds < 60, `${cost.seconds} s`);
  assert.ok(cost.bytes > 100_000 && cost.bytes < 100_000_000, `${cost.bytes} bytes`);
  const report = '        0.50 real         0.20 user         0.10 sys\n             1000  maximum resident set size\n';
  assert.deepEqual(splitReport(`warning: slow\n${report}`), { own: 'warning: slow\n', cost: { seconds: 0.5, bytes: 1000 } });
  // A program may itself be a run of `time`.
  assert.equal(splitReport(`${report}${report}`).own, report);
  assert.equal(splitReport(`no line end${report}`).own, 'no line end');
  assert.throws(() => splitReport('nothing'), /gave no report/);
});

test('the warnings of a measured program that succeeds are passed on, unless they are not wanted', () => {
  const runs = ["['-c', 'echo a warning >&2']", "['-c', 'echo another >&2'], { isQuiet: true }"].map((rest) => `await runMeasured('/bin/sh', ${rest});\n`);
  const script = `import { runMeasured } from ${JSON.stringify(join(import.meta.dirname, '../lib/measure.ts'))};\n${runs.join('')}`;
  const { stderr, status } = spawnSync(process.execPath, ['--input-type=module-typescript', '--eval', script], { encoding: 'utf8' });
  assert.deepEqual({ stderr, status }, { stderr: 'a warning\n', status: 0 });
});

test('a measured program that fails is an error with what it wrote', async () => {
  await assert.rejects(runMeasured('/bin/sh', ['-c', 'echo reason >&2; exit 3']), /exit 3\nfailed: reason$/);
  await assert.rejects(runMeasured('/bin/sh', ['-c', 'kill -SEGV $$']), /failed:/);
  await assert.rejects(runMeasured(join(work, 'absent'), []), /absent/);
  await assert.rejects(runMeasured('/usr/bin/true', [], { cwd: join(work, 'absent') }), /ENOENT/);
});

test('a measured program is ended at its limits', async () => {
  const limits = { seconds: 1, bytes: 200 * 2 ** 20 };
  // These end by themselves too, so that they do no harm if a limit doesn't hold.
  const fill = 'const all = []; for (let i = 0; i < 400; i++) all.push(Buffer.alloc(2 ** 20, 1));';
  const spin = 'const end = Date.now() + 20_000; while (Date.now() < end);';
  for (const script of [fill, spin]) {
    await assert.rejects(runMeasured(process.execPath, ['--eval', script], { limits }), /\nfailed after \d+\.\d s, 0\.\d\d GB \(it may take 1\.0 s, 0\.21 GB\): /);
  }
  const { seconds } = await runMeasured('/bin/sh', ['-c', 'test "$1" = "two words"', 'sh', 'two words'], { limits });
  assert.ok(seconds < 60);
});

test('no more programs run at once than allowed, and the results keep their order', async () => {
  let running = 0;
  let most = 0;
  const results = await inParallel([30, 10, 20, 0, 5], 2, async (time) => {
    most = Math.max(most, ++running);
    await sleep(time);
    running--;
    return time * 2;
  });
  assert.deepEqual(results, [60, 20, 40, 0, 10]);
  assert.equal(most, 2);
  const ended: number[] = [];
  const failing = inParallel([1, 2, 3, 4], 2, async (item) => {
    await sleep(item * 10);
    ended.push(item);
    if (item === 1) throw new Error('one failed');
  });
  await assert.rejects(failing, /^Error: one failed$/);
  assert.deepEqual(ended, [1, 2], 'the second ends before the error is thrown, and the others never start');
  const cost = await measureTogether(2, () => Promise.resolve([5, 7, 6].map((bytes) => ({ seconds: 100, bytes }))));
  assert.equal(cost.bytes, 13);
  assert.ok(cost.seconds < 100);
});

test('only one process has the lock of heavy work, and it is taken over from one that is gone', () => {
  const lock = join(work, 'heavy.lock');
  assert.equal(takeLock('first', lock), undefined);
  assert.match(readlinkSync(lock), new RegExp(`^${process.pid}\\|\\d{10}\\|first$`));
  assert.equal(takeLock('second', lock), readlinkSync(lock));
  rmSync(lock);
  const { pid } = spawnSync('/usr/bin/true');
  symlinkSync(`${pid}|1798000000|antt`, lock);
  assert.equal(takeLock('third', lock), undefined);
  assert.match(readlinkSync(lock), new RegExp(`^${process.pid}\\|\\d{10}\\|third$`));
  assert.throws(() => takeLock('fourth', join(work, 'absent/heavy.lock')), /ENOENT/);
});

test('the lock is there while heavy work runs, and gone however that ends', async () => {
  const lock = join(work, 'held.lock');
  assert.equal(await withHeavyLock('fine', () => Promise.resolve(readlinkSync(lock).split('|')[2]), lock), 'fine');
  assert.throws(() => readlinkSync(lock), /ENOENT/);
  await assert.rejects(withHeavyLock('bad', () => Promise.reject(new Error('it failed')), lock), /it failed/);
  assert.throws(() => readlinkSync(lock), /ENOENT/);
});

test('heavy work is started with the wrapper of the computer, once there is memory', async () => {
  const [wrapper, log, file] = [join(work, 'wrapper'), join(work, 'wrapper.log'), join(work, 'heavy-wrapper.json')];
  assert.deepEqual(readWrapper(file), []);
  writeFileSync(file, JSON.stringify([wrapper, '--wait']));
  assert.deepEqual(readWrapper(file), [wrapper, '--wait']);
  for (const text of ['{}', '[]', '["wrapper"]', `["${wrapper}", 1]`]) {
    writeFileSync(file, text);
    assert.throws(() => readWrapper(file), /heavy-wrapper\.json must be a list of words that starts with the absolute path/);
  }
  writeFileSync(wrapper, `#!/bin/sh\necho "$@" > '${log}'\n`, { mode: 0o755 });
  await runHeavy(1, 'program', ['one', 'two'], {}, [wrapper, '--wait']);
  assert.equal(readFileSync(log, 'utf8'), '--wait program one two\n');
  writeFileSync(wrapper, '#!/bin/sh\nexit 1\n', { mode: 0o755 });
  await assert.rejects(runHeavy(1, 'program', [], {}, [wrapper, '--wait']), /can't start one: .*wrapper --wait$/);
  const alone = join(work, 'alone.log');
  await runHeavy(1, '/bin/sh', ['-c', `echo "$@" > '${alone}'`, 'sh', 'one', 'two'], {}, []);
  assert.equal(readFileSync(alone, 'utf8'), 'one two\n');
  const counts = ['Pages free: 1.', 'Pages active: 10.', 'Pages inactive: 200.', 'Pages speculative: 3000.', 'Pages wired down: 40000.', 'Pages purgeable: 500000.'];
  const text = ['Mach Virtual Memory Statistics: (page size of 16384 bytes)', ...counts].join('\n');
  assert.equal(availableBytes(text), 503_201 * 16384);
  assert.throws(() => availableBytes(text.replace('Pages inactive', 'Pages resting')), /gave no counts/);
});

test('a program does not say where its objects were when it was linked', async () => {
  const folder = join(work, 'with debug information');
  writeAll(folder, { 'main.c': 'int main(void) { return 0; }\n' });
  const { objects } = await compileC([join(folder, 'main.c')], ['-g'], join(folder, 'objects'));
  const out = join(folder, 'program');
  await linkProgram({ name: 'program', inputs: objects, level: 'O2', out });
  // `strings` doesn't look at the part of a program where the linker writes this.
  assert.ok(!readFileSync(out).includes(folder));
  assert.ok(readFileSync(objects[0] ?? '').includes(folder), 'the object has the folder');
});

test('modules are batched in their order, up to a size', () => {
  const files = [4, 4, 1, 20, 3, 3].map((bytes, index) => ({ path: `${index}`, bytes }));
  assert.deepEqual(inBatches(files, 8), [['0', '1'], ['2', '3'], ['4', '5']]);
  assert.deepEqual(inBatches([], 8), []);
});

test('a program has the same bytes wherever it is put, a UUID, the stack and the oldest system', async () => {
  const modules = join(work, 'modules');
  // The product and the sum are each rounded, so they must not become one operation.
  const source = ['define i32 @main(i32 %n, ptr %args) {', '  %x = sitofp i32 %n to double', '  %y = fmul double %x, %x', '  %z = fadd double %y, 0.5', '  %r = fptosi double %z to i32', '  ret i32 %r', '}'];
  writeAll(modules, { 'main.ll': `target triple = "arm64-apple-macosx14.4.0"\n${source.join('\n')}\n`, 'notes.txt': 'not a module' });
  const { bin } = appleTools();
  for (const level of ['O1', 'O2', 'O3'] as const) {
    const { objects } = await compileModules(modules, level, join(work, `objects-${level}`));
    assert.deepEqual(objects, [join(work, `objects-${level}`, 'main.o')]);
    const files = ['first', 'folder/second'].map((name) => join(work, `linked-${level}`, name));
    for (const out of files) {
      mkdirSync(dirname(out), { recursive: true });
      await linkProgram({ name: 'program', inputs: objects, level, out });
    }
    const [first = '', second = ''] = files;
    assert.ok(readFileSync(first).equals(readFileSync(second)), level);
    assert.equal(spawnSync(first, ['one more argument']).status, 4);
    const commands = runText(join(bin, 'otool'), ['-l', first]);
    assert.match(commands, /cmd LC_UUID/);
    assert.match(commands, /cmd LC_MAIN\n +cmdsize \d+\n +entryoff \d+\n +stacksize 67108864$/m);
    assert.match(commands, new RegExp(`minos ${readPins().tools.minimumMacos}$`, 'm'));
    assert.match(runText(join(bin, 'llvm-objdump'), ['-d', first]), /\tfmul\t[^]*\tfadd\t/);
    assert.deepEqual(readdirSync(dirname(first)).toSorted(), ['first', 'folder']);
  }
  // For a release, the linker optimizes all modules together, so their objects are LLVM's bitcode.
  const magicOf = (level: string): string => readFileSync(join(work, `objects-${level}`, 'main.o')).toString('hex', 0, 4);
  assert.deepEqual(['O1', 'O2', 'O3'].map(magicOf), ['cffaedfe', 'cffaedfe', 'dec0170b']);
});

test('a library is only used again if nothing that decides it has changed', () => {
  const repository = join(work, 'repository');
  const own = join(import.meta.dirname, '../..');
  for (const folder of ['antt-link', 'patches']) cpSync(join(own, folder), join(repository, folder), { recursive: true });
  const [official, pack] = [join(work, 'official'), join(work, 'pack')];
  writeAll(official, { 'rattle/bazel/rust.bzl': '    "-Cone=1",\n    "-Ctwo=2",\n' });
  writeAll(pack, { 'stage2/antt.shims': 'fn shim() {}\n' });
  const pins = readPins();
  const sources: AnttSources = { repository, official, pack, pins };
  const inputs = anttInputs(sources);
  assert.deepEqual(inputs.variables, { RUSTFLAGS: '-Cone=1 -Ctwo=2', RUSTC_WRAPPER: '', MACOSX_DEPLOYMENT_TARGET: pins.tools.minimumMacos, SOURCE_DATE_EPOCH: '0' });
  const keys = new Set([anttKey(inputs)]);
  assert.equal(anttKey(anttInputs(sources)), anttKey(inputs));
  const isNew = (changed: AnttSources, what: string): void => {
    const key = anttKey(anttInputs(changed));
    assert.ok(!keys.has(key), what);
    keys.add(key);
  };
  const { tools, apple } = pins;
  isNew({ ...sources, pins: { ...pins, official: { ...pins.official, tree: 'other' } } }, 'source');
  isNew({ ...sources, pins: { ...pins, tools: { ...tools, nightly: 'other' } } }, 'nightly');
  isNew({ ...sources, pins: { ...pins, tools: { ...tools, minimumMacos: '15.0' } } }, 'oldest system');
  isNew({ ...sources, pins: { ...pins, apple: apple && { ...apple, sha256: 'other' } } }, 'Apple tools');
  const files = [
    ...['Cargo.toml', 'Cargo.lock', 'src/lib.rs', 'facade/Cargo.toml'].map((file) => join(repository, 'antt-link', file)),
    join(repository, 'patches/antt-macos.patch'),
    join(official, 'rattle/bazel/rust.bzl'),
    join(pack, 'stage2/antt.shims'),
  ];
  for (const file of files) {
    writeFileSync(file, `${readFileSync(file, 'utf8')}// "-Cthree=3"\n`);
    isNew(sources, file);
  }
});

test('the library is built as the official image is', () => {
  const own = join(import.meta.dirname, '../../antt-link/Cargo.toml');
  const official = profileOf(join(officialFolder(), 'rattle/bootstrap/image/Cargo.toml'));
  assert.ok(official.includes('overflow-checks = true') && official.includes('package.antt-appendvec.debug-assertions = true'));
  assert.deepEqual(profileOf(own), official);
  assert.match(readFileSync(own, 'utf8'), /^mimalloc = \{ version = "0\.1\.52", features = \["v2"\] \}$/m);
});

test("the library takes no crate from outside that AnTT's own lock file lacks", () => {
  const known = new Set(originsIn(join(officialFolder(), 'antt/Cargo.lock')));
  const own = originsIn(join(import.meta.dirname, '../../antt-link/Cargo.lock'));
  assert.ok(own.length > 0);
  assert.deepEqual(own.filter((line) => !known.has(line)), []);
});

test("the library's crates are all that std needs, each after its dependencies", () => {
  const crates = officialCrates(crateSources(), 'library/std');
  assert.deepEqual([...LIBRARY_CRATES].toSorted(), crates.map((crate) => crate.name).toSorted());
  const positions = new Map<string, number>(LIBRARY_CRATES.map((name, index) => [name, index]));
  const place = (name: string): number => positions.get(name) ?? Number.NaN;
  for (const { name, dependencies } of crates) for (const below of dependencies) assert.ok(place(below) < place(name), `${below} comes before ${name}`);
});

test('a toolchain takes the place of the old one only when all of it is there', () => {
  const parts = join(work, 'parts');
  const folder = join(work, 'toolchain');
  const library = LIBRARY_CRATES.flatMap((crate) => ['interface', 'codegen-interface', 'bodies'].map((kind) => `library/${crate}.${kind}`));
  writeAll(parts, { rattle: 'compiler', vrc: 'builder', 'start.o': 'object', ...Object.fromEntries(library.map((path) => [path, path])) });
  const make = (): unknown => writeToolchain(folder, { rattle: join(parts, 'rattle'), vrc: join(parts, 'vrc'), runtime: [join(parts, 'start.o')], library: join(parts, 'library') });
  writeAll(folder, { 'library/old.bodies': 'old' });
  rmSync(join(parts, 'library/std.bodies'));
  assert.throws(make, /std\.bodies/);
  assert.ok(existsSync(join(folder, 'library/old.bodies')));
  writeAll(parts, { 'library/std.bodies': 'library/std.bodies' });
  make();
  assert.ok(!existsSync(join(folder, 'library/old.bodies')));
  for (const [path, text] of [...library.map((it) => [it, it]), ['bin/rattle', 'compiler'], ['bin/vrc', 'builder'], ['runtime/start.o', 'object']]) assert.equal(readFileSync(join(folder, path ?? ''), 'utf8'), text);
  for (const path of ['plain.rt', 'protocol.rt', 'with_io.rt', 'proofs/Lib.antt']) assert.ok(existsSync(join(folder, 'harness', path)), path);
  assert.ok(!existsSync(join(folder, 'harness/BUILD.bazel')));
  assert.deepEqual(JSON.parse(readFileSync(join(folder, 'manifest.json'), 'utf8')), { format: 1, development: true });
});
