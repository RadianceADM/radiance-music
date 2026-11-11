//! Where a part's bytes come from, as a symphonia `MediaSource`.
//!
//! A read that can't be served yet (the network is away) must not corrupt the decoder, so the
//! reader keeps a window of bytes it has fully fetched: a failed fetch changes nothing, and
//! `ensure_ahead` lets the decoder check that a whole packet's bytes are there before it starts.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{Arc, Mutex, MutexGuard};

use symphonia::core::io::MediaSource;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadError {
    /// The network is away for now: the caller tries again later.
    Retry,
    /// 401 or 404: the part is not coming.
    Gone,
}

/// Bytes of one part. `Send + Sync` because symphonia's `MediaSource` demands it (the browser's
/// single thread makes that true there).
pub trait ByteSource: Send + Sync {
    fn len(&self) -> u64;
    fn read_at(&mut self, at: u64, into: &mut [u8]) -> Result<usize, ReadError>;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl ByteSource for Box<dyn ByteSource> {
    fn len(&self) -> u64 {
        (**self).len()
    }
    fn read_at(&mut self, at: u64, into: &mut [u8]) -> Result<usize, ReadError> {
        (**self).read_at(at, into)
    }
}

const BLOCK: usize = 4096;
/// The most the window keeps behind the cursor before it lets go of the front.
const KEEP: usize = 1 << 20;

struct Inner<S> {
    src: S,
    pos: u64,
    win_at: u64,
    win: Vec<u8>,
    /// The last failure, kept for whoever asked.
    last: Option<ReadError>,
}

impl<S: ByteSource> Inner<S> {
    /// Make bytes `[pos, pos + n)` (clamped to the end) part of the window. A failure keeps
    /// every block fetched so far, so a retry carries on from there.
    fn ensure(&mut self, n: usize) -> Result<(), ReadError> {
        let total = self.src.len();
        let want_end = (self.pos + n as u64).min(total);
        let win_end = self.win_at + self.win.len() as u64;
        if self.pos < self.win_at || self.pos > win_end {
            self.win_at = self.pos;
            self.win.clear();
        } else if self.win.len() > KEEP {
            let drop = ((self.pos - self.win_at) as usize).min(self.win.len());
            self.win.drain(..drop);
            self.win_at += drop as u64;
        }
        loop {
            let end = self.win_at + self.win.len() as u64;
            if end >= want_end {
                return Ok(());
            }
            let mut block = [0u8; BLOCK];
            let take = ((total - end) as usize).min(BLOCK);
            match self.src.read_at(end, &mut block[..take]) {
                Ok(0) => return Ok(()), // the source ended early: nothing more is coming
                Ok(k) => self.win.extend_from_slice(&block[..k]),
                Err(e) => {
                    self.last = Some(e);
                    return Err(e);
                }
            }
        }
    }

    fn have_at_cursor(&self) -> bool {
        self.pos >= self.win_at && self.pos < self.win_at + self.win.len() as u64
    }
}

pub struct SourceReader<S: ByteSource> {
    inner: Arc<Mutex<Inner<S>>>,
}

/// A second grip on a reader's window, for the decoder to check bytes are there before it asks
/// symphonia to parse them.
pub struct SourceHandle<S: ByteSource> {
    inner: Arc<Mutex<Inner<S>>>,
}

impl<S: ByteSource> SourceReader<S> {
    pub fn new(src: S) -> Self {
        SourceReader {
            inner: Arc::new(Mutex::new(Inner { src, pos: 0, win_at: 0, win: Vec::new(), last: None })),
        }
    }
    pub fn handle(&self) -> SourceHandle<S> {
        SourceHandle { inner: self.inner.clone() }
    }
}

fn lock<S>(m: &Mutex<Inner<S>>) -> MutexGuard<'_, Inner<S>> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl<S: ByteSource> SourceHandle<S> {
    /// Fetch the next `n` bytes from the cursor into the window. `Err` leaves the cursor and the
    /// parser untouched.
    pub fn ensure_ahead(&self, n: usize) -> Result<(), ReadError> {
        lock(&self.inner).ensure(n)
    }
    /// The last read failure since `clear_failure`.
    pub fn failure(&self) -> Option<ReadError> {
        lock(&self.inner).last
    }
    pub fn clear_failure(&self) {
        lock(&self.inner).last = None;
    }
}

fn io_err(e: ReadError) -> io::Error {
    match e {
        ReadError::Retry => io::Error::new(io::ErrorKind::WouldBlock, "the network is away"),
        ReadError::Gone => io::Error::new(io::ErrorKind::NotFound, "the part is gone"),
    }
}

impl<S: ByteSource> Read for SourceReader<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let mut g = lock(&self.inner);
        if g.pos >= g.src.len() {
            return Ok(0);
        }
        if let Err(e) = g.ensure(buf.len().min(BLOCK)) {
            // a partial window still serves what it has; only an empty one fails
            if !g.have_at_cursor() {
                return Err(io_err(e));
            }
        }
        let from = (g.pos - g.win_at) as usize;
        let n = buf.len().min(g.win.len() - from);
        buf[..n].copy_from_slice(&g.win[from..from + n]);
        g.pos += n as u64;
        Ok(n)
    }
}

impl<S: ByteSource> Seek for SourceReader<S> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let mut g = lock(&self.inner);
        let len = g.src.len() as i64;
        let p = match to {
            SeekFrom::Start(p) => p as i64,
            SeekFrom::End(d) => len + d,
            SeekFrom::Current(d) => g.pos as i64 + d,
        };
        if p < 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "seek before the start"));
        }
        if p as u64 != g.pos {
            // a jump: what was fetched ahead of the old place is not the new place's, so the
            // first read there goes to the source (and can say Retry) rather than a stale window
            g.win.clear();
            g.win_at = p as u64;
        }
        g.pos = p as u64;
        Ok(g.pos)
    }
}

impl<S: ByteSource + 'static> MediaSource for SourceReader<S> {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(lock(&self.inner).src.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mem(Vec<u8>);
    impl ByteSource for Mem {
        fn len(&self) -> u64 {
            self.0.len() as u64
        }
        fn read_at(&mut self, at: u64, into: &mut [u8]) -> Result<usize, ReadError> {
            let at = at as usize;
            let n = into.len().min(self.0.len().saturating_sub(at));
            into[..n].copy_from_slice(&self.0[at..at + n]);
            Ok(n)
        }
    }

    #[test]
    fn reads_and_seeks_like_a_file() {
        let data: Vec<u8> = (0..20_000u32).map(|i| (i % 251) as u8).collect();
        let mut r = SourceReader::new(Mem(data.clone()));
        let mut a = vec![0u8; 5000];
        r.read_exact(&mut a).unwrap();
        assert_eq!(a, data[..5000]);
        r.seek(SeekFrom::Start(15_000)).unwrap();
        r.read_exact(&mut a).unwrap();
        assert_eq!(a, data[15_000..20_000]);
        assert_eq!(r.read(&mut a).unwrap(), 0);
        r.seek(SeekFrom::End(-10)).unwrap();
        let mut t = Vec::new();
        r.read_to_end(&mut t).unwrap();
        assert_eq!(t, data[19_990..]);
    }
}
