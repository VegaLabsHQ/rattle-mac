/* Tests of the copy of Apple's tools: a build with the real copy, and what is refused, with small fake tools. */
import assert from 'node:assert/strict';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { after, test } from 'node:test';
import { run, runText } from '../../chain/lib/run.ts';
import { type AppleRequest, type AppleSource, appleFolder, appleTools, ensureApple, installedSource } from '../apple.ts';
import { readPins } from '../pins.ts';

const work = mkdtempSync(join(tmpdir(), 'vega-apple-test-'));
after(() => {
  run('chmod', ['-R', 'u+w', work]);
  rmSync(work, { recursive: true });
});

const VERSIONS = { clang: 'clang-1.2.3', ld: 'ld-4', sdk: '5.6' };

function write(path: string, text: string): void {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
}

/** A file of the build test. */
function file(name: string): string {
  return join(work, name);
}

/** Makes an installed toolchain and SDK out of small text files. */
function fakeSource(name: string): AppleSource {
  const toolchain = join(work, name, 'toolchain');
  const sdk = join(work, name, 'MacOSX.sdk');
  for (const program of ['clang', 'ld', 'dsymutil', 'ar', 'libtool', 'llvm-nm', 'llvm-otool', 'otool-classic', 'llvm-objdump']) write(join(toolchain, 'usr/bin', program), `program ${program}`);
  symlinkSync('libtool', join(toolchain, 'usr/bin/ranlib'));
  symlinkSync('llvm-nm', join(toolchain, 'usr/bin/nm'));
  symlinkSync('llvm-otool', join(toolchain, 'usr/bin/otool'));
  for (const library of ['libtapi', 'libcodedirectory', 'libLTO', 'libswiftDemangle']) write(join(toolchain, `usr/lib/${library}.dylib`), `library ${library}`);
  write(join(toolchain, 'usr/lib/clang/1/include/stdint.h'), 'typedef int int32_t;');
  write(join(sdk, 'usr/include/stdio.h'), 'int puts(const char *);');
  return { toolchain, sdk, versions: VERSIONS };
}

/** What a copy of the fake tools must have. */
const COPIED = [
  'file sdk/usr/include/stdio.h',
  'file tc/usr/bin/ar',
  'file tc/usr/bin/clang',
  'file tc/usr/bin/dsymutil',
  'file tc/usr/bin/ld',
  'file tc/usr/bin/libtool',
  'file tc/usr/bin/llvm-nm',
  'file tc/usr/bin/llvm-objdump',
  'file tc/usr/bin/llvm-otool',
  'link tc/usr/bin/nm',
  'link tc/usr/bin/otool',
  'file tc/usr/bin/otool-classic',
  'link tc/usr/bin/ranlib',
  'file tc/usr/lib/clang/1/include/stdint.h',
  'file tc/usr/lib/libLTO.dylib',
  'file tc/usr/lib/libcodedirectory.dylib',
  'file tc/usr/lib/libswiftDemangle.dylib',
  'file tc/usr/lib/libtapi.dylib',
];

function request(name: string, changes: Partial<AppleRequest> = {}): AppleRequest {
  return { folder: join(work, name, 'copy'), versions: VERSIONS, pin: null, findSource: () => fakeSource(name), ...changes };
}

function noSource(): AppleSource {
  throw new Error('the installed tools were looked for although there is a copy');
}

/** Changes one byte of a file that may be read-only. */
function changeByte(path: string): void {
  const bytes = readFileSync(path);
  bytes[0] = (bytes[0] ?? 0) ^ 1;
  chmodSync(path, 0o755);
  writeFileSync(path, bytes);
}

