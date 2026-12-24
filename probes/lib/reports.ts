/* Has a program fail, and reads the crash report that macOS writes of it. */
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { copyFileSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { homedir } from 'node:os';
import { basename, join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

const REPORTS = join(homedir(), 'Library/Logs/DiagnosticReports');
/** macOS writes a report within ten seconds on a quiet computer. But one process writes those of all programs, with less priority than a
 * compiler has. With a load of 100 on 15 cores it has taken more than two minutes. So this is for all reports of this process together,
 * and less than the items of the judge may take. */
const MOST_SECONDS_FOR_REPORTS = 900;

/** Which program fails, and how. */
export interface CrashRequest {
  readonly program: string;
  /** The arguments that make it fail */
  readonly args: readonly string[];
  /** The signal that has to end it */
  readonly signal: NodeJS.Signals;
  /** Where the report is kept */
  readonly kept: string;
}

/** What is read here of a crash report. */
interface Report {
  readonly pid: number;
  readonly usedImages: readonly { readonly name?: string }[];
  readonly threads: readonly { readonly triggered?: boolean; readonly frames: readonly ReportFrame[] }[];
}

/** A function that was active when the program ended. */
export interface ReportFrame {
  readonly imageIndex: number;
  readonly imageOffset: number;
  readonly symbol?: string;
  /** Whether it is of a function that was inlined into that of the next frame, which is at the same place. macOS only knows
   * this if it has found the .dSYM. */
  readonly inline?: boolean;
}

function isReport(value: unknown): value is Report {
  return typeof value === 'object' && value !== null && 'pid' in value && 'usedImages' in value && Array.isArray(value.usedImages) && 'threads' in value && Array.isArray(value.threads);
}

/** Reads a report, whose first line is a summary. macOS may still be writing it, and another run of this takes its own away. */
function readReport(path: string): Report | undefined {
  try {
    const text = readFileSync(path, 'utf8');
    const report: unknown = JSON.parse(text.slice(text.indexOf('\n')));
    return isReport(report) ? report : undefined;
  } catch (error) {
    if (error instanceof SyntaxError || (error instanceof Error && 'code' in error && error.code === 'ENOENT')) return undefined;
    throw error;
  }
}

/** How many programs this process has had fail */
let copies = 0;
/** When this process stops waiting for reports */
let end = Number.POSITIVE_INFINITY;

/** Has a program fail, and gives what the report says of the frames in it, from the innermost out. Takes the report away.
 *
 * macOS writes 25 reports of programs with one name, and then hardly any for hours. It counts those that were taken away too. So what
 * fails is a copy, whose name only this run has. */
export async function crash({ program, ...request }: CrashRequest): Promise<ReportFrame[]> {
  copies += 1;
  if (copies === 1) end = performance.now() + MOST_SECONDS_FOR_REPORTS * 1000;
  const copy = `${program}_${process.pid}_${copies}`;
  copyFileSync(program, copy);
  try {
    return await crashCopy({ program: copy, ...request });
  } finally {
    rmSync(copy);
  }
}

async function crashCopy({ program, args, signal: expected, kept }: CrashRequest): Promise<ReportFrame[]> {
  const child = spawn(program, args, { stdio: 'ignore' });
  const [, signal]: unknown[] = await once(child, 'close');
  if (signal !== expected) throw new Error(`${program} ended with ${String(signal)}, and not with ${expected}`);
  const name = basename(program);
  while (performance.now() < end) {
    for (const file of readdirSync(REPORTS).filter((own) => own.startsWith(`${name}-`) && own.endsWith('.ips'))) {
      const report = readReport(join(REPORTS, file));
      if (report === undefined || report.pid !== child.pid) continue;
      copyFileSync(join(REPORTS, file), kept);
      rmSync(join(REPORTS, file));
      const frames = report.threads.find(({ triggered }) => triggered === true)?.frames ?? [];
      return frames.filter(({ imageIndex }) => report.usedImages[imageIndex]?.name === name);
    }
    await sleep(200);
  }
  throw new Error(`macOS has written no report of ${program} within the ${MOST_SECONDS_FOR_REPORTS} s that all reports may take`);
}
