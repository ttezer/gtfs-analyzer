//! Decompresses a ZIP entry on a background thread while the caller parses it.
//!
//! On mdb-2939 (Trafiklab, shapes.txt 3.7 GB) inflate was 29% of the single-threaded
//! K2::shapes time. The producer issues exactly the reads the consumer used to issue
//! (64 KiB, capped at the bytes left under `limit`), so the byte sequence, the read
//! boundaries the decompression guard sees and the error position stay the same; only
//! the work moves to another core.

use std::io::{self, Read};
use std::sync::mpsc::{sync_channel, Receiver};

/// Same window as `ZipCsvReader`.
const READ_BYTES: usize = 64 * 1024;
/// Chunks buffered ahead: 16 x 64 KiB = 1 MiB.
const DEPTH: usize = 16;

/// Runs `f` with a reader fed from `src` by a scoped background thread. The thread stops
/// when `src` ends or errors, when `limit` bytes have been produced, or when `f` returns.
pub(crate) fn with_prefetch<R, T>(
    src: R,
    limit: Option<usize>,
    f: impl FnOnce(&mut dyn Read) -> T,
) -> T
where
    R: Read + Send,
{
    std::thread::scope(|scope| {
        let (tx, rx) = sync_channel::<io::Result<Vec<u8>>>(DEPTH);
        scope.spawn(move || {
            let mut src = src;
            let mut produced = 0usize;
            loop {
                let want = match limit {
                    Some(max) => max.saturating_sub(produced).min(READ_BYTES),
                    None => READ_BYTES,
                };
                if want == 0 {
                    break;
                }
                let mut buf = vec![0u8; want];
                match src.read(&mut buf) {
                    Ok(0) => {
                        let _ = tx.send(Ok(Vec::new()));
                        break;
                    }
                    Ok(n) => {
                        buf.truncate(n);
                        produced += n;
                        if tx.send(Ok(buf)).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        break;
                    }
                }
            }
        });
        let mut reader = PrefetchReader {
            rx,
            cur: Vec::new(),
            pos: 0,
            end: None,
        };
        let out = f(&mut reader);
        // Drop the receiver first so a producer blocked on `send` exits and the scope joins.
        drop(reader);
        out
    })
}

/// Runs `f` over the items of `source`. A background thread makes the next item while `f` works
/// on the current one, and waits with it: never more than one is ready ahead. The thread ends
/// with `source`, or when `f` returns.
pub(crate) fn with_next_ready<I, T>(
    source: I,
    f: impl FnOnce(&mut dyn Iterator<Item = I::Item>) -> T,
) -> T
where
    I: Iterator + Send,
    I::Item: Send,
{
    std::thread::scope(|scope| {
        // Capacity 0: `send` returns when the item is taken, and only then is the next one made.
        let (tx, rx) = sync_channel(0);
        scope.spawn(move || {
            for item in source {
                if tx.send(item).is_err() {
                    break;
                }
            }
        });
        // `into_iter` owns the receiver, so it is gone (also after a panic in `f`) before the
        // scope joins, and a thread blocked on `send` ends.
        f(&mut rx.into_iter())
    })
}

enum End {
    Eof,
    Error(io::ErrorKind, String),
}

struct PrefetchReader {
    rx: Receiver<io::Result<Vec<u8>>>,
    cur: Vec<u8>,
    pos: usize,
    end: Option<End>,
}

