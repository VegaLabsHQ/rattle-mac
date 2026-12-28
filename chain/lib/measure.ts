/* Runs programs side by side, and tells how long each took and how much memory it had, as `/usr/bin/time -l` measures it. */
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { text } from 'node:stream/consumers';

/** What a step took. */
export interface Cost {
  readonly seconds: number;
  /** The most memory at once. For programs side by side this is what they would have if all were largest at the same time. */
  readonly bytes: number;
}

/** The most that a program may take. macOS ends it at either. */
export interface Limits {
  /** Its processor time, which doesn't depend on what else the computer does */
  readonly seconds: number;
  /** Its memory, without that of the programs that it starts */
  readonly bytes: number;
}

/** Where a program runs, and with which variables. Without these it has the ones of this process. */
export interface MeasureOptions {
  readonly cwd?: string;
  readonly env?: NodeJS.ProcessEnv;
  readonly limits?: Limits;
  /** Whether its warnings are dropped */
  readonly isQuiet?: boolean;
  /** Is given its warnings, or an empty text if it had none */
  readonly onSaid?: (own: string) => void;
}

/** The first line of the report that `/usr/bin/time -l` writes after all that the program wrote to its standard error, which may
 * not have ended its last line. */
const REPORT = / *([\d.]+) real +[\d.]+ user +[\d.]+ sys$/gm;

/** Splits what a measured program wrote to its standard error from the report after it. */
export function splitReport(said: string): { readonly own: string; readonly cost: Cost } {
  const start = [...said.matchAll(REPORT)].at(-1);
  const bytes = /^ +(\d+) +maximum resident set size$/m.exec(said.slice(start?.index))?.[1];
  if (start?.[1] === undefined || bytes === undefined) throw new Error(`/usr/bin/time gave no report: ${said}`);
  return { own: said.slice(0, start.index), cost: { seconds: Number(start[1]), bytes: Number(bytes) } };
}

/** The start of a command line whose rest then runs within limits. */
export function within({ seconds, bytes }: Limits): readonly [string, ...string[]] {
  return ['/bin/sh', '-c', `ulimit -t ${seconds} && exec /usr/sbin/taskpolicy -m ${Math.floor(bytes / 2 ** 20)} "$@"`, 'sh'];
}

/** Runs a program to its end and gives what it took. Passes on its warnings. Throws with its own error output if it fails. */
export async function runMeasured(command: string, args: readonly string[], { limits, isQuiet = false, onSaid, ...options }: MeasureOptions = {}): Promise<Cost> {
  const start = limits === undefined ? [] : within(limits);
  const child = spawn('/usr/bin/time', ['-l', ...start, command, ...args], { ...options, stdio: ['ignore', 'ignore', 'pipe'] });
  const said = text(child.stderr);
  // The process may fail to start, for example in a folder that isn't there. Then this throws.
  const [status]: unknown[] = await once(child, 'close');
  const { own, cost } = splitReport(await said);
  // A program that is ended at a limit says nothing itself.
  const spent = limits === undefined ? '' : ` after ${describeCost(cost)} (it may take ${describeCost(limits)})`;
  if (status !== 0) throw new Error(`${command} ${args.join(' ')}\nfailed${spent}: ${own.trim()}`);
  if (!isQuiet) process.stderr.write(own);
  onSaid?.(own);
  return cost;
}

/** Runs an action for each item, for at most `limit` of them at once. Gives the results in the order of the items. If one fails, no
 * more start, and this throws that error once those that run have ended. */
export async function inParallel<Item, Result>(items: readonly Item[], limit: number, action: (item: Item) => Promise<Result>): Promise<Result[]> {
  const results: Result[] = [];
  const queue = items.entries();
  let hasFailed = false;
  const work = async (): Promise<void> => {
    // The workers share the iterator, so each item goes to one of them.
    for (const [index, item] of queue) {
      try {
        results[index] = await action(item);
      } catch (error) {
        hasFailed = true;
        throw error;
      }
      if (hasFailed) return;
    }
  };
  const ends = await Promise.allSettled(Array.from({ length: Math.min(limit, items.length) }, work));
  for (const end of ends) if (end.status === 'rejected') throw end.reason;
  return results;
}

/** Measures a step of several programs. The action gives what each of them took, and `limit` is how many of them run at once. */
export async function measureTogether(limit: number, action: () => Promise<readonly Cost[]>): Promise<Cost> {
  const start = performance.now();
  const costs = await action();
  const largest = costs.map((cost) => cost.bytes).toSorted((a, b) => b - a).slice(0, limit);
  return { seconds: (performance.now() - start) / 1000, bytes: largest.reduce((sum, bytes) => sum + bytes, 0) };
}

/** Writes a cost for a reader. */
export function describeCost({ seconds, bytes }: Cost): string {
  return `${seconds.toFixed(1)} s, ${(bytes / 1e9).toFixed(2)} GB`;
}
