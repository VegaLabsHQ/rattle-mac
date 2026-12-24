/* Records defects, closes them and lists them. The rules are in `judge/lib/ledger.ts`.
 * usage: node judge/ledger.ts new --component <file> --found-by <item> --severity 1|2|3 [--seed <seed>] [--program <file>] [--class <class>] [--root-cause <text>]
 *        node judge/ledger.ts close <number> [--root-cause <text>] [--class <class>] [--test <file>[::<name>]] [--fix <commit>] [--program <file>] [--component <file>]
 *        node judge/ledger.ts list
 * With `--repository <folder>`, the record is that of another repository. */
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { closeDefect, filesToRewrite, openDefect, readLedger } from './lib/ledger.ts';

const TEXT = { type: 'string' } as const;
const OPTIONS = { seed: TEXT, program: TEXT, 'root-cause': TEXT, class: TEXT, component: TEXT, 'found-by': TEXT, fix: TEXT, test: TEXT, severity: TEXT, repository: TEXT };
const { values, positionals } = parseArgs({ options: OPTIONS, allowPositionals: true });
const repository = values.repository ?? join(import.meta.dirname, '..');
const [command, number, ...rest] = positionals;

if (command === 'new' && number === undefined) {
  const { component, severity, seed = null, program = null, class: kind = null } = values;
  if (component === undefined || values['found-by'] === undefined) throw new Error('a new defect needs --component and --found-by');
  if (severity !== '1' && severity !== '2' && severity !== '3') throw new Error('--severity must be 1, 2 or 3');
  const known = { seed, program, rootCause: values['root-cause'] ?? null, class: kind, component, foundBy: values['found-by'], fix: null, test: null };
  const opened = openDefect(repository, { ...known, severity: severity === '1' ? 1 : severity === '2' ? 2 : 3 });
  console.log(`judge/ledger/${opened}.json is new`);
} else if (command === 'close' && number !== undefined && rest.length === 0) {
  const { 'root-cause': rootCause, class: kind, test, fix, program, component } = values;
  const given = Object.entries({ rootCause, class: kind, test, fix, program, component }).filter(([, value]) => value !== undefined);
  closeDefect(repository, Number(number), Object.fromEntries(given));
  console.log(`judge/ledger/${number}.json is closed`);
} else if (command === 'list' && number === undefined) {
  const entries = readLedger(repository);
  for (const { number: own, defect } of entries) {
    const { state, severity, component, class: kind, foundBy, rootCause } = defect;
    console.log(`${own}  ${state}  severity ${severity}  ${component}  ${kind ?? 'no class yet'}  found by ${foundBy}  ${rootCause ?? 'no root cause yet'}`);
  }
  console.log(`${entries.filter(({ defect }) => defect.state === 'open').length} of ${entries.length} defects are open`);
  for (const line of filesToRewrite(entries)) console.log(line);
} else {
  throw new Error('usage: node judge/ledger.ts new|close <number>|list. The options are at the top of the file');
}
