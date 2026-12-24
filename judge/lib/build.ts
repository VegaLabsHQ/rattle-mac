/* Builds the programs that the judges run. All of them use this, so they judge the code that a user of the compiler gets.
 * usage: node judge/lib/build.ts --manifest VRC_JSON --level O1|O3 --out FILE [--vrc FILE]
 * It first brings the toolchain of this worktree up to date. One that builds many programs does that once with `developmentVrc`, and
 * then gives the `vrc` of that toolchain. */
import { parseArgs } from 'node:util';
import { type Limits, runMeasured } from '../../chain/lib/measure.ts';
import { developmentVrc } from '../../chain/toolchain.ts';

/** The levels that programs are built at: `O1` while they are edited, and `O3` for a release. */
export const LEVELS = ['O1', 'O3'] as const;

/** Which program to build. */
export interface ProgramRequest {
  /** The path of its `vrc.json` */
  readonly manifest: string;
  readonly level: (typeof LEVELS)[number];
  /** The executable to write */
  readonly out: string;
  /** The folder of what `vrc` keeps, if that isn't the one that all worktrees share. Random programs would fill that up */
  readonly store?: string;
  /** What `vrc` itself may take */
  readonly limits?: Limits;
}

/** What `vrc build` is given for each level. */
const OPTIONS: Readonly<Record<ProgramRequest['level'], readonly string[]>> = { O1: [], O3: ['--release'] };

/** Builds a program with the toolchain of this worktree. Throws with the errors of the compiler if it can't. */
export async function buildProgram({ manifest, level, out, store, limits }: ProgramRequest, vrc: string = developmentVrc()): Promise<void> {
  // If all goes well, it only says how long it took.
  await runMeasured(vrc, ['build', '--manifest', manifest, '--out', out, ...OPTIONS[level], ...(store === undefined ? [] : ['--store', store])], { isQuiet: true, ...(limits && { limits }) });
}

if (import.meta.main) {
  const text = { type: 'string' } as const;
  const { manifest, level: named, out, vrc } = parseArgs({ options: { manifest: text, level: text, out: text, vrc: text } }).values;
  const level = LEVELS.find((it) => it === named);
  if (manifest === undefined || level === undefined || out === undefined) throw new Error('usage: node judge/lib/build.ts --manifest VRC_JSON --level O1|O3 --out FILE [--vrc FILE]');
  try {
    await buildProgram({ manifest, level, out }, vrc);
  } catch (error) {
    // What the compiler says is all that matters, and not where this script was.
    console.error(error instanceof Error ? error.message : error);
    process.exitCode = 1;
  }
}
