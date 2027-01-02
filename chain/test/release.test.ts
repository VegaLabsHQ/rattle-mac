/* Tests of the releases, with small files in place of the compiler, a fake `gh`, and a folder in place of the repository on GitHub. */
import assert from 'node:assert/strict';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { homedir, hostname, tmpdir, userInfo } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { resultText } from '../../judge/lib/toolchain.ts';
import { readPins } from '../../pins/pins.ts';
import { describeFile } from '../lib/release.ts';
import { run, runText } from '../lib/run.ts';
import { sha256 } from '../lib/sha256.ts';
import { assemble, buildFormatter, checkFormatter, pack, type Parts, planPublication, privateWords, proofsIn, type Publication, publish, type Release, requireOrdered } from '../release.ts';
import { developmentVrc, toolchainIn } from '../toolchain.ts';
import { changeByte, modeOf, writeAll } from './lib/files.ts';

const work = mkdtempSync(join(tmpdir(), 'vega-release-test-'));
after(() => {
  run('chmod', ['-R', 'u+w', work]);
  rmSync(work, { recursive: true });
});

const COMMIT = '1'.repeat(40);
const ABOUT = { commit: COMMIT, pins: readPins() };

/** Writes a program that is a shell script. */
function writeScript(file: string, script: string): string {
  writeFileSync(file, `#!/bin/sh\n${script}\n`);
  chmodSync(file, 0o755);
  return file;
}

/** Writes what a release is made of into a new folder. */
function makeParts(name: string): Parts {
  const from = join(work, name, 'from');
  writeAll(from, { rattle: 'compiler', 'runtime/start.o': 'object', 'runtime.h': 'header', 'library/core.bodies': 'bodies', 'shared/lib.rt': 'source', 'notices/README.md': 'notices', 'mine/LICENSE': 'license' });
  mkdirSync(join(from, 'src'));
  symlinkSync('../shared/lib.rt', join(from, 'src/lib.rt'));
  return new Map([
    ['bin/rattle', join(from, 'rattle')],
    ['runtime', join(from, 'runtime')],
    ['runtime/runtime.h', join(from, 'runtime.h')],
    ['library', join(from, 'library')],
    ['library/core/src', join(from, 'src')],
    ['licenses', join(from, 'notices')],
    ['licenses/crates/mine', join(from, 'mine')],
  ]);
}

function make(name: string, parts: Parts = makeParts(name)): Release {
  return assemble(join(work, name, 'release'), parts, ABOUT, []);
}

test('a manifest depends only on what is in the release', () => {
  const first = make('first');
  const parts = makeParts('second');
  // Other times, other permissions and another order.
  run('chmod', ['-R', 'a-w', join(work, 'second/from/notices'), join(work, 'second/from/runtime')]);
  utimesSync(join(work, 'second/from/rattle'), 1e9, 1e9);
  chmodSync(join(work, 'second/from/rattle'), 0o755);
  const second = make('second', new Map([...parts].toReversed().toSorted(([a], [b]) => a.length - b.length)));
  const texts = [first, second].map(({ folder }) => readFileSync(join(folder, 'manifest.json'), 'utf8'));
  assert.equal(texts[0], texts[1]);
  assert.equal(first.name, second.name);
  assert.equal(first.name, `compiler-${sha256(texts[0] ?? '').slice(0, 12)}`);
  const { files, ...rest } = JSON.parse(texts[0] ?? '');
  const { official, tools, apple } = readPins();
  assert.deepEqual(rest, {
    format: 1,
    official: { commit: official.commit, tree: official.tree },
    commit: COMMIT,
    tools: { clang: tools.clang, ld: tools.ld, sdk: tools.sdk, minimumMacos: tools.minimumMacos },
    apple,
    proofs: false,
  });
  const expected = { 'bin/rattle': 'compiler', 'library/core.bodies': 'bodies', 'library/core/src/lib.rt': 'source', 'licenses/README.md': 'notices', 'licenses/crates/mine/LICENSE': 'license', 'runtime/runtime.h': 'header', 'runtime/start.o': 'object' };
  assert.deepEqual(files, Object.entries(expected).map(([path, text]) => ({ path, size: text.length, sha256: sha256(text) })));
  for (const path of Object.keys(expected)) assert.equal(modeOf(join(second.folder, path)), path === 'bin/rattle' ? 0o755 : 0o644, path);
  // The commit is in it, so the next one has another name.
  const later = assemble(join(work, 'first/release'), makeParts('later'), { ...ABOUT, commit: '2'.repeat(40) }, []);
  assert.notEqual(later.name, first.name);
  assert.deepEqual(readdirSync(join(work, 'first/release')).toSorted(), [first.name, later.name].toSorted());
});

