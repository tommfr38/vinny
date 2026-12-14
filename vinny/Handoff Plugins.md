# Handoff: plugins on Vinny's own hooks

Start here for plugin work. Vinny runs on vanilla Phoenix (stable 687742) without Sunbird. See [[Claude Handoff 2026-12-13]] for the latest session. **5 of 58 registered plugins started:** BetterSessions, RelationshipNotifier, SilentTyping, CustomRPC, GameActivityToggle (owner-verified 2026-12-14). The rest wait on hooks ([[Vencord Parity]]). Day log: [[Log/2026-12-13]].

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
- Plugins in `LIVE` (SilentTyping, CustomRPC, GameActivityToggle) apply changes at once. Others are saved and wait for a restart ("Restart required!").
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

## GameActivityToggle (owner-verified 2026-12-14)
- Controller button left of mute: white while "Share my activity" is on, red and crossed out while off. `crates/loader/src/panel.rs`.
- The account panel is **not** gpui `Div` builders. It is a retained tree of "hosted" boxes (handle + `StyleRefinement`). Vinny hooks the mute/deafen pair builder `+0x41b2774` (kind 0 = mute) and returns a row of [button, Discord's pair].
- Setting: `status.show_current_game` is number `0x16` in Discord's setter `+0x791b410` (same one the activity popout's switch uses). Reader `+0x74f4afc`. Store caught by a probe on `+0x7933b90`. Vinny does not change the online status (the popout does when you're invisible).
- Box functions: new `+0x5b84694`, style `+0x41b4358`, child `+0x41a88ac`, icon `+0x41a8908`, id `+0x41a8828`, click: a box sends an `Rc<dyn Any>` **message** (set with `+0x41b5414(&box, rc, vtable)`, kept at box data `+0x90`). The panel's buttons use the panel's own message type. A clicked message goes through `+0x37932f4(handler, &msg, window, app)`, which casts it to that type and **aborts Discord** if it is anything else. Vinny hooks it and keeps its own message (matched by its `Rc` pointer). `+0x41a8258` (`Rc<dyn Fn>` at `+0x218`) is **not** a click: nothing ran when it was clicked. Hover: `+0x60a7d04(&box)` → box data, then `+0x5f2cfcc(data, &StyleRefinement)` (moved in). **`+0x41a89f4` is not a hover style**: it takes a packed `0xRRGGBBAA` colour and sets the icon colour on hover. Passing it a pointer caused a blue, flickering icon (12-14).
- **Icon numbers were found by drawing them**, not derived: 310 FullscreenExit, 311 GameController, 322-325 the Group icons, 566 a diagonal stroke, 588-590 the Stage icons, 591 Stamp. Neither the name-sorted table at `+0x13cdbec8` nor counting the path strings gives these (counting says Slash 550, drawn it is 566).
- A click writes the setting from the main queue (`dispatch_async_f`), not from inside Discord's click handling.
- The function hashes are the real guard: any other build gets no button and a log line. Offsets live in `panel.rs`, not yet in the build tables.
- Seen in window captures with the screen locked: both looks. The panel repainting on its own after a change was seen in **one** run; later runs logged no redraw, probably because a covered window stops painting. If the icon lags after a click: probe the panel view and `notify_entity`, as `composer::redraw` does.
- The click dispatcher itself was run from a temporary timer (on, then off), since removed.
- Known gap: `mount` always succeeds, so where the hook is refused the plugin shows as available but has no button.
- 12-14: a real click (mouse at the button) toggles both ways and the icon redraws at once. Hover shows the tile without flicker. Tooltips done (see below).
- Tooltip: an invisible layer over the button (`cover`, opacity 0) whose own hover style sets opacity 1; the bubble is a child placed above it. Text in a box: `+0x41a8974(box, &SharedString)`. Discord's own tooltips take a translation key, and the group functions (`+0x41a7c20`, `+0x5f2ce80`) did not make a group hover fire, so they aren't used.
- Settings like SilentTyping: **Is enabled** is Discord's "Share my activity" (the popup switch writes it; the button and changes made elsewhere update the switch, checked as the panel draws). **Show the controller button** hides the button.
- 12-14, owner away, tested with real mouse and keys: tooltip shows only on hover with the right words, popup switches work both ways, hiding works, and the profile popout shows CustomRPC's status with sharing on and hides it with sharing off.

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
