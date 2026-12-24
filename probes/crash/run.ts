/* Checks that crash reports and profiles say which function a program was in, and in which line.
 * usage: node probes/crash/run.ts [deep] [lines] [strip] [profile]
 *   deep     a program fails five calls below `main`, and the report of macOS names all functions, in their order
 *   lines    each check of `lines/` fails, and is traced to the line that has a comment with its name
 *   strip    the same for programs without symbols, by their .dSYM alone
 *   profile  the Time Profiler of Instruments names the functions of a program that computes, also by the .dSYM alone
 * With no names it does all of them. It needs the toolchain of this worktree. */
import { spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import { copyFileSync, cpSync, globSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join, relative } from 'node:path';
import { parseArgs } from 'node:util';
import { inParallel } from '../../chain/lib/measure.ts';
import { run, runText } from '../../chain/lib/run.ts';
import { developmentVrc } from '../../chain/toolchain.ts';
import { appleTools } from '../../pins/apple.ts';
import { readPins } from '../../pins/pins.ts';
import type { Counts } from '../../judge/lib/result.ts';
import { REPOSITORY, runSteps, type Step } from '../../judge/lib/steps.ts';
import { crash } from '../lib/reports.ts';

const LEVELS = { dev: [], release: ['--release'] } as const;
type Level = keyof typeof LEVELS;

/** The functions of `deep/` that are active when it fails, from the innermost out. */
const DEEP = ['fifth', 'impl-World::fourth', 'impl-Step-for-World::third', 'second', 'first', 'main'].map((name) => `crash_deep::${name}`);

/** The functions of the runtime, whose symbols are their names in C. */
const RUNTIME = ['rattle_abort', 'rattle_main', 'main'];

/** How many checks there have to be: those that MIR has a place for, by the ends of the files that they are in, and the others. */
const LOCATED = { '.rs': 45, '.rt': 5 } as const;
const UNKNOWN = 4;

/** How the program ends when a check fails: with SIGILL. */
const FAILED = 128 + 4;

const HERE = import.meta.dirname;
const WORK = join(REPOSITORY, 'build/crash');
const PROFILED_SECONDS = 5;
/** How many programs run at once. */
const JOBS = 8;

/** A function that was active when a program ended. */
interface Frame {
  readonly name: string;
  /** Its file and line, unless they aren't known */
  readonly place: string | undefined;
}

/** A program and its debug information. */
interface Built {
  readonly program: string;
  readonly symbols: string;
}

/** A check in `lines/`. */
interface Check {
  readonly name: string;
  /** The file and line of its comment */
  readonly place: string;
  /** Whether MIR has that place */
  readonly isLocated: boolean;
}

/** Builds one of the programs here. */
function build(name: 'deep' | 'lines', level: Level): Built {
  const program = join(WORK, level, `crash_${name}`);
  run(developmentVrc(), ['build', '--manifest', join(HERE, name, 'vrc.json'), '--dsym', '--out', program, ...LEVELS[level]]);
  return { program, symbols: `${program}.dSYM` };
}

/** Makes a copy of a program with no symbols, in a folder where no tool finds its .dSYM by itself. */
function strip({ program, symbols }: Built): Built {
  const folder = join(program, '../stripped');
  const copy = join(folder, basename(program));
  mkdirSync(folder, { recursive: true });
  copyFileSync(program, copy);
  run('xcrun', ['strip', copy]);
  const left = runText(join(appleTools().bin, 'nm'), ['-ap', copy]).split('\n').filter((line) => line.includes('::'));
  if (left.length > 0) throw new Error(`${copy} still has the symbol ${left[0]}`);
  return { program: copy, symbols };
}

/** The name of a function without the hash that its symbol starts with. */
function withoutHash(symbol: string): string {
  return symbol.replace(/^[0-9a-f]{16}\./, '');
}

/** Finds what is at each of these distances from the start of a program: the function there, after those that were inlined there. */
function framesAt(symbols: string, offsets: readonly string[]): Frame[][] {
  if (offsets.length === 0) return [];
  const said = runText('xcrun', ['atos', '-o', symbols, '-arch', 'arm64', '-offset', '-i', '-fullPath', ...offsets]);
  // With `-i` there is an empty line after each of them.
  const parts = said.split(/\n\n+/).map((part) => part.split('\n').map(readFrame));
  if (parts.length !== offsets.length) throw new Error(`atos tells of ${parts.length} places, and not of ${offsets.length}`);
  return parts;
}

/** Reads a line of `atos`, like `NAME (in PROGRAM) (./src/main.rs:7)`. It has the line 0 where none is known. */
function readFrame(line: string): Frame {
  const [, symbol, path, number] = /^(.+) \(in [^()]+\) (?:\(\.\/(.+):(\d+)\)|\+ \d+)$/.exec(line) ?? [];
  if (symbol === undefined) throw new Error(`atos has no name here: ${line}`);
  return { name: withoutHash(symbol), place: number === undefined || number === '0' ? undefined : `${path}:${number}` };
}

// ---- deep

/** Throws unless these are the names of all functions that were active, in their order. */
function requireDeep(names: readonly string[]): number {
  const isNamed = (name: string): boolean => name.includes('::') || RUNTIME.includes(name);
  const unnamed = names.filter((name) => !isNamed(name));
  const own = names.filter((name) => name.startsWith('crash_deep::'));
  if (unnamed.length > 0 || own.join() !== DEEP.join()) throw new Error(`these were active, from the innermost out: ${names.join(', ')}`);
  return names.length;
}

async function checkDeep(): Promise<Counts> {
  let frames = 0;
  for (const level of ['dev', 'release'] as const) {
    const { program } = build('deep', level);
    const found = await crash({ program, args: ['fail'], signal: 'SIGILL', kept: `${program}.ips` });
    frames += requireDeep(found.map(({ symbol = '' }) => withoutHash(symbol)));
  }
  return { frames };
}

// ---- lines

/** Reads the comments in the sources of `lines/`. */
function readChecks(): Check[] {
  const folder = join(HERE, 'lines');
  const files = globSync('**/*.{rs,rt}', { cwd: folder }).toSorted();
  const checks = files.flatMap((file) =>
    readFileSync(join(folder, file), 'utf8').split('\n').flatMap((line, index) => {
      const [, kind, name] = /\/\/ (FAILS|UNKNOWN) (\w+)$/.exec(line) ?? [];
      return name === undefined ? [] : [{ name, place: `${file}:${index + 1}`, isLocated: kind === 'FAILS' }];
    }),
  );
  for (const [end, count] of Object.entries(LOCATED)) {
    const found = checks.filter(({ place, isLocated }) => isLocated && place.includes(`${end}:`)).length;
    if (found !== count) throw new Error(`${found} checks are in files that end with ${end}, and not ${count}`);
  }
  const unknown = checks.filter(({ isLocated }) => !isLocated).length;
  if (unknown !== UNKNOWN) throw new Error(`${unknown} checks have no place in MIR, and not ${UNKNOWN}`);
  return checks;
}

/** Compiles what is loaded into a program to tell where it fails. A report by macOS for each check would take too long. */
function buildCatcher(): string {
  const { clang, sdk } = appleTools();
  const out = join(WORK, 'catch.dylib');
  mkdirSync(WORK, { recursive: true });
  run(clang, ['-isysroot', sdk, `-mmacosx-version-min=${readPins().tools.minimumMacos}`, '-O1', '-Wall', '-Wextra', '-Werror', '-dynamiclib', '-o', out, join(HERE, 'catch.c')]);
  return out;
}

/** Has a check fail. Gives where the program says that it did, and how far each frame in it is from its start. */
async function fail(program: string, catcher: string, name: string): Promise<{ readonly said: string | undefined; readonly offsets: readonly string[] }> {
  const child = spawn(program, [name], { env: { DYLD_INSERT_LIBRARIES: catcher }, stdio: ['ignore', 'pipe', 'pipe'] });
  const parts: Buffer[] = [];
  for (const stream of [child.stdout, child.stderr]) stream.on('data', (part: Buffer) => parts.push(part));
  const [status]: unknown[] = await once(child, 'close');
  const text = Buffer.concat(parts).toString();
  if (status !== FAILED || !text.startsWith('panicked')) throw new Error(`the check ${name} ended with ${String(status)}: ${text}`);
  const said = /^panicked at (.+:\d+):\d+:$/m.exec(text)?.[1];
  return { said, offsets: [...text.matchAll(/^frame (0x[0-9a-f]+)$/gm)].map(([, offset = '']) => offset) };
}

/** Says what is wrong with the frames of a check. The innermost of the program's own that has a line has to have the right one. */
function problemOf({ name, place, isLocated }: Check, said: string | undefined, frames: readonly Frame[]): string | undefined {
  const own = frames.filter((frame) => /^crash_(lines|dialect)::/.test(frame.name));
  const found = own.find((frame) => frame.place !== undefined)?.place;
  const expected = isLocated ? place : undefined;
  // The official compiler has put this into the program, so it doesn't depend on the translator.
  if (said !== expected) return `${name}: the program says ${said}, and its comment is at ${place}`;
  if (found !== expected) return `${name}: atos has ${found}, and not ${expected}`;
  if (!isLocated && own[0]?.name.split('::').at(-1) !== name) return `${name}: atos has the function ${own[0]?.name}`;
  return undefined;
}

/** Checks the lines of a program. */
async function requireLines({ program, symbols }: Built, checks: readonly Check[]): Promise<void> {
  const catcher = buildCatcher();
  const failures = await inParallel(checks, JOBS, ({ name }) => fail(program, catcher, name));
  const frames = framesAt(symbols, failures.flatMap(({ offsets }) => offsets));
  const problems = checks.flatMap((check, index) => {
    const { said, offsets } = failures[index] ?? { said: undefined, offsets: [] };
    return problemOf(check, said, frames.splice(0, offsets.length).flat()) ?? [];
  });
  if (problems.length > 0) throw new Error(`${relative(REPOSITORY, program)}, ${problems.length} of ${checks.length}:\n${problems.join('\n')}`);
}

async function checkLines(): Promise<Counts> {
  const checks = readChecks();
  for (const level of ['dev', 'release'] as const) await requireLines(build('lines', level), checks);
  const located = checks.filter(({ isLocated }) => isLocated).length;
  return { located, unknown: checks.length - located };
}

// ---- strip

async function checkStripped(): Promise<Counts> {
  const checks = readChecks();
  let frames = 0;
  for (const level of ['dev', 'release'] as const) {
    await requireLines(strip(build('lines', level)), checks);
    const { program, symbols } = strip(build('deep', level));
    const found = (await crash({ program, args: ['fail'], signal: 'SIGILL', kept: `${program}.ips` })).filter(({ inline }) => inline !== true);
    // All but the innermost have the address after their call.
    const offsets = found.map(({ imageOffset }, index) => `0x${(index === 0 ? imageOffset : imageOffset - 4).toString(16)}`);
    frames += requireDeep(framesAt(symbols, offsets).flatMap((parts) => parts.map(({ name }) => name)));
  }
  return { checks: checks.length, frames };
}

// ---- profile

/** Records a program that computes, and gives the names of the functions in it. The .dSYM is only there if one is given. */
function profile(program: string, symbols: string | undefined): Set<string> {
  // Instruments records no samples of a program in a folder that macOS protects, like the desktop.
  const folder = mkdtempSync(join(tmpdir(), 'crash-profile-'));
  try {
    const [copy, trace] = [join(folder, basename(program)), join(folder, 'profile.trace')];
    copyFileSync(program, copy);
    if (symbols !== undefined) cpSync(symbols, `${copy}.dSYM`, { recursive: true });
    const record = ['xctrace', 'record', '--template', 'Time Profiler', '--output', trace, '--time-limit', `${PROFILED_SECONDS}s`];
    // It ends with another status than 0 if it had to stop the program.
    const { stdout, stderr } = spawnSync('xcrun', [...record, '--launch', '--', copy, 'compute', String(PROFILED_SECONDS * 2)], { encoding: 'utf8' });
    if (!stdout.includes('Output file saved')) throw new Error(`xctrace has recorded nothing: ${stdout}${stderr}`);
    const table = '/trace-toc/run[@number="1"]/data/table[@schema="time-profile"]';
    const exported = runText('xcrun', ['xctrace', 'export', '--input', trace, '--xpath', table]);
    // Each frame is written out once, and has a number wherever it is again.
    return new Set([...exported.matchAll(/<frame id="\d+" name="([^"]*)"/g)].map(([, name = '']) => withoutHash(name)));
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

function checkProfile(): Counts {
  const built = build('deep', 'release');
  const cases = { 'with symbols': [built.program, undefined], stripped: [strip(built).program, built.symbols] } as const;
  for (const [what, [program, symbols]] of Object.entries(cases)) {
    const names = profile(program, symbols);
    const missing = DEEP.filter((name) => !names.has(name));
    if (missing.length > 0) throw new Error(`the profile of the program ${what} has no ${missing.join(', ')}, but ${[...names].join(', ')}`);
  }
  return { programs: Object.keys(cases).length, functions: DEEP.length };
}

const STEPS: readonly Step[] = [
  { name: 'deep', check: checkDeep },
  { name: 'lines', check: checkLines },
  { name: 'strip', check: checkStripped },
  { name: 'profile', check: checkProfile },
];

const { positionals } = parseArgs({ allowPositionals: true });
const others = positionals.filter((name) => !STEPS.some((step) => step.name === name));
if (others.length > 0) throw new Error(`there is no step ${others.join(', ')}. The steps are ${STEPS.map(({ name }) => name).join(', ')}`);
await runSteps(STEPS.filter(({ name }) => positionals.length === 0 || positionals.includes(name)));
