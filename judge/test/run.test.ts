/* Tests of the judge with items that pass, fail, never end or lie. */
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { readObject } from '../lib/json.ts';
import { readItems } from '../lib/items.ts';
import { runProcess } from '../lib/process.ts';
import { describeBudget } from '../lib/report.ts';
import { fakeRepository, git, judge, judgeCommand, PASS, readPid, runs, until } from './lib/fakes.ts';

const work = mkdtempSync(join(tmpdir(), 'vega-judge-test-'));
after(() => rmSync(work, { recursive: true }));

function folder(): string {
  return mkdtempSync(join(work, 'repository-'));
}

/** What `judge/results/<commit>.json` has for a tier: the result and the reason of each item. */
function storedResults(repository: string, tier: string): Map<unknown, unknown> {
  const { tiers } = readObject(join(repository, 'judge/results', `${git(repository, 'rev-parse', 'HEAD')}.json`));
  const rows: unknown = Object.entries(tiers ?? {}).find(([name]) => name === tier)?.[1];
  assert.ok(Array.isArray(rows));
  return new Map(rows.map((row: { readonly id: string; readonly result: string; readonly reason?: string }) => [row.id, row.reason === undefined ? row.result : `${row.result}: ${row.reason}`]));
}

test('each item is reported as it ended, one that never ends is ended with all that it started, and the exit code is 1', async () => {
  const inner = join(work, 'inner');
  const outer = join(work, 'outer');
  const repository = fakeRepository(folder(), {
    passes: { script: `echo working; ${PASS}` },
    fails: { script: `echo 'what went wrong' >&2; echo '{"result": "fail", "reason": "2 of 3 differ", "counts": {"cases": 3}}'; exit 1` },
    hangs: { script: `sleep 600 & echo $! > '${inner}'; echo $$ > '${outer}'; ${PASS}; wait`, fields: { seconds: 1 } },
    skips: { script: `echo '{"result": "not-run", "reason": "no display"}'` },
    'skips-silently': { script: `echo '{"result": "not-run", "reason": " "}'` },
    lies: { script: `${PASS}; exit 3` },
    crashes: { script: `${PASS}; kill -SEGV $$` },
    'says-nothing': { script: 'echo done' },
    'does-nothing': { script: `echo '{"result": "pass", "counts": {"cases": 0}}'` },
  });
  const { status, output } = judge(repository);
  assert.equal(status, 1, output);
  const results = storedResults(repository, 'quick');
  assert.equal(results.get('passes'), 'pass');
  assert.equal(results.get('fails'), 'fail: 2 of 3 differ');
  assert.equal(results.get('hangs'), 'fail: it took longer than its limit and was ended after 1 s');
  assert.equal(results.get('skips'), 'not-run: no display');
  assert.equal(results.get('skips-silently'), 'fail: it did not run and gave no reason');
  assert.equal(results.get('lies'), 'fail: it ended with exit code 3, though its result is pass');
  assert.match(String(results.get('crashes')), /^fail: .*, though its result is pass$/);
  assert.equal(results.get('says-nothing'), 'fail: the last line of the output is no result');
  assert.equal(results.get('does-nothing'), 'fail: it passed without a count of what it did');
  assert.equal(results.size, 9);
  for (const file of [inner, outer]) assert.equal(runs(await readPid(file)), false, `${file} still runs`);
  assert.match(output, /\nfails: 2 of 3 differ\n[^]*\n {2}what went wrong\n/, 'the output of a failed item is shown');
  assert.match(output, /^passes +pass +0:00 +CPU +0:00 +cases 3$/m);
});

test('the exit code is 0 if nothing has failed, also when an item says why it did not run', () => {
  const repository = fakeRepository(folder(), { passes: { script: `[ "$1" = quickly ] && [ $(ps -o nice= -p $$) -ge 10 ] && ${PASS}` }, skips: { script: `echo '{"result": "not-run", "reason": "no display"}'` } });
  const { status, output } = judge(repository);
  assert.equal(status, 0, output);
  assert.equal(readObject(join(repository, 'judge/results', `${git(repository, 'rev-parse', 'HEAD')}.json`))['isClean'], true);
});

