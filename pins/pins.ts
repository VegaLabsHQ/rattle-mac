/* Reads and changes pins.json, the one place that says which sources and tools this repository trusts. */
import { readFileSync, renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

/** The official source. The tree id covers every byte of it. */
export interface OfficialPin {
  readonly repository: string;
  readonly commit: string;
  readonly tree: string;
}

/** The official compiler, which every right build of the official source gives. */
export interface CompilerPin {
  readonly sha256: string;
}

/** The compiler that `chain/patched.ts` builds of the official source with the patches of `patches/`. */
export interface PatchedPin {
  /** The hash of its source, which the first line of each file that it writes has */
  readonly sourceHash: string;
}

/** A release on GitHub. */
export interface ReleasePin {
  readonly repository: string;
  readonly release: string;
}

/** One file of a release. */
export interface ReleaseFile {
  readonly name: string;
  readonly size: number;
  readonly sha256: string;
}

/** Our own copy of the official source and of the crates it needs. The files are null until `chain/mirror.ts` has uploaded them. */
export interface MirrorPin extends ReleasePin {
  readonly bundle: ReleaseFile | null;
  readonly crates: ReleaseFile | null;
}

/** The archive of the reference pack, and the hash of the list in it that names each file with its own hash. */
export interface PackArchive extends ReleaseFile {
  readonly list: string;
}

/** What an x86-64 computer built from the official source. The archive is null until `chain/pack.ts` has checked it once. */
export interface PackPin extends ReleasePin {
  readonly archive: PackArchive | null;
}

/** A copy of files of Apple's: how many it has, and the hash of the list that names each with its own hash. */
export interface ApplePin {
  readonly files: number;
  readonly sha256: string;
}

/** The versions of the tools that the scripts here compare or look up. */
export interface ToolPins {
  readonly clang: string;
  readonly ld: string;
  readonly sdk: string;
  readonly nightly: string;
  /** The second LLVM, which only gives its opinion */
  readonly llvm: string;
  /** The oldest macOS that anything we build runs on */
  readonly minimumMacos: string;
}

/** The part of pins.json that the scripts here use. */
export interface Pins {
  readonly official: OfficialPin;
  readonly compiler: CompilerPin;
  readonly patched: PatchedPin;
  readonly pack: PackPin;
  readonly tools: ToolPins;
  /** The copy of Apple's tools and of the SDK of macOS */
  readonly apple: ApplePin | null;
  /** The copy of the SDKs of iOS and its simulator */
  readonly ios: ApplePin | null;
  readonly mirror: MirrorPin;
}

type JsonObject = Record<string, unknown>;

const FORMAT = 1;

/** Where pins.json is. */
export const PINS_FILE: string = join(import.meta.dirname, 'pins.json');

function isObject(value: unknown): value is JsonObject {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function objectAt(parent: JsonObject, key: string): JsonObject {
  const value = parent[key];
  if (!isObject(value)) throw new Error(`pins.json: "${key}" must be an object`);
  return value;
}

function textAt(parent: JsonObject, key: string): string {
  const value = parent[key];
  if (typeof value !== 'string' || value === '') throw new Error(`pins.json: "${key}" must be a text that is not empty`);
  return value;
}

function countAt(parent: JsonObject, key: string): number {
  const value = parent[key];
  if (typeof value !== 'number' || !Number.isSafeInteger(value) || value <= 0) throw new Error(`pins.json: "${key}" must be a whole number above 0`);
  return value;
}

function releaseFile(file: JsonObject): ReleaseFile {
  return { name: textAt(file, 'name'), size: countAt(file, 'size'), sha256: textAt(file, 'sha256') };
}

function mirrorFileAt(mirror: JsonObject, key: string): ReleaseFile | null {
  return mirror[key] === null ? null : releaseFile(objectAt(mirror, key));
}

function packArchive(pack: JsonObject): PackArchive | null {
  if (pack['archive'] === null) return null;
  const archive = objectAt(pack, 'archive');
  return { ...releaseFile(archive), list: textAt(archive, 'list') };
}

function applePinAt(raw: JsonObject, key: string): ApplePin | null {
  if (raw[key] === null) return null;
  const pin = objectAt(raw, key);
  return { files: countAt(pin, 'files'), sha256: textAt(pin, 'sha256') };
}

function readRaw(file: string): JsonObject {
  const raw: unknown = JSON.parse(readFileSync(file, 'utf8'));
  if (!isObject(raw) || raw['format'] !== FORMAT) throw new Error(`${file}: "format" must be ${FORMAT}`);
  return raw;
}

/** Reads pins.json and checks the values that the scripts here use. */
export function readPins(file: string = PINS_FILE): Pins {
  const raw = readRaw(file);
  const official = objectAt(raw, 'official');
  const compiler = objectAt(raw, 'compiler');
  const patched = objectAt(raw, 'patched');
  const pack = objectAt(raw, 'pack');
  const tools = objectAt(raw, 'tools');
  const mirror = objectAt(raw, 'mirror');
  return {
    official: { repository: textAt(official, 'repository'), commit: textAt(official, 'commit'), tree: textAt(official, 'tree') },
    compiler: { sha256: textAt(compiler, 'sha256') },
    patched: { sourceHash: textAt(patched, 'sourceHash') },
    pack: { repository: textAt(pack, 'repository'), release: textAt(pack, 'release'), archive: packArchive(pack) },
    tools: { clang: textAt(tools, 'clang'), ld: textAt(tools, 'ld'), sdk: textAt(tools, 'sdk'), nightly: textAt(tools, 'nightly'), llvm: textAt(tools, 'llvm'), minimumMacos: textAt(tools, 'minimumMacos') },
    apple: applePinAt(raw, 'apple'),
    ios: applePinAt(raw, 'ios'),
    mirror: {
      repository: textAt(mirror, 'repository'),
      release: textAt(mirror, 'release'),
      bundle: mirrorFileAt(mirror, 'bundle'),
      crates: mirrorFileAt(mirror, 'crates'),
    },
  };
}

/** Replaces one top-level value of pins.json and leaves the others as they are. */
export function writePin(key: 'apple' | 'ios', value: ApplePin, file?: string): void;
export function writePin(key: 'mirror', value: MirrorPin, file?: string): void;
export function writePin(key: 'pack', value: PackPin, file?: string): void;
export function writePin(key: string, value: ApplePin | MirrorPin | PackPin, file: string = PINS_FILE): void {
  const raw = readRaw(file);
  raw[key] = value;
  const partial = `${file}.partial-${process.pid}`;
  writeFileSync(partial, `${JSON.stringify(raw, null, 2)}\n`);
  renameSync(partial, file);
}
