/* What each program of these judges has besides its signatures. The C side makes up the values of a call and checks what arrives. */
import { BOOL, MARKER, type Shape } from './shapes.ts';

/** The most parameters. Eight numbers and eight floats go in registers, and the others on the stack. */
export const MOST_PARAMETERS = 12;

/** The position of the result, after those of all parameters. */
export const RESULT = MOST_PARAMETERS;

/** The C code of every program. */
export const C_PRELUDE = `#include <stdarg.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

typedef struct { const void *start; size_t count; } Slice;

static uint64_t state;

static uint64_t random_word(void) {
  // SplitMix64.
  uint64_t z = state += 0x9e3779b97f4a7c15;
  z = (z ^ z >> 30) * 0xbf58476d1ce4e5b9;
  z = (z ^ z >> 27) * 0x94d049bb133111eb;
  return z ^ z >> 31;
}

__attribute__((noinline)) static void random_bytes(void *to, size_t size) {
  for (size_t at = 0; at < size; at++) ((uint8_t *)to)[at] = random_word();
}

static uint32_t random_character(void) {
  uint32_t code = random_word() % 0x10f800;
  return code < 0xd800 ? code : code + 0x800;
}

static uint64_t target[64];

static const void *random_pointer(bool may_be_null) {
  return may_be_null && random_word() % 4 == 0 ? NULL : &target[random_word() % 32];
}

static Slice random_slice(void) { return (Slice){random_pointer(false), random_word() % 32}; }

static bool same_bytes(const void *a, const void *b, size_t size) { return memcmp(a, b, size) == 0; }

// The values of the call that is being tested. A small number is here too as a word, once as it has to arrive and once with
// random bits above it.
static _Alignas(16) uint8_t store[8192];
static const void *places[${RESULT + 1}];
static uint64_t words[${RESULT + 1}], given[${RESULT + 1}];

// How often the function was called and its result checked, and whether that has to be.
static uint32_t calls, results;
static bool has_result;

static uint64_t calls_done, wrong_count;
static bool noticed[1024];

static void begin(uint64_t seed, size_t size) {
  state = seed;
  calls = results = 0;
  has_result = false;
  random_bytes(store, size);
}

static void set_word(uint32_t position, uint64_t value, uint32_t bits) {
  words[position] = value;
  given[position] = (value & (1ull << bits) - 1) | random_word() << bits;
}

__attribute__((noinline)) static void is_wrong(uint32_t signature, uint32_t position, const char *what) {
  noticed[signature] = true;
  if (wrong_count++ >= 20) return;
  if (position == ${RESULT}) fprintf(stderr, "f%u: the result is %s\\n", signature, what);
  else fprintf(stderr, "f%u: the argument %u is %s\\n", signature, position + 1, what);
}

const void *place(uint32_t position) { return places[position]; }
uint64_t wide(uint32_t position) { return given[position]; }

__attribute__((noinline)) void got(uint32_t signature, uint32_t position, uint64_t value) {
  results += position == ${RESULT};
  if (value == words[position]) return;
  char what[96];
  snprintf(what, sizeof what, "%llx, and not %llx", value, words[position]);
  is_wrong(signature, position, what);
}

void done(uint32_t signature) {
  calls_done++;
  if (calls == 1 && results == has_result) return;
  is_wrong(signature, ${RESULT}, "not checked once after one call");
}

// Gives the status of a program that had to make this many calls.
uint8_t finish(uint64_t wanted) {
  if (calls_done == wanted && wrong_count == 0) return 0;
  fprintf(stderr, "%llu of %llu calls were made, and %llu values are wrong\\n", calls_done, wanted, wrong_count);
  return 1;
}
`;

/** The Rattle code of every program. */
export const RATTLE_PRELUDE = `//! Calls C functions. The C side checks every value.

use std::marker::PhantomData;
use std::mem::{MaybeUninit, transmute};
use std::ptr::NonNull;

unsafe extern "C" {
    safe fn place(position: u32) -> *const u8;
    safe fn wide(position: u32) -> u64;
    safe fn got(signature: u32, position: u32, value: u64);
    safe fn done(signature: u32);
    safe fn finish(wanted: u64) -> u8;
}

unsafe fn at<T>(position: u32) -> T {
    unsafe { (place(position) as *const T).read() }
}
`;

/** The result of a function that has none. */
export const NO_RESULT: Shape = { ...MARKER, rattle: '()' };

/** How many bits of a small number count. */
function bitsOf(shape: Shape): number {
  return shape === BOOL ? 1 : shape.size * 8;
}

/** A small number as a word, which has all bits of its register if C believes that those are right. */
export function wordInC(variable: string): string {
  return `(uint64_t)(int64_t)${variable}`;
}

/** The name of the C struct with the values of a signature. */
export function structOf(number: number): string {
  return `struct V${number}`;
}

/** Declares that struct, and writes the C statements that give its values. */
export function valuesInC(number: number, parameters: readonly Shape[], result: Shape): { readonly declaration: string; readonly fill: string } {
  const all = [...parameters.map((shape, position) => ({ shape, name: `a${position}`, position })), ...(result === NO_RESULT ? [] : [{ shape: result, name: 'r', position: RESULT }])];
  const fill = all.map(({ shape, name, position }) => {
    const member = `v->${name}`;
    const word = shape.narrow === undefined ? '' : ` set_word(${position}, ${wordInC(member)}, ${bitsOf(shape)});`;
    return `${shape.fill(member, 0)}${word} places[${position}] = &${member};${position === RESULT ? ' has_result = true;' : ''}`;
  });
  const own = structOf(number);
  return {
    declaration: `${own} { ${all.map(({ shape, name }) => `${shape.declare(name)};`).join(' ')} };\n_Static_assert(sizeof(${own}) <= sizeof store, "the store is too small");`,
    fill: `${own} *v = (void *)store; begin(seed, sizeof *v); ${fill.join(' ')}`,
  };
}

