/* Tests of how `judge/faults` chooses faults, keeps them away from everything else, and says what came out. */
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { after, test } from 'node:test';
import { writeAll } from '../../chain/test/lib/files.ts';
import { fileOf, ladder, type Rung, rungsFor } from '../faults/ladder.ts';
import { type Alarm, byClock, findReason, Place } from '../faults/place.ts';
import { type Edit, type Fault, findPlaces, KINDS, mask, OF_EACH, placesOf, readFaults, sourceFiles, withEdit } from '../faults/plant.ts';
import { changedSince, describeResults, finder, type Judged, readResults, resultOf } from '../faults/run.ts';
import { REPOSITORY } from '../lib/steps.ts';
import { git } from './lib/fakes.ts';

const work = realpathSync(mkdtempSync(join(tmpdir(), 'vega-faults-test-')));
after(() => rmSync(work, { recursive: true }));

/** What the lines of a file become with each mistake of a kind. */
function mistakes(kind: Fault['kind'], file: string, ...lines: readonly string[]): string[] {
  return findPlaces(file, lines.join('\n'), kind).map(({ line, after: wrong }) => `${line}: ${wrong.trim()}`);
}

test('code, strings and comments are told apart, and all stays at its place', () => {
  const source = `let a = "x < y"; // a < b\nlet c = '"'; /* "\n */ let d = b"\\"<";\nlet e = r#"i32 " i64"#;\n`;
  const { code, text } = mask(source);
  assert.equal(code.length, source.length);
  assert.equal(text.length, source.length);
  assert.deepEqual(code.split('\n').map((line) => line.replaceAll('\u0001', '.').trimEnd()), ['let a = ".....";', 'let c = ...;', '    let d =  "...";', 'let e =   "........." ;', '']);
  assert.deepEqual(text.split('\n').filter((line) => line !== ''), ['x < y', '\\"<', 'i32 " i64']);
});

test('tests, attributes and lines that only say what is wrong get no fault', () => {
  const rust = ['#[cfg(feature = "a", b < c)]', 'fn f() -> bool {', '    // a < b', '    assert!(a < b);', '    if a < MAX_BYTES { return refused(format!("{a} < b")); }', '    a < b', '}', '#[cfg(test)]', 'mod tests {', '    fn g() { a < b; }', '}'];
  assert.deepEqual(mistakes('comparison', 'a.rs', ...rust), ['6: a >= b']);
});

test('each kind of mistake is made where the source has the form for it', () => {
  assert.deepEqual(mistakes('comparison', 'a.rs', 'x = self.ins(format_args!("icmp slt {ty} {a}, 0"));'), ['1: x = self.ins(format_args!("icmp sge {ty} {a}, 0"));']);
  assert.deepEqual(mistakes('extension', 'a.rs', 'let how = if signed { "sext" } else { "zext" };'), ['1: let how = if signed { "zext" } else { "zext" };', '1: let how = if signed { "sext" } else { "sext" };', '1: let how = if !signed { "sext" } else { "zext" };']);
  assert.deepEqual(mistakes('width', 'a.c', 'uint64_t n;'), ['1: uint32_t n;']);
  assert.deepEqual(mistakes('off-by-one', 'a.rs', 'for i in 0..n - 1 {'), ['1: for i in 0..n {', '1: for i in 0..=n - 1 {']);
  assert.deepEqual(mistakes('operands', 'a.rs', 'self.ins(format_args!("sub {ty} {a}, {b}"));'), ['1: self.ins(format_args!("sub {ty} {b}, {a}"));']);
  assert.deepEqual(mistakes('offset', 'a.rs', 'let to = self.moved(&home, leaf.at);'), ['1: let to = self.moved(&home, leaf.at + 8);']);
  assert.deepEqual(mistakes('mask', 'a.c', 'return size & (PAGE - 1);', 'return flags & 0x20 ? 1 : 0;'), ['1: return size;', '2: return flags ? 1 : 0;']);
  assert.deepEqual(mistakes('order', 'a.rs', 'let order = order(*asked, Access::Store);'), ['1: let order = "release";', '1: let order = "monotonic";']);
  assert.deepEqual(mistakes('c-struct', 'translate/src/c/form.rs', '17.. => Form::Memory,'), ['1: 17.. => Form::Wide,', '1: 16.. => Form::Memory,', '1: 34.. => Form::Memory,']);
  assert.deepEqual(mistakes('c-struct', 'translate/src/arith.rs', '17.. => Form::Memory,'), []);
  assert.deepEqual(mistakes('alignment', 'a.rs', 'self.scratch(layout.size, layout.align.max(8))'), ['1: self.scratch(layout.size, 1)', '1: self.scratch(layout.size, layout.align)']);
  // To say less of a plain access than is known is right.
  assert.deepEqual(mistakes('alignment', 'a.rs', 'format!("load i64, ptr {at}, align 8")', 'format!("load atomic i64, ptr {at} seq_cst, align 8")'), ['2: format!("load atomic i64, ptr {at} seq_cst, align 1")']);
  assert.deepEqual(mistakes('constant', 'a.c', 'hash *= 0x100000001b3;'), ['1: hash *= 0x1b3;', '1: hash *= 0x10000000000;']);
  assert.deepEqual(mistakes('error', 'a.rs', 'let a = read(r)?;', "if name.contains('<') {", '    return refused("no");'), ['1: let a = read(r).unwrap_or_default();', "2: if false && (name.contains('<')) {"]);
  assert.deepEqual(mistakes('error', 'a.c', 'if (fd < 0) return failure();'), ['1: if (fd < 0) return 0;']);
});

