/* Tests of the fetch script with a small fake source, a fake mirror and no network. */
import assert from 'node:assert/strict';
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, readlinkSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { after, test } from 'node:test';
import type { MirrorPin, OfficialPin } from '../../pins/pins.ts';
import { anttCargoArgs, BUNDLE_BRANCH, type FetchRequest, fetchOfficial } from '../fetch.ts';
import { nightlyCargo, vendorCrates } from '../lib/crates.ts';
import { describeFile } from '../lib/release.ts';
import { run, runText } from '../lib/run.ts';
import { sha256 } from '../lib/sha256.ts';
import { changeByte, modeOf, writeAll } from './lib/files.ts';

const work = mkdtempSync(join(tmpdir(), 'vega-fetch-test-'));
after(() => {
  run('chmod', ['-R', 'u+w', work]);
  rmSync(work, { recursive: true });
});

// Cargo starts with an empty cache and may not use the network.
const EMPTY_CARGO_HOME = join(work, 'cargo-home');
process.env['CARGO_HOME'] = EMPTY_CARGO_HOME;
process.env['CARGO_NET_OFFLINE'] = 'true';

/** Commits every file of a folder to a new repository there. Gives a function that runs git in it. */
function commitAll(folder: string): (...args: string[]) => string {
  const git = (...args: string[]): string => runText('git', ['-C', folder, '-c', 'user.name=Test', '-c', 'user.email=test@example.com', ...args]);
  git('init', '--quiet');
  git('add', '--all');
  git('commit', '--quiet', '--message', 'Files');
  return git;
}

/** The one crate that a fake source may need, as crates.io would give it. */
const CRATE_FILES = { 'Cargo.toml': '[package]\nname = "tiny"\nversion = "1.0.0"\nedition = "2021"\n', 'src/lib.rs': 'pub fn answer() -> i32 { 42 }\n' };
const CRATE_ARCHIVE = join(work, 'archives/tiny-1.0.0.crate');
writeAll(join(work, 'archives/tiny-1.0.0'), CRATE_FILES);
run('tar', ['--no-mac-metadata', '--no-xattrs', '-czf', CRATE_ARCHIVE, '-C', dirname(CRATE_ARCHIVE), 'tiny-1.0.0']);
const CRATE_CHECKSUM = sha256(readFileSync(CRATE_ARCHIVE));

/** Makes a cargo home that takes crates.io from a folder instead of the network. */
function makeRegistry(name: string): string {
  const index = join(work, name, 'index');
  const home = join(work, name, 'cargo-home');
  const crate = { name: 'tiny', vers: '1.0.0', deps: [], cksum: CRATE_CHECKSUM, features: {}, yanked: false };
  writeAll(index, { 'config.json': JSON.stringify({ dl: `file://${dirname(CRATE_ARCHIVE)}/{crate}-{version}.crate` }), 'ti/ny/tiny': `${JSON.stringify(crate)}\n` });
  commitAll(index);
  writeAll(home, { 'config.toml': `[source.crates-io]\nreplace-with = "folder"\n\n[source.folder]\nregistry = "file://${index}"\n` });
  return home;
}

/** The archive of the crate in the cache of a cargo home. */
function cachedArchive(home: string): string {
  return runText('find', [join(home, 'registry/cache'), '-name', 'tiny-1.0.0.crate']);
}

/** Runs a test with a cargo home that makeRegistry gave. */
function withRegistry(home: string, body: () => void): void {
  process.env['CARGO_HOME'] = home;
  process.env['CARGO_NET_OFFLINE'] = 'false';
  try {
    body();
  } finally {
    process.env['CARGO_HOME'] = EMPTY_CARGO_HOME;
    process.env['CARGO_NET_OFFLINE'] = 'true';
  }
}

interface FakeWorld {
  readonly official: OfficialPin;
  readonly mirror: MirrorPin;
  /** The folder that stands for the mirror release. */
  readonly release: string;
}

