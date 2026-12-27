/* Tests of how the judge shares the computer, with fake locks and a fake wrapper of heavy programs. */
import assert from 'node:assert/strict';
import { type ChildProcess, spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, mkdtempSync, readFileSync, readlinkSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Writable } from 'node:stream';
import { after, test } from 'node:test';
import { setTimeout as sleep } from 'node:timers/promises';
import { isStillRunning, lockOwner, readLock, removeLeftLock, startOf, takeLock } from '../../chain/lib/heavy.ts';
import { runText } from '../../chain/lib/run.ts';
import { type Batch, endedBatches, type LongRun, type Machine, readPauseLocks, runBatches, THIS_MACHINE, whyPaused, withHeavyPrefix } from '../lib/machine.ts';
import { runProcess } from '../lib/process.ts';
import { readOutcome } from '../lib/result.ts';
import { PASS, readPid, until } from './lib/fakes.ts';

const work = mkdtempSync(join(tmpdir(), 'vega-machine-test-'));
const children: ChildProcess[] = [];
after(() => {
  for (const child of children) child.kill('SIGKILL');
  rmSync(work, { recursive: true });
});

/** The number of a process that has ended. */
function goneProcess(): number {
  return spawnSync('/usr/bin/true').pid;
}

/** The number of a process that runs until the tests have ended. */
function otherProcess(): number {
  const child = spawn('/bin/sleep', ['600'], { stdio: 'ignore' });
  children.push(child);
  assert.ok(child.pid !== undefined);
  return child.pid;
}

/** A computer with nothing on it, whose locks are in a new folder. */
function fakeMachine(changes: Partial<Machine> = {}): Machine {
  const folder = mkdtempSync(join(work, 'machine-'));
  const locks = { heavyLock: join(folder, 'heavy.lock'), pauseLocks: ['one', 'two'].map((name) => join(folder, name)), longLock: join(folder, 'long.lock') };
  return { ...locks, wrapper: [], lookAgain: 10, mostProcesses: 1, mostBytes: 1e9, ...changes };
}

/** The second lock of other projects. */
function pauseLock({ pauseLocks }: Machine): string {
  const lock = pauseLocks[1];
  assert.ok(lock !== undefined);
  return lock;
}

/** Takes that lock for a process. */
function holdPauseLock(machine: Machine, pid: number): void {
  const start = runText('/bin/ps', ['-o', 'lstart=', '-p', String(pid)], { env: { ...process.env, LC_ALL: 'C' } }).replaceAll(/\s+/g, ' ');
  symlinkSync(`${pid}|${start}|2026-12-23T08:15:07.264Z|/some/folder`, pauseLock(machine));
}

/** A run whose batches write their names to a log. */
function fakeRun(scripts: Readonly<Record<string, string>>, changes: Partial<LongRun> = {}): { readonly run: LongRun; readonly log: () => string[] } {
  const folder = mkdtempSync(join(work, 'run-'));
  const log = join(folder, 'log');
  writeFileSync(log, '');
  const batches: Batch[] = Object.entries(scripts).map(([id, script]) => ({ id, command: ['/bin/sh', '-c', `echo ${id} >> '${log}'; ${script}`] }));
  const run = { name: 'fake', key: 'key 1', record: join(folder, 'record'), batches, bytes: 1e8, seconds: 60, cwd: folder, ...changes };
  return { run, log: () => readFileSync(log, 'utf8').split('\n').slice(0, -1) };
}

test('a process number that another process has now is not the owner of a lock', () => {
  const start = startOf(process.pid);
  assert.ok(start !== undefined && Math.abs(Date.now() / 1000 - process.uptime() - start) < 3, `${start}`);
  assert.equal(isStillRunning(process.pid, start), true);
  assert.equal(isStillRunning(process.pid, start - 1), false);
  assert.equal(isStillRunning(goneProcess(), start), false);
  const { heavyLock } = fakeMachine();
  symlinkSync(`${process.pid}|${start - 1}|before`, heavyLock);
  assert.equal(lockOwner(heavyLock), undefined);
  assert.equal(takeLock('now', heavyLock), undefined);
  assert.equal(lockOwner(heavyLock), `${process.pid}|${start}|now`);
  assert.throws(() => isStillRunning(Number.NaN, start), /a lock names no process/);
});

test('a process that has ended and that nobody has asked how is gone', async () => {
  const file = join(work, 'zombie');
  // `sleep` takes the place of the shell and never asks for the end of its child. The child ends with its input. That has to be after
  // the shell is gone, which would ask.
  const parent = spawn('/bin/sh', ['-c', `/bin/cat <&3 & echo $! > '${file}'; exec sleep 600`], { stdio: ['ignore', 'ignore', 'ignore', 'pipe'] });
  children.push(parent);
  const pid = await readPid(file);
  const ask = (what: string, process: number | undefined): string => runText('/bin/ps', ['-o', `${what}=`, '-p', String(process)]).trim();
  await until(() => ask('comm', parent.pid).endsWith('sleep'), 'the shell is gone');
  const input = parent.stdio[3];
  assert.ok(input instanceof Writable);
  input.end();
  await until(() => ask('stat', pid).startsWith('Z'), 'the process is a zombie');
  assert.equal(startOf(pid), undefined);
});

