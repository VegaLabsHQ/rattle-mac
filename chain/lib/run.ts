/* Runs another program and gives what it printed. A failure carries the program's own error output. */
import { spawnSync } from 'node:child_process';

/** What a program is started with, besides its arguments. */
export interface RunOptions {
  readonly cwd?: string;
  readonly env?: NodeJS.ProcessEnv;
  readonly input?: string;
}

/** Runs a program to its end and gives its standard output. Throws if it cannot start or fails. */
export function run(command: string, args: readonly string[], options: RunOptions = {}): Buffer {
  const result = spawnSync(command, args, { ...options, maxBuffer: Number.POSITIVE_INFINITY });
  if (result.error !== undefined) throw new Error(`${command} did not start: ${result.error.message}`);
  if (result.status !== 0) {
    const ending = result.signal === null ? `exit code ${result.status}` : `signal ${result.signal}`;
    throw new Error(`${command} ${args.join(' ')}\nended with ${ending}: ${result.stderr.toString().trim()}`);
  }
  return result.stdout;
}

/** Runs a program to its end and gives its standard output as one trimmed text. */
export function runText(command: string, args: readonly string[], options: RunOptions = {}): string {
  return run(command, args, options).toString().trim();
}
