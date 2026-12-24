//! The first thread. It takes the events of the window and passes them on, and all else happens on other threads or because of an event.

use crate::frames::{self, IS_CLOSING, Surface};
use crate::objc::{
    Id, MTLCreateSystemDefaultDevice, Point, Pool, Rect, Sel, ask, ask_f64, ask_i64, ask_rect,
    ask_u64, class, name_of, sel, string, symbol,
};
use crate::objc::{
    tell, tell_bool, tell_f64, tell_i64, tell_id, tell_id_and_bool, tell_rect_and_bool, tell_u64,
};
use crate::sound;
use crate::steps::{self, PARTS, Plan};
use crate::system::{clock_seconds, footprint, is_first_thread};
use std::ffi::{CStr, c_char};
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

unsafe extern "C" {
    fn objc_allocateClassPair(parent: Id, name: *const c_char, extra: usize) -> Id;
    fn objc_registerClassPair(class: Id);
    #[link_name = "class_addMethod"]
    fn add_notice(
        class: Id,
        message: Sel,
        method: extern "C" fn(Id, Sel, Id),
        types: *const c_char,
    ) -> bool;
    #[link_name = "class_addMethod"]
    fn add_question(
        class: Id,
        message: Sel,
        method: extern "C" fn(Id, Sel, Id) -> bool,
        types: *const c_char,
    ) -> bool;

    #[link_name = "objc_msgSend"]
    fn make_window(
        to: Id,
        message: Sel,
        content: Rect,
        style: u64,
        backing: u64,
        is_deferred: bool,
    ) -> Id;
    #[link_name = "objc_msgSend"]
    fn make_buffer(to: Id, message: Sel, length: u64, options: u64) -> Id;
    #[link_name = "objc_msgSend"]
    fn tell_point(to: Id, message: Sel, one: Point);
    #[link_name = "objc_msgSend"]
    fn ask_with_rect(to: Id, message: Sel, one: Rect) -> Rect;
    #[link_name = "objc_msgSend"]
    fn next_event(to: Id, message: Sel, mask: u64, until: Id, mode: Id, is_taken: bool) -> Id;
    #[link_name = "objc_msgSend"]
    fn make_own_event(
        to: Id,
        message: Sel,
        kind: u64,
        at: Point,
        modifiers: u64,
        time: f64,
        window: i64,
        context: Id,
        subtype: i16,
        one: i64,
        two: i64,
    ) -> Id;
    #[link_name = "objc_msgSend"]
    fn make_mouse_event(
        to: Id,
        message: Sel,
        kind: u64,
        at: Point,
        modifiers: u64,
        time: f64,
        window: i64,
        context: Id,
        number: i64,
        clicks: i64,
        pressure: f32,
    ) -> Id;
}

/// The app has no menu and no icon in the Dock. Only the windows of such an app can be in the space of another app that fills the
/// display.
const ACTIVATION_POLICY_ACCESSORY: i64 = 1;
/// Titled, closable, can be minimized, can be resized
const STYLE: u64 = 1 | 2 | 4 | 8;
const BORDERLESS: u64 = 0;
const BACKING_STORE_BUFFERED: u64 = 2;
const OCCLUSION_STATE_VISIBLE: u64 = 2;
const PIXEL_FORMAT_BGRA8_UNORM: u64 = 80;
/// The window can fill the display.
const COLLECTION_FULL_SCREEN_PRIMARY: u64 = 1 << 7;
/// It is in all spaces, also in those of apps that fill the display.
const COLLECTION_EVERYWHERE: u64 = 1 | 1 << 8;
const FLOATING_WINDOW_LEVEL: i64 = 3;

const EVENT_MASK_ANY: u64 = u64::MAX;
const EVENT_LEFT_MOUSE_DOWN: u64 = 1;
const EVENT_LEFT_MOUSE_UP: u64 = 2;
const EVENT_LEFT_MOUSE_DRAGGED: u64 = 6;
const EVENT_APPLICATION_DEFINED: u64 = 15;

/// Where the window is at first
const PLACE: Rect = Rect {
    x: 200.0,
    y: 300.0,
    width: 480.0,
    height: 320.0,
};

// ---- The delegate, which is an object of a class that this program makes

/// The messages that the delegate only counts, and says something about the window.
const NOTICES: [&CStr; 7] = [
    c"windowDidChangeOcclusionState:",
    c"windowWillStartLiveResize:",
    c"windowDidEndLiveResize:",
    c"windowDidMove:",
    c"windowDidMiniaturize:",
    c"windowDidEnterFullScreen:",
    c"windowDidExitFullScreen:",
];

