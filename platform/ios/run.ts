/* Checks that a library in Rattle can be a part of an app for iOS, where the `main` isn't ours: builds it for devices and for the
 * simulator, looks at which functions of the system it calls, and links an app in Swift with it.
 * usage: node platform/ios/run.ts [names|variadics|mac|simulator]...
 * With names, it does only these. It needs the toolchain of this worktree. Nothing of iOS runs without a runtime of the simulator, and
 * this doesn't get one: then the same app runs on macOS only, and the result says so. */
import assert from 'node:assert/strict';
import { mkdirSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { type Limits, inParallel, runMeasured, within } from '../../chain/lib/measure.ts';
import { run, runText } from '../../chain/lib/run.ts';
import { systemVariadics } from '../../chain/lib/translator.ts';
import { readDeclarations } from '../../judge/csig/variadic.ts';
import { buildProgram, LEVELS, type ProgramRequest } from '../../judge/lib/build.ts';
import { isObject } from '../../judge/lib/json.ts';
import type { Counts } from '../../judge/lib/result.ts';
import { REPOSITORY, runSteps, type Step } from '../../judge/lib/steps.ts';
import { appleTools } from '../../pins/apple.ts';
import { ensurePinnedIos, iosSdk } from '../../pins/ios.ts';
import { privateSymbols, type Platform, wantedSymbols } from './names.ts';

const HERE = import.meta.dirname;
const WORK = join(REPOSITORY, 'build/platform-ios');
const NAME = 'vega_check';
const IDENTIFIER = 'dev.vega.check';

type Level = ProgramRequest['level'];

/** A platform that the library and the app are built for. */
interface Target extends Platform {
  /** The name in `vrc.json` */
  readonly name: 'aarch64-macos' | 'aarch64-ios' | 'aarch64-ios-simulator';
  /** The oldest system. The runtime waits with functions that are as old */
  readonly oldest: string;
  /** What Swift calls it */
  readonly triple: string;
  /** What the linker writes into the app */
  readonly platform: string;
}

const MAC: Target = { name: 'aarch64-macos', oldest: '14.4', triple: 'arm64-apple-macosx14.4', flag: '--target=arm64-apple-macosx14.4', platform: 'MACOS', sdk: appleTools().sdk };
const DEVICE: Target = { name: 'aarch64-ios', oldest: '17.4', triple: 'arm64-apple-ios17.4', flag: '--target=arm64-apple-ios17.4', platform: 'IOS', sdk: iosSdk('iphoneos') };
const SIMULATOR: Target = { name: 'aarch64-ios-simulator', oldest: '17.4', triple: 'arm64-apple-ios17.4-simulator', flag: '--target=arm64-apple-ios17.4-simulator', platform: 'IOSSIMULATOR', sdk: iosSdk('iphonesimulator') };
const TARGETS: readonly Target[] = [MAC, DEVICE, SIMULATOR];
const IOS: readonly Target[] = [DEVICE, SIMULATOR];

/** How many builds run at once. Each starts programs of its own. */
const JOBS = 2;

/** The most that the app may take on macOS. */
const LIMITS: Limits = { seconds: 60, bytes: 2 ** 30 };

const folderOf = ({ name }: Target): string => join(WORK, name);
const archiveOf = (target: Target, level: Level): string => join(folderOf(target), `lib${NAME}-${level}.a`);
const appOf = (target: Target, level: Level): string => join(folderOf(target), level, 'Check.app');

/** Does something for each of these platforms at both levels. */
async function forAll(targets: readonly Target[], action: (target: Target, level: Level) => Promise<void> | void): Promise<number> {
  const all = targets.flatMap((target) => LEVELS.map((level) => ({ target, level })));
  await inParallel(all, JOBS, async ({ target, level }) => action(target, level));
  return all.length;
}

async function buildLibraries(): Promise<Counts> {
  for (const target of TARGETS) {
    const folder = folderOf(target);
    rmSync(folder, { recursive: true, force: true });
    mkdirSync(folder, { recursive: true });
    const crate = { name: NAME, root: 'library/lib.rt', dependencies: ['core', 'std', 'access'], edition: 2024, features: [], env: {}, debugAssertions: true, library: true };
    run('/bin/cp', ['-R', join(HERE, 'library'), folder]);
    writeFileSync(join(folder, 'vrc.json'), `${JSON.stringify({ format: 1, program: NAME, target: target.name, minimumSystem: target.oldest, crates: [crate], link: { c: [], frameworks: [], archives: [], bundle: null }, axioms: [] }, null, 2)}\n`);
  }
  const libraries = await forAll(TARGETS, (target, level) => buildProgram({ manifest: join(folderOf(target), 'vrc.json'), level, out: archiveOf(target, level) }));
  return { libraries };
}

/** The library may call only what a public header of the SDK has, and gives away no name but its own. */
async function checkNames(): Promise<Counts> {
  let symbols = 0;
  const libraries = await forAll(IOS, (target, level) => {
    const archive = archiveOf(target, level);
    const wanted = wantedSymbols(archive);
    const folder = join(folderOf(target), `names-${level}`);
    mkdirSync(folder, { recursive: true });
    assert.deepEqual(privateSymbols(wanted, target, folder), [], `${archive} calls what no public header of ${target.sdk} has`);
    const given = runText(join(appleTools().bin, 'nm'), ['-gUj', archive]).split('\n').filter((line) => line.startsWith('_'));
    assert.deepEqual(given, [`_${NAME}`]);
    symbols += wanted.length;
  });
  return { libraries, symbols };
}

/** Folders of headers that aren't for a program in C, or that are of a library which a program has to ask for. The list of macOS has
 * nothing of those either. */
const LEFT_OUT = ['c++', 'swift', 'libxml', 'libxml2'];

/** The headers of an SDK, by the names that a program includes them with. */
function headersOf(sdk: string): string[] {
  const walk = (path: string): string[] =>
    readdirSync(join(sdk, 'usr/include', path), { withFileTypes: true }).flatMap((entry) => {
      const own = join(path, entry.name);
      if (entry.isDirectory()) return LEFT_OUT.includes(entry.name) ? [] : walk(own);
      return own.endsWith('.h') ? [own] : [];
    });
  const frameworks = readdirSync(join(sdk, 'System/Library/Frameworks')).map((name) => name.replace(/\.framework$/, ''));
  return [...walk(''), ...frameworks.map((name) => `${name}/${name}.h`)];
}

/** A name that is declared after all headers. */
const LAST = 'vega_last_declaration';

/** `translate` has to know which functions take any number of arguments, and its list is of macOS. Each such function of iOS has to be in
 * that list too, unless `translate` refuses it by its name. */
async function checkVariadics(): Promise<Counts> {
  const known = systemVariadics();
  let functions = 0;
  await inParallel(IOS, IOS.length, async ({ flag, sdk }) => {
    const headers = headersOf(sdk).map((header) => `#if __has_include(<${header}>)\n#include <${header}>\n#endif\n`);
    // Clang prints this only if it has come to the end.
    const includes = `${headers.join('')}int ${LAST}(int first, ...);\n`;
    // Some headers can't be read beside others, or alone. Clang goes on after those.
    const script = '"$0" "$@" 2>/dev/null; true';
    const printed = runText('/bin/sh', ['-c', script, appleTools().clang, flag, '-isysroot', sdk, '-x', 'objective-c', '-w', '-ferror-limit=0', '-fsyntax-only', '-Xclang', '-ast-print', '-'], { input: includes });
    const declared = readDeclarations(printed);
    assert.ok(declared.delete(LAST) && declared.has('printf') && declared.has('NSLog'), `clang didn't print all declarations of ${sdk}`);
    const others = [...declared].filter(([name, count]) => known.get(name) !== count && !/(?:printf|scanf)$/.test(name));
    assert.deepEqual(others, [], `${sdk} has functions that take any number of arguments and that vrc/config/variadic.json doesn't know`);
    functions += declared.size;
  });
  return { functions };
}

/** Links the app with a library, puts it into its folder, and signs it for this computer. */
async function buildApp(target: Target, level: Level): Promise<void> {
  const isMac = target === MAC;
  const app = appOf(target, level);
  const contents = isMac ? join(app, 'Contents') : app;
  const programs = isMac ? join(contents, 'MacOS') : contents;
  mkdirSync(programs, { recursive: true });
  const info = { CFBundleIdentifier: IDENTIFIER, CFBundleExecutable: 'Check', CFBundleName: 'Check', CFBundlePackageType: 'APPL', CFBundleVersion: '1', CFBundleShortVersionString: '1', ...(isMac ? { LSMinimumSystemVersion: target.oldest } : { MinimumOSVersion: target.oldest, UIDeviceFamily: [1, 2], UILaunchScreen: {} }) };
  run('/usr/bin/plutil', ['-convert', 'xml1', '-o', join(contents, 'Info.plist'), '-'], { input: JSON.stringify(info) });
  const sources = ['Check.swift', isMac ? 'Mac.swift' : 'Ios.swift'].map((name) => join(HERE, 'app', name));
  const program = join(programs, 'Check');
  const cache = join(WORK, 'swift-modules');
  await runMeasured('/usr/bin/xcrun', ['swiftc', '-sdk', target.sdk, '-target', target.triple, '-module-cache-path', cache, '-parse-as-library', '-module-name', 'Check', '-import-objc-header', join(HERE, 'library/check.h'), ...sources, archiveOf(target, level), '-o', program], { isQuiet: true });
  await runMeasured('/usr/bin/codesign', ['--force', '--sign', '-', app], { isQuiet: true });
  run('/usr/bin/codesign', ['--verify', '--strict', app]);
  const commands = runText(join(appleTools().bin, 'otool'), ['-lv', program]);
  assert.match(commands, new RegExp(`^ platform ${target.platform}\n    minos ${target.oldest.replace('.', '\\.')}$`, 'm'), program);
}

async function buildApps(): Promise<Counts> {
  return { apps: await forAll(TARGETS, buildApp) };
}

/** What the app has to print. `library/lib.rt` says what the parts of a number are, and this finds them without it. */
function expectedLine(): string {
  const [count, first] = [100, 7];
  const file = Array.from({ length: count }, (_, number) => number).reduce((sum, number) => sum + number, 0);
  const result = (calls: number): number => file * 1_000_000 + (first + calls * count) * 1_000 + first + count;
  // The second call on the first thread finds what the first one left there, and a new thread finds nothing.
  return `${NAME}: ${result(1)} ${result(2)} ${result(1)}`;
}

function requireResult(output: string, what: string): void {
  assert.deepEqual(output.split('\n').filter((line) => line.startsWith(NAME)), [expectedLine()], what);
}

async function runOnMac(): Promise<Counts> {
  const runs = await forAll([MAC], (target, level) => {
    const program = join(appOf(target, level), 'Contents/MacOS/Check');
    const [command, ...words] = within(LIMITS);
    requireResult(runText(command, [...words, program]), program);
  });
  return { runs };
}

/** A runtime of the simulator that can run the app, and a kind of device that it has. */
function findRuntime(): { readonly runtime: string; readonly device: string } | undefined {
  const listed: unknown = JSON.parse(runText('/usr/bin/xcrun', ['simctl', 'list', 'runtimes', '--json']));
  const runtimes = isObject(listed) && Array.isArray(listed['runtimes']) ? listed['runtimes'].filter(isObject) : [];
  const [oldestMajor = 0, oldestMinor = 0] = SIMULATOR.oldest.split('.').map(Number);
  for (const { identifier, isAvailable, platform, version, supportedDeviceTypes } of runtimes) {
    const [major = 0, minor = 0] = String(version).split('.').map(Number);
    const isNewEnough = major > oldestMajor || (major === oldestMajor && minor >= oldestMinor);
    if (platform !== 'iOS' || isAvailable !== true || !isNewEnough || !Array.isArray(supportedDeviceTypes)) continue;
    const device = supportedDeviceTypes.filter(isObject).find((it) => it['productFamily'] === 'iPhone');
    if (device !== undefined) return { runtime: String(identifier), device: String(device['identifier']) };
  }
  return undefined;
}

/** Runs the app in a simulator of its own, if this computer has a runtime for it. */
async function runInSimulator(): Promise<Counts> {
  const found = findRuntime();
  if (found === undefined) {
    console.log('this Mac has no runtime of the iOS simulator, so the app for iOS was linked and not run');
    return { runs: 0 };
  }
  const simctl = (...words: string[]): string => runText('/usr/bin/xcrun', ['simctl', ...words]);
  const device = simctl('create', IDENTIFIER, found.device, found.runtime);
  try {
    simctl('bootstatus', device, '-b');
    for (const level of LEVELS) {
      const app = appOf(SIMULATOR, level);
      simctl('install', device, app);
      requireResult(simctl('launch', '--console', '--terminate-running-process', device, IDENTIFIER), app);
    }
  } finally {
    simctl('delete', device);
  }
  return { runs: LEVELS.length };
}

const PARTS: readonly Step[] = [
  { name: 'names', check: checkNames },
  { name: 'variadics', check: checkVariadics },
  { name: 'mac', check: runOnMac },
  { name: 'simulator', check: runInSimulator },
];

const asked = process.argv.slice(2);
const parts = PARTS.filter(({ name }) => asked.length === 0 || asked.includes(name));
if (parts.length < asked.length) throw new Error(`usage: node platform/ios/run.ts [${PARTS.map(({ name }) => name).join('|')}]...`);
ensurePinnedIos();
mkdirSync(WORK, { recursive: true });
await runSteps([{ name: 'libraries', check: buildLibraries }, { name: 'apps', check: buildApps }, ...parts]);
