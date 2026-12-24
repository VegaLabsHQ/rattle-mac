//! Places outside of an array, options with nothing in them, and cells that are borrowed twice.

use crate::Given;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};

/// Runs the check with this name, if it is one of these.
pub fn run(name: &str, given: &Given) -> Option<u32> {
    let (two, all) = (given.two, given.all.as_slice());
    Some(match name {
        "index_slice" => index_slice(all, two + 1),
        "index_array" => index_array(two),
        "index_vec" => index_vec(&given.all, two + 1),
        "index_store" => index_store(&mut [0; 3], two + 1),
        "index_second" => index_second(all, two),
        "index_in_loop" => index_in_loop(all),
        "index_range" => index_range(all, two),
        "index_of_field" => Grid { cells: all.to_vec(), width: two }.at(1, two),
        "index_generic" => index_generic(&["a", "b"], two).len() as u32,
        "index_text" => index_text("a\u{e9}", two),
        "index_mut_range" => index_mut_range(&mut [1, 2, 3], two),
        "unwrap_option" => unwrap_option(all, two + 1),
        "unwrap_result" => unwrap_result("2x"),
        "unwrap_in_chain" => unwrap_in_chain(all, two as u32),
        "unwrap_by_trait" => area_of(&Square { side: two as u32 - 2 }),
        "expect_option" => expect_option(all, two + 1),
        "cell_borrow" => cell_borrow(&RefCell::new(two as u32)),
        "cell_borrow_mut" => cell_borrow_mut(&RefCell::new(given.all.clone())),
        "tracked_caller" => tracked_caller(two as u32),
        "panic" => panic_in_branch(two as u32),
        "index_deque" => index_deque(all),
        "index_map" => index_map(two as u32),
        _ => return None,
    })
}

fn index_slice(all: &[u32], at: usize) -> u32 {
    all[at] // FAILS index_slice
}

#[inline(never)]
fn index_array(at: usize) -> u32 {
    let own = [3, 4];
    own[at] // FAILS index_array
}

#[inline(never)]
fn index_vec(all: &Vec<u32>, at: usize) -> u32 {
    all[0] + all[1] + all[at] // FAILS index_vec
}

fn index_store(all: &mut [u32; 3], at: usize) -> u32 {
    all[1] = 7;
    all[at] = 8; // FAILS index_store
    all[2]
}

/// Has several checks that differ in nothing but their lines.
#[inline(never)]
fn index_second(all: &[u32], at: usize) -> u32 {
    let first = all[at];
    let second = all[at + 1]; // FAILS index_second
    let third = all[at + 2];
    first ^ second ^ third
}

#[inline(never)]
fn index_in_loop(all: &[u32]) -> u32 {
    let mut sum = 0;
    for at in 0..all.len() {
        sum ^= all[at];
        sum ^= all[at + 1]; // FAILS index_in_loop
    }
    sum
}

#[inline(never)]
fn index_range(all: &[u32], from: usize) -> u32 {
    let part = &all[from..from + 2]; // FAILS index_range
    part.len() as u32
}

struct Grid {
    cells: Vec<u32>,
    width: usize,
}

impl Grid {
    #[inline(never)]
    fn at(&self, column: usize, row: usize) -> u32 {
        self.cells[row * self.width + column] // FAILS index_of_field
    }
}

fn index_generic<T: Copy>(all: &[T], at: usize) -> T {
    all[at] // FAILS index_generic
}

/// Its second character has two bytes.
#[inline(never)]
fn index_text(text: &str, end: usize) -> u32 {
    text[..end].len() as u32 // FAILS index_text
}

#[inline(never)]
fn index_mut_range(all: &mut [u32], from: usize) -> u32 {
    let half = from / 2;
    all[half..].copy_within(..half, 1);
    all[from + 1..from].reverse(); // FAILS index_mut_range
    all[0]
}

fn unwrap_option(all: &[u32], at: usize) -> u32 {
    *all.get(at).unwrap() // FAILS unwrap_option
}

#[inline(never)]
fn unwrap_result(text: &str) -> u32 {
    text.parse().unwrap() // FAILS unwrap_result
}

#[inline(never)]
fn unwrap_in_chain(all: &[u32], least: u32) -> u32 {
    all.iter()
        .copied()
        .filter(|it| *it > least + 1)
        .max()
        .unwrap() // FAILS unwrap_in_chain
}

trait Shape {
    fn area(&self) -> u32;
}

struct Square {
    side: u32,
}

impl Shape for Square {
    fn area(&self) -> u32 {
        100u32.checked_div(self.side).unwrap() // FAILS unwrap_by_trait
    }
}

#[inline(never)]
fn area_of(shape: &dyn Shape) -> u32 {
    shape.area()
}

fn expect_option(all: &[u32], at: usize) -> u32 {
    let found = all.get(at).copied();
    found.expect("there is one more") // FAILS expect_option
}

#[inline(never)]
fn cell_borrow(cell: &RefCell<u32>) -> u32 {
    let mut own = cell.borrow_mut();
    *own += 1;
    let other = cell.borrow(); // FAILS cell_borrow
    *own + *other
}

#[inline(never)]
fn cell_borrow_mut(cell: &RefCell<Vec<u32>>) -> u32 {
    let own = cell.borrow();
    cell.borrow_mut().push(4); // FAILS cell_borrow_mut
    own.len() as u32
}

/// Its failures are of whoever calls it.
#[track_caller]
#[inline(never)]
fn require_small(it: u32) -> u32 {
    assert!(it < 2, "it is too large");
    it
}

#[inline(never)]
fn tracked_caller(two: u32) -> u32 {
    let small = require_small(two - 1);
    small + require_small(two) // FAILS tracked_caller
}

#[inline(never)]
fn panic_in_branch(two: u32) -> u32 {
    if two == 1 {
        panic!("it is one");
    }
    if two == 2 {
        panic!("it is two"); // FAILS panic
    }
    two
}

// The library's own indexing isn't told who uses it.

#[inline(never)]
fn index_deque(all: &[u32]) -> u32 {
    let own: VecDeque<u32> = all.iter().copied().collect();
    own[all.len()] // UNKNOWN index_deque
}

#[inline(never)]
fn index_map(key: u32) -> u32 {
    let own = HashMap::from([(1, 2)]);
    own[&key] // UNKNOWN index_map
}
