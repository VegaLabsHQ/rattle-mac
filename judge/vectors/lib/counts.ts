/* Compares the executables that the official source has expectations for with those that this judge has programs of. */
import { join } from 'node:path';
import { isObject, readObject } from '../../lib/json.ts';
import type { Entry } from '../../lib/ledger.ts';
import { failure, type Outcome } from '../../lib/result.ts';
import { keepsFrames, type Way, WAYS } from '../../mir/lib/programs.ts';
import { ALIGNMENT } from './alignment.ts';
import { countExecutables, executableId, type OfficialTest } from './tests.ts';
import type { Programs } from './written.ts';

export const NOT_APPLICABLE_FILE = join(import.meta.dirname, '../not-applicable.json');

const FORMAT = 1;

/** The only reasons for which an executable may be left out: its test reads x86-64 instructions, or it tests objects or the linker with
 * something that has no MIR. */
const KINDS = ['x86-code', 'no-program'] as const;

/** Reads the executables that are left out, and why each is. */
export function readNotApplicable(file: string = NOT_APPLICABLE_FILE): ReadonlyMap<string, string> {
  const { format, ...kinds } = readObject(file);
  const other = Object.keys(kinds).find((kind) => !KINDS.some((it) => it === kind));
  if (format !== FORMAT || other !== undefined) throw new Error(`${file} may only have the format ${FORMAT} and ${KINDS.join(' and ')}`);
  const reasons = new Map<string, string>();
  for (const kind of KINDS) {
    const own = kinds[kind];
    if (!isObject(own)) throw new Error(`${file} has no list ${kind}`);
    for (const [id, reason] of Object.entries(own)) {
      if (typeof reason !== 'string' || reason.trim() === '') throw new Error(`${file} doesn't say why ${id} is left out`);
      if (reasons.has(id)) throw new Error(`${file} has ${id} twice`);
      reasons.set(id, reason);
    }
  }
  return reasons;
}

export const OPEN_FILE = join(import.meta.dirname, '../open-defects.json');

/** A defect that is still open, and in which ways it shows. */
export interface Open {
  readonly number: number;
  readonly ways: readonly Way[];
}

/** Reads the executables that show a defect which is still open in `judge/ledger/`. In those ways they would only fail again. */
export function readOpen(entries: readonly Entry[], file: string = OPEN_FILE): ReadonlyMap<string, Open> {
  const { format, defects } = readObject(file);
  if (format !== FORMAT || !isObject(defects)) throw new Error(`${file} doesn't have the format ${FORMAT}`);
  const open = new Map<string, Open>();
  for (const [number, own] of Object.entries(defects)) {
    const state = entries.find((entry) => String(entry.number) === number)?.defect.state;
    // Once it is closed, all of them have to be judged.
    if (state !== 'open') throw new Error(`${file} has programs for the defect ${number}, which isn't open`);
    const { ways: names, programs: ids } = isObject(own) ? own : {};
    if (!Array.isArray(ids) || ids.length === 0 || !Array.isArray(names)) throw new Error(`${file} has no programs for the defect ${number}, or no ways`);
    const ways = WAYS.filter((way) => names.includes(way));
    if (ways.length === 0 || ways.length !== names.length) throw new Error(`${file} has ways for the defect ${number} that aren't some of ${WAYS.join(', ')}`);
    for (const id of ids) {
      if (typeof id !== 'string' || open.has(id)) throw new Error(`${file} has ${id} twice, or it is no name`);
      open.set(id, { number: Number(number), ways });
    }
  }
  return open;
}

/** The programs that make ten million calls inside each other, each just before the one around it returns. They have room only if such a
 * call takes the place of its caller on the stack. The semantics allows that and doesn't promise it, and a build for development keeps
 * every frame on purpose (`dev` in `vrc/config/profile.json`), so that a crash report has all callers. */
export const NEED_TAIL_CALLS: ReadonlySet<string> = new Set(['codegen/optimizing/tests/leaving_runs/leaving']);

/** The ways in which an executable can be judged. */
export function waysFor(id: string, ways: readonly Way[], open: ReadonlyMap<string, Open>): Way[] {
  const shown = open.get(id)?.ways ?? [];
  return ways.filter((way) => !shown.includes(way) && !(NEED_TAIL_CALLS.has(id) && keepsFrames(way)));
}

/** Says whether each executable is either judged or left out, and nothing else is. */
export function checkCounts(tests: readonly OfficialTest[], programs: Programs, notApplicable: ReadonlyMap<string, string>, open: ReadonlyMap<string, Open>): Outcome {
  const official = new Set(tests.flatMap((test) => test.expected.map(({ name }) => executableId(test, name))));
  const judged = [...programs.keys()].filter((id) => id !== ALIGNMENT);
  const problems = [
    ...[...official].filter((id) => !programs.has(id) && !notApplicable.has(id)).map((id) => `${id} is neither judged nor left out`),
    ...judged.filter((id) => !official.has(id)).map((id) => `${id} is judged, but the official source has no such executable`),
    ...[...notApplicable.keys()].filter((id) => !official.has(id)).map((id) => `${id} is left out, but the official source has no such executable`),
    ...[...notApplicable.keys()].filter((id) => programs.has(id)).map((id) => `${id} is left out, but its test writes a program that can be judged`),
    ...[...open].filter(([id]) => !programs.has(id)).map(([id, { number }]) => `the defect ${number} is about ${id}, which has no program`),
    ...(programs.has(ALIGNMENT) ? [] : [`there is no program ${ALIGNMENT}`]),
  ];
  const counts = { official: countExecutables(tests), judged: judged.length, 'open defects': open.size, 'not applicable': notApplicable.size };
  for (const problem of problems) console.log(`problem: ${problem}`);
  const [first] = problems;
  return first === undefined ? { result: 'pass', counts } : { ...failure(`${problems.length} executables are wrong, the first: ${first}`), counts };
}
