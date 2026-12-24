/* A random program of the official generator: its cases, the crates that they lie in, and how rustc has to spell them. */
import { closedRange, depthsOf, type LineRange } from '../blank.ts';
import type { Crate } from './compilers.ts';

/** The module that all cases use, which is a crate of its own. */
export const SUPPORT = 'support';

/** The crates with the lines of the generator, each after those that it uses. Only rustc compiles `foreign`, whose functions our own
 * programs call as they would call C. */
export const OWN_CRATES = ['foreign', 'library', 'app'] as const;
export type OwnCrate = (typeof OWN_CRATES)[number];

/** The two languages that a program is written in. */
export const LANGUAGES = ['rust', 'rattle'] as const;
export type Language = (typeof LANGUAGES)[number];

/** The root module of a crate in a language, from the folder of the program. */
export function rootOf(crate: string, language: Language): string {
  return `${language}/${crate}/root.${language === 'rust' ? 'rs' : 'rt'}`;
}

/** What the compilers are told of the crates of a random program. */
export const CRATES: readonly Crate[] = [SUPPORT, ...OWN_CRATES].map((name, index, all) => ({
  name, rust: rootOf(name, 'rust'), rattle: rootOf(name, 'rattle'), dependencies: all.slice(0, index), library: ['core', 'access', 'alloc', 'std'], edition: 2024, features: [], env: {}, debugAssertions: true, isForeign: name === 'foreign',
}));

/** One of the small programs that the generator writes: a module with items, one with the function that uses them, and at times one
 * between these with functions for `foreign`. */
export interface Case {
  readonly id: number;
  /** The modules, in the order of their lines, and the crate that each is in. The last has the function */
  readonly modules: readonly Module[];
}

/** One module of a case. */
export interface Module extends LineRange {
  readonly crate: OwnCrate;
}

/** The lines of all cases. A line keeps its number when it is blanked, and in every file. */
export interface Program {
  readonly lines: readonly string[];
  readonly cases: readonly Case[];
}

