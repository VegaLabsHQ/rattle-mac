/* One Rattle function with a signature of its own, and the call of it from C. C makes up the values, and checks both what the
 * function has got and what comes back. */
import { checkedInC, NO_RESULT, RESULT, structOf, valuesInC, wordInC } from './prelude.ts';
import type { Shape } from './shapes.ts';
import { parametersInC, type Signature } from './signature.ts';

/** The registers for numbers. A parameter that isn't in one of them has only as many bytes as it needs. */
const NUMBER_REGISTERS = 8;

/** The C code that every program with callbacks has besides the prelude of all programs.
 *
 * `through` stands in for a function of any type. It gives each register that a function has to keep a random value, calls `target`
 * with the arguments as they are, and tells which of them have changed. So it can use neither the stack nor a register with an
 * argument or a result. */
export const CALLBACK_PRELUDE = `
#include <pthread.h>

void *target_of_call;
uint64_t marks[20], kept[20], changed;

__attribute__((naked)) static void through(void) {
  __asm__(
#define EACH_PAIR(DO) DO(x19, x20, 0) DO(x21, x22, 16) DO(x23, x24, 32) DO(x25, x26, 48) DO(x27, x28, 64) DO(x29, x30, 80) DO(d8, d9, 96) DO(d10, d11, 112) DO(d12, d13, 128) DO(d14, d15, 144)
#define KEEP(a, b, at) "stp " #a ", " #b ", [x16, #" #at "]\\n"
#define MARK(a, b, at) "ldp " #a ", " #b ", [x17, #" #at "]\\n"
#define RESTORE(a, b, at) "ldp " #a ", " #b ", [x16, #" #at "]\\n"
#define ADDRESS(to, name) "adrp " #to ", _" #name "@PAGE\\n add " #to ", " #to ", _" #name "@PAGEOFF\\n"
#define COMPARE(own, at) "ldr x9, [x17, #" #at "]\\n eor x9, x9, " #own "\\n orr x10, x10, x9\\n"
#define COMPARE_FLOAT(own, at) "fmov x11, " #own "\\n" COMPARE(x11, at)
    ADDRESS(x16, kept) EACH_PAIR(KEEP)
    ADDRESS(x17, marks) EACH_PAIR(MARK)
    ADDRESS(x16, target_of_call) "ldr x16, [x16]\\n blr x16\\n"
    ADDRESS(x17, marks) "mov x10, #0\\n"
    COMPARE(x19, 0) COMPARE(x20, 8) COMPARE(x21, 16) COMPARE(x22, 24) COMPARE(x23, 32) COMPARE(x24, 40)
    COMPARE(x25, 48) COMPARE(x26, 56) COMPARE(x27, 64) COMPARE(x28, 72) COMPARE(x29, 80)
    COMPARE_FLOAT(d8, 96) COMPARE_FLOAT(d9, 104) COMPARE_FLOAT(d10, 112) COMPARE_FLOAT(d11, 120)
    COMPARE_FLOAT(d12, 128) COMPARE_FLOAT(d13, 136) COMPARE_FLOAT(d14, 144) COMPARE_FLOAT(d15, 152)
    ADDRESS(x16, changed) "str x10, [x16]\\n"
    ADDRESS(x16, kept) EACH_PAIR(RESTORE)
    "ret\\n");
}

// Gives what to call in place of this function.
static void *marked(void *function) {
  target_of_call = function;
  changed = 1;
  random_bytes(marks, sizeof marks);
  return (void *)through;
}

static void check_marks(uint32_t signature) {
  if (changed) is_wrong(signature, ${RESULT}, "right, but a register that has to be kept has changed, or there was no call");
}

void entered(void) { calls++; }

static void *run(void *round) { ((void (*)(void))round)(); return NULL; }

// Calls this on a thread that C has started.
void on_new_thread(void (*round)(void)) {
  pthread_t thread;
  if (pthread_create(&thread, NULL, run, (void *)round) || pthread_join(thread, NULL)) is_wrong(0, ${RESULT}, "missing, since no thread could be started");
}
`;

