/* Checks that a program of ours can use what a game needs of macOS: a window, Metal, sound, callbacks and generated code.
 * usage: node probes/mac/run.ts [values] [crash] [binary] [window] [--minutes MINUTES]
 *   values   our builds print the same bytes as the build of rustc: structs by value, strings, a device, a clock, generated code
 *   crash    a panic, a stack overflow and a bad read each leave a report that names all functions of ours
 *   binary   the program has no instruction that an M1 lacks, never uses x18, and calls only what Apple has published
 *   window   frames stay regular while a window is resized, moved, hidden and fills the display, and a sine plays meanwhile. It takes
 *            4 minutes unless `--minutes` says more, shows a small window above all others, and can be heard for 5 seconds
 * With no names it does the first three, which show nothing. It needs the toolchain of this worktree. */
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdirSync, writeFileSync } from 'node:fs';
import { basename, join, relative } from 'node:path';
import { text } from 'node:stream/consumers';
import { parseArgs } from 'node:util';
import { inParallel } from '../../chain/lib/measure.ts';
import { run } from '../../chain/lib/run.ts';
import { developmentVrc } from '../../chain/toolchain.ts';
import { buildProgram, LEVELS } from '../../judge/lib/build.ts';
import { isObject, type JsonObject, readObject } from '../../judge/lib/json.ts';
import type { Counts } from '../../judge/lib/result.ts';
import { REPOSITORY, runSteps, type Step } from '../../judge/lib/steps.ts';
import { appleTools } from '../../pins/apple.ts';
import { readPins } from '../../pins/pins.ts';
import { importedNames, privateNames } from '../lib/imports.ts';
import { readMachineCode } from '../lib/objdump.ts';
import { crash, type CrashRequest } from '../lib/reports.ts';

type Level = (typeof LEVELS)[number];

const HERE = import.meta.dirname;
const WORK = join(REPOSITORY, 'build/mac');
const MANIFEST = join(HERE, 'vrc.json');
const NAME = 'mac_probe';

// ---- Building

/** Builds the program with our compiler. Its app is in the same folder. */
async function build(level: Level): Promise<string> {
  const out = join(WORK, level, NAME);
  await buildProgram({ manifest: MANIFEST, level, out });
  return out;
}

/** The flags that clang compiles C for our programs with. */
function clangFlags(): string[] {
  const { sdk } = appleTools();
  return ['-isysroot', sdk, `-mmacosx-version-min=${readPins().tools.minimumMacos}`, '-O2', '-Wall', '-Wextra', '-Werror'];
}

/** Builds the same source with rustc, from what the manifest says. */
function buildWithRustc(): string {
  const { link, crates } = readObject(MANIFEST);
  if (!isObject(link) || !Array.isArray(link['c']) || !Array.isArray(link['frameworks']) || !Array.isArray(crates) || !isObject(crates[0])) throw new Error(`${MANIFEST} has no crate, no C file or no framework`);
  const { root, edition } = crates[0];
  const folder = join(WORK, 'rustc');
  mkdirSync(folder, { recursive: true });
  const objects = link['c'].map((file) => {
    const object = join(folder, `${basename(String(file))}.o`);
    run(appleTools().clang, [...clangFlags(), '-c', join(HERE, String(file)), '-o', object]);
    return object;
  });
  const out = join(folder, NAME);
  // A message is declared once for each list of types that it is sent with, which rustc warns of.
  const flags = ['--edition', String(edition), '-O', '-C', 'panic=abort', '-C', 'debug-assertions=on', '-D', 'warnings', '-A', 'clashing_extern_declarations'];
  run('rustc', [...flags, ...objects.map((object) => `-Clink-arg=${object}`), ...link['frameworks'].map((name) => `-lframework=${String(name)}`), join(HERE, String(root)), '-o', out]);
  return out;
}

// ---- values

