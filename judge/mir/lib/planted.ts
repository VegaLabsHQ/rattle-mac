/* Faults that are put into copies of the translator, to see whether the judge finds them and how small it makes their programs. */
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { run } from '../../../chain/lib/run.ts';
import { failure, type Outcome } from '../../lib/result.ts';
import { REPOSITORY } from '../../lib/steps.ts';
import { reduce } from '../reduce.ts';
import { judgePrograms } from './programs.ts';
import { generateSeeds, splitRanges } from './seeds.ts';
import { ensureTools, overlay, type Tools } from './tools.ts';

/** A change of the translator's source that makes it wrong. */
export interface Fault {
  readonly name: string;
  readonly file: string;
  /** The text that is there once, and what takes its place */
  readonly right: string;
  readonly wrong: string;
}

export const FAULTS: readonly Fault[] = [
  {
    name: 'sign-extension',
    file: 'translate/src/arith.rs',
    right: '(_, true) => "sext",\n                    (_, false) => "zext",',
    wrong: '(_, true) => "zext",\n                    (_, false) => "sext",',
  },
  {
    name: 'shift-mask',
    file: 'translate/src/arith.rs',
    right: 'if mode != Mode::Strict {\n                    b = self',
    wrong: 'if false {\n                    b = self',
  },
  {
    name: 'field-position',
    file: 'translate/src/body.rs',
    right: 'by = by.wrapping_add(offset);',
    wrong: 'by = by.wrapping_add(offset / 2);',
  },
];

/** Each fault must be found with one of these seeds, and its program must then get as small as this. */
const SEEDS = { first: 1, last: 2000 };
const MOST_STATEMENTS = 20;

/** How many seeds are tried at once. */
const AT_ONCE = 50;

const WAY = 'O1';

const PLANTED = join(REPOSITORY, 'build/mir/planted');

/** Gives a source with a fault. */
export function withFault(source: string, { name, file, right, wrong }: Fault): string {
  const parts = source.split(right);
  if (parts.length !== 2) throw new Error(`the text that the fault ${name} replaces is ${parts.length - 1} times in ${file}, and not once`);
  return parts.join(wrong);
}

/** Builds a translator that has a fault, and gives its path. */
export function buildFaulty(fault: Fault): string {
  const [copy, target] = [join(PLANTED, fault.name), join(PLANTED, 'target')];
  mkdirSync(PLANTED, { recursive: true });
  rmSync(copy, { recursive: true, force: true });
  overlay(REPOSITORY, copy, ['translate']);
  const file = join(copy, fault.file);
  writeFileSync(file, withFault(readFileSync(file, 'utf8'), fault));
  run('cargo', ['build', '--quiet', '--release', '--locked', '--package', 'translate', '--manifest-path', join(copy, 'Cargo.toml'), '--target-dir', target]);
  return join(target, 'release/translate');
}

/** Finds the first program that goes wrong with these tools, and makes it small. Gives its size, or nothing if there is none. */
async function findSmallest(tools: Tools, name: string, jobs: number): Promise<number | undefined> {
  const work = mkdtempSync(join(PLANTED, '.work-'));
  try {
    for (const range of splitRanges([SEEDS], AT_ONCE)) {
      const folder = mkdtempSync(join(work, 'seeds-'));
      generateSeeds(tools, range, folder);
      const names = Array.from({ length: range.last - range.first + 1 }, (_, index) => String(range.first + index));
      const [problem] = await judgePrograms({ tools, ways: [WAY], work, jobs }, { folder, names });
      if (problem === undefined) {
        rmSync(folder, { recursive: true });
        continue;
      }
      console.log(`${name}: the seed ${problem.name} is ${problem.kind}: ${problem.what}`);
      const { file, statements } = await reduce(tools, { file: join(folder, `${problem.name}.mir`), way: WAY }, join(PLANTED, `${name}.reduced`));
      console.log(`${name}: ${file.replace(/mir$/, 'txt')} has ${statements} statements`);
      return statements;
    }
    return undefined;
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

/** Puts each fault into a translator, one after the other, and sees whether the judge finds it and makes its program small. */
export async function judgePlanted(jobs: number): Promise<Outcome> {
  const right = await ensureTools();
  const [sizes, bad]: [number[], string[]] = [[], []];
  for (const fault of FAULTS) {
    const { name } = fault;
    const size = await findSmallest({ ...right, translate: buildFaulty(fault) }, name, jobs);
    if (size === undefined) bad.push(`no program of the seeds ${SEEDS.first}..${SEEDS.last} shows ${name}`);
    else sizes.push(size);
    if (size !== undefined && size > MOST_STATEMENTS) bad.push(`the smallest program for ${name} has ${size} statements, and it may have ${MOST_STATEMENTS}`);
  }
  const counts = { faults: FAULTS.length, found: sizes.length, statements: Math.max(0, ...sizes) };
  return bad.length === 0 ? { result: 'pass', counts } : { ...failure(bad.join('. ')), counts };
}