test('what an item leaves running is ended', async () => {
  const left = join(work, 'left');
  const { status, output } = judge(fakeRepository(folder(), { leaves: { script: `sleep 600 & echo $! > '${left}'; ${PASS}` } }));
  assert.equal(status, 0, output);
  assert.equal(runs(await readPid(left)), false);
});

test('when the judge is killed, its item is ended too', async () => {
  const [inner, outer] = [join(work, 'orphan-inner'), join(work, 'orphan-outer')];
  const repository = fakeRepository(folder(), { hangs: { script: `sleep 600 & echo $! > '${inner}'; echo $$ > '${outer}'; wait` } });
  const child = spawn(process.execPath, judgeCommand(repository), { stdio: 'ignore' });
  const pids = [await readPid(inner), await readPid(outer)];
  assert.deepEqual(pids.map(runs), [true, true]);
  child.kill('SIGKILL');
  await once(child, 'exit');
  await until(() => !pids.some(runs), 'the item has ended');
});

test('an item whose judge is killed before anything watches it never starts', async () => {
  const [group, started] = [join(work, 'unwatched-group'), join(work, 'unwatched-started')];
  // The process ends itself where it would start the watcher, which is the second program that it starts. Before that it gives the item a
  // second to start, as it has when the computer is busy.
  const script = `
    import child from 'node:child_process';
    import { existsSync, writeFileSync } from 'node:fs';
    import { syncBuiltinESMExports } from 'node:module';
    const [file, group, started, folder] = process.argv.slice(1);
    const { spawn } = child;
    let count = 0;
    child.spawn = (...args) => {
      count += 1;
      if (count === 2) {
        for (const end = Date.now() + 1000; !existsSync(started) && Date.now() < end; );
        process.kill(process.pid, 'SIGKILL');
      }
      const program = spawn(...args);
      writeFileSync(group, program.pid + '\\n');
      return program;
    };
    syncBuiltinESMExports();
    const { runProcess } = await import(file);
    const command = ['/bin/sh', '-c', 'echo $$ > "$0"; exec sleep 600', started];
    await runProcess({ command, prefix: [], cwd: folder, seconds: 60, output: folder + '/unwatched.out', errors: folder + '/unwatched.err' });`;
  const child = spawn(process.execPath, ['--input-type=module-typescript', '--eval', script, join(import.meta.dirname, '../lib/process.ts'), group, started, work], { stdio: ['ignore', 'ignore', 'inherit'] });
  const [, signal]: unknown[] = await once(child, 'exit');
  assert.equal(signal, 'SIGKILL');
  const leader = await readPid(group);
  try {
    assert.equal(existsSync(started), false, 'the item has started, and nothing ends it');
    await until(() => !runs(leader), 'the program that would start the item has ended');
  } finally {
    if (runs(leader)) process.kill(-leader, 'SIGKILL');
  }
});

test('a pass is stored until an input or the arguments change, for all worktrees, and other results are not', () => {
  const log = join(work, 'stored.log');
  const repository = fakeRepository(folder(), {
    passes: { script: `echo passes >> '${log}'; ${PASS}`, fields: { tiers: { quick: ['quickly'], change: ['slowly'] } } },
    fails: { script: `echo fails >> '${log}'; echo '{"result": "fail", "reason": "bad"}'` },
    skips: { script: `echo skips >> '${log}'; echo '{"result": "not-run", "reason": "no display"}'` },
  });
  const ranIn = (where: string, ...args: readonly string[]): string[] => {
    writeFileSync(log, '');
    judge(where, ...args);
    return readFileSync(log, 'utf8').split('\n').filter((line) => line !== '').toSorted();
  };
  const [all, others] = [['fails', 'passes', 'skips'], ['fails', 'skips']];
  assert.deepEqual(ranIn(repository), all);
  assert.deepEqual(ranIn(repository), others);
  assert.ok(judge(repository).results.includes('passes pass (stored)'));
  assert.deepEqual(ranIn(repository, 'change'), ['passes'], 'the arguments are others');
  writeFileSync(join(repository, 'notes.txt'), 'no input');
  assert.deepEqual(ranIn(repository), others);
  writeFileSync(join(repository, 'source/new.txt'), 'a new file that git does not have yet');
  assert.deepEqual(ranIn(repository), all);
  rmSync(join(repository, 'source/a.txt'));
  assert.deepEqual(ranIn(repository), all);
  git(repository, 'checkout', '--quiet', 'source/a.txt');
  rmSync(join(repository, 'source/new.txt'));
  assert.deepEqual(ranIn(repository), others, 'all inputs are as they were');
  const worktree = `${repository}-worktree`;
  git(repository, 'worktree', 'add', '--quiet', worktree);
  assert.deepEqual(ranIn(worktree), others);
  writeFileSync(join(worktree, 'judge/passes/run.sh'), `echo passes >> '${log}'; echo again; ${PASS}`);
  assert.deepEqual(ranIn(worktree), all, 'the folder of an item is an input of it');
});