/** What `echo.c` gives back for what `values.rs` sends, by hand. The first is `1.5, -2.25`, which come back as `-2.25 * 3, 1.5 - 3`. */
const ECHOES = [
  '2 x f64: Two(-6.75, -1.5)',
  '4 x f64: Four(0.30000000000000004, 1e300, -6.75, -1.5)',
  '16 bytes: Two(36, 8)',
  '24 bytes: Three(39, 9, 33)',
  '32 bytes: Four(42, 10, 36, 8)',
  '48 bytes: Six(48, 12, 42, 10, 36, 8)',
  'NSString: Rattle \u{D55C}\u{AE00} \u{1F980} RATTLE \u{D55C}\u{AE00} \u{1F980}',
  'a class: NSProcessInfo',
  'NSProcessInfo: the uptime is between two readings of the clock: true',
  'generated code: [42, 43]',
];

/** What depends on the computer, but has to be something. Without a display, macOS gives zeros for the first. */
const PRESENT = [/^NSScreen: 0\.0 0\.0 [1-9]\d*\.0 [1-9]\d*\.0$/m, /^Metal: (?!no device$).+$/m];

async function checkValues(): Promise<Counts> {
  const bytes = run(buildWithRustc(), ['values']);
  const expected = bytes.toString();
  const lines = expected.trimEnd().split('\n');
  const missing = ECHOES.filter((line) => !lines.includes(line));
  if (missing.length > 0) throw new Error(`the build of rustc doesn't print this:\n${missing.join('\n')}\nbut this:\n${expected}`);
  const absent = PRESENT.filter((pattern) => !pattern.test(expected));
  if (absent.length > 0) throw new Error(`there is no display or no device, since ${absent.join(' and ')} is not in this:\n${expected}`);
  for (const level of LEVELS) {
    const own = run(await build(level), ['values']);
    if (!own.equals(bytes)) throw new Error(`at ${level} the program prints this:\n${own.toString()}\nand the build of rustc this:\n${expected}`);
  }
  return { lines: lines.length, builds: LEVELS.length };
}

// ---- crash

/** The functions of the runtime, whose symbols are their names in C, and the one of `echo.c`. */
const IN_C = ['rattle_abort', 'on_fault', 'run_thread', 'rattle_main', 'main', 'call_back'];

/** macOS writes no report of a program that fails while it has five others to write. Other programs may fail meanwhile too. */
const MOST_CRASHES_AT_ONCE = 3;

/** What has to be on the stack of the thread that failed, from the innermost out. */
interface Stack {
  /** What starts the names of the innermost frames, if those aren't of the functions in `crash.rs` */
  readonly first: readonly string[];
  /** The functions in `crash.rs` */
  readonly own: readonly string[];
  /** The outermost frames. An optimizer may have put `rattle_main` into `main`, so it doesn't count */
  readonly last: readonly string[];
}

const FAILURES: Readonly<Record<string, Stack & { readonly signal: NodeJS.Signals }>> = {
  panic: { signal: 'SIGILL', first: ['rattle_abort', 'core::panicking::'], own: ['index_too_far', 'called_by_c', 'panic_below_c', 'fail'], last: [`${NAME}::main`, 'main'] },
  overflow: { signal: 'SIGTRAP', first: ['rattle_abort', 'on_fault'], own: ['descend', 'start_descent'], last: ['std::thread::run', 'run_thread'] },
  read: { signal: 'SIGSEGV', first: [], own: ['read_at', 'read_after_the_end', 'fail'], last: [`${NAME}::main`, 'main'] },
};

