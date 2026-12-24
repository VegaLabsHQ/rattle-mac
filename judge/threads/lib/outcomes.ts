/* What the programs of `src/shapes.rs` print, and which of their outcomes are allowed. */

/** How often each outcome came, by its digits. */
export type Counts = ReadonlyMap<string, number>;

/** The counts of each program, by its name: `SHAPE/WIDTH/ACCESS/ORDER`. */
export type Outcomes = ReadonlyMap<string, Counts>;

/** The outcomes that each program may have. Its name has no width, since no width allows more. */
export type Allowed = ReadonlyMap<string, ReadonlySet<string>>;

/** What each shape gives if two accesses of a thread happen in the wrong order. */
export const REORDERED: Readonly<Record<string, (access: string) => string>> = {
  'message-passing': () => '0001',
  'plain-message': () => '0001',
  'store-buffering': () => '0000',
  fences: () => '0000',
  'load-buffering': () => '0011',
  'independent-reads': () => '0101',
  // Sums don't tell who came last, so what the first thread found does.
  'crossed-writes': (access) => (access === 'add' ? '3302' : '1100'),
  'read-coherence': () => '0001',
  'write-coherence': () => '0100',
  lock: () => '0111',
  dekker: () => '0111',
  'other-words': () => '0000',
};

/** Reads the lines `NAME TOTAL OUTCOME=COUNT...`. */
export function readOutcomes(text: string): Outcomes {
  const found = new Map<string, Counts>();
  for (const line of text.split('\n').filter((it) => it !== '')) {
    const [name = '', total, ...cells] = line.split(' ');
    const counts = new Map(cells.map((cell) => {
      const [, outcome = '', count = ''] = /^([0-3]{4})=(\d+)$/.exec(cell) ?? [];
      if (outcome === '') throw new Error(`this is no count of an outcome: ${cell}`);
      return [outcome, Number(count)] as const;
    }));
    const sum = [...counts.values()].reduce((all, count) => all + count, 0);
    if (name === '' || String(sum) !== total) throw new Error(`the counts of this line don't add up: ${line}`);
    if (found.has(name)) throw new Error(`${name} has two lines`);
    found.set(name, counts);
  }
  return found;
}

/** Adds up the counts of several runs. */
export function addCounts(all: readonly Outcomes[]): Outcomes {
  const sums = new Map<string, Map<string, number>>();
  for (const [name, counts] of all.flatMap((outcomes) => [...outcomes])) {
    const own = sums.get(name) ?? new Map<string, number>();
    for (const [outcome, count] of counts) own.set(outcome, (own.get(outcome) ?? 0) + count);
    sums.set(name, own);
  }
  return sums;
}

/** The parts of a program's name. */
function partsOf(name: string): { readonly shape: string; readonly access: string; readonly key: string } {
  const [shape = '', , access = '', order = '', ...rest] = name.split('/');
  if (order === '' || rest.length > 0) throw new Error(`this is no name of a program: ${name}`);
  return { shape, access, key: `${shape}/${access}/${order}` };
}

/** What a program may do. */
export function allowedFor(allowed: Allowed, name: string): ReadonlySet<string> {
  const { key } = partsOf(name);
  const own = allowed.get(key);
  if (own === undefined) throw new Error(`allowed.json has no ${key}. Run: node judge/threads/run.ts model`);
  return own;
}

/** Whether a program can show that two accesses were in the wrong order. With acquire and release, some may be. */
export function canShow(allowed: Allowed, name: string): boolean {
  const { shape, access } = partsOf(name);
  const reordered = REORDERED[shape];
  if (reordered === undefined) throw new Error(`nothing says what ${shape} shows`);
  return !allowedFor(allowed, name).has(reordered(access));
}

/** The widths of an atomic operation. The interpreter has only one of them. */
const WIDTHS = ['u8', 'u16', 'u32', 'u64'];

/** The names of all programs that there have to be. */
export function expectedNames(allowed: Allowed): Set<string> {
  return new Set([...allowed.keys()].flatMap((key) => WIDTHS.map((width) => key.replace('/', `/${width}/`))));
}

/** The outcomes of a control that say that its threads have met, where not each forbidden one does. The last value of `write-coherence` is
 * always wrong if the writes are swapped. Only a reader that saw both of them saw their order. */
const TELLING: Readonly<Record<string, RegExp>> = { 'write-coherence': /12$/ };

/** How often a program ran, and how often it did what it may not do. */
export interface Tally {
  readonly runs: number;
  readonly forbidden: number;
  /** The forbidden outcomes that came */
  readonly outcomes: readonly string[];
}

/** Counts what a program may not do. Of a control, it counts only what tells something of the real program. */
export function tallyOf(allowed: Allowed, name: string, counts: Counts, isControl = false): Tally {
  const own = allowedFor(allowed, name);
  const telling = isControl ? TELLING[partsOf(name).shape] : undefined;
  const wrong = [...counts].filter(([outcome]) => !own.has(outcome) && (telling === undefined || telling.test(outcome)));
  return { runs: [...counts.values()].reduce((all, count) => all + count, 0), forbidden: wrong.reduce((all, [, count]) => all + count, 0), outcomes: wrong.map(([outcome]) => outcome) };
}
