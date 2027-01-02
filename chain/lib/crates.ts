/* The crates that the official `antt/Cargo.lock` takes from crates.io: in cargo's cache, or unpacked in a folder of our own. */
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { readPins } from '../../pins/pins.ts';
import { describeFolder, requireSame } from './folder.ts';
import { run } from './run.ts';
import { sha256 } from './sha256.ts';

/** A crate of `antt/Cargo.lock` that comes from crates.io. */
export interface LockedCrate {
  readonly name: string;
  readonly version: string;
  readonly checksum: string;
}

const CRATES_IO = 'registry+https://github.com/rust-lang/crates.io-index';

/** The folder that cargo keeps its downloads in. */
function cargoHome(): string {
  return process.env['CARGO_HOME'] ?? join(homedir(), '.cargo');
}

/** The pinned nightly cargo by its full path, and the variables that it needs. The one of rustup would download the parts that
 * `antt/rust-toolchain.toml` names. */
export function nightlyTools(): { readonly cargo: string; readonly env: Readonly<Record<string, string>> } {
  const bin = join(homedir(), '.rustup/toolchains', `${readPins().tools.nightly}-aarch64-apple-darwin/bin`);
  return { cargo: join(bin, 'cargo'), env: { RUSTC: join(bin, 'rustc'), RUSTUP_AUTO_INSTALL: '0' } };
}

/** Runs the pinned nightly cargo. */
export function nightlyCargo(args: readonly string[]): void {
  const { cargo, env } = nightlyTools();
  run(cargo, args, { env: { ...process.env, ...env } });
}

/** Reads the crates of `antt/Cargo.lock` that are not part of the source itself. */
export function lockedCrates(folder: string): LockedCrate[] {
  return cratesIn(join(folder, 'antt/Cargo.lock'));
}

/** Reads the crates of a lock file that come from crates.io. */
export function cratesIn(lockFile: string): LockedCrate[] {
  const lock = readFileSync(lockFile, 'utf8');
  const crates: LockedCrate[] = [];
  for (const block of lock.split('[[package]]').slice(1)) {
    const value = (key: string): string | undefined => new RegExp(`^${key} = "([^"]*)"$`, 'm').exec(block)?.[1];
    const [name, version, source, checksum] = ['name', 'version', 'source', 'checksum'].map(value);
    if (source === undefined) continue;
    if (name === undefined || version === undefined || checksum === undefined || source !== CRATES_IO) {
      throw new Error(`${lockFile} has a package that does not come from crates.io with a checksum:${block}`);
    }
    crates.push({ name, version, checksum });
  }
  return crates;
}

/** The archive of a crate in cargo's cache, if it is there. */
export function cachedCrate(crate: LockedCrate): string | undefined {
  const cache = join(cargoHome(), 'registry/cache');
  if (!existsSync(cache)) return undefined;
  return readdirSync(cache)
    .map((registry) => join(cache, registry, `${crate.name}-${crate.version}.crate`))
    .find((file) => existsSync(file));
}

/** Throws unless cargo's cache has every crate with the checksum of the lock file. */
export function checkCached(crates: readonly LockedCrate[], lockFile = 'antt/Cargo.lock'): void {
  for (const crate of crates) {
    const file = cachedCrate(crate);
    if (file === undefined) throw new Error(`the archive of ${crate.name} ${crate.version} is not in cargo's cache`);
    if (sha256(readFileSync(file)) !== crate.checksum) throw new Error(`${file} does not have the checksum of ${lockFile}. Remove it and run this again`);
  }
}

/** Unpacks every crate of the lock file into a new folder. Cargo checks an archive only when it downloads it, and
 * `cargo vendor` writes down the hashes of whatever it unpacks. So the archives are checked here first. */
export function vendorCrates(source: string, crates: string): void {
  checkCached(lockedCrates(source));
  const manifest = join(source, 'antt/Cargo.toml');
  nightlyCargo(['vendor', '--quiet', '--locked', '--offline', '--respect-source-config', '--versioned-dirs', '--manifest-path', manifest, crates]);
  checkVendored(crates, source);
}

/** Throws unless a folder of `cargo vendor --versioned-dirs` has exactly the crates of the lock file, with the files that each one lists. */
export function checkVendored(crates: string, source: string): number {
  const locked = lockedCrates(source);
  const wanted = new Map<string, string>();
  for (const { name, version, checksum } of locked) {
    const crate = `${name}-${version}`;
    const listFile = join(crates, crate, '.cargo-checksum.json');
    if (!existsSync(listFile)) throw new Error(`${crates} lacks ${crate} of antt/Cargo.lock`);
    const listBytes = readFileSync(listFile);
    const list: unknown = JSON.parse(listBytes.toString());
    if (!isChecksumList(list) || list.package !== checksum) throw new Error(`${listFile} does not have the checksum of antt/Cargo.lock`);
    wanted.set(join(crate, '.cargo-checksum.json'), sha256(listBytes));
    for (const [path, hash] of Object.entries(list.files)) wanted.set(join(crate, path), hash);
  }
  requireSame(crates, wanted, describeFolder(crates, (_kind, bytes) => sha256(bytes)));
  return locked.length;
}

function isChecksumList(value: unknown): value is { readonly package: string; readonly files: Readonly<Record<string, string>> } {
  if (typeof value !== 'object' || value === null || !('package' in value) || !('files' in value)) return false;
  const { package: whole, files } = value;
  return typeof whole === 'string' && typeof files === 'object' && files !== null && Object.values(files).every((hash) => typeof hash === 'string');
}
