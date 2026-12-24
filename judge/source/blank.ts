/* Blanks the lines of a random program that a compiler refuses, until it accepts the rest. A line that opens a bracket goes with all
 * lines up to the one that closes it, so what is left has its brackets in pairs. */
import { isObject } from '../lib/json.ts';

/** Something that a compiler has against a source. */
export interface Refusal {
  /** The file, as the compiler was given it */
  readonly file: string;
  /** The line, from 1 */
  readonly line: number;
  readonly message: string;
}

/** What a compiler said. */
export interface Refusals {
  readonly placed: readonly Refusal[];
  /** Those that name no line of the sources that can be blanked */
  readonly others: readonly string[];
}

/** The numbers of the first and the last of some lines, from 0. */
export interface LineRange {
  readonly first: number;
  readonly last: number;
}

/** How deep in brackets a line starts and ends, and the least that it is in between. */
export interface Depths {
  readonly start: number;
  readonly least: number;
  readonly end: number;
}

/** What a scan passes over as a whole: comments, literals with their escapes, and lifetimes, which start like a `char`. */
const SKIPPED = /\/\/.*|\/\*[\s\S]*?\*\/|\bb?c?r(#*)"[\s\S]*?"\1|"(?:[^"\\]|\\[\s\S])*"|'(?:[^'\\\n]|\\(?:u\{[^}]*\}|x..|[\s\S]))'|'[A-Za-z_]\w*/g;

/** Replaces what isn't code with spaces, and keeps the line breaks. */
function withoutText(source: string): string {
  return source.replace(SKIPPED, (skipped) => skipped.replace(/[^\n]/g, ' '));
}

/** Finds how deep in brackets each line of a source is. */
export function depthsOf(lines: readonly string[]): Depths[] {
  let depth = 0;
  return withoutText(lines.join('\n')).split('\n').map((line) => {
    const start = depth;
    let least = depth;
    for (const letter of line) {
      if ('([{'.includes(letter)) depth += 1;
      else if (')]}'.includes(letter)) depth -= 1;
      least = Math.min(least, depth);
    }
    return { start, least, end: depth };
  });
}

/** Finds the fewest lines around one that open all brackets which they close, and close all that they open. */
export function closedRange(depths: readonly Depths[], line: number, within: LineRange): LineRange | undefined {
  // The least depth of the lines from `first` to the one that is asked for.
  let least = Number.POSITIVE_INFINITY;
  for (let first = line; first >= within.first; first -= 1) {
    const own = depths[first];
    if (own === undefined) return undefined;
    least = Math.min(least, own.least);
    if (least < own.start) continue;
    for (let last = line; last <= within.last; last += 1) {
      const next = depths[last];
      if (next === undefined || next.least < own.start) break;
      if (next.end === own.start) return { first, last };
    }
  }
  return undefined;
}

/** A place that rustc gives, and the use of a macro that led there. */
interface Span {
  readonly file: string;
  readonly line: number;
  readonly isPrimary: boolean;
  readonly expandedFrom: Span | undefined;
}

function readSpan(value: unknown): Span | undefined {
  if (!isObject(value)) return undefined;
  const { file_name: file, line_start: line, is_primary: isPrimary, expansion } = value;
  if (typeof file !== 'string' || typeof line !== 'number') return undefined;
  return { file, line, isPrimary: isPrimary === true, expandedFrom: isObject(expansion) ? readSpan(expansion['span']) : undefined };
}

/** The line of a file that a span comes from, through all macros. */
function lineIn(span: Span | undefined, file: string): number | undefined {
  for (let one = span; one !== undefined; one = one.expandedFrom) if (one.file === file) return one.line;
  return undefined;
}

/** All spans of a message and of the notes below it, with those that it is about first. */
function spansOf(message: Readonly<Record<string, unknown>>): Span[] {
  const { spans, children } = message;
  const own = Array.isArray(spans) ? spans.map(readSpan).filter((span) => span !== undefined) : [];
  const below = Array.isArray(children) ? children.filter(isObject).flatMap(spansOf) : [];
  return [...own.filter((span) => span.isPrimary), ...own.filter((span) => !span.isPrimary), ...below];
}

/** Reads what rustc says with `--error-format=json` about the crate whose root is this file. */
export function readRustc(output: string, file: string): Refusals {
  const placed: Refusal[] = [];
  const others: string[] = [];
  for (const text of output.split('\n').filter((line) => line.startsWith('{'))) {
    const message: unknown = JSON.parse(text);
    if (!isObject(message) || typeof message['level'] !== 'string' || !message['level'].startsWith('error')) continue;
    const said = String(message['message']);
    // It counts the others.
    if (said.startsWith('aborting due to ')) continue;
    const line = spansOf(message).map((span) => lineIn(span, file)).find((found) => found !== undefined);
    if (line === undefined) others.push(said);
    else placed.push({ file, line, message: said });
  }
  return { placed, others };
}

/** A place in what our compiler says. */
const PLACE = /^ *--> (.+):(\d+):\d+$/;

/** Reads what our compiler says about a crate whose root is this file. An error in a macro of another file has a note with the call. */
export function readRattle(output: string, file: string): Refusals {
  const placed: Refusal[] = [];
  const others: string[] = [];
  let message: string | undefined;
  let line: number | undefined;
  const finish = (): void => {
    if (message === undefined) return;
    if (line === undefined) others.push(message);
    else placed.push({ file, line, message });
    [message, line] = [undefined, undefined];
  };
  for (const text of output.split('\n')) {
    if (text.startsWith('error: ')) {
      finish();
      message = text.slice('error: '.length);
      continue;
    }
    const [, found, number] = PLACE.exec(text) ?? [];
    if (found === file && line === undefined) line = Number(number);
  }
  finish();
  return { placed, others };
}

/** Puts each statement and each brace of a block on a line of its own. This changes nothing for a compiler, unless the program asks for
 * the numbers of its lines. A line with a comment stays as it is. */
export function splitStatements(lines: readonly string[]): string[] {
  return lines.flatMap((line) => {
    if (line.includes('//')) return [line];
    const code = withoutText(line);
    const parts: string[] = [];
    let start = 0;
    for (let at = 0; at < code.length; at += 1) {
      const isEnd = (code[at] === ';' || code[at] === '{') && (code[at + 1] === ' ' || at + 1 === code.length);
      const isBeforeClose = code[at] === ' ' && code[at + 1] === '}';
      if (!isEnd && !isBeforeClose) continue;
      parts.push(line.slice(start, at + 1));
      start = at + 1;
    }
    return [...parts, line.slice(start)].filter((part) => part.trim() !== '');
  });
}