/// How often each of them came in each step
static NOTICED: [[AtomicU64; NOTICES.len()]; PARTS] =
    [const { [const { AtomicU64::new(0) }; NOTICES.len()] }; PARTS];

extern "C" fn on_notice(_delegate: Id, message: Sel, notification: Id) {
    assert!(
        is_first_thread(),
        "AppKit calls its delegates on the first thread"
    );
    let name = name_of(message);
    let index = NOTICES
        .iter()
        .position(|notice| notice.to_str() == Ok(name))
        .expect("a method of the delegate");
    NOTICED[steps::current()][index].fetch_add(1, Ordering::Relaxed);
    if index == 0 {
        // SAFETY: AppKit gives a notification, whose object is the window.
        let state = unsafe { ask_u64(ask(notification, sel(c"object")), sel(c"occlusionState")) };
        steps::set_visible(state & OCCLUSION_STATE_VISIBLE != 0);
    }
}

/// The window only closes once nothing draws into it any more, so this says no and has the other threads end.
extern "C" fn on_close(_delegate: Id, _message: Sel, _window: Id) -> bool {
    IS_CLOSING.store(true, Ordering::Release);
    false
}

fn make_delegate() -> Id {
    // SAFETY: the types are those of `runtime.h`, and the methods have the types that the texts say.
    unsafe {
        let own = objc_allocateClassPair(class(c"NSObject"), c"MacProbeDelegate".as_ptr(), 0);
        assert!(own != ptr::null_mut(), "the class is there already");
        for notice in NOTICES {
            assert!(
                add_notice(own, sel(notice), on_notice, c"v@:@".as_ptr()),
                "{notice:?}"
            );
        }
        assert!(
            add_question(own, sel(c"windowShouldClose:"), on_close, c"B@:@".as_ptr()),
            "windowShouldClose:"
        );
        objc_registerClassPair(own);
        ask(own, sel(c"new"))
    }
}

// ---- Requests, which other threads send to the first one as events

#[derive(Clone, Copy, Debug, PartialEq)]
enum Request {
    Place,
    Move,
    Minimize,
    Restore,
    Cover,
    Uncover,
    ToggleFullScreen,
    Rest,
    Close,
}

const REQUESTS: [Request; 9] = [
    Request::Place,
    Request::Move,
    Request::Minimize,
    Request::Restore,
    Request::Cover,
    Request::Uncover,
    Request::ToggleFullScreen,
    Request::Rest,
    Request::Close,
];

/// The window and what covers it.
struct Windows {
    main: Id,
    cover: Id,
}

impl Windows {
    /// Does what a thread has asked for.
    fn answer(&self, request: Request, value: i64) {
        let Windows { main, cover } = *self;
        // SAFETY: both are windows, and this is the first thread.
        unsafe {
            match request {
                Request::Place => {
                    let frame = ask_with_rect(main, sel(c"frameRectForContentRect:"), PLACE);
                    tell_rect_and_bool(main, sel(c"setFrame:display:"), frame, true);
                }
                Request::Move => {
                    let origin = Point {
                        x: PLACE.x + value as f64,
                        y: PLACE.y + value as f64 / 2.0,
                    };
                    tell_point(main, sel(c"setFrameOrigin:"), origin);
                }
                Request::Minimize => tell_id(main, sel(c"miniaturize:"), ptr::null_mut()),
                Request::Restore => tell_id(main, sel(c"deminiaturize:"), ptr::null_mut()),
                Request::Cover => {
                    let Rect {
                        x,
                        y,
                        width,
                        height,
                    } = ask_rect(main, sel(c"frame"));
                    let around = Rect {
                        x: x - 20.0,
                        y: y - 20.0,
                        width: width + 40.0,
                        height: height + 40.0,
                    };
                    tell_rect_and_bool(cover, sel(c"setFrame:display:"), around, true);
                    tell(cover, sel(c"orderFrontRegardless"));
                }
                Request::Uncover => tell_id(cover, sel(c"orderOut:"), ptr::null_mut()),
                Request::ToggleFullScreen => {
                    tell_u64(
                        main,
                        sel(c"setCollectionBehavior:"),
                        COLLECTION_FULL_SCREEN_PRIMARY,
                    );
                    tell_id(main, sel(c"toggleFullScreen:"), ptr::null_mut());
                }
                // It takes little room, since this is the longest step.
                Request::Rest => {
                    tell_u64(main, sel(c"setCollectionBehavior:"), COLLECTION_EVERYWHERE);
                    let corner = Rect {
                        x: 20.0,
                        y: 20.0,
                        width: 240.0,
                        height: 160.0,
                    };
                    tell_rect_and_bool(main, sel(c"setFrame:display:"), corner, true);
                }
                Request::Close => tell_id(main, sel(c"performClose:"), ptr::null_mut()),
            }
        }
    }
}

