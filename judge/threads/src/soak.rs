//! Uses all that threads share, for as long as it is told, and checks that nothing is lost.
//! usage: soak SECONDS SECONDS_BETWEEN_LINES
//!
//! Four threads take turns at random jobs: memory that one allocates and another frees, a lock with an invariant, a queue with condition
//! variables, channels that do and don't make the sender wait, a lock for many readers, and threads in a scope of their own. Every message
//! has a checksum. At the end, all that was sent has come.

mod usage;

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, TryRecvError, channel, sync_channel};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant};

const THREADS: usize = 4;

/// How many messages a queue holds.
const ROOM: usize = 16;

/// Numbers that look random, and are the same in every run.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, end: u64) -> u64 {
        (self.next() >> 8) % end
    }
}

/// Bytes on the heap and what they add up to.
struct Message {
    bytes: Vec<u8>,
    sum: u64,
}

fn sum_of(bytes: &[u8]) -> u64 {
    bytes.iter().fold(7, |sum, &byte| sum.wrapping_mul(31).wrapping_add(byte as u64))
}

impl Message {
    /// Mostly small, and now and then as large as what the heap maps on its own.
    fn random(random: &mut Random) -> Self {
        let most = match random.below(64) {
            0 => 1 << 18,
            1..=8 => 1 << 13,
            _ => 1 << 8,
        };
        let length = random.below(most) as usize;
        let start = random.next();
        let bytes: Vec<u8> = (0..length).map(|index| (start.wrapping_add(index as u64 * 17) >> 3) as u8).collect();
        let sum = sum_of(&bytes);
        Message { bytes, sum }
    }

    fn check(&self) {
        assert!(sum_of(&self.bytes) == self.sum, "a message of {} bytes has changed on its way", self.bytes.len());
    }
}

/// A queue with a lock and two condition variables, as programs write it.
struct Queue {
    messages: Mutex<VecDeque<Message>>,
    has_message: Condvar,
    has_room: Condvar,
}

impl Queue {
    fn new() -> Self {
        Queue { messages: Mutex::new(VecDeque::new()), has_message: Condvar::new(), has_room: Condvar::new() }
    }

    fn push(&self, message: Message) {
        let mut messages = self.messages.lock().unwrap();
        while messages.len() == ROOM {
            messages = self.has_room.wait(messages).unwrap();
        }
        messages.push_back(message);
        drop(messages);
        self.has_message.notify_one();
    }

    fn pop(&self) -> Message {
        let mut messages = self.messages.lock().unwrap();
        while messages.is_empty() {
            messages = self.has_message.wait(messages).unwrap();
        }
        let message = messages.pop_front().unwrap();
        drop(messages);
        self.has_room.notify_one();
        message
    }
}

/// Two numbers that are the same whenever nobody holds the lock.
#[derive(Default)]
struct Pair {
    one: u64,
    other: u64,
}

struct Shared {
    pair: Mutex<Pair>,
    names: RwLock<Names>,
    is_over: AtomicBool,
    jobs: AtomicU64,
    raised: AtomicU64,
    named: AtomicU64,
}

/// Names by number, and two counts of how often one was written. Those are the same whenever nobody writes.
#[derive(Default)]
struct Names {
    all: HashMap<u64, String>,
    writes: Pair,
}

/// The ends of the channels that a thread has. It sends to the next one, and hears from the one before.
struct Ends {
    tell: Sender<Message>,
    hear: Receiver<Message>,
    /// These wait for each other: such a channel holds one message.
    ask: SyncSender<Box<u64>>,
    answer: Receiver<Box<u64>>,
}

/// What a thread has sent and got.
#[derive(Default, Clone, Copy)]
struct Counts {
    sent: u64,
    got: u64,
    sent_sum: u64,
    got_sum: u64,
}

impl Counts {
    fn send(&mut self, message: &Message) {
        self.sent += 1;
        self.sent_sum = self.sent_sum.wrapping_add(message.sum);
    }

    fn get(&mut self, message: &Message) {
        message.check();
        self.got += 1;
        self.got_sum = self.got_sum.wrapping_add(message.sum);
    }
}

fn use_lock(shared: &Shared, random: &mut Random) {
    for _ in 0..random.below(200) {
        let mut pair = shared.pair.lock().unwrap();
        assert!(pair.one == pair.other, "someone else was in the lock");
        pair.one += 1;
        std::hint::black_box(&mut *pair);
        pair.other += 1;
        shared.raised.fetch_add(1, Ordering::Relaxed);
    }
}

fn use_names(shared: &Shared, random: &mut Random) {
    for _ in 0..50 {
        let key = random.below(64);
        if random.below(8) == 0 {
            let mut names = shared.names.write().unwrap();
            assert!(names.writes.one == names.writes.other, "someone else was writing");
            names.writes.one += 1;
            names.all.insert(key, format!("name {key} {}", "x".repeat(random.below(40) as usize)));
            names.writes.other += 1;
            shared.named.fetch_add(1, Ordering::Relaxed);
        } else {
            let names = shared.names.read().unwrap();
            let before = names.writes.one;
            if let Some(name) = names.all.get(&key) {
                assert!(name.starts_with(&format!("name {key} ")), "{key} has the value {name}");
            }
            assert!(before == names.writes.other, "someone was writing while this one read");
        }
    }
}

