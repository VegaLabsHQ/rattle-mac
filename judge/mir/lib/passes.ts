/* Finds the pass of LLVM that makes a program go wrong. */
import { spawnSync } from 'node:child_process';
import { readdirSync } from 'node:fs';
import { join } from 'node:path';
import { appleTools } from '../../../pins/apple.ts';
import { readPins } from '../../../pins/pins.ts';
import { clangOf, inFolder, runTogether, translate, type RunRequest, type Way } from './programs.ts';

/** What clang says before each pass that it runs, when it is told how many it may. */
const PASS = /^BISECT: running pass \((\d+)\) (.+)$/gm;

/** The limit with which it runs all of them and still says so. */
const ALL = -1;

/** The most seconds that clang may take for one module. */
const SECONDS = 600;

/** Compiles a module with no more than so many passes of the optimizer. Gives the name of the last, and how many there were. */
function compileWithin(way: Way, module: string, limit: number, object: string): { readonly count: number; readonly last: string } {
  const { clang, flags } = clangOf(way);
  const system = ['-isysroot', appleTools().sdk, `-mmacosx-version-min=${readPins().tools.minimumMacos}`];
  const { status, signal, stderr, error } = spawnSync(clang, [...system, ...flags, '-mllvm', `-opt-bisect-limit=${limit}`, '-c', module, '-o', object], { encoding: 'utf8', maxBuffer: Number.POSITIVE_INFINITY, timeout: SECONDS * 1000 });
  if (error !== undefined) throw error;
  if (status !== 0) throw new Error(`${clang} ended with ${signal ?? status} for ${module}: ${stderr.trim()}`);
  const [, count = '0', last = 'none'] = [...stderr.matchAll(PASS)].at(-1) ?? [];
  return { count: Number(count), last };
}

/** Says which pass of LLVM makes a program go wrong. `NAME.mir` is in a folder, with what is expected of it. */
export function findPass(request: RunRequest, folder: string, name: string, way: Way): Promise<string> {
  return inFolder(request.work, async (work) => {
    const modules = join(work, 'modules');
    const [refusal] = translate(request, { folder, names: [name] }, way, modules);
    if (refusal !== undefined) return 'none, since it has no code';
    const files = readdirSync(modules).toSorted();
    const objectOf = (file: string): string => join(work, file.replace(/ll$/, 'o'));
    const isWrong = async (): Promise<boolean> => (await runTogether(request, { folder, names: [name] }, way, files.map(objectOf), work)).length > 0;
    const counts = new Map(files.map((file) => [file, compileWithin(way, join(modules, file), ALL, objectOf(file)).count]));
    if (!(await isWrong())) return 'one that the linker runs, since the program is right without those';
    for (const [file, count] of counts) {
      const compile = (limit: number): string => compileWithin(way, join(modules, file), limit, objectOf(file)).last;
      compile(0);
      if (await isWrong()) {
        compile(ALL);
        continue;
      }
      // With `right` passes the program is right, and with `wrong` passes it isn't.
      let [right, wrong] = [0, count];
      while (wrong - right > 1) {
        const middle = Math.floor((right + wrong) / 2);
        compile(middle);
        if (await isWrong()) wrong = middle;
        else right = middle;
      }
      return `the pass ${wrong} of ${count} for ${file}, ${compile(wrong)}`;
    }
    return 'none that can be left out. It is in what the translator writes, or in how clang makes instructions of that';
  });
}
