# Handoff: plugins on Vinny's own hooks

Start here for plugin work. Vinny runs on vanilla Phoenix (stable 687742) without Sunbird. See [[Claude Handoff 2026-12-13]] for the latest session. **4 of 58 registered plugins started:** BetterSessions, RelationshipNotifier, SilentTyping, CustomRPC. The rest wait on hooks ([[Vencord Parity]]). Day log: [[Log/2026-12-13]].

## Loop
```sh
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
cargo build -q --release && cargo xtask test && cargo xtask install
pkill -f "Vinny.app/Contents/MacOS/Discord"
"$HOME/Library/Application Support/Vinny/vinny"
```
Log: `~/Library/Application Support/Vinny/loader.log`. Settings: `storage.json`, key `vinny.plugins` = `{enabled, options}`. External edits are picked up live.

A plugin counts as working only once the owner has seen it work in Discord.

## How a plugin reaches Discord
- Core (`crates/vinny`): `Plugin` trait, `Ctx`, options (`Bool`, `Text`, `Multiline`, `Number`, `Select`). `Runtime::set_option` restarts a running plugin.
- Native host (`crates/loader/src/native.rs`): each `Host` call is either on an own hook or fails with "not on Vinny's own hooks yet" (that plugin then shows as "needs hooks").
- Plugins in `LIVE` (SilentTyping, CustomRPC) apply changes at once. Others are saved and wait for a restart ("Restart required!").
- Popup controls by kind: Bool → switch, Text → Discord text box (filled, saved as typed), Select → dropdown, Number → "Not changeable here yet". Big plugins can split their settings into tabs (`tabs_of` in `settings_page.rs`); `@reset` in a tab adds the "Reset everything" row.

## SilentTyping
- Hook: `ops.typing` task, `crates/loader/src/typing.rs`. Swaps the inner future's `poll` for "ready, nothing" before the first poll. Discord ends the task without sending.
- Settings: **Is enabled** (what actually hides typing), **Show the keyboard button**. The plugin's own switch is separate.
- Message bar button: `crates/loader/src/composer.rs`. Keyboard icon, red slash when hiding. Clicking it switches **Is enabled** only, and redraws at once through `App::notify` on the composer view.

## CustomRPC
- `crates/vinny/src/plugins/custom_rpc.rs` builds the activity; `crates/loader/src/rpc.rs` sends it over Discord's own Rich Presence socket (`discord-ipc-N`, own pid), `SET_ACTIVITY` without `application_id` after a handshake with it.
- Needs an Application ID (from discord.com/developers/applications) and an Application Name. Buttons are visible to others only.
- Streaming: Phoenix's check allows `[0, 2, 3, 5]`. `rpc::install` widens it to `[0, 2, 3, 5, 0, 1]` by patching one count (`mov w4, #4` → `#6`), only if the table and the instruction match ([[Decisions]] D20). Discord shows "Streaming" only with a Twitch or YouTube link.
- Timestamps: since Discord opened, time of day (since local midnight), custom start/end in ms, or none.
- No profiles (several presets): the owner doesn't want them (2026-12-13). One status, with Reset all.

## Discord functions used (stable 687742)
| what | offset | notes |
|---|---|---|
| `RichTextState::replace_text_in_range` | `+0x63284c4` | `(state, &Option<Range<usize>> utf-16, text, len, window, &Context)`; from a click only |
| entity downgrade (weak handle) | `+0x6ad8c9c` | `x0 = &Entity`, 4-word weak handle out in x8 |
| text box new | `+0x13a0358` | `(app, window) -> Entity`; the RichTextState handle is at entity data `+0xb0` |
| `StyleRefinement::default` | `+0x6c6a5a0` | size 0x280, no args |
| hover style / group / group-hover | `+0x460` / `+0x3b8` / `+0x3d0` | offsets in Interactivity |
| activity check | the function using "secrets cannot match the party id" | type table found by contents, not offset |

The text-box and style offsets live in the build table (`UiBuild`: `text_replace`, `downgrade`, `style_default`, `hover_style`, `group`, `group_hover`). They are 0 on the Development build, so those features stay off there.

## Gotchas
- `next_frame` from a click aborts Discord. Use `App::notify` on the view instead.
- A text box can only be filled from a click handler (the window and app are the click's own), never while drawing.
- Discord frees boxes with the system `free`, so Vinny's own boxed styles use `malloc`.
- Measure UI bugs with lldb before guessing (`rt_watch.py`-style breakpoint watcher: breakpoints on candidate functions, log the first hit with a backtrace).
- Don't drive the owner's screen while they are using it: clicks land in other windows.

## Notifications
- Send `Effect::Notify { title, body, timeout }` with `Some(Duration::from_secs(5))` for five seconds or `None` to wait for a click. `Effect::Toast` lasts three seconds. Clicking the card or × dismisses a plugin notification.
- BetterSessions honours its existing sticky switch and uses ten seconds when off. RelationshipNotifier offers 5, 10 or 30 seconds and Until dismissed.
- The updater reserves the bottom slot. Only the installed card can restart Discord. Use **Vinny Settings → Updater → Test Notification** for a five-second preview without changing settings.

## Ideas for the next plugins
Hooks that would unblock the most 🔒 plugins: the message row (rendering), context menus, the request layer (HTTP), and rewriting gateway events.