/// Puts messages through a queue that two threads of a scope share, and which borrow from here. They come back through a channel that
/// holds one, so both sides wait for each other again and again.
fn use_scope(random: &mut Random, counts: &mut Counts) {
    let queue = Queue::new();
    let messages: Vec<Message> = (0..random.below(100)).map(|_| Message::random(random)).collect();
    let count = messages.len();
    for message in &messages {
        counts.send(message);
    }
    let (back, returned) = sync_channel(1);
    let got = thread::scope(|scope| {
        let queue = &queue;
        scope.spawn(move || {
            for message in messages {
                queue.push(message);
            }
        });
        scope.spawn(move || {
            for _ in 0..count {
                back.send(queue.pop()).expect("the other thread takes all");
            }
        });
        let mut got = Counts::default();
        while let Ok(message) = returned.recv() {
            got.get(&message);
        }
        got
    });
    counts.got += got.got;
    counts.got_sum = counts.got_sum.wrapping_add(got.got_sum);
}

fn use_channel(ends: &Ends, random: &mut Random, counts: &mut Counts) {
    for _ in 0..random.below(20) {
        let message = Message::random(random);
        counts.send(&message);
        ends.tell.send(message).expect("the next thread hears until all have ended");
    }
    // If the next one is behind, this one doesn't wait, or all four could.
    let number = random.below(1 << 40);
    if ends.ask.try_send(Box::new(number)).is_ok() {
        counts.sent += 1;
        counts.sent_sum = counts.sent_sum.wrapping_add(number);
    }
    drain(ends, counts);
}

/// Takes what has come so far, and frees what the thread before has allocated.
fn drain(ends: &Ends, counts: &mut Counts) {
    loop {
        match ends.hear.try_recv() {
            Ok(message) => counts.get(&message),
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
        }
    }
    while let Ok(number) = ends.answer.try_recv() {
        counts.got += 1;
        counts.got_sum = counts.got_sum.wrapping_add(*number);
    }
}

fn work(shared: &Shared, ends: Ends, seed: u64) -> Counts {
    let mut random = Random(seed);
    let mut counts = Counts::default();
    let mut kept: VecDeque<Message> = VecDeque::new();
    while !shared.is_over.load(Ordering::Acquire) {
        match random.below(16) {
            0..=3 => use_lock(shared, &mut random),
            4..=6 => use_names(shared, &mut random),
            7 => use_scope(&mut random, &mut counts),
            8..=12 => use_channel(&ends, &mut random, &mut counts),
            _ => {
                kept.push_back(Message::random(&mut random));
                if kept.len() > 100 {
                    kept.pop_front().unwrap().check();
                }
            }
        }
        shared.jobs.fetch_add(1, Ordering::Relaxed);
    }
    // The thread before may still send, until it has dropped its end.
    let Ends { tell, hear, ask, answer } = ends;
    drop(tell);
    drop(ask);
    for message in hear {
        counts.get(&message);
    }
    for number in answer {
        counts.got += 1;
        counts.got_sum = counts.got_sum.wrapping_add(*number);
    }
    counts
}

/// Gives each thread the ends of a ring of channels.
fn ring() -> Vec<Ends> {
    let (mut tells, mut hears): (Vec<_>, Vec<_>) = (0..THREADS).map(|_| channel()).unzip();
    let (mut asks, mut answers): (Vec<_>, Vec<_>) = (0..THREADS).map(|_| sync_channel(1)).unzip();
    // Thread n sends into channel n and hears from the one before.
    hears.rotate_right(1);
    answers.rotate_right(1);
    let mut ends = Vec::new();
    while let (Some(tell), Some(hear), Some(ask), Some(answer)) = (tells.pop(), hears.pop(), asks.pop(), answers.pop()) {
        ends.push(Ends { tell, hear, ask, answer });
    }
    ends
}

fn main() {
    let words: Vec<String> = std::env::args().collect();
    let number = |index: usize| words.get(index).and_then(|word| word.parse::<u64>().ok()).expect("usage: soak SECONDS SECONDS_BETWEEN_LINES");
    let (seconds, between) = (number(1), number(2));
    let shared = Arc::new(Shared {
        pair: Mutex::new(Pair::default()),
        names: RwLock::new(Names::default()),
        is_over: AtomicBool::new(false),
        jobs: AtomicU64::new(0),
        raised: AtomicU64::new(0),
        named: AtomicU64::new(0),
    });
    let begin = Instant::now();
    let threads: Vec<_> = ring()
        .into_iter()
        .enumerate()
        .map(|(index, ends)| {
            let shared = Arc::clone(&shared);
            thread::spawn(move || work(&shared, ends, index as u64 + 88_172_645_463_325_252))
        })
        .collect();
    let mut next = between;
    while begin.elapsed().as_secs() < seconds {
        thread::sleep(Duration::from_millis(100));
        if begin.elapsed().as_secs() >= next {
            next += between;
            usage::print(begin.elapsed().as_secs(), shared.jobs.load(Ordering::Relaxed), usage::footprint());
        }
    }
    shared.is_over.store(true, Ordering::Release);
    let mut all = Counts::default();
    for thread in threads {
        let own = thread.join().expect("it doesn't panic");
        all.sent += own.sent;
        all.got += own.got;
        all.sent_sum = all.sent_sum.wrapping_add(own.sent_sum);
        all.got_sum = all.got_sum.wrapping_add(own.got_sum);
    }
    let pair = shared.pair.lock().unwrap();
    assert!(pair.one == pair.other && pair.one == shared.raised.load(Ordering::Relaxed), "the lock lost an update");
    assert!(all.sent == all.got && all.sent_sum == all.got_sum, "{} messages were sent, and {} came", all.sent, all.got);
    let names = shared.names.read().unwrap();
    assert!(names.writes.one == names.writes.other && names.writes.one == shared.named.load(Ordering::Relaxed), "a name was lost");
    println!("done {} {} {} {}", shared.jobs.load(Ordering::Relaxed), all.got, pair.one, names.writes.one);
}