test('a pass is not stored if an input changed while the item ran', () => {
  const repository = fakeRepository(folder(), { changes: { script: `echo more >> source/a.txt; ${PASS}` } });
  assert.deepEqual(judge(repository).results, ['changes pass']);
  git(repository, 'checkout', '--quiet', 'source/a.txt');
  assert.deepEqual(judge(repository).results, ['changes pass'], 'the first pass was not one of these inputs');
});

test('the items that took the least time last run first, and one that never ran counts as long as it may take', () => {
  const [slow, fast] = [`sleep 1; echo '{"result": "fail", "reason": "slow"}'`, `echo '{"result": "fail", "reason": "fast"}'`];
  const repository = fakeRepository(folder(), { a: { script: slow, fields: { seconds: 50 } }, b: { script: fast, fields: { seconds: 60 } }, c: { script: fast, fields: { seconds: 40 } } });
  assert.deepEqual(judge(repository).results, ['c fail', 'a fail', 'b fail']);
  assert.equal(judge(repository).results.at(-1), 'a fail');
});

test('an item that measures time runs only when a person asks for that part', () => {
  const repository = fakeRepository(folder(), {
    times: { script: PASS, fields: { tiers: { adoption: [] }, quiet: true } },
    other: { script: PASS, fields: { tiers: { adoption: [] } } },
  });
  const { status, results, output } = judge(repository, 'adoption');
  assert.deepEqual([status, results.toSorted()], [0, ['other pass', 'times not-run']]);
  assert.match(output, /node judge\/run\.ts adoption --part quiet/);
  assert.deepEqual(judge(repository, 'adoption', '--part', 'quiet').results, ['times pass']);
});

