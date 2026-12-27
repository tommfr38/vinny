# FakeNitro "Hold on!" dialogs

Stable 2.0.101652. Built 2026-12-18 ([[Log/2026-12-18]]). Code: `crates/loader/src/question.rs`, with `send_hook.rs`, `edit_hook.rs`, `sticker_send.rs`, and `Verdict::Ask` in `crates/vinny/src/core.rs`. [V] = seen in Vencord's source or on screen, [G] = a guess.

## What Vencord does (fakeNitro.tsx, ConfirmModal.tsx)

Both are Vencord's own `ConfirmModal`. **It always has two buttons**: Cancel (`cancelText ?? CANCEL`, secondary) and the confirm button (`variant` defaults to `critical`, shown as `critical-primary`, red). A `checkboxProps` adds Discord's `ModalCheckbox` ("Don't show again", `MODAL_DONT_SHOW_AGAIN`) to the action bar. [V]

1. **Embed** (send listener fn:923-927, edit listener fn:956-960): `hasBypass && !disableEmbedPermissionCheck && !hasEmbedPerms(channel)`.
   - Title "Hold on!". Subtitle "You are trying to send/edit a message that contains a FakeNitro emoji or sticker, however you do not have permissions to embed links in the current channel. Are you sure you want to send this message? Your FakeNitro items will appear as a link only.".
   - Buttons "Cancel" and "Send Anyway" (red). The checkbox is bound to `disableEmbedPermissionCheck`: ticking it saves at once, even if you then cancel.
   - Send Anyway sends. Any other close sends nothing; the box keeps its text, and an edit stays open.
2. **Attach** (APNG branch, fn:846-864): an animated sticker and `!hasAttachmentPerms(channel)`.
   - Title "Hold on!", confirm "OK", `variant="primary"`, so **Cancel and OK**. The earlier research notes said "OK only, no cancel button": that was wrong.
   - Body: "You cannot send this message because it contains an animated FakeNitro sticker, and you do not have permissions to attach files in the current channel. Please remove the sticker to proceed."
   - The send is always cancelled, whichever button.
3. Neither shows in a DM or group DM: both permissions are true there.

## How Vinny does it

**Plugins.** A plugin answers `Verdict::Ask(Question)` (title, subtitle or body, the two button texts, red or not, the setting behind "Don't show again", and whether the confirm button sends). FakeNitro's two questions are Vencord's texts (`EMBED_QUESTION`, `ATTACH_QUESTION`). After "Send Anyway" the plugins see the message again with `Clock::confirmed = Some("FakeNitro")`, and FakeNitro skips only the embed question then. `disableEmbedPermissionCheck` is a live setting (`Plugin::live_option`): ticking the box saves it with no restart.

**Where it is drawn.** The window's root view draw `+0x5bdcec0(state, cx, window) -> AnyElement` (x8), from `+0x5b13414`, is wrapped. With a question open in that window, Vinny draws the root's element in a full-window box with the dialog over it (Discord's own buttons from `ui.rs`, Vinny's card). The root draws only when told to:
- **Outside a draw** (opening the dialog from the send hook, a press): gpui's notify `+0xa0eb220(app, id lo, id hi)` of the root entity (its id is `[cx+8]` in the root's draw).
- **During the root's own draw** (each fade frame): `+0x97dd668(window, app)`, gpui's `request_animation_frame`. **It may only be called during a draw.** It calls `current_view()` (`+0xa106984`), which unwraps the view being drawn and panics outside a draw (`gpui-pre/src/window.rs:6150:52`, `Option::unwrap()` on `None`; the panic location's data is at `0x118dc9078`, loaded by 13 functions). The first build called it from the send hook: Discord's crash screen, pid 41876. [V]

**Resend ("Send Anyway").** It works the way Discord's own pane-action runner does (`+0x54bd444`):
1. `READ +0xa0d0398(app+0x28, id lo, id hi) -> (data, vtable)` must give the same pane, and `[pane+8]` must still be the channel; else nothing is sent.
2. `UPDATE +0xa0e9fdc(app, &entity, type name, len, &mut closure, vtable)` leases the pane (`+0x9fe35b0`, which calls `call_mut` at vtable+0x20 with (closure, data, vtable, app)).
3. Vinny's closure builds the pane's Context `[app, entity 4 words]` and calls SUBMIT `+0x52038dc(pane, 1, window, cx)` (send) or SAVE `+0x5236a48(pane, window, cx)` (edit).

The pane's entity is read from `cx+8..+40` of the hook that asked. For an edit, SAVE itself is wrapped (`edit_hook.rs`): it notes (pane, window, cx) while it runs, so the edit's prepare hook (which has no pane) can ask.

**A sticker sent at once.** Vencord never put such a sticker in the box (Discord sent it from the picker). Vinny stages it and does Enter, so a close that doesn't send takes it off again: Discord's remove `+0x5064444`, called in the same kind of pane update, because the store lookup `+0x5299ecc(cx)` reads the Context's entity id and panics if it is missing. An animated sticker where you may not attach files is no longer made into a GIF first: `sticker_facts::Picked` now carries Attach Files, so it goes at once and the attach question shows at once, as in Vencord. [V]

**Guards** `(start, end, FNV)`, all checked before the root hook goes in (else no questions, logged):
- ROOT `(0x5bdcec0, 0x5bdd034, 0x8f61cafc4c188c82)`;
- READ `(0xa0d0398, 0xa0d05d4, 0xbfe667ebca83e639)`;
- UPDATE `(0xa0e9fdc, 0xa0ea1f0, 0xc1aafc722a3dc142)`;
- LEASE `(0x9fe35b0, 0x9fe36bc, 0x9608865b72e7e835)`;
- NOTIFY `(0xa0eb220, 0xa0ebb04, 0x9d11e27373acea45)`;
- NEXT_FRAME `(0x97dd668, 0x97dd700, 0xd3189a623f6df19e)`;
- SUBMIT `(0x52038dc, 0x5204104, 0xaa00fff289686ace)`;
- SAVE `(0x5236a48, 0x52372b8, 0x05a24a92c6cdb106)`.

If a question can't be shown (wrong build, the UI builders differ, the root hasn't drawn), the message is held as before and logged.

