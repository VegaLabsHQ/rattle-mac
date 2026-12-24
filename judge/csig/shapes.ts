/* The types that go to C and back, as both languages write them. */

/** Numbers that look random, but are the same for the same seed. */
export class Random {
  #state: number;

  constructor(seed: number) {
    this.#state = seed >>> 0;
  }

  /** A whole number from 0 up to one below the count. */
  below(count: number): number {
    // Mulberry32.
    this.#state = (this.#state + 0x6d2b79f5) >>> 0;
    let mixed = Math.imul(this.#state ^ (this.#state >>> 15), this.#state | 1);
    mixed ^= mixed + Math.imul(mixed ^ (mixed >>> 7), mixed | 61);
    return Math.floor((((mixed ^ (mixed >>> 14)) >>> 0) / 2 ** 32) * count);
  }

  /** A whole number from the first to the last. */
  between(first: number, last: number): number {
    return first + this.below(last - first + 1);
  }

  pick<Value>(values: readonly Value[]): Value {
    const value = values[this.below(values.length)];
    if (value === undefined) throw new Error('there is nothing to pick from');
    return value;
  }

  /** The same values in another order. */
  shuffled<Value>(values: readonly Value[]): Value[] {
    return values
      .map((value) => ({ value, key: this.below(2 ** 32) }))
      .toSorted((a, b) => a.key - b.key)
      .map(({ value }) => value);
  }
}

/** How a number that is smaller than a register becomes a word of 64 bits. */
export interface Narrow {
  /** The integer that has its bytes, in Rattle */
  readonly bits: string;
  /** Makes it of an expression of that type, in Rattle */
  readonly from: (bits: string) => string;
  /** Widens an expression of the type to a `u64`, in Rattle */
  readonly widen: (value: string) => string;
}

/** A type. */
export interface Shape {
  readonly rattle: string;
  /** Declares a variable in C */
  readonly declare: (name: string) => string;
  /** The C statement that gives a variable a random value. The depth is that of the loops around it. */
  readonly fill: (variable: string, depth: number) => string;
  /** The C expression for whether two variables have the same value */
  readonly isSame: (a: string, b: string) => string;
  readonly size: number;
  readonly align: number;
  /** Only if it may leave a part of its register unused */
  readonly narrow?: Narrow;
  /** Whether it is a slice, which is two parameters in C */
  readonly isSlice?: true;
  /** The type that C passes it as if it has no name in the declaration */
  readonly promoted?: string;
}

/** A field, or the only one that a list of types is made of. */
type Fields = readonly Shape[];

function plain(rattle: string, c: string, size: number, more: Partial<Shape> = {}): Shape {
  return {
    rattle,
    declare: (name) => `${c} ${name}`,
    fill: (variable) => `random_bytes(&${variable}, sizeof ${variable});`,
    isSame: (a, b) => `same_bytes(&${a}, &${b}, sizeof ${a})`,
    size,
    align: Math.max(size, 1),
    ...more,
  };
}

function integer(rattle: string, c: string, size: number): Shape {
  const isSigned = rattle.startsWith('i');
  const narrow: Narrow = { bits: rattle, from: (bits) => bits, widen: (value) => (isSigned ? `${value} as i64 as u64` : `${value} as u64`) };
  return plain(rattle, c, size, { ...(size <= 4 ? { narrow } : {}), ...(size < 4 ? { promoted: 'int' } : {}) });
}

export const INTEGERS: readonly Shape[] = [
  integer('u8', 'uint8_t', 1),
  integer('i8', 'int8_t', 1),
  integer('u16', 'uint16_t', 2),
  integer('i16', 'int16_t', 2),
  integer('u32', 'uint32_t', 4),
  integer('i32', 'int32_t', 4),
  integer('u64', 'uint64_t', 8),
  integer('i64', 'int64_t', 8),
  integer('usize', 'size_t', 8),
  integer('isize', 'ptrdiff_t', 8),
];
export const WIDE: readonly Shape[] = [integer('u128', 'unsigned __int128', 16), integer('i128', '__int128', 16)];
export const F32: Shape = plain('f32', 'float', 4, { promoted: 'double' });
export const F64: Shape = plain('f64', 'double', 8);
export const BOOL: Shape = plain('bool', 'bool', 1, {
  fill: (variable) => `${variable} = random_word() & 1;`,
  narrow: { bits: 'u8', from: (bits) => `(${bits} & 1 != 0)`, widen: (value) => `${value} as u64` },
  promoted: 'int',
});
export const CHAR: Shape = plain('char', 'uint32_t', 4, {
  fill: (variable) => `${variable} = random_character();`,
  narrow: { bits: 'u32', from: (bits) => `char::from_u32_unchecked(${bits})`, widen: (value) => `${value} as u64` },
});

/** A pointer to somewhere in a list of the C side. Only some may be null. */
function pointer(rattle: string, mayBeNull: boolean): Shape {
  return plain(rattle, 'const void *', 8, { fill: (variable) => `${variable} = random_pointer(${mayBeNull});` });
}

export const RAW_POINTERS: readonly Shape[] = [pointer('*const u8', true), pointer('*mut f64', true)];
/** Those that can be copied, and so can be fields here. */
export const REFERENCES: readonly Shape[] = [pointer("&'static u64", false), pointer('NonNull<i8>', false)];
export const UNIQUE: Shape = pointer("&'static mut u16", false);
export const OPTIONS: readonly Shape[] = [pointer("Option<&'static u32>", true), pointer('Option<NonNull<u8>>', true)];

/** Pointers to functions, which nobody calls here. */
export const FUNCTIONS: readonly Shape[] = [pointer('extern "C" fn()', false), pointer('Option<extern "C" fn(u8) -> f32>', true)];

function slice(rattle: string): Shape {
  return {
    rattle,
    declare: (name) => `Slice ${name}`,
    fill: (variable) => `${variable} = random_slice();`,
    isSame: (a, b) => `(${a}.start == ${b}.start && ${a}.count == ${b}.count)`,
    size: 16,
    align: 8,
    isSlice: true,
  };
}

export const SLICES: readonly Shape[] = [slice("&'static [u8]"), slice("&'static [f64]")];
export const UNIQUE_SLICE: Shape = slice("&'static mut [u32]");

/** Something with no bytes, which C isn't told of. */
export const MARKER: Shape = { rattle: 'PhantomData<u64>', declare: () => '', fill: () => '', isSame: () => '1', size: 0, align: 1 };

/** A list of this many of a type. C has them only as fields. */
export function array(element: Shape, count: number): Shape {
  return {
    rattle: `[${element.rattle}; ${count}]`,
    declare: (name) => element.declare(`${name}[${count}]`),
    fill: (variable, depth) => {
      const index = `i${depth}`;
      return `for (int ${index} = 0; ${index} < ${count}; ${index}++) { ${element.fill(`${variable}[${index}]`, depth + 1)} }`;
    },
    isSame: (a, b) => (count === 0 ? '1' : Array.from({ length: count }, (_, index) => element.isSame(`${a}[${index}]`, `${b}[${index}]`)).join(' && ')),
    size: element.size * count,
    align: element.align,
  };
}

/** A type that C lays out as what it holds, and has no name for. */
export function wrapped(rattle: string, inner: Shape): Shape {
  const { narrow: _, ...rest } = inner;
  return { ...rest, rattle };
}

const roundUp = (bytes: number, align: number): number => Math.ceil(bytes / align) * align;

/** Where a list of fields ends, from this many bytes on, and what it is aligned to. */
function extent(fields: Fields, start: number): { readonly end: number; readonly align: number } {
  let [end, align] = [start, 1];
  for (const field of fields) {
    end = roundUp(end, field.align) + field.size;
    align = Math.max(align, field.align);
  }
  return { end, align };
}

/** How large a struct of these fields is. */
export function sizeOf(fields: Fields): number {
  const { end, align } = extent(fields, 0);
  return roundUp(end, align);
}

/** The types of a program that have names, and their declarations. */
export class Types {
  readonly rattle: string[] = [];
  readonly c: string[] = [];
  #count = 0;

