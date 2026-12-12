//! vinny-hook: how Vinny gets into Discord Phoenix on its own.
//!
//! - [`macho`]: reads Phoenix's Mach-O binary (sections, function starts).
//! - [`locate`]: finds functions by the strings they use (ADRP+ADD references),
//!   which survives stripped symbols and most rebuilds.
//! - [`inline`]: arm64 inline hooks: the target jumps to Vinny's function, and a
//!   trampoline runs the original.

pub mod arm64;
pub mod macho;
pub mod locate;
pub mod points;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub mod inline;
