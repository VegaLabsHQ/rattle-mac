/* Files of a GitHub release. */
import { readFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import type { ReleaseFile, ReleasePin } from '../../pins/pins.ts';
import { run, runText } from './run.ts';
import { sha256 } from './sha256.ts';

/** Puts one file of a release into a folder. */
export type Download = (release: ReleasePin, name: string, folder: string) => void;

/** Downloads a file of a release with the GitHub CLI. */
export const downloadRelease: Download = (release, name, folder) => {
  run('gh', ['release', 'download', release.release, '--repo', release.repository, '--pattern', name, '--dir', folder]);
};

/** The tags of the releases of a repository that everyone sees, or those of its drafts. An upload that was ended leaves a draft. */
export function releaseTags(repository: string, kind: 'published' | 'draft' = 'published'): string[] {
  const query = `.[] | select(.isDraft == ${kind === 'draft'}) | .tagName`;
  return linesOf(runText('gh', ['release', 'list', '--repo', repository, '--limit', '1000', '--json', 'tagName,isDraft', '--jq', query]));
}

/** The files that a release has on GitHub: a line for each, as `describeAsset` writes it. */
export function assetsOf({ repository, release }: ReleasePin): string[] {
  const query = '.assets[] | "\\(.name) \\(.size) \\(.digest)"';
  return linesOf(runText('gh', ['release', 'view', release, '--repo', repository, '--json', 'assets', '--jq', query])).toSorted();
}

/** A file in a line, as GitHub says what it has. */
export function describeAsset({ name, size, sha256: hash }: ReleaseFile): string {
  return `${name} ${size} sha256:${hash}`;
}

function linesOf(text: string): string[] {
  return text.split('\n').filter((line) => line !== '');
}

/** The name, the size and the hash of a file. */
export function describeFile(path: string): ReleaseFile {
  const bytes = readFileSync(path);
  return { name: basename(path), size: bytes.length, sha256: sha256(bytes) };
}

/** Downloads a pinned file and throws unless it has the pinned size and hash. Gives its path. */
export function downloadPinned(download: Download, release: ReleasePin, pin: ReleaseFile, folder: string): string {
  download(release, pin.name, folder);
  const path = join(folder, pin.name);
  const actual = describeFile(path);
  if (actual.size !== pin.size || actual.sha256 !== pin.sha256) {
    throw new Error(`${pin.name} of ${release.repository} has ${actual.size} bytes and SHA-256 ${actual.sha256}, but pins.json has ${pin.size} and ${pin.sha256}`);
  }
  return path;
}
