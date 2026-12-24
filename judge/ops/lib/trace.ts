/* Finds the first case of a record for which a program gives something else than it should. */
import { readFileSync, renameSync } from 'node:fs';
import { join } from 'node:path';
import { judgePrograms, type Run, type Way, WAYS } from '../../mir/lib/programs.ts';
import { readPairs } from './records.ts';
import { describeProblem, inWork, type Mismatch, runProgram, type Table } from './table.ts';

type Pairs = readonly (readonly [bigint, bigint])[];

/** The place of the first pair that isn't the same, or nothing if there is none. */
export function firstDifference(found: Pairs, right: Pairs): number | undefined {
  const [longer, other] = found.length > right.length ? [found, right] : [right, found];
  const place = longer.findIndex(([first, second], index) => other[index]?.[0] !== first || other[index]?.[1] !== second);
  return place === -1 ? undefined : place;
}

/** Runs the program of `rows trace` in a way, and the twin with it. Gives what both print. */
function runTraced({ tools, rows, twin }: Table, { row, part, chunk }: Mismatch, way: Way, group: readonly string[]): Promise<{ readonly found: Pairs; readonly right: Pairs }> {
  return inWork(async (folder) => {
    const base = join(folder, 'traced');
    await runProgram(rows, ['trace', base, part, String(row), String(chunk), ...group]);
    await runProgram(twin, [`${base}.plan`, `${base}.twin`, String(chunk), ...group]);
    const right = readPairs(readFileSync(`${base}.twin`));
    renameSync(`${base}.program`, `${base}.mir`);
    let found: Pairs = [];
    const examine = (_name: string, runs: readonly Run[]): readonly string[] => {
      const all = runs.map(({ output }) => readPairs(output.subarray(0, output.length - (output.length % 16))));
      found = all.find((pairs) => firstDifference(pairs, right) !== undefined) ?? right;
      return [];
    };
    const problems = await judgePrograms({ tools, ways: [way], work: folder, jobs: 1, examine }, { folder, names: ['traced'] });
    if (problems[0] !== undefined) throw new Error(describeProblem(problems[0]));
    return { found, right };
  });
}

function describeWords(pairs: Pairs, number: bigint | undefined): string {
  const words = pairs.filter(([own]) => own === number).map(([, word]) => `0x${word.toString(16)}`);
  return words.length === 0 ? 'nothing' : words.join(',');
}

/** Says for which operands a program gives what. */
async function describeCase(table: Table, mismatch: Mismatch, way: Way): Promise<string> {
  const groups = await runTraced(table, mismatch, way, []);
  const group = firstDifference(groups.found, groups.right);
  if (group === undefined) return 'the program that prints more is right';
  const { found, right } = await runTraced(table, mismatch, way, [String(group)]);
  const place = firstDifference(found, right);
  if (place === undefined) return `one of the 65536 cases from ${group * 65536} on is wrong, but not in the program that prints them`;
  const number = right[place]?.[0] ?? found[place]?.[0];
  const { operands, interpreted } = await readCase(table, mismatch, number);
  return `the case ${number} of ${operands} gives ${describeWords(found, number)}, and not ${describeWords(right, number)}. The interpreter gives ${interpreted}`;
}

/** Gives the operands of a case and the result that the interpreter has for them. */
async function readCase({ rows }: Table, { row, part, chunk }: Mismatch, number: bigint | undefined): Promise<{ readonly operands: string; readonly interpreted: string }> {
  const { stdout } = await runProgram(rows, ['case', part, String(row), String(chunk), String(number)]);
  const [operands = '', interpreted = ''] = stdout.trimEnd().split(' ');
  return { operands, interpreted };
}

/** Finds the first case for which the interpreter and the twin give different results. */
function describeInterpreted(table: Table, mismatch: Mismatch): Promise<string> {
  return inWork(async (folder) => {
    const [base, part, row] = [join(folder, 'traced'), mismatch.part, String(mismatch.row)];
    await runProgram(table.rows, ['interpret', base, part, row]);
    await runProgram(table.rows, ['trace', base, part, row, '0']);
    const all = readPairs(readFileSync(`${base}.interpreted`));
    for (const [group, found] of Map.groupBy(all, ([number]) => number >> 16n)) {
      await runProgram(table.twin, [`${base}.plan`, `${base}.twin`, '0', String(group)]);
      const right = readPairs(readFileSync(`${base}.twin`));
      const place = firstDifference(found, right);
      const number = found[place ?? -1]?.[0] ?? right[place ?? -1]?.[0];
      if (number !== undefined) return `the case ${number} of ${(await readCase(table, mismatch, number)).operands} gives ${describeWords(found, number)}, and in twin.c ${describeWords(right, number)}`;
    }
    return 'the same cases one by one give the same';
  });
}

/** Says what is wrong with a record. */
export async function describeMismatch(table: Table, mismatch: Mismatch): Promise<string> {
  const { row, part, chunk, source } = mismatch;
  const where = `${table.names[row]} (row ${row}, ${part} ${chunk})`;
  const way = WAYS.find((one) => one === source);
  if (source === 'interpreter') return `${where} in the official interpreter that was compiled here: ${await describeInterpreted(table, mismatch)}`;
  // `answers.bin` has only the hash of all cases.
  if (way === undefined) return `${where}: the official compiler on x86-64 has another hash than twin.c. If no line has the same row for a level, all programs here agree with twin.c`;
  return `${where} as ${way}: ${await describeCase(table, mismatch, way)}`;
}
