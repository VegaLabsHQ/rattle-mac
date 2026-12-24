//! Asks for the target in each way that there is: to pick a file, in an attribute, in what a macro writes, and in a body.

#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(not(target_os = "macos"), path = "other.rs")]
mod system;

macro_rules! choose {
    ($($name:literal if $condition:meta),*) => {
        $(
            #[cfg($condition)]
            const ARCH: &str = $name;
        )*
    };
}

choose!("aarch64" if target_arch = "aarch64", "x86_64" if target_arch = "x86_64");

#[cfg(target_vendor = "apple")]
fn vendor() -> &'static str {
    "apple"
}

#[cfg(not(target_vendor = "apple"))]
fn vendor() -> &'static str {
    "unknown"
}

fn main() {
    let is_mac = cfg!(all(unix, target_os = "macos", not(target_os = "linux")));
    println!("{} {ARCH} {} {is_mac}", system::OS, vendor());
}
