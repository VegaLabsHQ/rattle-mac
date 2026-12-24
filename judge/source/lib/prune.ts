/* Takes out of a random program what rustc or our compiler refuses, until both accept the rest. */
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import type { Refusals } from '../blank.ts';
import { type Builds, buildRattle, buildRust, checkRattle, checkRust, RATTLE_LEVELS, RUST_LEVELS } from './compilers.ts';
import { type Blanked, blankLines, crateText, dropCases, LANGUAGES, OWN_CRATES, type OwnCrate, ownerOf, type Program, rootOf } from './program.ts';

/** How often the compilers are asked before this gives up. Each time at least one line goes, and far more in most. */
const MOST_ROUNDS = 400;

/** What is left of a program, and what was refused. */
export interface Pruned {
  readonly program: Program;
  /** Lines with code that are gone since rustc refuses them */
  readonly byRustc: number;
  /** Those that our compiler refuses though rustc accepts them, and what it says of each */
  readonly byRattle: number;
  readonly messages: readonly string[];
}

/** Writes the crates of a program that the generator made. `support` is there already. */
function writeSources(folder: string, program: Program): void {
  for (const crate of OWN_CRATES) {
    for (const language of LANGUAGES) {
      const file = join(folder, rootOf(crate, language));
      mkdirSync(dirname(file), { recursive: true });
      writeFileSync(file, crateText(program, crate, language));
    }
  }
}

/** The cases whose modules a message names. */
function casesIn(message: string): number[] {
  return [...message.matchAll(/\b(?:part|case)(\d+)\b/g)].map(([, id]) => Number(id));
}

/** Takes out what a compiler refuses in a crate. Some errors have no place in a case, such as rustc's when a type dereferences to itself
 * without end. Those may be gone once the others are. If they aren't, the cases that they name go. Gives nothing if there is none. */
export function takeOut(program: Program, crate: OwnCrate, { placed, others }: Refusals): Blanked | undefined {
  const blanked = blankLines(program, crate, [...new Set(placed.map(({ line }) => line))]);
  if (blanked.lines > 0) return blanked;
  const dropped = dropCases(program, new Set([...placed.map(({ message }) => message), ...others].flatMap(casesIn)));
  return dropped.lines > 0 ? dropped : undefined;
}

/** Finds one case that a compiler refuses, if its error doesn't tell which: it still refuses the program without the others. */
export async function findRefused(program: Program, isRefused: (some: Program) => Promise<boolean>): Promise<number> {
  let ids = program.cases.map(({ id }) => id);
  while (ids.length > 1) {
    const half = ids.slice(0, Math.ceil(ids.length / 2));
    const others = new Set(program.cases.map(({ id }) => id).filter((id) => !half.includes(id)));
    ids = (await isRefused(dropCases(program, others).program)) ? half : ids.slice(half.length);
  }
  const [id] = ids;
  if (id === undefined || !(await isRefused(dropCases(program, new Set(program.cases.map((one) => one.id).filter((one) => one !== id))).program))) throw new Error('a compiler refuses the cases only together');
  return id;
}

/** Takes out all cases that a compiler refuses something of. */
function dropRefused(program: Program, crate: OwnCrate, refusals: Refusals): Blanked | undefined {
  const owners = new Set(refusals.placed.flatMap(({ line }) => ownerOf(program, crate, line)?.id ?? []));
  return owners.size > 0 ? dropCases(program, owners) : takeOut(program, crate, refusals);
}

/** Checks a program with both compilers, and takes out what one refuses, until both accept the rest: the lines, or the whole cases. Its
 * sources are then in the folder. rustc comes first, so what our compiler refuses after it is a difference between the two. */
