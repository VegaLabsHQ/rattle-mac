/* Finds what one version of LLVM reads in textual IR and another doesn't. */

/** Ways to write a number with a fraction that not every LLVM reads for every value: `ret float 1.0` is right for all, but Apple's clang 21
 * refuses `ret float 0.1`, which LLVM 23.1.1 rounds. Only LLVM 23.1.1 reads `f0x3DCCCCCD` and `+inf`. All read the bits of a `double`, as in
 * `0x3FB99999A0000000`, for both types. */
const NUMBERS = /(?<![\w.$-])(?:[-+]?\d+\.\d*(?:[eE][-+]?\d+)?|f0x[0-9A-Fa-f]+|[-+](?:inf|q?nan|snan)\b)/g;

/** What is in quotes is a name, an attribute or some text, and `;` starts a comment. */
function codeOf(line: string): string {
  return line.replaceAll(/"[^"]*"/g, '""').replace(/;.*$/, '');
}

/** Gives each number of a module that not every LLVM reads, with its line. */
export function oddNumbers(module: string): string[] {
  return module.split('\n').flatMap((line, index) => (codeOf(line).match(NUMBERS) ?? []).map((number) => `line ${index + 1}: ${number.trim()}`));
}
