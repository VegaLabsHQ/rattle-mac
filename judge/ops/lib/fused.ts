/* Counts the instructions that multiply and add with one rounding. Only a `MulAdd` may become one. */
import { mkdirSync, readdirSync, renameSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { compileSomeModules } from '../../../chain/lib/clang.ts';
import { readPins } from '../../../pins/pins.ts';
import { clangOf, translate, type Way } from '../../mir/lib/programs.ts';
import { describeProblem, inWork, runProgram, type Table } from './table.ts';

/** All such instructions of ARM64, for scalars and for vectors. */
const FUSED = /\s(?:fn?m(?:add|sub)|fml[as]l?2?)(?:\.\w+)?\s/g;

/** The rows that have a `MulAdd`. */
const MAY_FUSE = /MulAdd|ErrorOfMul/;

/** Counts them in the output of `llvm-objdump`. */
export function countInstructions(listing: string): number {
  return [...listing.matchAll(FUSED)].length;
}

/** Counts them in what clang makes of some rows. */
function countIn({ tools, rows }: Table, numbers: readonly number[], way: Way): Promise<number> {
  return inWork(async (folder) => {
    const base = join(folder, 'fused');
    await runProgram(rows, ['make', base, 'First', numbers.join(',')]);
    renameSync(`${base}.program`, `${base}.mir`);
    const modules = join(folder, 'modules');
    const [refusal] = translate({ tools, ways: [way], work: folder, jobs: 1 }, { folder, names: ['fused'] }, way, modules);
    if (refusal !== undefined) throw new Error(describeProblem(refusal));
    const files = readdirSync(modules).map((file) => join(modules, file));
    mkdirSync(join(folder, 'work'));
    const { objects } = await compileSomeModules(files, 'O3', join(folder, 'objects'), { other: clangOf(way) });
    const objdump = join(homedir(), `.cache/vega/llvm-${readPins().tools.llvm}/bin/llvm-objdump`);
    const { stdout } = await runProgram(objdump, ['--disassemble', '--no-show-raw-insn', ...objects], { maxBuffer: Number.POSITIVE_INFINITY });
    return countInstructions(stdout);
  });
}

/** Counts them in the rows on floats without a `MulAdd`, where there can be none, and in those with one. */
export async function countFused(table: Table, way: Way): Promise<{ readonly wrong: number; readonly right: number }> {
  const floats = [...table.names.keys()].filter((number) => /f32|f64/.test(table.names[number] ?? ''));
  const mayFuse = (number: number): boolean => MAY_FUSE.test(table.names[number] ?? '');
  return {
    wrong: await countIn(table, floats.filter((number) => !mayFuse(number)), way),
    right: await countIn(table, floats.filter(mayFuse), way),
  };
}
