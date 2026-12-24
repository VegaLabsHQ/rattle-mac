/* Puts what came of many programs together: the entry of each difference, tables, and the result. */
import { classify, classifyAlone, digestOf, type Entry, type Reduced, UNSETTLED } from '../classify.ts';
import type { Outcome } from '../../lib/result.ts';
import type { DialectVerdict, OfficialPrograms } from './dialect.ts';
import { TOPICS, type Topic, type Verdict } from './judge.ts';

/** The start of each line that tells of a problem. */
export const PROBLEM = 'problem: ';

/** What the official compiler says of a mistake of its own, and not of one in the program. */
const OWN_MISTAKE = /compiler bug|internal error/;

/** How many of the messages that lines are refused with are shown. */
const SHOWN_MESSAGES = 15;

/** How many of the hunks of an official program are shown. */
const SHOWN_HUNKS = 6;

const percent = (part: number, whole: number): string => `${((100 * part) / Math.max(whole, 1)).toFixed(1)}%`;

const sum = (numbers: readonly number[]): number => numbers.reduce((total, one) => total + one, 0);

/** Writes rows below their heads, with columns that are as wide as they have to be. */
export function tableOf(heads: readonly string[], rows: readonly (readonly string[])[]): string[] {
  const widths = heads.map((head, column) => Math.max(head.length, ...rows.map((row) => row[column]?.length ?? 0)));
  return [heads, ...rows].map((row) => row.map((cell, column) => (column === 0 ? cell.padEnd(widths[column] ?? 0) : cell.padStart(widths[column] ?? 0))).join('  ').trimEnd());
}

/** Counts how often each text is there, the most frequent first. */
function countEach(texts: readonly string[]): [string, number][] {
  const counts = new Map<string, number>();
  for (const text of texts) counts.set(text, (counts.get(text) ?? 0) + 1);
  return [...counts].toSorted((a, b) => b[1] - a[1]);
}

/** Some lines below a title. */
function show(title: string, lines: readonly string[]): string[] {
  return [`  ${title}:`, ...lines.map((line) => `    ${line}`)];
}

