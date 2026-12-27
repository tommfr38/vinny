# MessageClickActions on Vinny's own hooks (plan, 2026-12-24)

Owner: double click your own message = edit; someone else's (bots too) = reply; hold Backspace and click a message you own or may delete = delete. It is Vencord's **messageClickActions** (`src/plugins/messageClickActions/index.ts`, read 2026-12-24).

## What Vencord does, exactly
- One handler on a click on a message. `event.detail` = click count (a third click still counts as >= 2).
- **Backspace** is held from its keydown to its keyup, wherever the keyboard is; losing window focus ends it.
- **Not held:** needs 2 clicks. With `requireModifier` also Ctrl or Shift. In a server you need Send Messages. A delete MessageLogger kept: nothing.
  - Yours: if `enableDoubleClickToEdit`, not already being edited and state SENT: start editing.
  - Others: if `enableDoubleClickToReply`, the type can be replied to and it isn't ephemeral: reply. Mention on, or off with Shift held (not when `requireModifier` is on). The mention toggle shows only in servers.
- **Held** and `enableDeleteOnClick`: one click deletes, with **no confirm**, if it is yours, or you have Manage Messages there, or you ran the user app that made it. A delete MessageLogger kept is dropped for good instead.
- Settings: `enableDeleteOnClick`, `enableDoubleClickToEdit`, `enableDoubleClickToReply` (all on), `requireModifier` (off).

## Interface (in core.rs of the main repo since 2026-12-24)
`MessageClicks {delete, edit, reply, modifier}` (the plugin's switches), `ClickedMessage`, `MessageClick`, `ClickAction {Edit, Reply {mention}, Delete, Forget}` and `MessageClicks::decide(&self, &MessageClick) -> Option<ClickAction>`, a pure function: the click hook decides on the spot, no other thread is asked. `native.rs` calls `crate::message_click::set(Option<MessageClicks>)` when the plugin starts, stops or a switch changes (None = no plugin wants clicks: no cost, Discord untouched).

A fact that can't be read counts as "no". Where "no" would allow more (`editing`, `deleted`, `guild` being None), there is no `ClickedMessage`, and nothing happens.

## Streams
| Who | Owns | What |
|---|---|---|
| agent **actions** | new `crates/loader/src/message_actions.rs`, `Research/Message Click Actions - Actions.md` | Start an edit, a reply (mention on or off) and a delete without a confirm, through Discord's own code; read the facts of `ClickedMessage` |
| agent **clicks** | new `crates/loader/src/message_click.rs`, `Research/Message Click Actions - Clicks.md` | Which message a click was on, click count, Ctrl/Shift, Backspace held; when to swallow the click |
| main session | `core.rs`, the plugin, `native.rs`, `lib.rs` | Interface, plugin, wiring, install, screen tests |
| reviewer (later) | nothing | Reads the merged change for crashes, wrong-message deletes, leaks |

## Checks
Unit tests, guards against the frozen build, then on screen with only this plugin on, then with the owner's others: edit, reply, bot, Shift, modifier setting, delete own, someone else's in the test server, a kept delete, a DM where deleting others isn't allowed, links and pictures in a message, plugin off.

## Result (2026-12-24)
Works. Seen on screen on Discord 2.0.101989, first with only this plugin on, then with 14 others:
- Double click on your own message (text, empty space, first of a group, grouped): the edit box opens with the cursor in it. A single click: nothing.
- Double click on someone else's: reply, cursor in the message box. In a server the mention is on, with Shift off; in a DM there is no toggle. A bot's message too. A system message ("started a thread"): nothing.
- Backspace + click: your own message goes at once; someone else's in the test server too (Manage Messages); someone else's in a DM, or as the alt without the permission: nothing. A double click deletes one message only.
- A delete MessageLogger kept: a double click does nothing, Backspace + click removes it for good, also someone else's.
- `requireModifier`: a plain double click does nothing; with Shift it edits or replies.
- Spoiler, reaction and hover buttons do only their own thing. Inside the open edit box Backspace and a click delete nothing.
- Backspace pressed and released, then a click: nothing. Plugin off: nothing.

**How Backspace was tested.** The screen tool can't hold a key while it clicks. The real key was held alone: Vinny saw it down, macOS confirmed it, and it was released at the right moment. The clicks ran with `VINNY_RESEARCH_BACKSPACE=1` (a press counts as held for 3 seconds). Both together, by hand, is the owner's check.

**Not seen by Claude; seen by the owner (said 2026-12-27):** links and pictures with Backspace, threads, pins, search and inbox, switching apps with Backspace held, another user app's message.

## Differences from Vencord
- A double click with Backspace deletes one message; Vencord also deletes the one that moves up under the cursor.
- Backspace + click on a picture, link or button does only that thing's own action. Vencord can delete as well.
- Backspace + click inside a message open for editing does nothing.
- Moving the mouse more than 5 px between press and release does nothing.
- Only in the chat itself, not in pins, search or the inbox.
- Ctrl + click is a right click on macOS [G], so `requireModifier` works with Shift only.
- NoReplyMention isn't asked (Vinny's doesn't run yet).
- After a double-click reply the clicked word stays selected.
- A message that isn't loaded or can't be read is left alone, and Discord's own "may edit" still counts (voice messages).

Same as Vencord, but good to know: holding Backspace to erase in the message box while clicking a message you may delete deletes that message.