test('a manifest says whether the release has the proofs, and not what they took', () => {
  const proofs = join(work, 'proofs');
  writeAll(proofs, { 'core.theorem': 'theorem', 'core.theorem.made': '{}', 'core.theorem.took': '{"seconds":1}', 'sources/Lib.antt': 'logic' });
  assert.deepEqual([...proofsIn(proofs)], [], 'without its list, a folder has only a part of them');
  writeAll(proofs, { 'library.json': '{}' });
  const { folder, files } = make('proved', new Map([...makeParts('proved'), ...proofsIn(proofs)]));
  assert.equal(JSON.parse(readFileSync(join(folder, 'manifest.json'), 'utf8')).proofs, true);
  assert.deepEqual([...files.keys()].filter((path) => path.startsWith('proofs/')), ['core.theorem', 'core.theorem.made', 'library.json', 'sources/Lib.antt'].map((name) => `proofs/${name}`));
});

test('nothing in a release names the person or the computer that made it', () => {
  const repository = join(work, 'a repository');
  run('git', ['init', '--quiet', repository]);
  for (const [name, value] of [['user.name', 'Example Author'], ['user.email', 'author@example.com']] as const) run('git', ['-C', repository, 'config', name, value]);
  const words = privateWords(repository).map(({ word }) => word);
  for (const word of [homedir(), userInfo().username, hostname().replace(/\.local$/, ''), tmpdir(), repository, 'Example Author', 'author@example.com']) assert.ok(words.includes(word), `${word.length} letters`);
  assert.ok(privateWords().some(({ word }) => word === join(import.meta.dirname, '../..')));
  const [place, file] = [join(work, 'private/release'), join(work, 'private/file')];
  mkdirSync(place, { recursive: true });
  const refused = (bytes: string | Buffer): void => {
    writeFileSync(file, bytes);
    const parts = new Map([...makeParts(`private/${sha256(bytes)}`), ['harness/plain.rt', file]]);
    assert.throws(() => assemble(place, parts, ABOUT, [{ what: 'the other word', word: 'other' }, { what: 'the name of the pet', word: 'Example Pet' }]), /harness\/plain\.rt has the name of the pet, which must not get into a release/);
    assert.deepEqual(readdirSync(place), [], 'nothing is left of it');
  };
  refused('by Example Pet');
  refused(Buffer.from('\0\xff\0Example Pet\0', 'latin1'));
  // It is found wherever a part of the file ends that is read at once.
  const large = Buffer.alloc((1 << 24) + 100, '.');
  large.write('Example Pet', (1 << 24) - 5);
  refused(large);
  writeFileSync(file, 'by Example Pe');
  assemble(place, new Map([...makeParts('private/right'), ['harness/plain.rt', file]]), ABOUT, [{ what: 'the name of the pet', word: 'Example Pet' }]);
});

