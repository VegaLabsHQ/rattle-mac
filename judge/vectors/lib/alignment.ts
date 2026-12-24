/* Builds and runs `alignment.rs`, a program of ours, since no official one looks at where its vectors are. */
import { spawnSync } from 'node:child_process';
import { mkdirSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { compileRuntime, compileSomeModules, linkProgram } from '../../../chain/lib/clang.ts';
import { ensureTranslator, translateModules } from '../../../chain/lib/translator.ts';
import { packFolder } from '../../../chain/pack.ts';
import { LIBRARY_CRATES } from '../../../chain/toolchain.ts';
import { clangOf, type Way } from '../../mir/lib/programs.ts';
import type { JudgeRequest, Wrong } from './judge.ts';

/** Its name, and that of its crate */
export const ALIGNMENT = 'alignment';

export const ALIGNMENT_FILE: string = join(import.meta.dirname, `../${ALIGNMENT}.rs`);

/** What it prints if all is right. */
const RIGHT = 'y\n';

/** How long it may take. It needs less than a second. */
const TIMEOUT = 60_000;

/** Builds the program of a crate's MIR in each way, and gives what is wrong with what it does. */
export async function judgeAlignment(bodies: string, { ways, jobs, work, translate = ensureTranslator() }: JudgeRequest & { readonly ways: readonly Way[] }): Promise<Wrong[]> {
  const modules = join(work, 'modules');
  await translateModules(translate, ALIGNMENT, modules, [...LIBRARY_CRATES.map((crate) => join(packFolder(), 'stage5', `${crate}.bodies`)), bodies]);
  const files = readdirSync(modules).filter((file) => file.endsWith('.ll')).toSorted().map((file) => join(modules, file));
  const runtime = await compileRuntime(join(work, 'runtime'));
  const wrong: Wrong[] = [];
  for (const way of ways) {
    const folder = join(work, way);
    mkdirSync(folder);
    const level = way === 'O1' ? 'O1' : 'O3';
    const { objects } = await compileSomeModules(files, level, join(folder, 'objects'), { jobs, ...(way === 'llvm-O3' && { other: clangOf(way) }) });
    const program = join(folder, ALIGNMENT);
    // The linker of Apple compiles nothing here, since `clangOf` leaves nothing for it.
    await linkProgram({ name: ALIGNMENT, inputs: [...objects, ...runtime.objects], level: way === 'O3' ? 'O3' : 'O1', out: program, jobs });
    const { stdout, status, signal, error } = spawnSync(program, [], { encoding: 'utf8', timeout: TIMEOUT, killSignal: 'SIGKILL' });
    if (error !== undefined) throw error;
    if (stdout !== RIGHT || status !== 0) wrong.push({ id: ALIGNMENT, way, what: `wrong: it printed ${JSON.stringify(stdout)} and ended with ${signal ?? status}` });
  }
  return wrong;
}
