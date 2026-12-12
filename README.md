# Vinny

A client mod for **Discord Phoenix** (Discord's native Rust client), written **100% in Rust**. It gets into Phoenix with **its own launcher, loader and hook engine**; no Sunbird needed.

- **Its own menu**: a Vinny page (Sunbird settings → *Open Vinny*, or **Ctrl+Alt+V**) with Plugins (search, categories, per-plugin settings), Themes (theme files, QuickCSS, online themes) and About. No donation page.
- **57 plugins**, 56 of them ports of Vencord's: AccountAge, AlwaysExpandRoles, AnonymiseFileNames, BetterSessions, BiggerStreamPreview, BlurNSFW, CallTimer, ClearURLs, CopyEmojiMarkdown, CopyUserURLs, Dearrow, DisableCallIdle, FakeNitro, ForceOwnerCrown, FriendInvites, GameActivityToggle, GifPaste, GifProviderSwitcher, MemberCount, MessageClickActions, MessageLatency, MessageLogger, MoreQuickReactions, MutualGroupDMs, NewGuildSettings, NoBlockedMessages, NoF1, NoPendingCount, NoProfileThemes, NoReplyMention, NotificationVolume, PermissionsViewer, PlatformIndicators, QuickMention, ReadAllNotificationsButton, RelationshipNotifier, ReplaceGoogleSearch, ReverseImageSearch, SendTimestamps, ServerInfo, ServerListIndicators, ShikiCodeblocks, ShowConnections, ShowMeYourName, ShowTimeoutDuration, SilentMessageToggle, SilentTyping, SpotifyShareCommands, TextReplace, Translate, TypingIndicator, Unindent, UnsuppressEmbeds, UserMessagesPronouns, ValidUser, ViewIcons, ViewRaw. Progress on all 168 of Vencord's plugins is tracked in `vinny/Vencord Parity.md`.
- **Your branding**: `icons/` are the sources; `cargo xtask icons` removes the black background and writes `icons/out/` plus the small copies embedded in the plugin.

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
cargo xtask test      # core/plugin tests, hook engine tests, native core check
cargo xtask install   # the loader and the `vinny` launcher → ~/Library/Application Support/Vinny
```
Start Discord with Vinny: `~/Library/Application Support/Vinny/vinny`. Plugins: `vinny plugins`, `vinny enable <name>`, `vinny disable <name>`. Only plugins whose hooks Vinny has built itself can run (3 so far); the rest wait for step 4.

Start command details: (`--rebuild` after a Discord update, `--probe` to count calls at Vinny's hook points). Logs: `~/Library/Application Support/Vinny/loader.log`.

Vinny is **not** a Sunbird plugin: it gets into Phoenix with its own loader and hooks (`crates/launcher`, `crates/loader`, `crates/hook`). Its features are being moved onto those hooks one at a time; see `vinny/Roadmap.md`.

## Layout
- `wit/sunbird.wit`: Sunbird's plugin interface (`sunbird:plugin@0.1.0`), recovered by merging the WIT embedded in all 70 of Sunbird's published plugins
- `wit/vinny.wit`: the subset Vinny imports and exports
- `crates/vinny/src/core.rs`: plugin runtime behind a `Host` trait (tested natively)
- `crates/vinny/src/sunbird.rs`: binds the runtime to Sunbird (wasm only)
- `crates/vinny/src/plugins/`: built-in plugins; register new ones in `mod.rs`
- `crates/vinny/src/menu.rs`, `themes.rs`: the Vinny menu and theme settings (pure, tested)
- `crates/xtask/`: build, componentize, embed the `sunbird:manifest`, check, install, icons
- `crates/harness/`: runs `dist/vinny.wasm` in wasmtime behind a fake Sunbird and clicks through it
- `vinny/`: Obsidian vault with design notes (start at `Home.md`)

## Writing a plugin
```rust
use crate::core::{Config, Ctx, Decoration, Plugin, Slot};

pub struct Example;
impl Plugin for Example {
    fn name(&self) -> &'static str { "Example" }
    fn description(&self) -> &'static str { "..." }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        ctx.decorate(0, Slot::AuthorName, 0) // removed automatically on stop
    }
    fn render(&self, _tag: u16, user: u64, _now_ms: u64, _cfg: &Config) -> Option<Decoration> {
        Some(Decoration { text: format!("#{}", user % 100), color: None })
    }
}
```

Hooks a plugin can use through `Ctx`: `decorate`, `hook_send`, `intercept`, `command` (with async Discord requests via `Outcome::Request`; menu and message actions can do the same with `Effect::Request`), `menu_action`, `message_action`, `double_tap`, `subscribe` (gateway events), `tweak`. Settings come from `options()` and show up in the Vinny menu automatically. Everything a plugin registers is released when it's turned off.
