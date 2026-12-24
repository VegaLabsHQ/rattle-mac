/* Tests of what the random C signatures are made of. Whether the calls are right is checked by `node judge/csig/run.ts`. */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { callbackControl, control } from '../csig/control.ts';
import { generate, SIGNATURES } from '../csig/generate.ts';
import { messages } from '../csig/objc.ts';
import { MOST_PARAMETERS } from '../csig/prelude.ts';
import { readDeclarations } from '../csig/variadic.ts';

test('a seed and a number always give the same program, and others another', () => {
  for (const direction of ['out', 'in'] as const) {
    const texts = [generate(direction, 1, 0, 40), generate(direction, 1, 0, 40), generate(direction, 1, 1, 40), generate(direction, 2, 0, 40)].map(({ rattle, c }) => rattle + c);
    assert.equal(texts[0], texts[1]);
    assert.equal(new Set(texts).size, 3);
  }
});

test('each kind of type is at each position of a program, and in 100 programs 100 times', () => {
  for (const [direction, number] of [['out', 0], ['out', 1], ['out', 2], ['in', 0], ['in', 1]] as const) {
    const { table, variadics, rattle } = generate(direction, 7, number, SIGNATURES);
    let [parameters, results] = [0, 0];
    for (const [kind, row] of table) {
      assert.equal(row.length, MOST_PARAMETERS + 1);
      const [given, returned] = [row.slice(0, -1), row.at(-1) ?? 0];
      // A kind is none of the parameters only if it can't be one.
      const isParameter = given.some((count) => count > 0);
      if (isParameter) assert.ok(given.every((count) => count > 0), `${kind}: ${given.join(' ')}`);
      assert.ok(isParameter || returned > 0, `${kind} is nowhere`);
      parameters += Number(isParameter);
      results += Number(returned > 0);
    }
    assert.ok(parameters > 50 && results > 50, `only ${parameters} kinds of parameters and ${results} of results`);
    if (direction === 'in') {
      // C calls each function once in a round, by its own name or by a pointer that it is given.
      const [all, named] = [/^extern "C" fn g\d+\(/gm, /^#\[unsafe\(no_mangle\)\]\nextern "C" fn g\d+\(/gm].map((form) => rattle.match(form)?.length);
      assert.deepEqual([all, named, variadics.size], [SIGNATURES, SIGNATURES - Math.ceil(SIGNATURES / 3), 0]);
      continue;
    }
    const pointers = rattle.match(/^ {4}let pointer: extern "C" fn/gm) ?? [];
    assert.equal(pointers.length, Math.ceil(SIGNATURES / 3));
    assert.ok(rattle.includes('= pointer3();') && rattle.includes('= f0;'), 'the pointers all come from one place');
    assert.ok(variadics.size > SIGNATURES / 10, `only ${variadics.size} functions take any number of arguments`);
  }
});

test('the programs with chosen calls have all of them', () => {
  assert.equal(messages(1).count, 84);
  assert.equal(messages(1).rattle.match(/link_name = "objc_msgSend"/g)?.length, 84);
  assert.ok(control().count >= 12);
  // 19 of these are the registers that a function has to keep.
  assert.ok(callbackControl().count >= 11 + 19);
});

test('the names and counts of functions are read as clang prints them', () => {
  const printed = [
    'int printf(const char *restrict, ...) __attribute__((format(printf, 1, 2)));',
    'int open(const char *, int, ...) asm("_open");',
    'void syslog(int, const char *, ...) asm("_syslog$DARWIN_EXTSN") __attribute__((format(printf, 2, 3)));',
    '__attribute__((nonnull(2))) extern void dispatch_debug(dispatch_object_t  _Nonnull object, const char * _Nonnull message, ...);',
    'extern void add_all(void (*each)(int, char), struct { int a, b; } *list, void (^block)(int, ...), int last, ...);',
    'int none(...);',
    // These are none.
    'typedef int (*Printer)(const char *, ...);',
    'typedef int Printed(const char *, ...);',
    'extern int (*printer)(const char *, ...);',
    'static inline int own(const char *format, ...) {',
    '    int (*field)(const char *, ...);',
    '- (instancetype _Nonnull)initWithFormat:(NSString * _Nonnull)format, ... __attribute__((format(NSString, 1, 2)));',
    '+ (void)raise:(NSString *)name format:(NSString *)format, ...;',
    'int vprintf(const char *restrict, va_list);',
  ].join('\n');
  assert.deepEqual([...readDeclarations(printed)], [['printf', 1], ['open', 2], ['syslog', 2], ['dispatch_debug', 2], ['add_all', 4], ['none', 0]]);
  assert.throws(() => readDeclarations('int f(int, ...);\nint f(int, int, ...);'), /f is declared in two ways/);
});