/** Makes a public repository with one commit, and a mirror release of it. */
function makeWorld(name: string, needsCrate: boolean): FakeWorld {
  const source = join(work, name, 'public');
  const release = join(work, name, 'release');
  const crates = join(work, name, 'crates');
  const locked = `\n[[package]]\nname = "tiny"\nversion = "1.0.0"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\nchecksum = "${CRATE_CHECKSUM}"\n`;
  writeAll(source, {
    'README.md': 'A small source.\n',
    'AGENTS.md': 'Instructions for an AI.\n',
    'skills/build/SKILL.md': 'Instructions for an AI.\n',
    'antt/docs/CLAUDE.md': 'Instructions for an AI.\n',
    'antt/skills/kept.txt': 'Only the folder at the root holds instructions.\n',
    'antt/Cargo.toml': `[package]\nname = "antt"\nversion = "0.1.0"\nedition = "2024"\n\n[dependencies]\n${needsCrate ? 'tiny = "1.0.0"\n' : ''}`,
    'antt/Cargo.lock': `version = 4\n\n[[package]]\nname = "antt"\nversion = "0.1.0"\n${needsCrate ? `dependencies = [\n "tiny",\n]\n${locked}` : ''}`,
    'antt/src/main.rs': needsCrate ? 'fn main() { println!("{}", tiny::answer()); }\n' : 'fn main() {}\n',
    'tools/run.sh': '#!/bin/sh\n',
    // Git sorts the folder `part` after the file `part.txt` and the folder `part-two`, because it counts the slash.
    'tools/part/inner.txt': 'In a folder.\n',
    'tools/part.txt': 'Beside the folder.\n',
    'tools/part-two/inner.txt': 'In another folder.\n',
  });
  chmodSync(join(source, 'tools/run.sh'), 0o755);
  symlinkSync('../README.md', join(source, 'tools/readme'));
  const git = commitAll(source);
  git('update-ref', BUNDLE_BRANCH, 'HEAD');
  mkdirSync(release);
  git('bundle', 'create', '--quiet', join(release, 'source.bundle'), BUNDLE_BRANCH);

  mkdirSync(crates);
  if (needsCrate) {
    const hashes = Object.fromEntries(Object.entries(CRATE_FILES).map(([path, text]) => [path, sha256(Buffer.from(text))]));
    writeAll(join(crates, 'tiny-1.0.0'), { ...CRATE_FILES, '.cargo-checksum.json': JSON.stringify({ files: hashes, package: CRATE_CHECKSUM }) });
  }
  run('tar', ['--no-mac-metadata', '--no-xattrs', '-czf', join(release, 'crates.tar.gz'), '-C', crates, '.']);
  return {
    official: { repository: `file://${source}`, commit: git('rev-parse', 'HEAD'), tree: git('rev-parse', 'HEAD^{tree}') },
    mirror: { repository: 'test/mirror', release: 'source', bundle: describeFile(join(release, 'source.bundle')), crates: describeFile(join(release, 'crates.tar.gz')) },
    release,
  };
}

const plain = makeWorld('plain', false);
const withCrate = makeWorld('with-crate', true);

/** Fetches into a folder and gives the number of downloads and what was reported. */
function fetchInto(world: FakeWorld, folder: string, changes: Partial<FetchRequest> = {}): { readonly downloads: number; readonly lines: string[]; readonly mirrored: string[] } {
  const lines: string[] = [];
  const mirrored: string[] = [];
  const downloads = fetchOfficial({
    official: world.official,
    mirror: world.mirror,
    from: 'public',
    folder,
    download: (_mirror, name, into) => {
      mirrored.push(name);
      copyFileSync(join(world.release, name), join(into, name));
    },
    log: (line) => lines.push(line),
    ...changes,
  });
  return { downloads, lines, mirrored };
}

const GONE = `file://${join(work, 'gone')}`;

function withoutPublic(world: FakeWorld): FakeWorld {
  return { ...world, official: { ...world.official, repository: GONE } };
}