/** The first line of a module. */
const START = /^(pub )?mod (part|foreign|case)(\d+) \{/;

/** The line that a module of a case starts with, or nothing. */
export function startOf(line: string): { readonly crate: OwnCrate; readonly kind: string; readonly id: number } | undefined {
  const [, visible, kind, id] = START.exec(line) ?? [];
  if (kind === undefined) return undefined;
  // The items of a case are in either crate.
  const crate = kind === 'foreign' ? 'foreign' : kind === 'part' && visible !== undefined ? 'library' : 'app';
  return { crate, kind, id: Number(id) };
}

/** Reads what the generator wrote for a topic. */
export function readProgram(text: string): Program {
  const lines = text.trimEnd().split('\n');
  const starts = lines.flatMap((line, first) => {
    const start = startOf(line);
    return start === undefined ? [] : [{ ...start, first }];
  });
  if (starts[0]?.first !== 0) throw new Error('the text of the generator does not start with a case');
  const modules = starts.map(({ first, ...start }, index) => ({ ...start, first, last: (starts[index + 1]?.first ?? lines.length) - 1 }));
  const cases = [...Map.groupBy(modules, ({ id }) => id)].map(([id, own]): Case => {
    if (own.at(-1)?.kind !== 'case') throw new Error(`the case ${id} has no function`);
    return { id, modules: own.map(({ crate, first, last }) => ({ crate, first, last })) };
  });
  return { lines, cases };
}

/** An impl with a name, which only our language has. */
const NAMED_IMPL = /\bpub impl(<.+?>)? ([^{}]+?) for (\w+) as (\w+)(?= \{)/g;

/** Spells a line for rustc. After `// twin: ` the generator has the spelling for another compiler. A named impl becomes an impl of the
 * type with that name, which wraps the other one: `named.rt` says so. */
export function twinOf(line: string): string {
  const [, twin = line] = /\/\/ twin: (.*)$/.exec(line) ?? [];
  const typed = twin.replace(NAMED_IMPL, (_whole, generics: string | undefined, header: string, type: string, name: string) => `impl${generics ?? ''} ${header} for ${generics === undefined ? name : `${name}<${type}>`}`);
  return typed.replaceAll('#[keyed_by(Base)]', '');
}

/** What comes before the lines of the generator, so that these have the same numbers in all files. */
const HEADERS: Readonly<Record<Language, Readonly<Record<OwnCrate, string>>>> = {
  // rustc links only a crate that is named.
  rust: { foreign: '', library: 'extern crate foreign;', app: 'extern crate foreign; use library::*;' },
  rattle: { foreign: '', library: '#![dialect(Rust)]', app: '#![dialect(Rust)] use library::*;' },
};
const HEADER_LINES = 1;

/** The function `main`, which runs the case whose number it reads. The official interpreter gives a program no arguments. The compiler
 * can't know which function it calls, or the frame of `main` would be as large as those of all cases. */
function mainOf(ids: readonly number[]): string {
  const arms = ids.map((id) => `${id} => case${id}::run, `).join('');
  return `fn main() { let mut line = String::new(); std::io::stdin().read_line(&mut line).unwrap(); let run: fn() = match line.trim().parse::<u32>().unwrap() { ${arms}_ => panic!("there is no such case") }; std::hint::black_box(run)(); support::finish(); }\n`;
}

/** Writes a crate of the program in a language. */
export function crateText({ lines, cases }: Program, crate: OwnCrate, language: Language): string {
  const own = lines.map(() => '');
  for (const { first, last } of cases.flatMap(({ modules }) => modules).filter((module) => module.crate === crate)) {
    for (let at = first; at <= last; at += 1) own[at] = language === 'rust' ? twinOf(lines[at] ?? '') : (lines[at] ?? '');
  }
  return `${HEADERS[language][crate]}\n${own.join('\n')}\n${crate === 'app' ? mainOf(cases.map(({ id }) => id)) : ''}`;
}

/** Writes the official `support.rt` in a language. */
export function supportText(official: string, language: Language): string {
  return language === 'rattle' ? official : official.replace('#![dialect(Rust)]', '');
}

/** What is left of a program without some lines. */
export interface Blanked {
  readonly program: Program;
  /** How many lines with code are gone */
  readonly lines: number;
  /** The cases of which nothing is left */
  readonly cases: readonly number[];
}

/** Whether a line has code. */
const hasCode = (line: string | undefined): boolean => line !== undefined && line.trim() !== '';

/** The case that has a line of a file, and the module that has it. */
function placeOf({ cases }: Program, crate: OwnCrate, index: number): { readonly owner: Case; readonly range: Module } | undefined {
  for (const owner of cases) {
    const range = owner.modules.find((module) => module.crate === crate && module.first <= index && index <= module.last);
    if (range !== undefined) return { owner, range };
  }
  return undefined;
}

/** The case that has a line of a crate, which is given by its number in the file of that. */
export function ownerOf(program: Program, crate: OwnCrate, number: number): Case | undefined {
  return placeOf(program, crate, number - 1 - HEADER_LINES)?.owner;
}

/** Takes lines out of a crate, which are given by their numbers in its file. If one belongs to the brackets of a whole module, its case
 * goes. A line that is in no case stays. */
export function blankLines(program: Program, crate: OwnCrate, numbers: readonly number[]): Blanked {
  const lines = [...program.lines];
  const depths = depthsOf(lines);
  const gone = new Set<number>();
  for (const number of numbers) {
    const index = number - 1 - HEADER_LINES;
    const place = placeOf(program, crate, index);
    if (place === undefined) continue;
    const { owner, range } = place;
    const closed = closedRange(depths, index, { first: range.first + 1, last: range.last });
    if (closed === undefined) gone.add(owner.id);
    else lines.fill('', closed.first, closed.last + 1);
  }
  return without({ ...program, lines }, gone, program.lines);
}

/** Takes whole cases out of a program. */
export function dropCases(program: Program, ids: ReadonlySet<number>): Blanked {
  return without(program, ids, program.lines);
}

function without({ lines, cases }: Program, gone: ReadonlySet<number>, before: readonly string[]): Blanked {
  const left = [...lines];
  for (const { id, modules } of cases) if (gone.has(id)) for (const { first, last } of modules) left.fill('', first, last + 1);
  const count = before.filter((line, at) => hasCode(line) && !hasCode(left[at])).length;
  return { program: { lines: left, cases: cases.filter(({ id }) => !gone.has(id)) }, lines: count, cases: [...gone].toSorted((a, b) => a - b) };
}

/** The lines of a case. */
export function linesOfCase({ lines }: Program, { modules }: Case): string[] {
  return modules.flatMap(({ first, last }) => lines.slice(first, last + 1));
}

/** How many lines with code a program has. */
export function countLines({ lines }: Program): number {
  return lines.filter(hasCode).length;
}
