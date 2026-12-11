# Vinny

A client mod for **Discord Phoenix** (Discord's native Rust client), written **100% in Rust**. For now it runs on **Sunbird**: Vinny compiles to one Sunbird WebAssembly plugin (`dist/vinny.wasm`), and each Vinny plugin gets its own switch in Vinny's settings.

> Client mods break Discord's Terms of Service. Phoenix is staff-only and unreleased. Use at your own risk.

## Setup
Homebrew's Rust has no wasm32 standard library, so the build uses rustup's toolchain:
```sh
brew install rustup
rustup toolchain install stable --target wasm32-unknown-unknown   # rust-toolchain.toml pins this
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"                  # xtask also finds it on its own
```

## Develop
```sh
cargo xtask test      # native unit tests, then build + check the component
cargo xtask build     # dist/vinny.wasm
cargo xtask install   # copy into Sunbird's plugins folder
```
Then in Discord: Sunbird menu → **Reload All Plugins**. Logs appear in Sunbird DevTools (Cmd+Shift+X).

## Layout
- `wit/sunbird.wit`: Sunbird's plugin interface (`sunbird:plugin@0.1.0`), recovered by merging the WIT embedded in all 70 of Sunbird's published plugins
- `wit/vinny.wit`: the subset Vinny imports and exports
- `crates/vinny/src/core.rs`: plugin runtime behind a `Host` trait (tested natively)
- `crates/vinny/src/sunbird.rs`: binds the runtime to Sunbird (wasm only)
- `crates/vinny/src/plugins/`: built-in plugins; register new ones in `mod.rs`
- `crates/xtask/`: build, componentize, embed the `sunbird:manifest`, check, install
- `vinny/`: Obsidian vault with design notes (start at `Home.md`)

## Writing a plugin
```rust
use crate::core::{Ctx, Decoration, Plugin, Slot};

pub struct Example;
impl Plugin for Example {
    fn name(&self) -> &'static str { "Example" }
    fn description(&self) -> &'static str { "..." }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.decorate(0, Slot::AuthorName, 0) // removed automatically on stop
    }
    fn render(&self, _tag: u16, user: u64, _now_ms: u64) -> Option<Decoration> {
        Some(Decoration { text: format!("#{}", user % 100), color: None })
    }
}
```
