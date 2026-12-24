/* Tests of what is said of functions of the system that an app for iOS may not call. */
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';
import { ensurePinnedIos, iosSdk } from '../../../pins/ios.ts';
import { privateSymbols } from '../names.ts';

const work = mkdtempSync(join(tmpdir(), 'vega-names-test-'));
after(() => rmSync(work, { recursive: true }));

test('a function is private if no header has it, if it is not for iOS, or if it is too new', () => {
  ensurePinnedIos();
  const ios = { flag: '--target=arm64-apple-ios17.4', sdk: iosSdk('iphoneos') };
  const common = ['_malloc', '_os_sync_wait_on_address', '_realpath$DARWIN_EXTSN', '___memmove_chk', '___stack_chk_fail', '__tlv_bootstrap'];
  assert.deepEqual(privateSymbols(common, ios, work), []);
  // `getentropy` has a header on macOS only, the headers say that `system` isn't for iOS, and `__ulock_wait` is in none.
  const wrong = ['___ulock_wait', '_getentropy', '_system'];
  assert.deepEqual(privateSymbols([...common, ...wrong].toSorted(), ios, work), wrong);
  // The runtime waits with this one, which is why no older system will do.
  assert.deepEqual(privateSymbols(common, { ...ios, flag: '--target=arm64-apple-ios17.3' }, work), ['_os_sync_wait_on_address']);
  // It is the symbol that counts, and not only the name that C has for it.
  assert.deepEqual(privateSymbols(['_malloc$OTHER'], ios, work), ['_malloc$OTHER']);
});
