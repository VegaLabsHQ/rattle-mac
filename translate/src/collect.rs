//! Finds all that a program has, and translates it, on several threads.
//!
//! A thread takes an item that was found, translates it, and so finds others. When nothing is left, a round
//! ends. The tables that were found may then need more functions, and what looks for a table among all of a
//! trait's is translated again if there are more tables than before. That starts another round, until there
//! is nothing new. Only then is it known which methods the tables need, and they are written.
//!
//! What is found, and what each item becomes, doesn't depend on which thread was faster.

use crate::emit::{Instance, Unit};
use crate::mir::ItemId;
use crate::modules::{Placing, Record, doubts_in};
use crate::names::TOO_DEEP;
use crate::shared::{Sharded, Threads, lock, on_threads};
use crate::tables::{Tables, Use, Uses};
use crate::target::Target;
use crate::types::{C, Interner, Program, Shared};
use std::cell::RefCell;
use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::{io, mem};

/// What has a symbol of its own.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum Item {
    Function(Instance),
    /// The function that C calls in place of one of the program's.
    Entry(ItemId),
    /// The table of a witness.
    Table(C),
    Static(ItemId),
    ThreadLocal(ItemId),
    /// The size and alignment of a type.
    Layout(u64, u64),
    /// A number that a table has the address of.
    Number(u64),
    /// What the runtime has to know of a program that C calls.
    Program,
}

/// Where a program starts.
#[derive(Clone, Copy)]
pub(crate) enum Start {
    /// With this function, which the runtime calls.
    Main(ItemId),
    /// With any call from C, of the crate with this number.
    Library(usize),
}

/// What a thread can take.
pub(crate) enum Work {
    /// Writes the function that the runtime calls, if there is one, and finds those that C calls.
    Start,
    Function(Instance),
    /// Writes the function that C calls in place of this one.
    Entry(ItemId),
    Static(ItemId),
    ThreadLocal(ItemId),
    /// Writes what the runtime has to know of a program that C calls.
    Program,
    /// Writes the function that clears all thread locals of the program, which are these.
    Clearing(Vec<ItemId>),
    /// Finds what these tables need for these uses of tables.
    Fill(Shared<[C]>, Shared<Uses>),
    /// Translates a function again, now that the program has these tables.
    Open(Instance, Shared<[C]>),
    /// Writes these tables, for these uses of tables. Each has a number among those of its trait.
    Define(Shared<[C]>, Shared<Uses>, Shared<HashMap<C, u64>>),
}

/// The tables that a thread knows of. The uses of tables that it comes across are for all threads to know.
pub(crate) struct Reads<'a> {
    tables: Tables,
    found: &'a Found,
    /// Those uses that this thread has told the others of.
    told: RefCell<HashSet<Use>>,
}

impl Deref for Reads<'_> {
    type Target = Tables;

    fn deref(&self) -> &Tables {
        &self.tables
    }
}

impl<'a> Reads<'a> {
    pub(crate) fn new(found: &'a Found, tables: Tables) -> Self {
        Reads {
            tables,
            found,
            told: RefCell::default(),
        }
    }

    /// Notes that code reads this from tables.
    pub(crate) fn note(&self, using: Use) {
        if self.told.borrow_mut().insert(using) {
            lock(&self.found.uses).insert(using);
        }
    }
}

/// A function that looks for a table among all of a trait's.
struct Opener {
    /// How many tables it was translated with. There are only ever more, so an equal number are the same.
    table_count: usize,
    record: Record,
}

/// What all threads have found so far.
pub(crate) struct Found {
    pub(crate) start: Start,
    /// Which item has the symbol with each hash.
    items: Sharded<u64, Item>,
    /// How many copies each function has.
    copies: Sharded<ItemId, usize>,
    tables: Mutex<Vec<C>>,
    locals: Mutex<Vec<ItemId>>,
    /// Whether C calls the program.
    is_called: AtomicBool,
    uses: Mutex<Uses>,
    openers: Mutex<HashMap<Instance, Opener>>,
    /// Why the program is refused.
    problems: Mutex<BTreeSet<String>>,
    queue: Mutex<Queue>,
    /// Tells threads that wait for work that there is some, or that there won't be any.
    changed: Condvar,
    /// How many threads wait for work. This is only a hint for the others.
    hungry: AtomicUsize,
}

/// What no thread has taken yet.
#[derive(Default)]
struct Queue {
    work: Vec<Work>,
    /// How many threads wait for more.
    waiting: usize,
    is_over: bool,
    /// How many tables were filled in earlier rounds, and for which uses.
    filled: usize,
    filled_for: Uses,
    are_tables_defined: bool,
}

