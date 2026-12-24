/* Runs the proving steps of a compiler on small programs, with the logic that the official build gives them. */
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { officialFolder } from '../../fetch.ts';
import { sha256 } from '../../lib/sha256.ts';
import { packFolder } from '../../pack.ts';
import { LIBRARY_CRATES } from '../../toolchain.ts';

/** How a step ended, and what it wrote to its standard error. */
export interface Outcome {
  readonly status: number | null;
  readonly said: string;
}

/** Runs a step for a crate, and writes `CRATE.STEP` to a folder. The arguments follow those that every step takes. */
export type RunStep = (folder: string, step: string, crate: string, args: readonly string[]) => Outcome;

/** The outcome of a step that has nothing to say. */
export const PASSED: Outcome = { status: 0, said: '' };

/** The programs that these are for, and the small `core` that they are proved over. */
export const PROGRAMS: string = join(import.meta.dirname, '../../../patches/tests');

/** The lists of libraries in the official `bazel/BUILD.bazel`. Each adds to the one before, and a verdict needs all. */
const LOGICS = ['compiler_logic', 'stated_logic', 'logic', 'linux_logic'];

const THREADS = '4';

/** The folder of each library, by its name and in their order. This is what `hash_logic` in the official `bootstrap/steps.sh` finds. */
function libraryFolders(): [name: string, folder: string][] {
  const official = join(officialFolder(), 'rattle');
  const checker = readFileSync(join(official, 'antt/BUILD.bazel'), 'utf8').matchAll(/name = "(\w+)",\s*folder = "([^"]+)"/g);
  const own = new Map([...checker].map(([, name = '', folder = '']) => [`antt:${name}`, `antt/${folder}`]));
  const text = readFileSync(join(official, 'bazel/BUILD.bazel'), 'utf8');
  return LOGICS.flatMap((logic) => {
    const rule = new RegExp(`name = "${logic}",[^]*?\\n\\)`).exec(text)?.[0] ?? '';
    return [...rule.matchAll(/"\/\/([^"]+)": "(\w+)"/g)].map(([, label = '', name = '']): [string, string] => {
      // The official build makes this one from the model of x86, and the pack has it.
      const folder = label === 'logic/linux/table' ? join(packFolder(), 'call-table') : join(official, own.get(label) ?? label);
      return [name, join(folder, 'src')];
    });
  });
}

/** The line of a library in the list that each step compares its files with, as the official `bazel/hash_library.sh` writes it. */
function libraryLine(name: string, folder: string): string {
  const files = readdirSync(folder, { recursive: true, encoding: 'utf8' }).filter((file) => file.endsWith('.antt')).toSorted();
  const contents = Buffer.concat(files.flatMap((file) => [readFileSync(join(folder, file)), Buffer.of(0)]));
  const length = Buffer.alloc(8);
  length.writeBigUInt64LE(BigInt(contents.length));
  return `${[name, sha256(Buffer.concat([length, contents])), ...files].join(' ')}\n`;
}

/** Runs a compiler to its end. */
export function compile(rattle: string, args: readonly string[]): Outcome {
  const { status, stderr, error } = spawnSync(rattle, args, { encoding: 'utf8' });
  if (error !== undefined) throw error;
  return { status, said: stderr };
}

/** Has a compiler check the logic in a folder, which takes some seconds, and gives what runs its other steps. */
export function startProofs(rattle: string, checked: string): RunStep {
  mkdirSync(checked, { recursive: true });
  const libraries = libraryFolders();
  const list = join(checked, 'logic.hashes');
  writeFileSync(list, libraries.map(([name, at]) => libraryLine(name, at)).join(''));
  const logic = ['--logic-hashes', list, ...libraries.flatMap(([name, at]) => ['--logic', `${name}=${at}`])];
  const run: RunStep = (folder, step, crate, args) => {
    const common = ['--crate-name', crate, '--library-crates', LIBRARY_CRATES.join(','), '--threads', THREADS, '--output', join(folder, `${crate}.${step}`)];
    return compile(rattle, [step, ...common, ...logic, ...args]);
  };
  assert.deepEqual(run(checked, 'logic', 'core', []), PASSED);
  return (folder, step, crate, args) => run(folder, step, crate, ['--checked-logic', join(checked, 'core.logic'), ...args]);
}

/** The steps of programs over the small `core`. All programs are the crate `app`, so the files of one replace those of the last. */
export class Proofs {
  readonly runStep: RunStep;
  readonly folder: string;
  readonly options: readonly string[];

  /** Proves `core` in a new folder. Every step gets the options. */
  constructor(runStep: RunStep, folder: string, options: readonly string[]) {
    this.runStep = runStep;
    this.folder = folder;
    this.options = options;
    mkdirSync(folder);
    const root = join(PROGRAMS, 'core/src/lib.rt');
    assert.deepEqual(this.run('interface', 'core', ['--codegen-output', this.file('core.rtc'), root]), PASSED);
    assert.deepEqual(this.run('contracts', 'core', [root]), PASSED);
    assert.deepEqual(this.run('theorem', 'core', ['--sliced', '--contracts', this.file('core.contracts'), root]), PASSED);
  }

  file(name: string): string {
    return join(this.folder, name);
  }

  run(step: string, crate: string, args: readonly string[]): Outcome {
    return this.runStep(this.folder, step, crate, [...this.options, ...args]);
  }

  /** The options that give a program the interfaces of `core`. */
  interfaces(): string[] {
    return ['--interface', this.file('core.interface'), '--codegen-interface', this.file('core.rtc')];
  }

  prove(root: string, options: readonly string[] = []): Outcome {
    const answers = `Lib.antt=${join(PROGRAMS, 'proofs/Lib.antt')}`;
    return this.run('theorem', 'app', [...options, ...this.interfaces(), '--contracts', this.file('core.contracts'), '--antt', answers, root]);
  }

  /** Asks for the verdict of the program that was proved last. */
  verdict(options: readonly string[]): Outcome {
    for (const file of ['app.verdict', 'app.verdict.axioms']) rmSync(this.file(file), { force: true });
    return this.run('verdict', 'app', [...options, this.file('core.theorem'), this.file('app.theorem')]);
  }

  /** What a step wrote to a file, if it wrote one. */
  written(name: string): Buffer | undefined {
    return existsSync(this.file(name)) ? readFileSync(this.file(name)) : undefined;
  }
}
