/* Faults that are put into copies of the table and of the translator, to see whether the table finds them. */
import { copyFileSync, cpSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { failure, type Outcome } from '../../lib/result.ts';
import { REPOSITORY } from '../../lib/steps.ts';
import { buildFaulty, type Fault, FAULTS } from '../../mir/lib/planted.ts';
import { compileCrate } from '../../mir/lib/tools.ts';
import { countFused } from './fused.ts';
import { inWork, judgeTable, ROWS, type Table } from './table.ts';
import { describeMismatch } from './trace.ts';

function faultNamed(name: string): Fault {
  const fault = FAULTS.find((one) => one.name === name);
  if (fault === undefined) throw new Error(`judge/mir/lib/planted.ts has no fault ${name}`);
  return fault;
}

const FILE = 'translate/src/arith.rs';

/** Faults of the translator, and the rows of which some must show each. */
const SHOWN: readonly { readonly fault: Fault; readonly rows: RegExp }[] = [
  { fault: faultNamed('shift-mask'), rows: /^Sh[lr]\(Wrapping\)/ },
  { fault: faultNamed('sign-extension'), rows: /^Cast / },
  { fault: { name: 'canonical-bits', file: FILE, right: '0x7fc0_0000', wrong: '0x7fc0_0001' }, rows: /^Canonical/ },
  { fault: { name: 'signed-zero', file: FILE, right: '{ "olt" } else { "ogt" }', wrong: '{ "ole" } else { "oge" }' }, rows: /^M(?:in|ax)\(\w+\) f/ },
  {
    fault: {
      name: 'rounded-twice',
      file: FILE,
      right: 'self.same("fma", t, &[a, b, c], None)',
      wrong: '{ let ab = self.ins(format_args!("fmul {} {a}, {b}", t.ll())); self.ins(format_args!("fadd {} {ab}, {c}", t.ll())) }',
    },
    rows: /^MulAdd|^ErrorOfMul/,
  },
  { fault: { name: 'contracted', file: FILE, right: 'Add(_) => "fadd",\n            Sub(_) => "fsub",\n            Mul(_) => "fmul",', wrong: 'Add(_) => "fadd contract",\n            Sub(_) => "fsub contract",\n            Mul(_) => "fmul contract",' }, rows: /^MulThen|^SubOfMul/ },
];

/** The fault that lets two operations become one instruction, which the count of such instructions must show too. */
const FUSES = 'contracted';

/** The lists of all variants in the source of the table. Each line of one is for a variant. */
const LIST = /^every!\((\w+), \w+, \{\n([^]*?)^\}\);/gm;

/** Gives copies of the table's source from which one line is missing, one for each list, with the variant that it is for. */
export function withoutVariants(source: string): { readonly variant: string; readonly source: string }[] {
  return [...source.matchAll(LIST)].map(([, name, lines = '']) => {
    const last = lines.trimEnd().split('\n').at(-1) ?? '';
    const variant = /^ +([\w:]+)/.exec(last)?.[1];
    if (variant === undefined) throw new Error(`the list ${name} ends with a line that is no variant: ${last}`);
    return { variant, source: source.replace(`${last}\n`, '') };
  });
}

/** Compiles the table without the line of a variant. Gives what is wrong, which is nothing if the compiler refuses it for that. */
function tryWithout({ variant, source }: { readonly variant: string; readonly source: string }): Promise<string | undefined> {
  return inWork(async (folder) => {
    const copy = join(folder, 'src');
    cpSync(join(REPOSITORY, 'judge/ops/rows/src'), copy, { recursive: true });
    writeFileSync(join(copy, 'table.rt'), source);
    try {
      await compileCrate({ ...ROWS, root: join(copy, 'main.rt') }, REPOSITORY, folder);
    } catch (error) {
      const said = String(error);
      const [, name = variant] = variant.split('::');
      return said.includes('table.rt') && said.includes(name) ? undefined : `without ${variant} the table fails to compile for another reason: ${said}`;
    }
    return `the table compiles without ${variant}`;
  });
}

/** Judges some rows with a translator that has a fault. Gives what is wrong, which is nothing if the rows show the fault. */
function tryFault(table: Table, { fault, rows }: (typeof SHOWN)[number], jobs: number): Promise<string | undefined> {
  return inWork(async (folder) => {
    const translate = join(folder, 'translate');
    // The next fault is built to the same path.
    copyFileSync(buildFaulty(fault), translate);
    const faulty: Table = { ...table, tools: { ...table.tools, translate } };
    const numbers = [...table.names.keys()].filter((number) => rows.test(table.names[number] ?? ''));
    const { mismatches } = await judgeTable(faulty, { numbers, parts: ['Edges'], ways: ['O1'] }, jobs);
    const wrong = mismatches.filter(({ source }) => source === 'O1');
    const [first] = wrong;
    if (first === undefined) return `none of ${numbers.length} rows shows ${fault.name}`;
    console.log(`${fault.name}: ${wrong.length} of ${numbers.length} rows. ${await describeMismatch(faulty, first)}`);
    if (fault.name === FUSES && (await countFused(faulty, 'O1')).wrong === 0) return `the count of instructions that round once doesn't show ${fault.name}`;
    return undefined;
  });
}

/** Sees whether a table that lacks a variant is refused, and whether the rows show what is wrong with a translator. */
export async function judgePlanted(table: Table, jobs: number): Promise<Outcome> {
  const copies = withoutVariants(readFileSync(join(REPOSITORY, 'judge/ops/rows/src/table.rt'), 'utf8'));
  const problems: string[] = [];
  const note = (problem: string | undefined): void => {
    if (problem !== undefined) problems.push(problem);
  };
  for (const copy of copies) note(await tryWithout(copy));
  for (const shown of SHOWN) note(await tryFault(table, shown, jobs));
  const counts = { variants: copies.length, faults: SHOWN.length };
  return problems.length === 0 ? { result: 'pass', counts } : { ...failure(problems.join('. ')), counts };
}