/** Has the program fail in a way, and checks that the report names each function of ours. Gives how many frames it has. */
async function checkCrash(request: CrashRequest, { first, own, last }: Stack): Promise<number> {
  // clang moves the part of a function that seldom runs to one with the same name and `.cold.1`.
  const names = (await crash(request)).map(({ symbol = '?' }) => symbol.replace(/^[0-9a-f]{16}\./, '').replace(/\.cold\.\d+$/, ''));
  const problem = (what: string): Error => new Error(`${request.args.join(' ')} of ${relative(REPOSITORY, request.program)}: ${what}. These were active, from the innermost out:\n${names.join('\n')}`);
  const unnamed = names.filter((name) => !name.includes('::') && !IN_C.includes(name));
  if (unnamed.length > 0) throw problem(`${unnamed.length} frames have no name of ours, such as ${unnamed[0]}`);
  // What C calls is a part of a function, and a closure too. A release may have put a closure into who calls it. A function that calls
  // itself is there many times.
  const parts = names.filter((name) => name.startsWith(`${NAME}::crash::`)).map((name) => name.split('::').slice(2));
  const found = parts.filter(([, part]) => !part?.startsWith('closure')).map(([name = '']) => name).filter((name, index, all) => name !== all[index - 1]);
  if (found.join() !== own.join()) throw problem(`the functions of ours are ${found.join(', ')}, and not ${own.join(', ')}`);
  const wrong = first.find((start, index) => names[index]?.startsWith(start) !== true);
  if (wrong !== undefined) throw problem(`the innermost frames don't start with ${first.join(', ')}`);
  const outermost = names.filter((name) => name !== 'rattle_main').slice(-last.length);
  if (outermost.join() !== last.join()) throw problem(`the outermost frames are ${outermost.join(', ')}, and not ${last.join(', ')}`);
  return names.length;
}

async function checkCrashes(): Promise<Counts> {
  const requests: { readonly request: CrashRequest; readonly stack: Stack }[] = [];
  for (const level of LEVELS) {
    const program = await build(level);
    for (const [way, { signal, ...stack }] of Object.entries(FAILURES)) requests.push({ request: { program, args: ['crash', way], signal, kept: join(WORK, level, `${way}.ips`) }, stack });
  }
  // One that fails says so, and the others go on.
  const ends = await inParallel(requests, MOST_CRASHES_AT_ONCE, async ({ request, stack }) => {
    try {
      return await checkCrash(request, stack);
    } catch (error) {
      return String(error);
    }
  });
  const problems = ends.filter((end) => typeof end === 'string');
  if (problems.length > 0) throw new Error(problems.join('\n'));
  return { reports: ends.length, frames: ends.reduce<number>((sum, end) => sum + Number(end), 0) };
}

// ---- binary

/** What is wrong with a program, by the kind of the problem. */
function problemsOf(program: string): { readonly counts: Counts; readonly problems: Readonly<Record<'reserved' | 'newer' | 'private', readonly string[]>> } {
  const { instructions, unknown, reserved } = readMachineCode(program);
  const names = importedNames(program);
  return { counts: { instructions, names: names.length }, problems: { reserved, newer: unknown, private: privateNames(names) } };
}

/** Checks that each file in `wrong/` is found to have its problems, and no others. */
function checkWrongFiles(): number {
  const files = { 'reserved.s': ['reserved', 'reserved'], 'newer.s': ['newer'], 'private.c': ['private', 'private', 'private'] };
  mkdirSync(WORK, { recursive: true });
  for (const [file, kinds] of Object.entries(files)) {
    const object = join(WORK, `${file}.o`);
    run(appleTools().clang, [...clangFlags(), '-c', join(HERE, 'wrong', file), '-o', object]);
    const found = Object.entries(problemsOf(object).problems).flatMap(([name, problems]) => problems.map(() => name));
    if (found.join() !== kinds.join()) throw new Error(`${file} should have the problems ${kinds.join(', ')}, and these were found: ${found.join(', ') || 'nothing'}`);
  }
  return Object.keys(files).length;
}