**Research switch** (never in a plain launch): `VINNY_RESEARCH_DENY=embed,attach` makes Discord's answer "no" for Embed Links and/or Attach Files everywhere, DMs too (`emoji_facts::Where::may`). Used because none of the places allowed for testing lacks either permission, and changing a channel's permissions needs the owner's yes.

## Seen on screen (alt account, group "test group")

| pid | run | seen |
|---|---|---|
| 41876 | first build, FakeNitro only, `DENY=embed` | crash screen on Enter (the next-frame call above); fixed |
| 42524 | fixed build, FakeNitro only, `DENY=embed` | send: dialog drawn; Cancel, ✕, dim area each close, nothing sent, box keeps text and sticker; Send Anyway sends text + sticker link; ticking "Don't show again" saved `disableEmbedPermissionCheck` at once (no restart), Cancel, next Enter sent with no question; unticked from the settings page (saved, no restart). Edit: dialog; Cancel keeps the edit open; Send Anyway saved the edit with the emoji link |
| 42809 | FakeNitro only, `DENY=attach`, `STICKER_APNG=1` | attach dialog (Cancel + OK); OK sends nothing, box keeps text and sticker |
| 43402 | after the at-once fixes, same switches | sticker picked from an empty box: attach dialog at once (no GIF made); OK took the sticker off the box |
| 43473 | FakeNitro only, `DENY=embed` | at once: embed dialog; Cancel took the sticker off; picked again, Send Anyway sent it as a link |
| 43553 | the owner's ten plugins, `DENY=embed` | dialog; Send Anyway sent text + link |
| 43649 | ten plugins, sticker bypass off | padlocked sticker, Discord's upsell, no question |
| 43744 | nine plugins, FakeNitro off | padlocked sticker, Discord's upsell, no question |
| 45672 | **final build**, FakeNitro only, `DENY=embed` | typed send: Cancel, ✕, dim area each keep text and sticker (no take-back); "Don't show again" ticked (saved) and unticked (saved) in the dialog; edit: Cancel keeps it open, Send Anyway saved it; **#test-channel** (server channel): Cancel keeps text and sticker, Send Anyway sent text + link |
| 45887 | **final build**, `DENY=attach`, `STICKER_APNG=1` | typed: attach dialog, Cancel keeps text and sticker |

The at-once runs (43402, 43473) were on the build before two last changes. Those changes: a question asked in another window gives way, and the close rule moved into `closing()` with a unit test. Neither changes what a close does in one window.

The real trigger (a channel without Embed Links or Attach Files) was seen by Claude only through the switch; seen by the owner (said 2026-12-27).

## Differences from Vencord

1. **Look.** The card's colours are fixed (black card, light text, light border), not the theme's. The buttons are Discord's own and follow the theme (the owner's theme draws OK green). The checkbox is drawn by Vinny in Discord's blurple, and sits on its own row above the buttons; Discord's ModalCheckbox sits in the action bar.
2. **Keys.** Escape doesn't close it and Enter doesn't confirm (no key listener). Keys still go to the chat box behind it: no focus trap. Enter in the box while it is open asks nothing new.
3. **Presses.** The ✕, the dim area and the checkbox act on mouse-down; the two buttons act on click, as Discord's do.
4. **At once.** While the dialog is open, a sticker picked from an empty box shows above the box behind it (Vinny staged it). It is taken off when the dialog closes without sending.
5. **Animation.** Vinny's fade (180 ms in, 120 ms out, rising 24 px), not Discord's modal animation.
6. **One at a time.** A second question while one is open in the same window is ignored (the message is held, nothing sent); one open in another window gives way.
7. **What is sent.** Send Anyway runs Discord's own submit or save at that moment, so it sends what the box (or the edit) holds then. Keys still reach the box while the dialog is open. Vencord sends the message as it was when Enter was pressed. If the edit was closed meanwhile, the save does nothing: SAVE checks for an open edit (`[pane+0x1840]+0x1ad0`) and returns, no panic.

## Seen while testing, not from this work

With the owner's other plugins on, the first click on the sticker button after a launch highlights it but opens no picker; the second click opens it (pids 43553, 43649, 43744; not with FakeNitro alone). **It isn't from this work.** The last commit before it (`3bc5e66`, no root hook) was built in a separate worktree and installed. It missed the first click the same way on two launches with the ten plugins (pids 45316, 45365). Not looked into yet.
