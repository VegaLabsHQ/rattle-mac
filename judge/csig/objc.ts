/* Sends messages with values of each type that the frameworks of macOS have in theirs, one for each signature, through the real
 * `objc_msgSend`. The object is one of ours, whose methods keep every byte that arrives. Clang sends the same message first. */
import { argumentsInRattle, C_PRELUDE, callInRattle, checkImport, checkInC, NO_RESULT, programInRattle, structOf, valuesInC, wordInC } from './prelude.ts';
import { BOOL, F32, F64, INTEGERS, RAW_POINTERS, type Shape, Types } from './shapes.ts';

/** A signature: the name of its result, and those of its parameters. `shapesByName` has the names. */
type Signature = readonly [result: string, ...parameters: string[]];

/** The types that macOS's frameworks have in their messages, but for those that go in the registers for floats. */
const WORDS = ['pointer', 'unsigned long', 'long', 'unsigned int', 'unsigned short', 'bool', 'NSRange', 'MTLSize', 'MTLScissorRect', 'MTLRegion'];
/** Those that do. */
const FLOATS = ['double', 'float', 'CGPoint', 'CGRect', 'MTLClearColor', 'MTLViewport'];

function repeat(name: string, count: number): string[] {
  return Array.from({ length: count }, () => name);
}

/** Each type is a result, the first parameter, one for which a single register is left, and one that goes to the stack. The object and
 * the selector take two of the eight registers for words. */
const SIGNATURES: readonly Signature[] = [
  ['void'],
  ...[...WORDS, ...FLOATS].flatMap((type): Signature[] => [[type], ['void', type], ['void', ...repeat('unsigned long', 5), type], ['void', ...repeat('unsigned long', 6), type]]),
  ...FLOATS.flatMap((type): Signature[] => [['void', ...repeat('double', 7), type], ['void', ...repeat('double', 8), type]]),
  // Small values on the stack lie next to each other, each at a multiple of its own size.
  ['void', ...repeat('unsigned long', 6), 'bool', 'unsigned short', 'bool', 'unsigned int'],
  ['void', ...repeat('unsigned long', 6), 'unsigned int', 'bool', 'unsigned short', 'float'],
  ['void', ...repeat('unsigned long', 6), ...repeat('bool', 4), 'unsigned short'],
  ['void', ...repeat('double', 8), 'float', 'bool', 'float', 'unsigned short'],
  ['bool', ...repeat('unsigned long', 6), 'bool', 'unsigned long'],
  ['long', 'double', 'pointer', 'bool', 'CGRect', 'unsigned int', 'NSRange'],
  ['float', 'CGPoint', 'bool', 'MTLSize', 'unsigned short', 'float'],
];

/** How often each message is sent, with other values each time. */
const ROUNDS = 8;

/** The name of our class. */
const CLASS = 'VegaReceiver';

/** What each name stands for. */
function shapesByName(types: Types): ReadonlyMap<string, Shape> {
  const integer = (name: string): Shape => {
    const found = INTEGERS.find(({ rattle }) => rattle === name);
    if (found === undefined) throw new Error(`there is no integer ${name}`);
    return found;
  };
  const [word, pointer] = [integer('u64'), RAW_POINTERS[0]];
  if (pointer === undefined) throw new Error('there is no pointer');
  const [point, size] = [types.struct([F64, F64]), types.struct([word, word, word])];
  return new Map<string, Shape>([
    ['void', NO_RESULT],
    ['pointer', pointer],
    ['unsigned long', word],
    ['long', integer('i64')],
    ['unsigned int', integer('u32')],
    ['unsigned short', integer('u16')],
    ['bool', BOOL],
    ['double', F64],
    ['float', F32],
    ['CGPoint', point],
    ['CGRect', types.struct([point, point])],
    ['NSRange', types.struct([word, word])],
    ['MTLClearColor', types.struct([F64, F64, F64, F64])],
    ['MTLSize', size],
    ['MTLRegion', types.struct([size, size])],
    ['MTLViewport', types.struct([F64, F64, F64, F64, F64, F64])],
    ['MTLScissorRect', types.struct([word, word, word, word])],
  ]);
}

interface Message {
  readonly number: number;
  readonly text: string;
  readonly parameters: readonly Shape[];
  readonly result: Shape;
}

function readSignatures(types: Types): Message[] {
  const byName = shapesByName(types);
  const shapeOf = (name: string): Shape => {
    const shape = byName.get(name);
    if (shape === undefined) throw new Error(`no type has the name ${name}`);
    return shape;
  };
  const texts = SIGNATURES.map(([result, ...parameters]) => `${result} (${parameters.join(', ')})`);
  if (new Set(texts).size !== texts.length) throw new Error('two signatures are the same');
  return SIGNATURES.map(([result, ...parameters], number) => ({ number, text: texts[number] ?? '', parameters: parameters.map(shapeOf), result: shapeOf(result) }));
}

