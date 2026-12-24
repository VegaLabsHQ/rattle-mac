/* Tests of the runtime: builds the programs of `runtime/test/` three times, and runs each test in its own process.
 * usage: node runtime/test.ts [test]...
 * Without a name, it runs them all. The first build is as a release is, and the other two have a sanitizer each. */
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { after, before, suite, test } from 'node:test';
import { run, runText } from '../chain/lib/run.ts';
import { appleTools, ensurePinnedApple } from '../pins/apple.ts';
import { readPins } from '../pins/pins.ts';
import { findNeeds, namesFromElsewhere, NEEDS_FILE, SOURCES } from './needs.ts';

const RUNTIME = import.meta.dirname;
const BUILD = join(RUNTIME, '../build/runtime-test');
const { clang, ld, sdk } = appleTools();

const COMMON = ['-isysroot', sdk, `-mmacosx-version-min=${readPins().tools.minimumMacos}`, '-ffp-contract=off', '-g', '-Wall', '-Wextra', '-Werror'];
const LINK = [`--ld-path=${ld}`, '-Wl,-stack_size,0x4000000'];

const BUILDS = [
  { name: 'plain', flags: ['-O3', '-flto=thin', '-Wl,-dead_strip'] },
  { name: 'address', flags: ['-O1', '-fsanitize=address'] },
  { name: 'thread', flags: ['-O1', '-fsanitize=thread'] },
];

/** The sanitizers name a function by starting `atos`, which waits forever in a session without a screen. */
const ENV = { PATH: '/usr/bin:/bin', TMPDIR: tmpdir(), RUNTIME_TEST: 'a=b', ASAN_OPTIONS: 'symbolize=0', TSAN_OPTIONS: 'symbolize=0' };

/** How a test ends, unless it is with the exit code 0. */
const ENDINGS: Readonly<Record<string, { readonly status?: number; readonly signal?: NodeJS.Signals; readonly text?: RegExp }>> = {
  exit_code: { status: 42 },
  stack_overflow: { signal: 'SIGTRAP', text: /^fatal: the stack overflowed\n$/ },
  thread_stack_overflow: { signal: 'SIGTRAP', text: /^fatal: the stack overflowed\n$/ },
  large_frame_overflow: { signal: 'SIGTRAP', text: /^fatal: the stack overflowed\n$/ },
  heap_overflow: { signal: 'SIGTRAP', text: /^fatal: the heap overflowed\n$/ },
  blocked_heap_overflow: { signal: 'SIGTRAP', text: /^fatal: the heap overflowed\n$/ },
  large_type: { signal: 'SIGTRAP', text: /^fatal: a type is too large or too deep\n$/ },
  many_tables: { signal: 'SIGTRAP', text: /^fatal: too many tables\n$/ },
  panic: { signal: 'SIGILL', text: /^$/ },
  blocked_panic: { signal: 'SIGILL', text: /^$/ },
  wild_pointer: { signal: 'SIGSEGV', text: /^$/ },
  enter_exit: { status: 17 },
  enter_exit_on_stack: { status: 18 },
  enter_early: { signal: 'SIGILL', text: /^fatal: C called the program before its `main` began\n$/ },
};
/** What a test is started with, after its name. */
const ARGUMENTS: Readonly<Record<string, readonly string[]>> = { inputs: ['', 'two words'] };

/** The tests to run, or none for all of them. */
const PICKED = process.argv.slice(2).map((name) => name.replaceAll('-', '_'));

/** The longest that a test may take. The slowest needs a tenth of it. */
const TIMEOUT = 20 * 60 * 1000;

before(() => {
  ensurePinnedApple();
  mkdirSync(BUILD, { recursive: true });
});

const work = mkdtempSync(join(tmpdir(), 'vega-runtime-test-'));
after(() => rmSync(work, { recursive: true }));

function build(name: string, flags: readonly string[]): string {
  const program = join(BUILD, name);
  const tests = readdirSync(join(RUNTIME, 'test')).filter((file) => file.endsWith('.c'));
  run(clang, [...COMMON, ...LINK, ...flags, ...SOURCES, ...tests.map((file) => join(RUNTIME, 'test', file)), '-o', program]);
  return program;
}

for (const { name, flags } of BUILDS) {
  test(name, async (t) => {
    const program = build(name, flags);
    const names = runText(program, [], { env: ENV }).split('\n');
    assert.deepEqual(Object.keys({ ...ENDINGS, ...ARGUMENTS }).filter((one) => !names.includes(one)), [], 'each name above is a test');
    assert.deepEqual(PICKED.filter((one) => !names.includes(one)), [], 'each name on the command line is a test');
    for (const one of PICKED.length === 0 ? names : PICKED) {
      await t.test(one, (t) => {
        const cwd = mkdtempSync(join(work, `${name}-${one}-`));
        const result = spawnSync(program, [one, ...(ARGUMENTS[one] ?? [])], { cwd, env: ENV, encoding: 'utf8', timeout: TIMEOUT, killSignal: 'SIGKILL' });
        rmSync(cwd, { recursive: true });
        const { status = null, signal = null, text } = ENDINGS[one] ?? { status: 0 };
        assert.deepEqual({ status: result.status, signal: result.signal }, { status, signal }, result.stderr);
        assert.doesNotMatch(result.stderr, /Sanitizer/);
        if (text !== undefined) assert.match(result.stderr, text);
        else if (result.stderr !== '') t.diagnostic(result.stderr.trim());
      });
    }
  });
}

/** What clang calls on its own to guard the stack, in any C program. No header declares these. */
const FROM_CLANG = ['__chkstk_darwin', '__stack_chk_fail', '__stack_chk_guard'];

/** The names that some C files take from elsewhere, and that no SDK header which they include declares. */
function findUndeclared(files: readonly string[]): string[] {
  const objects = files.map((file) => join(work, `${basename(file)}.o`));
  const declared = new Set<string>();
  files.forEach((file, i) => {
    run(clang, [...COMMON, '-Os', '-c', file, '-o', objects[i] ?? '']);
    // The preprocessor says which file each line is from.
    let isFromSdk = false;
    for (const line of run(clang, [...COMMON, '-E', file]).toString().split('\n')) {
      const marker = /^# \d+ "(.*?)"/.exec(line);
      if (marker !== null) isFromSdk = (marker[1] ?? '').startsWith(`${sdk}/`);
      else if (isFromSdk) for (const [name] of line.matchAll(/\b[A-Za-z_]\w*/g)) declared.add(name);
    }
  });
  return namesFromElsewhere(objects).filter((name) => !declared.has(name) && !FROM_CLANG.includes(name));
}

suite('names', () => {
  test('every name that the runtime needs is in a header of the SDK', () => {
    assert.deepEqual(findUndeclared(SOURCES), ['rattle_main']);
  });
  test('translate knows every name that the runtime needs', async () => {
    assert.equal(readFileSync(NEEDS_FILE, 'utf8'), await findNeeds(), 'to write the list anew, run: node runtime/needs.ts');
  });
  test('a private name of macOS is found', () => {
    const file = join(work, 'private.c');
    writeFileSync(file, '#include <unistd.h>\nlong __getdirentries64(int, char *, unsigned long, long *);\nlong list(char *to) { long at; return __getdirentries64(dup(0), to, 9, &at); }\n');
    assert.deepEqual(findUndeclared([file]), ['__getdirentries64']);
  });
});