/** The C function that checks a result which Rattle has in memory. */
export function checkInC(number: number, result: Shape): string {
  return `void check${number}(const void *at) { ${structOf(number)} *v = (void *)store; ${result.declare('got')}; memcpy(&got, at, sizeof got); results++; if (!(${result.isSame('got', 'v->r')})) is_wrong(${number}, ${RESULT}, "another"); }`;
}

/** The C functions that check what Rattle has got in memory, and what it gives back, if those aren't small numbers. */
export function checkedInC(number: number, parameters: readonly Shape[], result: Shape): string {
  const cases = parameters.flatMap((shape, position) => {
    if (shape.narrow !== undefined || shape.size === 0) return [];
    return [`case ${position}: { ${shape.declare('own')}; memcpy(&own, at, sizeof own); if (!(${shape.isSame('own', `v->a${position}`)})) is_wrong(${number}, ${position}, "another"); break; }`];
  });
  const arrived = `void arrived${number}(uint32_t position, const void *at) { ${structOf(number)} *v = (void *)store; (void)v; switch (position) { ${cases.join(' ')} default: is_wrong(${number}, position, "one that can't be there"); } }`;
  return [arrived, ...(result === NO_RESULT || result.narrow !== undefined ? [] : [checkInC(number, result)])].join('\n');
}

/** The values of a signature as Rattle gives them to a function. */
export function argumentsInRattle(parameters: readonly Shape[]): string {
  return parameters.map(({ rattle, narrow }, position) => (narrow === undefined ? `at::<${rattle}>(${position})` : narrow.from(`wide(${position}) as ${narrow.bits}`))).join(', ');
}

/** The Rattle statements that make a call and have C check its result. */
export function callInRattle(number: number, call: string, result: Shape): string[] {
  if (result === NO_RESULT) return [`    unsafe { ${call} };`];
  const check = result.narrow === undefined ? `check${number}(&got as *const ${result.rattle} as *const u8);` : `crate::got(${number}, ${RESULT}, ${result.narrow.widen('got')});`;
  return [`    let got: ${result.rattle} = unsafe { ${call} };`, `    ${check}`];
}

/** The declaration of the C function that checks a result, if there is one. */
export function checkImport(number: number, result: Shape): string[] {
  return result === NO_RESULT || result.narrow !== undefined ? [] : [`safe fn check${number}(at: *const u8);`];
}

/** The parts of a Rattle program. */
export interface Parts {
  /** The declarations of its types and of the C functions */
  readonly types: readonly string[];
  readonly imports: readonly string[];
  /** The functions that make the calls, which are named `call` and a number from 0 on */
  readonly calls: readonly string[];
  readonly count: number;
  /** How often each is called */
  readonly rounds: number;
  readonly seed: number;
  /** The C function that tells the status in the end */
  readonly finish?: string;
}

/** The parts of a Rattle program whose functions C calls. */
export interface CalledParts extends Omit<Parts, 'calls'> {
  /** The functions */
  readonly called: readonly string[];
  /** The statements by which C calls them, which use the variable `seed` */
  readonly calls: readonly string[];
}

/** Puts such a program together. Every other round is on a thread that C has started. */
export function calledProgramInRattle({ types, imports, called, calls, count, rounds, seed, finish = 'finish' }: CalledParts): string {
  const round = (number: number): string => ['', `extern "C" fn round${number}() {`, `    let seed: u64 = ${seed * 1_000_000 + number * count};`, ...calls.map((line) => `    ${line}`), '}'].join('\n');
  const numbers = Array.from({ length: rounds }, (_, number) => number);
  const own = ['safe fn entered();', 'safe fn on_new_thread(round: extern "C" fn());'];
  return [
    RATTLE_PRELUDE.replace('//! Calls C functions. The C side checks every value.', '//! Has C call functions. The C side checks every value.'),
    ...types,
    '',
    'unsafe extern "C" {',
    ...[...own, ...imports].map((line) => `    ${line}`),
    '}',
    '',
    ...called,
    ...numbers.map(round),
    '',
    'fn main() -> u8 {',
    ...numbers.map((number) => (number % 2 === 0 ? `    round${number}();` : `    on_new_thread(round${number});`)),
    `    ${finish}(${rounds * count})`,
    '}',
    '',
  ].join('\n');
}

/** Puts a Rattle program together. */
export function programInRattle({ types, imports, calls, count, rounds, seed, finish = 'finish' }: Parts): string {
  const all = Array.from({ length: count }, (_, number) => `        call${number}(round * ${count} + ${seed * 1_000_000 + number});`);
  return [RATTLE_PRELUDE, ...types, '', 'unsafe extern "C" {', ...imports.map((line) => `    ${line}`), '}', '', ...calls, '', 'fn main() -> u8 {', `    for round in 0..${rounds} {`, ...all, '    }', `    ${finish}(${rounds * count})`, '}', ''].join('\n');
}
