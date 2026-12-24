//! What the window is going through, and how regular the frames are meanwhile.

use crate::system::clock_seconds;
use std::fmt::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// All steps that there are. The frames of `stall` are late on purpose.
pub const STEPS: [&str; 8] = [
    "idle",
    "resize",
    "drag",
    "minimize",
    "cover",
    "full-screen",
    "rest",
    "stall",
];

/// How many parts there are to tell of: the steps, and what comes after the last one.
pub const PARTS: usize = STEPS.len() + 1;

/// Which steps to do for how many seconds
pub type Plan = Vec<(String, u64)>;

/// The number of the step in `STEPS`, or their count after the last one
static CURRENT: AtomicUsize = AtomicUsize::new(0);

/// Reads a plan from words like `idle=60`. Gives nothing if there is no such step.
pub fn read_plan(words: &[String]) -> Option<Plan> {
    let steps = words.iter().map(|word| {
        let (name, seconds) = word.split_once('=')?;
        let seconds = seconds.parse().ok()?;
        STEPS.contains(&name).then(|| (name.to_string(), seconds))
    });
    steps.collect()
}

/// Starts a step by its name.
pub fn start(name: &str) {
    let step = STEPS.iter().position(|step| *step == name).expect("a step");
    CURRENT.store(step, Ordering::Relaxed);
}

/// Says that all steps are done.
pub fn end() {
    CURRENT.store(STEPS.len(), Ordering::Relaxed);
}

pub fn have_ended() -> bool {
    current() == STEPS.len()
}

pub fn current() -> usize {
    CURRENT.load(Ordering::Relaxed)
}

/// The name of a step, also of what comes after the last one.
pub fn name(step: usize) -> &'static str {
    STEPS.get(step).copied().unwrap_or("close")
}

/// Whether the window can be seen, and since when.
#[derive(Clone, Copy)]
pub struct Visibility {
    /// How often it has changed. The window can't be seen at first, so it can if this is odd.
    pub changes: u64,
    /// When it changed last, by the clock of the frames
    pub since: f64,
}

impl Visibility {
    pub fn is_visible(self) -> bool {
        self.changes % 2 == 1
    }
}

static VISIBILITY: Mutex<Visibility> = Mutex::new(Visibility {
    changes: 0,
    since: 0.0,
});

/// Says whether the window can be seen now.
pub fn set_visible(is_visible: bool) {
    let mut now = VISIBILITY.lock().expect("a panic ends the program");
    if now.is_visible() != is_visible {
        *now = Visibility {
            changes: now.changes + 1,
            since: clock_seconds(),
        };
    }
}

pub fn visibility() -> Visibility {
    *VISIBILITY.lock().expect("a panic ends the program")
}

/// The longest time between frames that are seen, in periods of the display
const MOST_PERIODS: f64 = 3.0;
/// A tenth of a millisecond
const BIN: f64 = 1e-4;
/// The last bin also has all that is longer.
const BINS: usize = 1000;

/// The times between frames that were shown one after the other. It never takes more memory.
pub struct Intervals {
    count: u64,
    longest: f64,
    /// How many were longer than may be
    late: u64,
    bins: Vec<u32>,
}

impl Intervals {
    pub fn new() -> Self {
        Intervals {
            count: 0,
            longest: 0.0,
            late: 0,
            bins: vec![0; BINS],
        }
    }

    /// Adds the time between two frames, for a display with this period. Gives whether it is longer than it may be.
    pub fn add(&mut self, seconds: f64, period: f64) -> bool {
        self.count += 1;
        self.longest = self.longest.max(seconds);
        // The display shows a frame only at the start of a period, so what is measured is a whole number of them but for its error.
        let is_late = (seconds / period).round() > MOST_PERIODS;
        self.late += u64::from(is_late);
        self.bins[((seconds / BIN) as usize).min(BINS - 1)] += 1;
        is_late
    }

    /// The interval that this part of them is not longer than, in milliseconds.
    fn at(&self, part: f64) -> f64 {
        let wanted = (self.count as f64 * part).ceil() as u64;
        let mut sum = 0;
        let bin = self.bins.iter().position(|count| {
            sum += u64::from(*count);
            sum >= wanted
        });
        bin.map_or(0.0, |bin| (bin + 1) as f64 * BIN * 1e3)
    }

    /// Adds the fields of an object in JSON.
    pub fn write(&self, out: &mut String) {
        let (median, most) = (self.at(0.5), self.at(0.999));
        let (count, late, longest) = (self.count, self.late, self.longest * 1e3);
        write!(out, "\"intervals\":{count},\"late\":{late},\"median\":{median:.1},\"mostOf1000\":{most:.1},\"longest\":{longest:.2}").expect("a string takes any text");
    }
}
