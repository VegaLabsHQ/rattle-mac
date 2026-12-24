//! What threads share, and how work is split among them.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, RwLock};
use std::{io, thread};

/// The stack of each thread, which nested types, constants and blocks need. Untouched stack takes no memory.
const STACK_BYTES: usize = 1 << 30;

/// Waits for a lock. A thread that panics ends the whole translation, so nobody sees what it left half done.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().expect("another thread panicked")
}

/// How many threads to start.
#[derive(Clone, Copy)]
pub(crate) struct Threads {
    count: usize,
    /// Is asked before each thread starts, by its number. Only a test has this fail. To have the system refuse a
    /// thread instead would take as many as it can bear, or more.
    may_start: fn(usize) -> io::Result<()>,
}

impl Threads {
    pub(crate) fn new(count: usize) -> Self {
        Self::if_allowed(count, |_| Ok(()))
    }

    /// As many, if this allows each of them.
    pub(crate) fn if_allowed(count: usize, may_start: fn(usize) -> io::Result<()>) -> Self {
        Threads { count, may_start }
    }

    pub(crate) fn count(self) -> usize {
        self.count
    }

    /// The same, but for no more than this many.
    pub(crate) fn at_most(self, count: usize) -> Self {
        let count = self.count.min(count);
        Threads { count, ..self }
    }
}

/// Runs this on as many threads, each of which gets its number, and gives the results in their order. If one
/// of the threads can't be started, none runs it.
pub(crate) fn on_threads<T: Send>(
    threads: Threads,
    run: impl Fn(usize) -> T + Sync,
) -> io::Result<Vec<T>> {
    let may_run = RwLock::new(false);
    let wait_and_run = |number| {
        let may_run = *may_run.read().expect("whoever starts threads can't panic");
        may_run.then(|| run(number))
    };
    let wait_and_run = &wait_and_run;
    thread::scope(|scope| {
        // The threads wait until this is dropped.
        let mut gate = may_run.write().expect("no thread writes to it");
        let start = |number| {
            (threads.may_start)(number)?;
            let thread = thread::Builder::new().stack_size(STACK_BYTES);
            thread.spawn_scoped(scope, move || wait_and_run(number))
        };
        let threads: io::Result<Vec<_>> = (0..threads.count).map(start).collect();
        *gate = threads.is_ok();
        drop(gate);
        let join = |thread: thread::ScopedJoinHandle<Option<T>>| {
            let result = thread.join();
            result.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        };
        Ok(threads?.into_iter().filter_map(join).collect())
    })
}

/// Does this for each number below a count, on this many threads, and gives the results in order.
pub(crate) fn for_each<T: Send>(
    threads: Threads,
    count: usize,
    make: impl Fn(usize) -> T + Sync,
) -> io::Result<Vec<T>> {
    let next = AtomicUsize::new(0);
    let parts = on_threads(threads.at_most(count), |_| {
        let mut own = Vec::new();
        loop {
            let number = next.fetch_add(1, Ordering::Relaxed);
            if number >= count {
                return own;
            }
            own.push((number, make(number)));
        }
    })?;
    let mut all: Vec<(usize, T)> = parts.into_iter().flatten().collect();
    all.sort_unstable_by_key(|(number, _)| *number);
    Ok(all.into_iter().map(|(_, made)| made).collect())
}

/// A list that threads add to while others read it. What is in it never moves.
pub(crate) struct Arena<T> {
    /// Each has twice the room of the one before it.
    buckets: [OnceLock<Box<[OnceLock<T>]>>; BUCKETS],
    count: AtomicU32,
}

const FIRST_BUCKET: u64 = 1 << 10;

/// Together these have room for as many as a `u32` can number.
const BUCKETS: usize = 23;

impl<T> Default for Arena<T> {
    fn default() -> Self {
        Arena {
            buckets: [const { OnceLock::new() }; BUCKETS],
            count: AtomicU32::new(0),
        }
    }
}

impl<T> Arena<T> {
    /// The bucket that has this number, and its position there.
    fn place(number: u32) -> (usize, usize) {
        let past = u64::from(number) + FIRST_BUCKET;
        let bucket = past.ilog2() - FIRST_BUCKET.ilog2();
        (bucket as usize, (past - (FIRST_BUCKET << bucket)) as usize)
    }

    /// Adds something, and gives its number.
    pub(crate) fn add(&self, value: T) -> u32 {
        let number = self.count.fetch_add(1, Ordering::Relaxed);
        let (bucket, at) = Self::place(number);
        let room = || {
            (0..FIRST_BUCKET << bucket)
                .map(|_| OnceLock::new())
                .collect()
        };
        let is_first = self.buckets[bucket].get_or_init(room)[at]
            .set(value)
            .is_ok();
        assert!(is_first, "each number is given out once");
        number
    }

    /// What has this number, which [`Arena::add`] gave.
    pub(crate) fn get(&self, number: u32) -> &T {
        let (bucket, at) = Self::place(number);
        let found = self.buckets[bucket].get().and_then(|it| it[at].get());
        found.expect("a number is known only once its value is there")
    }
}

/// A map that is split by the hash of its keys, so that threads seldom wait for each other.
pub(crate) struct Sharded<K, V>([Mutex<HashMap<K, V>>; SHARDS]);

const SHARDS: usize = 64;

impl<K, V> Default for Sharded<K, V> {
    fn default() -> Self {
        Sharded(std::array::from_fn(|_| Mutex::default()))
    }
}

impl<K: Eq + Hash, V> Sharded<K, V> {
    /// The part that has the keys with this hash. Its high bits choose the part.
    pub(crate) fn part(&self, hash: u64) -> MutexGuard<'_, HashMap<K, V>> {
        lock(&self.0[(hash >> (u64::BITS - SHARDS.ilog2())) as usize])
    }
}
