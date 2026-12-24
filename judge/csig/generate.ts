/* Writes programs of functions with random signatures that one language has, and of calls of them from the other. The C side
 * chooses each value, and checks what arrives. So what clang makes of the declarations in C decides what is right. */
import { CALLBACK_PRELUDE, calledInRattle, callerInC } from './callback.ts';
import { C_PRELUDE, calledProgramInRattle, MOST_PARAMETERS, NO_RESULT, programInRattle, RESULT } from './prelude.ts';
import { array, BOOL, CHAR, F32, F64, FUNCTIONS, INTEGERS, MARKER, OPTIONS, Random, RAW_POINTERS, REFERENCES, type Shape, sizeOf, SLICES, Types, UNIQUE, UNIQUE_SLICE, WIDE, wrapped } from './shapes.ts';
import { inC, inRattle, parametersInC, type Signature, type Way } from './signature.ts';

/** How many signatures a program has. Each position then gets each kind of type at least once. */
export const SIGNATURES = 500;
/** How often a program makes each call, with other values each time. */
const ROUNDS = 4;

/** Who calls: Rattle calls functions of C, or C calls those of Rattle. */
export type Direction = 'out' | 'in';

/** A program, and what is in it. */
export interface Program {
  readonly name: string;
  readonly rattle: string;
  readonly c: string;
  /** How many parameters have names, of each function that takes any number of arguments */
  readonly variadics: ReadonlyMap<string, number>;
  /** How many signatures have each kind of type as each parameter, and at the end as the result */
  readonly table: ReadonlyMap<string, readonly number[]>;
}

type Make = (types: Types, random: Random) => Shape;
type Fields = Shape[];

/** Makes this many fields. */
function several(count: number, make: () => Shape): Fields {
  return Array.from({ length: count }, make);
}

/** A struct of random numbers whose size is in a range. */
function numbers(least: number, most: number): Make {
  return (types, random) => {
    for (;;) {
      const fields = several(random.between(1, 6), () => {
        const number = random.pick([...INTEGERS, F32, F64, BOOL]);
        return random.below(4) === 0 ? array(number, random.between(1, 5)) : number;
      });
      const size = sizeOf(fields);
      if (size >= least && size <= most) return types.struct(fields);
    }
  };
}

function bytes(least: number, most: number): Make {
  return (types, random) => types.struct([array(random.pick(INTEGERS.slice(0, 2)), random.between(least, most))]);
}

/** A struct of this many floats, which are fields of it or of one list. */
function floats(float: Shape, count: number): Make {
  return (types, random) => types.struct(random.below(2) === 0 ? several(count, () => float) : [array(float, count)]);
}

/** Floats in structs, lists and wrappers, together with things that have no bytes. */
const nestedFloats: Make = (types, random) => {
  const float = random.pick([F32, F64]);
  const part = (depth: number): Shape => {
    switch (random.below(depth === 0 ? 3 : 6)) {
      case 0:
        return wrapped(`MaybeUninit<${float.rattle}>`, float);
      case 1:
        return types.transparent(float);
      case 2:
        return float;
      case 3:
        return array(part(depth - 1), random.between(1, 2));
      case 4:
        return types.struct([part(depth - 1), MARKER]);
      default:
        return types.struct([types.struct([]), part(depth - 1), part(0)]);
    }
  };
  return types.struct([part(2), ...several(random.below(2), () => part(1))]);
};

/** Clang doesn't take a struct with an empty list for one of only floats. */
const floatsAndEmptyList: Make = (types, random) => {
  const float = random.pick([F32, F64]);
  return types.struct(random.shuffled([...several(random.between(1, 3), () => float), array(random.pick([F32, F64, ...INTEGERS]), 0)]));
};

const mixedFloats: Make = (types, random) => types.struct(random.shuffled([F32, F64, ...several(random.below(3), () => random.pick([F32, F64]))]));

const enumeration = (bits: Shape): Make => (types, random) => {
  const [least, most] = bits.rattle.startsWith('i') ? [-128, 127] : [0, 255];
  const values = [least, most, bits.rattle.startsWith('i') ? -1 : 128, ...several(random.below(3), () => bits).map(() => random.between(least, most))];
  return types.enumeration(bits, [...new Set(values)]);
};

