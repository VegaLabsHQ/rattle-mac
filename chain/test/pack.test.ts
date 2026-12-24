/* Tests of the pack script with a small fake pack and no network. */
import assert from 'node:assert/strict';
import { chmodSync, copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { after, test } from 'node:test';
import type { PackArchive, PackPin, ReleasePin } from '../../pins/pins.ts';
import { readPins, writePin } from '../../pins/pins.ts';
import { type CheckedPack, ensurePack, type PackCounts, type PackRequest } from '../pack.ts';
import { describeFile } from '../lib/release.ts';
import { run } from '../lib/run.ts';
import { sha256 } from '../lib/sha256.ts';
import { changeByte, modeOf, writeAll } from './lib/files.ts';

const work = mkdtempSync(join(tmpdir(), 'vega-pack-test-'));
after(() => {
  run('chmod', ['-R', 'u+w', work]);
  rmSync(work, { recursive: true });
});

const RELEASE: ReleasePin = { repository: 'test/bootstrap', release: 'reference-1' };
const ARCHIVE_NAME = 'rattle-reference-1.tar.xz';
const COMPILER = 'the compiler';
const COUNTS: PackCounts = { crates: 1, programs: 1 };

/** A build of one crate. */
const FILES: Readonly<Record<string, string>> = {
  rattle: COMPILER,
  image: 'the image',
  'stage2/core.interface': 'interface 2',
  'stage2/core.codegen-interface': 'codegen interface 2',
  'stage2/core.object': 'object 2',
  'stage2/antt.shims': 'shims',
  'stage2/rattle.imports': 'imports',
  'stage5/core.interface': 'interface 5',
  'stage5/core.codegen-interface': 'codegen interface 5',
  'stage5/core.bodies': 'bodies 5',
  'stage5/core.object': 'object 5',
  'stage5/rattle': COMPILER,
  'generated/backend/abi/tables/listings/src/lib.rt': 'listings',
  'generated/proving/logic-hashes/src/lib.rt': 'logic hashes',
  'generated/cli/source-hash/src/lib.rt': 'source hash',
  'call-table/src/Lib.antt': 'pub mod Table',
  'notices/README.md': 'notices',
  'first_programs/bank.bodies': 'bodies of a program',
};

function listOf(files: Readonly<Record<string, string>>): string {
  return Object.entries(files)
    .map(([path, text]) => `${sha256(text)}  ${path}\n`)
    .toSorted()
    .join('');
}

/** Makes a release with a pack of these files. Gives the folder that stands for the release. */
function makeRelease(name: string, files: Readonly<Record<string, string>>, list: string = listOf(files)): string {
  const folder = join(work, name, 'files');
  const release = join(work, name, 'release');
  writeAll(folder, { ...files, SHA256SUMS: list });
  mkdirSync(release);
  run('tar', ['--no-mac-metadata', '--no-xattrs', '-cJf', join(release, ARCHIVE_NAME), '-C', folder, '.']);
  return release;
}

const release = makeRelease('right', FILES);

function request(cache: string, archive: PackArchive | null, changes: Partial<PackRequest> = {}): PackRequest {
  return {
    pack: { ...RELEASE, archive },
    compiler: { sha256: sha256(COMPILER) },
    counts: COUNTS,
    cache: join(work, cache),
    download: (_release, name, into) => copyFileSync(join(release, name), join(into, name)),
    ...changes,
  };
}

const noDownload: PackRequest['download'] = () => assert.fail('nothing may be downloaded');

/** Gets the pack for the first time, into a cache of its own. */
function first(cache: string): CheckedPack {
  return ensurePack(request(cache, null));
}

/** Refuses a release, and leaves nothing of it in the cache. */
function refuses(name: string, from: string, archive: PackArchive | null, reason: RegExp): void {
  const cache = `cache-${name}`;
  assert.throws(() => ensurePack(request(cache, archive, { download: (_release, file, into) => copyFileSync(join(from, file), join(into, file)) })), reason);
  assert.deepEqual(existsSync(join(work, cache)) ? readdirSync(join(work, cache)) : [], []);
}

function without(path: string): Record<string, string> {
  return Object.fromEntries(Object.entries(FILES).filter(([other]) => other !== path));
}

test('the first run gives the pin, and the pack is read-only in a folder named by its hash', () => {
  const { folder, archive, downloads } = first('first');
  assert.equal(downloads, 1);
  assert.deepEqual(archive, { ...describeFile(join(release, ARCHIVE_NAME)), list: sha256(listOf(FILES)) });
  assert.equal(folder, join(work, 'first', `rattle-ref-${archive.sha256.slice(0, 12)}`));
  assert.deepEqual(readdirSync(join(work, 'first')), [`rattle-ref-${archive.sha256.slice(0, 12)}`]);
  for (const [path, text] of Object.entries(FILES)) assert.equal(readFileSync(join(folder, path), 'utf8'), text);
  for (const path of ['', 'stage5', 'rattle', 'stage5/core.bodies']) assert.equal(modeOf(join(folder, path)) & 0o222, 0, `"${path}" is read-only`);
});

test('a second run downloads nothing', () => {
  const { folder, archive } = first('second');
  assert.deepEqual(ensurePack(request('second', archive, { download: noDownload })), { folder, archive, downloads: 0 });
});

test('a run without a pin takes the folder that is already there, if it holds the same', () => {
  const { folder, archive } = first('unpinned');
  assert.deepEqual(first('unpinned'), { folder, archive, downloads: 1 });
  const files = { ...FILES, image: 'another image' };
  run('chmod', ['-R', 'u+w', folder]);
  writeAll(folder, { image: files.image, SHA256SUMS: listOf(files) });
  assert.throws(() => first('unpinned'), new RegExp(`${folder} is not what ${ARCHIVE_NAME} holds`));
  assert.equal(readFileSync(join(folder, 'image'), 'utf8'), files.image);
  assert.deepEqual(readdirSync(join(work, 'unpinned')), [basename(folder)]);
});

test('a pinned pack is downloaded when its folder is not there', () => {
  const { archive } = first('pinned-1');
  const { folder, downloads } = ensurePack(request('pinned-2', archive));
  assert.equal(downloads, 1);
  assert.ok(existsSync(join(folder, 'rattle')));
});

test('a changed byte, a missing file and an added file are refused by name', () => {
  const { folder, archive } = first('damaged');
  run('chmod', ['-R', 'u+w', folder]);
  changeByte(join(folder, 'stage5/core.bodies'));
  rmSync(join(folder, 'stage2/core.object'));
  writeFileSync(join(folder, 'stage2/new.object'), 'new');
  const reason = /does not hold the pinned files:\nmissing: stage2\/core\.object\nchanged: stage5\/core\.bodies\nnot in the list: stage2\/new\.object\n/;
  assert.throws(() => ensurePack(request('damaged', archive, { download: noDownload })), reason);
});

test('a list that was changed along with a file is refused by the pinned hash of the list', () => {
  const { folder, archive } = first('list');
  const files = { ...FILES, 'stage5/core.bodies': 'other bodies' };
  for (const [path, text] of [['stage5/core.bodies', files['stage5/core.bodies']], ['SHA256SUMS', listOf(files)]] as const) {
    chmodSync(join(folder, path), 0o644);
    writeFileSync(join(folder, path), text);
  }
  assert.throws(() => ensurePack(request('list', archive, { download: noDownload })), new RegExp(`SHA256SUMS has SHA-256 ${sha256(listOf(files))}, but pins\\.json has ${archive.list}`));
});

test('a pack with another size or hash than the pinned one is refused', () => {
  const { archive } = first('pin');
  const longer = join(work, 'longer');
  cpSync(release, longer, { recursive: true });
  writeFileSync(join(longer, ARCHIVE_NAME), '\0', { flag: 'a' });
  refuses('longer', longer, archive, new RegExp(`${ARCHIVE_NAME} of test/bootstrap has ${archive.size + 1} bytes and SHA-256 [0-9a-f]{64}, but pins\\.json has ${archive.size} and ${archive.sha256}`));
  const damaged = join(work, 'damaged-release');
  cpSync(release, damaged, { recursive: true });
  changeByte(join(damaged, ARCHIVE_NAME));
  refuses('damaged-release', damaged, archive, new RegExp(`has ${archive.size} bytes and SHA-256 [0-9a-f]{64}, but`));
});

test('a new pack is refused unless its own list is right', () => {
  const other = { ...FILES, 'stage2/core.object': 'other object' };
  refuses('own-changed', makeRelease('own-changed', other, listOf(FILES)), null, /changed: stage2\/core\.object\n/);
  refuses('own-missing', makeRelease('own-missing', without('image'), listOf(FILES)), null, /missing: image\n/);
  refuses('own-added', makeRelease('own-added', { ...FILES, 'notices/more': 'more' }, listOf(FILES)), null, /pinned files:\nnot in the list: notices\/more\n/);
  refuses('own-line', makeRelease('own-line', FILES, `${listOf(FILES)}stage2\n`), null, /SHA256SUMS has a line that is not a hash and a path: stage2/);
});

test('a pack of another compiler is refused', () => {
  refuses('compiler', makeRelease('compiler', { ...FILES, rattle: 'another', 'stage5/rattle': 'another' }), null, new RegExp(`rattle of the pack has SHA-256 ${sha256('another')}, but pins\\.json has ${sha256(COMPILER)}`));
  refuses('stage5-compiler', makeRelease('stage5-compiler', { ...FILES, 'stage5/rattle': 'another' }), null, /^Error: stage5\/rattle of the pack has/);
});

test('a pack that lacks any part of the build is refused, though its own list is right', () => {
  for (const path of Object.keys(FILES)) {
    const name = `without-${path.replaceAll('/', '-')}`;
    const isCounted = path === 'stage5/core.interface' || path === 'first_programs/bank.bodies';
    const reason = isCounted ? /^Error: the pack has \d crates and \d programs, and not 1 and 1$/ : new RegExp(`^Error: the pack lacks ${path}$`);
    refuses(name, makeRelease(name, without(path)), null, reason);
  }
});

test('a pack with more from a stage than the build writes is refused', () => {
  refuses('more-2', makeRelease('more-2', { ...FILES, 'stage2/std.object': 'object' }), null, /files that the build does not write: stage2\/std\.object$/);
  refuses('more-5', makeRelease('more-5', { ...FILES, 'stage5/std.bodies': 'bodies' }), null, /files that the build does not write: stage5\/std\.bodies$/);
});

test('the pin that is written to pins.json is read back', () => {
  const file = join(work, 'pins.json');
  copyFileSync(join(import.meta.dirname, '../../pins/pins.json'), file);
  const before = readPins(file);
  const pack: PackPin = { ...RELEASE, archive: { name: ARCHIVE_NAME, size: 5, sha256: 'a'.repeat(64), list: 'b'.repeat(64) } };
  writePin('pack', pack, file);
  assert.deepEqual(readPins(file), { ...before, pack });
});