test('the command refuses a tier that is not there and one without items', () => {
  const repository = fakeRepository(folder(), { passes: { script: PASS } });
  assert.match(judge(repository, 'nightly').output, /usage: node judge\/run\.ts quick\|change\|adoption/);
  const empty = judge(repository, 'change');
  assert.equal(empty.status, 1);
  assert.match(empty.output, /there is no item in the tier change/);
  writeFileSync(join(repository, 'judge/passes/item.json'), readFileSync(join(repository, 'judge/passes/item.json'), 'utf8').replace('source/', 'sources/'));
  assert.match(judge(repository).output, /judge\/passes\/item\.json: there is no file for the input sources\//);
});

test('an item.json with anything wrong is refused with the reason', () => {
  const wrong: readonly (readonly [Readonly<Record<string, unknown>>, RegExp])[] = [
    [{ id: 'other' }, /"id" must be the name of the folder, item/],
    [{ command: [] }, /"command" must be a list of texts/],
    [{ inputs: [] }, /"inputs" must be a list/],
    [{ input: ['source/'] }, /"input" is no field of an item/],
    [{ tiers: { nightly: [] } }, /"tiers" must have lists of texts, for quick, change, adoption/],
    [{ tiers: {} }, /at least one tier/],
    [{ seconds: undefined }, /"seconds" must be a number above 0/],
    [{ seconds: 0 }, /"seconds" must be a number above 0/],
    [{ heavy: 'no' }, /"heavy" must be true or false/],
    [{ heavy: true }, /a heavy item must say in "gigabytes" how much memory it needs/],
    [{ gigabytes: 6 }, /more than 5 GB must be heavy/],
    [{ background: true, tiers: { change: [] } }, /a background item can only be in the tier adoption/],
    [{ quiet: true }, /a quiet item can only be in the tier adoption/],
    [{ background: true, tiers: { adoption: [] } }, /a background item has no "seconds"/],
    [{ quiet: true, heavy: true, tiers: { adoption: [] } }, /it can't be both heavy and quiet/],
  ];
  for (const [fields, reason] of wrong) assert.throws(() => readItems(fakeRepository(folder(), { item: { script: PASS, fields } })), reason);
  const right = readItems(fakeRepository(folder(), { item: { script: PASS, fields: { heavy: true, gigabytes: 10.5 } } }));
  assert.deepEqual(right.map(({ sharing, bytes }) => [sharing, bytes]), [['heavy', 10.5e9]]);
});

test('the time of a program starts when it does, not while something before it waits for its turn', async () => {
  const [output, errors] = [join(work, 'late.out'), join(work, 'late.err')];
  const wait = ['/bin/sh', '-c', 'sleep 2; exec "$@"', 'sh'];
  const ended = await runProcess({ command: ['/bin/sh', '-c', 'echo done'], prefix: wait, cwd: work, seconds: 1.9, output, errors });
  assert.deepEqual([ended.status, ended.isOverLimit, readFileSync(output, 'utf8')], [0, false, 'done\n']);
  assert.ok(ended.seconds < 1.9, `${ended.seconds} s`);
});

test('the CPU time and the memory of a program are those of all that it started', async () => {
  const [output, errors] = [join(work, 'busy.out'), join(work, 'busy.err')];
  const busy = `const held = Buffer.alloc(2e8, 1); for (const end = process.cpuUsage().user + 3e5; process.cpuUsage().user < end; ) held[0]++;`;
  const { usage } = await runProcess({ command: ['/bin/sh', '-c', '"$1" -e "$2"; true', 'sh', process.execPath, busy], prefix: [], cwd: work, seconds: 60, output, errors });
  assert.ok(usage !== null && usage.cpuSeconds >= 0.3 && usage.cpuSeconds < 30 && usage.bytes > 2e8 && usage.bytes < 2e9, JSON.stringify(usage));
});

test('a program ends when all that it started has more memory than it may', async () => {
  const [output, errors] = [join(work, 'large.out'), join(work, 'large.err')];
  const hold = 'const held = Buffer.alloc(1.5e8, 1); setTimeout(() => held.length, 60000);';
  const both = ['/bin/sh', '-c', '"$1" -e "$2" & "$1" -e "$2" & wait', 'sh', process.execPath, hold];
  const run = (bytes: number, command: readonly string[]): ReturnType<typeof runProcess> => runProcess({ command, prefix: [], cwd: work, seconds: 60, bytes, output, errors });
  const large = await run(3e8, both);
  assert.deepEqual([large.status, large.isOverMemory, large.isOverLimit], [null, true, false]);
  assert.ok(large.groupBytes > 3e8 && large.groupBytes < 1e9 && large.seconds < 60, JSON.stringify(large));
  const small = await run(3e8, ['/bin/sh', '-c', 'sleep 1']);
  assert.deepEqual([small.status, small.isOverMemory], [0, false]);
  assert.ok(small.groupBytes > 0 && small.groupBytes < 1e8, `${small.groupBytes}`);
});

test('a program that cannot start is a failure with its reason', async () => {
  const [output, errors] = [join(work, 'absent.out'), join(work, 'absent.err')];
  const ended = await runProcess({ command: [join(work, 'absent')], prefix: [], cwd: work, seconds: 60, output, errors });
  assert.ok(ended.status !== null && ended.status > 0, `exit code ${ended.status}`);
  assert.match(readFileSync(errors, 'utf8'), /absent: No such file/);
  await assert.rejects(runProcess({ command: ['/usr/bin/true'], prefix: [], cwd: join(work, 'absent'), seconds: 60, output, errors }), /ENOENT/);
});

test('a tier that takes too long names its longest items, without those that were stored', () => {
  const row = (id: string, seconds: number, isStored = false) => ({ id, seconds, isStored, usage: null, outcome: { result: 'pass', counts: { cases: 1 } } }) as const;
  const rows = [row('a', 100), row('b', 700), row('c', 5000, true), row('d', 600), row('e', 200)];
  assert.deepEqual(describeBudget('change', rows), ['the items took 26:40, and those of change should take less than 25:00. The longest: b 11:40, d 10:00, e 3:20']);
  assert.deepEqual(describeBudget('change', rows.slice(1)), []);
  assert.deepEqual(describeBudget('adoption', rows), []);
});