test('an archive has the files of its release and nobody is its owner', () => {
  const made = make('archive');
  const archive = pack(made);
  assert.equal(archive, `${made.folder}.tar.xz`);
  const listed = runText('tar', ['-tvf', archive]).split('\n').map((line) => line.split(/ +/));
  assert.deepEqual(listed.map((line) => line.at(-1)), ['manifest.json', ...made.files.keys()].map((path) => `${made.name}/${path}`));
  for (const [mode, , user, group] of listed) assert.match(`${mode} ${user} ${group}`, /^-rw[x-]r-[x-]r-[x-] 0 0$/);
  // What a person has seen in a dry run is uploaded, and not another archive of the same files.
  const { sha256: before } = describeFile(archive);
  utimesSync(archive, 1, 1);
  assert.equal(pack(made), archive);
  assert.equal(describeFile(archive).sha256, before);
  // An archive with other files isn't taken for the one of this release.
  writeFileSync(join(made.folder, 'runtime/start.o'), 'another');
  rmSync(archive);
  assert.throws(() => pack(made), /doesn't have the files of .*:\nchanged: compiler-\w+\/runtime\/start\.o\nRemove it/);
  changeByte(archive);
  assert.throws(() => pack(made));
  assert.deepEqual(readdirSync(join(work, 'archive/release')).toSorted(), [made.name, `${made.name}.tar.xz`]);
});

/** The commands of `gh` that a release needs, for the releases of a folder. A draft has a file `draft` beside its folder. */
const GH = `
echo "$@" >> "$GH_RELEASES/../log"
case "$1 $2" in
  'release list') cd "$GH_RELEASES" && for each in *; do
    [ -d "$each" ] && case "$*" in
      *'.isDraft == true'*) [ -e "$each.draft" ] ;;
      *'.isDraft == false'*) [ ! -e "$each.draft" ] ;;
    esac && echo "$each"
  done; true ;;
  'release view') cd "$GH_RELEASES/$3" && for file in *; do echo "$file $(stat -f %z "$file") sha256:$(shasum -a 256 "$file" | cut -d' ' -f1)"; done ;;
  'release create') mkdir "$GH_RELEASES/$3" && for file; do :; done && cp "$file" "$GH_RELEASES/$3/" ;;
  *) exit 9 ;;
esac`;

/** A repository on GitHub with the branches `main` and `dev`, of which `dev` has one commit more, and a worktree of it. */
function makeGitHub(name: string): { readonly publication: Publication; readonly git: (...args: string[]) => string; readonly releases: string; readonly mainNow: () => string } {
  const folder = join(work, name);
  const [origin, worktree, releases, tools] = ['origin.git', 'worktree', 'releases', 'tools'].map((part) => join(folder, part)) as [string, string, string, string];
  for (const each of [worktree, releases, tools]) mkdirSync(each, { recursive: true });
  run('git', ['init', '--quiet', '--bare', origin]);
  const git = (...args: string[]): string => runText('git', ['-C', worktree, '-c', 'user.name=Test', '-c', 'user.email=test@example.com', ...args]);
  git('init', '--quiet', '--initial-branch=work');
  git('remote', 'add', 'origin', origin);
  git('commit', '--quiet', '--allow-empty', '--message', 'one');
  git('push', '--quiet', 'origin', 'HEAD:refs/heads/main');
  git('commit', '--quiet', '--allow-empty', '--message', 'two');
  git('push', '--quiet', 'origin', 'HEAD:refs/heads/dev');
  writeScript(join(tools, 'gh'), GH);
  process.env['PATH'] = `${tools}:${USUAL_PATH}`;
  process.env['GH_RELEASES'] = releases;
  const [archive, made, commit] = [join(folder, 'compiler-abc.tar.xz'), join(folder, 'compiler-abc'), git('rev-parse', 'HEAD')];
  writeFileSync(archive, 'an archive');
  writeAll(made, { 'bin/rattle': 'compiler', 'bin/vrc': 'vrc' });
  writeFileSync(join(made, 'judged.json'), resultText(toolchainIn(made), commit, 'change'));
  const publication = { worktree, repository: 'example/compiler', commit, folder: made, archive, manifestSha256: sha256('manifest') };
  return { publication, git, releases, mainNow: () => runText('git', ['-C', origin, 'rev-parse', 'main']) };
}

const USUAL_PATH = process.env['PATH'];
after(() => void (process.env['PATH'] = USUAL_PATH));

test('a release gets the next number, and then main moves to its commit', () => {
  const { publication, git, releases, mainNow } = makeGitHub('publish');
  const before = mainNow();
  for (const tag of ['r2', 'r10', 'source-9', 'r3-old']) mkdirSync(join(releases, tag));
  writeFileSync(join(releases, 'r2/compiler-other.tar.xz'), 'another');
  writeFileSync(join(releases, 'r10/compiler-abcd.tar.xz'), 'another');
  assert.deepEqual(planPublication(publication), { tag: 'r11', isUploaded: false });
  assert.ok(!existsSync(join(releases, 'r11')), 'a plan uploads nothing');
  assert.equal(mainNow(), before, 'nor does it move main');
  assert.deepEqual(publish(publication), { tag: 'r11', isUploaded: false });
  assert.equal(readFileSync(join(releases, 'r11/compiler-abc.tar.xz'), 'utf8'), 'an archive');
  assert.equal(mainNow(), publication.commit);
  const created = readFileSync(join(releases, '../log'), 'utf8').split('\n').filter((line) => line.startsWith('release create'));
  assert.equal(created.length, 1);
  assert.match(created[0] ?? '', new RegExp(`^release create r11 --repo example/compiler --target ${git('rev-parse', 'HEAD')} `));
});

test('a run that was ended after the upload only moves main', () => {
  const { publication, releases, mainNow } = makeGitHub('again');
  mkdirSync(join(releases, 'r1'));
  writeFileSync(join(releases, 'r1/compiler-abc.tar.xz'), 'an archive');
  assert.deepEqual(publish(publication), { tag: 'r1', isUploaded: true });
  assert.deepEqual(readdirSync(releases), ['r1']);
  assert.equal(mainNow(), publication.commit);
});

test('a release that is there is never changed', () => {
  const { publication, releases, mainNow } = makeGitHub('changed');
  const before = mainNow();
  mkdirSync(join(releases, 'r1'));
  writeFileSync(join(releases, 'r1/compiler-abc.tar.xz'), 'another archive');
  assert.throws(() => publish(publication), /the release r1 has compiler-abc\.tar\.xz 15 sha256:\w+, and here it is compiler-abc\.tar\.xz 10 sha256:\w+\. A release is never changed/);
  assert.equal(readFileSync(join(releases, 'r1/compiler-abc.tar.xz'), 'utf8'), 'another archive');
  assert.equal(mainNow(), before);
});

test('main does not move if GitHub has other bytes than were uploaded', () => {
  const { publication, releases, mainNow } = makeGitHub('damaged');
  const before = mainNow();
  writeScript(join(work, 'damaged/tools/gh'), GH.replace('cp "$file" "$GH_RELEASES/$3/"', 'echo damaged > "$GH_RELEASES/$3/compiler-abc.tar.xz"'));
  assert.throws(() => publish(publication), /GitHub has other files in r1 than were uploaded/);
  assert.ok(existsSync(join(releases, 'r1')));
  assert.equal(mainNow(), before);
});

test('only a commit that others have and that main can move to is released', () => {
  const { publication, git, releases } = makeGitHub('refused');
  git('commit', '--quiet', '--allow-empty', '--message', 'three');
  const own = { ...publication, commit: git('rev-parse', 'HEAD') };
  assert.throws(() => publish(own), /is not in origin\/dev: push it first/);
  // Somebody has committed to main alone.
  git('checkout', '--quiet', 'HEAD~2');
  git('commit', '--quiet', '--allow-empty', '--message', 'other');
  git('push', '--quiet', 'origin', 'HEAD:refs/heads/main');
  assert.throws(() => publish(publication), /worktree is at \w{40}, and not at \w{40}$/);
  git('checkout', '--quiet', publication.commit);
  assert.throws(() => publish(publication), /origin\/main is not in \w{40}: `main` would lose commits/);
  assert.deepEqual(readdirSync(releases), []);
});

test('an upload that was ended is no release', () => {
  const { publication, releases, mainNow } = makeGitHub('draft');
  const before = mainNow();
  mkdirSync(join(releases, 'r1'));
  writeFileSync(join(releases, 'r1/compiler-abc.tar.xz'), 'an archive');
  writeFileSync(join(releases, 'r1.draft'), '');
  assert.throws(() => publish(publication), /an upload to r1 was ended before it was done\. .*: gh release delete r1 --repo example\/compiler$/);
  assert.equal(mainNow(), before);
  rmSync(join(releases, 'r1'), { recursive: true });
  rmSync(join(releases, 'r1.draft'));
  // One that GitHub keeps to its owner.
  writeScript(join(work, 'draft/tools/gh'), GH.replace('mkdir "$GH_RELEASES/$3"', '$& && touch "$GH_RELEASES/$3.draft"'));
  assert.throws(() => publish(publication), /GitHub doesn't show r1 to everyone/);
  assert.equal(mainNow(), before);
});

test('only what the judge has passed is released, and only without other changes', () => {
  const { publication, releases, mainNow } = makeGitHub('judged');
  const before = mainNow();
  const { folder, commit, worktree } = publication;
  const result = join(folder, 'judged.json');
  const right = readFileSync(result, 'utf8');
  const refused = (expected: RegExp): void => {
    assert.throws(() => publish(publication), expected);
    assert.deepEqual(readdirSync(releases), []);
    assert.equal(mainNow(), before);
  };
  writeFileSync(result, resultText(toolchainIn(folder), '2'.repeat(40), 'change'));
  refused(/it has another "commit"\. Run: node judge\/run\.ts change/);
  rmSync(result);
  refused(/it has another "commit"/);
  writeFileSync(result, right);
  for (const [program, name] of [['rattle', 'compiler'], ['vrc', 'vrc']] as const) {
    const file = join(folder, 'bin', program);
    const text = readFileSync(file, 'utf8');
    writeFileSync(file, `${text} of other sources`);
    refused(new RegExp(`it has another "${name}"`));
    writeFileSync(file, text);
  }
  writeFileSync(join(worktree, 'more.txt'), '');
  refused(/worktree has changes that are in no commit/);
  rmSync(join(worktree, 'more.txt'));
  assert.deepEqual(publish(publication), { tag: 'r1', isUploaded: false });
  assert.equal(mainNow(), commit);
});

test('a release has no vrc of the tests', () => {
  requireOrdered(writeScript(join(work, 'vrc'), 'echo "vrc 0.1.0"'));
  assert.throws(() => requireOrdered(writeScript(join(work, 'vrc'), 'echo "vrc 0.1.0 weak-atomics"')), /calls itself "vrc 0\.1\.0 weak-atomics"/);
});

test('the formatter gives the official layout, and one that does not is refused', () => {
  const folder = join(work, 'format');
  const formatter = buildFormatter(developmentVrc(), folder);
  checkFormatter(formatter, folder);
  assert.throws(() => checkFormatter('/usr/bin/true', folder), /gave something else than the official source, the first time/);
  assert.throws(() => checkFormatter(writeScript(join(folder, 'adds'), 'echo >> "$1"'), folder), /the first time/);
});