/** Which parameters C can give random bits above their own: small ones that are sure to have a register to themselves. */
function sloppyPositions(parameters: readonly Shape[]): Set<number> {
  const positions = new Set<number>();
  let registers = 0;
  for (const [position, shape] of parameters.entries()) {
    if (shape.narrow !== undefined && registers < NUMBER_REGISTERS) positions.add(position);
    // This counts some that have none, and a struct may need two or have its address in one.
    registers += shape.size === 0 ? 0 : Math.max(1, Math.min(2, Math.ceil(shape.size / 8)));
  }
  return positions;
}

/** The C code for one signature. */
export function callerInC({ number, parameters, result, way, isSloppy }: Signature): string {
  const { declaration, fill } = valuesInC(number, parameters, result);
  const sloppy = isSloppy ? sloppyPositions(parameters) : new Set<number>();
  const own = parametersInC(parameters).map(([shape, name]) => shape.declare(name));
  const returned = result === NO_RESULT ? 'void' : result.declare('').trim();
  const types = parameters.flatMap((shape, position) => (sloppy.has(position) ? ['uint64_t'] : parametersInC([shape]).map(([part]) => part.declare('').trim())));
  const values = parameters.flatMap((shape, position) => (sloppy.has(position) ? [`given[${position}]`] : shape.isSlice === true ? [`v->a${position}.start`, `v->a${position}.count`] : [`v->a${position}`]));
  // C passes a struct with no bytes too, but as nothing.
  const call = `((${returned} (*)(${types.join(', ') || 'void'}))marked(function))(${values.join(', ')})`;
  const check = result.narrow === undefined ? `check${number}(&r);` : `got(${number}, ${RESULT}, ${wordInC('r')});`;
  return [
    declaration,
    checkedInC(number, parameters, result),
    `${returned} g${number}(${own.join(', ') || 'void'});`,
    `void call${number}(${way === 'name' ? '' : 'void *function, '}uint64_t seed) {`,
    `  ${fill}`,
    ...(way === 'name' ? [`  void *function = (void *)g${number};`] : []),
    ...(result === NO_RESULT ? [`  ${call};`] : [`  ${result.declare('r')} = ${call};`, `  ${check}`]),
    `  check_marks(${number});`,
    `  done(${number});`,
    '}',
  ].join('\n');
}

/** The Rattle code for one signature: what goes among the imports, the function that C calls, and the statement that has C call it. */
export function calledInRattle({ number, parameters, result, way }: Signature): { readonly imports: readonly string[]; readonly called: string; readonly call: string } {
  const returned = result === NO_RESULT ? '' : ` -> ${result.rattle}`;
  const isNamed = way === 'name';
  const type = `extern "C" fn(${parameters.map(({ rattle }) => rattle).join(', ')})${returned}`;
  const arrived = parameters.flatMap(({ narrow, size }, position) => {
    if (size === 0) return [];
    return [narrow === undefined ? `    arrived${number}(${position}, &raw const a${position} as *const u8);` : `    got(${number}, ${position}, ${narrow.widen(`a${position}`)});`];
  });
  const given = result === NO_RESULT ? [] : [`    unsafe { ${result.narrow === undefined ? `at::<${result.rattle}>(${RESULT})` : result.narrow.from(`wide(${RESULT}) as ${result.narrow.bits}`)} }`];
  return {
    imports: [`safe fn call${number}(${isNamed ? '' : `function: ${type}, `}seed: u64);`, `safe fn arrived${number}(position: u32, at: *const u8);`],
    called: [
      ...(isNamed ? ['#[unsafe(no_mangle)]'] : []),
      `extern "C" fn g${number}(${parameters.map(({ rattle }, position) => `a${position}: ${rattle}`).join(', ')})${returned} {`,
      '    entered();',
      ...arrived,
      ...given,
      '}',
    ].join('\n'),
    call: `call${number}(${isNamed ? '' : `g${number}, `}seed + ${number});`,
  };
}
