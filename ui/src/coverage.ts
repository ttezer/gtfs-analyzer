import type { ValidationResult } from './types';

/** True when part of the feed was not validated. Older results without the field count as complete. */
export function isIncomplete(result: ValidationResult): boolean {
  return result.reports.r1?.coverage_complete === false;
}

/**
 * Files that could not be read, or not to the end. The engine lists the first kind by name and
 * reports the second kind only in a message (`mark_incomplete_streams`).
 */
export function incompleteFiles(result: ValidationResult): Set<string> {
  const files = new Set(result.partial?.unavailable_files ?? []);
  for (const message of result.partial?.root_structural_errors ?? []) {
    const file = /^'([^']+)' could not be read/.exec(message)?.[1];
    if (file) files.add(file);
  }
  return files;
}
