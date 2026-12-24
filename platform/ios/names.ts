/* Which functions of the system a library calls, and whether the SDK of its platform has each in a public header. Apple refuses an app
 * that calls others. */
import { spawnSync } from 'node:child_process';
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { run, runText } from '../../chain/lib/run.ts';
import { appleTools } from '../../pins/apple.ts';

/** What clang is told of a platform. */
export interface Platform {
  /** Its flag for the platform and the oldest system */
  readonly flag: string;
  readonly sdk: string;
}

const RUNTIME = join(import.meta.dirname, '../../runtime');

/** The headers with what LLVM calls on its own, such as `memset` and `fmod`. */
const HEADERS = ['math.h', 'string.h', 'strings.h'];

/** What clang calls to check the stack of any program in C. No header has them. */
const CHECKS_OF_STACK: readonly string[] = ['___chkstk_darwin', '___stack_chk_fail', '___stack_chk_guard'];

/** The symbols of the functions that copy and check the size. The headers of `secure/` have clang call them in place of `memcpy` and others,
 * by names of its own such as `__builtin___memcpy_chk`. */
function checkedCopies(sdk: string): string[] {
  const folder = join(sdk, 'usr/include/secure');
  const text = readdirSync(folder).map((name) => readFileSync(join(folder, name), 'utf8')).join('');
  return [...text.matchAll(/\b__builtin___(\w+_chk)\b/g)].map(([, name]) => `___${name}`);
}

/** The symbols that an object or an archive takes from elsewhere. */
export function wantedSymbols(file: string): string[] {
  const lines = runText(join(appleTools().bin, 'nm'), ['-u', file]).split('\n');
  return [...new Set(lines.filter((line) => line.startsWith('_')))].toSorted();
}

/** The headers of the system that the runtime includes. */
function runtimeHeaders(): string[] {
  const files = readdirSync(RUNTIME).filter((name) => /\.[ch]$/.test(name));
  return files.flatMap((name) => [...readFileSync(join(RUNTIME, name), 'utf8').matchAll(/^#include <(.+)>$/gm)].map(([, header]) => header ?? ''));
}

/** Gives those of the symbols that no public header has for this platform and its oldest system. It writes C files to a folder.
 *
 * Clang compiles a program that has the address of each function. So what the headers say of a function counts too: which symbol it
 * really is, that it isn't for this platform, or that it is newer than the oldest system. */
export function privateSymbols(symbols: readonly string[], { flag, sdk }: Platform, folder: string): string[] {
  // A header may ask for one version of a function, as in `realpath$DARWIN_EXTSN`.
  const names = new Map(symbols.map((symbol) => [symbol.slice(1).replace(/\$.*$/, ''), symbol]));
  const includes = [...new Set([...HEADERS, ...runtimeHeaders()])].map((header) => `#if __has_include(<${header}>)\n#include <${header}>\n#endif\n`).join('');
  const source = join(folder, 'names.c');
  const flags = [flag, '-isysroot', sdk, '-Werror=unguarded-availability', '-Wno-deprecated-declarations', '-ferror-limit=0'];
  const write = (all: Iterable<string>): void => writeFileSync(source, `${includes}const void *const all[] = {\n${[...all].map((name) => `    (const void *)&${name},\n`).join('')}};\n`);

  write(names.keys());
  const { stderr, error } = spawnSync(appleTools().clang, [...flags, '-fsyntax-only', source], { encoding: 'utf8' });
  if (error !== undefined) throw error;
  const refused = new Set<string>();
  for (const [line, name] of stderr.matchAll(/ error: .*?'(\w+)'.*$/gm)) {
    if (name === undefined || !names.has(name)) throw new Error(`clang refuses more than names: ${line}`);
    refused.add(name);
  }

  const left = [...names.keys()].filter((name) => !refused.has(name));
  write(left);
  const object = join(folder, 'names.o');
  run(appleTools().clang, [...flags, '-c', source, '-o', object]);
  const known = new Set([...wantedSymbols(object), ...CHECKS_OF_STACK, ...checkedCopies(sdk)]);
  return symbols.filter((symbol) => !known.has(symbol));
}
