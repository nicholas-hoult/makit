//! A small LRU pool of per-session readers for the link's `transcript` op (#348).
//!
//! Why its own type, and why tested: the pool used to be one `Mutex<HashMap>` held for the whole poll, so the first read
//! of a 300 MB session (seconds of parsing) blocked every other client's `transcript` call, and locating the session
//! file (a directory scan) ran under the same lock. Here the pool lock is held only to look up / insert; the reader has
//! its own lock, and the reader is built outside the pool lock. A wrong version shows up as "all transcripts freeze
//! while one big session loads" or as a deadlock when a reader is built while another is asked for.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// What `get_or_create` hands back.
pub struct Got<R> {
    pub reader: Arc<Mutex<R>>,
    /// The reader was built by this call (the caller is about to pay for a first read)
    pub created: bool,
    /// Building it pushed the least recently used reader out
    pub evicted: bool,
}

struct Inner<R> {
    tick: u64,
    map: HashMap<String, (Arc<Mutex<R>>, u64)>,
}

pub struct ReaderPool<R> {
    cap: usize,
    inner: Mutex<Inner<R>>,
}

impl<R> ReaderPool<R> {
    pub fn new(cap: usize) -> Self {
        Self { cap: cap.max(1), inner: Mutex::new(Inner { tick: 0, map: HashMap::new() }) }
    }

    /// The reader for `id`, building it with `make` when there is none. `make` runs without the pool lock held.
    pub fn get_or_create(&self, id: &str, make: impl FnOnce() -> Result<R, String>) -> Result<Got<R>, String> {
        {
            let mut g = self.inner.lock().expect("reader pool");
            g.tick += 1;
            let tick = g.tick;
            if let Some((r, used)) = g.map.get_mut(id) {
                *used = tick;
                return Ok(Got { reader: r.clone(), created: false, evicted: false });
            }
        }
        let built = Arc::new(Mutex::new(make()?));
        let mut g = self.inner.lock().expect("reader pool");
        g.tick += 1;
        let tick = g.tick;
        // Someone else built it while we were: keep theirs, drop ours
        if let Some((r, used)) = g.map.get_mut(id) {
            *used = tick;
            return Ok(Got { reader: r.clone(), created: false, evicted: false });
        }
        let mut evicted = false;
        if g.map.len() >= self.cap {
            if let Some(oldest) = g.map.iter().min_by_key(|(_, (_, used))| *used).map(|(k, _)| k.clone()) {
                g.map.remove(&oldest);
                evicted = true;
            }
        }
        g.map.insert(id.to_string(), (built.clone(), tick));
        Ok(Got { reader: built, created: true, evicted })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    fn made(n: &std::cell::Cell<u32>) -> Result<u32, String> {
        n.set(n.get() + 1);
        Ok(n.get())
    }

    #[test]
    fn the_same_id_gets_the_same_reader_and_builds_it_once() {
        let pool = ReaderPool::new(2);
        let n = std::cell::Cell::new(0);
        let a = pool.get_or_create("a", || made(&n)).unwrap();
        let b = pool.get_or_create("a", || made(&n)).unwrap();
        assert!(a.created && !b.created);
        assert!(Arc::ptr_eq(&a.reader, &b.reader));
        assert_eq!(n.get(), 1, "the second call must not rebuild (a rebuild is a full re-read of the file)");
    }

    #[test]
    fn the_least_recently_used_reader_is_evicted_when_full() {
        let pool = ReaderPool::new(2);
        let n = std::cell::Cell::new(0);
        pool.get_or_create("a", || made(&n)).unwrap();
        pool.get_or_create("b", || made(&n)).unwrap();
        pool.get_or_create("a", || made(&n)).unwrap(); // a is now newer than b
        let c = pool.get_or_create("c", || made(&n)).unwrap();
        assert!(c.created && c.evicted);
        assert!(!pool.get_or_create("a", || made(&n)).unwrap().created, "a was used last, it stays");
        let b = pool.get_or_create("b", || made(&n)).unwrap();
        assert!(b.created, "b was the least recently used, so it was dropped and must be rebuilt");
    }

    #[test]
    fn a_failed_build_leaves_nothing_behind() {
        let pool: ReaderPool<u32> = ReaderPool::new(1);
        assert!(pool.get_or_create("a", || Err("session not found".into())).is_err());
        let n = std::cell::Cell::new(0);
        let a = pool.get_or_create("a", || made(&n)).unwrap();
        assert!(a.created && !a.evicted, "the failed attempt must not have taken the only slot");
    }

    #[test]
    fn a_reader_being_polled_does_not_block_other_sessions() {
        let pool = Arc::new(ReaderPool::new(4));
        let a = pool.get_or_create("a", || Ok(1u32)).unwrap();
        let _polling = a.reader.lock().unwrap(); // session a is in the middle of a long poll
        let (tx, rx) = mpsc::channel();
        let p = pool.clone();
        std::thread::spawn(move || {
            let b = p.get_or_create("b", || Ok(2u32)).unwrap();
            let v = *b.reader.lock().unwrap();
            let _ = tx.send(v);
        });
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(2), "another session must be served while a is busy");
    }

    #[test]
    fn building_a_reader_does_not_hold_the_pool_lock() {
        let pool = Arc::new(ReaderPool::new(4));
        let p = pool.clone();
        let (tx, rx) = mpsc::channel();
        let built = pool.get_or_create("slow", move || {
            // while "slow" is being built (locating the file, say), another session must still be servable
            let p2 = p.clone();
            let tx2 = tx.clone();
            std::thread::spawn(move || {
                let _ = p2.get_or_create("other", || Ok(7u32));
                let _ = tx2.send(());
            });
            assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok(), "the pool was locked while a reader was being built");
            Ok(1u32)
        });
        assert!(built.is_ok());
    }
}
