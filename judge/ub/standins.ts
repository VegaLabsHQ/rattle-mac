/* Changes the text of a module so that LLVM's interpreter of IR can read all of it. `llubi` of LLVM 23.1.1 knows no operation that reads and
 * writes memory at once, no `llvm.sqrt` and no rounding. With one thread, an atomic update is a
 * load and a store of the same place, which are undefined in the same cases. The rest calls a function of `standins.c`. That is stricter:
 * an instruction may be given poison if nobody uses what it makes of it, and such a function may not. No correct program does that. */

/** A value as `translate` writes one. */
const VALUE = String.raw`(?:inttoptr \([^()]*\)|[^ ,()]+)`;
const TYPE = String.raw`(?:i\d+|ptr)`;

const UPDATE = new RegExp(String.raw`^( *)(%\S+) = atomicrmw (\w+) ptr (${VALUE}), (${TYPE}) (${VALUE}) \w+$`);
const EXCHANGE = new RegExp(String.raw`^( *)(%\S+) = cmpxchg ptr (${VALUE}), (${TYPE}) (${VALUE}), ${TYPE} (${VALUE}) \w+ \w+$`);
const FENCE = /^ *fence \w+$/;
/** It only keeps LLVM from reordering what is around it. */
const KEEP_ORDER = /^( *%\S+) = call (.+) @llvm\.arithmetic\.fence\.\w+\(\2 (.+)\)$/;
const TO_NUMBER = new RegExp(String.raw`^( *%\S+) = ptrtoint ptr (${VALUE}) to i64$`);
const TO_POINTER = new RegExp(String.raw`^( *%\S+) = inttoptr i64 (${VALUE}) to ptr$`);
const FUNCTION = /@llvm\.(floor|ceil|trunc|round|roundeven|sqrt|[su]mul\.fix\.sat)\.(\w+)(?=\()/;
/** There is one thread, so a thread-local has one place. What `enterProgram` gives keeps the values of each thread apart. */
const OF_THREAD = /^( *%\S+) = call ptr @llvm\.threadlocal\.address\.p0\(ptr (.+)\)$/;
const TABLE = '@llvm.aarch64.neon.tbl1.v16i8(';

/** The types of all functions that a line may call now and that no line has declared. */
const DECLARED = ['declare i64 @standin_ptrtoint(ptr)', 'declare ptr @standin_inttoptr(i64)'];

/** The operators of `atomicrmw` that are one instruction, and those that keep one of the two values. */
const OPERATORS = new Set(['add', 'sub', 'and', 'or', 'xor']);
const CHOICES: Readonly<Record<string, string>> = { max: 'sgt', min: 'slt', umax: 'ugt', umin: 'ult' };

/** An atomic operation is aligned to its size. */
function alignOf(type: string): number {
  return type === 'ptr' ? 8 : Number(type.slice(1)) / 8;
}

/** The instructions that compute what an atomic update writes, and the value that it is. */
function newValue(operator: string, type: string, old: string, value: string): readonly [readonly string[], string] {
  const [name, other] = [`${old}.new`, `${old}.other`];
  if (operator === 'xchg') return [[], value];
  if (OPERATORS.has(operator)) return [[`${name} = ${operator} ${type} ${old}, ${value}`], name];
  if (operator === 'nand') return [[`${other} = and ${type} ${old}, ${value}`, `${name} = xor ${type} ${other}, -1`], name];
  const choice = CHOICES[operator];
  if (choice === undefined) throw new Error(`judge/ub/standins.ts doesn't know what atomicrmw ${operator} does`);
  return [[`${other} = icmp ${choice} ${type} ${old}, ${value}`, `${name} = select i1 ${other}, ${type} ${old}, ${type} ${value}`], name];
}

/** Gives what takes the place of a line. */
function replaceLine(line: string): readonly string[] {
  const update = UPDATE.exec(line);
  if (update !== null) {
    const [, indent = '', old = '', operator = '', place = '', type = '', value = ''] = update;
    const [computed, result] = newValue(operator, type, old, value);
    return [`${old} = load ${type}, ptr ${place}, align ${alignOf(type)}`, ...computed, `store ${type} ${result}, ptr ${place}, align ${alignOf(type)}`].map((it) => indent + it);
  }
  const exchange = EXCHANGE.exec(line);
  if (exchange !== null) {
    const [, indent = '', pair = '', place = '', type = '', expected = '', value = ''] = exchange;
    const both = `{ ${type}, i1 }`;
    return [
      `${pair}.old = load ${type}, ptr ${place}, align ${alignOf(type)}`,
      `${pair}.same = icmp eq ${type} ${pair}.old, ${expected}`,
      `${pair}.kept = select i1 ${pair}.same, ${type} ${value}, ${type} ${pair}.old`,
      `store ${type} ${pair}.kept, ptr ${place}, align ${alignOf(type)}`,
      `${pair}.half = insertvalue ${both} poison, ${type} ${pair}.old, 0`,
      `${pair} = insertvalue ${both} ${pair}.half, i1 ${pair}.same, 1`,
    ].map((it) => indent + it);
  }
  if (FENCE.test(line)) return [];
  if (line.includes('@llvm.')) {
    const same = line
      .replace(KEEP_ORDER, (_, name: string, type: string, value: string) => `${name} = select i1 true, ${type} ${value}, ${type} poison`)
      .replace(OF_THREAD, '$1 = getelementptr i8, ptr $2, i64 0');
    return [same.replace(FUNCTION, (_, name: string, type: string) => `@standin_${name.replaceAll('.', '_')}_${type}`).replace(TABLE, '@standin_tbl1_v16i8(')];
  }
  return [line.replace(TO_NUMBER, '$1 = call i64 @standin_ptrtoint(ptr $2)').replace(TO_POINTER, '$1 = call ptr @standin_inttoptr(i64 $2)')];
}

/** A thread-local as `translate` defines one. All are words that start as zero. */
const THREAD_LOCAL = /^(@\S+) = .*\bthread_local global (.*)$/gm;
const WORD_OF_ZERO = '[8 x i8] zeroinitializer, align 8';

/** Gives the module that starts the program of a crate, and that calls a function with the thread-locals of a new thread. */
export function enterProgram(name: string, modules: readonly string[]): string {
  const words = modules.flatMap((module) => [...module.matchAll(THREAD_LOCAL)]).filter(([line]) => !line.includes(' external '));
  const other = words.find(([, , type]) => type !== WORD_OF_ZERO);
  if (other !== undefined) throw new Error(`judge/ub/standins.ts doesn't know a thread-local like ${other[0]}`);
  const names = words.map(([, word = '']) => word);
  return [
    `declare i8 @"${name}.rattle_main"()`,
    'define i32 @main() {',
    `  %own = call i8 @"${name}.rattle_main"()`,
    '  %status = zext i8 %own to i32',
    '  ret i32 %status',
    '}',
    ...names.map((word) => `${word} = external hidden thread_local global [8 x i8], align 8`),
    'define void @in_new_thread(ptr %entry, ptr %argument) {',
    // A word may hold a pointer, which stays one if it moves as bytes.
    ...names.flatMap((word, index) => [`  %kept${index} = load <8 x b8>, ptr ${word}, align 8`, `  store i64 0, ptr ${word}, align 8`]),
    '  call void %entry(ptr %argument)',
    ...names.map((word, index) => `  store <8 x b8> %kept${index}, ptr ${word}, align 8`),
    '  ret void',
    '}',
    '',
  ].join('\n');
}

/** Gives a module that `llubi` can read. */
export function withStandins(module: string): string {
  return `${module.split('\n').flatMap(replaceLine).join('\n')}\n${DECLARED.join('\n')}\n`;
}
