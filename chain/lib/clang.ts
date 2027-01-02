/* Compiles what `translate` gives and the runtime with the pinned clang, and links programs of them. This is for the compiler
 * itself and for judges that read MIR. `vrc` builds all other programs. */
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, statSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { appleTools } from '../../pins/apple.ts';
import { readPins } from '../../pins/pins.ts';
import { type Cost, inParallel, type Limits, measureTogether, runMeasured } from './measure.ts';
import { KeptObjects } from './kept.ts';
import { run } from './run.ts';

/** How much clang optimizes: `O1` while a program is edited, `O3` for a release, and `O2` for the compiler. */
export type Level = 'O1' | 'O2' | 'O3';

/** Objects and what it took to make them. */
export interface Compiled {
  readonly objects: readonly string[];
  readonly cost: Cost;
}

/** What a compilation may differ in from that of a program that `vrc` builds. */
export interface CompileChoices {
  /** How many programs of clang run at once */
  readonly jobs?: number;
  /** What each of them may take */
  readonly limits?: Limits;
  /** Another clang than the pinned one of Apple, and its flags in place of those of the level */
  readonly other?: { readonly clang: string; readonly flags: readonly string[] };
}

/** What to link. */
export interface LinkRequest {
  /** The name that the program is linked with. The linker makes a program's UUID from its name too, so this doesn't depend on `out`. */
  readonly name: string;
  readonly inputs: readonly string[];
  readonly level: Level;
  readonly out: string;
  /** How many threads compile what clang has left for the linker. Without this it has one for each core */
  readonly jobs?: number;
  readonly limits?: Limits;
}

const RUNTIME = join(import.meta.dirname, '../../runtime');

/** The flags of clang for each level that `vrc` builds at, and those for all of them. */
const PROFILE_FILE = join(import.meta.dirname, '../../vrc/config/profile.json');

/** Flags of clang, for modules and for a program. */
interface Flags {
  readonly compile: readonly string[];
  readonly link: readonly string[];
}

const PARTS = ['all', 'dev', 'release'] as const;

function isTexts(value: unknown): value is readonly string[] {
  return Array.isArray(value) && value.every((one) => typeof one === 'string');
}

function isFlags(value: unknown): value is Flags {
  return typeof value === 'object' && value !== null && 'compile' in value && 'link' in value && isTexts(value.compile) && isTexts(value.link);
}

function isProfile(value: unknown): value is Readonly<Record<(typeof PARTS)[number], Flags>> {
  return typeof value === 'object' && value !== null && PARTS.every((part) => part in value && isFlags(Reflect.get(value, part)));
}

/** Reads the flags for all levels. */
function readFlags(): Readonly<Record<Level, Flags>> {
  const profile: unknown = JSON.parse(readFileSync(PROFILE_FILE, 'utf8'));
  if (!isProfile(profile)) throw new Error(`${PROFILE_FILE} doesn't have the flags for ${PARTS.join(', ')}`);
  const { all, dev, release } = profile;
  const withAll = ({ compile, link }: Flags): Flags => ({ compile: [...all.compile, ...compile], link: [...all.link, ...link] });
  return { O1: withAll(dev), O2: withAll({ compile: ['-O2'], link: ['-O2', '-Wl,-dead_strip'] }), O3: withAll(release) };
}

/** The flags with which a level compiles modules. */
export function compileFlags(level: Level): readonly string[] {
  return readFlags()[level].compile;
}

/** One clang compiles modules one after the other until it has had this much text. A large process for each small one would be slow. */
const BATCH_BYTES = 8 << 20;

/** How many of them run at once. For the compiler's own modules they take 0.6 GB together. */
const JOBS = 6;

/** Puts files into batches, in their order. A batch ends with the file that brings it to this many bytes. */
export function inBatches(files: readonly { readonly path: string; readonly bytes: number }[], most: number): string[][] {
  const batches: string[][] = [];
  let left = 0;
  for (const { path, bytes } of files) {
    const last = batches.at(-1);
    if (last === undefined || left <= 0) {
      batches.push([path]);
      left = most;
    } else last.push(path);
    left -= bytes;
  }
  return batches;
}