async function checkBinary(): Promise<Counts> {
  const sum: Record<string, number> = { 'wrong files': checkWrongFiles() };
  for (const level of LEVELS) {
    const program = await build(level);
    const { counts, problems } = problemsOf(program);
    const found = Object.entries(problems).flatMap(([kind, all]) => all.map((problem) => `${kind}: ${problem}`));
    if (found.length > 0) throw new Error(`${relative(REPOSITORY, program)} has ${found.length} problems:\n${found.slice(0, 20).join('\n')}`);
    for (const [name, count] of Object.entries(counts)) sum[name] = (sum[name] ?? 0) + count;
  }
  return sum;
}

// ---- window

/** Both write what they find to the standard error. Metal then goes on, so that all of it is there. */
const CHECKERS = {
  MTL_DEBUG_LAYER: '1',
  MTL_DEBUG_LAYER_ERROR_MODE: 'nslog',
  MTL_DEBUG_LAYER_WARNING_MODE: 'nslog',
  DYLD_INSERT_LIBRARIES: '/Applications/Xcode.app/Contents/Developer/usr/lib/libMainThreadChecker.dylib',
};
/** What Metal writes at the start if it checks. */
const METAL_CHECKS = 'Metal API Validation Enabled';
/** What each checker says of a mistake that `misuse` makes. */
const MISTAKES = { thread: 'Main Thread Checker: UI API called on a background thread', metal: 'Cannot create buffer of zero length' };

/** For how many seconds each step goes on before the last one. */
const PLAN = { idle: 60, resize: 10, drag: 10, minimize: 4, cover: 4, 'full-screen': 8 };
/** How long all of these take, with the time that the window needs to get back to its place. */
const PLAN_SECONDS = 115;
/** What AppKit has to say once in a step. It shows that the window went through that. */
const NOTICES = {
  resize: ['windowWillStartLiveResize:', 'windowDidEndLiveResize:'],
  minimize: ['windowDidMiniaturize:'],
  'full-screen': ['windowDidEnterFullScreen:', 'windowDidExitFullScreen:'],
};
/** For how many milliseconds the window may be seen before its first frame, and after its last one. AppKit tells late of both. Nobody
 * notices a picture that comes within a tenth of a second. */
const MOST_STILL = 100;
/** The periods of the displays that there are: 240 and 30 frames per second, in milliseconds */
const PERIODS = [4, 34] as const;
/** How much the memory may change while nothing happens. */
const MOST_MEMORY_CHANGE = 0.01;
/** How much more it may be after all steps than before them. One frame of the full screen would add a fifth. */
const MOST_MEMORY_LEFT = 0.05;
/** No program with a window and Metal has less than these bytes. */
const LEAST_MEMORY = 10e6;
/** The system gives back what the frames of the full screen had within this many seconds. */
const SETTLED_SECONDS = 60;
/** The queue has no time for the first blocks, while it starts. */
const MOST_UNTIMED_BLOCKS = 200;
/** Whoever works on the computer may hide the window for a moment. */
const LEAST_SEEN = 0.95;
const LEAST_SEEN_FULL_SCREEN = 0.8;

interface Said {
  readonly status: number | null;
  readonly output: string;
  readonly messages: readonly string[];
}

/** Runs the program with both checkers, and gives what those have found. */
async function runChecked(program: string, args: readonly string[]): Promise<Said> {
  const child = spawn(program, args, { env: { ...process.env, ...CHECKERS }, stdio: ['ignore', 'pipe', 'pipe'] });
  const [output, errors, [status]] = await Promise.all([text(child.stdout), text(child.stderr), once(child, 'close')]);
  const lines = errors.split('\n').filter((line) => line.trim() !== '');
  if (!lines.some((line) => line.includes(METAL_CHECKS)) && args[0] !== 'misuse') throw new Error(`Metal didn't check:\n${errors}`);
  return { status, output, messages: lines.filter((line) => !line.includes(METAL_CHECKS)) };
}

/** Reads the lines of the program that are JSON. */
function readLines(output: string): JsonObject[] {
  return output.split('\n').filter((line) => line.startsWith('{')).map((line): unknown => JSON.parse(line)).filter(isObject);
}

