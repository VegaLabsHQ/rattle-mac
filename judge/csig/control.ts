/* Calls C functions by declarations that are wrong on purpose, and has C call functions that are. If a judge of this folder didn't
 * notice what then arrives, it would notice no wrong call. */
import { CALLBACK_PRELUDE, calledInRattle, callerInC } from './callback.ts';
import { C_PRELUDE, calledProgramInRattle, NO_RESULT, programInRattle } from './prelude.ts';
import { array, F32, F64, INTEGERS, type Shape, SLICES, Types, WIDE } from './shapes.ts';
import { inC, inRattle, type Signature } from './signature.ts';

/** The parameters of a function in C, and as many others that may look like them. None is passed by its address, since C would then
 * read memory at whatever it takes for that. */
interface Mistake {
  readonly what: string;
  readonly parameters: readonly Shape[];
  readonly mistaken: readonly Shape[];
  /** How many of them have names, if C takes any number of arguments */
  readonly named?: number;
}

/** How often each function is called. By chance a few values may arrive right. */
const ROUNDS = 16;

const [U8, , U16, , U32, , U64] = INTEGERS as [Shape, Shape, Shape, Shape, Shape, Shape, Shape];
const [U128] = WIDE as [Shape];
const [SLICE] = SLICES as [Shape];

/** Enough for all registers of a kind. */
const EIGHT_WORDS: readonly Shape[] = Array.from({ length: 8 }, () => U64);
const EIGHT_FLOATS: readonly Shape[] = EIGHT_WORDS.map(() => F64);

function mistakes(types: Types): Mistake[] {
  const struct = (...fields: Shape[]): Shape => types.struct(fields);
  return [
    { what: 'random bits above a small number', parameters: [U8], mistaken: [U32] },
    { what: 'random bits above a number of 16 bits', parameters: [U16], mistaken: [U32] },
    { what: 'a number for a float', parameters: [F32], mistaken: [U32] },
    { what: 'numbers for a struct of floats', parameters: [struct(F32, F32)], mistaken: [struct(U32, U32)] },
    { what: 'floats for a struct with a number', parameters: [struct(F32, F32, U32)], mistaken: [struct(F32, F32, F32)] },
    { what: 'a struct with an empty list for one of only a float', parameters: [struct(F32)], mistaken: [struct(F32, array(F32, 0))] },
    { what: 'a byte for a struct of one, on the stack', parameters: [...EIGHT_WORDS, struct(U8), U8], mistaken: [...EIGHT_WORDS, U8, U8] },
    { what: 'four bytes for one, on the stack', parameters: [...EIGHT_WORDS, U8, U8], mistaken: [...EIGHT_WORDS, U32, U32] },
    { what: 'a float for a struct of one, on the stack', parameters: [...EIGHT_FLOATS, struct(F32, array(U8, 4)), F32], mistaken: [...EIGHT_FLOATS, F32, F32] },
    { what: 'words for 16 aligned bytes, on the stack', parameters: [...EIGHT_WORDS, U64, struct(U128)], mistaken: [...EIGHT_WORDS, U64, struct(U64, U64)] },
    { what: 'a struct for a slice, of which half fits in the registers', parameters: [...EIGHT_WORDS.slice(1), SLICE], mistaken: [...EIGHT_WORDS.slice(1), struct(U64, U64)] },
    { what: 'an argument with a name for one without', parameters: [U64, U64], mistaken: [U64, U64], named: 1 },
  ];
}

/** Writes the program. It ends with the status 0 if each mistake is noticed. */
export function control(): { readonly rattle: string; readonly c: string; readonly count: number } {
  const types = new Types();
  const all = mistakes(types);
  const signatures = all.map(({ parameters, mistaken, named }, number): Signature => ({ number, parameters, mistaken, result: NO_RESULT, way: 'name', named, isSloppy: false }));
  const parts = signatures.map(inRattle);
  const finish = `
// This takes the place of the end of the other programs.
uint8_t finish_control(uint64_t wanted) {
  static const char *const all[] = { ${all.map(({ what }) => JSON.stringify(what)).join(', ')} };
  uint8_t status = calls_done != wanted;
  for (int number = 0; number < ${all.length}; number++) {
    if (noticed[number]) continue;
    fprintf(stderr, "not noticed: %s\\n", all[number]);
    status = 1;
  }
  return status;
}`;
  const imports = [...parts.flatMap((part) => part.imports), 'safe fn finish_control(wanted: u64) -> u8;'];
  return {
    rattle: programInRattle({ types: types.rattle, imports, calls: parts.map(({ call }) => call), count: all.length, rounds: ROUNDS, seed: 1, finish: 'finish_control' }),
    c: [C_PRELUDE, ...types.c, '', ...signatures.map(inC), finish, ''].join('\n'),
    count: all.length,
  };
}

/** The registers that a function has to keep. */
const KEPT: readonly string[] = [...Array.from({ length: 11 }, (_, index) => `x${19 + index}`), ...Array.from({ length: 8 }, (_, index) => `d${8 + index}`)];

/** Writes a program whose functions C calls. In place of each, C calls one that changes a register which it has to keep, or the function
 * of Rattle by another declaration than its own. The program ends with the status 0 if each mistake is noticed. */
export function callbackControl(): { readonly rattle: string; readonly c: string; readonly count: number } {
  const types = new Types();
  // C may read what an address is of, so no parameter is one by mistake.
  const all = mistakes(types).filter(({ named }) => named === undefined);
  const signatures = all.map(({ parameters, mistaken }, number): Signature => ({ number, parameters: mistaken, result: NO_RESULT, way: 'own pointer', named: undefined, isSloppy: true, mistaken: parameters }));
  const parts = signatures.map((it) => calledInRattle({ ...it, parameters: it.mistaken ?? it.parameters }));
  const checks = `
#define CHANGES(own, how) __attribute__((naked)) static void changes_##own(void) { __asm__(how); }
${KEPT.map((own) => `CHANGES(${own}, "${own.startsWith('x') ? `mvn ${own}, ${own}` : `fmov x9, ${own}\\n mvn x9, x9\\n fmov ${own}, x9`}\\n ret")`).join('\n')}

// This takes the place of the end of the other programs.
uint8_t finish_control(uint64_t wanted) {
  static const char *const all[] = { ${all.map(({ what }) => JSON.stringify(what)).join(', ')} };
  static void (*const changing[])(void) = { ${KEPT.map((own) => `changes_${own}`).join(', ')} };
  uint8_t status = calls_done != wanted;
  for (int number = 0; number < ${all.length}; number++) {
    if (noticed[number]) continue;
    fprintf(stderr, "not noticed: %s\\n", all[number]);
    status = 1;
  }
  for (int number = 0; number < ${KEPT.length}; number++) {
    ((void (*)(void))marked((void *)changing[number]))();
    if (changed) continue;
    fprintf(stderr, "not noticed: the change of register %d\\n", number);
    status = 1;
  }
  return status;
}`;
  const [imports, called, calls] = [parts.flatMap((part) => part.imports), parts.map((part) => part.called), parts.map((part) => part.call)];
  return {
    rattle: calledProgramInRattle({ types: types.rattle, imports: [...imports, 'safe fn finish_control(wanted: u64) -> u8;'], called, calls, count: all.length, rounds: ROUNDS, seed: 1, finish: 'finish_control' }),
    c: [C_PRELUDE, CALLBACK_PRELUDE, ...types.c, '', ...signatures.map(callerInC), checks, ''].join('\n'),
    count: all.length + KEPT.length,
  };
}
