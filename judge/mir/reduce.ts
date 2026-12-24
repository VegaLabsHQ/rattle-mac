/* Makes a program that shows a fault as small as it gets, and finds which pass of LLVM the fault needs.
 * usage: node judge/mir/reduce.ts --seed SEED [--way O1|O3|llvm-O3]
 *        node judge/mir/reduce.ts --file FILE.mir [--way O1|O3|llvm-O3]
 * Each round tries hundreds of smaller programs at once, since all of them fit into one executable. A program counts only if the
 * official interpreter gives it a meaning, and if it goes wrong in the way that the first one does. The smallest is left in
 * `build/mir/reduced/`, as MIR, as text and as LLVM's IR. */
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { parseArgs } from 'node:util';
import { runText } from '../../chain/lib/run.ts';
import { REPOSITORY } from '../lib/steps.ts';
import { findPass } from './lib/passes.ts';
import { judgePrograms, type Problem, translate, type Way, WAYS } from './lib/programs.ts';
import { generateSeeds } from './lib/seeds.ts';
import { ensureShrink, ensureTools, type Tools } from './lib/tools.ts';

/** A program that goes wrong. */
export interface Faulty {
  /** The file with its MIR */
  readonly file: string;
  /** The way in which it is compiled */
  readonly way: Way;
}

/** The smallest program that was found. */
export interface Reduced {
  /** The file with its MIR, beside those with its text, what is expected of it and its IR */
  readonly file: string;
  readonly statements: number;
  readonly problem: Problem;
}

/** How many programs a round tries. More would take longer than what they find is worth. */
const MOST_TRIED = 400;

/** The most steps of the interpreter for one program. One that is smaller than the first needs no more, unless it doesn't end. */
const STEPS = 2_000_000;

/** The longest runs of statements that are left out at once. Each next size is half as long. */
const LONGEST_RUN = 64;

/** After this many sets of edits that work together, the edits are listed anew. */
const MOST_SETS = 8;

/** How many programs of clang run at once. */
const JOBS = 6;

