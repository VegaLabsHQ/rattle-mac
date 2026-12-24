/* The order of a build. */

/** Orders these and all that they depend on, even indirectly, so that each comes after its dependencies. Those are followed in
 * the order in which `dependenciesOf` gives them. Throws if one depends on itself, and names those on the way. */
export function dependenciesFirst(tops: readonly string[], dependenciesOf: (name: string) => readonly string[]): string[] {
  const done = new Set<string>();
  const path: string[] = [];
  const visit = (name: string): void => {
    if (done.has(name)) return;
    if (path.includes(name)) throw new Error(`these depend on each other: ${[...path.slice(path.indexOf(name)), name].join(', ')}`);
    path.push(name);
    dependenciesOf(name).forEach(visit);
    path.pop();
    done.add(name);
  };
  tops.forEach(visit);
  return [...done];
}
