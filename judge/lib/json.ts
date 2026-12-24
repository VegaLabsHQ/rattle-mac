/* Reads JSON, whose shape nobody has checked yet. */
import { readFileSync } from 'node:fs';

/** An object of JSON with any values. */
export type JsonObject = Readonly<Record<string, unknown>>;

/** Whether a value is an object of JSON. */
export function isObject(value: unknown): value is JsonObject {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** Reads a file with one object of JSON. */
export function readObject(file: string): JsonObject {
  const value: unknown = JSON.parse(readFileSync(file, 'utf8'));
  if (!isObject(value)) throw new Error(`${file} must have an object`);
  return value;
}
