/* Checks which instructions the atomic operations of a program became. An order that is missing there is too rare to show in a run. */
import { capture } from './lib/programs.ts';

/** One instruction: its name and its operands. */
export interface Instruction {
  readonly name: string;
  readonly operands: string;
}

/** The instructions of a program by the symbols of their functions. Equal functions may be one, with several symbols. */
export type Disassembly = ReadonlyMap<string, readonly Instruction[]>;

const ZERO = /^[wx]zr$/;

/** What each operation of `src/atomics.rs` has to become, without the letter for its width. */
const EXPECTED: Readonly<Record<string, Readonly<Record<string, readonly string[]>>>> = {
  acqrel: { load: ['ldapr', 'ldapur', 'ldar'], store: ['stlr', 'stlur'], swap: ['swpal'], exchange: ['casal'], add: ['ldaddal'] },
  // A `SeqCst` load may not come before an earlier `SeqCst` store. `LDAPR` may.
  seqcst: { load: ['ldar'], store: ['stlr'], swap: ['swpal'], exchange: ['casal'], add: ['ldaddal'] },
};

const LETTERS: Readonly<Record<string, string>> = { u8: 'b', u16: 'h', u32: '', u64: '' };

/** The updates of the ARM processors that have them: an operation, which halves of the order it has, and a width. */
const UPDATE = /^(cas|casp|swp|ld(?:add|clr|set|eor|smax|smin|umax|umin)|st(?:add|clr|set|eor|smax|smin|umax|umin))(a?l?)([bh]?)$/;
/** Loads and stores in pairs that try until nothing came between. No processor that we build for needs them. */
const EXCLUSIVE = /^(ld|st)a?l?x[rp][bh]?$/;

/** Reads the output of `otool -tV`, and the addresses of all symbols from `nm`. */
export function readDisassembly(code: string, symbols: string): Disassembly {
  const names = new Map<string, string[]>();
  for (const [, address = '', name = ''] of symbols.matchAll(/^([0-9a-f]+) [tT] (.*)$/gm)) names.set(address, [...(names.get(address) ?? []), name]);
  const functions = new Map<string, Instruction[]>();
  let own: Instruction[] = [];
  for (const [, address = '', name = '', operands = ''] of code.matchAll(/^([0-9a-f]{16})\t(\S+)(?:\t(.*))?$/gm)) {
    const here = names.get(address);
    if (here !== undefined) {
      own = [];
      for (const symbol of here) functions.set(symbol, own);
    }
    own.push({ name, operands });
  }
  return functions;
}

export async function disassemble(program: string): Promise<Disassembly> {
  return readDisassembly(await capture('/usr/bin/xcrun', ['otool', '-tV', program]), await capture('/usr/bin/xcrun', ['nm', program]));
}

/** The register that an update puts what it found into: the second one, but for `CAS`, which has it in the first. */
function foundIn(name: string, operands: string): string {
  const [first = '', second = ''] = operands.split(', ');
  return name.startsWith('cas') ? first : second;
}

/** What is wrong with an instruction, if it is an atomic update. Any program of ours may be checked by this. */
export function updateProblem({ name, operands }: Instruction): string | undefined {
  if (EXCLUSIVE.test(name)) return `${name} is no instruction that we know the order of`;
  const [, operation = '', halves] = UPDATE.exec(name) ?? [];
  if (halves === undefined) return undefined;
  if (operation.startsWith('st')) return `${name} drops what it finds, and so orders nothing after it`;
  if (halves !== 'al') return `${name} doesn't both acquire and release`;
  // The architecture says so: with that register, the instruction doesn't acquire.
  if (ZERO.test(foundIn(name, operands))) return `${name} ${operands} drops what it finds, and so orders nothing after it`;
  return undefined;
}

/** Whether an instruction can only be part of an atomic operation, or a fence. */
function isOrdering({ name }: Instruction): boolean {
  return UPDATE.test(name) || EXCLUSIVE.test(name) || /^(ldar|ldapu?r|stlu?r)[bh]?$/.test(name) || name === 'dmb';
}

/** Whether an instruction reads or writes the word that a function was given in its first register. */
function touchesWord({ operands }: Instruction): boolean {
  return /\[x0\b/.test(operands);
}

/** Checks the program of `src/atomics.rs`, which has a function for each operation. Gives what is wrong. */
export function checkOperations(functions: Disassembly): { readonly checked: number; readonly problems: string[] } {
  const problems: string[] = [];
  let checked = 0;
  const find = (path: string): readonly Instruction[] => {
    const found = [...functions].filter(([symbol]) => symbol.endsWith(`.atomics::${path}`));
    if (found.length !== 1) problems.push(`the program has ${found.length} functions ${path}, and not one`);
    checked++;
    return found[0]?.[1] ?? [];
  };
  for (const [order, operations] of Object.entries(EXPECTED)) {
    for (const [width, letter] of Object.entries(LETTERS)) {
      for (const [name, expected] of [...Object.entries(operations), ...['swap', 'exchange', 'add'].map((it) => [`unused_${it}`, operations[it] ?? []] as const)]) {
        const path = `${width}::${order}::${name}`;
        const own = find(path).filter((it) => touchesWord(it) || isOrdering(it));
        const [only, ...rest] = own;
        const wrong = only === undefined || rest.length > 0 || !expected.some((it) => only.name === `${it}${letter}`) ? `is ${own.map((it) => it.name).join(', ') || 'nothing'}, and not ${expected.join(' or ')}` : updateProblem(only);
        if (wrong !== undefined) problems.push(`${path}: ${wrong}`);
      }
    }
  }
  // The library makes a fence by an update of a word of its own, which orders all before it with all after it, as `DMB ISH` does.
  const fenced = find('fenced').filter(isOrdering);
  const [store, fence, load] = fenced;
  const isFence = fence !== undefined && (fence.name === 'dmb' ? fence.operands === 'ish' : fence.name === 'swpal' && updateProblem(fence) === undefined);
  if (fenced.length !== 3 || store?.name !== 'stlr' || !isFence || !['ldapr', 'ldar'].includes(load?.name ?? '')) problems.push(`fenced: ${fenced.map((it) => it.name).join(', ') || 'nothing'} is no store, fence and load`);
  return { checked, problems };
}

/** Checks every update of a whole program, which has the library too. The functions of C in it are clang's, and have what C asks for. */
export function checkUpdates(functions: Disassembly): { readonly checked: number; readonly problems: string[] } {
  const problems = new Set<string>();
  let checked = 0;
  for (const [symbol, own] of functions) {
    // A name of ours has the hash of its function in front.
    if (!/^"?_[0-9a-f]{16}\./.test(symbol)) continue;
    for (const instruction of own) {
      if (UPDATE.test(instruction.name) || EXCLUSIVE.test(instruction.name)) checked++;
      const problem = updateProblem(instruction);
      if (problem !== undefined) problems.add(`${symbol}: ${problem}`);
    }
  }
  return { checked, problems: [...problems] };
}
