//! Vinny: a client mod for Discord Phoenix. Runs natively inside `vinny-loader`
//! on Vinny's own hooks.
//!
//! - `core`: plugin runtime, host-independent and unit-tested natively
//! - `plugins`: built-in plugins
//! - `menu`, `themes`: the Vinny menu and theme settings (pure)

pub mod core;
pub mod css;
pub mod drive;
pub mod drive_queue;
pub mod menu;
pub mod plugins;
pub mod textmate;
pub mod themes;
pub mod util;


pub const VERSION: &str = env!("CARGO_PKG_VERSION");