/** Checks that the checkers would find something, and that late frames are noticed. */
async function checkMistakes(program: string): Promise<number> {
  for (const [what, expected] of Object.entries(MISTAKES)) {
    const { messages } = await runChecked(program, ['misuse', what]);
    if (!messages.some((line) => line.includes(expected))) throw new Error(`no checker has found the mistake "${what}":\n${messages.join('\n')}`);
  }
  const { output } = await runChecked(program, ['window', 'stall=2']);
  const stall = readLines(output).find((line) => line['step'] === 'stall');
  if (stall?.['seen'] === 0) throw new Error('the window could not be seen at all. The display has to be on, and the screen unlocked');
  if (!(Number(stall?.['late']) > 0) || stall?.['late'] !== stall?.['intervals']) throw new Error(`all frames of this step are late, and it doesn't say so: ${JSON.stringify(stall)}`);
  return Object.keys(MISTAKES).length + 1;
}

/** Finds what is wrong with what the window has gone through, from the lines that the program wrote. */
function windowProblems(lines: readonly JsonObject[]): string[] {
  const problems: string[] = [];
  const need = (isRight: boolean, problem: string): void => void (isRight || problems.push(problem));
  const numberOf = (line: JsonObject | undefined, field: string): number => (typeof line?.[field] === 'number' ? line[field] : Number.NaN);
  const step = (name: string): JsonObject | undefined => lines.find((line) => line['step'] === name);

  const total = lines.find((line) => 'frames' in line);
  need(numberOf(total, 'completed') === numberOf(total, 'frames') && numberOf(total, 'failed') === 0, `not all frames completed: ${JSON.stringify(total)}`);
  need(numberOf(total, 'onOtherThreads') === 2 * numberOf(total, 'frames'), `Metal calls two blocks for each frame, and never on the first thread: ${JSON.stringify(total)}`);
  need(numberOf(total, 'withoutDrawable') === 0, `the layer had nothing to draw into: ${JSON.stringify(total)}`);
  const period = numberOf(total, 'period');
  need(period > PERIODS[0] && period < PERIODS[1], `no display has a period of ${period} ms`);

  for (const name of [...Object.keys(PLAN), 'rest']) {
    const own = step(name);
    const late = lines.filter((line) => line['lateDuring'] === name);
    need(numberOf(own, 'still') <= MOST_STILL, `the picture stood still while the window could be seen: ${JSON.stringify(own)}`);
    need(numberOf(own, 'late') === 0 && numberOf(own, 'intervals') > 0, `frames were more than three periods apart: ${JSON.stringify([own, ...late.slice(0, 10)])}`);
    const [seen, hidden] = [numberOf(own, 'seen'), numberOf(own, 'hidden')];
    if (name === 'minimize' || name === 'cover') need(hidden > PLAN[name] / 2, `the window was never hidden: ${JSON.stringify(own)}`);
    // On its way to the space of its own, the window is hidden for a moment.
    else need(seen / (seen + hidden) > (name === 'full-screen' ? LEAST_SEEN_FULL_SCREEN : LEAST_SEEN), `somebody has hidden the window, so this says too little: ${JSON.stringify(own)}`);
  }
  need(numberOf(step('close'), 'still') <= MOST_STILL && numberOf(step('close'), 'late') === 0, `the picture stood still while the window closed: ${JSON.stringify(step('close'))}`);
  need(numberOf(step('resize'), 'sizes') > 1, 'the frames had one size while the window was resized');

  // AppKit tells of a live resize for the full screen too, so what it said counts for the step that it was in.
  const noticed = (during: string, name: string): number => numberOf(lines.find((line) => line['notice'] === name && line['during'] === during), 'count');
  for (const [during, name] of Object.entries(NOTICES)) for (const one of name) need(noticed(during, one) === 1, `${one} came ${noticed(during, one)} times during ${during}`);
  need(noticed('drag', 'windowDidMove:') > PLAN.drag * 10, `the window has moved ${noticed('drag', 'windowDidMove:')} times`);

  const sound = lines.find((line) => 'blocks' in line);
  need(numberOf(sound, 'peak') > numberOf(sound, 'loudness') * 0.9 && numberOf(sound, 'gaps') === 0, `the sound had gaps or was not there: ${JSON.stringify(sound)}`);
  need(numberOf(sound, 'timed') > numberOf(sound, 'blocks') - MOST_UNTIMED_BLOCKS, `the queue didn't tell whether the sound had gaps: ${JSON.stringify(sound)}`);

  const memory = (during: string): readonly number[] => lines.filter((line) => line['during'] === during && numberOf(line, 'second') >= SETTLED_SECONDS).map((line) => numberOf(line, 'memory'));
  const [before = Number.NaN] = memory('idle');
  const [first = Number.NaN, ...others] = memory('rest');
  const change = Math.max(...others.map((bytes) => Math.abs(bytes - first))) / first;
  need(before > LEAST_MEMORY && change <= MOST_MEMORY_CHANGE, `the memory has changed by ${(change * 100).toFixed(1)}% from ${first} bytes while nothing happened`);
  need(first <= before * (1 + MOST_MEMORY_LEFT), `the steps have left ${first} bytes of memory, after ${before} before them`);
  return problems;
}