impl Read for PrefetchReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.pos == self.cur.len() {
            match &self.end {
                Some(End::Eof) => return Ok(0),
                // The wrapped readers keep failing after an error; so does this one.
                Some(End::Error(kind, msg)) => return Err(io::Error::new(*kind, msg.clone())),
                None => {}
            }
            match self.rx.recv() {
                Ok(Ok(chunk)) if chunk.is_empty() => {
                    self.end = Some(End::Eof);
                    return Ok(0);
                }
                Ok(Ok(chunk)) => {
                    self.cur = chunk;
                    self.pos = 0;
                }
                Ok(Err(e)) => {
                    self.end = Some(End::Error(e.kind(), e.to_string()));
                    return Err(e);
                }
                // Producer stopped at `limit`: nothing more will come.
                Err(_) => {
                    self.end = Some(End::Eof);
                    return Ok(0);
                }
            }
        }
        let n = buf.len().min(self.cur.len() - self.pos);
        buf[..n].copy_from_slice(&self.cur[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns short reads of varying size, then an error after `fail_at` bytes.
    struct Uneven {
        data: Vec<u8>,
        pos: usize,
        step: usize,
        fail_at: Option<usize>,
    }

    impl Read for Uneven {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if let Some(f) = self.fail_at {
                if self.pos >= f {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "tripped"));
                }
            }
            self.step = self.step % 7000 + 1013;
            let n = buf.len().min(self.step).min(self.data.len() - self.pos);
            buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }
    }

    fn source(len: usize, fail_at: Option<usize>) -> Uneven {
        Uneven {
            data: (0..len).map(|i| (i * 31 % 251) as u8).collect(),
            pos: 0,
            step: 0,
            fail_at,
        }
    }

    /// Reads like `ZipCsvReader`: 64 KiB windows, capped at `limit`.
    fn drain(r: &mut dyn Read, limit: Option<usize>) -> (Vec<Option<usize>>, Vec<u8>) {
        let mut seen = Vec::new();
        let mut all = Vec::new();
        let mut buf = vec![0u8; READ_BYTES];
        loop {
            let want = limit.map_or(READ_BYTES, |m| m.saturating_sub(all.len()).min(READ_BYTES));
            if want == 0 {
                break;
            }
            match r.read(&mut buf[..want]) {
                Ok(0) => break,
                Ok(n) => {
                    seen.push(Some(n));
                    all.extend_from_slice(&buf[..n]);
                }
                Err(_) => {
                    seen.push(None);
                    break;
                }
            }
        }
        (seen, all)
    }

    #[test]
    fn same_reads_bytes_and_error_as_direct() {
        for (len, fail_at, limit) in [
            (0, None, None),
            (5_000_000, None, None),
            (5_000_000, Some(3_333_333), None),
            (5_000_000, None, Some(1_234_567)),
            (5_000_000, Some(3_000_000), Some(2_000_000)),
            (5_000_000, Some(1_500_000), Some(2_000_000)),
        ] {
            let direct = drain(&mut source(len, fail_at), limit);
            let pre = with_prefetch(source(len, fail_at), limit, |r| drain(r, limit));
            assert_eq!(direct, pre, "len={len} fail_at={fail_at:?} limit={limit:?}");
        }
    }

    #[test]
    fn next_ready_keeps_the_order_and_makes_one_item_ahead() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let made = AtomicUsize::new(0);
        let source = (0..200).inspect(|_| {
            made.fetch_add(1, Ordering::SeqCst);
        });
        let got = with_next_ready(source, |items| {
            items
                .inspect(|item| {
                    std::thread::yield_now();
                    // Items 0..=item were taken; one more may be ready.
                    assert!(made.load(Ordering::SeqCst) <= item + 2);
                })
                .collect::<Vec<_>>()
        });
        assert_eq!(got, (0..200).collect::<Vec<_>>());
    }

    /// Neither side may wait for the other for ever when one of them ends early.
    #[test]
    fn next_ready_ends_when_either_side_stops() {
        assert_eq!(with_next_ready(0.., |items| items.nth(3)), Some(3));
        assert_eq!(with_next_ready(0.., |_| 7), 7);
        let quiet = |f: &(dyn Fn() + std::panic::RefUnwindSafe)| std::panic::catch_unwind(f).is_err();
        assert!(quiet(&|| with_next_ready(0.., |items| assert!(items.next().is_none()))));
        assert!(quiet(&|| {
            let source = (0..9).inspect(|&i| assert!(i < 3));
            with_next_ready(source, |items| items.for_each(drop))
        }));
    }

    #[test]
    fn consumer_can_stop_early() {
        let got = with_prefetch(source(50_000_000, None), None, |r| {
            let mut b = [0u8; 10];
            r.read(&mut b).unwrap()
        });
        assert!(got > 0);
    }
}