test('the order of the places depends only on the seed', () => {
  const sources = new Map([['a.rs', 'a < b\nc < d\n'], ['b.rs', 'e < f\n']]);
  const order = (from: ReadonlyMap<string, string>, seed: number): string[] => placesOf('comparison', from, seed).map(({ before }) => before);
  assert.deepEqual(order(sources, 1), order(new Map([...sources].toReversed()), 1));
  assert.ok([2, 3, 4, 5, 6, 7, 8].some((seed) => order(sources, seed).join() !== order(sources, 1).join()));
});

test('the list has 25 faults of each kind, and each is still a line of the source', () => {
  const faults = readFaults();
  assert.equal(new Set(faults.map(({ id }) => id)).size, KINDS.length * OF_EACH);
  for (const kind of KINDS) assert.equal(faults.filter((fault) => fault.kind === kind).length, OF_EACH, kind);
  // The first ones have three of each kind.
  assert.deepEqual(faults.slice(0, 36).map(({ kind }) => kind), [...KINDS, ...KINDS, ...KINDS]);
  const files = new Set(sourceFiles());
  for (const fault of faults) {
    assert.ok(files.has(fault.file), fault.file);
    assert.notEqual(withEdit(readFileSync(join(REPOSITORY, fault.file), 'utf8'), fault), '');
  }
  assert.throws(() => withEdit('a\n', { file: 'a.c', line: 1, before: 'b', after: 'c' }), /a\.c:1 isn't the line that a fault was chosen for/);
});

test('a fault only climbs what it may change, and the ladder has the whole tier', () => {
  const rungs = ladder();
  const namesFor = (file: string): string[] => rungsFor(file, rungs).map(({ name }) => name);
  assert.deepEqual(namesFor('translate/src/body.rs').slice(0, 3), ['translate tests', 'ops fewer', 'mir fewer']);
  assert.deepEqual(namesFor('runtime/pages.c').slice(0, 2), ['runtime tests', 'ops fewer']);
  assert.ok(!namesFor('runtime/pages.c').includes('translate tests'));
  assert.deepEqual(rungs.slice(-2).map(({ name }) => name), ['byte-test', 'suite']);
});

test('what a test or a program says of its failure is found in its output', () => {
  assert.equal(findReason('test a::b ... ok\ntest a::c ... FAILED\ntest result: FAILED.\n', ''), 'failed: a::c');
  assert.equal(findReason('\u2714 one (3.1ms)\n\u2716 two words (3.1ms)\n\u2716 failing tests:\n\u2716 two words (3.1ms)\n', ''), 'failed: two words');
  assert.equal(findReason('', 'warning: a\nerror: it is wrong\nmore\n'), 'error: it is wrong');
  assert.equal(findReason('one\ntwo\n\n', ''), 'two');
});

/** A run with a small repository, whose rungs are programs of the shell. */
function fakePlace(name: string, alarm?: Alarm): { readonly place: Place; readonly folder: string; readonly fault: Edit } {
  const [folder, repository] = [join(work, name), join(work, name, 'tree')];
  writeAll(repository, {
    'translate/a.rs': 'one\ntwo\n',
    'runtime/b.c': 'three\n',
    '.gitignore': 'build\n',
    'judge/suite/guard.c': readFileSync(join(REPOSITORY, 'judge/suite/guard.c'), 'utf8'),
    'judge/faults/run.ts': `import { mkdirSync, writeFileSync } from 'node:fs'; mkdirSync('build'); writeFileSync('build/tool', 'clean');`,
  });
  for (const words of [['init', '--quiet'], ['add', '--all'], ['commit', '--quiet', '--message', 'One']]) git(repository, ...words);
  return { place: new Place(folder, ['100', '40', '1024', '1024'], alarm), folder, fault: { file: 'translate/a.rs', line: 2, before: 'two', after: 'too' } };
}

function rung(name: string, script: string, isCertain = true): Rung {
  return { name, command: ['/bin/sh', '-c', script], inputs: ['translate/'], readsCrashReports: false, isCertain };
}

test('a fault is there only while its rungs run, and only they see what it has made', async () => {
  const { place, folder, fault } = fakePlace('planted');
  await place.prepare();
  place.plant(fault);
  const source = join(folder, 'tree/translate/a.rs');
  assert.equal(readFileSync(source, 'utf8'), 'one\ntoo\n');
  assert.deepEqual((await place.climb(rung('sees nothing', 'grep -q one translate/a.rs && echo wrong > build/tool'), fault))?.end, 'pass');
  const found = await place.climb(rung('sees it', 'grep -q two translate/a.rs || { echo "error: no two"; exit 1; }'), fault);
  assert.deepEqual([found?.end, found?.what], ['wrong', 'error: no two']);
  place.plant({ file: 'runtime/b.c', line: 1, before: 'three', after: '3' });
  assert.equal(readFileSync(source, 'utf8'), 'one\ntwo\n');
  assert.equal(readFileSync(join(folder, 'tree/runtime/b.c'), 'utf8'), '3\n');
  // The first rung left a file of the run without a fault, and then one of the run with it. Only the first of them stays.
  assert.equal(readFileSync(join(folder, 'tree/build/tool'), 'utf8'), 'wrong\n');
  assert.deepEqual(readdirSync(join(folder, 'home/.cache/vega/rattle-store')).filter((name) => name !== 'antt'), []);
});

test('a fault starts with what was made without one, and changes nothing of that', async () => {
  const { place, folder, fault } = fakePlace('made');
  await place.prepare();
  const [stored, made] = [join(folder, 'home/.cache/vega/rattle-store/objects/one'), join(folder, 'clean/kept/two')];
  // Each time it adds a line to an entry of the store, and tries to do so with what is kept.
  const both = (name: string): Rung => rung(name, `mkdir -p "$HOME/.cache/vega/rattle-store/objects/one" && cd "$HOME/.cache/vega/rattle-store/objects/one" && echo ${name} >> file; echo ${name} >> "$RATTLE_KEPT/two" 2> /dev/null; test "$RATTLE_IS_KEEPING" = yes || ! touch "$RATTLE_KEPT/three" 2> /dev/null`);
  await place.checkRungs([both('a'), both('b')]);
  place.plant(fault);
  const read = (): string[] => [join(stored, 'file'), made].map((file) => readFileSync(file, 'utf8'));
  // The second rung found an empty store, as it would have to make all itself, and the first one's entry stays.
  assert.deepEqual(read(), ['a\n', 'a\nb\n']);
  assert.equal((await place.climb(both('a'), fault))?.end, 'pass');
  assert.deepEqual(read(), ['a\na\n', 'a\nb\n']);
  place.plant(fault);
  assert.deepEqual(read(), ['a\n', 'a\nb\n']);
  // If the names of what is stored may be wrong, nothing is there.
  writeAll(join(folder, 'tree'), { 'translate/src/sha256.rs': 'four\n' });
  git(join(folder, 'tree'), 'add', '--all');
  git(join(folder, 'tree'), 'commit', '--quiet', '--message', 'Two');
  place.plant({ file: 'translate/src/sha256.rs', line: 1, before: 'four', after: '4' });
  assert.ok(!existsSync(stored));
});

test('a fault is not found by the time that it takes to make all again', async () => {
  const { place, folder, fault } = fakePlace('again', (_seconds, end) => {
    const timer = setInterval(() => existsSync(join(folder, 'tmp-rung/late')) && end(), 10);
    return () => clearInterval(timer);
  });
  await place.prepare();
  place.plant(fault);
  // The fault changes what is made, but nothing is wrong with that. Since the first time, others have begun to use the computer.
  const [busy, both] = [join(folder, 'busy'), 'touch "$TMPDIR/late"; sleep 60'];
  const slow = rung('slow', `grep -q two translate/a.rs && test -e "$RATTLE_KEPT/made" && test "$RATTLE_IS_KEEPING" != yes && exit 0; if test -e '${busy}'; then ${both}; fi; touch '${busy}' "$RATTLE_KEPT/made"`);
  assert.equal(await place.climb(slow, fault), undefined);
});

test('nothing that runs with a fault writes elsewhere, or takes more than its share', async () => {
  const { place, folder, fault } = fakePlace('closed');
  const outside = join(work, 'outside');
  mkdirSync(outside);
  await place.prepare();
  place.plant(fault);
  const kept = join(homedir(), '.cache/vega/rattle-store/vega-faults-test');
  const script = `touch '${outside}/one' '${kept}' 2> /dev/null; touch "$HOME/.cache/vega/rattle-store/two" "$TMPDIR/three" && test "$HOME" != '${homedir()}'`;
  assert.equal((await place.climb(rung('writes', script), fault))?.end, 'pass');
  assert.deepEqual(readdirSync(outside), []);
  assert.ok(!existsSync(kept));
  assert.ok(existsSync(join(folder, 'home/.cache/vega/rattle-store/two')));
  // The folder that macOS gives an app is closed too, but for the file of the one that is judged.
  const [shared = ''] = spawnSync('/usr/bin/getconf', ['DARWIN_USER_TEMP_DIR'], { encoding: 'utf8' }).stdout.split('\n');
  const [allowed, other] = [`vega-check-${process.pid}`, `vega-other-${process.pid}`].map((name) => join(shared, name));
  assert.equal((await place.climb(rung('app', `touch '${allowed}' && rm '${allowed}' && ! touch '${other}' 2> /dev/null`), fault))?.end, 'pass');
  // So is `/tmp`, but for the copy that `diff` makes of what is no plain file.
  const differs = `echo one > "$TMPDIR/one"; /usr/bin/diff /dev/null "$TMPDIR/one" > "$TMPDIR/lines"; test $? = 1 && grep -q '^> one$' "$TMPDIR/lines"`;
  assert.equal((await place.climb(rung('diff', `${differs} && ! touch '/tmp/vega-other-${process.pid}' 2> /dev/null`), fault))?.end, 'pass');
  // The processes end by themselves soon.
  const greedy = rung('greedy', 'grep -q two translate/a.rs && exit 0; i=0; while [ $i -lt 60 ]; do sleep 5 & i=$((i+1)); done; wait');
  const climbed = await place.climb(greedy, fault);
  assert.equal(climbed?.end, 'limit');
  assert.match(climbed?.what ?? '', /^guard: ended for its processes/);
  assert.notEqual(spawnSync('/usr/bin/pgrep', ['-f', folder]).status, 0);
});

test('a rung that never ends has found a fault, but one that is slow without it too has not', async () => {
  // The time of a rung is up when it says so here, however busy the computer is.
  const given: number[] = [];
  const { place, folder, fault } = fakePlace('slow', (seconds, end) => {
    given.push(seconds);
    const timer = setInterval(() => existsSync(join(folder, 'tmp-rung/late')) && end(), 10);
    return () => clearInterval(timer);
  });
  await place.prepare();
  place.plant(fault);
  given.length = 0;
  const late = 'touch "$TMPDIR/late"; sleep 60';
  const stuck = await place.climb(rung('stuck', `grep -q two translate/a.rs || { ${late}; }`), fault);
  assert.deepEqual([stuck?.end, stuck?.what], ['limit', 'it took longer than 180 s']);
  // As if others had begun to use the computer after the run without a fault.
  const counter = join(folder, 'counter');
  assert.equal(await place.climb(rung('slow', `if test -e '${counter}'; then ${late}; fi; touch '${counter}'`), fault), undefined);
  // Without the fault it has as long afterwards as it had with it.
  assert.deepEqual(given, [7200, 180, 180, 7200, 180, 180]);
  assert.notEqual(spawnSync('/usr/bin/pgrep', ['-f', folder]).status, 0);
});

test('the clock ends a rung that takes too long', async () => {
  // Only what runs after the first time without a fault has a second, in place of 180.
  const { place, fault } = fakePlace('clock', (seconds, end) => byClock(seconds === 180 ? 1 : seconds, end));
  await place.prepare();
  place.plant(fault);
  const stuck = await place.climb(rung('stuck', 'grep -q two translate/a.rs || sleep 60'), fault);
  // On a busy computer it takes longer than a second without the fault too, and then this says nothing of it.
  assert.ok(stuck === undefined || stuck.end === 'limit', stuck?.end);
});

test('a rung leaves the temporary files of whoever runs it', async () => {
  const { place, folder, fault } = fakePlace('temporary');
  await place.prepare();
  place.plant(fault);
  // `judge/lib/background.ts` and `run.ts` have theirs here.
  const own = ['tmp', 'tmp-run'].map((name) => join(folder, name, 'own'));
  for (const file of own) writeAll(dirname(file), { own: 'one' });
  await place.climb(rung('fine', 'exit 0'), fault);
  assert.deepEqual(own.filter((file) => !existsSync(file)), []);
});

test('a run judges another commit once something that matters has changed', () => {
  const repository = join(work, 'changed');
  writeAll(repository, { 'translate/a.rs': 'one\n', 'translate/README.md': 'one\n', 'docs/a.txt': 'one\n' });
  for (const words of [['init', '--quiet'], ['add', '--all'], ['commit', '--quiet', '--message', 'One']]) git(repository, ...words);
  const changed = (): string[] => changedSince('HEAD', ['translate/'], repository);
  assert.deepEqual(changed(), []);
  writeAll(repository, { 'translate/README.md': 'two\n', 'docs/a.txt': 'two\n' });
  assert.deepEqual(changed(), []);
  writeAll(repository, { 'translate/a.rs': 'two\n' });
  assert.deepEqual(changed(), ['translate/a.rs']);
});

test('a compiler that cannot be built keeps all faults from being judged, and says why', async () => {
  const { place, folder } = fakePlace('unbuilt');
  writeAll(join(folder, 'tree'), { 'judge/faults/run.ts': 'console.log("error: no clang"); process.exitCode = 1;' });
  await assert.rejects(place.prepare(), /the compiler could not be built: error: no clang/);
  assert.equal(place.problem(), 'the compiler could not be built: error: no clang');
});

test('what fails without a fault too says nothing of it', async () => {
  const { place, folder, fault } = fakePlace('chance');
  await place.prepare();
  place.plant(fault);
  const counter = join(folder, 'counter');
  // It passes the first time only, which is the one without a fault that tells how long it takes.
  const script = `test ! -e '${counter}'; status=$?; touch '${counter}'; exit $status`;
  assert.equal(await place.climb(rung('by chance', script, false), fault), undefined);
  assert.equal(readFileSync(join(folder, 'tree/translate/a.rs'), 'utf8'), 'one\ntoo\n');
  await assert.rejects(place.climb(rung('never', 'exit 1'), fault), /never doesn't pass without a fault/);
  await assert.rejects(place.climb(rung('fine', 'exit 0'), fault), /never doesn't pass without a fault/);
  place.forgetProblem();
  // The second rung passes only if what is wrong with the first one is there already.
  const [second, third] = [rung('two', `grep -q "^one doesn't pass" '${join(folder, 'problem')}'`), rung('three', 'exit 1')];
  await assert.rejects(place.checkRungs([rung('one', 'exit 1'), second, third]), /^Error: one doesn't pass.*\nthree doesn't pass/);
  assert.deepEqual(place.checked([rung('one', 'exit 0'), rung('two', 'exit 1')]).map(({ name }) => name), ['two']);
  place.forgetProblem();
  assert.equal((await place.climb(rung('fine', 'exit 0'), fault))?.end, 'pass');
});

test('the result counts what was found, and names what was not', () => {
  const folder = join(work, 'results-of-some');
  const faults = readFaults().slice(0, 3);
  const [first, second, third] = faults;
  assert.ok(first && second && third);
  const write = ({ id }: Fault, end: string): void => {
    const judged = { id, climbs: [{ rung: 'ops', seconds: 1, end, what: '' }], unsure: [] };
    mkdirSync(join(folder, 'results'), { recursive: true });
    writeFileSync(join(folder, 'results', `${id}.json`), JSON.stringify(judged));
  };
  write(first, 'wrong');
  write(second, 'limit');
  assert.deepEqual(resultOf(folder, faults), { result: 'fail', reason: '1 of 3 faults are left', counts: { faults: 2, found: 2 } });
  write(third, 'pass');
  assert.deepEqual(resultOf(folder, faults), { result: 'fail', reason: 'the judge found 2 of 3 faults, and it has to find 3', counts: { faults: 3, found: 2 } });
  const lines = describeResults(readResults(folder, faults), faults);
  assert.ok(lines.includes('ops                  2 found first'));
  assert.ok(lines.some((line) => line.startsWith(`${third.id} was not found: ${third.file}:${third.line}`)));
  write(third, 'wrong');
  assert.deepEqual(resultOf(folder, faults), { result: 'pass', counts: { faults: 3, found: 3 } });
  const nothing: Judged = { id: 'a', climbs: [], unsure: ['ops'] };
  assert.equal(finder(nothing), undefined);
});

test('the file of a rung is named by it', () => {
  assert.equal(fileOf('/a', rung('two words', ''), 'out'), '/a/two-words.out');
});
