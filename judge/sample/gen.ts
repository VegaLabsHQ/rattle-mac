/* Writes a large made-up program, to measure how long builds take: 28 crates with 200,000 lines.
 * usage: node judge/sample/gen.ts --out FOLDER [--seed NUMBER]
 * One seed always gives the same files. One crate has 50,000 lines, and eleven of the others use it.
 * Two have 20,000 to 25,000 lines, and the other 25 have 1,000 to 8,000. All functions are reached from `main`, which prints one number. The functions that measurements edit are marked with the names in `EDITS`. */
import { mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { parseArgs } from 'node:util';

/** Gives the next number of a fixed sequence, from 0 up to a limit. */
type Random = (limit: number) => number;

/** A file, by its path from the folder of the program. */
export interface SampleFile {
  readonly path: string;
  readonly text: string;
}

/** A crate of the program. */
interface CratePlan {
  readonly name: string;
  readonly lines: number;
  /** The crates of the program that it uses */
  readonly uses: readonly string[];
}

/** Some items of a module, and an expression that uses them. That is a `u64` made of a variable `seed`. */
interface Piece {
  readonly lines: readonly string[];
  readonly call: string;
}

/** Writes a piece. The number is in the names of its items, so that no two in a module have one name. */
type Template = (number: string, random: Random) => Piece;

/** The large crate in the middle, and the crate with `main`. */
export const CENTER = 'center';
export const PROGRAM = 'app';

/** A line to edit: its file, and the text before the number in it that is changed. */
export interface Edit {
  readonly what: string;
  readonly file: string;
  readonly before: string;
}

/** What is edited to measure the time until the program is linked again. */
export const EDITS: readonly Edit[] = [
  { what: 'a function of a crate that no other uses', file: `${PROGRAM}/src/edited.rs`, before: 'let own_step: u64 = ' },
  { what: 'a plain function of the 50,000 line crate', file: `${CENTER}/src/edited.rs`, before: 'let plain_step: u64 = ' },
  { what: 'a generic function of the 50,000 line crate', file: `${CENTER}/src/edited.rs`, before: 'let generic_step: u64 = ' },
];

/** How many lines a module has, about. */
const MODULE_LINES = 500;
const TOTAL_LINES = 200_000;
const CENTER_LINES = 50_000;

const NOUNS = ['frame', 'layer', 'sprite', 'bone', 'curve', 'track', 'panel', 'shape', 'brush', 'tile', 'event', 'asset', 'light', 'joint', 'sound', 'page'];
const VERBS = ['collect', 'measure', 'arrange', 'resolve', 'combine', 'advance', 'reduce', 'sample', 'rebuild', 'compare', 'encode', 'balance'];
const TYPES = ['u8', 'u16', 'u32', 'i16', 'i32', 'i64'] as const;

/** A generator of numbers with a period of 2^32, known as mulberry32. */
function randomFrom(seed: number): Random {
  let state = seed >>> 0;
  return (limit) => {
    state = (state + 0x6d2b79f5) >>> 0;
    let word = Math.imul(state ^ (state >>> 15), state | 1);
    word ^= word + Math.imul(word ^ (word >>> 7), word | 61);
    return Math.floor((((word ^ (word >>> 14)) >>> 0) / 2 ** 32) * limit);
  };
}

function pick<Item>(items: readonly Item[], random: Random): Item {
  const item = items[random(items.length)];
  if (item === undefined) throw new Error('there is nothing to pick from');
  return item;
}

function capitalized(word: string): string {
  return `${word.slice(0, 1).toUpperCase()}${word.slice(1)}`;
}

/** A struct with some fields, and methods that compute with them. */
const structure: Template = (number, random) => {
  const [noun, verb] = [pick(NOUNS, random), pick(VERBS, random)];
  const name = `${capitalized(noun)}${number}`;
  const fields = Array.from({ length: 3 + random(4) }, (_, index) => ({ field: `${pick(NOUNS, random)}_${index}`, type: pick(TYPES, random) }));
  const [step, limit] = [3 + random(90), 100 + random(900)];
  return {
    lines: [
      `/// What a ${noun} holds while the ${pick(NOUNS, random)} is made.`,
      '#[derive(Clone, Copy, Debug, PartialEq)]',
      `pub struct ${name} {`,
      ...fields.map(({ field, type }) => `    pub ${field}: ${type},`),
      '    pub weight: f32,',
      '}',
      '',
      `impl ${name} {`,
      `    /// Makes a ${noun} of a number.`,
      '    pub fn new(seed: u64) -> Self {',
      `        ${name} {`,
      ...fields.map(({ field, type }, index) => `            ${field}: (seed >> ${3 * index + random(3)}) as ${type},`),
      `            weight: (seed % ${limit}) as f32 * 0.5,`,
      '        }',
      '    }',
      '',
      '    /// The sum of all that it holds, with a limit for each.',
      '    pub fn total(&self) -> i64 {',
      '        let mut total: i64 = 0;',
      ...fields.flatMap(({ field }, index) => [`        let ${field} = self.${field} as i64 % ${limit + index};`, `        total += ${field} * ${step + index};`]),
      `        if total < 0 {`,
      `            return -total + ${step};`,
      '        }',
      '        total',
      '    }',
      '',
      `    /// Lets it ${verb} once more, and says whether it had room.`,
      `    pub fn ${verb}(&mut self, by: ${fields[0]?.type}) -> bool {`,
      `        self.weight = self.weight * 0.75 + by as f32;`,
      `        match self.${fields[0]?.field}.checked_add(by) {`,
      '            Some(next) => {',
      `                self.${fields[0]?.field} = next;`,
      '                true',
      '            }',
      '            None => {',
      `                self.${fields[0]?.field} = 0;`,
      '                false',
      '            }',
      '        }',
      '    }',
      '}',
      '',
      `/// Makes some of these and adds them up.`,
      `pub fn ${verb}_${number}(seed: u64) -> u64 {`,
      '    let mut sum: u64 = 0;',
      `    for index in 0..${4 + random(8)}u64 {`,
      `        let mut own = ${name}::new(seed.wrapping_mul(index + ${step}));`,
      `        if own.${verb}(${1 + random(9)}) {`,
      '            sum = sum.wrapping_add(own.total() as u64);',
      '        } else {',
      '            sum ^= index << 7;',
      '        }',
      '    }',
      '    sum',
      '}',
    ],
    call: `${verb}_${number}(seed)`,
  };
};

/** An enum whose variants hold different things, and a function that takes them apart. */
const variants: Template = (number, random) => {
  const name = `${capitalized(pick(NOUNS, random))}Kind${number}`;
  const [a, b, c] = [2 + random(30), 5 + random(300), 1 + random(12)];
  return {
    lines: [
      `/// The ways in which a ${pick(NOUNS, random)} can end.`,
      '#[derive(Clone, Debug, PartialEq)]',
      `pub enum ${name} {`,
      '    Empty,',
      '    Point { x: i32, y: i32 },',
      '    Span(u32, u32),',
      '    Named(String),',
      '}',
      '',
      `/// Chooses one of them.`,
      `pub fn choose_${number}(seed: u64) -> ${name} {`,
      '    match seed % 5 {',
      `        0 => ${name}::Empty,`,
      `        1 | 2 => ${name}::Point { x: (seed % ${b}) as i32, y: ${a} - (seed % 7) as i32 },`,
      `        3 => ${name}::Span((seed % ${b}) as u32, ${c}),`,
      `        _ => ${name}::Named(format!("${pick(NOUNS, random)} {}", seed % ${b})),`,
      '    }',
      '}',
      '',
      '/// How much room it takes.',
      `pub fn room_${number}(kind: &${name}) -> u64 {`,
      '    match kind {',
      `        ${name}::Empty => ${c},`,
      `        ${name}::Point { x, y } if x > y => (x - y) as u64,`,
      `        ${name}::Point { x, y } => (y - x) as u64 + ${a},`,
      `        ${name}::Span(from, count) => u64::from(*from) * u64::from(*count),`,
      `        ${name}::Named(name) => name.len() as u64 * ${a},`,
      '    }',
      '}',
      '',
      `pub fn visit_${number}(seed: u64) -> u64 {`,
      '    let mut sum = 0u64;',
      `    for index in 0..${5 + random(6)} {`,
      `        let kind = choose_${number}(seed / (index + 1));`,
      `        sum = sum.rotate_left(3) ^ room_${number}(&kind);`,
      '    }',
      '    sum',
      '}',
    ],
    call: `visit_${number}(seed)`,
  };
};

/** A trait, some types that have it, and a list of any of them. */
const objects: Template = (number, random) => {
  const trait = `${capitalized(pick(VERBS, random))}${number}`;
  const count = 2 + random(3);
  const types = Array.from({ length: count }, (_, index) => `${capitalized(pick(NOUNS, random))}Part${number}${'ABCDE'[index]}`);
  return {
    lines: [
      '/// A step that keeps something between two calls.',
      `pub trait ${trait} {`,
      '    fn step(&mut self, input: u64) -> u64;',
      '',
      '    fn name(&self) -> &str {',
      `        "${pick(NOUNS, random)}"`,
      '    }',
      '}',
      ...types.flatMap((type, index) => {
        const [add, turn] = [1 + random(999), 1 + random(31)];
        return [
          '',
          `pub struct ${type} {`,
          '    kept: u64,',
          ...(index % 2 === 1 ? ['    history: Vec<u32>,'] : []),
          '}',
          '',
          `impl ${trait} for ${type} {`,
          '    fn step(&mut self, input: u64) -> u64 {',
          `        self.kept = self.kept.rotate_left(${turn}) ^ input.wrapping_add(${add});`,
          ...(index % 2 === 1 ? ['        self.history.push((self.kept >> 40) as u32);', '        self.kept + self.history.len() as u64'] : ['        self.kept']),
          '    }',
          ...(index === 0 ? ['', '    fn name(&self) -> &str {', `        "${pick(VERBS, random)}"`, '    }'] : []),
          '}',
        ];
      }),
      '',
      '/// Has all of them take a step, some times.',
      `pub fn drive_${number}(seed: u64) -> u64 {`,
      `    let mut steps: Vec<Box<dyn ${trait}>> = Vec::new();`,
      ...types.map((type, index) => `    steps.push(Box::new(${type} { kept: seed ^ ${index}${index % 2 === 1 ? ', history: Vec::new()' : ''} }));`),
      '    let mut sum = 0u64;',
      `    for round in 0..${3 + random(5)}u64 {`,
      '        for step in steps.iter_mut() {',
      '            sum = sum.wrapping_add(step.step(round + seed)) ^ step.name().len() as u64;',
      '        }',
      '    }',
      '    sum',
      '}',
    ],
    call: `drive_${number}(seed)`,
  };
};

/** Counts and looks up in maps. */
const maps: Template = (number, random) => {
  const [map, noun] = [pick(['BTreeMap', 'HashMap'], random), pick(NOUNS, random)];
  const [limit, shift] = [12 + random(40), 50 + random(10)];
  return {
    lines: [
      `/// Counts how often each ${noun} comes, and looks some of them up.`,
      `pub fn count_${number}(seed: u64) -> u64 {`,
      `    let mut counts: ${map}<u32, u32> = ${map}::new();`,
      '    let mut state = seed | 1;',
      `    for index in 0..${limit}u32 {`,
      '        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);',
      `        let key = (state >> ${shift}) as u32 % ${5 + random(20)} + index % 3;`,
      '        *counts.entry(key).or_insert(0) += 1;',
      '    }',
      '    let mut total = 0u64;',
      `    for key in 0..${8 + random(16)}u32 {`,
      '        if let Some(count) = counts.get(&key) {',
      '            total += u64::from(key) * u64::from(*count);',
      '        } else {',
      `            total += ${1 + random(5)};`,
      '        }',
      '    }',
      '    if counts.remove(&3).is_some() {',
      '        total += counts.len() as u64;',
      '    }',
      '    total',
      '}',
    ],
    call: `count_${number}(seed)`,
  };
};

/** Lists, sorting, iterators and closures. */
const lists: Template = (number, random) => {
  const [noun, verb] = [pick(NOUNS, random), pick(VERBS, random)];
  const [size, factor, least] = [8 + random(24), 3 + random(97), 10 + random(400)];
  return {
    lines: [
      `/// Puts the numbers of each ${noun} in order, and leaves out those that are too small.`,
      `fn ordered_${number}(seed: u64) -> Vec<(u32, u32)> {`,
      `    let mut items: Vec<(u32, u32)> = Vec::with_capacity(${size});`,
      `    for index in 0..${size}u32 {`,
      `        let key = (seed >> (index % 32)) as u32 % ${1000 + random(9000)};`,
      '        items.push((key, index));',
      '    }',
      '    items.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));',
      `    items.retain(|item| item.0 >= ${least});`,
      '    items',
      '}',
      '',
      `/// Has them ${verb} with a factor that depends on the first one.`,
      `pub fn ${verb}_all_${number}(seed: u64) -> u64 {`,
      `    let items = ordered_${number}(seed);`,
      '    let first = match items.first() {',
      '        Some(item) => u64::from(item.0),',
      `        None => return ${factor},`,
      '    };',
      `    let scale = |value: u32| u64::from(value) * ${factor} + first;`,
      '    let sum: u64 = items.iter().map(|item| scale(item.0) ^ u64::from(item.1)).sum();',
      `    let large = items.iter().filter(|item| item.0 % ${2 + random(5)} == 0).count();`,
      '    let last = items.iter().rev().take(3).fold(0u64, |all, item| all * 31 + u64::from(item.0));',
      '    sum.wrapping_add(last) ^ large as u64',
      '}',
    ],
    call: `${verb}_all_${number}(seed)`,
  };
};

/** Writes and reads text. */
const texts: Template = (number, random) => {
  const [noun, other] = [pick(NOUNS, random), pick(NOUNS, random)];
  const separator = pick([',', ';', '|', '/'], random);
  return {
    lines: [
      `/// Writes the ${noun} as it is in a file.`,
      `fn written_${number}(seed: u64) -> String {`,
      `    let mut text = String::from("${other}");`,
      `    for index in 0..${3 + random(5)}u64 {`,
      `        text.push('${separator}');`,
      `        text.push_str(&(seed >> (index * ${4 + random(5)}) & ${255 + random(2000)}).to_string());`,
      '    }',
      '    text',
      '}',
      '',
      `/// Reads that. The first word is no number, and an error is the place of the first other one.`,
      `fn read_${number}(text: &str) -> Result<Vec<u32>, usize> {`,
      '    let mut numbers = Vec::new();',
      `    for (index, word) in text.split('${separator}').enumerate() {`,
      '        if index == 0 {',
      '            continue;',
      '        }',
      '        match word.parse::<u32>() {',
      '            Ok(number) => numbers.push(number),',
      '            Err(_) => return Err(index),',
      '        }',
      '    }',
      '    Ok(numbers)',
      '}',
      '',
      `fn checked_${number}(text: &str) -> Result<u64, usize> {`,
      `    let numbers = read_${number}(text)?;`,
      '    let sum = numbers.iter().fold(0u64, |sum, number| sum * 7 + u64::from(*number));',
      '    Ok(sum + numbers.len() as u64)',
      '}',
      '',
      `pub fn round_trip_${number}(seed: u64) -> u64 {`,
      `    match checked_${number}(&written_${number}(seed)) {`,
      '        Ok(sum) => sum,',
      '        Err(place) => place as u64,',
      '    }',
      '}',
    ],
    call: `round_trip_${number}(seed)`,
  };
};

/** Numbers with a fraction, in arrays. */
const matrices: Template = (number, random) => {
  const size = pick([3, 4], random);
  const [scale, noun] = [1 + random(9), pick(NOUNS, random)];
  return {
    lines: [
      `/// Turns a ${noun} by a matrix of ${size} rows.`,
      `pub fn turned_${number}(matrix: &[[f32; ${size}]; ${size}], point: [f32; ${size}]) -> [f32; ${size}] {`,
      `    let mut out = [0.0f32; ${size}];`,
      `    for row in 0..${size} {`,
      '        let mut sum = 0.0f32;',
      `        for column in 0..${size} {`,
      '            sum += matrix[row][column] * point[column];',
      '        }',
      `        out[row] = sum.max(-${1000 * scale}.0).min(${1000 * scale}.0);`,
      '    }',
      '    out',
      '}',
      '',
      `pub fn spin_${number}(seed: u64) -> u64 {`,
      `    let mut matrix = [[0.0f32; ${size}]; ${size}];`,
      `    for index in 0..${size * size}usize {`,
      `        matrix[index / ${size}][index % ${size}] = (seed >> index & 15) as f32 * 0.${scale};`,
      '    }',
      `    let mut point = [1.0f32; ${size}];`,
      `    for _ in 0..${2 + random(4)} {`,
      `        point = turned_${number}(&matrix, point);`,
      '    }',
      '    let mut sum = 0.0f64;',
      '    for value in point.iter() {',
      '        sum += f64::from(*value);',
      '    }',
      '    (sum * 16.0) as i64 as u64',
      '}',
    ],
    call: `spin_${number}(seed)`,
  };
};

/** A generic type and generic functions, for two types. */
const generics: Template = (number, random) => {
  const name = `${capitalized(pick(NOUNS, random))}Pool${number}`;
  const [first, second] = pick([['u16', 'u64'], ['u32', 'u8'], ['u8', 'u64']] as const, random);
  const size = 4 + random(12);
  return {
    lines: [
      `/// Holds the last ${size} values that were given to it.`,
      `pub struct ${name}<T> {`,
      '    items: Vec<T>,',
      '    next: usize,',
      '}',
      '',
      `impl<T: Copy + PartialOrd> ${name}<T> {`,
      '    pub fn new() -> Self {',
      `        ${name} { items: Vec::new(), next: 0 }`,
      '    }',
      '',
      '    /// Adds a value, and gives the one whose place it takes.',
      '    pub fn put(&mut self, item: T) -> Option<T> {',
      `        if self.items.len() < ${size} {`,
      '            self.items.push(item);',
      '            return None;',
      '        }',
      '        let old = self.items[self.next];',
      '        self.items[self.next] = item;',
      `        self.next = (self.next + 1) % ${size};`,
      '        Some(old)',
      '    }',
      '',
      '    /// The largest value.',
      '    pub fn largest(&self) -> Option<T> {',
      '        let mut best = *self.items.first()?;',
      '        for item in self.items.iter() {',
      '            if *item > best {',
      '                best = *item;',
      '            }',
      '        }',
      '        Some(best)',
      '    }',
      '}',
      '',
      `fn fill_${number}<T: Copy + PartialOrd + Into<u64>>(values: &[T]) -> u64 {`,
      `    let mut pool: ${name}<T> = ${name}::new();`,
      '    let mut sum = 0u64;',
      '    for value in values.iter() {',
      '        if let Some(old) = pool.put(*value) {',
      '            sum = sum.wrapping_mul(3).wrapping_add(old.into());',
      '        }',
      '    }',
      '    match pool.largest() {',
      '        Some(best) => sum ^ best.into(),',
      '        None => sum,',
      '    }',
      '}',
      '',
      `pub fn pools_${number}(seed: u64) -> u64 {`,
      `    let first: Vec<${first}> = (0..${size + 3}u32).map(|index| (seed >> index) as ${first}).collect();`,
      `    let second: Vec<${second}> = (0..${size + 5}u32).map(|index| (seed >> (index * 2)) as ${second}).collect();`,
      `    fill_${number}(&first) ^ fill_${number}(&second)`,
      '}',
    ],
    call: `pools_${number}(seed)`,
  };
};

const TEMPLATES: readonly Template[] = [structure, variants, objects, maps, lists, texts, matrices, generics];

const HEAD = ['use std::collections::{BTreeMap, HashMap};', ''];

/** What the generic function of the large crate needs of a type. */
const SCORE = [
  '/// Something that has a score.',
  'pub trait Score {',
  '    fn score(&self) -> u64;',
  '}',
];

/** The module of the large crate that measurements edit. */
const CENTER_EDITED = [
  '//! The functions that measurements edit.',
  '',
  ...SCORE,
  '',
  'impl Score for u32 {',
  '    fn score(&self) -> u64 {',
  '        u64::from(*self)',
  '    }',
  '}',
  '',
  '/// A plain function.',
  'pub fn edited_plain(seed: u64) -> u64 {',
  '    let plain_step: u64 = 1000;',
  '    let mut sum = 0u64;',
  '    for index in 0..8u64 {',
  '        sum = sum.rotate_left(5) ^ (seed / (index + 1)).wrapping_mul(plain_step);',
  '    }',
  '    sum',
  '}',
  '',
  '/// A generic function, which each crate that uses it has a copy of.',
  'pub fn edited_generic<T: Score>(items: &[T], seed: u64) -> u64 {',
  '    let generic_step: u64 = 1000;',
  '    let mut sum = seed;',
  '    for item in items.iter() {',
  '        sum = sum.rotate_left(7) ^ item.score().wrapping_mul(generic_step);',
  '    }',
  '    sum',
  '}',
  '',
  'pub fn run(seed: u64) -> u64 {',
  '    let items: Vec<u32> = (0..6u32).map(|index| (seed >> index) as u32).collect();',
  '    edited_plain(seed) ^ edited_generic(&items, seed)',
  '}',
];

/** The module of the crate with `main` that measurements edit. */
const PROGRAM_EDITED = [
  '//! The function that measurements edit.',
  '',
  'pub fn run(seed: u64) -> u64 {',
  '    let own_step: u64 = 1000;',
  '    let mut sum = 0u64;',
  '    for index in 0..8u64 {',
  '        sum = sum.rotate_left(9) ^ (seed / (index + 1)).wrapping_mul(own_step);',
  '    }',
  '    sum',
  '}',
];

/** A module of a crate that uses the large one: it has a type of its own for the generic function, and calls the plain one. */
function userOfCenter(crate: string): string[] {
  return [
    `//! What ${crate} does with the large crate.`,
    '',
    `use ${CENTER}::edited::{Score, edited_generic, edited_plain};`,
    '',
    '#[derive(Clone, Copy)]',
    'pub struct Own {',
    '    value: u64,',
    '    factor: u16,',
    '}',
    '',
    'impl Score for Own {',
    '    fn score(&self) -> u64 {',
    '        self.value.wrapping_mul(u64::from(self.factor))',
    '    }',
    '}',
    '',
    'pub fn run(seed: u64) -> u64 {',
    '    let items: Vec<Own> = (0..5u16).map(|index| Own { value: seed >> index, factor: index }).collect();',
    '    edited_generic(&items, seed) ^ edited_plain(seed)',
    '}',
  ];
}

/** A function that adds up what the parts give. */
function runOf(calls: readonly string[], comment: string): string[] {
  return [comment, 'pub fn run(seed: u64) -> u64 {', '    let mut sum = seed;', ...calls.map((call) => `    sum = sum.rotate_left(1) ^ ${call};`), '    sum', '}'];
}

/** A module of about this many lines. */
function moduleOf(index: number, lines: number, random: Random): string[] {
  const [body, calls]: [string[], string[]] = [[], []];
  for (let number = 0; body.length < lines - calls.length - 10; number++) {
    const piece = pick(TEMPLATES, random)(`${index}_${number}`.replace('_', number % 2 === 0 ? 'a' : 'b'), random);
    body.push(...piece.lines, '');
    calls.push(piece.call);
  }
  return [`//! Part ${index}: ${calls.length} things that a crate of a large program could have.`, '', ...HEAD, ...body, ...runOf(calls, '/// Uses all of them.')];
}

/** The files of a crate. */
function filesOf({ name, lines, uses }: CratePlan, random: Random): SampleFile[] {
  const modules = new Map<string, string[]>();
  if (name === CENTER) modules.set('edited', CENTER_EDITED);
  if (name === PROGRAM) modules.set('edited', PROGRAM_EDITED);
  if (uses.includes(CENTER)) modules.set('shared', userOfCenter(name));
  const written = (): number => [...modules.values()].reduce((sum, own) => sum + own.length, 0);
  const roomFor = (): number => lines - written() - modules.size * 2 - uses.length - 20;
  for (let index = 0; roomFor() > 60; index++) modules.set(`part_${index}`, moduleOf(index, Math.min(MODULE_LINES, roomFor()), random));
  const names = [...modules.keys()];
  const isProgram = name === PROGRAM;
  const calls = [...names.map((own) => `${own}::run(seed)`), ...(isProgram ? uses.map((own) => `${own}::run(seed)`) : [])];
  const root = [
    `//! A crate of a program that was made up to measure builds. It uses ${uses.length} others.`,
    '',
    ...names.map((own) => `pub mod ${own};`),
    '',
    ...runOf(calls, '/// Uses all that this crate has.'),
    ...(isProgram ? ['', 'fn main() {', '    println!("{}", run(20261223));', '}'] : []),
  ];
  const file = (own: string, text: readonly string[]): SampleFile => ({ path: `${name}/src/${own}.rs`, text: `${text.join('\n')}\n` });
  return [file(isProgram ? 'main' : 'lib', root), ...names.map((own) => file(own, modules.get(own) ?? []))];
}

/** Which crates there are, each after those that it uses. */
function planCrates(random: Random): CratePlan[] {
  const small = Array.from({ length: 24 }, (_, index) => `part_${String(index).padStart(2, '0')}`);
  const [low, others] = [small.slice(0, 5), small.slice(5)];
  const large = ['large_one', 'large_two'].map((name) => ({ name, lines: 20_000 + random(5000) }));
  const smallLines = small.map(() => 1000 + random(7000));
  // The program takes what is left, so that there are as many lines as there should be.
  const wanted = TOTAL_LINES - CENTER_LINES - large.reduce((sum, { lines }) => sum + lines, 0) - 4000;
  const scale = wanted / smallLines.reduce((sum, lines) => sum + lines, 0);
  const lines = new Map(small.map((name, index) => [name, Math.min(8000, Math.max(1000, Math.round((smallLines[index] ?? 0) * scale)))]));
  const linesOf = (name: string): number => lines.get(name) ?? 0;
  // With the program and the two large ones, eleven use the center.
  const users = new Set(others.slice(0, 8));
  const some = (): string[] => low.filter(() => random(3) > 0);
  const own = [
    ...low.map((name, index) => ({ name, lines: linesOf(name), uses: low.slice(0, index).filter(() => random(3) === 0) })),
    { name: CENTER, lines: CENTER_LINES, uses: low },
    ...others.map((name) => ({ name, lines: linesOf(name), uses: [...some(), ...(users.has(name) ? [CENTER] : [])] })),
    ...large.map((it) => ({ ...it, uses: [...some(), CENTER] })),
  ];
  const rest = TOTAL_LINES - own.reduce((sum, it) => sum + it.lines, 0);
  return [...own, { name: PROGRAM, lines: Math.min(8000, Math.max(1000, rest)), uses: own.map((it) => it.name) }];
}

/** Makes all files of the program. */
export function generate(seed: number): SampleFile[] {
  const random = randomFrom(seed);
  const crates = planCrates(random);
  const manifest = {
    format: 1,
    program: PROGRAM,
    target: 'aarch64-macos',
    minimumSystem: '14.4',
    crates: crates.map(({ name, uses }) => ({
      name,
      root: `${name}/src/${name === PROGRAM ? 'main' : 'lib'}.rs`,
      dependencies: ['core', 'std', ...uses],
      edition: 2024,
      features: [],
      env: {},
      debugAssertions: true,
      library: name !== PROGRAM,
    })),
    link: { c: [], frameworks: [], archives: [], bundle: null },
    axioms: [],
  };
  return [{ path: 'vrc.json', text: `${JSON.stringify(manifest, null, 2)}\n` }, ...crates.flatMap((crate) => filesOf(crate, random))];
}

/** Writes the program into a folder, in place of what was there. */
export function writeSample(folder: string, seed: number): SampleFile[] {
  const files = generate(seed);
  rmSync(folder, { recursive: true, force: true });
  for (const { path, text } of files) {
    const file = join(folder, path);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, text);
  }
  return files;
}

/** The seed of the program that is measured. */
export const SEED = 1;

if (import.meta.main) {
  const { out, seed = String(SEED) } = parseArgs({ options: { out: { type: 'string' }, seed: { type: 'string' } } }).values;
  if (out === undefined || !/^\d+$/.test(seed)) throw new Error('usage: node judge/sample/gen.ts --out FOLDER [--seed NUMBER]');
  const lines = new Map<string, number>();
  for (const { path, text } of writeSample(out, Number(seed))) {
    const [crate = ''] = path.split('/');
    lines.set(crate, (lines.get(crate) ?? 0) + text.split('\n').length - 1);
  }
  lines.delete('vrc.json');
  for (const [crate, count] of lines) console.log(`${crate} ${count}`);
  console.log(`${lines.size} crates, ${[...lines.values()].reduce((sum, count) => sum + count, 0)} lines`);
}