/** What a program goes wrong with, without what differs between programs that have the same fault. */
function kindOf({ kind, what }: Problem): string {
  return kind === 'refused' ? `refused: ${what.replace(/`[^`]*`|\d+/g, '_')}` : kind;
}

/** Tries programs that are made from one by edits. */
class Search {
  readonly #tools: Tools;
  readonly #way: Way;
  readonly #work: string;
  #rounds = 0;
  /** The smallest program so far, and what is wrong with it */
  file: string;
  problem: Problem;

  constructor(tools: Tools, { file, way }: Faulty, problem: Problem, work: string) {
    this.#tools = tools;
    this.#way = way;
    this.#work = work;
    this.file = file;
    this.problem = problem;
  }

  /** Lists edits of the smallest program. */
  edits(...kind: readonly string[]): string[] {
    return runText(ensureShrink(), ['edits', this.file, ...kind]).split('\n').filter((line) => line !== '');
  }

  /** Makes a program with each of these sets of edits. Gives those that still go wrong, by the number of their set. */
  async #attempt(sets: readonly (readonly string[])[]): Promise<Map<number, { readonly file: string; readonly problem: Problem }>> {
    const folder = join(this.#work, `round-${++this.#rounds}`);
    mkdirSync(folder);
    const lines = sets.map((edits, index) => `p${index} ${edits.join(' ')}\n`).join('');
    runText(ensureShrink(), ['make', this.file, folder], { input: lines });
    // Those with no meaning get no file with what is expected.
    runText(this.#tools.interpret, [String(STEPS), ...sets.map((_, index) => join(folder, `p${index}.mir`))]);
    const names = sets.map((_, index) => `p${index}`).filter((name) => existsSync(join(folder, `${name}.expected`)));
    const problems = names.length === 0 ? [] : await judgePrograms({ tools: this.#tools, ways: [this.#way], work: this.#work, jobs: JOBS }, { folder, names });
    const wanted = kindOf(this.problem);
    return new Map(problems.filter((problem) => kindOf(problem) === wanted).map((problem) => [Number(problem.name.slice(1)), { file: join(folder, `${problem.name}.mir`), problem }]));
  }

  /** Tries each edit alone, and then more and more of those that work together. Tells whether any did. */
  async improve(edits: readonly string[]): Promise<boolean> {
    for (let at = 0; at < edits.length; at += MOST_TRIED) {
      const tried = edits.slice(at, at + MOST_TRIED);
      const alone = await this.#attempt(tried.map((edit) => [edit]));
      const [first] = alone.values();
      if (first === undefined) continue;
      const [chosen, ...others] = tried.filter((_, index) => alone.has(index));
      let [best, together, left] = [first, [chosen ?? ''], others];
      for (let sets = 0; sets < MOST_SETS && left.length > 0; sets++) {
        const bases = left.map((_, index) => [...together, ...left.slice(0, index + 1)]);
        const working = await this.#attempt(bases);
        const longest = Math.max(-1, ...working.keys());
        [best, together] = [working.get(longest) ?? best, bases[longest] ?? together];
        // The one after them doesn't go with them.
        left = left.slice(longest + 2);
      }
      ({ file: this.file, problem: this.problem } = best);
      // The numbers in the other edits were those of the program before.
      return true;
    }
    return false;
  }
}

/** Counts the statements of a program. */
export function countStatements(file: string): number {
  const count = /(\d+) statements$/.exec(runText(ensureShrink(), ['show', file]))?.[1];
  if (count === undefined) throw new Error(`${file} has no statements`);
  return Number(count);
}

/** Finds a small program that goes wrong as this one does. */
export async function reduce(tools: Tools, faulty: Faulty, out: string): Promise<Reduced> {
  mkdirSync(out, { recursive: true });
  const work = mkdtempSync(join(out, '.work-'));
  try {
    const name = basename(faulty.file, '.mir');
    copyFileSync(faulty.file, join(work, 'first.mir'));
    copyFileSync(faulty.file.replace(/mir$/, 'expected'), join(work, 'first.expected'));
    const [problem] = await judgePrograms({ tools, ways: [faulty.way], work, jobs: JOBS }, { folder: work, names: ['first'] });
    if (problem === undefined) throw new Error(`${faulty.file} isn't wrong when it is compiled as ${faulty.way}`);
    const search = new Search(tools, { ...faulty, file: join(work, 'first.mir') }, problem, work);
    const say = (): void => console.log(`${countStatements(search.file)} statements`);
    say();
    for (let isBetter = true; isBetter; ) {
      isBetter = false;
      for (let size = LONGEST_RUN; size >= 1; size = Math.floor(size / 2)) {
        while (await search.improve(search.edits('runs', String(size)))) [isBetter] = [true, say()];
      }
      for (const kind of ['returns', 'unwraps', 'links', 'constants']) while (await search.improve(search.edits(kind))) [isBetter] = [true, say()];
    }
    const file = join(out, `${name}.mir`);
    copyFileSync(search.file, file);
    copyFileSync(search.file.replace(/mir$/, 'expected'), join(out, `${name}.expected`));
    const pass = search.problem.kind === 'wrong' ? await findPass({ tools, ways: [], work, jobs: JOBS }, out, name, faulty.way) : undefined;
    const head = [`${search.problem.way ?? 'translate'}: ${search.problem.what}`, ...(pass === undefined ? [] : [`the pass of LLVM that makes it go wrong: ${pass}`])];
    writeFileSync(join(out, `${name}.txt`), `${head.join('\n')}\n\n${runText(ensureShrink(), ['show', file])}\n`);
    writeModules(tools, { file, way: faulty.way }, join(out, `${name}.ll`), work);
    return { file, statements: countStatements(file), problem: { ...search.problem, name } };
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

/** Writes the modules of a program into one file, for a reader. It has none if the translator refuses the program. */
function writeModules(tools: Tools, { file, way }: Faulty, out: string, work: string): void {
  const modules = join(work, 'modules');
  translate({ tools, ways: [], work, jobs: 1 }, { folder: dirname(file), names: [basename(file, '.mir')] }, way, modules);
  const texts = readdirSync(modules).toSorted().map((name) => `; ${name}\n${readFileSync(join(modules, name), 'utf8')}`);
  writeFileSync(out, texts.join('\n'));
}

if (import.meta.main) {
  const text = { type: 'string' } as const;
  const { seed, file: given, way: named = 'O1' } = parseArgs({ options: { seed: text, file: text, way: text } }).values;
  const way = WAYS.find((it) => it === named);
  if (way === undefined || (seed === undefined) === (given === undefined)) throw new Error('usage: node judge/mir/reduce.ts --seed SEED|--file FILE.mir [--way O1|O3|llvm-O3]');
  const tools = await ensureTools();
  const out = join(REPOSITORY, 'build/mir/reduced');
  mkdirSync(out, { recursive: true });
  const folder = mkdtempSync(join(out, '.seed-'));
  try {
    if (seed !== undefined) generateSeeds(tools, { first: Number(seed), last: Number(seed) }, folder);
    const { file, statements } = await reduce(tools, { file: given ?? join(folder, `${seed}.mir`), way }, out);
    console.log(`${file.replace(/mir$/, 'txt')} has ${statements} statements`);
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}
