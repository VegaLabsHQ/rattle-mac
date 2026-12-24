/* Says which rows the table must have, from the official source and without the program that makes them. The names of all
 * variants come from the enums there. This only says for each of them which types it takes, as
 * `logic/semantics/language/src/Operators.antt` has it. A variant that it doesn't know is an error. */
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { crateSources } from '../../chain/crates.ts';

/** A variant of an enum, with the types of its fields. */
interface Variant {
  readonly name: string;
  readonly fields: readonly string[];
}

/** Reads an enum of a source in Rattle, in which each variant has a line. */
export function readEnum(source: string, name: string): Variant[] {
  const body = new RegExp(`^pub enum ${name}(?:<'a>)? \\{\n(.*?)^\\}`, 'ms').exec(source)?.[1];
  if (body === undefined) throw new Error(`there is no enum ${name}`);
  const lines = body.split('\n').map((line) => line.trim()).filter((line) => line !== '' && !line.startsWith('//'));
  return lines.map((line) => {
    const [, variant, fields] = /^(\w+)(?:\((.*)\))?,$/.exec(line) ?? [];
    if (variant === undefined) throw new Error(`the enum ${name} has a line that isn't a variant: ${line}`);
    return { name: variant, fields: fields?.split(/, (?![^<]*>)/) ?? [] };
  });
}

/** The types of operands, as `rows list` calls them. */
interface Types {
  readonly signed: readonly string[];
  readonly integers: readonly string[];
  /** The two kinds of float of each format */
  readonly floats: readonly (readonly [plain: string, maybe: string])[];
}

/** The integers that are as large as a pointer are types of their own, but have the values of others. */
const POINTER_SIZED = new Map([['usize', 'u64'], ['isize', 'i64']]);
const POINTERS = ['raw', 'nonnull'];

function resolved(type: string): string {
  return POINTER_SIZED.get(type) ?? type;
}

function unsigned(type: string): string {
  return resolved(type).replace('i', 'u');
}

/** All types that have the same values. */
function alike(type: string, { integers }: Types): string[] {
  return integers.filter((other) => resolved(other) === resolved(type));
}

/** The operands and the result of a row. */
type Signature = readonly [operands: readonly string[], ...results: readonly string[]];

/** The signatures on two integers with the same values. */
function onIntegers(types: Types, result: (type: string) => readonly string[], ...more: readonly ((type: string) => readonly string[])[]): Signature[] {
  const extras = more.length === 0 ? [(): readonly string[] => []] : more;
  return types.integers.flatMap((a) => alike(a, types).flatMap((b) => extras.map((extra): Signature => [[a, b, ...extra(a)], ...result(a)])));
}

/** Every choice of so many of these. */
function choices<Item>(items: readonly Item[], count: number): Item[][] {
  return count === 0 ? [[]] : choices(items, count - 1).flatMap((some) => items.map((item) => [...some, item]));
}

/** The signatures on so many floats of one format. */
function onFloats({ floats }: Types, count: number, result: (plain: string, operands: readonly string[], maybe: string) => string): Signature[] {
  return floats.flatMap(([plain, maybe]) => choices([plain, maybe], count).map((operands): Signature => [operands, result(plain, operands, maybe)]));
}

/** Arithmetic gives a `maybe_nan` if an operand is one, but in the mode `AnyNan` it chooses the bits of a NaN. */
function arithmetic(types: Types, count: number, mode: string): Signature[] {
  return onFloats(types, count, (plain, operands, maybe) => (mode !== 'AnyNan' && operands.includes(maybe) ? maybe : plain));
}

const INTEGER_MODES = ['Strict', 'Wrapping', 'Saturating'];
const FLOAT_MODES = ['Strict', 'AnyNan'];

/** Which operands an operator takes, in a mode if it has one. */
type Rule = (types: Types, mode: string) => readonly Signature[];

