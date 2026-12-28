/* Keeps what a program has made, for runs that start the same program with the same input again and again. This is only for programs that then
 * always make the same, such as clang, an interpreter, or a test that only computes. Only whoever names a folder gets this. */
import { constants, copyFileSync, existsSync, mkdirSync, readFileSync, renameSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { sha256 } from './sha256.ts';

/** The variable with the folder of all that is kept. Without it every program runs. */
export const KEPT = 'RATTLE_KEPT';
/** The variable that says with `yes` that what is made is kept there. Then nothing is taken from there, so the run takes as long as one
 * without the folder. Without this variable the folder is only read. */
export const IS_KEEPING = 'RATTLE_IS_KEEPING';

/** The start of all that a name is the hash of. Another number makes all that is kept unknown. */
const FORMAT = 'kept 1';

/** A file that a program makes. */
export class KeptFile {
  readonly #place: string;
  readonly #isKeeping: boolean;

  /** The key is the hash of all that decides what the file has. */
  constructor(folder: string, isKeeping: boolean, key: string) {
    this.#place = join(folder, key.slice(0, 2), key);
    this.#isKeeping = isKeeping;
  }

  /** Puts the file where it is wanted if it may be taken, and says whether it is there now. */
  take(file: string): boolean {
    if (this.#isKeeping || !existsSync(this.#place)) return false;
    copyFileSync(this.#place, file, constants.COPYFILE_FICLONE);
    return true;
  }

  /** Keeps the file, which the program has just made. */
  keep(file: string): void {
    if (!this.#isKeeping) return;
    const partial = `${this.#place}.${process.pid}`;
    mkdirSync(dirname(this.#place), { recursive: true });
    copyFileSync(file, partial, constants.COPYFILE_FICLONE);
    renameSync(partial, this.#place);
  }
}

const hashes = new Map<string, string>();

/** The hash of a file that nobody changes while this process runs. It is read once, and never if nothing is kept. */
export function hashOf(file: string): string {
  if (process.env[KEPT] === undefined) return '';
  const hash = hashes.get(file) ?? sha256(readFileSync(file));
  hashes.set(file, hash);
  return hash;
}

/** Gives what is kept of a file, if someone has named a folder. The texts and the files are all that decides what it has. */
export function keptFile(texts: readonly string[], files: readonly string[]): KeptFile | undefined {
  const folder = process.env[KEPT];
  if (folder === undefined) return undefined;
  const key = sha256(JSON.stringify([FORMAT, texts, files.map((file) => sha256(readFileSync(file)))]));
  return new KeptFile(folder, process.env[IS_KEEPING] === 'yes', key);
}

/** The objects of modules that one clang compiles with one list of arguments, which are all but the names of files. */
export class KeptObjects {
  readonly #texts: readonly string[];
  readonly #objectOf: (module: string) => string;
  readonly #files = new Map<string, KeptFile | undefined>();

  constructor(clang: string, args: readonly string[], objectOf: (module: string) => string) {
    this.#texts = ['object', hashOf(clang), ...args];
    this.#objectOf = objectOf;
  }

  /** Puts the objects that are kept where they are wanted, and gives the modules that have to be compiled. */
  take(modules: readonly string[]): string[] {
    return modules.filter((module) => {
      const kept = keptFile([...this.#texts, basename(module)], [module]);
      this.#files.set(module, kept);
      return !(kept?.take(this.#objectOf(module)) ?? false);
    });
  }

  /** Keeps the objects of modules that `take` has given. Clang must have said nothing of them, since nobody would read that again. */
  keep(modules: readonly string[]): void {
    for (const module of modules) this.#files.get(module)?.keep(this.#objectOf(module));
  }
}
