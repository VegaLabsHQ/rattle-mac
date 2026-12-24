/* Tests of what the judges' programs are built with. Whole programs are built by `node chain/native.ts first-programs`. */
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { buildProgram } from '../lib/build.ts';

const work = mkdtempSync(join(tmpdir(), 'vega-judge-build-test-'));
after(() => rmSync(work, { recursive: true }));

function runCommand(...args: readonly string[]): { readonly stderr: string; readonly status: number | null } {
  return spawnSync(process.execPath, [join(import.meta.dirname, '../lib/build.ts'), ...args], { encoding: 'utf8' });
}

test('vrc gets the manifest, the level and the output', async () => {
  const [vrc, log] = [join(work, 'vrc'), join(work, 'arguments')];
  const script = (last: string): void => writeFileSync(vrc, `#!/bin/sh\necho "$*" > '${log}'\n${last}\n`, { mode: 0o755 });
  script('');
  for (const [level, option] of [['O1', ''], ['O3', ' --release']] as const) {
    await buildProgram({ manifest: 'in/vrc.json', level, out: 'out/app' }, vrc);
    assert.equal(readFileSync(log, 'utf8'), `build --manifest in/vrc.json --out out/app${option}\n`);
  }
  script('echo "error: no such crate" >&2; exit 1');
  await assert.rejects(buildProgram({ manifest: 'in/vrc.json', level: 'O1', out: 'out/app' }, vrc), /error: no such crate$/);
});

test('the command takes a manifest, an output and only the two levels', () => {
  const [manifest, out] = [join(work, 'vrc.json'), join(work, 'app')];
  const usage = /Error: usage: node judge\/lib\/build\.ts/;
  for (const level of ['O0', 'O2', 'o1']) assert.match(runCommand('--manifest', manifest, '--level', level, '--out', out).stderr, usage);
  assert.match(runCommand('--level', 'O1').stderr, usage);
  assert.match(runCommand('--level', 'O1', '--manifest', manifest).stderr, usage);

  const vrc = join(work, 'refusing');
  writeFileSync(vrc, '#!/bin/sh\necho "error: no such crate" >&2\nexit 1\n', { mode: 0o755 });
  const { status, stderr } = runCommand('--level', 'O3', '--manifest', manifest, '--out', out, '--vrc', vrc);
  assert.equal(status, 1);
  assert.equal(stderr, `${vrc} build --manifest ${manifest} --out ${out} --release\nfailed: error: no such crate\n`);
});
