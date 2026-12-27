/* Tests of runs that go on after the process that has started them, with small repositories and a program that waits for a file. */
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { writeAll } from '../../chain/test/lib/files.ts';
import { runText } from '../../chain/lib/run.ts';
import { type Background, backgroundOf, newestBackground, prepareBackground, runnerOf, startBackground } from '../lib/background.ts';
import { git, runs, until } from './lib/fakes.ts';

const work = mkdtempSync(join(tmpdir(), 'vega-background-test-'));
const started: Background[] = [];

function pidOf(background: Background): number {
  return Number(runnerOf(background)?.split('|')[0]);
}

after(() => {
  for (const background of started) if (runnerOf(background) !== undefined) process.kill(pidOf(background), 'SIGKILL');
  rmSync(work, { recursive: true });
});

const MODULE = JSON.stringify(join(import.meta.dirname, '../lib/background.ts'));

/** Writes what `source.txt` has to `result` in its folder once there is a file `go` there. */
const PROGRAM = `
import { appendFileSync, existsSync, readFileSync } from 'node:fs';
import { setTimeout as sleep } from 'node:timers/promises';
import { runInFolder } from ${MODULE};
const [word, option, folder] = process.argv.slice(2);
if (word === 'broken') throw new Error('it is broken');
if (option !== '--record') throw new Error('no folder');
await runInFolder(folder, async () => {
  while (!existsSync(folder + '/go')) await sleep(10);
  appendFileSync(folder + '/result', word + ' ' + readFileSync('source.txt', 'utf8'));
});
`;

function repository(name: string): string {
  const folder = join(work, name);
  writeAll(folder, { 'program.ts': PROGRAM, 'source.txt': 'one\n' });
  git(folder, 'init', '--quiet');
  git(folder, 'add', '--all');
  git(folder, 'commit', '--quiet', '--message', 'Program');
  return folder;
}

function prepare(name: string, ...words: readonly string[]): Background {
  const background = prepareBackground('fake', repository(name), ['program.ts', ...words], join(work, `${name}-runs`));
  started.push(background);
  return background;
}

test('a run judges its commit while others change the repository, and goes on after a kill', async () => {
  const background = prepare('changing', 'word');
  const { folder } = background;
  await startBackground(background);
  const first = pidOf(background);
  // A signal to the group of this process, such as when its terminal is closed, doesn't reach it.
  assert.equal(Number(runText('/bin/ps', ['-o', 'pgid=', '-p', String(first)])), first);
  await assert.rejects(startBackground(background), /it is running already: \d+\|/);
  writeFileSync(join(work, 'changing/source.txt'), 'two\n');
  process.kill(first, 'SIGKILL');
  await until(() => !runs(first), 'the program is gone');
  assert.equal(runnerOf(background), undefined);
  // Another process finds it, and starts it again.
  const found = newestBackground('fake', join(work, 'changing-runs'));
  assert.deepEqual(found, background);
  await startBackground(found);
  assert.notEqual(pidOf(found), first);
  writeFileSync(join(folder, 'go'), '');
  await until(() => runnerOf(found) === undefined, 'the program has ended');
  assert.equal(readFileSync(join(folder, 'result'), 'utf8'), 'word one\n');
});

test('a run goes on after the process that has started it', async () => {
  const folder = repository('leaving');
  const parent = join(work, 'leaving-runs');
  const script = `
    import { prepareBackground, startBackground } from ${MODULE};
    const [repository, parent] = process.argv.slice(1);
    await startBackground(prepareBackground('fake', repository, ['program.ts', 'word'], parent));`;
  const temporary = join(work, 'temporary');
  writeAll(temporary, { 'some.txt': '' });
  const { status, stderr } = spawnSync(process.execPath, ['--input-type=module-typescript', '--eval', script, folder, parent], { encoding: 'utf8', env: { ...process.env, TMPDIR: temporary } });
  assert.deepEqual([status, stderr], [0, '']);
  // As the folder for temporary files of a session may.
  rmSync(temporary, { recursive: true });
  const background = newestBackground('fake', parent);
  started.push(background);
  assert.equal(runs(pidOf(background)), true);
  writeFileSync(join(background.folder, 'go'), '');
  await until(() => existsSync(join(background.folder, 'result')) && runnerOf(background) === undefined, 'the program has ended');
});

test('only a commit can be judged, and once', () => {
  const folder = repository('once');
  const parent = join(work, 'once-runs');
  const again = (): Background => prepareBackground('fake', folder, ['program.ts', 'word'], parent);
  writeFileSync(join(folder, 'new.txt'), '');
  assert.throws(again, /a run judges a commit, and these files have changes that aren't in one:\n\?\? new\.txt$/);
  assert.throws(() => newestBackground('fake', parent), /no such run was started/);
  rmSync(join(folder, 'new.txt'));
  const { commit, folder: own } = again();
  assert.equal(commit, git(folder, 'rev-parse', 'HEAD'));
  assert.throws(again, new RegExp(`there is a run of this commit already. Remove its folder to start over: ${own}$`));
  writeFileSync(join(folder, 'source.txt'), 'two\n');
  git(folder, 'commit', '--quiet', '--all', '--message', 'Two');
  const second = again();
  assert.equal(newestBackground('fake', parent).commit, second.commit);
});

test('a program that ends at once is an error with what it said', async () => {
  await assert.rejects(startBackground(prepare('broken', 'broken')), /program\.ts broken did not start\. The end of .*it is broken/s);
});

test('the run of a commit is found by it, also if another one was started later', () => {
  const first = prepare('of-a-commit', 'word');
  const parent = join(work, 'of-a-commit-runs');
  const source = join(work, 'of-a-commit');
  writeFileSync(join(source, 'source.txt'), 'two\n');
  git(source, 'commit', '--quiet', '--all', '--message', 'Two');
  assert.equal(backgroundOf('fake', runText('git', ['-C', source, 'rev-parse', 'HEAD']), parent), undefined);
  const second = prepareBackground('fake', source, ['program.ts'], parent);
  assert.deepEqual(backgroundOf('fake', first.commit, parent), first);
  assert.deepEqual(newestBackground('fake', parent), second);
});