const same: Rule = (types) => types.integers.map((type) => [[type], type]);
const bits: Rule = (types) => [...onIntegers(types, (type) => [type]), [['bool', 'bool'], 'bool']];
const places: Rule = (types) => onIntegers(types, (type) => [type]);
const turn: Rule = ({ integers }) => integers.flatMap((a) => integers.map((b): Signature => [[a, b], a]));
const shift: Rule = (types, mode) => (['Strict', 'Wrapping'].includes(mode) ? turn(types, mode) : []);
const none: Rule = () => [];

const signs: Rule = (types) => types.floats.flat().map((type) => [[type], type]);
const rounds: Rule = (types, mode) => (FLOAT_MODES.includes(mode) ? arithmetic(types, 1, mode) : []);
const extremes: Rule = (types, mode) => (FLOAT_MODES.includes(mode) ? arithmetic(types, 2, mode) : []);
const calculates: Rule = (types, mode) => [...(INTEGER_MODES.includes(mode) ? places(types, mode) : []), ...extremes(types, mode)];
const picks: Rule = (types, mode) => [...(mode === 'Strict' ? places(types, mode) : []), ...extremes(types, mode)];

const onPointers = (result: string): Signature[] => choices(POINTERS, 2).map((operands) => [operands, result]);
const compares: Rule = (types) => [
  ...onIntegers(types, () => ['bool']),
  ...onFloats(types, 2, () => 'bool'),
  ...onPointers('bool'),
  [['bool', 'bool'], 'bool'],
];

const overflows: Rule = (types) => onIntegers(types, (type) => [type, 'bool'], () => [], () => ['bool']);

const UNARY = new Map<string, Rule>([
  ['Neg', (types, mode) => [...same(types, mode), ...signs(types, mode)]],
  ['Not', (types, mode) => [...same(types, mode), [['bool'], 'bool']]],
  ['Abs', (types, mode) => [...(INTEGER_MODES.includes(mode) ? types.signed.map((type): Signature => [[type], type]) : []), ...(mode === 'Strict' ? signs(types, mode) : [])]],
  ['LeadingZeros', same],
  ['TrailingZeros', same],
  ['CountOnes', same],
  ['SwapBytes', same],
  ['ReverseBits', same],
  ['IsNan', (types) => onFloats(types, 1, () => 'bool')],
  ['Canonical', (types) => onFloats(types, 1, (plain) => plain)],
  ['Sqrt', rounds],
  ['ToWhole', rounds],
]);

const BINARY = new Map<string, Rule>([
  ['Add', calculates],
  ['Sub', calculates],
  ['Mul', calculates],
  ['Div', calculates],
  ['Rem', calculates],
  ['Min', picks],
  ['Max', picks],
  ['Minimum', extremes],
  ['Maximum', extremes],
  ['CopySign', ({ floats }) => floats.flatMap(([plain, maybe]): Signature[] => [[[plain, plain], plain], [[maybe, plain], maybe]])],
  ['BitAnd', bits],
  ['BitOr', bits],
  ['BitXor', bits],
  ['BitNand', bits],
  ['Shl', shift],
  ['Shr', shift],
  ['RotateLeft', turn],
  ['RotateRight', turn],
  ['BitDeposit', places],
  ['BitExtract', places],
  ['CarrylessMul', places],
  ['Eq', compares],
  ['Ne', compares],
  ['Lt', compares],
  ['Le', compares],
  ['Gt', compares],
  ['Ge', compares],
  ['ThreeWay', (types) => [...onIntegers(types, () => ['i8']), ...onPointers('i8')]],
]);

const WIDE = new Map<string, Rule>([
  ['OverflowingAdd', overflows],
  ['OverflowingSub', overflows],
  ['OverflowingMul', (types) => onIntegers(types, (type) => [type, 'bool'])],
  ['WideningMul', (types) => onIntegers(types, (type) => [unsigned(type), type], () => [], (type) => [type, type])],
  ['WideningCarrylessMul', (types) => onIntegers(types, (type) => [unsigned(type), type])],
]);

/** The signatures from each of some types to each of others. */
function between(from: readonly string[], to: readonly string[]): Signature[] {
  return from.flatMap((a) => to.map((b): Signature => [[a], b]));
}