test('one that clears a left lock too late does not remove the lock of who was faster', () => {
  const { heavyLock } = fakeMachine();
  const left = `${goneProcess()}|1798000000|it's "gone"`;
  symlinkSync(left, heavyLock);
  removeLeftLock(heavyLock, left);
  assert.equal(existsSync(heavyLock), false);
  symlinkSync('fast', heavyLock);
  removeLeftLock(heavyLock, left);
  assert.equal(readlinkSync(heavyLock), 'fast');
});

test('a lock can be read while another process takes it and gives it back', async () => {
  const { heavyLock } = fakeMachine();
  const script = `
    import { rmSync, symlinkSync } from 'node:fs';
    const [lock] = process.argv.slice(1);
    for (;;) {
      symlinkSync('owner', lock);
      rmSync(lock);
    }`;
  children.push(spawn(process.execPath, ['--input-type=module-typescript', '--eval', script, heavyLock], { stdio: 'ignore' }));
  await until(() => readLock(heavyLock) !== undefined, 'the other process has the lock');
  const read = new Set(Array.from({ length: 20_000 }, () => readLock(heavyLock)));
  assert.deepEqual(read, new Set([undefined, 'owner']));
  const file = join(work, 'no-lock');
  writeFileSync(file, '');
  assert.throws(() => readLock(file), /EINVAL/);
});

test('many processes that want a left lock have it one after the other', async () => {
  const { heavyLock } = fakeMachine();
  const log = join(work, 'turns.log');
  symlinkSync(`${goneProcess()}|1798000000|gone`, heavyLock);
  const script = `
    import { appendFileSync } from 'node:fs';
    import { setTimeout as sleep } from 'node:timers/promises';
    import { withHeavyLock } from ${JSON.stringify(join(import.meta.dirname, '../../chain/lib/heavy.ts'))};
    const [lock, log, name] = process.argv.slice(1);
    await withHeavyLock(name, async () => {
      appendFileSync(log, name + ' in\\n');
      await sleep(20);
      appendFileSync(log, name + ' out\\n');
    }, lock, 5);`;
  const names = ['a', 'b', 'c', 'd', 'e', 'f'];
  const all = names.map((name) => spawn(process.execPath, ['--input-type=module-typescript', '--eval', script, heavyLock, log, name], { stdio: ['ignore', 'ignore', 'inherit'] }));
  assert.deepEqual(await Promise.all(all.map(async (child) => (await once(child, 'exit'))[0])), names.map(() => 0));
  const lines = readFileSync(log, 'utf8').trim().split('\n');
  const order = lines.filter((line) => line.endsWith(' in')).map((line) => line.slice(0, 1));
  assert.deepEqual(order.toSorted(), names);
  assert.deepEqual(lines, order.flatMap((name) => [`${name} in`, `${name} out`]));
  assert.equal(existsSync(heavyLock), false);
});

test('heavy work holds the lock and is started with the wrapper', async () => {
  const [calls, wrapper] = [join(work, 'calls.log'), join(work, 'wrapper')];
  const machine = fakeMachine({ wrapper: [wrapper, '--wait'] });
  writeFileSync(wrapper, `#!/bin/sh\necho "$1 $2" >> '${calls}'\nshift\nexec "$@"\n`, { mode: 0o755 });
  const [output, errors] = [join(work, 'heavy.out'), join(work, 'heavy.err')];
  const command = ['/bin/sh', '-c', `readlink '${machine.heavyLock}'`];
  const ended = await withHeavyPrefix('judge fake', 1, (prefix) => runProcess({ command, prefix, cwd: work, seconds: 60, output, errors }), machine);
  assert.equal(ended.status, 0);
  assert.match(readFileSync(output, 'utf8'), new RegExp(`^${process.pid}\\|\\d{10}\\|judge fake\n$`));
  assert.equal(readFileSync(calls, 'utf8'), '--wait /usr/bin/true\n--wait /bin/sh\n');
  assert.equal(existsSync(machine.heavyLock), false);
});