/// Sends events to the first thread, as from a person who uses the window.
#[derive(Clone, Copy)]
struct Person {
    application: Id,
    /// The number that the window server knows the window by
    window: i64,
    /// The height that the window has at first, with its title
    height: f64,
}

// SAFETY: any thread may post an event to the application, and that is all that this does with it.
unsafe impl Send for Person {}

impl Person {
    fn post(&self, make: impl FnOnce(Id) -> Id) {
        let pool = Pool::new();
        let event = make(class(c"NSEvent"));
        // SAFETY: any thread may post an event, and the application keeps it.
        unsafe { tell_id_and_bool(self.application, sel(c"postEvent:atStart:"), event, false) };
        drop(pool);
    }

    fn request(&self, request: Request) {
        self.request_with(request, 0);
    }

    fn request_with(&self, request: Request, value: i64) {
        let number = REQUESTS
            .iter()
            .position(|own| *own == request)
            .expect("a request") as i64;
        let (nowhere, no_context) = (Point { x: 0.0, y: 0.0 }, ptr::null_mut());
        let message = sel(c"otherEventWithType:location:modifierFlags:timestamp:windowNumber:context:subtype:data1:data2:");
        // SAFETY: the types are those of this method.
        self.post(|events| unsafe {
            make_own_event(
                events,
                message,
                EVENT_APPLICATION_DEFINED,
                nowhere,
                0,
                clock_seconds(),
                0,
                no_context,
                0,
                number,
                value,
            )
        });
    }

    /// Does something with the mouse at a point of the window.
    fn mouse(&self, kind: u64, at: Point) {
        let pressure = if kind == EVENT_LEFT_MOUSE_UP {
            0.0
        } else {
            1.0
        };
        let message = sel(c"mouseEventWithType:location:modifierFlags:timestamp:windowNumber:context:eventNumber:clickCount:pressure:");
        // SAFETY: the types are those of this method.
        self.post(|events| unsafe {
            make_mouse_event(
                events,
                message,
                kind,
                at,
                0,
                clock_seconds(),
                self.window,
                ptr::null_mut(),
                0,
                1,
                pressure,
            )
        });
    }

    /// Holds the mouse at a point of the window, and moves it there and back for some seconds. Does something else after each move.
    fn drag(&self, from: Point, by: Point, seconds: u64, also: impl Fn(f64)) {
        self.mouse(EVENT_LEFT_MOUSE_DOWN, from);
        let start = Instant::now();
        while start.elapsed().as_secs() < seconds {
            let part = (start.elapsed().as_secs_f64() * 2.0).sin();
            self.mouse(
                EVENT_LEFT_MOUSE_DRAGGED,
                Point {
                    x: from.x + by.x * part,
                    y: from.y + by.y * part,
                },
            );
            also(part);
            thread::sleep(Duration::from_millis(8));
        }
        self.mouse(EVENT_LEFT_MOUSE_UP, from);
    }

    /// Goes through the steps of a plan.
    fn act(&self, plan: &Plan) {
        let wait = |seconds| thread::sleep(Duration::from_secs(seconds));
        let there_and_back = |there, back, seconds| {
            self.request(there);
            wait(seconds);
            self.request(back);
            // The window server moves the window to its place.
            wait(3);
        };
        for (step, seconds) in plan {
            // The steps before may have moved it.
            self.request(Request::Place);
            wait(1);
            steps::start(step);
            match step.as_str() {
                // At this corner the origin of the window stays where it is, and points are relative to that.
                "resize" => self.drag(
                    Point {
                        x: PLACE.width - 2.0,
                        y: self.height - 2.0,
                    },
                    Point { x: 160.0, y: 120.0 },
                    *seconds,
                    |_| (),
                ),
                // The window server moves a window that is held at its title, and looks at the real mouse for that. So the window is
                // moved here while the title is held.
                "drag" => self.drag(
                    Point {
                        x: PLACE.width / 2.0,
                        y: self.height - 12.0,
                    },
                    Point { x: 0.0, y: 0.0 },
                    *seconds,
                    |part| {
                        self.request_with(Request::Move, (part * 150.0) as i64);
                    },
                ),
                "minimize" => there_and_back(Request::Minimize, Request::Restore, *seconds),
                "cover" => there_and_back(Request::Cover, Request::Uncover, *seconds),
                "full-screen" => there_and_back(
                    Request::ToggleFullScreen,
                    Request::ToggleFullScreen,
                    *seconds,
                ),
                "rest" => {
                    self.request(Request::Rest);
                    rest(*seconds);
                }
                _ => rest(*seconds),
            }
        }
        steps::end();
        self.request(Request::Close);
    }
}