/// How many copies a generic function may have. One that calls itself with several larger types would else
/// have too many for any computer before their arguments nest too deeply.
const MAX_COPIES: usize = 1 << 18;

/// The most work that a thread takes from the others at once.
const MOST_TAKEN: usize = 64;

/// How many tables are filled or written at once.
const TABLES_AT_ONCE: usize = 64;

impl Found {
    fn new(start: Start) -> Self {
        let queue = Queue {
            work: vec![Work::Start],
            ..Queue::default()
        };
        Found {
            start,
            items: Sharded::default(),
            copies: Sharded::default(),
            tables: Mutex::default(),
            locals: Mutex::default(),
            is_called: AtomicBool::new(false),
            uses: Mutex::default(),
            openers: Mutex::default(),
            problems: Mutex::default(),
            queue: Mutex::new(queue),
            changed: Condvar::new(),
            hungry: AtomicUsize::new(0),
        }
    }

    /// Refuses the program for what this item has.
    pub(crate) fn refuse(&self, item: &str, why: &str) {
        lock(&self.problems).insert(format!("in `{item}`: {why}"));
    }

    /// Lets other threads take this.
    fn give(&self, work: impl Iterator<Item = Work>) {
        lock(&self.queue).work.extend(work);
        self.changed.notify_all();
    }
}

/// Ends the other threads if this one panics, since they would wait for it for ever.
struct EndsWith<'a>(&'a Found);

impl Drop for EndsWith<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            // The lock is poisoned if this thread had it. The others then panic too.
            if let Ok(mut queue) = self.0.queue.lock() {
                queue.is_over = true;
            }
            self.0.changed.notify_all();
        }
    }
}

/// All that a program has from its start on, in no particular order. If anything can't be translated, it
/// is all of that instead.
pub(crate) fn translate(
    program: &Program,
    target: &'static Target,
    start: Start,
    threads: Threads,
) -> io::Result<Result<Vec<Record>, Vec<String>>> {
    let (interner, found) = (Interner::default(), Found::new(start));
    let records = on_threads(threads, |_| {
        Unit::new(program, &interner, &found, target).work(threads.count())
    })?;
    let problems = mem::take(&mut *lock(&found.problems));
    if !problems.is_empty() {
        return Ok(Err(problems.into_iter().collect()));
    }
    let openers = mem::take(&mut *lock(&found.openers));
    let openers = openers.into_values().map(|opener| opener.record);
    let records: Vec<Record> = records.into_iter().flatten().chain(openers).collect();
    let problems = doubts_in(&records);
    if !problems.is_empty() {
        return Ok(Err(problems.into_iter().collect()));
    }
    Ok(Ok(records))
}

impl<'a> Unit<'a> {
    // ---- Finding items

    /// Notes that the program has an item, whose symbol has this hash.
    pub(crate) fn claim(&self, hash: u64, item: Item) {
        if self.claimed.borrow_mut().insert(item.clone()) {
            self.claim_first(hash, item);
        }
    }

    /// The same, for one that this thread hasn't come across yet. The first thread to do so has it translated.
    /// The program is refused if another item has the same hash, since the two would have one symbol.
    pub(crate) fn claim_first(&self, hash: u64, item: Item) {
        let other = match self.found.items.part(hash).entry(hash) {
            Entry::Vacant(entry) => {
                entry.insert(item.clone());
                None
            }
            Entry::Occupied(entry) if *entry.get() == item => return,
            Entry::Occupied(entry) => Some(entry.get().clone()),
        };
        if let Some(other) = other {
            let mut names = [self.item_name(&item), self.item_name(&other)];
            names.sort();
            let [first, second] = names;
            let why = format!("its symbol would be that of `{second}`, with the hash {hash:016x}");
            return self.refuse(&first, &why);
        }
        match item {
            Item::Function(instance) => {
                if self.may_copy(instance.0) {
                    self.pending.borrow_mut().push(Work::Function(instance));
                }
            }
            Item::Entry(id) => self.pending.borrow_mut().push(Work::Entry(id)),
            Item::Static(id) => self.pending.borrow_mut().push(Work::Static(id)),
            Item::ThreadLocal(id) => {
                lock(&self.found.locals).push(id);
                self.pending.borrow_mut().push(Work::ThreadLocal(id));
            }
            Item::Program => {
                self.found.is_called.store(true, Ordering::Relaxed);
                self.pending.borrow_mut().push(Work::Program);
            }
            Item::Table(witness) => lock(&self.found.tables).push(witness),
            // These are written with each table that points to them.
            Item::Layout(..) | Item::Number(_) => {}
        }
    }

