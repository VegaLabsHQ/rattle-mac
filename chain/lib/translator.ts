/* Builds and runs `translate`, which makes LLVM IR of `.bodies` files. */
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { ensureProgram } from './cargo.ts';
import { type Cost, runMeasured } from './measure.ts';

const REPOSITORY = join(import.meta.dirname, '../..');

/** The file with the functions of macOS that take any number of arguments. */
export const VARIADICS_FILE: string = join(REPOSITORY, 'vrc/config/variadic.json');

/** How many arguments have names in C's declaration of each function that takes any number of them. */
export type Variadics = ReadonlyMap<string, number>;

/** What the file with those of macOS has. */
interface VariadicsFile {
  readonly format: 1;
  readonly functions: Readonly<Record<string, number>>;
}

function isVariadicsFile(value: unknown): value is VariadicsFile {
  if (typeof value !== 'object' || value === null || !('format' in value && 'functions' in value)) return false;
  const { format, functions } = value;
  return format === 1 && typeof functions === 'object' && functions !== null && Object.values(functions).every((count) => Number.isInteger(count) && count >= 0);
}

/** Reads those of macOS. */
export function systemVariadics(): Variadics {
  const raw: unknown = JSON.parse(readFileSync(VARIADICS_FILE, 'utf8'));
  if (!isVariadicsFile(raw)) throw new Error(`${VARIADICS_FILE} doesn't have the format 1`);
  return new Map(Object.entries(raw.functions));
}

/** Builds `translate` from this worktree, once in this process, and gives its path. */
export function ensureTranslator(): string {
  return ensureProgram('translate');
}

/** Writes the modules of a program to a folder. The files are the `.bodies` files of all its crates, each after its dependencies, and
 * any `.references` files that were written beside them. The modules
 * don't say where in the source they are from. That would change none of their instructions, but the compiler's own MIR has no
 * lines, and the linker would write the paths of the objects into the program. */
export function translateModules(translator: string, name: string, folder: string, files: readonly string[], variadics: Variadics = systemVariadics()): Promise<Cost> {
  const options = [...variadics].flatMap(([own, count]) => ['--variadic', `${own}=${count}`]);
  return runMeasured(translator, ['ir', '--no-debug-info', ...options, name, folder, ...files]);
}
