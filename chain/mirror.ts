/* Uploads our own copy of what the compiler is built from, so that it can be built again if the public repository
 * or crates.io is gone: a git bundle of the official commit, and an archive of every crate in `antt/Cargo.lock`.
 * usage: node chain/mirror.ts
 * It writes the names, sizes and hashes to pins/pins.json. If the release already has the pinned files, it changes nothing. */
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { type MirrorPin, type OfficialPin, readPins, type ReleaseFile, writePin } from '../pins/pins.ts';
import { bareGit, BUNDLE_BRANCH, fetchCommit, fetchOfficial, initBare, officialFolder, requirePinned } from './fetch.ts';
import { vendorCrates } from './lib/crates.ts';
import { describeFile, downloadRelease } from './lib/release.ts';
import { run, runText } from './lib/run.ts';

/** The files that the release has on GitHub: a line with the name, the size and the hash of each. */
function uploadedFiles(mirror: MirrorPin): string[] {
  const releases = runText('gh', ['release', 'list', '--repo', mirror.repository, '--limit', '1000', '--json', 'tagName', '--jq', '.[].tagName']);
  if (!releases.split('\n').includes(mirror.release)) return [];
  const query = '.assets[] | "\\(.name) \\(.size) \\(.digest)"';
  return runText('gh', ['release', 'view', mirror.release, '--repo', mirror.repository, '--json', 'assets', '--jq', query])
    .split('\n')
    .filter((line) => line !== '')
    .toSorted();
}

/** The same lines for the files of pins.json. */
function pinnedFiles(mirror: MirrorPin): string[] {
  return [mirror.bundle, mirror.crates]
    .filter((file) => file !== null)
    .map((file) => `${file.name} ${file.size} sha256:${file.sha256}`)
    .toSorted();
}

function isSame(left: readonly string[], right: readonly string[]): boolean {
  return left.join('\n') === right.join('\n');
}

/** Writes the official commit to a git bundle. The commit has no parent, so the bundle needs nothing else. */
function makeBundle(official: OfficialPin, work: string): ReleaseFile {
  const name = `rattle-${official.commit.slice(0, 10)}.bundle`;
  const repository = join(work, 'source.git');
  initBare(repository);
  fetchCommit(official, repository);
  requirePinned(official, repository);
  bareGit(repository, ['update-ref', BUNDLE_BRANCH, official.commit]);
  bareGit(repository, ['bundle', 'create', '--quiet', join(work, name), BUNDLE_BRANCH]);
  return describeFile(join(work, name));
}

/** Writes every crate of the lock file to an archive. */
function makeCrates(official: OfficialPin, source: string, work: string): ReleaseFile {
  const name = `antt-crates-${official.tree.slice(0, 10)}.tar.gz`;
  const crates = join(work, 'crates');
  vendorCrates(source, crates);
  // Without these flags tar would add the owner's name and the extended attributes that macOS gives to files.
  run('tar', ['--no-mac-metadata', '--no-xattrs', '--uid', '0', '--gid', '0', '--uname', '', '--gname', '', '-czf', join(work, name), '-C', crates, '.']);
  return describeFile(join(work, name));
}

function mirrorOfficial(): void {
  const { official, mirror } = readPins();
  const uploaded = uploadedFiles(mirror);
  if (uploaded.length > 0) {
    if (!isSame(uploaded, pinnedFiles(mirror))) {
      throw new Error(`the release ${mirror.release} has files that pins.json does not name:\n${uploaded.join('\n')}\nDelete the release or restore pins.json, and run this again`);
    }
    console.log(`the release ${mirror.release} already has the pinned files`);
    return;
  }
  const source = officialFolder(official.tree);
  fetchOfficial({ official, mirror, from: 'public', folder: source, download: downloadRelease, log: console.log });
  const work = mkdtempSync(join(tmpdir(), 'vega-mirror-'));
  try {
    const bundle = makeBundle(official, work);
    const crates = makeCrates(official, source, work);
    const pinned: MirrorPin = { ...mirror, bundle, crates };
    // The pins come first: if the upload is interrupted, a second run makes both files again or finds the pinned ones.
    writePin('mirror', pinned);
    const notes = `The official Rattle source, commit ${official.commit}, tree ${official.tree}, and the crates of its antt/Cargo.lock. chain/mirror.ts made it and chain/fetch.ts reads it.`;
    run('gh', ['release', 'create', mirror.release, '--repo', mirror.repository, '--latest=false', '--title', `Official source ${official.tree.slice(0, 10)}`, '--notes', notes, join(work, bundle.name), join(work, crates.name)]);
    const now = uploadedFiles(pinned);
    if (!isSame(now, pinnedFiles(pinned))) throw new Error(`GitHub has other files than were uploaded:\n${now.join('\n')}`);
    for (const line of now) console.log(line);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

mirrorOfficial();
