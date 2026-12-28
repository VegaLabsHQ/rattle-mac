/* Tests of how the byte test runs its steps, compares their files and tells the result. The compiler itself is tested by
 * `node chain/reproduce.ts`. */
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { setImmediate as nextTurn } from 'node:timers/promises';
import { after, test } from 'node:test';
import { crateSources, officialCrates } from '../crates.ts';
import { officialFolder } from '../fetch.ts';
import { IS_KEEPING, KEPT } from '../lib/kept.ts';
import { packFolder } from '../pack.ts';
import { compareSteps, type Comparison, type Folders, type OfficialStep, officialSteps, resultOf, runStep } from '../reproduce.ts';
import { writeAll } from './lib/files.ts';

const work = mkdtempSync(join(tmpdir(), 'vega-reproduce-test-'));
after(() => rmSync(work, { recursive: true }));

const GIB = 2 ** 30;

const steps = officialSteps(officialCrates(crateSources()), 'IMAGE');

/** A pack with these files, and a folder for what is built. */
function folders(files: Readonly<Record<string, string>>): Folders {
  const folder = mkdtempSync(join(work, 'folders-'));
  const [build, pack] = [join(folder, 'build'), join(folder, 'pack')];
  writeAll(pack, files);
  for (const stage of ['stage2', 'stage5']) mkdirSync(join(build, stage), { recursive: true });
  return { build, pack };
}

function step(file: string, reads: readonly string[] = [], bytes = 0): OfficialStep {
  return { file, reads, bytes, args: [] };
}

/** Runs the byte test itself, with more variables than this process has. */
function runTest(args: readonly string[], variables: Readonly<Record<string, string>> = {}): { readonly stdout: string; readonly stderr: string; readonly status: number | null } {
  return spawnSync(process.execPath, [join(import.meta.dirname, '../reproduce.ts'), ...args], { env: { ...process.env, ...variables }, encoding: 'utf8' });
}

/** Steps that end when the test says so, all with the right file. */
function startByHand(all: readonly OfficialStep[], jobs: number): { readonly started: readonly string[]; readonly startsAfter: (file: string) => Promise<string[]>; readonly comparison: Promise<Comparison> } {
  const { build, pack } = folders(Object.fromEntries(all.map(({ file }) => [file, ''])));
  const started: string[] = [];
  const ends = new Map<string, () => void>();
  const comparison = compareSteps(all, jobs, { build, pack }, ({ file }) => {
    started.push(file);
    return new Promise((resolve) => ends.set(file, resolve));
  });
  const startsAfter = async (file: string): Promise<string[]> => {
    const before = started.length;
    writeFileSync(join(build, file), '');
    ends.get(file)?.();
    await nextTurn();
    return started.slice(before);
  };
  return { started, startsAfter, comparison };
}

test('the steps write all files of both stages, but for the one that only the official linker reads', () => {
  const written = steps.map(({ file }) => file);
  assert.equal(new Set(written).size, written.length);
  assert.deepEqual(['stage2', 'stage5'].map((stage) => written.filter((file) => file.startsWith(`${stage}/`)).length), [628, 837]);
  const packed = ['stage2', 'stage5'].flatMap((stage) => readdirSync(join(packFolder(), stage)).map((name) => `${stage}/${name}`));
  assert.deepEqual(packed.filter((file) => !written.includes(file)), ['stage2/rattle.imports']);
});

