import { describe, expect, it } from 'vitest';
import { incompleteFiles } from '../coverage';
import type { ValidationResult } from '../types';

describe('files that were not read to their end', () => {
  it('joins unreadable files with files read only in part', () => {
    const result = {
      partial: {
        root_structural_errors: [], unavailable_files: ['routes.txt'], skipped_stages: [], incomplete_files: ['stop_times.txt'],
      },
    } as unknown as ValidationResult;
    expect([...incompleteFiles(result)]).toEqual(['routes.txt', 'stop_times.txt']);
    expect(incompleteFiles({} as ValidationResult).size).toBe(0);
  });
});
