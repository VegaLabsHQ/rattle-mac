/* Tests of the record of defects, through its command. */
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { writeAll } from '../../chain/test/lib/files.ts';
import { readObject } from '../lib/json.ts';

const work = mkdtempSync(join(tmpdir(), 'vega-ledger-test-'));
after(() => rmSync(work, { recursive: true }));

const NEW = ['new', '--component', 'translate/body.rs', '--found-by', 'mir', '--severity', '1', '--seed', '12'];
const CLOSING = { '--root-cause': 'the sign was lost, so a small number was large', '--class': 'sign-extension', '--test': 'translate/tests.rs::keeps_the_sign' };

/** Makes a folder with the files that defects name, and gives a function that runs the command on it. */
function ledger(): { readonly folder: string; readonly run: (...args: readonly string[]) => { readonly status: number | null; readonly output: string } } {
  const folder = mkdtempSync(join(work, 'repository-'));
  writeAll(folder, { 'translate/body.rs': '', 'translate/arith.rs': '', 'translate/tests.rs': '' });
  const run = (...args: readonly string[]) => {
    const { status, stdout, stderr } = spawnSync(process.execPath, [join(import.meta.dirname, '../ledger.ts'), ...args, '--repository', folder], { encoding: 'utf8' });
    return { status, output: stdout + stderr };
  };
  return { folder, run };
}

function closing(without?: string): string[] {
  return Object.entries(CLOSING).filter(([name]) => name !== without).flat();
}

test('a defect closes only with its root cause, its class and its test', () => {
  const { folder, run } = ledger();
  assert.match(run(...NEW).output, /^judge\/ledger\/1\.json is new$/m);
  const file = join(folder, 'judge/ledger/1.json');
  const before = readFileSync(file, 'utf8');
  for (const [option, field] of [['--root-cause', 'rootCause'], ['--class', 'class'], ['--test', 'test']] as const) {
    const { status, output } = run('close', '1', ...closing(option));
    assert.equal(status, 1);
    assert.match(output, new RegExp(`the defect 1: it can't be closed without ${field}\n`));
  }
  assert.match(run('close', '1').output, /without rootCause, class, test\n/);
  assert.match(run('close', '1', ...closing('--test'), '--test', ' ').output, /"test" must be null or a text that is not empty/);
  assert.match(run('close', '1', ...closing('--test'), '--test', 'translate/absent.rs::a').output, /"test" names a file that isn't there: translate\/absent\.rs/);
  assert.equal(readFileSync(file, 'utf8'), before, 'nothing has changed');
  assert.match(run('list').output, /^1 of 1 defects are open$/m);
  assert.equal(run('close', '1', ...closing(), '--fix', 'c0ffee123').status, 0);
  assert.deepEqual(readObject(file), {
    seed: '12',
    program: null,
    rootCause: CLOSING['--root-cause'],
    class: 'sign-extension',
    component: 'translate/body.rs',
    foundBy: 'mir',
    fix: 'c0ffee123',
    test: CLOSING['--test'],
    severity: 1,
    state: 'closed',
  });
  assert.match(run('list').output, /^1 {2}closed {2}severity 1 {2}translate\/body\.rs {2}sign-extension {2}found by mir {2}the sign was lost.*\n0 of 1 defects are open\n$/);
  assert.match(run('close', '1', ...closing()).output, /the defect 1 is closed already/);
  assert.match(run('close', '2', ...closing()).output, /there is no defect 2/);
});

test('a file that was changed by hand is checked too', () => {
  const { folder, run } = ledger();
  run(...NEW);
  const file = join(folder, 'judge/ledger/1.json');
  const text = readFileSync(file, 'utf8');
  for (const [from, to, reason] of [
    ['"open"', '"closed"', /judge\/ledger\/1\.json: it can't be closed without rootCause, class, test/],
    ['"severity": 1', '"severity": 0', /"severity" must be 1, 2 or 3/],
    ['"seed": "12"', '"seed": null', /"seed" or "program" is needed/],
    ['"class": null', '"class": "Sign extension"', /"class" must be words of small letters with hyphens/],
    ['"seed"', '"sead"', /"sead" is no field of a defect/],
    ['translate/body.rs', './translate/body.rs', /"component" must be the path of a file from the root/],
  ] as const) {
    assert.ok(text.includes(from));
    writeFileSync(file, text.replace(from, to));
    const { status, output } = run('list');
    assert.equal(status, 1);
    assert.match(output, reason);
  }
});

test('a new defect needs what makes it findable, and gets the next number', () => {
  const { run } = ledger();
  assert.match(run('new', '--found-by', 'mir', '--severity', '1', '--seed', '1').output, /needs --component and --found-by/);
  assert.match(run('new', '--component', 'translate/body.rs', '--found-by', 'mir', '--severity', '4', '--seed', '1').output, /--severity must be 1, 2 or 3/);
  assert.match(run('new', '--component', 'translate/body.rs', '--found-by', 'mir', '--severity', '1').output, /"seed" or "program" is needed/);
  assert.match(run('new', '--component', 'translate/absent.rs', '--found-by', 'mir', '--severity', '1', '--seed', '1').output, /"component" names a file that isn't there/);
  assert.match(run('list').output, /^0 of 0 defects are open$/m);
  for (let number = 1; number <= 11; number++) assert.match(run(...NEW).output, new RegExp(`/${number}\\.json is new`));
  assert.match(run('open').output, /usage: node judge\/ledger\.ts/);
});

test('two silent defects of one class in one file mean that the file must be written again', () => {
  const { run } = ledger();
  const open = (component: string, kind: string, severity: string): void => {
    assert.equal(run('new', '--component', component, '--found-by', 'mir', '--severity', severity, '--seed', '1', '--class', kind).status, 0);
  };
  open('translate/body.rs', 'sign-extension', '1');
  open('translate/body.rs', 'field-offset', '1');
  open('translate/arith.rs', 'sign-extension', '1');
  open('translate/body.rs', 'sign-extension', '2');
  assert.doesNotMatch(run('list').output, /written again/);
  open('translate/body.rs', 'sign-extension', '1');
  assert.match(run('list').output, /\ntranslate\/body\.rs must be written again from the official semantics\. It had 2 silent defects of the class sign-extension: 1, 5\n$/);
});