/// Waits, and prints now and then how much memory this process has.
fn rest(seconds: u64) {
    for second in 1..=seconds {
        thread::sleep(Duration::from_secs(1));
        if second % 10 == 0 || second == seconds {
            println!(
                "{{\"memory\":{},\"during\":\"{}\",\"second\":{second}}}",
                footprint(),
                steps::name(steps::current())
            );
        }
    }
}

// ---- The window

/// Makes a window that stays when it is closed.
///
/// # Safety
///
/// Only the first thread may call this.
unsafe fn new_window(content: Rect, style: u64) -> Id {
    // SAFETY: the types are those of these methods, and the caller is on the first thread.
    unsafe {
        let window = ask(class(c"NSWindow"), sel(c"alloc"));
        let window = make_window(
            window,
            sel(c"initWithContentRect:styleMask:backing:defer:"),
            content,
            style,
            BACKING_STORE_BUFFERED,
            false,
        );
        tell_bool(window, sel(c"setReleasedWhenClosed:"), false);
        window
    }
}

/// Shows a window for the steps of a plan, with a thread that draws and one that plays a sound. Gives whether all went well.
pub fn run(plan: Plan) -> bool {
    let pool = Pool::new();
    // SAFETY: each message goes to an object that has it, with the types that the headers of the SDK give it, on the first thread.
    let (application, windows, surface) = unsafe {
        let application = ask(class(c"NSApplication"), sel(c"sharedApplication"));
        tell_i64(
            application,
            sel(c"setActivationPolicy:"),
            ACTIVATION_POLICY_ACCESSORY,
        );
        tell(application, sel(c"finishLaunching"));

        let device = MTLCreateSystemDefaultDevice();
        assert!(device != ptr::null_mut(), "there is no device");
        let main = new_window(PLACE, STYLE);
        tell_id(main, sel(c"setTitle:"), string("Mac Probe"));
        tell_id(main, sel(c"setDelegate:"), make_delegate());

        let layer = ask(class(c"CAMetalLayer"), sel(c"new"));
        tell_id(layer, sel(c"setDevice:"), device);
        tell_u64(layer, sel(c"setPixelFormat:"), PIXEL_FORMAT_BGRA8_UNORM);
        tell_bool(layer, sel(c"setFramebufferOnly:"), true);
        // What is drawn may be larger than the layer. The rest of it isn't shown.
        tell_id(layer, sel(c"setContentsGravity:"), string("topLeft"));
        tell_f64(
            layer,
            sel(c"setContentsScale:"),
            ask_f64(main, sel(c"backingScaleFactor")),
        );
        let view = ask(main, sel(c"contentView"));
        tell_id(view, sel(c"setLayer:"), layer);
        tell_bool(view, sel(c"setWantsLayer:"), true);

        let cover = new_window(PLACE, BORDERLESS);
        tell_id(
            cover,
            sel(c"setBackgroundColor:"),
            ask(class(c"NSColor"), sel(c"darkGrayColor")),
        );
        // The window stays above those of whoever works on this computer meanwhile, since only what can be seen is measured.
        for (window, level) in [
            (main, FLOATING_WINDOW_LEVEL),
            (cover, FLOATING_WINDOW_LEVEL + 1),
        ] {
            tell_i64(window, sel(c"setLevel:"), level);
            tell_u64(
                window,
                sel(c"setCollectionBehavior:"),
                COLLECTION_EVERYWHERE,
            );
        }

        let period = ask_f64(ask(main, sel(c"screen")), sel(c"minimumRefreshInterval"));
        // The keyboard stays with whoever has it.
        tell(main, sel(c"orderFrontRegardless"));
        (
            application,
            Windows { main, cover },
            Surface {
                device,
                layer,
                period,
            },
        )
    };
    // SAFETY: it is a window, on the first thread.
    let (window, frame) = unsafe {
        (
            ask_i64(windows.main, sel(c"windowNumber")),
            ask_rect(windows.main, sel(c"frame")),
        )
    };
    let person = Person {
        application,
        window,
        height: frame.height,
    };
    let drawer = thread::Builder::new()
        .name("drawer".into())
        .stack_size(8 << 20);
    let drawer = drawer
        .spawn(move || {
            let is_drawn = frames::draw(surface);
            // If it has ended too early, nobody has to wait for the other steps.
            person.request(Request::Close);
            is_drawn
        })
        .expect("a thread");
    let speaker = thread::spawn(move || {
        let is_heard = sound::play_until_closing();
        person.request(Request::Close);
        is_heard
    });
    let person = thread::spawn(move || person.act(&plan));
    drop(pool);

    pump(application, &windows);

    let is_drawn = drawer.join().expect("a panic ends the program");
    let is_heard = speaker.join().expect("a panic ends the program");
    // If somebody has closed the window, not all steps were done.
    let is_whole = steps::have_ended();
    if is_whole {
        person.join().expect("a panic ends the program");
    }
    // SAFETY: the thread that drew has ended, so nobody uses the layer any more.
    unsafe {
        tell_id(windows.main, sel(c"setDelegate:"), ptr::null_mut());
        tell(windows.main, sel(c"close"));
    }
    for (step, noticed) in NOTICED.iter().enumerate() {
        for (name, count) in NOTICES.iter().zip(noticed) {
            let count = count.load(Ordering::Relaxed);
            if count > 0 {
                println!(
                    "{{\"notice\":{name:?},\"during\":\"{}\",\"count\":{count}}}",
                    steps::name(step)
                );
            }
        }
    }
    is_drawn && is_heard && is_whole
}

