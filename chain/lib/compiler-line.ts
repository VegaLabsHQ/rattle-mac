/* The first line of the files that a Rattle compiler writes. It names the compiler, by a hash of its source, and says what the file
 * is. An executable and the source of the shims have no such line. */

const LINE = /^rattle ([0-9a-f]{16})(?= [a-z-]+\n)/;

/** The line is shorter than this. */
const LINE_BYTES = 64;

function startOf(file: Buffer): string {
  return file.toString('latin1', 0, LINE_BYTES);
}

/** The hash of the source of the compiler that wrote a file. Gives nothing for a file without such a line. */
export function writerOf(file: Buffer): string | undefined {
  return LINE.exec(startOf(file))?.[1];
}

/** What a file would be if the compiler with this hash had written it. */
export function asWrittenBy(hash: string, file: Buffer): Buffer {
  const start = startOf(file);
  const own = start.replace(LINE, `rattle ${hash}`);
  return own === start ? file : Buffer.concat([Buffer.from(own, 'latin1'), file.subarray(start.length)]);
}
