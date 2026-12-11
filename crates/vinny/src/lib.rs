//! Vinny: a client mod for Discord Phoenix, built as one Sunbird WebAssembly plugin.
//!
//! - `core`: plugin runtime, host-independent and unit-tested natively
//! - `plugins`: built-in plugins
//! - `menu`, `themes`: the Vinny menu and theme settings (pure)
//! - `sunbird` (wasm only): binds `core` to Sunbird's `sunbird:plugin` interface

pub mod core;
pub mod menu;
pub mod plugins;
pub mod themes;
pub mod util;

#[cfg(target_arch = "wasm32")]
mod sunbird;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
