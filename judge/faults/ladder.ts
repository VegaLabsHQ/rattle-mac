/* What a planted fault has to get past: the items of the tier `change`, the cheap ones first. */
import { join } from 'node:path';
import { type Item, isInput, readItems, type Tier } from '../lib/items.ts';
import { REPOSITORY } from '../lib/steps.ts';

/** One thing that may find a fault. */
export interface Rung {
  readonly name: string;
  readonly command: readonly string[];
  /** The files and folders that it depends on, as an item has them. A fault elsewhere can't change what it does */
  readonly inputs: readonly string[];
  /** Whether it reads the reports that macOS writes of a crash. All others are spared the time that those take */
  readonly readsCrashReports: boolean;
  /** Whether the same input always gives the same result. If not, what it finds has to be gone without the fault */
  readonly isCertain: boolean;
}

/** The tests of the translator and those that only compute. The others start threads or programs, or have limits of time. */
const CERTAIN = new Set(['ops', 'mir', 'csig', 'vectors', 'ub']);

/** Those of the items `crash`, `mac` and `vrc`. */
const READ_CRASH_REPORTS = new Set(['crash', 'mac', 'vrc']);

/** Tests of the runtime in the build that a release has. */
const PLAIN = ['--test-name-pattern=^plain$', '--test-name-pattern=^names$'];

/** The items with fewer cases, each with what follows its command. A fault that they find costs a minute, and not an hour. */
const FEWER: readonly (readonly [string, readonly string[]])[] = [
  ['ops', ['--tier', 'quick']],
  ['mir', ['--seeds', '1..200']],
  ['csig', ['--count', '200']],
  ['ub', ['--programs', '200']],
  ['vectors', ['--programs', 'vectors']],
  ['threads', ['atomics']],
];

/** The items as the tier `change` has them, from the cheapest to the dearest. The two at the end build and run the most. */
const WHOLE = ['enter', 'kernels', 'mac', 'crash', 'ios', 'ub', 'csig', 'ops', 'vrc', 'source', 'vectors', 'threads', 'ir-spelling', 'mir', 'patched', 'byte-test', 'suite'];

/** The items of the tier that aren't here, each with the reason. */
export const LEFT_OUT: Readonly<Record<string, string>> = {
  units: 'Its tests of the translator, of `vrc` and of the runtime are rungs of their own. Those of the scripts compare the text of the source with that of faults that the judge plants itself, so they would find a line that has changed, and not what is wrong with it.',
  format: 'It finds how a line is written, and not what it does.',
  english: 'It only reads words.',
  rules: 'It compares files with where they are from. What it knows of the IR is a test of the translator too.',
  'llvm-known': 'It has neither the translator nor the runtime.',
  proof: 'It takes 11 GB and an hour. A fault that only it finds counts as one that is not found.',
};

/** Gives all rungs, from the bottom up. */
export function ladder(repository: string = REPOSITORY): Rung[] {
  const items = new Map(readItems(repository).map((item) => [item.id, item]));
  const itemOf = (id: string): Item => {
    const item = items.get(id);
    if (item === undefined) throw new Error(`there is no item ${id}`);
    return item;
  };
  const tier: Tier = 'change';
  const rungOf = (id: string, name: string, args: readonly string[]): Rung => {
    const { command, inputs } = itemOf(id);
    return { name, command: [...command, ...args], inputs, readsCrashReports: READ_CRASH_REPORTS.has(id), isCertain: CERTAIN.has(id) };
  };
  const ofUnits = (name: string, command: readonly string[], inputs: readonly string[]): Rung => ({ name, command, inputs: [...inputs, 'chain/lib/', 'pins/'], readsCrashReports: false, isCertain: name === 'translate tests' });
  const missing = [...items.values()].filter(({ id, tiers }) => tiers[tier] !== undefined && !WHOLE.includes(id) && LEFT_OUT[id] === undefined);
  if (missing.length > 0) throw new Error(`judge/faults/ladder.ts doesn't say what to do with ${missing.map(({ id }) => id).join(', ')}`);
  return [
    ofUnits('translate tests', ['cargo', 'test', '--locked', '--package', 'translate'], ['translate/']),
    ofUnits('runtime tests', [process.execPath, '--test', '--test-reporter=spec', ...PLAIN, 'runtime/test.ts'], ['runtime/']),
    ...FEWER.map(([id, args]) => rungOf(id, `${id} fewer`, args)),
    ofUnits('runtime sanitizers', [process.execPath, '--test', '--test-reporter=spec', 'runtime/test.ts'], ['runtime/']),
    ofUnits('vrc tests', ['cargo', 'test', '--locked', '--package', 'vrc'], ['translate/', 'runtime/', 'vrc/']),
    ...WHOLE.map((id) => rungOf(id, id, itemOf(id).tiers[tier] ?? [])),
  ];
}

/** The rungs that a change of a file may make fail. */
export function rungsFor(file: string, rungs: readonly Rung[]): Rung[] {
  return rungs.filter(({ inputs }) => isInput(inputs, file));
}

/** The file of a rung in a folder, without what a name of a file can't have. */
export function fileOf(folder: string, { name }: Rung, ending: string): string {
  return join(folder, `${name.replaceAll(' ', '-')}.${ending}`);
}
