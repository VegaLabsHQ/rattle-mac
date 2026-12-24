//! Messages to objects, and the few parts of Objective-C that need more than a message.
//!
//! `objc_msgSend` jumps to the method as if that had been called itself. So it is declared here once for each list of types, and a
//! message has to be sent with the declaration that has the types of its method. A wrong one gives a wrong number and no error.

use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr;

/// An object, or a class
pub type Id = *mut c_void;
/// The name of a message
pub type Sel = *const c_void;

/// `CGRect`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// `CGPoint`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// `CGSize`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

/// `MTLClearColor`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Color {
    pub red: f64,
    pub green: f64,
    pub blue: f64,
    pub alpha: f64,
}

unsafe extern "C" {
    safe fn objc_getClass(name: *const c_char) -> Id;
    safe fn sel_registerName(name: *const c_char) -> Sel;
    fn sel_getName(message: Sel) -> *const c_char;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;

    pub safe fn MTLCreateSystemDefaultDevice() -> Id;

    // Messages that give something
    #[link_name = "objc_msgSend"]
    pub fn ask(to: Id, message: Sel) -> Id;
    #[link_name = "objc_msgSend"]
    pub fn ask_with(to: Id, message: Sel, one: Id) -> Id;
    #[link_name = "objc_msgSend"]
    pub fn ask_at(to: Id, message: Sel, index: usize) -> Id;
    #[link_name = "objc_msgSend"]
    fn ask_with_text(to: Id, message: Sel, text: *const c_char) -> Id;
    #[link_name = "objc_msgSend"]
    fn ask_text(to: Id, message: Sel) -> *const c_char;
    #[link_name = "objc_msgSend"]
    pub fn ask_i64(to: Id, message: Sel) -> i64;
    #[link_name = "objc_msgSend"]
    pub fn ask_u64(to: Id, message: Sel) -> u64;
    #[link_name = "objc_msgSend"]
    pub fn ask_f64(to: Id, message: Sel) -> f64;
    #[link_name = "objc_msgSend"]
    pub fn ask_rect(to: Id, message: Sel) -> Rect;

    // Messages that give nothing
    #[link_name = "objc_msgSend"]
    pub fn tell(to: Id, message: Sel);
    #[link_name = "objc_msgSend"]
    pub fn tell_id(to: Id, message: Sel, one: Id);
    #[link_name = "objc_msgSend"]
    pub fn tell_bool(to: Id, message: Sel, one: bool);
    #[link_name = "objc_msgSend"]
    pub fn tell_i64(to: Id, message: Sel, one: i64);
    #[link_name = "objc_msgSend"]
    pub fn tell_u64(to: Id, message: Sel, one: u64);
    #[link_name = "objc_msgSend"]
    pub fn tell_f64(to: Id, message: Sel, one: f64);
    #[link_name = "objc_msgSend"]
    pub fn tell_size(to: Id, message: Sel, one: Size);
    #[link_name = "objc_msgSend"]
    pub fn tell_color(to: Id, message: Sel, one: Color);
    #[link_name = "objc_msgSend"]
    pub fn tell_rect_and_bool(to: Id, message: Sel, one: Rect, other: bool);
    #[link_name = "objc_msgSend"]
    pub fn tell_id_and_bool(to: Id, message: Sel, one: Id, other: bool);
    #[link_name = "objc_msgSend"]
    pub fn tell_id_and_u64(to: Id, message: Sel, one: Id, other: u64);
    #[link_name = "objc_msgSend"]
    pub fn tell_block(to: Id, message: Sel, block: &Block);
}

/// A message by its name.
pub fn sel(name: &CStr) -> Sel {
    sel_registerName(name.as_ptr())
}

/// The name of a message.
pub fn name_of(message: Sel) -> &'static str {
    // SAFETY: the runtime keeps the name of every message until the process ends.
    let name = unsafe { CStr::from_ptr(sel_getName(message)) };
    name.to_str().expect("a name in UTF-8")
}

pub fn class(name: &CStr) -> Id {
    let class = objc_getClass(name.as_ptr());
    assert!(class != ptr::null_mut(), "there is no class {name:?}");
    class
}

/// A string that the pool of this thread owns.
pub fn string(text: &str) -> Id {
    let text = CString::new(text).expect("a text without NUL");
    // SAFETY: the types are those of this method, which copies the text.
    unsafe {
        ask_with_text(
            class(c"NSString"),
            sel(c"stringWithUTF8String:"),
            text.as_ptr(),
        )
    }
}

/// Reads an `NSString`.
///
/// # Safety
///
/// It has to be one.
pub unsafe fn text(string: Id) -> String {
    // SAFETY: the caller gives a string, whose bytes live as long as the pool of this thread.
    let text = unsafe { CStr::from_ptr(ask_text(string, sel(c"UTF8String"))) };
    text.to_str().expect("UTF-8").to_string()
}

/// What an object says of itself.
///
/// # Safety
///
/// It has to be an object or a class.
pub unsafe fn ask_text_of(object: Id) -> String {
    // SAFETY: every object has this method.
    unsafe { text(ask(object, sel(c"description"))) }
}

/// The address of something in a library that is loaded already.
pub fn symbol(name: &CStr) -> *mut c_void {
    /// `RTLD_DEFAULT`, which is -2
    const ANY_LIBRARY: usize = usize::MAX - 1;
    // SAFETY: it only looks for the name.
    let address = unsafe { dlsym(ptr::without_provenance_mut(ANY_LIBRARY), name.as_ptr()) };
    assert!(address != ptr::null_mut(), "no library has {name:?}");
    address
}

/// Frees what the frameworks give without ownership, when it is dropped. That has to be on the thread that made it.
pub struct Pool(Id);

impl Pool {
    pub fn new() -> Self {
        // SAFETY: the class has this method.
        Pool(unsafe { ask(class(c"NSAutoreleasePool"), sel(c"new")) })
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        // SAFETY: a pointer in it keeps the pool on its thread, and it is drained once.
        unsafe { tell(self.0, sel(c"drain")) }
    }
}

/// A block that takes an object, as clang makes one from `^(id object) { ... number ... }`.
#[repr(C)]
pub struct Block {
    isa: *const c_void,
    flags: i32,
    reserved: i32,
    invoke: extern "C" fn(&Block, Id),
    descriptor: &'static Descriptor,
    /// What the block has captured
    pub number: u64,
}

#[repr(C)]
struct Descriptor {
    reserved: usize,
    size: usize,
}

static DESCRIPTOR: Descriptor = Descriptor {
    reserved: 0,
    size: size_of::<Block>(),
};

impl Block {
    /// A block on the stack. Whoever keeps it copies it.
    pub fn new(invoke: extern "C" fn(&Block, Id), number: u64) -> Self {
        Block {
            isa: symbol(c"_NSConcreteStackBlock"),
            flags: 0,
            reserved: 0,
            invoke,
            descriptor: &DESCRIPTOR,
            number,
        }
    }
}
