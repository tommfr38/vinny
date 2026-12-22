# Server List (ReadAllNotificationsButton, ServerListIndicators)

Discord stable 2.0.101989, `discord_desktop_guild_rail_view`. Code: `crates/loader/src/server_list.rs`, `friends.rs`. [V] read in code, [L] seen live, [G] guess. Two plugins on one hook; neither needs the other.

## What Vencord does [V]
- Both sit right after the home button, above unread DMs: "Read All" first, the counter under it.
- "Read All": a text button, 14 px, weight 400, `interactive-icon-default`; on hover `interactive-icon-active` and **underlined** (`Button.css`). A click marks every text, voice and joined-thread channel with something unread, muted ones too; no DMs.
- Counter: "N online", "N servers" or both, 12 px, 600, uppercase. Mode's default: only the online friends.

## Discord's code [V]
| What | Where | Notes |
|---|---|---|
| Draws one row | `+0x1b7cddc` | view, index; the list itself passes 0 for w2, w3, x4. Rows view+0x380 (16 bytes, kind 0 = home) |
| Servers and folders | view+0x398 | 0x48 bytes each; first word -1 = one server, else a Vec; id at server+0x108 |
| Mark Folder As Read | `+0x603e2e0` | client cell, account pair, ids, count, app; Vinny gives it every server |
| Row keys / list | view+0x360 / +0x370 | 24 bytes each, key first / `Rc<RefCell<..>>` |
| Forget a row's height | `+0x9edb7b4` | (list+0x18, key); list mode (+0x358) is 2 [L] |
| Underline of a text style | style +0xb0 | 0 = text's colour, thickness +0x14, wavy +0x18; from the `Debug` at `+0xaa33270` |

## Learned [L]
- The list keeps a row's height. When the lines change Vinny has it forget the home row's. This must happen **after** the draw: called from inside it, the height stayed old. Changing the row's estimate instead did nothing until the server list itself changed.
- A box's hover style doesn't reach the text inside it. "Read All" is drawn twice, plain and underlined, and a group hover shows one of them.
- Spacing measured next to the owner's Discord with Vencord: 8 above each part, lines 21 and 18 high, about a pixel off at most.

## Differences from Vencord
- "Read All" reacts when the mouse button goes down, not when it comes up.
- It uses Discord's own mark-as-read. That may skip muted channels [G] and also marks server events and onboarding as read.
- "N SERVERS" doesn't count servers you have asked to join.
- "N ONLINE" stands centred; in the web client it is about 4 px further left.
- The old `/read-all` command is gone; Vencord has none.
- Who is online is followed while the counter is off too, so it is right when switched on.
