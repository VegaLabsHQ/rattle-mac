/* Tests of the program that runs programs, `judge/mir/batch.c`: what it tells of each, and that none can take too much. */
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { compileC, compileRuntime } from '../../chain/lib/clang.ts';
import { buildBatch, readRuns, type Run } from '../mir/lib/programs.ts';

const GOOD = ['returns', 'reads', 'traps', 'illegal', 'faults', 'overflows', 'maps', 'prints', 'starts', 'repeats', 'waits'];
const ENDLESS = ['endless1', 'endless2', 'endless3', 'endless4', 'endless5'];

const work = mkdtempSync(join(tmpdir(), 'vega-batch-test-'));
after(() => rmSync(work, { recursive: true }));

test('each program runs twice, on two kinds of stack, and within limits', async () => {
  const own = await compileC([join(import.meta.dirname, 'lib/programs.c')], ['-Wno-infinite-recursion', '-Wno-uninitialized'], join(work, 'programs'));
  const runtime = (await compileRuntime(join(work, 'runtime'))).objects.filter((file) => !file.endsWith('/start.o'));
  const runs = new Map<string, Run[]>();
  // Those that end have as long as the judge gives them, since a busy computer may need more than a second for one. The others take all of
  // their time in any case.
  for (const { names, seconds } of [{ names: GOOD, seconds: 60 }, { names: [...ENDLESS, 'last'], seconds: 1 }]) {
    const folder = join(work, names[0] ?? '');
    mkdirSync(folder);
    const executable = await buildBatch({ names, objects: [...own.objects, ...runtime], level: 'O1', jobs: 1, work: folder });
    const results = join(folder, 'results');
    writeFileSync(join(folder, 'repeats.input'), 'two\nlines');
    const { status, stderr } = spawnSync(executable, [results, String(seconds), folder], { encoding: 'utf8', input: 'not for the programs' });
    assert.deepEqual([status, stderr], [0, '']);
    const read = Map.groupBy(readRuns(readFileSync(results)), ({ name }) => name);
    assert.deepEqual([...read.keys()], names);
    for (const [name, all] of read) runs.set(name, all);
  }
  const endsOf = (name: string): string[] => (runs.get(name) ?? []).map(({ stack, ended, output }) => `${stack} ${ended} ${output.length}`);
  const both = (rest: string): string[] => [`00 ${rest}`, `a5 ${rest}`];

  assert.deepEqual(endsOf('returns'), both('7 32'));
  // What the first run prints is that byte everywhere, and so is what the second prints.
  assert.deepEqual(endsOf('reads'), both('0 16'));
  assert.deepEqual((runs.get('reads') ?? []).map(({ output }) => output.toString('hex', 8)), ['00'.repeat(8), 'a5'.repeat(8)]);
  // SIGTRAP is 5, SIGILL is 4 and SIGSEGV is 11.
  assert.deepEqual(endsOf('traps'), both('133 16'));
  assert.deepEqual(endsOf('illegal'), both('132 0'));
  assert.deepEqual(endsOf('faults'), both('139 0'));
  // This is what an abort is, as the official compiler has it.
  assert.deepEqual(endsOf('overflows'), both('133 0'));
  assert.deepEqual(endsOf('maps'), both('1 0'));
  assert.deepEqual(endsOf('prints'), both(`output ${16 << 20}`));
  assert.deepEqual(endsOf('starts'), both('threads 0'));
  // Each run reads the file from its start, and a program without a file reads nothing.
  assert.deepEqual((runs.get('repeats') ?? []).map(({ ended, output }) => `${ended} ${output}`), ['0 two\nlines', '0 two\nlines']);
  assert.deepEqual(endsOf('waits'), both('0 0'));
  // One that ran out of time isn't run again, and after five such the others aren't run at all.
  for (const name of ENDLESS) assert.deepEqual(endsOf(name), ['00 time 0']);
  assert.deepEqual(endsOf('last'), both('skipped 0'));
});
