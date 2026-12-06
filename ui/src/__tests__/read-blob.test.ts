import { describe, expect, it } from 'vitest';
import { readBlob } from '../read-blob';

describe('readBlob', () => {
  it('reassembles a blob read in chunks, including a short last chunk', async () => {
    const src = Uint8Array.from({ length: 1000 }, (_, i) => (i * 7) % 256);
    const out = await readBlob(new Blob([src]), 64);
    expect(out).toEqual(src);
  });

  it('reads an empty blob', async () => {
    expect((await readBlob(new Blob([]), 64)).length).toBe(0);
  });
});
