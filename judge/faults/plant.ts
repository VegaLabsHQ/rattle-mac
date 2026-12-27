/* Chooses the faults that are planted into the translator and the runtime to see whether the judge finds them. Each changes one line.
 * usage: node judge/faults/plant.ts            writes list.json anew
 *        node judge/faults/plant.ts --places   only counts the places of each kind
 * It knows a few ways to write each kind of mistake, finds all places where the source has the right form, and takes 25 of each kind in an
 * order that depends only on the seed. A fault that doesn't compile is no fault, and neither is one of C that gives the same machine code.
 * It never runs what it has changed. */
import { spawnSync } from 'node:child_process';
import { copyFileSync, cpSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { inParallel } from '../../chain/lib/measure.ts';
import { sha256 } from '../../chain/lib/sha256.ts';
import { appleTools } from '../../pins/apple.ts';
import { readPins } from '../../pins/pins.ts';
import { isObject, readObject } from '../lib/json.ts';
import { REPOSITORY } from '../lib/steps.ts';

/** The kinds of mistakes. */
export const KINDS = ['comparison', 'extension', 'width', 'off-by-one', 'operands', 'offset', 'mask', 'order', 'c-struct', 'alignment', 'constant', 'error'] as const;
export type Kind = (typeof KINDS)[number];

/** A change of one line. */
export interface Edit {
  readonly file: string;
  /** Counted from 1 */
  readonly line: number;
  /** The whole line as it is, and with the fault */
  readonly before: string;
  readonly after: string;
}

/** A planted fault. */
export interface Fault extends Edit {
  /** Its kind and its number among those */
  readonly id: string;
  readonly kind: Kind;
}

/** How many faults there are of each kind. */
export const OF_EACH = 25;

/** The most of a kind that are in the runtime, if the translator has enough places. It is a tenth of the source, and has more than half of
 * the places, since each of its calls says the types of all its arguments. */
const MOST_IN_C = 8;

/** Another one gives other faults. */
const SEED = 1;

export const LIST: string = join(import.meta.dirname, 'list.json');

/** A way to make a mistake: what a line has, and what may take its place. */
interface Way {
  /** Whether it looks at code, or inside string literals, where the translator has its IR */
  readonly place: 'code' | 'text';
  /** The files that it is for. Without this, all */
  readonly files?: RegExp;
  readonly pattern: RegExp;
  readonly wrong: (...match: string[]) => readonly string[];
}

const RUST = /\.rs$/;
const C = /\.[ch]$/;
const FOR_C = /^translate\/src\/(c\/form|c\/export|c\/variadic|c|body\/foreign)\.rs$/;

/** Each of these takes the place of the other. */
function swapping(pairs: Readonly<Record<string, string>>): (match: string) => readonly string[] {
  const both = new Map(Object.entries(pairs).flatMap(([a, b]) => [[a, b], [b, a]] as const));
  return (match) => {
    const other = both.get(match);
    return other === undefined ? [] : [other];
  };
}

const NEGATED = swapping({ '==': '!=', '<': '>=', '>': '<=' });
const NEGATED_WORDS = swapping({ eq: 'ne', lt: 'ge', gt: 'le', ult: 'uge', ugt: 'ule', slt: 'sge', sgt: 'sle', olt: 'oge', ogt: 'ole' });
const EXTENDED = swapping({ sext: 'zext', signext: 'zeroext', ashr: 'lshr', sitofp: 'uitofp', fptosi: 'fptoui', sdiv: 'udiv', srem: 'urem', smin: 'umin', smax: 'umax' });

/** The weaker orders of LLVM, from the strongest down. An exchange that fails, and what only reads or writes, can't have all. */
const LLVM_ORDERS = ['acq_rel', 'acquire', 'release', 'monotonic'];
const WEAKER: Readonly<Record<string, readonly string[]>> = {
  Load: ['acquire', 'monotonic'],
  Store: ['release', 'monotonic'],
  Update: LLVM_ORDERS,
  Fence: LLVM_ORDERS,
  seq_cst: ['monotonic'],
  acquire: ['monotonic'],
  release: ['monotonic'],
  acq_rel: ['acquire', 'release', 'monotonic'],
  memory_order_acquire: ['memory_order_relaxed'],
  memory_order_release: ['memory_order_relaxed'],
  memory_order_acq_rel: ['memory_order_acquire', 'memory_order_release', 'memory_order_relaxed'],
};

/** Two numbers of half as many digits, which are what is left if either half is lost. */
function halves(digits: string, base: 10 | 16): readonly string[] {
  const value = BigInt(base === 16 ? `0x${digits}` : digits);
  const bits = [64n, 32n, 16n, 8n].find((width) => value >> (width / 2n) > 0n);
  if (bits === undefined) return [];
  const low = value & ((1n << (bits / 2n)) - 1n);
  return [low, value - low].filter((half) => half !== value).map((half) => (base === 16 ? `0x${half.toString(16)}` : String(half)));
}

/** All ways to make a mistake of each kind. */
const WAYS: Readonly<Record<Kind, readonly Way[]>> = {
  comparison: [
    { place: 'code', pattern: /(?<= )(==|!=|<|>|<=|>=)(?= )/g, wrong: NEGATED },
    { place: 'text', files: RUST, pattern: /(?<=[if]cmp )(\w+)\b/g, wrong: NEGATED_WORDS },
    { place: 'text', files: RUST, pattern: /^(eq|ne|lt|le|gt|ge|olt|ogt)$/gm, wrong: NEGATED_WORDS },
  ],
  extension: [
    { place: 'text', files: RUST, pattern: /\b(sext|zext|signext|zeroext|ashr|lshr|sitofp|uitofp|fptosi|fptoui|sdiv|udiv|srem|urem|smin|umin|smax|umax)\b/g, wrong: EXTENDED },
    { place: 'code', files: RUST, pattern: /\bif (is_)?signed\b/g, wrong: (all) => [all.replace('if ', 'if !')] },
    { place: 'code', files: RUST, pattern: /\b[\w.]+\.is_signed\(\)/g, wrong: (all) => [`!${all}`] },
    { place: 'code', files: C, pattern: /\b(u?)(int(?:8|16|32|64)_t)\b/g, wrong: (_, sign, rest) => [sign === '' ? `u${rest}` : `${rest}`] },
  ],
  width: [
    { place: 'text', files: RUST, pattern: /\bi(32|64)\b/g, wrong: swapping({ i32: 'i64' }) },
    { place: 'code', files: RUST, pattern: /\b(U32|U64|Binary32|Binary64)\b/g, wrong: swapping({ U32: 'U64', Binary32: 'Binary64' }) },
    { place: 'code', files: RUST, pattern: /(?<![\w.])(32|64)(?![\w.])/g, wrong: swapping({ 32: '64' }) },
    { place: 'code', files: C, pattern: /\b(u?int)(32|64)_t\b/g, wrong: (_, sign, width) => [`${sign}${width === '64' ? 32 : 64}_t`] },
    { place: 'code', files: C, pattern: /\b(size_t|long)\b/g, wrong: (all) => [all === 'long' ? 'int' : 'uint32_t'] },
  ],
  'off-by-one': [
    { place: 'code', pattern: /(?<= )(<=?|>=?)(?= )/g, wrong: swapping({ '<': '<=', '>': '>=' }) },
    { place: 'code', pattern: / [-+] 1(?![\w.])/g, wrong: () => [''] },
    { place: 'code', files: RUST, pattern: /\.\.=/g, wrong: () => ['..'] },
    { place: 'code', files: RUST, pattern: /(?<=[\w)])\.\.(?=[\w(])/g, wrong: () => ['..='] },
  ],
  operands: [
    { place: 'text', files: RUST, pattern: /\{(\w+)\}, \{(\w+)\}/g, wrong: (_, a, b) => [`{${b}}, {${a}}`] },
    { place: 'code', pattern: /(?<![\w.)\]>] ?[-/]? ?)\b(\w+) (-|\/|%|<<|>>|<|>) (\w+)\b(?![.([])/g, wrong: (_, a, how, b) => [`${b} ${how} ${a}`] },
    { place: 'code', pattern: /(?<=\w)\((&?\w+), (&?\w+)\)/g, wrong: (_, a, b) => [`(${b}, ${a})`] },
  ],
  offset: [
    { place: 'code', files: RUST, pattern: /(?<!\blet )(?<!\bmut )\b(?:\w+\.)*offset\b(?!\s*[:(=,|])/g, wrong: (all) => [`(${all} + 8)`] },
    { place: 'code', files: RUST, pattern: /(?<=\bmoved\([^()]*, )([^(),]+)(?=\))/g, wrong: (all) => [`${all} + 8`] },
    { place: 'code', files: RUST, pattern: /(?<=\boffsets?\[)\w+(?=\])/g, wrong: (all) => [all] },
    { place: 'text', files: RUST, pattern: /(?<=getelementptr [^\n]*, i64 )(\d+)$/gm, wrong: (all) => [String(Number(all) + 8)] },
    { place: 'code', files: C, pattern: /\((?:const )?(?:char|uint8_t|unsigned char) \*\)\w+ \+ [\w.]+/g, wrong: (all) => [`${all} + 8`] },
    { place: 'code', files: C, pattern: /\b(?:offsetof|sizeof)\([^()]*\)/g, wrong: (all) => [`(${all} + 8)`] },
    { place: 'code', files: C, pattern: /(?<=->\w*(?:len|size|offset|start|end)\b)(?! *=[^=])/g, wrong: () => [' + 8'] },
  ],
  mask: [
    { place: 'code', pattern: / & (?:0x[\da-fA-F_]+|\d+|!?\w+(?:\.\w+)*|~\w+|!?\([^()]*\)|~\([^()]*\))(?![\w.(\[&])/g, wrong: () => [''] },
    { place: 'text', files: RUST, pattern: /^and (\S+) (\{\w+\}), /gm, wrong: (_, type, value) => [`or ${type} ${value}, ${value} ; `] },
  ],
  order: [
    { place: 'code', files: RUST, pattern: /\border\([^()]*, Access::(\w+)\)/g, wrong: (_, access) => (WEAKER[access ?? ''] ?? []).map((order) => `"${order}"`) },
    { place: 'text', files: RUST, pattern: /^(seq_cst|acquire|release|acq_rel)$/gm, wrong: (all) => WEAKER[all] ?? [] },
    { place: 'code', files: C, pattern: /\bmemory_order_(acquire|release|acq_rel)\b/g, wrong: (all) => WEAKER[all] ?? [] },
  ],
  'c-struct': [
    { place: 'code', files: FOR_C, pattern: /\bForm::(Memory|Wide)\b/g, wrong: (all) => [all.endsWith('Wide') ? 'Form::Memory' : 'Form::Wide'] },
    { place: 'code', files: FOR_C, pattern: /\bForm::(Words|Pointers)\(/g, wrong: (all) => [all.includes('Words') ? 'Form::Pointers(' : 'Form::Words('] },
    { place: 'code', files: FOR_C, pattern: /\bForm::Floats\(format, count\)/g, wrong: () => ['Form::Words(count)', 'Form::Memory'] },
    { place: 'code', files: FOR_C, pattern: /\bForm::Words\((?:size|count)[^()]*(?:\(\d+\))?\)/g, wrong: () => ['Form::Memory', 'Form::Wide'] },
    { place: 'code', files: FOR_C, pattern: /\b(8|16|17|32)\b/g, wrong: (all) => [String(Number(all) - 1), String(Number(all) * 2)] },
    { place: 'text', files: FOR_C, pattern: /^ (signext|zeroext)$/gm, wrong: () => [''] },
    { place: 'text', files: FOR_C, pattern: /^(i1|i8|i64|i128|ptr|float|double)$/gm, wrong: (all) => [all === 'i128' ? '[2 x i64]' : all === 'i1' ? 'i8' : 'i32'] },
    { place: 'code', files: FOR_C, pattern: /\bcount > 1\b/g, wrong: () => ['count > 2'] },
  ],
  alignment: [
    { place: 'code', files: RUST, pattern: /\b(?:\w+(?:\(\w*\))?\??\.)+align\b(?!\s*[:=(])(?:\.max\(\d+\))?/g, wrong: () => ['1'] },
    { place: 'code', files: RUST, pattern: /\.max\((?:8|16)\)/g, wrong: () => [''] },
    { place: 'code', files: RUST, pattern: /(?<=\bscratch\([^()]*, )(?:8|16)(?=\))/g, wrong: () => ['1'] },
    { place: 'code', files: RUST, pattern: /(?<=\bround_up\([^()]*, )\w+(?=\))/g, wrong: () => ['1'] },
    { place: 'code', files: RUST, pattern: /(?<=next_multiple_of\()\w+(?=\))/g, wrong: () => ['1'] },
    // To promise less of a plain access is never wrong. So this is only of what reserves memory, and of what must happen at once.
    { place: 'text', files: RUST, pattern: /(?<=(?:alloca|global|constant|atomic|cmpxchg|byval|sret)[^\n]*\balign )(?:\d+|\{\w*\})/g, wrong: (all) => (all === '1' ? [] : ['1']) },
    { place: 'code', files: C, pattern: /(?<=_Alignas\()\d+(?=\))/g, wrong: () => ['1'] },
    { place: 'code', files: C, pattern: /\b(?:up|down)\((\w+), \w+\)/g, wrong: (_, value) => [value ?? ''] },
  ],
  constant: [
    { place: 'code', pattern: /(?<![\w.])0x([\da-fA-F_]{2,})(?=u8|u16|u32|u64|u128|usize|ul+\b|\b)/g, wrong: (_, digits) => halves((digits ?? '').replaceAll('_', ''), 16) },
    { place: 'code', pattern: /(?<![\w.#])(\d{2,})(?![\w.])/g, wrong: (all) => halves(all, 10) },
    { place: 'code', files: RUST, pattern: /\bu(64|32|16)::MAX\b/g, wrong: (all, width) => [`(${all} >> ${Number(width) / 2})`] },
    { place: 'code', files: RUST, pattern: /\bbits\b(?!\s*[:=(,|)]|\.)/g, wrong: (all) => [`(${all} & 0xffff_ffff)`] },
    { place: 'code', files: RUST, pattern: /\bas u128\b/g, wrong: () => ['as u32 as u128'] },
    { place: 'code', files: RUST, pattern: /\bas u64\b/g, wrong: () => ['as u32 as u64'] },
    { place: 'code', pattern: /\b1 << (\d{2})\b/g, wrong: (_, count) => [`1 << ${Math.floor(Number(count) / 2)}`] },
  ],
  error: [
    { place: 'code', files: RUST, pattern: /\?(?=;$)/gm, wrong: () => ['.unwrap_or_default()'] },
    { place: 'code', files: RUST, pattern: /\?(?=[,)])/g, wrong: () => ['.unwrap_or_default()'] },
    { place: 'code', files: RUST, pattern: /\bif (?!let\b)([^\n{]*)(?= \{\n\s*(?:return (?:refused|r\.bad|self\.meaningless|Err|None|Some\()|bad\())/g, wrong: (_, test) => [`if false && (${test})`] },
    { place: 'code', files: C, pattern: /\breturn (?:failure\(\)|-\w+|failed\([^;]*\)|error_of\([^;]*\));/g, wrong: () => ['return 0;'] },
  ],
};

/** Lines that keep a program from taking all memory or all threads of the computer. No fault goes there. */
const LIMITS = /MAX_(?:BYTES|THREADS|FRAME|OPENING_CODE|COPIES|NESTING|TYPE_DEPTH|ARGUMENT_DEPTH)|MOST_(?:HINTS|TAKEN|MISSED)|\bthreads\b|parallelism/;

/** Lines that only say what is wrong, or that stop a program that has gone wrong already. */
const TALK = /\b(?:refused|meaningless|bad|panic!|expect|unreachable!|assert\w*!|_Static_assert)\(/;

/** Files with nothing but such limits and tests. */
const LEFT_OUT = ['translate/src/memory.rs', 'translate/src/shared.rs', 'translate/src/tests.rs'];

/** The text of a source where only code is left, and where only string literals are. Everything else is blank, so places stay the same. */
export interface Masked {
  readonly code: string;
  readonly text: string;
}

const blank = (text: string): string => text.replaceAll(/[^\n]/g, ' ');
/** In code a string literal is still seen, but not what it has. */
const covered = (text: string): string => text.replaceAll(/[^\n]/g, '\u0001');
/** What is between two string literals, so that a pattern for a whole one can end there. */
const outside = (text: string): string => '\n'.repeat(text.length);

const COMMENT = /\/\/[^\n]*|\/\*[^]*?\*\//y;
const RAW = /b?r(#*)"([^]*?)"\1/y;
const STRING = /b?c?"((?:\\[^]|[^"\\])*)"/y;
const CHARACTER = /b?'(?:\\[^\n][^'\n]*|[^'\\\n])'/y;
const WORD = /\w+|[^]/y;
const TEST_MODULE = /#\[cfg\(test\)\]\nmod \w+ \{\n[^]*?\n\}/g;
const ATTRIBUTE = /^ *#!?\[[^\n]*\]$/gm;

/** Tells code, comments and string literals of Rust or C apart. */
export function mask(source: string): Masked {
  let [code, text, at] = ['', '', 0];
  const take = (pattern: RegExp): RegExpExecArray | null => {
    pattern.lastIndex = at;
    return pattern.exec(source);
  };
  while (at < source.length) {
    const comment = take(COMMENT);
    const literal = comment === null ? (take(RAW) ?? take(STRING)) : null;
    const other = comment ?? literal ?? take(CHARACTER);
    const all = (other ?? take(WORD))?.[0] ?? '';
    if (literal !== null) {
      const inside = literal[2] ?? literal[1] ?? '';
      const start = all.indexOf('"') + 1;
      const end = all.length - start - inside.length;
      code += `${blank(all.slice(0, start - 1))}"${covered(inside)}"${blank(all.slice(all.length - end + 1))}`;
      text += `${outside(all.slice(0, start))}${inside}${outside(all.slice(all.length - end))}`;
    } else {
      code += other === null ? all : comment === null ? covered(all) : blank(all);
      text += outside(all);
    }
    at += all.length;
  }
  for (const { index, 0: { length } } of source.matchAll(TEST_MODULE)) {
    code = code.slice(0, index) + blank(source.slice(index, index + length)) + code.slice(index + length);
    text = text.slice(0, index) + outside(source.slice(index, index + length)) + text.slice(index + length);
  }
  code = code.replaceAll(ATTRIBUTE, blank);
  return { code, text };
}

/** Finds all places in a file where a mistake of this kind can be made. */
export function findPlaces(file: string, source: string, kind: Kind): Edit[] {
  const masked = mask(source);
  const lines = source.split('\n');
  const starts = lines.reduce<number[]>((all, line) => [...all, (all.at(-1) ?? 0) + line.length + 1], [0]);
  const edits = new Map<string, Edit>();
  for (const { place, files, pattern, wrong } of WAYS[kind]) {
    if (files?.test(file) === false) continue;
    for (const match of masked[place].matchAll(new RegExp(pattern, `${pattern.flags}d`))) {
      const { index, 0: found, indices = [] } = match;
      const number = starts.findLastIndex((start) => start <= index);
      const [before = '', column] = [lines[number], index - (starts[number] ?? 0)];
      // The code around decides, not what is in a comment beside it.
      const own = masked.code.slice(starts[number], (starts[number + 1] ?? 0) - 1);
      if (found.includes('\n') || LIMITS.test(own) || TALK.test(own)) continue;
      // In code the literals are covered, so what is there comes from the source.
      for (const other of wrong(...indices.map((range) => (range === undefined ? '' : source.slice(...range))))) {
        const after = before.slice(0, column) + other + before.slice(column + found.length);
        if (after !== before) edits.set(`${number} ${after}`, { file, line: number + 1, before, after });
      }
    }
  }
  return [...edits.values()];
}

/** The files that get faults. */
export function sourceFiles(repository: string = REPOSITORY): string[] {
  const rust = readdirSync(join(repository, 'translate/src'), { recursive: true, encoding: 'utf8' }).filter((file) => RUST.test(file)).map((file) => `translate/src/${file}`);
  const c = readdirSync(join(repository, 'runtime')).filter((file) => C.test(file)).map((file) => `runtime/${file}`);
  return [...rust, ...c].filter((file) => !LEFT_OUT.includes(file)).toSorted();
}

/** Gives all places of a kind, in the order in which they are tried. It depends on nothing but the seed and the edit itself. */
export function placesOf(kind: Kind, sources: ReadonlyMap<string, string>, seed: number = SEED): Edit[] {
  const all = [...sources].flatMap(([file, source]) => findPlaces(file, source, kind));
  const rank = (edit: Edit): string => sha256(JSON.stringify([seed, kind, edit]));
  return all.map((edit) => ({ edit, rank: rank(edit) })).toSorted((a, b) => (a.rank < b.rank ? -1 : 1)).map(({ edit }) => edit);
}

/** Gives a source with an edit. Throws if it isn't the source that the edit is for. */
export function withEdit(source: string, { file, line, before, after }: Edit): string {
  const lines = source.split('\n');
  if (lines[line - 1] !== before) throw new Error(`${file}:${line} isn't the line that a fault was chosen for. Run: node judge/faults/plant.ts`);
  lines[line - 1] = after;
  return lines.join('\n');
}

/** Reads the chosen faults, in the order in which they are planted: one of each kind, and then the next ones. */
export function readFaults(file: string = LIST): Fault[] {
  const { faults } = readObject(file);
  if (!Array.isArray(faults)) throw new Error(`${file} has no list of faults`);
  return faults.map((fault) => {
    const kind = isObject(fault) ? KINDS.find((one) => one === fault['kind']) : undefined;
    if (!isObject(fault) || kind === undefined) throw new Error(`${file} has a fault of no kind`);
    const { id, file: own, line, before, after } = fault;
    if (typeof id !== 'string' || typeof own !== 'string' || typeof line !== 'number' || typeof before !== 'string' || typeof after !== 'string') throw new Error(`${file} has a fault that lacks something: ${JSON.stringify(fault)}`);
    return { id, kind, file: own, line, before, after };
  });
}

/** How many faults are compiled at once. Each has a copy of the translator. */
const JOBS = 5;

/** How long the translator may take to compile, in milliseconds. It needs a tenth of it. */
const MOST_COMPILING = 300_000;

/** What a kind may have on one line. There are few memory orders, and each lower one is a fault of its own. */
const mayShareLine = (kind: Kind): boolean => kind === 'order' || kind === 'c-struct';

/** Compiles faults in copies of the sources, and never runs them. */
class Compiler {
  readonly #work = mkdtempSync(join(tmpdir(), 'vega-faults-'));
  readonly #clean = new Map<string, Buffer>();
  readonly #sources: ReadonlyMap<string, string>;

  constructor(sources: ReadonlyMap<string, string>) {
    this.#sources = sources;
    for (let copy = 0; copy < JOBS; copy += 1) {
      const folder = this.#copy(copy);
      mkdirSync(folder);
      for (const entry of ['translate', 'runtime', 'vrc', 'antt-link', 'Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml']) {
        const from = join(REPOSITORY, entry);
        cpSync(from, join(folder, entry), { recursive: true, force: true, filter: (path) => !/\/(?:target|build|node_modules)$/.test(path) });
      }
    }
  }

  #copy(number: number): string {
    return join(this.#work, String(number));
  }

  #object(folder: string, file: string): Buffer | undefined {
    const { clang, sdk } = appleTools();
    const out = join(folder, 'fault.o');
    const { status } = spawnSync(clang, ['-isysroot', sdk, `-mmacosx-version-min=${readPins().tools.minimumMacos}`, '-ffp-contract=off', '-O2', '-Wall', '-Wextra', '-Werror', '-c', join(folder, file), '-o', out]);
    return status === 0 ? readFileSync(out) : undefined;
  }

  /** Whether a fault compiles, and gives other machine code if it is in C. */
  isFault(edit: Edit, copy: number): boolean {
    const [folder, right] = [this.#copy(copy), this.#sources.get(edit.file) ?? ''];
    const path = join(folder, edit.file);
    writeFileSync(path, withEdit(right, edit));
    try {
      if (RUST.test(edit.file)) {
        const options = { cwd: folder, timeout: MOST_COMPILING, env: { ...process.env, CARGO_TARGET_DIR: join(folder, 'target') } };
        // Only the second one finds a constant that can't be computed.
        return ['check', 'build'].every((how) => spawnSync('cargo', [how, '--quiet', '--offline', '--locked', '--package', 'translate'], options).status === 0);
      }
      // All of the runtime has the declarations of a header.
      const files = edit.file.endsWith('.h') ? [...this.#sources.keys()].filter((file) => file.endsWith('.c')) : [edit.file];
      let differs = false;
      for (const file of files) {
        const own = this.#object(folder, file);
        if (own === undefined) return false;
        writeFileSync(path, right);
        const clean = this.#clean.get(file) ?? this.#object(folder, file);
        writeFileSync(path, withEdit(right, edit));
        if (clean === undefined) throw new Error(`${file} doesn't compile without a fault`);
        this.#clean.set(file, clean);
        differs ||= !own.equals(clean);
      }
      return differs;
    } finally {
      writeFileSync(path, right);
    }
  }

  end(): void {
    rmSync(this.#work, { recursive: true, force: true });
  }
}

/** Takes the first faults of a kind that compile. Those in the runtime that are too many come only if there are no others. */
async function choose(kind: Kind, places: readonly Edit[], compiler: Compiler): Promise<{ readonly faults: Fault[]; readonly tried: number }> {
  const faults: Edit[] = [];
  const spare: Edit[] = [];
  let tried = 0;
  while (faults.length < OF_EACH && tried < places.length) {
    const some = places.slice(tried, tried + JOBS);
    tried += some.length;
    const good = await inParallel([...some.entries()], JOBS, async ([copy, edit]) => compiler.isFault(edit, copy));
    for (const edit of some.filter((_, index) => good[index])) {
      if (!mayShareLine(kind) && [...faults, ...spare].some(({ file, line }) => file === edit.file && line === edit.line)) continue;
      const isTooMany = C.test(edit.file) && faults.filter(({ file }) => C.test(file)).length >= MOST_IN_C;
      (isTooMany ? spare : faults).push(edit);
    }
  }
  const chosen = [...faults, ...spare].slice(0, OF_EACH);
  return { faults: chosen.map((edit, index) => ({ id: `${kind}-${String(index + 1).padStart(2, '0')}`, kind, ...edit })), tried };
}

async function main(): Promise<void> {
  const { values } = parseArgs({ options: { places: { type: 'boolean', default: false } } });
  const sources = new Map(sourceFiles().map((file) => [file, readFileSync(join(REPOSITORY, file), 'utf8')]));
  const places = new Map(KINDS.map((kind) => [kind, placesOf(kind, sources)]));
  for (const [kind, all] of places) console.log(`${kind.padEnd(11)} ${String(all.length).padStart(5)} places, of which ${all.filter(({ file }) => C.test(file)).length} are in C`);
  if (values.places) return;
  const compiler = new Compiler(sources);
  try {
    const chosen: Fault[] = [];
    for (const [kind, all] of places) {
      const { faults, tried } = await choose(kind, all, compiler);
      console.log(`${kind.padEnd(11)} ${faults.length} faults, after ${tried} places`);
      if (faults.length < OF_EACH) throw new Error(`there are only ${faults.length} faults of the kind ${kind}`);
      chosen.push(...faults);
    }
    const numberOf = ({ id }: Fault): number => Number(id.slice(-2));
    const ordered = chosen.toSorted((a, b) => numberOf(a) - numberOf(b) || KINDS.indexOf(a.kind) - KINDS.indexOf(b.kind));
    writeFileSync(`${LIST}.partial`, `{\n  "seed": ${SEED},\n  "faults": [\n${ordered.map((fault) => `    ${JSON.stringify(fault)}`).join(',\n')}\n  ]\n}\n`);
    copyFileSync(`${LIST}.partial`, LIST);
    rmSync(`${LIST}.partial`);
  } finally {
    compiler.end();
  }
}

if (import.meta.main) await main();