test('the public source is written read-only, without the instructions for an AI', () => {
  const folder = join(work, 'public-1');
  const { downloads, mirrored } = fetchInto(plain, folder);
  assert.equal(downloads, 1);
  assert.deepEqual(mirrored, []);
  const found = readdirSync(folder, { recursive: true, encoding: 'utf8' }).filter((path) => !statSync(join(folder, path)).isDirectory());
  assert.deepEqual(found.toSorted(), ['README.md', 'antt/Cargo.lock', 'antt/Cargo.toml', 'antt/skills/kept.txt', 'antt/src/main.rs', 'tools/part-two/inner.txt', 'tools/part.txt', 'tools/part/inner.txt', 'tools/readme', 'tools/run.sh']);
  assert.equal(readlinkSync(join(folder, 'tools/readme')), '../README.md');
  assert.equal(modeOf(join(folder, 'tools/run.sh')), 0o555);
  assert.equal(modeOf(join(folder, 'README.md')), 0o444);
  for (const path of ['', 'antt', 'antt/src', 'tools/part']) assert.equal(modeOf(join(folder, path)), 0o555, `the folder "${path}" is read-only`);
  assert.deepEqual(anttCargoArgs(folder), []);
});

test('a second run downloads nothing', () => {
  const folder = join(work, 'public-2');
  fetchInto(plain, folder);
  const { downloads, mirrored } = fetchInto(withoutPublic(plain), folder);
  assert.equal(downloads, 0);
  assert.deepEqual(mirrored, []);
});

test('an empty folder is filled', () => {
  const folder = join(work, 'empty');
  mkdirSync(folder);
  assert.equal(fetchInto(plain, folder).downloads, 1);
});

test('a changed byte, a missing file and added files are refused by name', () => {
  const folder = join(work, 'damaged');
  fetchInto(plain, folder);
  chmodSync(folder, 0o755);
  chmodSync(join(folder, 'antt/src'), 0o755);
  changeByte(join(folder, 'README.md'));
  rmSync(join(folder, 'antt/src/main.rs'));
  writeFileSync(join(folder, 'AGENTS.md'), 'Instructions for an AI.\n');
  assert.throws(() => fetchInto(plain, folder), /does not hold the pinned files:\nchanged: README\.md\nmissing: antt\/src\/main\.rs\nnot in the list: AGENTS\.md\n/);
});

test('a file that lost its executable bit is refused by name', () => {
  const folder = join(work, 'mode');
  fetchInto(plain, folder);
  chmodSync(join(folder, 'tools/run.sh'), 0o444);
  assert.throws(() => fetchInto(plain, folder), /changed: tools\/run\.sh\n/);
});

test('a list that was changed along with a file is refused by the pinned tree', () => {
  const folder = join(work, 'list');
  fetchInto(plain, folder);
  const list = `${folder}.tree`;
  const text = readFileSync(list, 'utf8');
  const changed = text.replace(/[0-9a-f]{40}(?=\tREADME\.md)/, '0'.repeat(40));
  assert.notEqual(changed, text);
  chmodSync(list, 0o644);
  writeFileSync(list, changed);
  assert.throws(() => fetchInto(plain, folder), new RegExp(`lists tree [0-9a-f]{40}, but pins\\.json has ${plain.official.tree}`));
});

test('when the public repository is gone, the mirror is used and the reason is reported', () => {
  const folder = join(work, 'mirrored');
  const { downloads, lines, mirrored } = fetchInto(withoutPublic(withCrate), folder);
  assert.equal(downloads, 2);
  assert.deepEqual(mirrored, ['source.bundle', 'crates.tar.gz']);
  assert.match(lines[0] ?? '', /^the public repository did not give the commit, so the mirror is used\. Reason: .*gone/s);

  assert.ok(lines.every((line) => !line.startsWith('cargo did not')), 'the crates came with the source');

  // Cargo builds with the crates of the mirror and nothing else.
  const target = join(work, 'mirrored-target');
  nightlyCargo(['build', '--quiet', '--locked', '--offline', '--manifest-path', join(folder, 'antt/Cargo.toml'), '--target-dir', target, ...anttCargoArgs(folder)]);
  assert.equal(runText(join(target, 'debug/antt'), []), '42');
  assert.equal(fetchInto(withoutPublic(withCrate), folder).downloads, 0);
});

