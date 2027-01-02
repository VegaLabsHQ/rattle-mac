/* Runs the checks of one tier and says how each ended. This one command is the check before a push (RULES.md).
 * usage: node judge/run.ts quick|change|adoption [--part quiet] [--repository <folder>]
 * `--part quiet` runs only the items that measure time. A person starts it when nothing else runs on this computer. */
import { existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { waitForMemory } from '../chain/lib/heavy.ts';
import { runText } from '../chain/lib/run.ts';
import { isObject, type JsonObject, readObject } from './lib/json.ts';
import { type Item, itemKey, readItems, type Tier, TIERS, toolVersions } from './lib/items.ts';
import { withHeavyPrefix } from './lib/machine.ts';
import { checkUsage, type Ended, runProcess } from './lib/process.ts';
import { describeBudget, describeRow, type Row } from './lib/report.ts';
import { checkOutcome, lastLines, readOutcome } from './lib/result.ts';
import { REPOSITORY } from './lib/steps.ts';
import { isTelling, noteResult, prepareToolchain } from './lib/toolchain.ts';

/** What the command line asks for. */
interface Request {
  readonly tier: Tier;
  readonly isQuietPart: boolean;
  readonly repository: string;
}

const FORMAT = 1;
const NICE = ['/usr/bin/nice', '-n', '10'];

/** How much of each output of a failed item is shown. */
const SHOWN_LINES = 30;

function readRequest(): Request {
  const { values, positionals } = parseArgs({ options: { part: { type: 'string' }, repository: { type: 'string' } }, allowPositionals: true });
  const tier = TIERS.find((name) => name === positionals[0]);
  const isRight = positionals.length === 1 && (values.part === undefined || values.part === 'quiet');
  if (tier === undefined || !isRight) throw new Error(`usage: node judge/run.ts ${TIERS.join('|')} [--part quiet] [--repository <folder>]`);
  return { tier, isQuietPart: values.part === 'quiet', repository: values.repository ?? REPOSITORY };
}

const { tier, isQuietPart, repository } = readRequest();
const git = (...args: string[]): string => runText('git', ['-C', repository, ...args]);

/** What all worktrees of the repository share: the passes by the hash of their inputs, and how long each item took last. */
const shared = join(git('rev-parse', '--path-format=absolute', '--git-common-dir'), 'vega-judge');
const outputs = join(repository, 'build/judge');
const results = join(repository, 'judge/results');

function writeWhole(file: string, text: string): void {
  const partial = `${file}.partial-${process.pid}`;
  writeFileSync(partial, text);
  renameSync(partial, file);
}

function outputsOf({ id }: Pick<Item, 'id'>): { readonly output: string; readonly errors: string } {
  return { output: join(outputs, `${tier}-${id}.out`), errors: join(outputs, `${tier}-${id}.err`) };
}

function lastTimeFile({ id }: Item): string {
  return join(shared, 'last', `${tier}-${id}`);
}

/** How long an item took when it last ran in this tier, or else the longest that it may take. */
function expectedSeconds(item: Item): number {
  const file = lastTimeFile(item);
  return existsSync(file) ? Number(readFileSync(file, 'utf8')) : (item.seconds ?? Number.POSITIVE_INFINITY);
}

/** A row as the files have it. */
function rowObject({ outcome, ...row }: Row): JsonObject {
  return { ...row, ...outcome };
}

/** The pass of an earlier run with the same inputs, if there was one. */
function readPass(id: string, file: string): Row | undefined {
  if (!existsSync(file)) return undefined;
  const raw = readObject(file);
  const outcome = checkOutcome(raw);
  if (outcome.result !== 'pass' || typeof raw['seconds'] !== 'number') throw new Error(`${file} is no pass`);
  return { id, outcome, isStored: true, seconds: raw['seconds'], usage: checkUsage(raw['usage']) };
}

/** Runs the program of an item. If it is heavy, no other heavy work runs on this computer meanwhile. */
async function runItem(item: Item): Promise<Ended> {
  const command = [...item.command, ...(item.tiers[tier] ?? [])];
  const run = (prefix: readonly string[]): Promise<Ended> => runProcess({ command, prefix: [...NICE, ...prefix], cwd: repository, seconds: item.seconds, ...outputsOf(item) });
  if (item.sharing === 'heavy') return withHeavyPrefix(`judge ${item.id}`, item.bytes, run);
  await waitForMemory(item.bytes);
  return run([]);
}

async function judge(item: Item, tools: string): Promise<Row> {
  const { id } = item;
  const key = itemKey(repository, item, tier, tools);
  const pass = join(shared, 'passed', `${key}.json`);
  const before = readPass(id, pass);
  if (before !== undefined) return before;
  if (item.sharing === 'quiet' && !isQuietPart) {
    const reason = 'it measures time. A person starts it when nothing else runs: node judge/run.ts adoption --part quiet';
    return { id, outcome: { result: 'not-run', reason, counts: {} }, isStored: false, seconds: 0, usage: null };
  }
  if (repository === REPOSITORY) await prepareToolchain(item);
  const ended = await runItem(item);
  const row = { id, outcome: readOutcome(ended, outputsOf(item).output, outputsOf(item).errors).outcome, isStored: false, seconds: ended.seconds, usage: ended.usage };
  writeWhole(lastTimeFile(item), String(ended.seconds));
  // If someone has changed an input meanwhile, nobody knows which one the item has read.
  if (row.outcome.result === 'pass' && itemKey(repository, item, tier, tools) === key) writeWhole(pass, `${JSON.stringify(rowObject(row))}\n`);
  return row;
}

/** Writes the rows to the file of the commit, next to those of its other tiers. */
function writeResults(commit: string, isClean: boolean, rows: readonly Row[]): string {
  const file = join(results, `${commit}.json`);
  const before = existsSync(file) ? readObject(file) : {};
  const others = before['format'] === FORMAT && before['isClean'] === isClean && isObject(before['tiers']) ? before['tiers'] : {};
  writeWhole(file, `${JSON.stringify({ format: FORMAT, commit, isClean, tiers: { ...others, [tier]: rows.map(rowObject) } }, null, 2)}\n`);
  return file;
}

function showFailure({ id, outcome }: Row): void {
  if (outcome.result !== 'fail') return;
  console.log(`\n${id}: ${outcome.reason}`);
  for (const file of Object.values(outputsOf({ id }))) console.log([`the end of ${file}:`, ...lastLines(file, SHOWN_LINES)].join('\n  '));
}

const items = readItems(repository).filter((item) => item.tiers[tier] !== undefined && (!isQuietPart || item.sharing === 'quiet'));
if (items.length === 0) throw new Error(`there is no ${isQuietPart ? 'quiet ' : ''}item in the tier ${tier}`);
for (const folder of [join(shared, 'passed'), join(shared, 'last'), outputs, results]) mkdirSync(folder, { recursive: true });
const commit = git('rev-parse', 'HEAD');
const isClean = git('status', '--porcelain') === '';
const tools = toolVersions(repository);
const width = Math.max(...items.map(({ id }) => id.length));
const rows: Row[] = [];
for (const item of items.toSorted((a, b) => expectedSeconds(a) - expectedSeconds(b))) {
  const row = await judge(item, tools);
  rows.push(row);
  console.log(describeRow(row, width));
}
rows.forEach(showFailure);
for (const line of describeBudget(tier, rows)) console.log(`\n${line}`);
console.log(`\n${writeResults(commit, isClean, rows)}`);
if (rows.some(({ outcome }) => outcome.result === 'fail')) process.exitCode = 1;
if (repository === REPOSITORY && isTelling({ tier, isClean, isQuietPart, results: rows.map(({ outcome }) => outcome.result) })) noteResult(commit, tier);