    /// Counts a new copy of a function, and refuses the program if there are too many.
    fn may_copy(&self, id: ItemId) -> bool {
        let mut copies = self.found.copies.part(id.0);
        let count = copies.entry(id).or_default();
        *count += 1;
        if *count > MAX_COPIES {
            let why = format!(
                "it would need more than {MAX_COPIES} copies, for as many lists of generic arguments"
            );
            self.refuse(&self.types.program.name(id), &why);
            return false;
        }
        true
    }

    /// For messages.
    fn item_name(&self, item: &Item) -> String {
        let name = |id: &ItemId| self.types.program.name(*id);
        match item {
            Item::Function((id, args)) if args.is_empty() => name(id),
            Item::Function((id, args)) => {
                let args: Vec<String> = args.iter().map(|it| self.types.name(*it)).collect();
                format!("{}<{}>", name(id), args.join(", "))
            }
            Item::Entry(id) => format!("the entry from C of {}", name(id)),
            Item::Table(witness) => format!("the table of {}", self.types.name(*witness)),
            Item::Static(id) | Item::ThreadLocal(id) => name(id),
            Item::Layout(size, align) => {
                format!("the layout of {size} bytes that are aligned to {align}")
            }
            Item::Number(number) => format!("the number {number}"),
            Item::Program => "the program".into(),
        }
    }

    // ---- Sharing work

    /// Works until there is nothing left to find, and gives what this thread translated.
    fn work(mut self, threads: usize) -> Vec<Record> {
        let _ends_others = EndsWith(self.found);
        let mut records = Vec::new();
        while let Some(mut own) = self.take_work(threads) {
            while let Some(work) = own.pop() {
                self.perform(work, &mut records);
                own.append(self.pending.get_mut());
                // The oldest lead to the most.
                if own.len() > 1 && self.found.hungry.load(Ordering::Relaxed) > 0 {
                    self.found.give(own.drain(..own.len() / 2));
                }
            }
        }
        records
    }

    /// Waits for work that no other thread has taken. There is none when all threads wait, and then it is
    /// this one that ends the round.
    fn take_work(&self, threads: usize) -> Option<Vec<Work>> {
        let found = self.found;
        let mut queue = lock(&found.queue);
        loop {
            if queue.is_over {
                return None;
            }
            if !queue.work.is_empty() {
                let count = queue.work.len().div_ceil(threads).min(MOST_TAKEN);
                let from = queue.work.len() - count;
                return Some(queue.work.split_off(from));
            }
            if queue.waiting + 1 == threads {
                self.end_round(&mut queue);
                queue.is_over = queue.work.is_empty();
                found.changed.notify_all();
                continue;
            }
            queue.waiting += 1;
            found.hungry.fetch_add(1, Ordering::Relaxed);
            queue = found.changed.wait(queue).expect("another thread panicked");
            found.hungry.fetch_sub(1, Ordering::Relaxed);
            queue.waiting -= 1;
        }
    }

    /// Queues what has to be done now that all that was found is translated.
    fn end_round(&self, queue: &mut Queue) {
        if queue.are_tables_defined {
            return;
        }
        let mut tables = lock(&self.found.tables).clone();
        let uses = lock(&self.found.uses).clone();
        let mut push = |tables: &[C], uses: Uses, work: fn(Shared<[C]>, Shared<Uses>) -> Work| {
            let uses = Shared::new(uses);
            let parts = tables.chunks(TABLES_AT_ONCE);
            queue
                .work
                .extend(parts.map(|part| work(part.into(), uses.clone())));
        };

        // The new tables for all uses, and the others for the new ones.
        let (old, new) = tables.split_at(queue.filled);
        if !uses.is_empty() {
            push(new, uses.clone(), Work::Fill);
        }
        if uses.len() > queue.filled_for.len() {
            push(old, &uses - &queue.filled_for, Work::Fill);
        }
        queue.filled = tables.len();
        queue.filled_for = uses.clone();

        // The order in which a function lists its tables is that of their numbers.
        tables.sort_unstable_by_key(|witness| self.table_hash(*witness));
        let tables: Shared<[C]> = tables.into();
        for (instance, opener) in &*lock(&self.found.openers) {
            if opener.table_count != tables.len() {
                let work = Work::Open(instance.clone(), tables.clone());
                queue.work.push(work);
            }
        }

        if queue.work.is_empty() && lock(&self.found.problems).is_empty() {
            queue.are_tables_defined = true;
            let (uses, numbers) = (Shared::new(uses), Shared::new(self.numbers_of(&tables)));
            // This also writes what stands for a missing method, which every program has.
            let none: &[C] = &[];
            let parts = tables.chunks(TABLES_AT_ONCE).chain([none]);
            queue
                .work
                .extend(parts.map(|part| Work::Define(part.into(), uses.clone(), numbers.clone())));
            // Only now is it known which thread locals there are.
            if self.found.is_called.load(Ordering::Relaxed) {
                let locals = lock(&self.found.locals).clone();
                queue.work.push(Work::Clearing(locals));
            }
        }
    }

