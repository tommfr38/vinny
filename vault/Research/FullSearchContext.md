# FullSearchContext

Port of Vencord's `fullSearchContext` (Ven, Aria): a right-click on a message in the search results opens the full message menu. Discord stable 2.0.102170, arm64; offsets from vmaddr 0x100000000. [V] read in the code of the frozen build, [L] measured live, [G] a guess until seen. Code: `crates/loader/src/full_search_context.rs`, the merge in `menus.rs` (`replace`).

**State: the menu, Reply on a loaded result, and Copy Text and Copy Message Link on another channel's work on screen. Two crashes (see below) are fixed; Bookmark has to be tried again.**

## Where

Vencord's current source patches only the module with `search-result-`. Pins and the inbox are not in it, so Vinny leaves their menus alone too. No settings.

## How it works

- Discord has a builder of its own for a search result, `+0x78bea8` `(&message, guild?, guild, &link, &selected text, cx) -> Vec<MenuItem>` [V]. It moves the link and the selected text out of their places, so Vinny copies both before the call.
- It is called from one closure, `+0x7bf81c` `(&env, &mut Workspace, vtable, app)`, which then opens the menu [V]. The mouse's place is `[[x0]+0x18]`.
- The chat's builder is `+0x3c3e64c` (see [[Message Menu]]). Vinny calls it after the short one with what the chat pane's own right-click (`+0x3c838e0`) gives it: props of 0xd0 bytes, the owner (weak handles to the pane and its window, `+0x3be6358`), the session, the app and the window's scale [V]. It is called at its entry, where `menus.rs` hooks it, so the plugins' own entries come along once.
- The quick reactions' row (`+0x3c3d1f8`) and the check before it (`+0x3c3df10`) take `&Client`; only the builder takes the session (`+0x3c3e194`..`+0x3c3e328`) [V]. The first build gave the row the session. Its first word is 1 there, the cache lock (`+0xbc73944`) read `[1+0x7d8]`, and Discord crashed on the first right-click on a loaded result (SIGSEGV at 0x7d9) [L].
- Bookmark first asks whether the message is bookmarked: `+0xe10ee9c` `(what the cache's lock guards, message)`. That is `Locked::cache()`; a build that added another 0x10 read past the table and crashed (null at `+0xe10ef04`) [L]. The bookmark itself (`+0x3c92418`) uses only the channel and the message it is given [V].
- The two menus become one. What isn't used is dropped once, with Discord's own drop.
- If anything is missing (no chat, chat busy, message unreadable), the short menu stays as it was. The reason is logged once, without ids.
- A search result is not in Discord's message cache. Vinny keeps its JSON for the last such menu only, in memory, so that Translate and ViewRaw have a text. It is gone when the plugin is switched off.

Most of the full menu's clicks use the open chat's channel, and look the message up in the chat's loaded list (`+0x3bea8ec`) [V]. So there are two cases:

- **Loaded**: the open chat shows the result's channel and has the message loaded. The full menu is Discord's own, untouched.
- **Elsewhere**: another channel, or a message too far up. An entry stays only if it can name the right channel and message.

## Entries

Labels in English; Discord translates them. "Loaded" and "Elsewhere" as above. All of it is [G] until tried.