async function checkWindow(minutes: number): Promise<Counts> {
  const program = join(await build('O3'), '../Mac Probe.app/Contents/MacOS', NAME);
  const mistakes = await checkMistakes(program);
  const plan = { ...PLAN, rest: Math.max(SETTLED_SECONDS * 1.5, Math.round(minutes * 60 - PLAN_SECONDS)) };
  const { status, output, messages } = await runChecked(program, ['window', ...Object.entries(plan).map(([step, seconds]) => `${step}=${seconds}`)]);
  writeFileSync(join(WORK, 'window.txt'), `${output}\n${messages.join('\n')}`);
  process.stdout.write(output);
  const lines = readLines(output);
  const problems = windowProblems(lines);
  const reached = Math.max(0, ...lines.filter((line) => line['during'] === 'rest').map((line) => Number(line['second'])));
  if (reached < plan.rest) problems.push(`the window was closed after ${reached} of the last ${plan.rest} seconds`);
  if (status !== 0) problems.push(`the program ended with ${status}`);
  if (messages.length > 0) problems.push(`the checkers wrote ${messages.length} lines:\n${messages.slice(0, 20).join('\n')}`);
  if (problems.length > 0) throw new Error(problems.join('\n'));
  const frames = Number(lines.find((line) => 'frames' in line)?.['frames']);
  return { mistakes, frames, minutes: Math.round((PLAN_SECONDS + plan.rest) / 60) };
}

const { positionals, values } = parseArgs({ allowPositionals: true, options: { minutes: { type: 'string', default: '4' } } });
const minutes = Number(values.minutes);
if (!(minutes > 0)) throw new Error(`--minutes needs a number, and not ${values.minutes}`);
const STEPS: readonly (Step & { readonly isSilent: boolean })[] = [
  { name: 'values', check: checkValues, isSilent: true },
  { name: 'crash', check: checkCrashes, isSilent: true },
  { name: 'binary', check: checkBinary, isSilent: true },
  { name: 'window', check: () => checkWindow(minutes), isSilent: false },
];
const others = positionals.filter((name) => !STEPS.some((step) => step.name === name));
if (others.length > 0) throw new Error(`there is no step ${others.join(', ')}. The steps are ${STEPS.map(({ name }) => name).join(', ')}`);
developmentVrc();
await runSteps(STEPS.filter(({ name, isSilent }) => (positionals.length === 0 ? isSilent : positionals.includes(name))));