    // ---- Translating items

    fn perform(&mut self, work: Work, records: &mut Vec<Record>) {
        let refuse = |unit: &Self, id: ItemId, lack| {
            unit.refuse(&unit.types.program.name(id), &unit.reason(lack));
        };
        let start = |mut record: Record| {
            record.leads.is_start = true;
            record
        };
        match work {
            Work::Start => {
                if let Start::Main(main) = self.found.start {
                    match self.entry(main) {
                        Ok(record) => records.push(start(record)),
                        Err(lack) => refuse(self, main, lack),
                    }
                }
                self.find_exports();
            }
            Work::Function(instance) => self.perform_function(instance, records),
            Work::Entry(id) => records.push(start(self.define_entry(id))),
            Work::Open(instance, tables) => {
                if self.tables.list.len() != tables.len() {
                    self.replace_tables(&tables, &Uses::default());
                }
                self.perform_function(instance, records);
            }
            Work::Static(id) => match self.define_static(id) {
                Ok(record) => records.push(record),
                Err(lack) => refuse(self, id, lack),
            },
            Work::ThreadLocal(id) => records.push(self.define_thread_local(id)),
            Work::Program => match self.define_program() {
                Ok(record) => records.push(start(record)),
                Err(lack) => self.refuse("the program", &self.reason(lack)),
            },
            Work::Clearing(locals) => records.push(start(self.define_clearing(&locals))),
            Work::Fill(tables, uses) => {
                let own = self.replace_tables(&tables, &uses);
                self.fill_tables();
                self.tables = own;
            }
            Work::Define(tables, uses, numbers) => {
                let own = self.replace_tables(&tables, &uses);
                self.write_tables(&numbers, records);
                self.tables = own;
            }
        }
    }

    fn perform_function(&self, instance: Instance, records: &mut Vec<Record>) {
        let (record, is_opener) = self.define(&instance);
        if is_opener {
            let table_count = self.tables.list.len();
            let opener = Opener {
                table_count,
                record,
            };
            lock(&self.found.openers).insert(instance, opener);
        } else {
            records.push(record);
        }
    }

    /// Has this thread know only these tables and these uses of them, and gives what it knew before.
    fn replace_tables(&mut self, witnesses: &[C], uses: &Uses) -> Reads<'a> {
        let tables = Tables::new(witnesses, uses);
        mem::replace(&mut self.tables, Reads::new(self.found, tables))
    }

    /// Writes the tables that this thread knows, with these numbers.
    fn write_tables(&self, numbers: &HashMap<C, u64>, records: &mut Vec<Record>) {
        let (witnesses, mut written) = (&self.tables.list, Vec::new());
        self.define_tables(numbers, |symbol, text| {
            written.push((symbol, text.to_string()));
        });
        // This has how to declare what was just written too, which isn't from outside.
        let mut declared = self.declared.take();
        let lines = written.iter().map(|(symbol, _)| declared.remove(symbol));
        let lines: Vec<Option<String>> = lines.collect();
        let symbols = witnesses.iter().map(|it| (self.table_symbol(*it), *it));
        let symbols: HashMap<String, C> = symbols.collect();
        for ((symbol, text), line) in written.into_iter().zip(lines) {
            let placing = if let Some(witness) = symbols.get(&symbol) {
                let found = self.types.as_witness(*witness);
                let (id, _) = found.expect("only a witness has a table");
                self.place(id, self.table_hash(*witness))
            } else if symbol != TOO_DEEP {
                // It is a value that a table points to, which is private to a module.
                Placing::WhereUsed
            } else if witnesses.is_empty() {
                self.beside_start()
            } else {
                // It is written once, by whoever writes no tables.
                continue;
            };
            // Nothing outside its module uses a private one, so that has no line.
            let declaration = line.unwrap_or_default();
            records.push(Record::new(symbol, placing, declaration, text, &declared));
        }
    }
}