export async function prune(builds: Builds, given: Program, unit: 'lines' | 'cases'): Promise<Pruned> {
  let program = given;
  let [byRustc, byRattle] = [0, 0];
  const messages: string[] = [];
  writeSources(builds.folder, program);
  for (const crate of OWN_CRATES) {
    for (let round = 0; ; round += 1) {
      if (round === MOST_ROUNDS) throw new Error(`the compilers still refuse lines after ${MOST_ROUNDS} rounds`);
      const ofRustc = await checkRust(builds, crate);
      const refusals = ofRustc ?? (crate === 'foreign' ? undefined : await checkRattle(builds, crate));
      if (refusals === undefined) break;
      const check = ofRustc === undefined ? checkRattle : checkRust;
      const isRefused = async (some: Program): Promise<boolean> => {
        writeSources(builds.folder, some);
        return (await check(builds, crate)) !== undefined;
      };
      const taken = unit === 'lines' ? takeOut(program, crate, refusals) : dropRefused(program, crate, refusals);
      const blanked = taken ?? dropCases(program, new Set([await findRefused(program, isRefused)]));
      if (ofRustc !== undefined) byRustc += blanked.lines;
      else {
        byRattle += blanked.lines;
        messages.push(...refusals.placed.map(({ message }) => message), ...(taken === undefined ? refusals.others : []));
      }
      ({ program } = blanked);
      writeSources(builds.folder, program);
    }
  }
  return { program, byRustc, byRattle, messages };
}

/** A case that our compiler has accepted and then can't build, with the reason. */
export interface Unbuilt {
  readonly id: number;
  readonly why: string;
}

/** A program that is built, and the executable of each way. */
export interface Built extends Pruned {
  readonly programs: ReadonlyMap<string, string>;
  readonly unbuilt: readonly Unbuilt[];
}

/** An error of our translator, which names the function that it is in. */
const IN_FUNCTION = /^(?:.*failed: )?error: (in `[^`]*?\b(?:part|case)(\d+)\b.*)$/gm;

/** Reads for which cases our compiler failed to build a program. Throws the error if it names none. */
function readUnbuilt(error: unknown): Unbuilt[] {
  const found = new Map<number, string>();
  for (const [, why = '', id] of String(error).matchAll(IN_FUNCTION)) if (!found.has(Number(id))) found.set(Number(id), why);
  if (found.size === 0) throw error;
  return [...found].map(([id, why]) => ({ id, why }));
}

/** Prunes a program and builds it in some ways. rustc computes some constants only for a whole build, and refuses what is wrong with
 * those then. That goes too. */
export async function pruneAndBuild(builds: Builds, given: Program, unit: 'lines' | 'cases', ways: readonly string[]): Promise<Built> {
  let { program, byRustc, byRattle, messages } = await prune(builds, given, unit);
  const programs = new Map<string, string>();
  const unbuilt: Unbuilt[] = [];
  const goOn = async (left: Program): Promise<void> => {
    const again = await prune(builds, left, unit);
    ({ program } = again);
    byRustc += again.byRustc;
    byRattle += again.byRattle;
    messages = [...messages, ...again.messages];
    // What was built before has cases that are gone.
    programs.clear();
  };
  for (let isDone = false; !isDone && program.cases.length > 0; ) {
    isDone = true;
    for (const level of RUST_LEVELS.filter((one) => ways.includes(one))) {
      const built = await buildRust(builds, level);
      if (typeof built === 'string') {
        programs.set(level, built);
        continue;
      }
      const own = OWN_CRATES.find((name) => name === built.crate);
      if (own === undefined) throw new Error(`rustc refuses the official module that all cases use: ${built.refusals.placed[0]?.message}`);
      const blanked = unit === 'lines' ? takeOut(program, own, built.refusals) : dropRefused(program, own, built.refusals);
      if (blanked === undefined) throw new Error(`rustc fails to build ${own} and names no case of it: ${built.refusals.others.join('\n')}`);
      byRustc += blanked.lines;
      await goOn(blanked.program);
      isDone = false;
      break;
    }
    for (const level of RATTLE_LEVELS.filter((one) => isDone && ways.includes(one))) {
      try {
        programs.set(level, await buildRattle(builds, level));
      } catch (error) {
        const failed = readUnbuilt(error);
        unbuilt.push(...failed);
        await goOn(dropCases(program, new Set(failed.map(({ id }) => id))).program);
        isDone = false;
        break;
      }
    }
  }
  return { program, byRustc, byRattle, messages, programs, unbuilt };
}
