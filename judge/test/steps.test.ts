/* Tests of what the programs of the items read. */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { hangulLines } from '../lib/english.ts';
import { isInput } from '../lib/items.ts';
import { readCargoCounts, readNodeCounts } from '../lib/steps.ts';

test('the tests that cargo and node ran are counted, and none at all is an error', () => {
  const line = (passed: number, ignored: number): string => `test result: ok. ${passed} passed; 0 failed; ${ignored} ignored; 0 measured; 3 filtered out; finished in 0.01s\n`;
  assert.deepEqual(readCargoCounts(`running 2 tests\n${line(2, 0)}\n${line(0, 0)}\n${line(5, 0)}`), { passed: 7 });
  assert.deepEqual(readCargoCounts(line(2, 1)), { passed: 2, skipped: 1 });
  assert.throws(() => readCargoCounts(line(0, 0)), /no test ran/);
  const report = (pass: number, skipped: number): string => `\u{2139} tests 9\n\u{2139} pass ${pass}\n\u{2139} fail 0\n\u{2139} skipped ${skipped}\n\u{2139} todo 0\n`;
  assert.deepEqual(readNodeCounts(report(9, 0)), { passed: 9 });
  assert.deepEqual(readNodeCounts(`\u{2139} pass 100\n${report(8, 1)}`), { passed: 8, skipped: 1 });
  assert.throws(() => readNodeCounts(report(0, 0)), /no test ran/);
  assert.throws(() => readNodeCounts('something else'), /no test ran/);
});

test('Hangul is found in the text and in the name of a file, and not in what is no text', () => {
  const text = 'let a = 1;\n// \u{AC00}\u{B098}\nlet b = "\u{3131}";\nlet c = "\\u{AC00}";\n// \u{E9}\u{4E00}\n';
  assert.deepEqual(hangulLines('a.rs', Buffer.from(text)), ['a.rs:2: // \u{AC00}\u{B098}', 'a.rs:3: let b = "\u{3131}";']);
  assert.deepEqual(hangulLines('\u{1100}\u{1161}.rs', Buffer.from('')), ['\u{1100}\u{1161}.rs: the name of the file']);
  assert.deepEqual(hangulLines('a.bin', Buffer.concat([Buffer.from([0]), Buffer.from('\u{AC00}')])), []);
});

test('an input is a file, a folder, or all', () => {
  assert.equal(isInput(['pins/', 'Cargo.toml'], 'pins/pins.json'), true);
  assert.equal(isInput(['pins/', 'Cargo.toml'], 'Cargo.toml'), true);
  assert.equal(isInput(['pins/', 'Cargo.toml'], 'vrc/Cargo.toml'), false);
  assert.equal(isInput(['pin'], 'pins/pins.json'), false);
  assert.equal(isInput(['./'], 'anything'), true);
});