/** Tells of all programs, line by line, and gives the result. It passes if each difference is one that is known. */
export function summarize(verdicts: readonly Verdict[], reducedOf: (difference: Verdict['differences'][number]) => Reduced, entries: readonly Entry[]): { readonly lines: string[]; readonly outcome: Outcome } {
  const lines: string[] = [];
  const problems: string[] = [];
  const known = new Map<Verdict, Set<string>[]>();
  for (const verdict of verdicts) {
    for (const { id, why, source } of verdict.unbuilt) {
      problems.push(`${verdict.topic} ${verdict.seed}, case ${id}: our compiler accepts it and can't build it`);
      lines.push(`${PROBLEM}${problems.at(-1)}: ${why}`, ...source.split('\n').filter((line) => line.trim() !== '').map((line) => `    ${line}`));
    }
    for (const message of new Set(verdict.messages.filter((one) => OWN_MISTAKE.test(one)))) {
      problems.push(`${verdict.topic} ${verdict.seed}: our compiler says "${message}"`);
      lines.push(`${PROBLEM}${problems.at(-1)}`);
    }
    // The entries of each case that differs.
    const ofCase = new Map<number, Set<string>>();
    for (const difference of verdict.differences) {
      const reduced = reducedOf(difference);
      const entry = classifyAlone(reduced, entries) ?? classify(reduced, entries);
      const names = ofCase.get(difference.id) ?? new Set<string>();
      ofCase.set(difference.id, names.add(entry?.id ?? 'unknown'));
      if (entry !== undefined) continue;
      const { id } = difference;
      const { group, hunk, source } = reduced;
      problems.push(`${verdict.topic} ${verdict.seed}, case ${id}: ${group}`);
      lines.push(`${PROBLEM}${problems.at(-1)}`, ...show('source', source.split('\n')), ...show('expected', hunk.expected), ...show('actual', hunk.actual));
    }
    known.set(verdict, [...ofCase.values()]);
  }

  const rowOf = (name: string, own: readonly Verdict[]): string[] => {
    const total = (field: 'cases' | 'compared' | 'interpreted' | 'panicked' | 'stopped' | 'lines' | 'byRustc' | 'byRattle'): number => sum(own.map((verdict) => verdict[field]));
    const names = countEach(own.flatMap((verdict) => (known.get(verdict) ?? []).flatMap((ids) => [...ids])));
    const differing = sum(own.map((verdict) => known.get(verdict)?.length ?? 0));
    return [name, String(own.length), String(total('cases')), String(total('compared')), String(total('interpreted')), String(total('panicked')), String(total('stopped')), percent(total('byRustc'), total('lines')), percent(total('byRattle'), total('lines')), String(differing), names.map(([id, count]) => `${id} ${count}`).join(', ')];
  };
  const ofTopic = Map.groupBy(verdicts, ({ topic }) => topic);
  const present = TOPICS.filter((topic: Topic) => ofTopic.has(topic));
  const rows = [...present.map((topic) => rowOf(topic, ofTopic.get(topic) ?? [])), rowOf('all', verdicts)];
  lines.push(...tableOf(['topic', 'programs', 'cases', 'compared', 'interpreted', 'panics', 'stopped', 'rustc refuses', 'only we refuse', 'differ', 'why'], rows.map((row) => [...row.slice(0, -1), ''])));
  for (const row of rows) if (row.at(-1) !== '') lines.push(`${row[0]}: ${row.at(-1)}`);

  const messages = countEach(verdicts.flatMap((verdict) => verdict.messages.map((message) => message.replace(/`[^`]*`/g, '`..`'))));
  if (messages.length > 0) lines.push('what only our compiler refuses:', ...messages.slice(0, SHOWN_MESSAGES).map(([message, count]) => `  ${count} ${message}`));
  if (messages.length > SHOWN_MESSAGES) lines.push(`  and ${messages.length - SHOWN_MESSAGES} other messages`);

  const counts = { programs: verdicts.length, cases: sum(verdicts.map(({ cases }) => cases)), compared: sum(verdicts.map(({ compared }) => compared)), differences: sum(verdicts.map(({ differences }) => differences.length)), unknown: problems.length };
  const [first] = problems;
  return { lines, outcome: first === undefined ? { result: 'pass', counts } : { result: 'fail', reason: `${problems.length} differences or refusals are not known, the first in ${first}`, counts } };
}

/** Tells of the official programs, line by line, and gives the result. It passes if each difference is one that the entries with the
 * program tell of, and if each of those is still there. */
export function summarizeOfficial({ leftOut }: OfficialPrograms, verdicts: readonly DialectVerdict[], entries: readonly Entry[]): { readonly lines: string[]; readonly outcome: Outcome } {
  const lines: string[] = [];
  const problems: string[] = [];
  // One program may show several.
  const entriesOf = (label: string): Entry[] => entries.filter(({ programs }) => label in programs);
  const names: string[] = [];
  for (const verdict of verdicts) {
    const own = entriesOf(verdict.label);
    const isUnsettled = own.some(({ programs }) => programs[verdict.label] === UNSETTLED);
    if (verdict.result !== 'different') {
      if (!isUnsettled || verdict.result === 'refused') problems.push(...own.map(({ id }) => `${verdict.label} is an example of ${id}, and it is ${verdict.result}`));
      continue;
    }
    const { group, between, hunks } = verdict.difference;
    const digest = digestOf(verdict.difference);
    const isOfOthers = group !== 'ours' && group !== 'undefined';
    const isKnown = isUnsettled ? isOfOthers : own.length > 0 && own.every((entry) => entry.group === group && entry.programs[verdict.label] === digest);
    names.push(...(isKnown ? own.map(({ id }) => id) : ['unknown']));
    if (isKnown) continue;
    problems.push(`${verdict.label}: ${group} with the digest ${digest}`);
    lines.push(`${PROBLEM}${problems.at(-1)}, ${between[0]} => ${between[1]}`, ...hunks.slice(0, SHOWN_HUNKS).flatMap(({ expected, actual }) => [...expected.map((line) => `    - ${line}`), ...actual.map((line) => `    + ${line}`)]));
    for (const [way, said] of Object.entries(verdict.errors)) if (said !== '') lines.push(...show(`errors of ${way}`, said.split('\n')));
  }
  const gone = entries.flatMap(({ id, programs }) => Object.keys(programs).filter((label) => !verdicts.some((verdict) => verdict.label === label)).map((label) => `${label} is an example of ${id}, and there is no such program`));
  problems.push(...gone);
  // What is wrong after the point where it was stopped isn't seen.
  const stopped = verdicts.flatMap((verdict) => (verdict.result === 'same' && verdict.isStopped ? [verdict.label] : []));
  const count = (result: DialectVerdict['result']): number => verdicts.filter((verdict) => verdict.result === result).length;
  const counts = { programs: verdicts.length, refused: count('refused'), same: count('same'), different: count('different'), stopped: stopped.length, unknown: problems.length };
  lines.push(`${counts.programs} official programs: rustc refuses ${counts.refused}, ${counts.same} do the same, ${counts.different} differ`, ...countEach(names).map(([id, times]) => `  ${times} ${id}`));
  lines.push(...stopped.map((label) => `not compared to its end, since it has too much of something: ${label}`));
  for (const [label, reason] of Object.entries(leftOut)) lines.push(`not run: ${label}, since ${reason}`);
  const why = countEach(verdicts.flatMap((verdict) => (verdict.result === 'refused' ? [verdict.why.replace(/`[^`]*`/g, '`..`')] : [])));
  lines.push('what rustc refuses first in the others:', ...why.slice(0, SHOWN_MESSAGES).map(([message, times]) => `  ${times} ${message}`));
  const [first] = problems;
  return { lines, outcome: first === undefined ? { result: 'pass', counts } : { result: 'fail', reason: `${problems.length} problems, the first: ${first}`, counts } };
}
