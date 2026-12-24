//! Runs tasks side by side, each once all that it waits for has succeeded.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::convert::Infallible;
use std::num::NonZeroUsize;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

/// Something to do.
pub struct Task {
    /// The numbers of the tasks that have to succeed before it starts
    pub waits_for: Vec<usize>,
    /// Of the tasks that can start, the one with the most of this does
    pub weight: u64,
}

struct State<R> {
    /// The tasks that can start, by weight and then by number
    ready: BinaryHeap<(u64, Reverse<usize>)>,
    /// For each task, how many of those that it waits for haven't succeeded yet
    missing: Vec<usize>,
    running: usize,
    results: Vec<Option<R>>,
}

struct Schedule<'a, R> {
    tasks: &'a [Task],
    /// For each task, those that wait for it
    waiting: Vec<Vec<usize>>,
    state: Mutex<State<R>>,
    /// Is told whenever a task has ended
    changed: Condvar,
}

/// A task that runs. However it ends, the others are told.
struct Running<'a, T, E> {
    schedule: &'a Schedule<'a, Result<T, E>>,
    number: usize,
    result: Option<Result<T, E>>,
}

/// Runs all tasks on this many threads, and gives their results in order. The action gets the number of a task and how many
/// tasks could run at that moment, with itself. Those that wait for one that fails, even indirectly, don't run and have no
/// result. All others do.
pub fn run_tasks<T: Send, E: Send>(
    tasks: &[Task],
    workers: NonZeroUsize,
    action: impl Fn(usize, usize) -> Result<T, E> + Sync,
) -> Vec<Option<Result<T, E>>> {
    let mut waiting = vec![Vec::new(); tasks.len()];
    for (number, task) in tasks.iter().enumerate() {
        task.waits_for
            .iter()
            .for_each(|&other| waiting[other].push(number));
    }
    let missing: Vec<usize> = tasks.iter().map(|task| task.waits_for.len()).collect();
    let is_free = |(number, count): (usize, &usize)| (*count == 0).then_some(number);
    let free = missing.iter().enumerate().filter_map(is_free);
    let schedule = Schedule {
        tasks,
        waiting,
        state: Mutex::new(State {
            ready: free
                .map(|number| (tasks[number].weight, Reverse(number)))
                .collect(),
            missing,
            running: 0,
            results: tasks.iter().map(|_| None).collect(),
        }),
        changed: Condvar::new(),
    };
    thread::scope(|scope| {
        for _ in 0..workers.get().min(tasks.len()) {
            scope.spawn(|| {
                while let Some((mut running, able)) = schedule.start() {
                    running.result = Some(action(running.number, able));
                }
            });
        }
    });
    let state = schedule.state.into_inner();
    state.unwrap_or_else(PoisonError::into_inner).results
}

/// Does this for each item on this many threads, and gives the results in order.
pub fn map<I: Sync, T: Send>(
    items: &[I],
    workers: NonZeroUsize,
    action: impl Fn(&I) -> T + Sync,
) -> Vec<T> {
    let task = |_| Task {
        waits_for: Vec::new(),
        weight: 0,
    };
    let tasks: Vec<Task> = items.iter().map(task).collect();
    let act = |number: usize, _| Ok::<T, Infallible>(action(&items[number]));
    let results = run_tasks(&tasks, workers, act).into_iter().flatten();
    results.map(|Ok(result)| result).collect()
}

impl<'a, T, E> Schedule<'a, Result<T, E>> {
    /// A task that panics leaves its result out, and nothing half done. The panic goes on once all threads have ended.
    fn state(&self) -> MutexGuard<'_, State<Result<T, E>>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for a task that can start. Gives nothing once there will be none.
    fn start(&'a self) -> Option<(Running<'a, T, E>, usize)> {
        let mut state = self.state();
        loop {
            if let Some((_, Reverse(number))) = state.ready.pop() {
                state.running += 1;
                let able = state.running + state.ready.len();
                let running = Running {
                    schedule: self,
                    number,
                    result: None,
                };
                return Some((running, able));
            }
            if state.running == 0 {
                return None;
            }
            let woken = self.changed.wait(state);
            state = woken.unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl<T, E> Drop for Running<'_, T, E> {
    fn drop(&mut self) {
        let schedule = self.schedule;
        let mut state = schedule.state();
        state.running -= 1;
        let has_succeeded = matches!(self.result, Some(Ok(_)));
        state.results[self.number] = self.result.take();
        if has_succeeded {
            for &next in &schedule.waiting[self.number] {
                state.missing[next] -= 1;
                if state.missing[next] == 0 {
                    state
                        .ready
                        .push((schedule.tasks[next].weight, Reverse(next)));
                }
            }
        }
        schedule.changed.notify_all();
    }
}
