/* Faults that are put into copies of the translator, to see whether the programs show them. */
import type { Fault } from '../../mir/lib/planted.ts';
import { ALIGNMENT } from './alignment.ts';

/** A fault, and the program that must show it. */
export interface Planted {
  readonly fault: Fault;
  readonly program: string;
}

export const PLANTED: readonly Planted[] = [
  {
    // It takes one lane of a shuffle from the wrong place.
    fault: {
      name: 'shuffle-index',
      file: 'translate/src/body/vectors.rs',
      right: '                _ if index < first => format!("i32 {index}"),\n',
      wrong: '                1 if first > 1 => "i32 0".into(),\n                _ if index < first => format!("i32 {index}"),\n',
    },
    program: 'codegen/optimizing/tests/vectors/shuffle',
  },
  {
    // It aligns what is on the stack no more than the stack itself.
    fault: {
      name: 'stack-alignment',
      file: 'translate/src/body.rs',
      right: '            "  {name} = alloca [{size} x i8], align {align}"\n',
      wrong: '            "  {name} = alloca [{size} x i8], align {}", align.min(16)\n',
    },
    program: ALIGNMENT,
  },
];