test('the copy builds and runs a C program without Xcode on the path', () => {
  const { tools, apple } = readPins();
  ensureApple({ folder: appleFolder(), versions: tools, pin: apple, findSource: installedSource });
  const { bin, clang, ld, sdk } = appleTools();
  const env = { PATH: '/usr/bin:/bin', DEVELOPER_DIR: '/nonexistent' };
  writeFileSync(file('sum.c'), 'int sum_to(int n) { int s = 0; for (int i = 1; i <= n; i++) s += i; return s; }\n');
  writeFileSync(
    file('main.c'),
    `#include <CoreFoundation/CoreFoundation.h>
#include <stdio.h>
int sum_to(int n);
int main(int argc, char **argv) {
  (void)argv;
  CFStringRef text = CFStringCreateWithCString(NULL, "pinned", kCFStringEncodingUTF8);
  printf("%ld %d\\n", (long)CFStringGetLength(text), sum_to(argc * 100));
  CFRelease(text);
  return 0;
}
`,
  );
  const flags = ['-isysroot', sdk, `-fuse-ld=${ld}`, '-mmacosx-version-min=14.4', '-ffp-contract=off', '-O3', '-flto=thin'];
  // `-v` prints each program that clang runs and each folder that it searches.
  const steps = runText('sh', ['-c', 'exec "$0" "$@" 2>&1', clang, '-v', ...flags, file('sum.c'), file('main.c'), '-framework', 'CoreFoundation', '-o', file('program')], { env });
  assert.ok(steps.includes(`"${ld}"`), 'clang ran the linker of the copy');
  assert.doesNotMatch(steps, /\/Applications\/|\/Library\/Developer\//, 'clang used nothing of an installed Xcode');
  assert.equal(runText(file('program'), [], { env }), '6 5050');

  // The other tools find the programs that they run in the copy, too.
  run(clang, ['-isysroot', sdk, '-O1', '-c', file('sum.c'), '-o', file('sum.o')], { env });
  run(join(bin, 'ar'), ['rcs', file('libsum.a'), file('sum.o')], { env });
  assert.match(runText(join(bin, 'nm'), [file('libsum.a')], { env }), / T _sum_to$/m);
  assert.match(runText(join(bin, 'otool'), ['-l', file('sum.o')], { env }), /LC_SYMTAB/);
  assert.match(runText(join(bin, 'otool'), ['-tV', file('sum.o')], { env }), /_sum_to:/);
  assert.match(runText(join(bin, 'dsymutil'), ['--version'], { env }), /LLVM/);
});

test('a copy is made once and then only checked', () => {
  const first = ensureApple(request('once'));
  assert.equal(first.isNew, true);
  assert.equal(readFileSync(join(work, 'once/copy/tc/usr/bin/nm'), 'utf8'), 'program llvm-nm');
  const list = readFileSync(join(work, 'once/copy/files.txt'), 'utf8');
  assert.deepEqual(
    [...list.matchAll(/^(\w+) [0-9a-f]{64} (.*)$/gm)].map(([, kind, path]) => `${kind} ${path}`),
    COPIED,
  );
  for (const path of ['', 'tc/usr/bin', 'tc/usr/lib/clang/1/include', 'sdk/usr/include']) {
    assert.equal(statSync(join(work, 'once/copy', path)).mode & 0o777, 0o555, `the folder "${path}" is read-only`);
  }
  const second = ensureApple(request('once', { pin: first.pin, findSource: noSource }));
  assert.deepEqual(second, { pin: first.pin, isNew: false });
});

test('a copy that somebody else has made meanwhile is used', () => {
  const findSource = (): AppleSource => {
    ensureApple(request('both'));
    return fakeSource('both/other');
  };
  const { pin } = ensureApple(request('both', { findSource }));
  assert.deepEqual(readdirSync(join(work, 'both')).filter((name) => name.startsWith('copy')), ['copy']);
  assert.deepEqual(ensureApple(request('both', { pin, findSource: noSource })), { pin, isNew: false });
});

test('a copy with one changed byte is refused by the name of the file', () => {
  const { pin } = ensureApple(request('byte'));
  changeByte(join(work, 'byte/copy/tc/usr/bin/ld'));
  assert.throws(() => ensureApple(request('byte', { pin, findSource: noSource })), /^Error: .*does not hold the pinned files:\nchanged: tc\/usr\/bin\/ld\n/);
});

test('a missing file and an added file are refused by name', () => {
  const { pin } = ensureApple(request('files'));
  const include = join(work, 'files/copy/sdk/usr/include');
  chmodSync(include, 0o755);
  rmSync(join(include, 'stdio.h'));
  writeFileSync(join(include, 'other.h'), '');
  assert.throws(() => ensureApple(request('files', { pin, findSource: noSource })), /missing: sdk\/usr\/include\/stdio\.h\nnot in the list: sdk\/usr\/include\/other\.h/);
});

test('a copy whose list was changed along with a file is refused by the pin', () => {
  const { pin } = ensureApple(request('list'));
  changeByte(join(work, 'list/copy/files.txt'));
  assert.throws(() => ensureApple(request('list', { pin, findSource: noSource })), /files\.txt has SHA-256 [0-9a-f]{64}, but pins\.json has/);
});

test('without a copy, other installed versions end with both versions and make nothing', () => {
  for (const tool of ['clang', 'ld', 'sdk'] as const) {
    const wanted = request(`version-${tool}`, { versions: { ...VERSIONS, [tool]: 'pinned-9' } });
    assert.throws(() => ensureApple(wanted), new RegExp(`this Mac has ${tool} ${VERSIONS[tool]}, but pins\\.json has pinned-9`));
    assert.equal(existsSync(wanted.folder), false);
  }
});

test('a new copy that is not the pinned one is refused and removed', () => {
  const { pin } = ensureApple(request('pinned'));
  const other = request('other', { pin });
  assert.throws(() => ensureApple({ ...other, pin: { ...pin, sha256: '0'.repeat(64) } }), /This is another copy than the pinned one/);
  assert.equal(existsSync(other.folder), false);
});