| Entry | Works from search: loaded | Elsewhere | How to try it |
| --- | --- | --- | --- |
| Quick reactions, Add Reaction, View Reactions | yes [G] | no, left out | Click a quick reaction; it appears on that message |
| Edit Message | yes [G] | no, left out | Your own message; the edit box opens on it in the chat |
| Reply | yes [L] | yes [G], pending in the result's channel | Click it, open the result's channel, look for the reply bar |
| Forward | yes [G] | no, left out | The forward window opens with that message |
| Create Thread | yes [G] | no, left out | Test server; the thread starts from that message |
| Copy Text | yes [G] | yes [L], the raw text | Paste into a note |
| Pin / Unpin Message | yes [G] | yes [G], the short menu's own click | Test server; Discord asks as it does without Vinny |
| Bookmark | yes [G] | yes [G] | The message is in the bookmarks after it |
| Reminder, Apps, Text to Speech, Publish, Share Link, Remove Reactions, End Poll Early | yes [G] | no, left out | Open the menu and look |
| Mark Unread | yes [G] | yes [G], the short menu's own click | The channel gets its unread mark |
| Copy Message Link | yes [G] | yes [L], the short menu's own click | Paste it into a note; it is that message's link |
| Delete Message | yes [G] | yes [G], the short menu's own click | Test server, your own message; Discord asks as it does without Vinny |
| Report Message | yes [G] | no, left out | The report window opens; close it |
| Search with Google, link and address entries | yes [G] | yes [G] | Select text or right-click a link in a result |
| Copy (selected text) | yes [G], the short menu's own | the same [G] | Select text in a result, right-click it |
| Copy Message ID | yes [G] | yes [G], the short menu's own click | Developer mode; paste into a note |
| Copy Author ID | yes [G], next to Copy Message ID | the same [G] | Developer mode; paste into a note |
| Translate, View Raw | yes [G] | yes [G], from the kept JSON | Click; the text is that message's |
| Unsuppress Embeds | yes [G] | no: it needs the cached message | A message with hidden embeds |
| Other entries of Vinny's plugins (MessageLogger and so on) | yes [G] | shown, act by message id [G] | Each appears once |

PinDMs adds entries to channel and user menus only, so it has none here.

## Differences from Vencord

- Elsewhere, the entries marked "left out" are missing. In Vencord they work by channel id; in Phoenix they act on the open chat and would do nothing, or hit another channel.
- Elsewhere, Reply waits in the result's channel, as Vencord's does. Whether the reply bar draws there for a message Discord hasn't loaded is a guess.
- Elsewhere, Copy Text copies the message's raw text, not the text as drawn.
- Elsewhere, Report is left out: Discord's (`+0x3c9031c`) looks the message up in the open chat's channel (`[pane+8]`) and would do nothing [V].
- Elsewhere, Create Thread is left out: it opens a panel that belongs to the open chat (`+0x3be991c`, then two deferred steps). What that does with another channel's message is not known.
- Vencord also shows Copy Author ID in developer mode only; Discord's short menu has the same rule and Vinny moves that entry.

## Probe wanted

`fullsearch_menu.py` in the session's scratch folder, 20 s: right-click one message in the search results, press Escape, right-click one message in the chat. It prints flags and counts only. Good: `same_message`, `same_app`, `id_ok`, `channel_ok`, `author_ok`, `root_entity` all True, a sensible mouse place, handlers among 19cea0d0, 19cea2b0, 19cea100, 19cea130, 19cea250, 19cea280, and for the chat `apps=[1, 1, 0, 0, 1, 0]`, `pane=0`. Anything else: the arguments are not what this note says.

## To check on screen

1. Search in the open test channel for a recent message, right-click the result: the full menu opens at the mouse, with quick reactions.
2. In that menu click Reply: the reply bar in the chat names that message's author. Press Escape.
3. Search for a message in another channel of the test server, right-click it: no Edit, no Forward, no Create Thread, no Report, no quick reactions; Reply, Copy Text, Bookmark, Pin and Delete are there.
4. There click Reply, then open that channel: the reply bar is there. With NoReplyMention on, its ping switch is off.
5. There click Copy Text and paste into a note: it is that message's text.
6. There click Copy Message Link and paste into a note: the link has that channel and message.
7. There click Bookmark: that message is in the bookmarks; right-click it again and click it once more: it is gone.
8. There click Mark Unread: that channel, not the open one, becomes unread.
9. Second account writes in another channel, you search and click Pin there: Discord's question comes as usual; the pin is in that channel.
10. Your own message in another channel, Delete: Discord's question comes as usual; only that message goes.
11. With Translate and ViewRaw on, right-click a result in another channel: each entry is there once and shows that message.
12. Select text in a result, right-click it: Copy is first and copies the selection.
13. Search in a direct message with your second account and repeat 1 and 2: the reply bar has no ping switch.
14. Right-click a pinned message in the pins, and one in the inbox: the same menus as without Vinny.
15. Switch the plugin off, right-click a result: Discord's short menu.
16. Settings, Friends or another page without a chat open, then search if Discord offers it: the short menu, no crash.

Seen on screen: 1, 2, 3, 5 and 6 on 2026-12-29. The rest: not yet.
