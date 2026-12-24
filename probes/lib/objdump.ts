/* Reads the machine code of a program, to find what doesn't run on every Mac that we support. */
import { homedir } from 'node:os';
import { join } from 'node:path';
import { runText } from '../../chain/lib/run.ts';
import { readPins } from '../../pins/pins.ts';

/** The oldest processor that our programs run on. An instruction that it doesn't have is `<unknown>` in what `llvm-objdump` writes. */
const OLDEST_PROCESSOR = 'apple-m1';

/** What was found in the machine code of a program. */
export interface MachineCode {
  /** How many instructions were read */
  readonly instructions: number;
  /** Those that the oldest processor doesn't have */
  readonly unknown: readonly string[];
  /** Those that have the register x18. macOS keeps it for itself, and may change it at any time */
  readonly reserved: readonly string[];
}

/** Reads what `llvm-objdump -d` wrote: a line with an address for each instruction, after one for the function that they are in. */
export function readDisassembly(text: string): MachineCode {
  let [place, instructions] = ['no function', 0];
  const [unknown, reserved]: [string[], string[]] = [[], []];
  for (const line of text.split('\n')) {
    place = /^[0-9a-f]+ <(.+)>:$/.exec(line)?.[1] ?? place;
    const [, address, instruction] = /^\s*([0-9a-f]+):\s+(\S.*)$/.exec(line) ?? [];
    if (instruction === undefined) continue;
    instructions += 1;
    const found = `${instruction.replaceAll(/\s+/g, ' ')} at ${address} in ${place}`;
    if (instruction.includes('<unknown>')) unknown.push(found);
    // What follows a `;` or is in `<>` is a remark, or the name of a function.
    if (/\b[wx]18\b/.test(instruction.replaceAll(/<.*>|;.*/g, ''))) reserved.push(found);
  }
  return { instructions, unknown, reserved };
}

/** Reads all machine code of a program or an object. */
export function readMachineCode(program: string): MachineCode {
  const objdump = join(homedir(), `.cache/vega/llvm-${readPins().tools.llvm}/bin/llvm-objdump`);
  const code = readDisassembly(runText(objdump, ['-d', `--mcpu=${OLDEST_PROCESSOR}`, '--no-show-raw-insn', program]));
  if (code.instructions === 0) throw new Error(`${program} has no machine code`);
  return code;
}