/** The arguments that every use of clang here starts with. */
function commonArguments(): string[] {
  return ['-isysroot', appleTools().sdk, `-mmacosx-version-min=${readPins().tools.minimumMacos}`];
}

/** What a file gives in a folder. */
function objectIn(folder: string, file: string): string {
  return join(folder, basename(file).replace(/\.\w+$/, '.o'));
}

/** Compiles files into a folder that is there. Each gives an object with its name. */
async function compile(batches: readonly (readonly string[])[], args: readonly string[], folder: string, { jobs = JOBS, limits, other }: CompileChoices, onSilent?: (files: readonly string[]) => void): Promise<Compiled> {
  const clang = other?.clang ?? appleTools().clang;
  const cost = await measureTogether(jobs, () =>
    inParallel(batches, jobs, (files) => {
      const onSaid = (own: string): void => { if (own === '') onSilent?.(files); };
      return runMeasured(clang, [...args, '-c', ...files], { cwd: folder, onSaid, ...(limits && { limits }) });
    }),
  );
  return { objects: batches.flat().map((file) => objectIn(folder, file)), cost };
}

/** Compiles all modules of a program, which are the `.ll` files of a folder. */
export async function compileModules(modules: string, level: Level, folder: string): Promise<Compiled> {
  const files = readdirSync(modules).filter((file) => file.endsWith('.ll')).toSorted().map((file) => join(modules, file));
  return compileSomeModules(files, level, folder);
}

/** Compiles modules, which are given by their paths, into a new folder. */
export async function compileSomeModules(files: readonly string[], level: Level, folder: string, choices: CompileChoices = {}): Promise<Compiled> {
  mkdirSync(folder);
  const args = [...commonArguments(), ...(choices.other?.flags ?? compileFlags(level))];
  const objectOf = (file: string): string => objectIn(folder, file);
  const kept = new KeptObjects(choices.other?.clang ?? appleTools().clang, args, objectOf);
  const sized = kept.take(files).map((path) => ({ path, bytes: statSync(path).size }));
  const { cost } = await compile(inBatches(sized, BATCH_BYTES), args, folder, choices, (some) => kept.keep(some));
  return { objects: files.map(objectOf), cost };
}

/** The flags for the C code that every program gets. */
const RUNTIME_FLAGS = ['-ffp-contract=off', '-O2', '-Wall', '-Wextra', '-Werror'];

function runtimeFiles(): string[] {
  return readdirSync(RUNTIME).filter((file) => file.endsWith('.c')).toSorted().map((file) => join(RUNTIME, file));
}

/** Compiles the C code that every program gets. */
export async function compileRuntime(folder: string): Promise<Compiled> {
  mkdirSync(folder);
  return compile([runtimeFiles()], [...commonArguments(), ...RUNTIME_FLAGS], folder, {});
}

/** The same into a folder that is there, and at once. Gives the objects. */
export function compileRuntimeNow(folder: string): string[] {
  return runtimeFiles().map((file) => {
    const object = join(folder, basename(file).replace(/\.c$/, '.o'));
    run(appleTools().clang, [...commonArguments(), ...RUNTIME_FLAGS, '-c', file, '-o', object]);
    return object;
  });
}

/** Compiles C files that a program is linked with, as a release has them. */
export async function compileC(files: readonly string[], options: readonly string[], folder: string): Promise<Compiled> {
  mkdirSync(folder);
  return compile([files], [...commonArguments(), '-ffp-contract=off', '-O2', ...options], folder, {});
}

/** Links a program and puts it where it is wanted. */
export async function linkProgram({ name, inputs, level, out, jobs, limits }: LinkRequest): Promise<Cost> {
  const { clang, ld } = appleTools();
  const work = mkdtempSync(join(dirname(out), '.link-'));
  try {
    const flags = readFlags()[level].link;
    const threads = jobs !== undefined && flags.includes('-flto=thin') ? [`-flto-jobs=${jobs}`] : [];
    // Without `-S` a program names every object that has debug information, by its whole path on the computer that linked it.
    const cost = await runMeasured(clang, [...commonArguments(), ...flags, ...threads, '-Wl,-S', `--ld-path=${ld}`, ...inputs, '-o', name], { cwd: work, ...(limits && { limits }) });
    renameSync(join(work, name), out);
    return cost;
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}