/** What the C side has besides the prelude. */
const C_PART = `
#include <objc/message.h>
#include <objc/runtime.h>

// What arrived when clang sent the message and when Rattle did.
static struct { size_t size; uint8_t bytes[512]; } arrived[2];
static int sender;
static id receiver;
static SEL selectors[${SIGNATURES.length}];

static void keep(const void *from, size_t size) {
  if (arrived[sender].size + size > sizeof arrived[sender].bytes) return;
  memcpy(arrived[sender].bytes + arrived[sender].size, from, size);
  arrived[sender].size += size;
}

static void keep_word(uint64_t word) { keep(&word, sizeof word); }

const void *object(void) { return (const void *)receiver; }
const void *selector(uint32_t number) { return selectors[number]; }

static void arrive(id self, SEL selector) {
  calls++;
  keep(&self, sizeof self);
  keep(&selector, sizeof selector);
}

static void send_from(int next) {
  sender = next;
  calls = results = 0;
  arrived[sender].size = 0;
}

void compare(uint32_t number) {
  bool is_same = arrived[0].size == arrived[1].size && memcmp(arrived[0].bytes, arrived[1].bytes, arrived[0].size) == 0;
  if (!is_same) is_wrong(number, 0, "or a later one is not what clang gives");
}
`;

/** The C code of one message: our method, and the message as clang sends it. */
function inC({ number, parameters, result }: Message): string {
  const { declaration, fill } = valuesInC(number, parameters, result);
  const names = parameters.map((_, position) => `a${position}`);
  const list = ['id self', 'SEL selector', ...parameters.map((shape, position) => shape.declare(`a${position}`))];
  const kept = parameters.map(({ narrow }, position) => (narrow === undefined ? `keep(&a${position}, sizeof a${position});` : `keep_word(${wordInC(`a${position}`)});`));
  const hasResult = result !== NO_RESULT;
  const returned = hasResult ? result.declare('').trim() : 'void';
  const send = `((${returned} (*)(${['id', 'SEL', ...parameters.map((shape) => shape.declare('').trim())].join(', ')}))objc_msgSend)(${['receiver', `selectors[${number}]`, ...names.map((name) => `v->${name}`)].join(', ')})`;
  const own = structOf(number);
  return [
    declaration,
    `static ${returned} method${number}(${list.join(', ')}) { arrive(self, selector); ${kept.join(' ')} ${hasResult ? `return ((${own} *)store)->r;` : ''} }`,
    `void prepare${number}(uint64_t seed) { ${fill} send_from(0); ${hasResult ? `${result.declare('own')} = ${send}; if (!(${result.isSame('own', 'v->r')})) is_wrong(${number}, 0, "wrong when clang sends it");` : `${send};`} send_from(1); }`,
    ...(hasResult && result.narrow === undefined ? [checkInC(number, result)] : []),
  ].join('\n');
}

/** The Rattle code of one message. */
function inRattle({ number, parameters, result }: Message): { readonly imports: readonly string[]; readonly call: string } {
  const list = ['object: *const u8', 'selector: *const u8', ...parameters.map(({ rattle }, position) => `a${position}: ${rattle}`)];
  const given = ['object()', `selector(${number})`, ...(parameters.length === 0 ? [] : [argumentsInRattle(parameters)])];
  return {
    imports: [
      `safe fn prepare${number}(seed: u64);`,
      `#[link_name = "objc_msgSend"] safe fn send${number}(${list.join(', ')})${result === NO_RESULT ? '' : ` -> ${result.rattle}`};`,
      ...checkImport(number, result),
    ],
    call: [`fn call${number}(seed: u64) {`, `    prepare${number}(seed);`, ...callInRattle(number, `send${number}(${given.join(', ')})`, result), `    compare(${number});`, `    done(${number});`, '}'].join('\n'),
  };
}

/** Writes the program that sends all messages. */
export function messages(seed: number): { readonly rattle: string; readonly c: string; readonly count: number } {
  const types = new Types();
  const all = readSignatures(types);
  const parts = all.map(inRattle);
  const start = [
    '__attribute__((constructor)) static void start(void) {',
    `  Class own = objc_allocateClassPair(objc_getClass("NSObject"), "${CLASS}", 0);`,
    ...all.map(({ number }) => `  selectors[${number}] = sel_registerName("method${number}"); class_addMethod(own, selectors[${number}], (IMP)method${number}, "");`),
    '  objc_registerClassPair(own);',
    '  receiver = class_createInstance(own, 0);',
    '}',
  ];
  return {
    rattle: programInRattle({
      types: types.rattle,
      imports: ['safe fn object() -> *const u8;', 'safe fn selector(number: u32) -> *const u8;', 'safe fn compare(number: u32);', ...parts.flatMap(({ imports }) => imports)],
      calls: parts.map(({ call }) => call),
      count: all.length,
      rounds: ROUNDS,
      seed,
    }),
    c: [C_PRELUDE, C_PART, ...types.c, '', ...all.map(inC), ...start, ''].join('\n'),
    count: all.length,
  };
}
