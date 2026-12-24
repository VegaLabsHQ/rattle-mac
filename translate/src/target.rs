//! What the emitted code needs to know about the platform. Every value that depends on it is here.

/// A platform that programs are translated for.
#[derive(Debug)]
pub struct Target {
    /// Our name for it.
    pub name: &'static str,
    /// LLVM's name for it, with the oldest system that a program runs on.
    pub triple: &'static str,
    /// The oldest processor that a program runs on.
    pub processor: &'static str,
    /// The smallest page of memory that the platform may have, which is also the least that the guard below a stack has.
    pub page_size: u64,
    /// The most that a variable can be aligned to. One that asks for more may only get this.
    pub max_variable_align: u64,
    /// The most memory that a program's code and variables may take together, and so the size of the largest static or thread
    /// local.
    pub max_image: u64,
    /// The assembly that waits a moment inside a loop that polls memory.
    pub spin_loop: &'static str,
    /// The intrinsic that looks up 16 bytes in a table of 16, and gives 0 for an index past its end. Without one, each byte is
    /// looked up on its own.
    pub byte_lookup: Option<&'static str>,
    /// How C passes values there.
    pub c_rules: CRules,
}

/// Which rules C has for passing values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CRules {
    /// Those of Apple's ARM64, which `c/form.rs` has.
    AppleArm64,
    /// The standard ones of ARM64, as on Linux and Android. Arguments without names go where the others do, and a small one takes
    /// eight bytes of the stack.
    StandardArm64,
    /// Those of Windows on ARM64. They differ from the standard ones for functions that take any number of arguments.
    WindowsArm64,
    /// Those of System V for x86-64, as on Linux and the PlayStation.
    SystemVX64,
    /// Those of Windows on x86-64.
    WindowsX64,
}

/// Rust's library waits with `isb` too, since most processors take no time for ARM64's `yield`.
const WAIT_ON_ARM64: &str = "isb sy";
const WAIT_ON_X64: &str = "pause";

const LOOKUP_ON_ARM64: &str = "llvm.aarch64.neon.tbl1.v16i8";

/// The pages of Apple's ARM64, which are also the most that its linker aligns a variable to.
const APPLE_PAGE: u64 = 1 << 14;

/// macOS puts a program at the address 4 GiB, or up to 64 MiB after that, and its own libraries at 6 GiB. A program that reaches
/// those ends before its first instruction. Of 30 starts of one with 2,000 MiB 9 did, and none of one with 1,950 MiB.
const APPLE_IMAGE: u64 = (2 << 30) - (64 << 20);

/// Code reaches a variable by its distance, which has to be less.
const LARGEST_IMAGE: u64 = 1 << 32;

/// The pages of x86-64 and of Windows, and the smallest that Linux and Android can have on ARM64.
const SMALL_PAGE: u64 = 1 << 12;

/// macOS on Apple silicon.
pub static AARCH64_MACOS: Target = Target {
    name: "aarch64-macos",
    triple: "arm64-apple-macosx14.4.0",
    processor: "apple-m1",
    page_size: APPLE_PAGE,
    max_variable_align: APPLE_PAGE,
    max_image: APPLE_IMAGE,
    spin_loop: WAIT_ON_ARM64,
    byte_lookup: Some(LOOKUP_ON_ARM64),
    c_rules: CRules::AppleArm64,
};

/// iOS and iPadOS. The processor is the one that clang takes for this version of the system.
pub static AARCH64_IOS: Target = Target {
    name: "aarch64-ios",
    triple: "arm64-apple-ios17.4.0",
    processor: "apple-a7",
    ..AARCH64_MACOS
};

/// The simulator of iOS, which runs on Apple silicon.
pub static AARCH64_IOS_SIMULATOR: Target = Target {
    name: "aarch64-ios-simulator",
    triple: "arm64-apple-ios17.4.0-simulator",
    ..AARCH64_MACOS
};

/// Android.
pub static AARCH64_ANDROID: Target = Target {
    name: "aarch64-android",
    triple: "aarch64-unknown-linux-android",
    processor: "generic",
    page_size: SMALL_PAGE,
    max_variable_align: SMALL_PAGE,
    max_image: LARGEST_IMAGE,
    spin_loop: WAIT_ON_ARM64,
    byte_lookup: Some(LOOKUP_ON_ARM64),
    c_rules: CRules::StandardArm64,
};

/// Windows on ARM64.
pub static AARCH64_WINDOWS: Target = Target {
    name: "aarch64-windows",
    triple: "aarch64-pc-windows-msvc",
    c_rules: CRules::WindowsArm64,
    ..AARCH64_ANDROID
};

/// Linux on x86-64.
pub static X86_64_LINUX: Target = Target {
    name: "x86_64-linux",
    triple: "x86_64-unknown-linux-gnu",
    processor: "x86-64",
    page_size: SMALL_PAGE,
    max_variable_align: SMALL_PAGE,
    max_image: LARGEST_IMAGE,
    spin_loop: WAIT_ON_X64,
    byte_lookup: None,
    c_rules: CRules::SystemVX64,
};

/// Windows on x86-64.
pub static X86_64_WINDOWS: Target = Target {
    name: "x86_64-windows",
    triple: "x86_64-pc-windows-msvc",
    c_rules: CRules::WindowsX64,
    ..X86_64_LINUX
};

/// The PlayStation 5. The processor is the one that clang takes for it.
pub static X86_64_PS5: Target = Target {
    name: "x86_64-ps5",
    triple: "x86_64-sie-ps5",
    processor: "znver2",
    ..X86_64_LINUX
};

/// All platforms. Programs are built and run only for those of Apple. For the others, LLVM makes objects of the modules, which shows
/// that nothing in those is only for Apple's. What else each would take is in `platform/README.md`.
pub static ALL: [&Target; 8] = [
    &AARCH64_MACOS,
    &AARCH64_IOS,
    &AARCH64_IOS_SIMULATOR,
    &AARCH64_ANDROID,
    &AARCH64_WINDOWS,
    &X86_64_LINUX,
    &X86_64_WINDOWS,
    &X86_64_PS5,
];

impl Target {
    /// The platform with this name, if there is one.
    pub fn named(name: &str) -> Option<&'static Target> {
        ALL.into_iter().find(|target| target.name == name)
    }

    /// The attributes of every function that has code.
    ///
    /// A frame larger than the guard below the stack touches each page of itself in turn, so that it
    /// can't step over the guard. The unwind tables and frame pointers are for crash reports.
    pub(crate) fn function_attributes(&self) -> String {
        format!(
            "nounwind uwtable \"frame-pointer\"=\"non-leaf\" \"target-cpu\"=\"{}\" \
             \"probe-stack\"=\"inline-asm\" \"stack-probe-size\"=\"{}\"",
            self.processor, self.page_size
        )
    }
}
