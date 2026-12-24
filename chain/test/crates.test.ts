/* Tests of the list of the official crates, against the reference pack and against the bootstrap's own functions. */
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { COMPILER, crateSources, type OfficialCrate, officialCrates } from '../crates.ts';
import { dependenciesFirst } from '../lib/order.ts';
import { run } from '../lib/run.ts';
import { packFolder } from '../pack.ts';
import { writeAll } from './lib/files.ts';

const work = mkdtempSync(join(tmpdir(), 'vega-crates-test-'));
after(() => rmSync(work, { recursive: true }));

const sources = crateSources();

/** The lines of the bootstrap's `steps.sh` that have the functions `name`, `root`, `dependencies` and `crates`. */
const FUNCTIONS = [19, 45] as const;

function describe({ label, name, root, dependencies }: OfficialCrate): string {
  return `${label} ${name} ${root} ${dependencies.join(' ')}`.trimEnd();
}

/** What the bootstrap's own functions say. They need arrays with names, which macOS has in zsh and not in its old bash. */
function askBootstrap(top: string): string[] {
  const folder = mkdtempSync(join(work, 'bootstrap-'));
  for (const name of ['compiler', 'library']) symlinkSync(join(sources.rattle, name), join(folder, name));
  mkdirSync(join(folder, 'build'));
  symlinkSync(sources.generated, join(folder, 'build/compiler'));
  const lines = readFileSync(join(sources.rattle, 'bootstrap/steps.sh'), 'utf8').split('\n');
  const script = [
    ...lines.slice(FUNCTIONS[0] - 1, FUNCTIONS[1]),
    'cd "$1"',
    'for crate in $(crates "$2"); do',
    '  names=$(for it in $(dependencies "$crate"); do name "$it"; done | tr "\\n" " ")',
    '  echo "$crate $(name "$crate") $(root "$crate") $names"',
    'done',
  ].join('\n');
  writeFileSync(join(folder, 'ask.sh'), script);
  return run('/bin/zsh', ['-f', join(folder, 'ask.sh'), folder, top]).toString().trimEnd().split('\n').map((line) => line.trimEnd());
}

test('the crates are those of the reference pack, from the core library to the compiler', () => {
  const names = officialCrates(sources).map((crate) => crate.name);
  const packed = readdirSync(join(packFolder(), 'stage5')).filter((file) => file.endsWith('.bodies')).map((file) => file.replace(/\.bodies$/, ''));
  assert.equal(names.length, 209);
  assert.deepEqual(names.toSorted(), packed.toSorted());
  assert.equal(names[0], 'core');
  assert.equal(names.at(-1), 'rattle');
});

test('labels, roots, dependencies and their order are what the bootstrap finds', () => {
  for (const top of [COMPILER, 'compiler/antt', 'library/std', 'library/core']) {
    assert.deepEqual(officialCrates(sources, top).map(describe), askBootstrap(top), top);
  }
});

test('the three generated crates have their roots below build/', () => {
  const generated = officialCrates(sources).map((crate) => crate.root).filter((root) => root.startsWith('build/'));
  assert.deepEqual(generated.toSorted(), [
    'build/compiler/backend/abi/tables/listings/src/lib.rt',
    'build/compiler/cli/source-hash/src/lib.rt',
    'build/compiler/proving/logic-hashes/src/lib.rt',
  ]);
});

test('a crate with no root module or with two is refused', () => {
  const rattle = join(work, 'roots');
  writeAll(rattle, { 'library/core/BUILD.bazel': '', 'library/none/BUILD.bazel': '', 'library/both/BUILD.bazel': '', 'library/core/src/lib.rt': '', 'library/both/src/lib.rt': '', 'library/both/src/main.rt': '' });
  const own = { rattle, generated: join(work, 'nothing') };
  assert.throws(() => officialCrates(own, 'library/none'), /library\/none has 0 root modules/);
  assert.throws(() => officialCrates(own, 'library/both'), /library\/both has 2 root modules/);
});

test('crates that depend on each other are refused, and named', () => {
  const below: Readonly<Record<string, readonly string[]>> = { a: ['b'], b: ['c'], c: ['b'] };
  assert.throws(() => dependenciesFirst(['a'], (name) => below[name] ?? []), /these depend on each other: b, c, b$/);
});
