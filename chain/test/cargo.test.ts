/* Tests of how the programs in Rust are built, with a small package in the place of `translate`. */
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { after, test } from 'node:test';
import { setTimeout as sleep } from 'node:timers/promises';
import { buildRust } from '../lib/cargo.ts';
import { runText } from '../lib/run.ts';

const FOLDER = mkdtempSync(join(tmpdir(), 'vega-cargo-'));
after(() => rmSync(FOLDER, { recursive: true }));

const PACKAGE = { file: 'translate', options: ['--package', 'translate'], repository: FOLDER } as const;

/** Makes the package print something else. */
function write(text: string): void {
  writeFileSync(join(FOLDER, 'src/main.rs'), `fn main() { println!("${text}"); }\n`);
}

mkdirSync(join(FOLDER, 'src'));
writeFileSync(join(FOLDER, 'Cargo.toml'), '[package]\nname = "translate"\nversion = "0.0.0"\nedition = "2024"\n');
writeFileSync(join(FOLDER, 'Cargo.lock'), 'version = 4\n\n[[package]]\nname = "translate"\nversion = "0.0.0"\n');
copyFileSync(join(import.meta.dirname, '../../rust-toolchain.toml'), join(FOLDER, 'rust-toolchain.toml'));
write('one');

test('a program is replaced when it has changed, and only then', () => {
  const program = buildRust(PACKAGE);
  const first = statSync(program).ino;
  assert.equal(runText(program, []), 'one');
  assert.equal(buildRust(PACKAGE), program);
  assert.equal(statSync(program).ino, first);
  write('two');
  assert.equal(buildRust(PACKAGE), program);
  assert.equal(runText(program, []), 'two');
  writeFileSync(join(FOLDER, 'src/main.rs'), 'fn main() { absent(); }\n');
  assert.throws(() => buildRust(PACKAGE), /cannot find function `absent`/);
  assert.equal(runText(program, []), 'two');
});

test('the old program stays whole until the new one takes its place', () => {
  write('old');
  const program = buildRust(PACKAGE);
  write('new');
  const [tools, path] = [join(FOLDER, 'tools'), process.env['PATH']];
  mkdirSync(tools);
  // In place of a computer that goes off just before the last step.
  writeFileSync(join(tools, 'mv'), '#!/bin/sh\nexit 9\n');
  chmodSync(join(tools, 'mv'), 0o755);
  process.env['PATH'] = `${tools}:${path}`;
  try {
    assert.throws(() => buildRust(PACKAGE), /ended with exit code 9/);
  } finally {
    process.env['PATH'] = path;
  }
  assert.equal(runText(program, []), 'old');
  buildRust(PACKAGE);
  assert.equal(runText(program, []), 'new');
});

test('one that builds a program waits for another that does', async () => {
  write('three');
  const program = buildRust(PACKAGE);
  const holder = spawn('/usr/bin/lockf', ['-k', join(dirname(program), 'lock'), '/bin/sh', '-c', 'echo; read -r nothing'], { stdio: ['pipe', 'pipe', 'inherit'] });
  await once(holder.stdout, 'data');
  const script = `import { buildRust } from ${JSON.stringify(join(import.meta.dirname, '../lib/cargo.ts'))}; buildRust(${JSON.stringify(PACKAGE)});`;
  const builder = spawn(process.execPath, ['--input-type=module', '-e', script], { stdio: 'inherit' });
  const ended = once(builder, 'exit');
  // It needs a tenth of this. If the computer is so busy that it needs more, a fault isn't found, but nothing fails.
  await sleep(3000);
  const early = builder.exitCode;
  holder.stdin.end();
  assert.equal(early, null);
  assert.deepEqual(await ended, [0, null]);
});
