/* Builds and runs the program in C that computes what the rows give, as the semantics has it: `twin.c`. */
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { compileC, linkProgram } from '../../chain/lib/clang.ts';
import { runMeasured } from '../../chain/lib/measure.ts';
import { sha256 } from '../../chain/lib/sha256.ts';
import { readPins } from '../../pins/pins.ts';
import { isObject } from '../lib/json.ts';

const SOURCE = join(import.meta.dirname, 'twin.c');

/** The flags for every use of clang here, but for the one that keeps two operations from becoming one. `compileC`
 * gives that. */
const FLAGS = ['-std=gnu23', '-Xclang', '-fexperimental-max-bitint-width=320', '-Wall', '-Wextra', '-Werror'];

/** The parts of a row's name. */
export interface RowName {
  /** An operator on what another gives, such as `Canonical` of `Canonical(Add(AnyNan))` */
  readonly after: string | undefined;
  readonly op: string;
  readonly mode: string | undefined;
  readonly rounding: string | undefined;
  readonly operands: readonly string[];
  readonly results: readonly string[];
}

/** Reads a line of `rows list`, such as `ToWhole(Strict,TiesEven) maybe_f32 maybe_f32`. */
export function readRowName(line: string): RowName {
  const [formula = '', operands, results, more] = line.split(' ');
  const [, after, inner = formula] = /^(\w+)\((\w+\(.*\))\)$/.exec(formula) ?? [];
  const [, op, mode, rounding] = /^(\w+)(?:\((\w+)(?:,(\w+))?\))?$/.exec(inner) ?? [];
  if (op === undefined || operands === undefined || results === undefined || more !== undefined) throw new Error(`${JSON.stringify(line)} is no name of a row`);
  return { after, op, mode, rounding, operands: operands.split(','), results: results.split(',') };
}

/** Writes the row as `twin.c` has it. */
function rowLine(line: string): string {
  const { after, op, mode, rounding, operands, results } = readRowName(line);
  const types = (names: readonly string[]): string => `${names.length}, {${names.map((name) => `type_${name}`).join(', ')}}`;
  return `{op_${op}, mode_${mode ?? 'none'}, way_${rounding ?? 'none'}, after_${after ?? 'none'}, ${types(operands)}, ${types(results)}},\n`;
}

/** Builds the program for the rows with these names in a folder, unless it is there already, and gives its path. */
export async function ensureTwin(names: readonly string[], folder: string): Promise<string> {
  const rows = names.map(rowLine).join('');
  const work = join(folder, sha256(`${readPins().tools.clang} ${FLAGS.join(' ')}\n${rows}${readFileSync(SOURCE, 'utf8')}`).slice(0, 16));
  const out = join(work, 'twin');
  if (existsSync(out)) return out;
  mkdirSync(work, { recursive: true });
  writeFileSync(join(work, 'rows.inc'), rows);
  const { objects } = await compileC([SOURCE], [...FLAGS, '-I', work], join(work, `objects-${process.pid}`));
  await linkProgram({ name: 'twin', inputs: objects, level: 'O2', out });
  return out;
}

/** What the program counts: the cases that it goes through, those that have a result, and of these the ones that give a NaN. */
export interface CaseCounts {
  readonly cases: number;
  readonly defined: number;
  readonly nans: number;
}

/** Reads the counts, which the program prints. */
export function readCounts(output: string): CaseCounts {
  const counts: unknown = JSON.parse(output);
  if (!isObject(counts)) throw new Error(`${output} has no counts`);
  const { cases, defined, nans } = counts;
  if (typeof cases !== 'number' || typeof defined !== 'number' || typeof nans !== 'number') throw new Error(`${output} lacks a count`);
  return { cases, defined, nans };
}
