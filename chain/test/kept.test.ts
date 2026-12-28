/* Tests of what is kept of the work of programs, with a script in the place of clang. */
import assert from 'node:assert/strict';
import { chmodSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { after, beforeEach, test } from 'node:test';
import { type CompileChoices, compileSomeModules } from '../lib/clang.ts';
import { IS_KEEPING, KEPT } from '../lib/kept.ts';
import { writeAll } from './lib/files.ts';

const work = mkdtempSync(join(tmpdir(), 'vega-kept-test-'));
after(() => rmSync(work, { recursive: true }));

const LOG = join(work, 'log');
let count = 0;

/** Makes a compiler that notes each file, and whose objects have the flag before `-c` and the text of the file. */
function compiler(name: string, more = ''): string {
  const file = join(work, name);
  writeFileSync(file, `#!/bin/sh
flag=none
while [ "$1" != -c ]; do flag=$1; shift; done
shift
${more}
for file in "$@"; do echo "$(basename "$file")" >> '${LOG}'; { echo "$flag"; cat "$file"; } > "$(basename "$file" .ll).o"; done
`);
  chmodSync(file, 0o755);
  return file;
}

const CLANG = compiler('clang');

/** Compiles modules with these texts, and gives those that the compiler was given and what all objects have. */
async function compile(texts: Readonly<Record<string, string>>, clang = CLANG, flag = '-O1'): Promise<{ readonly compiled: readonly string[]; readonly objects: readonly string[] }> {
  const folder = join(work, String(count++));
  writeAll(folder, texts);
  writeFileSync(LOG, '');
  const choices: CompileChoices = { other: { clang, flags: [flag] } };
  const { objects } = await compileSomeModules(Object.keys(texts).map((name) => join(folder, name)), 'O1', join(folder, 'objects'), choices);
  assert.deepEqual(objects.map((file) => basename(file)), Object.keys(texts).map((name) => name.replace('.ll', '.o')));
  return { compiled: readFileSync(LOG, 'utf8').split('\n').filter((line) => line !== '').toSorted(), objects: objects.map((file) => readFileSync(file, 'utf8')) };
}

beforeEach(() => {
  process.env[KEPT] = join(work, `kept-${count++}`);
  process.env[IS_KEEPING] = 'yes';
});

test('a module is compiled again only if its text, a flag or the compiler is another', async () => {
  const [a, b] = [{ 'a.ll': 'one\n' }, { 'b.ll': 'two\n' }];
  assert.deepEqual(await compile({ ...a, ...b }), { compiled: ['a.ll', 'b.ll'], objects: ['-O1\none\n', '-O1\ntwo\n'] });
  delete process.env[IS_KEEPING];
  assert.deepEqual(await compile({ ...a, ...b }), { compiled: [], objects: ['-O1\none\n', '-O1\ntwo\n'] });
  assert.deepEqual(await compile({ 'a.ll': 'three\n', ...b }), { compiled: ['a.ll'], objects: ['-O1\nthree\n', '-O1\ntwo\n'] });
  assert.deepEqual(await compile(a, CLANG, '-O3'), { compiled: ['a.ll'], objects: ['-O3\none\n'] });
  assert.deepEqual(await compile({ 'c.ll': 'one\n' }), { compiled: ['c.ll'], objects: ['-O1\none\n'] });
  assert.deepEqual(await compile(a, compiler('another', ': another')), { compiled: ['a.ll'], objects: ['-O1\none\n'] });
});

test('what a compiler warns of or refuses is not kept', async () => {
  const module = { 'a.ll': 'one\n' };
  const warns = compiler('warns', 'echo "warning: odd" >&2');
  // It writes an object, and then fails.
  const fails = compiler('fails', "trap 'exit 1' EXIT");
  assert.deepEqual((await compile(module, warns)).compiled, ['a.ll']);
  await assert.rejects(compile(module, fails), /failed/);
  delete process.env[IS_KEEPING];
  assert.deepEqual((await compile(module, warns)).compiled, ['a.ll']);
  await assert.rejects(compile(module, fails), /failed/);
});

test('a run either keeps or takes, and does neither without a folder', async () => {
  const [a, b] = [{ 'a.ll': 'one\n' }, { 'b.ll': 'two\n' }];
  assert.deepEqual((await compile(a)).compiled, ['a.ll']);
  // Whoever measures how long the work takes keeps it, and has to do all of it.
  assert.deepEqual((await compile(a)).compiled, ['a.ll']);
  delete process.env[IS_KEEPING];
  assert.deepEqual((await compile({ ...a, ...b })).compiled, ['b.ll']);
  assert.deepEqual((await compile({ ...a, ...b })).compiled, ['b.ll']);
  const folder = process.env[KEPT] ?? '';
  assert.ok(existsSync(folder));
  delete process.env[KEPT];
  process.env[IS_KEEPING] = 'yes';
  assert.deepEqual((await compile(a)).compiled, ['a.ll']);
  assert.deepEqual((await compile(a)).compiled, ['a.ll']);
});