const tagged: Make = (types, random) => {
  const field = (): Shape => random.pick([...INTEGERS, F32, F64, BOOL, ...REFERENCES, array(INTEGERS[0] ?? F32, 3)]);
  return types.tagged(random.pick(INTEGERS), [[field()], ...several(random.between(1, 2), field).map((first) => [first, ...several(random.below(3), field)])]);
};

const assorted: Make = (types, random) => {
  const part = (): Shape => {
    switch (random.below(6)) {
      case 0:
        return random.pick([BOOL, CHAR]);
      case 1:
        return enumeration(random.pick(INTEGERS))(types, random);
      case 2:
        return types.transparent(random.pick(INTEGERS));
      case 3:
        return wrapped('MaybeUninit<u32>', INTEGERS[4] ?? F32);
      case 4:
        return tagged(types, random);
      default:
        return array(types.struct([random.pick(INTEGERS), random.pick([BOOL, F32])]), random.between(1, 2));
    }
  };
  return types.struct(several(random.between(1, 3), part));
};

const only = (...shapes: readonly Shape[]): Make => (_types, random) => random.pick(shapes);
const COUNTS = [1, 2, 3, 4, 5];

/** What both a parameter and a result can be. */
const VALUES: ReadonlyArray<readonly [kind: string, make: Make]> = [
  ...[...INTEGERS, ...WIDE, F32, F64, BOOL, CHAR].map((shape) => [shape.rattle, only(shape)] as const),
  ['raw pointer', only(...RAW_POINTERS)],
  ['reference', only(...REFERENCES)],
  ['optional pointer', only(...OPTIONS)],
  ['function pointer', only(...FUNCTIONS)],
  ...INTEGERS.map((bits) => [`enum of ${bits.rattle}`, enumeration(bits)] as const),
  ['enum with fields', tagged],
  ...[F32, F64].flatMap((float) => COUNTS.map((count) => [`struct of ${count} ${float.rattle}`, floats(float, count)] as const)),
  ['struct of nested floats', nestedFloats],
  ['struct of floats and an empty list', floatsAndEmptyList],
  ['struct of f32 and f64', mixedFloats],
  ['struct of numbers, 1 to 8 bytes', numbers(1, 8)],
  ['struct of numbers, 9 to 16 bytes', numbers(9, 16)],
  ['struct of numbers, 17 to 64 bytes', numbers(17, 64)],
  ['struct of a 128-bit number', (types, random) => types.struct([random.pick(WIDE)])],
  ['struct with a 128-bit number', (types, random) => types.struct(random.shuffled([random.pick(WIDE), random.pick([...INTEGERS, ...WIDE, F64])]))],
  ['struct of 1 to 8 bytes', bytes(1, 8)],
  ['struct of 9 to 16 bytes', bytes(9, 16)],
  ['struct of 17 to 64 bytes', bytes(17, 64)],
  ['struct of pointers', (types, random) => types.struct(several(random.between(1, 3), () => random.pick([...RAW_POINTERS, ...REFERENCES, ...OPTIONS])))],
  ['struct with a slice', (types, random) => types.struct([...several(random.below(2), () => random.pick(INTEGERS)), random.pick(SLICES)])],
  ['assorted struct', assorted],
  ['empty struct', (types) => types.struct([])],
];

/** What only a parameter can be. */
const GIVEN: ReadonlyArray<readonly [kind: string, make: Make]> = [
  ['unique reference', only(UNIQUE)],
  ['slice', only(...SLICES)],
  ['unique slice', only(UNIQUE_SLICE)],
];

/** What only a result can be. */
const RETURNED: ReadonlyArray<readonly [kind: string, make: Make]> = [
  ['nothing', only(NO_RESULT)],
];

/** How many different types there are of a kind in a program. */
const VARIANTS = 5;

/** Deals its cards in a random order, and all of them before any comes again. */
class Deck<Card> {
  readonly #cards: readonly Card[];
  readonly #random: Random;
  #left: Card[] = [];

