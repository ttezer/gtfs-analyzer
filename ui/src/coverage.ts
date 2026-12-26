import type { ValidationResult } from './types';

/** True when part of the feed was not validated. Older results without the field count as complete. */
export function isIncomplete(result: ValidationResult): boolean {
  return result.reports.r1?.coverage_complete === false;
}

/** Files that could not be read, or not to the end. */
export function incompleteFiles(result: ValidationResult): Set<string> {
  return new Set([...(result.partial?.unavailable_files ?? []), ...(result.partial?.incomplete_files ?? [])]);
}
