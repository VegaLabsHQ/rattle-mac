/* Judges the translator, the runtime and clang with every operator on scalars, in each of its modes, on each type that it takes, and
 * with the values at which such operators go wrong.
 * usage: node judge/ops/run.ts --tier quick|change|adoption [--levels LIST] [--jobs COUNT]
 *          judges all rows of the table with the cases of a tier
 *        node judge/ops/run.ts --floats COUNT [--levels LIST] [--jobs COUNT]
 *          judges the rows with floats, with at least so many cases that have a result
 *        node judge/ops/run.ts --rows
 *          only compares the rows with what the official source asks for
 *        node judge/ops/run.ts --planted [--jobs COUNT]
 *          puts faults into copies of the table and of the translator, and sees whether they are found
 *        node judge/ops/run.ts --fetch-answers
 *          gets `answers.bin` from the newest run of `.github/workflows/answers-ops.yml`
 * The levels are `O1`, `O3` and `llvm-O3`. The last line of the output is the result, which `judge/run.ts` reads. */
import { copyFileSync } from 'node:fs';
import { availableParallelism } from 'node:os';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { inParallel } from '../../chain/lib/measure.ts';
import { runText } from '../../chain/lib/run.ts';
import { readPins } from '../../pins/pins.ts';
import { type Tier, TIERS } from '../lib/items.ts';
import { failure, giveOutcome, type Outcome } from '../lib/result.ts';
import { type Way, WAYS } from '../mir/lib/programs.ts';
import { countFused } from './lib/fused.ts';
import { judgePlanted } from './lib/planted.ts';
import { ANSWERS, FLOAT_PARTS, TIER_PARTS } from './lib/records.ts';
import { type Findings, inWork, judgeTable, openTable, type Table } from './lib/table.ts';
import { describeMismatch } from './lib/trace.ts';
import { compareRows, expectedChains, expectedRows } from './rows.ts';

const USAGE = 'usage: node judge/ops/run.ts --tier quick|change|adoption | --floats COUNT | --rows | --planted | --fetch-answers [--levels O1,O3,llvm-O3] [--jobs COUNT]';

/** How many wrong records are looked into. A fault of a whole type has hundreds. */
const MOST_TRACED = 12;

function parseWays(text: string): Way[] {
  return text.split(',').map((name) => {
    const way = WAYS.find((it) => it === name);
    if (way === undefined) throw new Error(USAGE);
    return way;
  });
}

/** Puts what was found together, and says of the first wrong records for which operands they are wrong. */
async function conclude(table: Table, findings: Findings, others: readonly string[], more: Readonly<Record<string, number>>): Promise<Outcome> {
  const { mismatches, records, interpreted, answered, counts: { cases, defined, nans } } = findings;
  // One of each row and source tells the most.
  const distinct = [...new Map(mismatches.map((mismatch) => [`${mismatch.row} ${mismatch.source}`, mismatch])).values()];
  for (const line of await inParallel(distinct.slice(0, MOST_TRACED), 4, (mismatch) => describeMismatch(table, mismatch))) console.log(`wrong: ${line}`);
  if (distinct.length > MOST_TRACED) console.log(`${distinct.length - MOST_TRACED} more rows are wrong in some way: ${distinct.slice(MOST_TRACED).map(({ row, source }) => `${table.names[row]} (${source})`).join('; ')}`);
  const problems = [...others, ...findings.problems];
  for (const problem of problems) console.log(`problem: ${problem}`);
  const counts = { ...more, records: records.length, interpreted, answered, cases, defined, nans, wrong: mismatches.length };
  if (mismatches.length === 0 && problems.length === 0) return { result: 'pass', counts };
  const reason = mismatches.length > 0 ? `${mismatches.length} records of ${distinct.length} rows are wrong` : `${problems[0]}`;
  return { ...failure(reason), counts };
}

/** Compares the names of the rows with the official source. */
function checkRows(table: Table): { readonly counts: { readonly operators: number; readonly chains: number }; readonly problems: string[] } {
  const [operators, chains] = [expectedRows(), expectedChains()];
  return { counts: { operators: operators.size, chains: chains.size }, problems: compareRows(table.names, new Set([...operators, ...chains])) };
}

async function judgeTier(tier: Tier, ways: readonly Way[], jobs: number): Promise<Outcome> {
  const table = await openTable();
  const rows = checkRows(table);
  const findings = await judgeTable(table, { numbers: [...table.names.keys()], parts: TIER_PARTS[tier], ways }, jobs);
  const problems = [...rows.problems];
  let fused = 0;
  for (const { way, wrong, right } of await inParallel(ways, jobs, async (one) => ({ way: one, ...(await countFused(table, one)) }))) {
    if (wrong > 0) problems.push(`as ${way}, ${wrong} instructions round only once in rows that have no MulAdd`);
    if (right === 0) problems.push(`as ${way}, no instruction for MulAdd was found`);
    fused += right;
  }
  return conclude(table, findings, problems, { ...rows.counts, fused });
}

async function judgeFloats(least: number, ways: readonly Way[], jobs: number): Promise<Outcome> {
  const table = await openTable();
  const numbers = [...table.names.keys()].filter((number) => /f32|f64/.test(table.names[number] ?? ''));
  const findings = await judgeTable(table, { numbers, parts: FLOAT_PARTS, ways }, jobs);
  const { defined } = findings.counts;
  return conclude(table, findings, defined < least ? [`there are only ${defined} cases with floats, and not ${least}`] : [], { rows: numbers.length });
}

/** Gets the answers that the official compiler gave on the runner. */
async function fetchAnswers(): Promise<void> {
  const { repository } = readPins().mirror;
  const id = runText('gh', ['run', 'list', '--repo', repository, '--workflow', 'answers-ops.yml', '--status', 'success', '--limit', '1', '--json', 'databaseId', '--jq', '.[0].databaseId']);
  await inWork(async (folder) => {
    runText('gh', ['run', 'download', id, '--repo', repository, '--name', 'answers', '--dir', folder]);
    copyFileSync(join(folder, 'answers.bin'), ANSWERS);
  });
  const { answers, names } = await openTable();
  console.log(`the run ${id} has ${answers.size} records for the ${names.length} rows here`);
}

const [flag, text] = [{ type: 'boolean', default: false } as const, { type: 'string' } as const];
const { values } = parseArgs({ options: { tier: text, floats: text, levels: { ...text, default: 'O1,O3' }, jobs: text, rows: flag, planted: flag, 'fetch-answers': flag } });
const ways = parseWays(values.levels);
const jobs = Number(values.jobs ?? Math.min(10, availableParallelism()));
const tier = TIERS.find((name) => name === values.tier);
if (!Number.isInteger(jobs) || jobs < 1 || (values.tier !== undefined && tier === undefined)) throw new Error(USAGE);

if (tier !== undefined) giveOutcome(await judgeTier(tier, ways, jobs));
else if (values.floats !== undefined) {
  if (!/^[1-9]\d*$/.test(values.floats)) throw new Error(USAGE);
  giveOutcome(await judgeFloats(Number(values.floats), ways, jobs));
} else if (values.rows) {
  const { counts, problems } = checkRows(await openTable());
  for (const problem of problems) console.log(`problem: ${problem}`);
  giveOutcome(problems[0] === undefined ? { result: 'pass', counts } : { ...failure(`${problems.length} rows differ from the official source. ${problems[0]}`), counts });
} else if (values.planted) giveOutcome(await judgePlanted(await openTable(), jobs));
else if (values['fetch-answers']) await fetchAnswers();
else throw new Error(USAGE);