  constructor(cards: readonly Card[], random: Random) {
    this.#cards = cards;
    this.#random = random;
  }

  deal(): Card {
    if (this.#left.length === 0) this.#left = this.#random.shuffled(this.#cards);
    const card = this.#left.pop();
    if (card === undefined) throw new Error('the deck has no cards');
    return card;
  }
}

/** A type of a signature, and its kind. */
interface Typed {
  readonly kind: string;
  readonly shape: Shape;
}

/** Chooses how many parameters of a C function have names. An empty struct has one, since C can't read an argument with no bytes. */
function chooseNamed(parameters: readonly Shape[], random: Random): number {
  return random.between(parameters.findLastIndex(({ size }) => size === 0) + 1, parameters.length);
}

/** Writes the program with this number of the run with this seed. */
export function generate(direction: Direction, seed: number, number: number, count: number): Program {
  const random = new Random(Math.imul(seed, 1_000_003) + number);
  const types = new Types();
  const pool = new Map<string, Shape[]>();
  const typeOf = ([kind, make]: readonly [string, Make]): Typed => {
    const own = pool.get(kind) ?? [];
    pool.set(kind, own);
    if (own.length === VARIANTS) return { kind, shape: random.pick(own) };
    const shape = make(types, random);
    own.push(shape);
    return { kind, shape };
  };
  const table = new Map([...VALUES, ...GIVEN, ...RETURNED].map(([kind]) => [kind, Array.from({ length: RESULT + 1 }, () => 0)]));
  const note = ({ kind }: Typed, position: number): void => {
    const row = table.get(kind);
    if (row !== undefined) row[position] = (row[position] ?? 0) + 1;
  };
  // Twice as many have the most parameters as any other number, since only those have one at the last position.
  const lengths = new Deck([...Array.from({ length: MOST_PARAMETERS + 1 }, (_, length) => length), MOST_PARAMETERS], random);
  const decks = Array.from({ length: MOST_PARAMETERS }, () => new Deck([...VALUES, ...GIVEN], random));
  const results = new Deck([...VALUES, ...RETURNED], random);
  const signatures = Array.from({ length: count }, (_, index): Signature => {
    const typed = decks.slice(0, lengths.deal()).map((deck) => typeOf(deck.deal()));
    const returned = typeOf(results.deal());
    typed.forEach(note);
    note(returned, RESULT);
    const [parameters, result] = [typed.map(({ shape }) => shape), returned.shape];
    const way: Way = index % 3 !== 0 ? 'name' : index % 2 === 0 ? 'own pointer' : 'pointer from C';
    // The type of a pointer doesn't say how many parameters have names, so only a function that is called by its name can. No
    // function of Rattle takes any number of them.
    const named = direction === 'out' && way === 'name' && index % 4 === 0 ? chooseNamed(parameters, random) : undefined;
    const maySlip = direction === 'in' || result.narrow !== undefined;
    return { number: index, parameters, result, way, named, isSloppy: maySlip && random.below(2) === 0 };
  });
  const shared = { types: types.rattle, count, rounds: ROUNDS, seed };
  if (direction === 'in') {
    const parts = signatures.map(calledInRattle);
    const [imports, called, calls] = [parts.flatMap((part) => part.imports), parts.map((part) => part.called), parts.map((part) => part.call)];
    return {
      name: `callbacks${number}`,
      rattle: calledProgramInRattle({ ...shared, imports, called, calls }),
      c: [C_PRELUDE, CALLBACK_PRELUDE, ...types.c, '', ...signatures.map(callerInC), ''].join('\n'),
      variadics: new Map(),
      table,
    };
  }
  const parts = signatures.map(inRattle);
  return {
    name: `csig${number}`,
    rattle: programInRattle({ ...shared, imports: parts.flatMap(({ imports }) => imports), calls: parts.map(({ call }) => call) }),
    c: [C_PRELUDE, ...types.c, '', ...signatures.map(inC), ''].join('\n'),
    variadics: new Map(signatures.flatMap((it) => (it.named === undefined ? [] : [[`f${it.number}`, parametersInC(it.parameters.slice(0, it.named)).length] as const]))),
    table,
  };
}