  #name(): string {
    this.#count += 1;
    return `T${this.#count}`;
  }

  /** Declares what C needs of a type besides the type: how to fill one and how to compare two. */
  #define(name: string, fill: readonly string[], isSame: string): void {
    this.c.push(
      `__attribute__((noinline)) static void fill_${name}(${name} *it) { random_bytes(it, sizeof *it); ${fill.join(' ')} }`,
      `__attribute__((noinline)) static bool same_${name}(const ${name} *a, const ${name} *b) { return ${isSame}; }`,
    );
  }

  #named(name: string, size: number, align: number, more: Partial<Shape> = {}): Shape {
    return {
      rattle: name,
      declare: (variable) => `${name} ${variable}`,
      fill: (variable) => `fill_${name}(&${variable});`,
      isSame: (a, b) => `same_${name}(&${a}, &${b})`,
      size,
      align,
      ...more,
    };
  }

  #fields(fields: Fields, base: string): { readonly declared: string; readonly fill: string[]; readonly isSame: string } {
    const all = fields.map((field, index) => ({ field, name: `f${index}` }));
    return {
      declared: all.map(({ field, name }) => field.declare(name)).filter((text) => text !== '').map((text) => `${text};`).join(' '),
      fill: all.map(({ field, name }) => field.fill(`it->${base}${name}`, 0)),
      isSame: all.map(({ field, name }) => field.isSame(`a->${base}${name}`, `b->${base}${name}`)).join(' && ') || '1',
    };
  }

  /** Declares a struct. */
  struct(fields: Fields): Shape {
    const name = this.#name();
    const { declared, fill, isSame } = this.#fields(fields, '');
    this.rattle.push(`#[repr(C)] #[derive(Clone, Copy)] struct ${name}(${fields.map(({ rattle }) => rattle).join(', ')});`);
    this.c.push(`typedef struct { ${declared} } ${name};`);
    this.#define(name, fill, isSame);
    return this.#named(name, sizeOf(fields), extent(fields, 0).align);
  }

  /** Declares a struct that is laid out as its only field is, which C knows by that. */
  transparent(inner: Shape): Shape {
    const name = this.#name();
    this.rattle.push(`#[repr(transparent)] #[derive(Clone, Copy)] struct ${name}(${inner.rattle}, PhantomData<u32>);`);
    return wrapped(name, inner);
  }

  /** Declares an enum with no fields, that is held as this integer. */
  enumeration(bits: Shape, values: readonly number[]): Shape {
    const name = this.#name();
    this.rattle.push(`#[repr(${bits.rattle})] #[derive(Clone, Copy)] enum ${name} { ${values.map((value, index) => `V${index} = ${value}`).join(', ')} }`);
    this.c.push(`typedef enum : ${bits.declare('').trim()} { ${values.map((value, index) => `${name}_${index} = ${value}`).join(', ')} } ${name};`);
    const names = values.map((_, index) => `${name}_${index}`).join(', ');
    this.#define(name, [`static const ${name} all[] = { ${names} }; *it = all[random_word() % ${values.length}];`], '*a == *b');
    const { narrow } = bits;
    const own: Partial<Shape> = narrow === undefined ? {} : { narrow: { bits: bits.rattle, from: (value) => `transmute::<${bits.rattle}, ${name}>(${value})`, widen: (value) => `${value} as i64 as u64` } };
    return this.#named(name, bits.size, bits.align, { ...own, ...(bits.promoted === undefined ? {} : { promoted: bits.promoted }) });
  }

  /** Declares an enum with fields. In C it is a union of a struct for each variant, which starts with the number of the variant. */
  tagged(tag: Shape, variants: readonly Fields[]): Shape {
    const name = this.#name();
    const all = variants.map((fields, number) => ({ number, ...this.#fields(fields, `v${number}.`) }));
    this.rattle.push(`#[repr(${tag.rattle})] #[derive(Clone, Copy)] enum ${name} { ${variants.map((fields, number) => `V${number}(${fields.map(({ rattle }) => rattle).join(', ')})`).join(', ')} }`);
    this.c.push(`typedef union { ${all.map(({ number, declared }) => `struct { ${tag.declare('tag')}; ${declared} } v${number};`).join(' ')} } ${name};`);
    const cases = (write: (it: (typeof all)[number]) => string): string => all.map((it) => `case ${it.number}: ${write(it)}`).join(' ');
    this.c.push(`static bool same_fields_${name}(const ${name} *a, const ${name} *b) { switch (a->v0.tag) { ${cases(({ isSame }) => `return ${isSame};`)} default: return 0; } }`);
    this.#define(name, [`it->v0.tag = random_word() % ${variants.length}; switch (it->v0.tag) { ${cases(({ fill }) => `${fill.join(' ')} break;`)} }`], `a->v0.tag == b->v0.tag && same_fields_${name}(a, b)`);
    const extents = variants.map((fields) => extent(fields, tag.size));
    const align = Math.max(tag.align, ...extents.map((it) => it.align));
    return this.#named(name, roundUp(Math.max(...extents.map((it) => it.end)), align), align);
  }
}