function plainFloats({ floats }: Types): string[] {
  return floats.map(([plain]) => plain);
}

const RVALUES = new Map<string, Rule>([
  ['MulAdd', (types, mode) => (FLOAT_MODES.includes(mode) ? arithmetic(types, 3, mode) : [])],
  ['Cast', (types) => between([...types.integers, ...types.floats.flat()], [...types.integers, ...types.floats.flat()]).concat(between(['bool'], types.integers))],
  ['TruncatingCast', (types) => between([...types.integers, 'bool', ...types.floats.flat()], types.integers)],
  ['SaturatingCast', (types) => between([...types.integers, ...types.floats.flat()], types.integers)],
  ['BitCast', (types) => plainFloats(types).flatMap((float) => alike(float.replace('f', 'u'), types).flatMap((int): Signature[] => [[[float], int], [[int], float]]))],
  ['RoundingCast', (types, mode) => {
    const from = [...types.integers, ...types.floats.flat()];
    return mode === 'Strict' ? between(from, types.floats.flat()) : mode === 'AnyNan' ? between(from, plainFloats(types)) : [];
  }],
  ['ChooseBits', ({ floats }) => floats.map(([plain, maybe]) => [[maybe], plain])],
  // The operators have rows of their own, and the rest isn't about scalars.
  ...['Operand', 'Unary', 'Binary', 'Construct', 'Extract', 'VariantOf', 'Load', 'AddressOf', 'VariantAt', 'SizeOf', 'AlignOf', 'SizeFrom', 'AlignFrom', 'ConstValue', 'IsSame', 'FunctionPointer', 'CFunctionPointer', 'TablePointer', 'StaticPointer', 'ThreadLocalPointer', 'Intrinsic'].map((name) => [name, none] as const),
]);

const funnel: Rule = (types) => types.integers.flatMap((a) => alike(a, types).flatMap((b) => types.integers.map((c): Signature => [[a, b, c], a])));

const INTRINSICS = new Map<string, Rule>([
  ['FunnelShl', funnel],
  ['FunnelShr', funnel],
  // An address may be 0 in a `raw`, so that is no choice between `nonnull`.
  ['Select', (types) => [
    ...onIntegers(types, (type) => [type]),
    ...['bool', ...POINTERS, ...types.floats.flat()].map((type): Signature => [[type, type], type]),
    [['raw', 'nonnull'], 'raw'] as const,
  ].map(([operands, ...results]): Signature => [['bool', ...operands], ...results])],
  // `Wide` has the rows of its own operators, and the rest isn't about scalars.
  ...['Wide', 'Repeat', 'BlackBox', 'Transmute', 'Prefetch', 'SpinLoop', 'Offset', 'Distance', 'Addr', 'WithAddr', 'ExposeProvenance', 'WithExposedProvenance', 'MapPages', 'UnmapPages', 'AtomicLoad', 'AtomicStore', 'Swap', 'CompareExchange', 'Fetch', 'Fence', 'Spawn', 'Wait', 'Wake', 'SystemCall', 'RemapPages'].map((name) => [name, none] as const),
]);

/** Which kinds of type there are. A new one would need rows too. */
const KINDS = ['Unit', 'Bool', 'Usize', 'Isize', 'RawPointer', 'NonNull', 'Int', 'Float', 'MaybeNan', 'Term'];