/// Takes events and passes them on until the window is about to close.
fn pump(application: Id, windows: &Windows) {
    // SAFETY: each message goes to an object that has it, on the first thread. `until` and `mode` have owners of their own.
    unsafe {
        let pool = Pool::new();
        let until = ask(ask(class(c"NSDate"), sel(c"distantFuture")), sel(c"retain"));
        // It is an address in the library, and the string is there.
        let mode = symbol(c"NSDefaultRunLoopMode").cast::<Id>().read();
        drop(pool);
        while !IS_CLOSING.load(Ordering::Acquire) {
            let pool = Pool::new();
            let event = next_event(
                application,
                sel(c"nextEventMatchingMask:untilDate:inMode:dequeue:"),
                EVENT_MASK_ANY,
                until,
                mode,
                true,
            );
            if ask_u64(event, sel(c"type")) == EVENT_APPLICATION_DEFINED {
                let number = usize::try_from(ask_i64(event, sel(c"data1"))).ok();
                if let Some(request) = number.and_then(|number| REQUESTS.get(number)) {
                    windows.answer(*request, ask_i64(event, sel(c"data2")));
                }
            } else {
                tell_id(application, sel(c"sendEvent:"), event);
            }
            drop(pool);
        }
        tell(until, sel(c"release"));
    }
}

// ---- What the tools have to notice

/// Does something wrong that one of the tools which watch the program has to notice. Gives whether there is such a thing.
pub fn misuse(what: &str) -> bool {
    match what {
        "thread" => use_window_on_another_thread(),
        "metal" => make_empty_buffer(),
        _ => return false,
    }
    true
}

/// A window that another thread may have, though it may do nothing with it.
struct Misused(Id);

// SAFETY: there is none. AppKit allows its use on the first thread only, and the checker has to say so.
unsafe impl Send for Misused {}

impl Misused {
    fn rename(&self) {
        let pool = Pool::new();
        // SAFETY: as above.
        unsafe { tell_id(self.0, sel(c"setTitle:"), string("wrong")) };
        drop(pool);
    }
}

fn use_window_on_another_thread() {
    let pool = Pool::new();
    // SAFETY: this is the first thread. The window isn't shown.
    let window = unsafe {
        ask(class(c"NSApplication"), sel(c"sharedApplication"));
        Misused(new_window(PLACE, STYLE))
    };
    let other = thread::spawn(move || window.rename());
    other.join().expect("the checker lets the program go on");
    drop(pool);
}

fn make_empty_buffer() {
    let pool = Pool::new();
    // SAFETY: the types are those of the headers. Without validation, the device just gives no buffer of this length.
    unsafe {
        let buffer = make_buffer(
            MTLCreateSystemDefaultDevice(),
            sel(c"newBufferWithLength:options:"),
            0,
            0,
        );
        println!(
            "{}",
            if buffer == ptr::null_mut() {
                "no buffer"
            } else {
                "a buffer"
            }
        );
    }
    drop(pool);
}
