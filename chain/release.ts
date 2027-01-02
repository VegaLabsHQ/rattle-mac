/* Makes a release: a folder with all that programs are built with, which needs nothing else of this repository, and an archive of it.
 * usage: node chain/release.ts [--dry-run]
 * It takes the toolchain of this worktree, which `chain/patched.ts` builds, and writes `build/release/compiler-<hash>/` and the archive
 * beside it. The hash is the start of that of `manifest.json`, which names every file with its own hash. The same commit gives the same
 * manifest in every folder. Then it uploads the archive as the release `r<number>`, and moves `main` to the commit. With `--dry-run` it
 * only says what it would do. Nobody can take back what was uploaded, so a person decides that (RULES.md). */
import { createHash } from 'node:crypto';
import { chmodSync, closeSync, copyFileSync, existsSync, mkdirSync, openSync, readdirSync, readFileSync, readSync, renameSync, rmSync, statSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { homedir, hostname, tmpdir, userInfo } from 'node:os';
import { dirname, join } from 'node:path';
import { parseArgs } from 'node:util';
import { currentVrc, resultText } from '../judge/lib/toolchain.ts';
import { type Pins, readPins, type ReleaseFile } from '../pins/pins.ts';
import { crateSources, officialCrates } from './crates.ts';
import { officialFolder } from './fetch.ts';
import { cachedCrate, checkCached, cratesIn } from './lib/crates.ts';
import { describeFolder, differences } from './lib/folder.ts';
import { assetsOf, describeAsset, describeFile, releaseTags } from './lib/release.ts';
import { run, runText } from './lib/run.ts';
import { sha256 } from './lib/sha256.ts';
import { packFolder } from './pack.ts';
import { DEVELOPMENT_TOOLCHAIN, LIBRARY_CRATES, MANIFEST, MANIFEST_FORMAT, toolchainIn } from './toolchain.ts';

const REPOSITORY = join(import.meta.dirname, '..');
const WORK = join(REPOSITORY, 'build/release');

/** The folder of the store that has the proofs of the standard library for each compiler, by its hash (`vrc/src/prove/library.rs`). */
const PROOFS = join(homedir(), '.cache/vega/rattle-store/proofs');

/** The scripts with which whoever has a release makes the copy of Apple's tools, and what those need. */
const SCRIPTS = ['package.json', 'pins/apple.ts', 'pins/ios.ts', 'pins/pins.ts', 'pins/pins.json', 'chain/lib/folder.ts', 'chain/lib/run.ts', 'chain/lib/sha256.ts'];

/** The file that a folder of proofs has if all of them are there. */
const PROVED = 'library.json';

/** What the license of this repository asks for, and the list that `NOTICE` names. */
const NOTICES = ['LICENSE', 'NOTICE', 'ORIGINS.md'];

/** The file with what the judge has said of a toolchain. `judge/run.ts` writes it, and `vrc prove` reads it. */
const RESULT = 'judged.json';

/** The name of the official formatter. */
const FORMATTER = 'rattle_format';

/** What a manifest says beside its files. */
export interface About {
  /** The commit of this repository */
  readonly commit: string;
  readonly pins: Pick<Pins, 'official' | 'tools' | 'apple'>;
}

/** What goes into a release: the path that each file or folder gets there, and where it is now. */
export type Parts = ReadonlyMap<string, string>;

/** A word that must not be in a release, and what it is. */
export interface PrivateWord {
  readonly what: string;
  readonly word: string;
}

/** A release that was made, and that nobody else has yet. */
export interface Release {
  /** `compiler-` and the start of the manifest's hash */
  readonly name: string;
  readonly folder: string;
  readonly manifestSha256: string;
  /** The hash of each file but the manifest, by its path */
  readonly files: ReadonlyMap<string, string>;
}

const READ_BYTES = 1 << 24;

/** Reads a file once, and gives its size and its hash. Throws if it has one of these words. */
function examine(path: string, words: readonly PrivateWord[]): { readonly size: number; readonly hash: string } {
  const wanted = words.map(({ what, word }) => ({ what, bytes: Buffer.from(word) }));
  // A word may start in one part of the file and end in the next one.
  const kept = Math.max(0, ...wanted.map(({ bytes }) => bytes.length - 1));
  const buffer = Buffer.alloc(kept + READ_BYTES);
  const hash = createHash('sha256');
  const file = openSync(path, 'r');
  let [size, before] = [0, 0];
  try {
    for (let count = readSync(file, buffer, before, READ_BYTES, null); count > 0; count = readSync(file, buffer, before, READ_BYTES, null)) {
      size += count;
      hash.update(buffer.subarray(before, before + count));
      const text = buffer.subarray(0, before + count);
      for (const { what, bytes } of wanted) if (text.includes(bytes)) throw new Error(`${path} has ${what}, which must not get into a release`);
      const end = Math.min(kept, text.length);
      text.copy(buffer, 0, text.length - end);
      before = end;
    }
  } finally {
    closeSync(file);
  }
  return { size, hash: hash.digest('hex') };
}

/** What nobody else is to learn of the person and the computer that make a release. */
export function privateWords(repository: string = REPOSITORY): PrivateWord[] {
  const setting = (name: string): string => runText('/bin/sh', ['-c', 'git -C "$1" config "$2" || [ $? = 1 ]', 'sh', repository, name]);
  const words = [
    { what: 'the home folder', word: homedir() },
    { what: 'the name of the user', word: userInfo().username },
    { what: 'the name of this computer', word: hostname().replace(/\.local$/, '') },
    // The official sources name `/tmp`, and it says nothing of anyone.
    { what: 'the folder for temporary files', word: tmpdir().replace(/^(?:\/private)?\/tmp\/?$/, '') },
    { what: 'the folder of this repository', word: repository },
    { what: 'the name of the author', word: setting('user.name') },
    { what: 'the email address of the author', word: setting('user.email') },
  ];
  return words.filter(({ word }) => word !== '');
}

/** Copies the parts into a new folder, and gives their paths there, in order. Who made them and when can't be seen in the copies. */
function copyParts(folder: string, parts: Parts): string[] {
  for (const [path, from] of parts) {
    mkdirSync(dirname(join(folder, path)), { recursive: true });
    // Some of the official sources are links to others. On APFS a copy takes no space.
    run('cp', ['-c', '-R', '-L', from, join(folder, path)]);
    // Most of them are read-only, and another part may go into a folder of this one.
    run('chmod', ['-R', 'u+w', join(folder, path)]);
  }
  const paths = pathsIn(folder);
  for (const path of paths) {
    chmodSync(join(folder, path), path.startsWith('bin/') ? 0o755 : 0o644);
    utimesSync(join(folder, path), 0, 0);
  }
  return paths;
}

/** The paths of all files of a folder, in order. */
function pathsIn(folder: string): string[] {
  const entries = readdirSync(folder, { recursive: true, withFileTypes: true }).filter((entry) => !entry.isDirectory());
  return entries.map((entry) => join(entry.parentPath, entry.name).slice(folder.length + 1)).toSorted();
}

/** Makes the folder of a release out of its parts, below `place`. Its name comes from what is in it, so one that is there already is the
 * same. */
export function assemble(place: string, parts: Parts, { commit, pins }: About, words: readonly PrivateWord[]): Release {
  const { official, tools, apple } = pins;
  if (apple === null) throw new Error('pins.json has no copy of the Apple tools yet. Run: node pins/apple.ts');
  const partial = join(place, `partial-${process.pid}`);
  try {
    mkdirSync(partial, { recursive: true });
    const files = copyParts(partial, parts).map((path) => ({ path, ...examine(join(partial, path), words) }));
    const manifest = {
      format: MANIFEST_FORMAT,
      official: { commit: official.commit, tree: official.tree },
      commit,
      tools: { clang: tools.clang, ld: tools.ld, sdk: tools.sdk, minimumMacos: tools.minimumMacos },
      apple,
      proofs: parts.has(`proofs/${PROVED}`),
      files: files.map(({ path, size, hash }) => ({ path, size, sha256: hash })),
    };
    const text = `${JSON.stringify(manifest, null, 1)}\n`;
    writeFileSync(join(partial, MANIFEST), text);
    utimesSync(join(partial, MANIFEST), 0, 0);
    const manifestSha256 = sha256(text);
    const name = `compiler-${manifestSha256.slice(0, 12)}`;
    const folder = join(place, name);
    rmSync(folder, { recursive: true, force: true });
    renameSync(partial, folder);
    return { name, folder, manifestSha256, files: new Map(files.map(({ path, hash }) => [path, hash])) };
  } finally {
    rmSync(partial, { recursive: true, force: true });
  }
}

/** Makes the archive of a release beside its folder, unless it is there. So what is uploaded is what a person has seen in a dry run. Then
 * unpacks it, and throws unless that gives the same files. */
export function pack({ name, folder, manifestSha256, files }: Release): string {
  const place = dirname(folder);
  const archive = join(place, `${name}.tar.xz`);
  const work = join(place, `archive-${process.pid}`);
  mkdirSync(work);
  try {
    if (!existsSync(archive)) {
      const list = join(work, 'list.txt');
      writeFileSync(list, [MANIFEST, ...files.keys()].map((path) => `${name}/${path}\n`).join(''));
      // Without these flags tar would add the owner's name and the extended attributes that macOS gives to files.
      const plain = ['--no-mac-metadata', '--no-xattrs', '--uid', '0', '--gid', '0', '--uname', '', '--gname', ''];
      run('tar', [...plain, '-cJf', join(work, 'archive'), '-C', place, '-n', '-T', list]);
      renameSync(join(work, 'archive'), archive);
    }
    const unpacked = join(work, 'unpacked');
    mkdirSync(unpacked);
    run('tar', ['-xJf', archive, '-C', unpacked]);
    const listed = new Map([...files, [MANIFEST, manifestSha256]].map(([path = '', hash = '']) => [join(name, path), hash]));
    const problems = differences(listed, describeFolder(unpacked, (_kind, bytes) => sha256(bytes)));
    if (problems !== '') throw new Error(`${archive} doesn't have the files of ${folder}:\n${problems}\nRemove it and run this again`);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
  return archive;
}

/** Throws if this `vrc` builds programs whose atomic operations have no order, as tests have one. */
export function requireOrdered(vrc: string): void {
  const version = runText(vrc, ['--version']);
  if (!/^vrc [\d.]+$/.test(version)) throw new Error(`${vrc} calls itself "${version}". A release has the one without any features`);
}

/** Builds the official formatter with a `vrc`, in a folder of its own, and gives its path. */
export function buildFormatter(vrc: string, work: string): string {
  rmSync(work, { recursive: true, force: true });
  mkdirSync(work, { recursive: true });
  const sources = crateSources();
  // The paths of the sources are in the program. Through a link they are the same for everyone.
  symlinkSync(sources.rattle, join(work, 'official'));
  const crates = officialCrates(sources, 'tools/format/cli');
  const described = crates
    .filter(({ name }) => !LIBRARY_CRATES.some((own) => own === name))
    .map((crate) => {
      const isProgram = crate === crates.at(-1);
      // The build file has two programs of these sources, and so names each dependency twice.
      const dependencies = [...new Set(crate.dependencies)];
      return { name: isProgram ? FORMATTER : crate.name, root: `official/${crate.root}`, dependencies, edition: 2024, features: [], env: {}, debugAssertions: true, library: !isProgram };
    });
  const link = { c: [], frameworks: [], archives: [], bundle: null };
  writeFileSync(join(work, 'vrc.json'), JSON.stringify({ format: 1, program: FORMATTER, target: 'aarch64-macos', minimumSystem: readPins().tools.minimumMacos, crates: described, link, axioms: [] }));
  const formatter = join(work, FORMATTER);
  run(vrc, ['build', '--release', '--manifest', join(work, 'vrc.json'), '--out', formatter]);
  return formatter;
}

/** Indents the lines of a source wrongly, except in items with a derive macro. The formatter leaves those as they are written, since the
 * macro may see their spaces (the official `tools/format/README.md`). */
function indentWrongly(source: string): string {
  let isKept = false;
  const lines = source.split('\n').map((line, index) => {
    isKept ||= line.startsWith('#[derive');
    const changed = isKept || line === '' ? line : ' '.repeat((index * 7) % 11) + line.trimStart();
    if (line === '}') isKept = false;
    return changed;
  });
  return lines.join('\n');
}

/** Throws unless a formatter leaves an official source as it is, and makes the same of one whose lines are indented wrongly. */
export function checkFormatter(formatter: string, work: string): void {
  const source = readFileSync(join(officialFolder(), 'rattle/tools/format/src/lib.rt'), 'utf8');
  const wrong = indentWrongly(source);
  if (wrong === source) throw new Error('no line of the source was changed');
  const file = join(work, 'formatted.rt');
  for (const before of [source, wrong]) {
    writeFileSync(file, before);
    // The second time it has nothing to change.
    for (const time of ['first', 'second']) {
      run(formatter, [file]);
      if (readFileSync(file, 'utf8') !== source) throw new Error(`${formatter} gave something else than the official source, the ${time} time: ${file}`);
    }
  }
}

/** Collects the licenses of the crates that the compiler is linked with and that the notices of the official one lack. */
function collectLicenses(official: string, work: string): Parts {
  const lockFile = 'antt-link/Cargo.lock';
  const others = cratesIn(join(REPOSITORY, lockFile)).filter(({ name, version }) => !existsSync(join(official, 'crates', `${name}-${version}`)));
  checkCached(others, lockFile);
  const parts = new Map<string, string>();
  rmSync(work, { recursive: true, force: true });
  mkdirSync(work, { recursive: true });
  for (const crate of others) {
    const folder = `${crate.name}-${crate.version}`;
    const archive = cachedCrate(crate) ?? '';
    const names = runText('tar', ['-tzf', archive]).split('\n').filter((path) => /(?:^|\/)(?:LICEN[CS]E|COPYING|NOTICE|UNLICENSE)[^/]*$/i.test(path));
    if (names.length === 0) throw new Error(`${archive} has no license`);
    run('tar', ['-xzf', archive, '-C', work, ...names]);
    parts.set(`licenses/crates/${folder}`, join(work, folder));
  }
  return parts;
}

/** Throws unless the judge has passed this commit, and with the very programs that are in a folder. */
export function requireJudged(folder: string, commit: string): void {
  const file = join(folder, RESULT);
  const judged: unknown = existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')) : {};
  const { rattle, vrc } = toolchainIn(folder);
  const wanted = { commit, compiler: sha256(readFileSync(rattle)), vrc: sha256(readFileSync(vrc)) };
  const other = Object.entries(wanted).find(([key, value]) => Reflect.get(Object(judged), key) !== value);
  if (other === undefined) return;
  throw new Error(`${file} doesn't say that the judge has passed the commit ${commit} with this compiler and this vrc: it has another "${other[0]}". Run: node judge/run.ts change`);
}

/** The parts of a folder of proofs, if all are there. What a step took is another time and another amount of memory whenever it runs, so
 * that stays out. */
export function proofsIn(folder: string): Parts {
  if (!existsSync(join(folder, PROVED))) return new Map();
  return new Map(readdirSync(folder).filter((name) => !name.endsWith('.took')).map((name) => [`proofs/${name}`, join(folder, name)]));
}

/** Writes what a release says of the judge, and gives the file. It is the same whichever tier has passed last, since each has what
 * `change` has. */
function writeResult(toolchain: string, commit: string, work: string): string {
  const file = join(work, RESULT);
  writeFileSync(file, resultText(toolchainIn(toolchain), commit, 'change'));
  return file;
}

/** Finds the parts of a release in the toolchain of this worktree and in what it was made of. */
function findParts(toolchain: string, commit: string, isJudged: boolean): Parts {
  const { rattle, vrc, runtime, library, harness } = toolchainIn(toolchain);
  const formatter = buildFormatter(vrc, join(WORK, 'format'));
  checkFormatter(formatter, join(WORK, 'format'));
  const notices = join(packFolder(), 'notices');
  return new Map([
    ['bin/rattle', rattle],
    ['bin/vrc', vrc],
    [`bin/${FORMATTER}`, formatter],
    ['runtime', runtime],
    ['runtime/runtime.h', join(REPOSITORY, 'runtime/runtime.h')],
    ['library', library],
    ...LIBRARY_CRATES.map((crate): [string, string] => [`library/${crate}/src`, join(officialFolder(), 'rattle/library', crate, 'src')]),
    ['harness', harness],
    ...proofsIn(join(PROOFS, sha256(readFileSync(rattle)))),
    ...(isJudged ? [[RESULT, writeResult(toolchain, commit, WORK)] as const] : []),
    ...[...SCRIPTS, ...NOTICES].map((path): [string, string] => [path, join(REPOSITORY, path)]),
    ['licenses', notices],
    ...collectLicenses(notices, join(WORK, 'licenses')),
  ]);
}

/** The tag of a release of the compiler. */
const NUMBERED = /^r(\d+)$/;

/** What to upload, and where. */
export interface Publication {
  /** A worktree of this repository, whose `origin` is the one on GitHub */
  readonly worktree: string;
  /** The name of the repository on GitHub */
  readonly repository: string;
  readonly commit: string;
  /** The release that the archive has */
  readonly folder: string;
  readonly archive: string;
  readonly manifestSha256: string;
}

/** What a publication would do. */
export interface Plan {
  readonly tag: string;
  /** Whether the release is there already, because an earlier run was ended before it moved `main` */
  readonly isUploaded: boolean;
}

/** Throws unless a worktree has the files of a commit and no others. */
function requireCommitted(worktree: string, commit: string): void {
  const head = runText('git', ['-C', worktree, 'rev-parse', 'HEAD']);
  if (head !== commit) throw new Error(`${worktree} is at ${head}, and not at ${commit}`);
  if (runText('git', ['-C', worktree, 'status', '--porcelain']) !== '') throw new Error(`${worktree} has changes that are in no commit`);
}

/** Throws unless a commit may be released: others have it, and `main` can move to it without losing anything. */
function requireReleasable(worktree: string, commit: string): void {
  const git = (...args: readonly string[]): string => runText('git', ['-C', worktree, ...args]);
  git('fetch', '--quiet', 'origin', 'dev', 'main');
  for (const [below, above, why] of [[commit, 'origin/dev', 'push it first'], ['origin/main', commit, '`main` would lose commits']] as const) {
    if (git('merge-base', below, above) !== git('rev-parse', below)) throw new Error(`${below} is not in ${above}: ${why}`);
  }
}

/** Finds the number of a publication, and throws if it isn't possible. Changes nothing but what git knows of `origin`. */
export function planPublication({ worktree, repository, commit, folder, archive }: Publication): Plan {
  requireCommitted(worktree, commit);
  requireReleasable(worktree, commit);
  requireJudged(folder, commit);
  // Only its owner sees a draft, so `main` must not move to the commit of one.
  const [draft] = releaseTags(repository, 'draft').filter((tag) => NUMBERED.test(tag));
  if (draft !== undefined) throw new Error(`an upload to ${draft} was ended before it was done. Remove what it left and run this again: gh release delete ${draft} --repo ${repository}`);
  const file = describeFile(archive);
  const numbers = releaseTags(repository).flatMap((tag) => NUMBERED.exec(tag)?.[1] ?? []).map(Number);
  for (const number of numbers) {
    const release = `r${number}`;
    const found = assetsOf({ repository, release }).find((line) => line.startsWith(`${file.name} `));
    if (found === undefined) continue;
    // The manifest is the same, but not the archive of it. Whoever has pinned that release must find what they have pinned.
    if (found !== describeAsset(file)) throw new Error(`the release ${release} has ${found}, and here it is ${describeAsset(file)}. A release is never changed`);
    return { tag: release, isUploaded: true };
  }
  return { tag: `r${Math.max(0, ...numbers) + 1}`, isUploaded: false };
}

/** Uploads the archive as a release, and then moves `main` to its commit. */
export function publish(publication: Publication): Plan {
  const plan = planPublication(publication);
  const { worktree, repository, commit, archive, manifestSha256 } = publication;
  const file: ReleaseFile = describeFile(archive);
  if (!plan.isUploaded) {
    const notes = `The compiler of commit ${commit}, for Macs with Apple silicon.\n\n- ${file.name}: SHA-256 ${file.sha256}\n- its ${MANIFEST}: SHA-256 ${manifestSha256}\n\nREADME.md says how to install it.`;
    run('gh', ['release', 'create', plan.tag, '--repo', repository, '--target', commit, '--title', plan.tag, '--notes', notes, archive]);
    if (!releaseTags(repository).includes(plan.tag)) throw new Error(`GitHub doesn't show ${plan.tag} to everyone`);
    const found = assetsOf({ repository, release: plan.tag });
    if (found.join('\n') !== describeAsset(file)) throw new Error(`GitHub has other files in ${plan.tag} than were uploaded:\n${found.join('\n')}`);
  }
  run('git', ['-C', worktree, 'push', '--quiet', 'origin', `${commit}:refs/heads/main`]);
  return plan;
}

/** How many files and bytes each part of a release has. */
function describeContents({ folder, files }: Release): string[] {
  const parts = new Map<string, { files: number; bytes: number }>();
  for (const path of files.keys()) {
    const [name = ''] = path.startsWith('bin/') ? [path] : path.split('/');
    const part = parts.get(name) ?? { files: 0, bytes: 0 };
    parts.set(name, { files: part.files + 1, bytes: part.bytes + statSync(join(folder, path)).size });
  }
  return [...parts].map(([name, part]) => `  ${name}: ${part.files} files, ${part.bytes} bytes`);
}

async function release(isDry: boolean): Promise<void> {
  // The manifest names the commit, so that has to be what this is made of.
  const commit = runText('git', ['-C', REPOSITORY, 'rev-parse', 'HEAD']);
  requireCommitted(REPOSITORY, commit);
  // A dry run goes on, and then says why this is no release.
  const problems: string[] = [];
  const passes = (check: () => void): boolean => {
    try {
      check();
      return true;
    } catch (error) {
      if (!isDry) throw error;
      problems.push(error instanceof Error ? error.message : String(error));
      return false;
    }
  };
  passes(() => requireReleasable(REPOSITORY, commit));
  requireOrdered(await currentVrc());
  const isJudged = passes(() => requireJudged(DEVELOPMENT_TOOLCHAIN, commit));
  const pins = readPins();
  const made = assemble(WORK, findParts(DEVELOPMENT_TOOLCHAIN, commit, isJudged), { commit, pins }, privateWords());
  // Some of the files were copied from this worktree, a while after the first look at it.
  requireCommitted(REPOSITORY, commit);
  console.log(`${made.folder} has ${made.files.size + 1} files:\n${describeContents(made).join('\n')}`);
  console.log(`${MANIFEST}: SHA-256 ${made.manifestSha256}`);
  const archive = pack(made);
  const file = describeFile(archive);
  console.log(`${archive}: ${file.size} bytes, SHA-256 ${file.sha256}`);
  if (problems.length > 0) {
    console.log(`this is not for release:\n${problems.join('\n')}`);
    return;
  }
  const publication: Publication = { worktree: REPOSITORY, repository: pins.mirror.repository, commit, folder: made.folder, archive, manifestSha256: made.manifestSha256 };
  const { tag, isUploaded } = isDry ? planPublication(publication) : publish(publication);
  const what = isUploaded ? `${pins.mirror.repository} has it already as ${tag}` : `${isDry ? 'this would be' : 'this is now'} ${tag} of ${pins.mirror.repository}`;
  console.log(`${what}, and main ${isDry ? 'would be' : 'is'} at ${commit}`);
}

if (import.meta.main) {
  const { values } = parseArgs({ options: { 'dry-run': { type: 'boolean', default: false } } });
  await release(values['dry-run']);
}
