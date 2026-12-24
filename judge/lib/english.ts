/* Finds Hangul in code, whose text is all English. */

const HANGUL = /\p{Script=Hangul}/u;

/** The places where a file has Hangul, as `file:line: text`. A file with a zero byte isn't text, and any bytes in it may look like a letter. */
export function hangulLines(file: string, content: Buffer): string[] {
  const inName = HANGUL.test(file) ? [`${file}: the name of the file`] : [];
  if (content.includes(0)) return inName;
  const lines = content.toString('utf8').split('\n');
  return [...inName, ...lines.flatMap((line, index) => (HANGUL.test(line) ? [`${file}:${index + 1}: ${line.trim()}`] : []))];
}
