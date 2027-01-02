/* Runs the official unit tests with `vrc test`: every `rattle_test` that a `BUILD.bazel` of the official sources has.
 * usage: node judge/suite/unit.ts [TEXT]...
 * With a text, it runs only those whose labels have it. It needs the toolchain of this worktree. The last line of the output is the
 * result, which `judge/run.ts` reads. */
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { ensureAntt, requireAntt } from '../../chain/antt.ts';
import { crateSources } from '../../chain/crates.ts';
import { runText } from '../../chain/lib/run.ts';
import { developmentVrc, LIBRARY_CRATES } from '../../chain/toolchain.ts';
import { isObject, type JsonObject } from '../lib/json.ts';
import type { Counts } from '../lib/result.ts';
import { REPOSITORY, runSteps } from '../lib/steps.ts';

/** A crate, as `unit_targets.py` describes it. */
interface Crate {
  readonly name: string;
  /** The label of its root module */
  readonly root: string;
  /** The labels of the crates that it depends on */
  readonly dependencies: readonly string[];
  /** Those that only its tests need */
  readonly testDependencies: readonly string[];
  readonly edition: number;
  readonly features: readonly string[];
  readonly env: Readonly<Record<string, string>>;
  readonly debugAssertions: boolean;
  /** Whether it calls a library that is written in Rust, or one in C */
  readonly hasRust: boolean;
  readonly hasC: boolean;
}

/** A `rattle_test`. */
interface UnitTest {
  readonly label: string;
  /** The label of the crate whose tests it runs */
  readonly crate: string;
  /** How long each of them may take, unless that is what `vrc test` allows anyway */
  readonly seconds: number | null;
}

interface Targets {
  readonly tests: readonly UnitTest[];
  readonly crates: Readonly<Record<string, Crate>>;
}

/** What `vrc test` said. */
interface Ended {
  readonly status: number | null;
  readonly output: string;
  readonly errors: string;
}

const WORK = join(REPOSITORY, 'build/unit');
const sources = crateSources();

/** Where the folder of a manifest has links to the two folders of official sources. */
const OFFICIAL = 'official';
const GENERATED = 'generated';

/** The most memory of one test, in MiB. The largest takes 4.3 GB: it makes a function with as many parameters as there may be. */
const MOST_MEMORY = 6144;

/** The one library in Rust that official crates call. */
const ANTT = '//compiler/antt:antt';

function readTargets(): Targets {
  const script = join(import.meta.dirname, 'unit_targets.py');
  const targets: Targets = JSON.parse(runText('/usr/bin/python3', ['-I', '-B', script, sources.rattle]));
  return targets;
}

/** The name of a crate of the standard library, which a manifest doesn't describe. */
function libraryName(label: string): string | undefined {
  return LIBRARY_CRATES.find((name) => label === `//library/${name}:${name}`);
}

