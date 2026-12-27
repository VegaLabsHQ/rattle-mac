//! Functions that take references in every way, for `chain/test/references.test.ts`. That has what LLVM is told of each by its name.
//! No crate with the word that the test looks for may be told anything, so this one spells it only in comments: unsafe.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::hint::black_box;
use std::marker::PhantomPinned;
use std::pin::{Pin, pin};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};

struct Pair {
    small: u8,
    large: u64,
}

enum Maybe {
    Nothing,
    Shared(Cell<u32>),
}

struct Pinned {
    value: u64,
    _stays: PhantomPinned,
}

struct Holder<'a> {
    inner: &'a mut u32,
}

trait Shape {
    fn grow(&mut self, by: u32) -> u32;
    fn size(&self) -> u32;
}

impl Shape for Pair {
    #[inline(never)]
    fn grow(&mut self, by: u32) -> u32 {
        self.large += u64::from(by);
        self.large as u32
    }

    #[inline(never)]
    fn size(&self) -> u32 {
        u32::from(self.small)
    }
}

// ---- What is told

#[inline(never)]
fn unique_number(it: &mut u32) -> u32 {
    *it += 1;
    *it
}

#[inline(never)]
fn shared_number(it: &u32) -> u32 {
    *it
}

#[inline(never)]
fn unique_pair(it: &mut Pair) -> u32 {
    it.large += 1;
    u32::from(it.small)
}

#[inline(never)]
fn shared_array(it: &[u16; 3]) -> u32 {
    u32::from(it[1])
}

#[inline(never)]
fn unique_vec(it: &mut Vec<u64>) -> u32 {
    it.push(1);
    it.len() as u32
}

#[inline(never)]
fn shared_box_of_cell(it: &Box<Cell<u32>>) -> u32 {
    it.set(it.get() + 1);
    it.get()
}

#[inline(never)]
fn shared_unique(it: &&mut u32) -> u32 {
    **it
}

#[inline(never)]
fn unique_slice(it: &mut [u32]) -> u32 {
    it.iter_mut().for_each(|it| *it += 1);
    it.len() as u32
}

#[inline(never)]
fn shared_slice(it: &[u64]) -> u32 {
    it.iter().sum::<u64>() as u32
}

#[inline(never)]
fn shared_text(it: &str) -> u32 {
    it.len() as u32
}

/// The second one is told, and the others aren't references.
#[inline(never)]
fn second(first: u64, it: &mut u8, last: Box<u32>) -> u32 {
    *it += 1;
    first as u32 + u32::from(*it) + *last
}

#[inline(never)]
fn unique_any<T: Copy>(it: &mut T, other: T) -> T {
    std::mem::replace(it, other)
}

// ---- What isn't

#[inline(never)]
fn shared_cell(it: &Cell<u32>) -> u32 {
    it.set(it.get() + 1);
    it.get()
}

#[inline(never)]
fn unique_cell(it: &mut Cell<u32>) -> u32 {
    *it.get_mut()
}

#[inline(never)]
fn shared_ref_cell(it: &RefCell<u32>) -> u32 {
    *it.borrow()
}

#[inline(never)]
fn shared_variant(it: &Maybe) -> u32 {
    match it {
        Maybe::Nothing => 0,
        Maybe::Shared(it) => it.get(),
    }
}

#[inline(never)]
fn shared_cells(it: &[Cell<u32>]) -> u32 {
    it[0].get()
}

#[inline(never)]
fn shared_atomic(it: &AtomicU32) -> u32 {
    it.fetch_add(1, Ordering::Relaxed)
}

#[inline(never)]
fn shared_mutex(it: &Mutex<u32>) -> u32 {
    *it.lock().unwrap()
}

#[inline(never)]
fn unique_pinned(it: &mut Pinned) -> u32 {
    it.value as u32
}

#[inline(never)]
fn in_pin(it: Pin<&mut u32>) -> u32 {
    *it
}

#[inline(never)]
fn unique_future<F: Future<Output = u32>>(_it: &mut F) -> u32 {
    1
}

/// The bytes of the task are in the waker, and may have a cell.
#[inline(never)]
fn shared_waker(it: &Waker) -> u32 {
    it.wake_by_ref();
    1
}

#[inline(never)]
fn shared_unit(_it: &()) -> u32 {
    black_box(1)
}

#[inline(never)]
fn in_struct(it: Holder<'_>) -> u32 {
    *it.inner += 1;
    *it.inner
}

#[inline(never)]
fn unique_dyn(it: &mut dyn Shape) -> u32 {
    it.grow(2) + it.size()
}

#[inline(never)]
fn raw(it: *const u32) -> bool {
    it.is_null()
}

struct Count(AtomicU32);

impl Wake for Count {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

async fn waits(it: &mut u32) -> u32 {
    *it += 1;
    std::future::ready(()).await;
    *it
}

#[inline(never)]
fn with_closure(mut work: impl FnMut(&mut u32)) -> u32 {
    let mut own = 1;
    work(&mut own);
    own
}

fn main() {
    let mut number = black_box(5);
    let mut pair = Pair { small: 3, large: 4 };
    let mut numbers = vec![1u32, 2, 3];
    let mut small = 7u8;
    let mut all = vec![
        unique_number(&mut number),
        shared_number(&number),
        unique_pair(&mut pair),
        shared_array(&[1, 2, 3]),
        unique_vec(&mut vec![1, 2]),
        shared_box_of_cell(&Box::new(Cell::new(1))),
        shared_unique(&&mut number),
        unique_slice(&mut numbers),
        shared_slice(&[1, 2, 3]),
        shared_text(black_box("four")),
        second(1, &mut small, Box::new(2)),
        unique_any(&mut number, 9),
        u32::from(unique_any(&mut 1u16, 9)),
        shared_cell(&Cell::new(1)),
        unique_cell(&mut Cell::new(1)),
        shared_ref_cell(&RefCell::new(1)),
        shared_variant(&Maybe::Shared(Cell::new(4))),
        shared_variant(&Maybe::Nothing),
        shared_cells(&[Cell::new(6)]),
        shared_atomic(&AtomicU32::new(1)),
        shared_mutex(&Mutex::new(3)),
        unique_pinned(&mut Pinned { value: 1, _stays: PhantomPinned }),
        in_pin(Pin::new(&mut number)),
        shared_unit(&()),
        in_struct(Holder { inner: &mut number }),
        unique_dyn(&mut pair),
        u32::from(raw(&number)),
    ];
    let mut waiting = waits(&mut number);
    all.push(unique_future(&mut waiting));
    let count = Arc::new(Count(AtomicU32::new(0)));
    let waker = Waker::from(count.clone());
    all.push(shared_waker(&waker));
    all.push(count.0.load(Ordering::Relaxed));
    let mut waiting = pin!(waiting);
    if let Poll::Ready(it) = waiting.as_mut().poll(&mut Context::from_waker(&waker)) {
        all.push(it);
    }
    let mut total = 0;
    all.push(with_closure(|it| {
        *it += 1;
        total += *it;
    }));
    let map: HashMap<u32, u32> = [(1, total)].into_iter().collect();
    all.push(map[&1]);
    println!("{all:?}");
}
