/* Keeps our own copy of the SDKs of iOS and its simulator, beside that of Apple's tools and of the SDK of macOS (`apple.ts`). Only
 * programs for iOS need it.
 * usage: node pins/ios.ts
 * It makes the copy from the installed Xcode if there is none, and otherwise only checks each file against the pinned list. */
import { realpathSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { runText } from '../chain/lib/run.ts';
import { clone, ensureCopy } from './apple.ts';
import { type ApplePin, readPins, writePin } from './pins.ts';

/** The SDKs, by the names that Xcode has for them. The folders in the copy have the same names. */
export const IOS_SDKS = ['iphoneos', 'iphonesimulator'] as const;
export type IosSdk = (typeof IOS_SDKS)[number];

/** Where the copy is. Xcode gives these SDKs the version of that of macOS. */
export function iosFolder(version: string = readPins().tools.sdk): string {
  return join(homedir(), '.vega/toolchains', `apple-ios-sdk-${version}`);
}

/** The path of an SDK in the copy. */
export function iosSdk(name: IosSdk, folder: string = iosFolder()): string {
  return join(folder, name);
}

/** Copies the installed SDKs to a new folder. Throws if one has another version. */
function copyInstalled(folder: string, version: string): void {
  for (const name of IOS_SDKS) {
    const installed = runText('xcrun', ['--sdk', name, '--show-sdk-version']);
    if (installed !== version) throw new Error(`this Mac has the SDK ${name} ${installed}, but pins.json has ${version}, and there is no copy of it in ${iosFolder(version)}`);
    clone(realpathSync(runText('xcrun', ['--sdk', name, '--show-sdk-path'])), iosSdk(name, folder));
  }
}

/** Makes the pinned copy unless it is there, and checks every file. */
export function ensurePinnedIos(): { readonly folder: string; readonly pin: ApplePin; readonly isNew: boolean } {
  const { tools, ios } = readPins();
  const folder = iosFolder(tools.sdk);
  return { folder, ...ensureCopy({ folder, pin: ios, make: (to) => copyInstalled(to, tools.sdk) }) };
}

if (import.meta.main) {
  const { ios } = readPins();
  const { folder, pin, isNew } = ensurePinnedIos();
  if (ios === null) writePin('ios', pin);
  console.log(`${isNew ? 'copied' : 'checked'} ${pin.files} files in ${folder}`);
  console.log(`list ${pin.sha256}`);
}
