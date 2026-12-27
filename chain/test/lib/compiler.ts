/* The compiler with our patches, for the tests of what it does. */
import { developmentToolchain, type Toolchain } from '../../toolchain.ts';

/** The toolchain of this worktree, or why the tests that need it can't run. */
function findToolchain(): Toolchain | string {
  try {
    return developmentToolchain();
  } catch (error) {
    return String(error);
  }
}

const found = findToolchain();

/** What a test that runs the compiler has for its options. `judge/patched` makes the toolchain first, and lets no test be skipped. */
export const needsCompiler = { skip: typeof found === 'string' && found };

export function toolchain(): Toolchain {
  if (typeof found === 'string') throw new Error(found);
  return found;
}
