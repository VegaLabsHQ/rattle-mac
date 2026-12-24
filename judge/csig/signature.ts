/* One C function with a signature of its own, which checks what it gets, and the call of it from Rattle. */
import { argumentsInRattle, callInRattle, checkImport, checkInC, NO_RESULT, RESULT, structOf, valuesInC, wordInC } from './prelude.ts';
import { F32, F64, INTEGERS, RAW_POINTERS, type Shape } from './shapes.ts';

/** How Rattle gets to a function: by its name, by the pointer that its name is, or by one that C gives. */
export type Way = 'name' | 'own pointer' | 'pointer from C';

/** A function of C, and how Rattle calls it. */
export interface Signature {
  readonly number: number;
  readonly parameters: readonly Shape[];
  readonly result: Shape;
  /** The parameters that Rattle's declaration has in place of those, if it is wrong on purpose */
  readonly mistaken?: readonly Shape[];
  readonly way: Way;
  /** How many of the parameters have names in C, if the function takes any number of arguments there */
  readonly named: number | undefined;
  /** Whether the C function leaves random bits above a small result */
  readonly isSloppy: boolean;
}

/** The parameters of a function as C has them, of which a slice is two. The first has this position. */
export function parametersInC(shapes: readonly Shape[], first = 0): Array<readonly [shape: Shape, name: string]> {
  return shapes.flatMap((shape, index): Array<readonly [Shape, string]> => {
    const name = `a${first + index}`;
    return shape.isSlice === true ? [[SLICE_START, `${name}_start`], [SLICE_COUNT, `${name}_count`]] : [[shape, name]];
  });
}

const [SLICE_START, SLICE_COUNT] = [RAW_POINTERS[0] ?? F64, INTEGERS[8] ?? F64];

/** The statement by which the C function checks an argument. */
function checkArgument(number: number, shape: Shape, position: number): string {
  const [own, wanted] = [`a${position}`, `v->a${position}`];
  if (shape.narrow !== undefined) return `got(${number}, ${position}, ${wordInC(own)});`;
  const isRight = shape.isSlice === true ? `${own}_start == ${wanted}.start && ${own}_count == ${wanted}.count` : shape.isSame(own, wanted);
  return `if (!(${isRight})) is_wrong(${number}, ${position}, "another");`;
}

/** The statement by which a C function reads an argument that has no name. A small one arrives as another type. */
function readUnnamed(shape: Shape, name: string): string {
  const { promoted } = shape;
  if (promoted === undefined) return `${shape.declare(name)} = va_arg(list, ${shape.declare('').trim()});`;
  // C itself reads a float this way. Two NaNs may become one, so those are left as they were.
  if (shape === F32) return `double wide_${name} = va_arg(list, double); ${shape.declare(name)} = wide_${name} == wide_${name} ? wide_${name} : v->${name};`;
  return `${promoted} ${name} = va_arg(list, ${promoted});`;
}

/** The C code for one signature. */
export function inC({ number, parameters, result, way, named, isSloppy }: Signature): string {
  const { declaration, fill } = valuesInC(number, parameters, result);
  const own = parametersInC(parameters.slice(0, named)).map(([shape, name]) => shape.declare(name));
  const others = named === undefined ? [] : parametersInC(parameters.slice(named), named).map(([shape, name]) => readUnnamed(shape, name));
  const list = named === undefined ? own : [...own, '...'];
  const body = [
    ...(named === undefined ? [] : ['va_list list; va_start(list);', ...others, 'va_end(list);']),
    ...parameters.map((shape, position) => checkArgument(number, shape, position)),
    result === NO_RESULT ? '' : isSloppy ? `return given[${RESULT}];` : 'return v->r;',
  ];
  const returned = result === NO_RESULT ? 'void' : isSloppy ? 'uint64_t' : result.declare('').trim();
  return [
    declaration,
    `void prepare${number}(uint64_t seed) { ${fill} }`,
    `${returned} f${number}(${list.join(', ') || 'void'}) { ${structOf(number)} *v = (void *)store; calls++; ${body.join(' ')} }`,
    ...(way === 'pointer from C' ? [`void *pointer${number}(void) { return (void *)f${number}; }`] : []),
    ...(result === NO_RESULT || result.narrow !== undefined ? [] : [checkInC(number, result)]),
  ].join('\n');
}

/** The Rattle code for one signature: what goes among the imports, and the function that makes the call. */
export function inRattle({ number, parameters: right, mistaken: parameters = right, result, way }: Signature): { readonly imports: readonly string[]; readonly call: string } {
  const returned = result === NO_RESULT ? '' : ` -> ${result.rattle}`;
  const type = `extern "C" fn(${parameters.map(({ rattle }) => rattle).join(', ')})${returned}`;
  const callee = way === 'name' ? `f${number}` : 'pointer';
  const pointer = way === 'own pointer' ? `f${number}` : `pointer${number}()`;
  return {
    imports: [
      `safe fn prepare${number}(seed: u64);`,
      `safe fn f${number}(${parameters.map(({ rattle }, position) => `a${position}: ${rattle}`).join(', ')})${returned};`,
      ...(way === 'pointer from C' ? [`safe fn pointer${number}() -> ${type};`] : []),
      ...checkImport(number, result),
    ],
    call: [
      `fn call${number}(seed: u64) {`,
      `    prepare${number}(seed);`,
      ...(way === 'name' ? [] : [`    let pointer: ${type} = ${pointer};`]),
      ...callInRattle(number, `${callee}(${argumentsInRattle(parameters)})`, result),
      `    done(${number});`,
      '}',
    ].join('\n'),
  };
}