test('--from mirror asks neither the public repository nor crates.io, and gives the same files', () => {
  const fromMirror = join(work, 'from-mirror');
  const fromPublic = join(work, 'from-public');
  const { downloads, lines, mirrored } = fetchInto(withoutPublic(withCrate), fromMirror, { from: 'mirror' });
  assert.equal(downloads, 2);
  assert.deepEqual(mirrored, ['source.bundle', 'crates.tar.gz']);
  assert.ok(lines.every((line) => !line.includes('Reason')));
  assert.notDeepEqual(anttCargoArgs(fromMirror), []);
  assert.equal(modeOf(`${fromMirror}.crates/tiny-1.0.0/src`), 0o555);
  fetchInto(withCrate, fromPublic);
  assert.equal(readFileSync(`${fromMirror}.tree`, 'utf8'), readFileSync(`${fromPublic}.tree`, 'utf8'));
});

test('when cargo cannot get the crates, they come from the mirror and the reason is reported', () => {
  const folder = join(work, 'crates-only');
  const { downloads, lines, mirrored } = fetchInto(withCrate, folder);
  assert.equal(downloads, 2);
  assert.deepEqual(mirrored, ['crates.tar.gz']);
  assert.ok(lines.some((line) => /^cargo did not get the crates, so the mirror is used\. Reason: .*tiny/s.test(line)));
});

test('a mirror file with another hash is refused, and nothing is left of it', () => {
  for (const key of ['bundle', 'crates'] as const) {
    const folder = join(work, `wrong-${key}`);
    const file = withCrate.mirror[key];
    assert.ok(file !== null);
    const mirror = { ...withCrate.mirror, [key]: { ...file, sha256: '0'.repeat(64) } };
    assert.throws(() => fetchInto({ ...withCrate, mirror }, folder, { from: 'mirror' }), new RegExp(`${file.name} of test/mirror has ${file.size} bytes and SHA-256 ${file.sha256}`));
    assert.equal(existsSync(folder), key === 'crates');
    assert.equal(existsSync(`${folder}.crates`), false);
  }
});

test('a changed byte in a crate of the mirror is refused by name', () => {
  const folder = join(work, 'damaged-crate');
  fetchInto(withCrate, folder, { from: 'mirror' });
  changeByte(join(`${folder}.crates`, 'tiny-1.0.0/src/lib.rs'));
  assert.throws(() => fetchInto(withCrate, folder), /changed: tiny-1\.0\.0\/src\/lib\.rs\n/);
});

test('a commit whose tree is not the pinned one is refused', () => {
  const official = { ...plain.official, tree: '1'.repeat(40) };
  const folder = join(work, 'other-tree');
  assert.throws(() => fetchInto({ ...plain, official }, folder), /but pins\.json has commit [0-9a-f]{40} with tree 1{40}/);
  assert.equal(existsSync(folder), false);
});

test('crates.io gives a crate once, and then its archive is only checked', () => {
  const home = makeRegistry('registry');
  const folder = join(work, 'registry-source');
  withRegistry(home, () => {
    const first = fetchInto(withCrate, folder);
    assert.equal(first.downloads, 2);
    assert.deepEqual(first.mirrored, []);
    assert.ok(first.lines.includes('downloaded tiny 1.0.0'));
    assert.deepEqual(anttCargoArgs(folder), []);
    assert.equal(fetchInto(withCrate, folder).downloads, 0);

    changeByte(cachedArchive(home));
    assert.throws(() => fetchInto(withCrate, folder), /tiny-1\.0\.0\.crate does not have the checksum of antt\/Cargo\.lock/);
  });
});

test('the crates for the mirror come from checked archives, not from what cargo has unpacked', () => {
  const home = makeRegistry('vendor');
  const folder = join(work, 'vendor-source');
  withRegistry(home, () => {
    fetchInto(withCrate, folder);
    const unpacked = runText('find', [join(home, 'registry/src'), '-name', 'lib.rs']);
    writeFileSync(unpacked, 'pub fn answer() -> i32 { 13 }\n');
    vendorCrates(folder, join(work, 'vendored'));
    assert.equal(readFileSync(join(work, 'vendored/tiny-1.0.0/src/lib.rs'), 'utf8'), CRATE_FILES['src/lib.rs']);

    changeByte(cachedArchive(home));
    assert.throws(() => vendorCrates(folder, join(work, 'vendored-2')), /tiny-1\.0\.0\.crate does not have the checksum/);
  });
});
