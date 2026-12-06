/**
 * Read a Blob into one Uint8Array in chunks. Chrome neither reads nor transfers a buffer of
 * 2 GiB or more in one piece, so a large dropped ZIP reaches the worker as a Blob.
 */
export async function readBlob(blob: Blob, chunkBytes = 256 * 1024 * 1024): Promise<Uint8Array> {
  const bytes = new Uint8Array(blob.size);
  for (let at = 0; at < blob.size; at += chunkBytes) {
    bytes.set(new Uint8Array(await blob.slice(at, at + chunkBytes).arrayBuffer()), at);
  }
  return bytes;
}
