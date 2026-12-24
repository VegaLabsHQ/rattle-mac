/* The functions of macOS that take any number of arguments, with how many of those have names. A declaration in Rattle can't say
 * it, and a call that doesn't know it gives such a function its arguments in the wrong places.
 * usage: node judge/csig/variadic.ts   writes vrc/config/variadic.json anew, after the SDK in pins.json has changed */
import { writeFileSync } from 'node:fs';
import { runText } from '../../chain/lib/run.ts';
import { systemVariadics, VARIADICS_FILE } from '../../chain/lib/translator.ts';
import { appleTools } from '../../pins/apple.ts';
import type { Counts } from '../lib/result.ts';

/** Headers that together declare what a program can call without asking for a library of its own, and the frameworks of an app. */
const HEADERS = [
  ...['asl', 'copyfile', 'dirent', 'dlfcn', 'err', 'fcntl', 'fmtmsg', 'langinfo', 'libproc', 'locale', 'monetary', 'ndbm', 'netdb', 'notify', 'poll', 'printf', 'pthread', 'pwd', 'readline/history', 'sandbox', 'semaphore', 'signal', 'spawn', 'sqlite3', 'stdio', 'stdlib', 'string', 'syslog', 'time', 'ulimit', 'unistd', 'utmpx', 'wchar', 'xlocale', 'zlib'],
  ...['ioctl', 'ipc', 'mman', 'msg', 'random', 'sem', 'shm', 'socket', 'syscall', 'sysctl', 'time', 'uio', 'wait', 'xattr'].map((name) => `sys/${name}`),
  ...['activity', 'log', 'signpost', 'trace'].map((name) => `os/${name}`),
  ...['dispatch/dispatch', 'IOKit/IOKitLib', 'IOKit/hid/IOHIDLib', 'mach/mach', 'malloc/malloc', 'objc/message', 'objc/runtime', 'xlocale/_monetary', 'xlocale/_stdio', 'xlocale/_wchar', 'xpc/xpc'],
].map((name) => `${name}.h`);
const FRAMEWORKS = ['Accelerate', 'AppKit', 'AudioToolbox', 'AVFoundation', 'Carbon', 'CoreAudio', 'CoreFoundation', 'CoreGraphics', 'CoreMIDI', 'CoreText', 'CoreVideo', 'Foundation', 'GameController', 'ImageIO', 'Metal', 'MetalKit', 'Network', 'QuartzCore', 'Security', 'SystemConfiguration', 'WebKit'];

/** Where the parenthesis is that this one closes. */
function openingOf(text: string, closing: number): number {
  let depth = 0;
  for (let at = closing; at >= 0; at--) {
    if (text[at] === ')') depth++;
    else if (text[at] === '(' && --depth === 0) return at;
  }
  throw new Error(`a parenthesis is missing in: ${text}`);
}

/** How many parameters a list has before the `...` at its end. */
function countNamed(list: string): number {
  let [depth, count] = [0, 0];
  for (const sign of list) {
    if ('([{'.includes(sign)) depth++;
    else if (')]}'.includes(sign)) depth--;
    else if (sign === ',' && depth === 0) count++;
  }
  return count;
}

/** Finds the functions that take any number of arguments among declarations as clang prints them, one in each line. */
export function readDeclarations(printed: string): Map<string, number> {
  const found = new Map<string, number>();
  for (const line of printed.split('\n')) {
    // What starts further to the right is a field, and the last two are the methods of a class.
    if (/^(?:\s|typedef |static |[-+] ?\()/.test(line)) continue;
    for (const { index: end } of line.matchAll(/\.\.\.\)/g)) {
      const start = openingOf(line, end + '...'.length);
      // The list of a pointer to a function has a parenthesis before it, and no name.
      const name = /\w+$/.exec(line.slice(0, start))?.[0];
      if (name === undefined) continue;
      // The linker may know it by another name than the source does.
      const symbol = /\basm\("_([^"$]+)/.exec(line)?.[1] ?? name;
      const count = countNamed(line.slice(start + 1, end));
      if ((found.get(symbol) ?? count) !== count) throw new Error(`${symbol} is declared in two ways`);
      found.set(symbol, count);
    }
  }
  return found;
}

/** Reads what the pinned SDK declares. */
function readSdk(): Map<string, number> {
  const { clang, sdk } = appleTools();
  const includes = [...HEADERS, ...FRAMEWORKS.map((name) => `${name}/${name}.h`)].map((header) => `#include <${header}>\n`).join('');
  // The oldest system that a program runs on has fewer functions, but none that takes other arguments.
  const printed = runText(clang, ['-isysroot', sdk, '-x', 'objective-c', '-w', '-fsyntax-only', '-Xclang', '-ast-print', '-'], { input: includes });
  return readDeclarations(printed);
}

/** Fails unless the file has just what the SDK declares. */
export function checkVariadics(): Counts {
  const [listed, declared] = [systemVariadics(), readSdk()];
  const wrong = [...new Set([...listed.keys(), ...declared.keys()])].filter((name) => listed.get(name) !== declared.get(name));
  if (wrong.length > 0) throw new Error(`${VARIADICS_FILE} is not what the SDK declares of ${wrong.join(', ')}. Run: node judge/csig/variadic.ts`);
  return { functions: listed.size };
}

if (import.meta.main) {
  const functions = Object.fromEntries([...readSdk()].toSorted(([a], [b]) => (a < b ? -1 : 1)));
  writeFileSync(VARIADICS_FILE, `${JSON.stringify({ format: 1, functions }, null, 2)}\n`);
  console.log(`${VARIADICS_FILE} has ${Object.keys(functions).length} functions`);
}