/** The names of all rows that the official source asks for. */
export function expectedRows(folder: string = join(crateSources().rattle, 'compiler/mir/src')): Set<string> {
  const read = (file: string): string => readFileSync(join(folder, file), 'utf8');
  const [operators, rvalues, types] = [read('operator.rt'), read('rvalue.rt'), read('ty.rt')];
  const names = (source: string, name: string): string[] => readEnum(source, name).map((variant) => variant.name);

  const strange = names(types, 'Ty').filter((name) => !KINDS.includes(name));
  if (strange.length > 0) throw new Error(`nothing here is known of the types ${strange.join(', ')}`);
  const numbers = names(types, 'IntTy').map((name) => name.toLowerCase());
  const integers = [...numbers, ...POINTER_SIZED.keys()];
  const all: Types = {
    integers,
    signed: integers.filter((type) => type.startsWith('i')),
    floats: names(types, 'Format').map((name) => name.replace('Binary', 'f')).map((float) => [float, `maybe_${float}`] as const),
  };

  const modes = new Map([['Mode', names(operators, 'Mode')], ['Rounding', names(operators, 'Rounding')]]);
  const known = [INTEGER_MODES, FLOAT_MODES].flat();
  const unknown = modes.get('Mode')?.filter((mode) => !known.includes(mode)) ?? [];
  if (unknown.length > 0) throw new Error(`nothing here is known of the modes ${unknown.join(', ')}`);

  const rows = new Set<string>();
  const add = (source: string, name: string, rules: ReadonlyMap<string, Rule>): void => {
    for (const variant of readEnum(source, name)) {
      const rule = rules.get(variant.name);
      if (rule === undefined) throw new Error(`the official ${name}.${variant.name} has no rule here`);
      // An operator has a row for every choice of its mode and its rounding.
      const fields = variant.fields.flatMap((field) => modes.get(field) === undefined ? [] : [modes.get(field) ?? []]);
      const settings = fields.reduce<string[][]>((some, values) => some.flatMap((setting) => values.map((value) => [...setting, value])), [[]]);
      for (const setting of settings) {
        const formula = setting.length === 0 ? variant.name : `${variant.name}(${setting.join(',')})`;
        for (const [operands, ...results] of rule(all, setting[0] ?? '')) rows.add(`${formula} ${operands.join(',')} ${results.join(',')}`);
      }
    }
  };
  add(operators, 'UnaryOp', UNARY);
  add(operators, 'BinaryOp', BINARY);
  add(operators, 'WideOp', WIDE);
  add(operators, 'Intrinsic', INTRINSICS);
  add(rvalues, 'Rvalue', RVALUES);
  return rows;
}

/** The names of the rows of several operators. These are ours, since the official source can't say which an optimizer may mix up. */
export function expectedChains(): Set<string> {
  const roundings = ['TowardZero', 'TowardNegative', 'TowardPositive', 'TiesAway', 'TiesEven'];
  const names = [['f32', 'AnyNan'], ['f64', 'AnyNan'], ['maybe_f32', 'Strict'], ['maybe_f64', 'Strict']].flatMap(([type = '', mode = '']) => {
    const on = (count: number): string => Array.from({ length: count }, () => type).join(',');
    // What `Canonical` and `IsNan` follow, by how many operands it has.
    const inner = [
      ...[`Sqrt(${mode})`, ...roundings.map((rounding) => `ToWhole(${mode},${rounding})`)].map((name) => `(${name}) ${on(1)}`),
      ...['Add', 'Sub', 'Mul', 'Div', 'Rem', 'Min', 'Max', 'Minimum', 'Maximum'].map((name) => `(${name}(${mode})) ${on(2)}`),
      `(MulAdd(${mode})) ${on(3)}`,
    ];
    return [
      ...['MulThenAdd', 'MulThenSub', 'SubOfMul'].map((name) => `${name}(${mode}) ${on(3)} ${type}`),
      `ErrorOfMul(${mode}) ${on(2)} ${type}`,
      ...inner.flatMap((name) => [`Canonical${name} ${type.replace('maybe_', '')}`, `IsNan${name} bool`]),
    ];
  });
  return new Set([...names, 'DivisionHolds u128,u128 bool', 'DivisionHolds i128,i128 bool']);
}

/** Says how the names of the rows differ from those that there must be. */
export function compareRows(names: readonly string[], wanted: ReadonlySet<string>): string[] {
  const own = new Set(names);
  return [
    ...[...wanted].filter((name) => !own.has(name)).map((name) => `the table has no row ${name}`),
    ...[...own].filter((name) => !wanted.has(name)).map((name) => `nothing asks for the row ${name}`),
    ...(own.size === names.length ? [] : ['two rows have the same name']),
  ];
}
