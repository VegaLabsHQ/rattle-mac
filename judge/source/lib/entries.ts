/* Checks the examples of `differences.json`: both compilers have to print what it says, or the entry is out of date. */
import type { Entry } from '../classify.ts';
import { linesOf } from './compare.ts';
import { withBuilds } from './judge.ts';
import { readProgram } from './program.ts';
import { pruneAndBuild } from './prune.ts';
import { runAll, type Way } from './runs.ts';
import type { Tools } from './tools.ts';

/** The ways that print the outputs of an example. */
const WAYS: readonly Way[] = ['rustc-O0', 'rustc-O3', 'O1'];

/** Runs the example of each entry with both compilers. Throws if one prints something else than the entry says. */
export async function checkEntries(entries: readonly Entry[], tools: Tools, vrc: string): Promise<void> {
  if (entries.length === 0) return;
  await withBuilds('entries', tools, vrc, async (builds) => {
    const whole = readProgram(entries.map(({ example }, index) => `mod part${index + 1} { \n}\nmod case${index + 1} { use support::*; \n${example.source}\n}`).join('\n'));
    const { program, programs, messages } = await pruneAndBuild(builds, whole, 'cases', WAYS);
    const lost = entries.filter((_, index) => !program.cases.some(({ id }) => id === index + 1));
    if (lost.length > 0) throw new Error(`a compiler refuses the examples ${lost.map(({ id }) => id).join(', ')}: ${messages.join('. ')}`);
    const all = await runAll(builds, tools, programs, program.cases.map(({ id }) => id), false);
    for (const [index, { id, example }] of entries.entries()) {
      if (new Set([example.rustc, example.rustcRelease, example.ours]).size === 1) throw new Error(`differences.json: the example of ${id} shows no difference`);
      for (const [way, expected] of [['rustc-O0', example.rustc], ['rustc-O3', example.rustcRelease], ['O1', example.ours]] as const) {
        const run = all.get(way)?.get(index + 1);
        // All programs say how many values are left, and that is none here.
        const printed = run && linesOf(run, way).join('\n').replace(/\n?0 live\n\nexit status 0$/, '');
        if (printed !== expected) throw new Error(`differences.json: the example of ${id} prints ${JSON.stringify(printed)} with ${way}, and not ${JSON.stringify(expected)}`);
      }
    }
  });
}
