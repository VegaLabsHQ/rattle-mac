/* Tests of what the judge notes in a toolchain. */
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { sha256 } from '../../chain/lib/sha256.ts';
import { hashInputs } from '../lib/items.ts';
import { isBuiltFrom, isTelling, type Judged, prepareToolchain, resultText, sourcesNow } from '../lib/toolchain.ts';
import { fakeRepository, PASS } from './lib/fakes.ts';

const work = mkdtempSync(join(tmpdir(), 'vega-judge-toolchain-'));
after(() => rmSync(work, { recursive: true }));

test('a toolchain is known by the sources that it was built from, and one without a note is of none', () => {
  assert.equal(isBuiltFrom(work, 'a hash'), false);
  writeFileSync(join(work, 'built-from.txt'), 'a hash');
  assert.deepEqual([isBuiltFrom(work, 'a hash'), isBuiltFrom(work, 'another')], [true, false]);
});

test('an item that may use the compiler finds the one of the sources that are there now', async () => {
  const folder = mkdtempSync(join(work, 'toolchain-'));
  let builds = 0;
  const prepare = (...inputs: string[]): Promise<void> => prepareToolchain({ inputs }, folder, async () => void (builds += 1));
  const note = (hash: string): void => writeFileSync(join(folder, 'built-from.txt'), hash);
  await prepare('runtime/', 'chain/');
  assert.equal(builds, 1, 'nothing says what it was built from');
  note('of other sources');
  await prepare('chain/');
  assert.equal(builds, 2, 'it was built from others');
  await prepare('judge/english/');
  assert.equal(builds, 2, 'the item reads no compiler');
  note(sourcesNow());
  await prepare('chain/');
  assert.equal(builds, 2, 'it was built from these');
});

test('the hash of inputs changes with them alone, and each has to be there', () => {
  const repository = fakeRepository(mkdtempSync(join(work, 'repository-')), { one: { script: PASS } });
  writeFileSync(join(repository, 'input.txt'), 'before');
  writeFileSync(join(repository, 'other.txt'), 'before');
  const hash = (): string => hashInputs(repository, ['input.txt', 'judge/one/']);
  const before = hash();
  writeFileSync(join(repository, 'other.txt'), 'after');
  assert.equal(hash(), before);
  writeFileSync(join(repository, 'input.txt'), 'after');
  assert.notEqual(hash(), before);
  assert.throws(() => hashInputs(repository, ['input.txt', 'lost/']), /there is no file for the input lost\//);
});

test('a result names the commit, the tier, and the programs that it is about', () => {
  const [rattle, vrc] = [join(work, 'rattle'), join(work, 'vrc')];
  writeFileSync(rattle, 'a compiler');
  writeFileSync(vrc, 'a command');
  const result: unknown = JSON.parse(resultText({ rattle, vrc }, '0123456789abcdef', 'change'));
  assert.deepEqual(result, { format: 1, commit: '0123456789abcdef', tier: 'change', compiler: sha256(readFileSync(rattle)), vrc: sha256(readFileSync(vrc)) });
});

test('only a whole tier that tests the compiler, on committed code and with nothing left out, says something of it', () => {
  const judged: Judged = { tier: 'change', isClean: true, isQuietPart: false, results: ['pass', 'pass'] };
  assert.deepEqual([judged, { ...judged, tier: 'adoption' as const }].map(isTelling), [true, true]);
  const others: Partial<Judged>[] = [{ tier: 'quick' }, { isClean: false }, { isQuietPart: true }, { results: ['pass', 'not-run'] }, { results: ['fail', 'pass'] }, { results: [] }];
  for (const other of others) assert.equal(isTelling({ ...judged, ...other }), false, JSON.stringify(other));
});
