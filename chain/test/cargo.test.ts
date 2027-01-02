/* Tests of how the programs in Rust are built, with a small package in the place of `translate`. */
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { after, test } from 'node:test';
import { setTimeout as sleep } from 'node:timers/promises';
import { readPins } from '../../pins/pins.ts';
import { buildRust } from '../lib/cargo.ts';
import { runText } from '../lib/run.ts';

const FOLDER = mkdtempSync(join(tmpdir(), 'vega-cargo-'));
after(() => rmSync(FOLDER, { recursive: true }));

/** Writes a package into a folder. */
function writePackage(folder: string): void {
  mkdirSync(join(folder, 'src'), { recursive: true });
  writeFileSync(join(folder, 'Cargo.toml'), '[package]\nname = "translate"\nversion = "0.0.0"\nedition = "2024"\n');
  writeFileSync(join(folder, 'Cargo.lock'), 'version = 4\n\n[[package]]\nname = "translate"\nversion = "0.0.0"\n');
  copyFileSync(join(import.meta.dirname, '../../rust-toolchain.toml'), join(folder, 'rust-toolchain.toml'));
}

const PACKAGE = { file: 'translate', options: ['--package', 'translate'], repository: FOLDER } as const;

/** Makes the package print something else. */
function write(text: string): void {
  writeFileSync(join(FOLDER, 'src/main.rs'), `fn main() { println!("${text}"); }\n`);
}

writePackage(FOLDER);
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

test('a program has the same bytes in every folder, whatever flags its caller has', () => {
  const folders = ['here', 'some where/else'].map((name) => join(FOLDER, name));
  const programs = folders.map((folder, index) => {
    writePackage(folder);
    // Cargo gives rustc the whole path of a file that is made while it builds, and that would be in the program.
    writeFileSync(join(folder, 'build.rs'), 'fn main() { std::fs::write(std::env::var("OUT_DIR").unwrap() + "/made.rs", "fn made() -> &\'static str { file!() }").unwrap(); }\n');
    writeFileSync(join(folder, 'src/main.rs'), 'include!(concat!(env!("OUT_DIR"), "/made.rs"));\nfn main() { println!("{}", made()); }\n');
    const names = ['RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS'];
    const before = names.map((name) => process.env[name]);
    if (index === 1) for (const name of names) process.env[name] = '-Copt-level=1';
    try {
      return buildRust({ ...PACKAGE, repository: folder });
    } finally {
      for (const [at, name] of names.entries()) {
        if (before[at] === undefined) delete process.env[name];
        else process.env[name] = before[at];
      }
    }
  });
  const [first, second] = programs.map((program) => readFileSync(program));
  assert.ok(first !== undefined && second !== undefined && first.equals(second));
  assert.ok(!first.includes(FOLDER));
  assert.match(runText(programs[0] ?? '', []), /^\.\/target\/release\/build\//);
  assert.match(runText('otool', ['-l', programs[0] ?? '']), new RegExp(`minos ${readPins().tools.minimumMacos}\n`));
});