test('a step waits for each file that it is given, and may take a part of the memory', () => {
  const written = new Set<string>();
  for (const { file, args, reads, bytes } of steps) {
    const given = args.filter((arg) => /^build\/stage\d\//.test(arg)).map((arg) => arg.replace(/^build\//, ''));
    assert.deepEqual(given, [file, ...reads]);
    assert.ok(reads.every((it) => written.has(it)), `${file} is after what it reads`);
    assert.ok(bytes < GIB, `${file} may take ${bytes} bytes`);
    written.add(file);
  }
});

test('files that differ, are missing or are too many are named, but not those that a wrong one leads to', async () => {
  const { build, pack } = folders({
    'stage2/core.interface': 'items',
    'stage2/core.codegen-interface': 'layouts',
    'stage2/core.object': 'code',
    'stage2/std.interface': 'items',
    'stage2/std.object': 'code',
    'stage5/core.bodies': 'mir',
    'stage5/std.bodies': 'mir',
  });
  const own: Readonly<Record<string, string>> = { 'stage2/core.interface': 'items', 'stage2/core.codegen-interface': 'lay', 'stage2/core.object': 'code and more', 'stage5/core.bodies': 'mxr' };
  const ran: string[] = [];
  const all = ['stage2/core.interface', 'stage2/core.codegen-interface', 'stage2/core.object', 'stage2/std.interface', 'stage5/core.bodies', 'stage5/std.bodies'].map((file) => step(file));
  const { right, problems, skipped } = await compareSteps([...all, step('stage2/std.object', ['stage2/core.interface', 'stage2/std.interface'])], 2, { build, pack }, async ({ file }) => {
    ran.push(file);
    if (file === 'stage5/std.bodies') throw new Error('it crashed');
    if (own[file] !== undefined) writeFileSync(join(build, file), own[file]);
    writeFileSync(join(build, 'stage5/heap.partial'), '');
    return Promise.resolve();
  });
  assert.deepEqual([...right], ['stage2/core.interface']);
  assert.deepEqual(problems.map(({ file, what }) => `${file} ${what}`), [
    "stage2/core.codegen-interface differs from byte 3 on. It has 3 bytes, and the pack's has 7",
    "stage2/core.object differs from byte 4 on. It has 13 bytes, and the pack's has 4",
    'stage2/std.interface is missing',
    "stage5/core.bodies differs from byte 1 on. It has 3 bytes, and the pack's has 3",
    "stage5/std.bodies can't be made. Error: it crashed",
    'stage5/heap.partial is written by no step of the official build',
  ]);
  assert.equal(skipped, 1);
  assert.ok(!ran.includes('stage2/std.object'));
});

test('the files of another compiler have its hash in their first line, and no other difference', async () => {
  const [official, own] = ['0123456789abcdef', 'fedcba9876543210'];
  const { build, pack } = folders({
    'stage5/a.bodies': `rattle ${official} bodies\nmir`,
    'stage5/b.bodies': `rattle ${official} bodies\nmir`,
    'stage5/c.bodies': `rattle ${official} bodies\nmir`,
    'stage5/rattle': 'no such line',
  });
  const files: Readonly<Record<string, string>> = {
    'stage5/a.bodies': `rattle ${own} bodies\nmir`,
    'stage5/b.bodies': `rattle ${official} bodies\nmir`,
    'stage5/c.bodies': `rattle ${own} bodies\nmix`,
    'stage5/rattle': 'no such line',
  };
  const all = Object.keys(files).map((file) => step(file));
  const write = ({ file }: OfficialStep): Promise<void> => Promise.resolve(writeFileSync(join(build, file), files[file] ?? ''));
  const comparison = await compareSteps(all, 1, { build, pack }, write, own);
  assert.deepEqual([...comparison.right], ['stage5/a.bodies', 'stage5/rattle']);
  const problems = comparison.problems.map(({ file, what }) => `${file} ${what}`);
  assert.deepEqual(problems, ["stage5/b.bodies differs from byte 7 on. It has 34 bytes, and the pack's has 34", "stage5/c.bodies differs from byte 33 on. It has 34 bytes, and the pack's has 34"]);
  assert.deepEqual(resultOf(all, comparison).lines, [...problems, 'stage5 2/4']);
});

test('steps that nothing can start are an error, not a result', async () => {
  const never = compareSteps([step('stage2/a', ['stage2/b'])], 1, folders({ 'stage2/a': '' }), () => Promise.resolve());
  await assert.rejects(never, /1 steps read files that no step writes/);
});

test('as many steps run at once as are allowed, and each only once what it reads is there', async () => {
  const [a, b, c, d, e, f] = ['stage2/a', 'stage2/b', 'stage2/c', 'stage2/d', 'stage2/e', 'stage2/f'] as const;
  const { started, startsAfter, comparison } = startByHand([step(a), step(b, [a]), step(c, [b]), step(d), step(e), step(f)], 3);
  assert.deepEqual(started, [a, d, e]);
  assert.deepEqual([await startsAfter(d), await startsAfter(e), await startsAfter(f)], [[f], [], []]);
  assert.deepEqual([await startsAfter(a), await startsAfter(b), await startsAfter(c)], [[b], [c], []]);
  const { right, problems, skipped } = await comparison;
  assert.deepEqual({ right: [...right], problems, skipped }, { right: [d, e, f, a, b, c], problems: [], skipped: 0 });
});

test('steps that run at once may take 6 GiB together, however many are allowed', async () => {
  const [a, b, c, d] = ['stage2/a', 'stage2/b', 'stage2/c', 'stage2/d'] as const;
  const { started, startsAfter, comparison } = startByHand([step(a, [], 4 * GIB), step(b, [], 3 * GIB), step(c, [], 2 * GIB), step(d, [], GIB)], 15);
  assert.deepEqual(started, [a, c]);
  assert.deepEqual([await startsAfter(c), await startsAfter(a), await startsAfter(d), await startsAfter(b)], [[d], [b], [], []]);
  assert.equal((await comparison).right.size, 4);
});

test('a step runs in the folder of the build, within its limits', async () => {
  const cwd = mkdtempSync(join(work, 'step-'));
  const own = step('stage2/a', [], 200 * 2 ** 20);
  await runStep('/bin/sh', cwd, { ...own, args: ['-c', 'ulimit -t > seconds'] }, 'sources');
  assert.equal(readFileSync(join(cwd, 'seconds'), 'utf8'), '900\n');
  // This ends by itself too, so that it does no harm if the limit doesn't hold.
  const fill = 'const all = []; for (let i = 0; i < 400; i++) all.push(Buffer.alloc(2 ** 20, 1));';
  await assert.rejects(runStep(process.execPath, cwd, { ...own, args: ['--eval', fill] }, 'sources'), /it may take 900\.0 s, 0\.21 GB/);
});

test('a step is not made again if the compiler, the sources and all that it reads are the same', async () => {
  const cwd = mkdtempSync(join(work, 'kept-'));
  writeAll(cwd, { 'build/stage2/a': 'one', one: 'cp "$2" "$4"; echo x >> count; echo "$2" > "$6"\n', other: 'cp "$2" "$4"; echo x >> count; echo "$2" > "$6" # other\n' });
  const script = (name: string): string => {
    const file = join(cwd, `${name}-compiler-${Math.random()}`);
    writeFileSync(file, `#!/bin/sh\n${readFileSync(join(cwd, name), 'utf8')}`, { mode: 0o755 });
    return file;
  };
  // Each file has a new name each time, since its hash is only read once.
  const make = async (compiler: string, text: string, sources: string, profile = 'profile', more: readonly string[] = []): Promise<string> => {
    const [own, read, output, references] = [mkdtempSync(join(cwd, 'own-')), 'stage2/a', 'build/stage2/b', 'build/stage2/b.references'];
    writeAll(own, { 'build/stage2/a': text, 'compiler/cli/rattle/profile.txt': profile });
    const args = ['-', `build/${read}`, '--output', output, '--references-output', references, '--profile', 'compiler/cli/rattle/profile.txt', ...more];
    await runStep(compiler, own, { ...step('stage2/b', [read], 200 * 2 ** 20), args }, sources);
    const made = readFileSync(join(own, output), 'utf8');
    assert.equal(readFileSync(join(own, references), 'utf8'), `build/${read}\n`);
    return `${made} ${existsSync(join(own, 'count')) ? 'made' : 'kept'}`;
  };
  [process.env[KEPT], process.env[IS_KEEPING]] = [join(cwd, 'all'), 'yes'];
  try {
    assert.equal(await make(script('one'), 'one', 'sources'), 'one made');
    delete process.env[IS_KEEPING];
    assert.equal(await make(script('one'), 'one', 'sources'), 'one kept');
    assert.equal(await make(script('one'), 'one', 'sources', 'another'), 'one made');
    assert.equal(await make(script('one'), 'one', 'sources', 'profile', ['-O3']), 'one made');
    assert.equal(await make(script('one'), 'two', 'sources'), 'two made');
    assert.equal(await make(script('one'), 'one', 'others'), 'one made');
    assert.equal(await make(script('other'), 'one', 'sources'), 'one made');
  } finally {
    delete process.env[KEPT];
    delete process.env[IS_KEEPING];
  }
});

test('the result is only a pass if each file is right and there is no other', () => {
  const [a, b] = ['stage2/a', 'stage5/b'] as const;
  const all = [step(a), step(b, [a])];
  assert.deepEqual(resultOf(all, { right: new Set([a, b]), problems: [], skipped: 0 }), { lines: ['stage2 1/1, stage5 1/1'], result: { result: 'pass', counts: { stage2: 1, stage5: 1 } } });
  assert.deepEqual(resultOf(all, { right: new Set(), problems: [{ file: a, what: 'is missing' }], skipped: 1 }), {
    lines: ['stage2/a is missing', '1 files were not made, since they are made of these', 'stage2 0/1, stage5 0/1'],
    result: { result: 'fail', reason: '1 files are wrong, the first is stage2/a', counts: { stage2: 0, stage5: 0 } },
  });
  assert.equal(resultOf(all, { right: new Set([a, b]), problems: [{ file: 'stage5/c', what: 'is new' }], skipped: 0 }).result.result, 'fail');
});

test('the line of another compiler is only expected of one that is given', () => {
  const { stderr, status } = runTest(['--other-compiler-line']);
  assert.match(stderr, /Error: --other-compiler-line needs a --compiler/);
  assert.equal(status, 1);
  for (const jobs of ['0', '-1', 'many']) assert.match(runTest(['--jobs', jobs]).stderr, /--jobs/);
});

test('a test that ends early says so in its last line and its exit code, and never builds the proof checker', () => {
  // This home has all that the test reads, but for the library in the store.
  const home = mkdtempSync(join(work, 'home-'));
  mkdirSync(join(home, '.cache/vega'), { recursive: true });
  for (const folder of [packFolder(), officialFolder()]) symlinkSync(folder, join(home, '.cache/vega', basename(folder)));
  const { stdout, status } = runTest([], { HOME: home });
  const reason = "Error: the library of the proof checker isn't built yet with these inputs. Run: node chain/native.ts compiler";
  assert.deepEqual({ last: stdout.trimEnd().split('\n').at(-1), status }, { last: JSON.stringify({ result: 'fail', reason, counts: {} }), status: 1 });
});
