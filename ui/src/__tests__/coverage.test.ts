import { describe, expect, it } from 'vitest';
import rust from '../../../crates/pipeline/src/lib.rs?raw';
import { incompleteFiles } from '../coverage';
import type { ValidationResult } from '../types';

describe('files that were not read to their end', () => {
  it('are recognised from the message the engine really writes', () => {
    // The file name is only in this message, so a new wording in Rust must fail here.
    const body = rust.slice(rust.indexOf('pub fn mark_incomplete_streams'));
    const template = /format!\(\s*"([^"]+)"/.exec(body)?.[1];
    expect(template).toContain('{file}');
    const message = template!.replace('{file}', 'stop_times.txt');
    const result = {
      partial: { root_structural_errors: [message], unavailable_files: [], skipped_stages: [] },
    } as unknown as ValidationResult;
    expect([...incompleteFiles(result)]).toEqual(['stop_times.txt']);
  });
});
