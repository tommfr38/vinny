# Handoff: plugins on Vinny's own hooks

Start here for plugin work. Vinny runs on vanilla Phoenix (stable 687742) without Sunbird. See [[Claude Handoff 2026-12-13]] for the latest session. **6 of 58 registered plugins started:** BetterSessions, RelationshipNotifier, SilentTyping, CustomRPC, GameActivityToggle (owner-verified 2026-12-14), MessageLogger (switched on 2026-12-14, verified through Discord's cache). The rest wait on hooks ([[Vencord Parity]]). Day log: [[Log/2026-12-13]].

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

## MessageLogger and gateway rewriting (2026-12-14)
- Plugin: `crates/vinny/src/plugins/message_logger.rs`, Vencord's keys and defaults (Log Deletes, Log Edits, Log Deleted Attachments, Inline Edits, Ignore Bots on, Ignore Self off, Ignore Users/Channels/Guilds; ephemeral skipped). Popup tabs Logging / People / Places. Not ported yet: **Delete Style** "Red overlay" and **Collapse Deleted**. The text Discord keeps is never changed (the `-#` marker lines and the ANSI block were dropped: owner wants Vencord's look 1:1).
- Only messages that arrived while Vinny ran (MESSAGE_CREATE) can be kept. History loaded by opening a channel isn't. Phoenix caches messages in `~/Library/Application Support/libdiscord/store/<user>/cache.sqlite` (`messages` table, k → binary blob): a possible source for older messages, not decoded.
- **Where Discord parses events**: batch function `+0x76dc878` calls `+0x7929d18` (takes the next event, parses its JSON via `+0x7f50e70`, runs observers), *then* `gateway.apply`. Rewriting JSON at `gateway.apply` does nothing (tested with the alt). Found with `MallocStackLogging=1` + `malloc_history` (who allocated the JSON: the gateway reader `+0x884fb00` after zstd in `+0x8851360`) and an lldb breakpoint watcher (call order).
- **Hook `gateway.parse`** = probe on `+0x7929d18` (`gateway.rs`), the event in **x1**. Hash-guarded with its call site in the batch function. Vinny points the event (and any copy sharing its JSON block) at a new `malloc`'d JSON and **never frees the old one** (a missed copy stays valid). MESSAGE_DELETE → MESSAGE_UPDATE is the same length, so the name is overwritten in place.
- Too late (tested): `+0x7f50e70` (the JSON parse inside `+0x7929d18`). There, rewriting JSON works (edits showed), but a MESSAGE_DELETE renamed to MESSAGE_UPDATE was still applied as a delete: the kind is decided before. At `+0x7f50e70` the event also exists as 3-7 stack copies.
- Verified 2026-12-14 with the owner's alt: edit → history line, delete → message kept. Checked in Discord's own cache (`messages` blob holds both marker lines, by message id).
- Vinny thread: `Work::Rewrite` (sync, 150 ms timeout → unchanged). `Vinny::rewrite_event` runs `on_rewrite`; an event can be replaced or turned into one other event. Dropping or adding events isn't possible yet (logged). Bulk deletes: ids the logger kept are removed from the bulk event, but their "deleted" updates can't be added, so they vanish.
- **Message row hook** (`crates/loader/src/message_row.rs`, 2026-12-14/15): `around` hook (new in `inline.rs`: runs code before and after a function) on the row view's draw `+0x3bdb734` (x0 = row, message id at `+0x88`, x2 = its Context: App, entity id). While a deleted message's row draws, the theme slots Vencord's CSS turns red hold red (`text-default`, `interactive-icon-default`, `text-muted` → `status-danger`; `text-link`, `text-strong` → red-460) and are put back after. Seen on screen by Claude via computer use (owner hasn't checked yet): name and text red, timestamp and "(edited)" unchanged. A delete marks the row's view changed from the main queue (`dispatch_async_f` → `notify_entity`), so it turned red at once (mouse off the window) in 3 of 3 rewritten deletes since that change; before it, a row only turned red when redrawn. Deleted IDs (IDs only) go to `deleted-messages.json`: **untested**, because after every restart Discord refetched the DM and the deleted messages were gone (as in Vencord after a reload). `text-muted` is not turned red (Vencord does): in Phoenix the day divider is drawn inside the first row of a day with it.
- **Deletes sometimes go by unchanged** (3 of 7 tonight; the message then vanishes as normal). Not the copy guard and not the 150 ms timeout (both log now, neither fired). Plain-mode log lines added for the remaining paths ("its first copy says …", "no plugin kept that message"); the next miss will say which.
- **Not done: edit history lines.** Vinny knows the old versions (`Look::edits`) but draws nothing (Inline Edits on = no visible change yet). Vencord draws them between the name and the text. Tried (stable 687742): wrapping the row's result (`+0x3d41328`, x8) → above the whole row at its left edge; its children pushed by `+0x684d5f8` (from `+0x3d42734`) and `+0x684da60` (from `+0x3d42784`) → above / below the whole row; `+0x3d1e188` (wraps 39 KB `+0x3d13d60`) → inside the gutter's hover timestamp, only on rows without a name. The "(edited)" functions found (`+0x3c3238c`, `+0x3d43188`) build accessibility text, not what is drawn.
- **Box map** (`VINNY_ROW_MAP=1`, research, off by default): probes Div→AnyElement `+0x6b78320`; while a row with earlier versions draws, the k-th box gets the k-th border colour and the log says where it was finished. Result: only 4 boxes per row draw: the day-divider pill (`+0x684c070`), the row box (`+0x3d42798`), the row body (`+0x3c2e3f8`), the row view (`+0x3bdbae8`). **Name and text are not built inside the row's draw**: they come from something laid out later (a view or lazy element). Next: run the map without the row gate for one frame to find who builds the box around the text, then find the message id there (`snow.py`).
- **Not done: "Clear Message History" / "Clear Message Log"** (message, DM, group, server, channel menus). Needs context-menu hooks (none yet) and a way to make Discord drop a message: adding a real MESSAGE_DELETE to a gateway batch (only replacing one event in place works now).
- Research switches (launcher passes them through): `VINNY_GATEWAY_LOG=1` (each parse decision, and "a rewritten X reached Discord" at apply; names only), `VINNY_SCAN_ADDR=<offset>` (where events sit in a function's arguments), `MallocStackLogging=1`. Tool: `vinny-locate <bin> --at <offsets>` maps return addresses to functions.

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