/** The path of a root module from the folder of a manifest. The bootstrap generates some of them. */
function rootPath(label: string): string {
  const path = label.slice('//'.length).replace(':', '/');
  if (existsSync(join(sources.rattle, path))) return join(OFFICIAL, path);
  const generated = path.replace(/^compiler\//, '');
  if (!existsSync(join(sources.generated, generated))) throw new Error(`there is no ${path}, and nothing generates it`);
  return join(GENERATED, generated);
}

/** Writes a manifest with these crates, of which this one is tested, to a folder that has links to the sources. Gives its path. */
function writeManifest(folderName: string, tested: string, crates: readonly JsonObject[], archives: readonly string[] = []): string {
  const folder = join(WORK, folderName);
  mkdirSync(folder, { recursive: true });
  for (const [link, target] of [[OFFICIAL, sources.rattle], [GENERATED, sources.generated]] as const) {
    rmSync(join(folder, link), { force: true });
    symlinkSync(target, join(folder, link));
  }
  const link = { c: [], frameworks: [], archives: archives.map((path) => relative(folder, path)), bundle: null };
  const manifest = { format: 1, program: tested, target: 'aarch64-macos', minimumSystem: '14.4', crates, link, axioms: [] };
  const file = join(folder, 'vrc.json');
  writeFileSync(file, `${JSON.stringify(manifest, null, 1)}\n`);
  return file;
}

/** The crates that a tested one needs, as a manifest has them. */
function describeCrates({ crates }: Targets, tested: string): { readonly described: readonly JsonObject[]; readonly labels: ReadonlySet<string> } {
  const labels = new Set<string>();
  const dependenciesOf = (label: string): string[] => {
    const own = crates[label];
    if (own === undefined) throw new Error(`no crate has the label ${label}`);
    return [...own.dependencies, ...(label === tested ? own.testDependencies : [])];
  };
  const add = (label: string): void => {
    if (labels.has(label) || libraryName(label) !== undefined) return;
    labels.add(label);
    dependenciesOf(label).forEach(add);
  };
  add(tested);
  const described = [...labels].map((label) => {
    const { name, root, edition, features, env, debugAssertions, hasC, hasRust } = crates[label] as Crate;
    if (hasC || (hasRust && label !== ANTT)) throw new Error(`${label} calls foreign code that this doesn't link`);
    const dependencies = [...new Set(dependenciesOf(label).map((below) => libraryName(below) ?? (crates[below] as Crate).name))];
    return { name, root: rootPath(root), dependencies, edition, features, env, debugAssertions, library: true };
  });
  return { described, labels };
}

/** The library of the proof checker, which this doesn't build. */
function findAntt(): Promise<string> {
  requireAntt();
  return ensureAntt();
}

/** Tests a crate of a manifest. Some tests write files, so they run in an empty folder beside that. */
function test(name: string, manifest: string, options: readonly string[]): Ended {
  const cwd = join(dirname(manifest), 'work');
  rmSync(cwd, { recursive: true, force: true });
  mkdirSync(cwd);
  const words = ['test', name, '--manifest', manifest, '--max-mib', String(MOST_MEMORY), ...options];
  const { status, stdout, stderr, error } = spawnSync(developmentVrc(), words, { cwd, encoding: 'utf8', maxBuffer: Number.POSITIVE_INFINITY });
  if (error !== undefined) throw error;
  return { status, output: stdout, errors: stderr };
}

/** Counts how the tests of a crate ended, from the lines that `vrc test --json` wrote. Throws if not all have passed. */
function countTests(label: string, { status, output, errors }: Ended): Counts {
  const lines = output.split('\n').filter((line) => line !== '').map((line): unknown => JSON.parse(line));
  const counts = { passed: 0, ignored: 0 };
  const problems: string[] = [];
  for (const line of lines) {
    const { test, result, reason, output, message } = isObject(line) ? line : {};
    if (result === 'pass') counts.passed += 1;
    else if (result === 'ignored') counts.ignored += 1;
    else problems.push(typeof test === 'string' ? `${test}: ${reason}\n${output}` : String(message));
  }
  if (problems.length === 0 && status === 0 && counts.passed > 0) return counts;
  throw new Error([`${label} ended with ${status}`, ...problems, ...(problems.length === 0 ? [errors] : [])].join('\n'));
}

/** How one of the official tests ended. */
export interface UnitResult {
  readonly label: string;
  /** How many of its functions passed and were ignored, or nothing if it failed */
  readonly counts: Counts | undefined;
  /** What was wrong */
  readonly problem: string;
  readonly seconds: number;
}

/** Runs those of the official tests whose labels are wanted, and gives how each ended. */
export async function testCrates(isWanted: (label: string) => boolean): Promise<UnitResult[]> {
  const targets = readTargets();
  const results: UnitResult[] = [];
  for (const { label, crate, seconds } of targets.tests.filter((test) => isWanted(test.label))) {
    const start = performance.now();
    const { described, labels } = describeCrates(targets, crate);
    const { name } = targets.crates[crate] as Crate;
    // Two tests may be of the same crate.
    const folder = label.slice('//'.length).replaceAll(/[/:]/g, '-');
    const manifest = writeManifest(folder, name, described, labels.has(ANTT) ? [await findAntt()] : []);
    const took = (): number => (performance.now() - start) / 1000;
    try {
      const counts = countTests(label, test(name, manifest, ['--json', ...(seconds === null ? [] : ['--seconds', String(seconds)])]));
      console.log(`${label}: ${counts['passed']} passed in ${took().toFixed(1)} s`);
      results.push({ label, counts, problem: '', seconds: took() });
    } catch (error) {
      console.log(String(error));
      results.push({ label, counts: undefined, problem: String(error), seconds: took() });
    }
  }
  return results;
}

/** Runs those of the official tests whose labels have one of these texts, or all. Throws if one fails. */
export async function runUnitTests(texts: readonly string[] = []): Promise<Counts> {
  const results = await testCrates((label) => texts.length === 0 || texts.some((text) => label.includes(text)));
  const failed = results.filter(({ counts }) => counts === undefined).map(({ label }) => label);
  if (failed.length > 0) throw new Error(`${failed.length} of ${results.length} official tests failed: ${failed.join(', ')}`);
  const sum = (kind: string): number => results.reduce((total, { counts }) => total + (counts?.[kind] ?? 0), 0);
  return { crates: results.length, passed: sum('passed'), ignored: sum('ignored') };
}

/** The folder of the official runner's own tests. */
const RUNNER = 'tests/runner';

/** Crates whose tests end in every way that there is, with what the official runner says of them in a file beside each. */
const REPORTED: Readonly<Record<string, string>> = { stack: 'stack/src/lib.rt', endings: 'endings/src/main.rt', expectations: 'expectations/src/lib.rs' };

/** A crate in which items that only tests have change others, which is refused. */
const CHANGED = 'captures';

/** What `vrc` says first if the toolchain that it is in is no release, such as the one that is tested here. The official runner knows
 * nothing of that. */
const DEVELOPMENT = 'vrc: this toolchain is in development, and is no release\n';

/** Tests one of the crates of the official runner's own tests, where a test may take two seconds. */
function testOfRunner(name: string, path: string): Ended {
  const crate = { name, root: join(OFFICIAL, RUNNER, path), dependencies: ['core', 'std'], edition: 2024, features: [], env: {}, debugAssertions: true, library: true };
  return test(name, writeManifest(`runner-${name}`, name, [crate]), ['--seconds', '2']);
}

/** Checks that `vrc test` says of each test what the official runner says. */
export function checkReports(): Counts {
  const read = (file: string): string => readFileSync(join(sources.rattle, RUNNER, file), 'utf8');
  let lines = 0;
  for (const [name, path] of Object.entries(REPORTED)) {
    const { output, errors } = testOfRunner(name, path);
    const [counts] = /\d+ passed, \d+ failed/.exec(errors) ?? [errors];
    // What a failed test wrote follows its line.
    const told = [...output.split('\n').filter((line) => /^(ok {6}|FAILED {2}|ignored )/.test(line)), counts];
    const expected = read(`${name}/report.txt`).trimEnd().split('\n');
    assert.deepEqual(told, expected, `the report of ${name}`);
    lines += expected.length;
  }
  const { status, errors } = testOfRunner(CHANGED, `${CHANGED}.rt`);
  assert.equal(errors.replaceAll(`${OFFICIAL}/${RUNNER}/`, '').trimEnd(), `${DEVELOPMENT}${read(`${CHANGED}.stderr`).trimEnd()}`);
  assert.equal(status, 1);
  return { lines };
}

if (import.meta.main) {
  await runSteps([
    { name: 'official', check: () => runUnitTests(process.argv.slice(2)) },
    { name: 'runner', check: checkReports },
  ]);
}