test('heavy work does not start with a wrapper that fails', async () => {
  const machine = fakeMachine({ wrapper: ['/usr/bin/false'] });
  const never = (): Promise<void> => Promise.reject(new Error('it started'));
  await assert.rejects(withHeavyPrefix('judge fake', 1, never, machine), /what heavy programs are started with can't start one: \/usr\/bin\/false$/);
  assert.equal(existsSync(machine.heavyLock), false);
});

test('heavy work is started as it is on a computer without a wrapper', async () => {
  const machine = fakeMachine();
  assert.deepEqual(await withHeavyPrefix('judge fake', 1, (prefix) => Promise.resolve(prefix), machine), []);
});

test('batches wait for the locks of other projects and for heavy work, and not for owners that are gone', () => {
  const machine = fakeMachine();
  assert.equal(whyPaused(machine), undefined);
  symlinkSync(`${goneProcess()}|Wed Dec 23 17:13:40 2026|2026-12-23T08:15:07.264Z|/some/folder`, pauseLock(machine));
  symlinkSync(`${goneProcess()}|1798000000|gone`, machine.heavyLock);
  assert.equal(whyPaused(machine), undefined);
  rmSync(machine.heavyLock);
  assert.equal(takeLock('antt', machine.heavyLock), undefined);
  assert.match(whyPaused(machine) ?? '', /^no new batch while heavy work runs: .*antt$/);
  rmSync(pauseLock(machine));
  holdPauseLock(machine, otherProcess());
  assert.match(whyPaused(machine) ?? '', /^no new batch while .*\/two is held: .*\/some\/folder$/);
});

test('the locks of other projects are those of a list, and none without one', () => {
  const file = join(work, 'pause-locks.json');
  assert.deepEqual(readPauseLocks(file), []);
  writeFileSync(file, '["/a/lock", "/b/lock"]');
  assert.deepEqual(readPauseLocks(file), ['/a/lock', '/b/lock']);
  for (const text of ['{}', '[1]', '["a/lock"]']) {
    writeFileSync(file, text);
    assert.throws(() => readPauseLocks(file), /pause-locks\.json must be a list of absolute paths/);
  }
});

test('while the lock of another project is held, the batch that runs ends and no other starts', async () => {
  const machine = fakeMachine();
  const go = join(work, 'go');
  const { run, log } = fakeRun({ a: `while [ ! -e '${go}' ]; do sleep 0.02; done; ${PASS}`, b: PASS, c: PASS });
  const outcome = runBatches(run, machine);
  await until(() => log().length === 1, 'the first batch runs');
  holdPauseLock(machine, otherProcess());
  writeFileSync(go, '');
  await until(() => endedBatches(run.record, run.key).size === 1, 'the first batch has ended');
  // Many looks at the locks later, the second has still not started.
  await sleep(50 * machine.lookAgain);
  assert.deepEqual(log(), ['a']);
  rmSync(pauseLock(machine));
  assert.deepEqual(await outcome, { result: 'pass', counts: { cases: 9, batches: 3 } });
  assert.deepEqual(log(), ['a', 'b', 'c']);
});

test('a run goes on with the batches that have not ended, and starts over with another key', async () => {
  const machine = fakeMachine();
  const mark = join(work, 'mark');
  // The second is ended by something else the first time, as when the computer restarts.
  const { run, log } = fakeRun({ a: PASS, b: `if [ ! -e '${mark}' ]; then touch '${mark}'; kill -KILL $$; fi; ${PASS}`, c: `echo '{"result": "fail", "reason": "1 differs", "counts": {"cases": 1}}'; exit 1` });
  const first = await runBatches(run, machine);
  assert.deepEqual([first.result, first.counts], ['fail', { cases: 4, batches: 3 }]);
  assert.match(first.result === 'pass' ? '' : first.reason, /^2 of 3 batches did not pass\. The first is b: .* gave no result$/);
  assert.deepEqual([...endedBatches(run.record, run.key).keys()], ['a', 'c']);
  // The computer went off while a line was written.
  writeFileSync(run.record, `${readFileSync(run.record, 'utf8')}{"id": "b", "outc`);
  const second = await runBatches(run, machine);
  assert.deepEqual(second, { result: 'fail', reason: '1 of 3 batches did not pass. The first is c: 1 differs', counts: { cases: 7, batches: 3 } });
  assert.deepEqual(log(), ['a', 'b', 'c', 'b']);
  assert.deepEqual([...endedBatches(run.record, run.key).keys()], ['a', 'c', 'b']);
  await runBatches({ ...run, key: 'key 2' }, machine);
  assert.deepEqual(log().slice(4), ['a', 'b', 'c']);
  assert.equal(endedBatches(run.record, run.key).size, 0);
});

test('the reason of a batch that gave no result has its error, without the place in the source', async () => {
  const cases: readonly (readonly [string, readonly string[], string])[] = [
    ['throws', [process.execPath, '-e', "console.log('begun'); throw new TypeError('no tool\\nended with exit code 101: no room')"], 'it wrote "TypeError: no tool\\nended with exit code 101: no room", and then it ended with exit code 1'],
    ['tells', ['/bin/sh', '-c', "echo 'warning: old' >&2; echo 'error: no such file' >&2; exit 3"], 'it wrote "error: no such file", and then it ended with exit code 3'],
    ['mutters', ['/bin/sh', '-c', "echo 'one' >&2; echo 'two' >&2; exit 4"], 'it wrote "two", and then it ended with exit code 4'],
    ['raves', ['/bin/sh', '-c', `printf 'a%.0s' $(seq 3000) >&2; printf 'b%.0s' $(seq 3000) >&2; exit 6`], `it wrote "${'a'.repeat(1000)} [...] ${'b'.repeat(1000)}", and then it ended with exit code 6`],
    ['is silent', ['/bin/sh', '-c', 'exit 5'], 'it ended with exit code 5'],
  ];
  for (const [id, command, reason] of cases) {
    const outcome = await runBatches({ ...fakeRun({}).run, batches: [{ id, command }] }, fakeMachine());
    assert.deepEqual(outcome, { result: 'fail', reason: `1 of 1 batches did not pass. The first is ${id}: ${reason} and gave no result`, counts: { batches: 1 } });
  }
});

test('the reason of a program that took too much memory says so', async () => {
  const [output, errors] = [join(work, 'large.out'), join(work, 'large.err')];
  const command = [process.execPath, '-e', 'const held = Buffer.alloc(1.5e8, 1); setTimeout(() => held.length, 60000);'];
  const { outcome, isGiven } = readOutcome(await runProcess({ command, prefix: [], cwd: work, seconds: 60, bytes: 1e8, output, errors }), output, errors);
  assert.equal(isGiven, false);
  assert.match(outcome.result === 'pass' ? '' : outcome.reason, /^it took more memory than its limit and was ended at 0\.[1-9] GB$/);
});

test('a batch has a limit of time and one of memory, and as many run at once as there is memory and room for', async () => {
  const late = await runBatches(fakeRun({ slow: 'sleep 600' }, { seconds: 0.3 }).run, fakeMachine());
  assert.match(late.result === 'pass' ? '' : late.reason, /slow: it took longer than its limit/);
  const { run: large } = fakeRun({});
  const script = `Buffer.alloc(3e8, 1); console.log('{"result": "pass", "counts": {"cases": 1}}')`;
  const batches = [{ id: 'large', command: [process.execPath, '-e', script] }];
  assert.equal((await runBatches({ ...large, batches, bytes: 6e8 }, fakeMachine())).result, 'pass');
  const ended = await runBatches({ ...large, batches, key: 'key 2' }, fakeMachine());
  assert.match(ended.result === 'pass' ? '' : ended.reason, /large: .* and gave no result/);
  for (const [mostProcesses, mostBytes, atOnce] of [[2, 1e9, 2], [10, 3.5e8, 3]] as const) {
    const go = join(work, `go-${atOnce}`);
    const { run, log } = fakeRun(Object.fromEntries(['a', 'b', 'c', 'd', 'e', 'f'].map((id) => [id, `while [ ! -e '${go}' ]; do sleep 0.02; done; ${PASS}`])));
    const outcome = runBatches(run, fakeMachine({ mostProcesses, mostBytes }));
    await until(() => log().length >= atOnce, `${atOnce} batches run`);
    await sleep(300);
    assert.equal(log().length, atOnce);
    writeFileSync(go, '');
    assert.deepEqual(await outcome, { result: 'pass', counts: { cases: 18, batches: 6 } });
  }
  assert.throws(() => runBatches(fakeRun({ a: PASS }, { bytes: 2e9 }).run, fakeMachine()), /a batch of fake takes 2 GB, and all of them together may take 1/);
  const { run } = fakeRun({ a: PASS });
  assert.throws(() => runBatches({ ...run, batches: [...run.batches, ...run.batches] }, fakeMachine()), /two batches of fake have the same name/);
  assert.deepEqual([THIS_MACHINE.mostProcesses, THIS_MACHINE.mostBytes], [10, 6e9]);
});

test('only one run of days goes on at a time', async () => {
  const machine = fakeMachine({ mostProcesses: 10 });
  const go = join(work, 'go-long');
  const one = fakeRun({ a: `while [ ! -e '${go}' ]; do sleep 0.02; done; ${PASS}` });
  const two = fakeRun({ b: PASS }, { name: 'second' });
  const outcomes = [runBatches(one.run, machine), runBatches(two.run, machine)];
  await until(() => one.log().length === 1, 'the first run has started');
  await sleep(20 * machine.lookAgain);
  assert.deepEqual(two.log(), []);
  writeFileSync(go, '');
  assert.deepEqual((await Promise.all(outcomes)).map(({ result }) => result), ['pass', 'pass']);
});
