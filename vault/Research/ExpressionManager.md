---
tags: [research, plugin]
---
# ExpressionManager

Port of Vencord's `expressionManager`. Discord 2.0.102170, offsets from the image's start. [V] read in code, [L] seen live, [G] guess.

## How
- **Messages.** The props of the message menu (`x0` of `+0x3c3e64c`) hold the clicked expression at `+0x60`: `-2` nothing; `1<<63` a custom emoji (`+8` id, `+0x10` animated, `+0x11` jumbo); `(1<<63)+1` a default emoji; anything else a sticker: a `String` in those three words, its id at `+0x18`. `+0x90c4138` makes the picture's address of it, `+0x654ada0` the items "Copy Emoji ID" and "Copy Sticker ID". [V] That the `String` is the sticker's picture address: [G]. If it isn't, only the .gif ending is lost, and the clone asks Discord for the format anyway.
- **Reactions.** Right-clicking a reaction should open the same menu with the reaction's emoji there. [G]
- **Pickers.** The hooks of CopyEmojiMarkdown (`emoji_menu.rs`) are shared: rows are made when Discord asks about an emoji (`+0xb4d9980`) or a sticker (`+0xb4dacb8(client, sticker id)`), and added to the menu made next, if it is of the same kind (`About+0x60`). The callers hold no lock of the cache at that moment. [V] In the expression picker a click on a row goes to `+0x62ebe54` for an emoji (table `+0x1a143da0`, menu `+0x62e2248`), but to `+0x62ec3c8` for a sticker (table `+0x1a143ef0`, menu `+0x62e27cc`). [V] Both are hooked; no other function compares these ids. The other picker's rows carry their own click handler, for emoji and stickers alike.
- **Servers' stickers.** In the cache at `+0xaec8`: a hash table (`+0xe0` control bytes, mask, room left, count), entries of 0x20 bytes (server, Vec). A sticker is 0x120 bytes: `+0x18` server, `+0xc0` name, `+0xd8` description (option), `+0xf0` tags, `+0x110` id, `+0x11a` format (1 PNG, 2 APNG, 3 Lottie, 4 GIF). [L] 67 servers, 1248 stickers, all keys agree.
- **Servers' emoji.** As in `Emoji Autocomplete.md`; `+0x49` of a record is "managed". [V]
- **Permissions.** Owner, Administrator, or the bits of @everyone's and your roles together: Create Expressions (`1<<43`) for the list, Manage Expressions (`1<<30`) for Edit and Delete. Read from the server as ViewRaw shows it.
- **Requests** go through Discord's http client, as FriendInvites' (`+0xce6b910`). The body is a `serde_json::Value` made with Discord's functions, laid out as Discord does it when it renames an emoji (`+0xcfb84c4`). [V] A new sticker is a form with a file: `+0xcfb8758(http, server, &Upload)`, 0xa8 bytes: name, tags (`+0x18`), description (`+0x30`), file name (`+0x48`), type (`+0x60`), bytes (`+0x78`), and an optional hash of the chosen file, which is left out. Read twice: in what the function makes of them (four form fields of 0x60 bytes) and in Discord's own call (`+0x625dc58`). The first version had them in another order: the file went in as its name, and Discord crashed ([L], crash report). It returns a box around the same kind of future; Vinny takes that future out and reads the reply itself. [V] When Discord refuses, `+0xcfcc85c` gives the `message` of its reply. [V]
- One press, one request, from `expression_requests.rs`. Vinny has no retry. Whether Discord's own http client repeats one it was told to slow down on: not looked at. [G]
- Slots: stickers as Vencord (5, 15, 30, 60; 120 with `MORE_STICKERS` on level 3). Emoji 50, 100, 150, 250, and 200 with `MORE_EMOJI` below level 3; moving ones are counted apart, managed ones not at all.

- **A picker behind the popup.** Discord draws it over the popup, and the first press outside it only closes it. [L] So the popup, opened from a picker's menu, posts one click of its own on its shade 0.1 s later, and takes the keyboard back from the message box for 0.8 s.

## Differences from Vencord
- "Clone Emoji", "Upload as Emoji" and both "Edit" entries open a popup of Vinny's. Vencord opens Discord's Emoji Studio and its sticker window; no way to open those from here was found.
- So "Upload as Emoji" has no cropping. A picture over 256 KiB, or of a type Discord doesn't take, is made smaller than 128 by 128 and becomes still.
- "Edit Sticker" changes name and description, not the related emoji.
- The option "Remove from Recents" is left out: no function of Discord's that does it was found.
- Left out: "Clone Emoji" on emoji in a custom status, and on a forum's tags.
- Discord's "Copy Image Link" stays in the sticker menu, beside "Copy Sticker Link".
- The sticker's title appears once it is loaded; the server list too.
- The server's name is in each row of the list, not in a tooltip.
- Only files sent in messages can become an emoji, not pictures of links' previews.
- Discord's own sticker packs get no entries. Nearly all are Lottie, which Vencord leaves out too.
- With several windows open, the popup of the big picker may open in the first one: that menu doesn't say which window it is in.

## To check on screen
0. From a picker's menu, each of Clone, Edit and Delete: the picker goes at once, the popup stays, and what is typed goes into its box without a click. Escape: the message box has the keyboard.
One test server where you may manage expressions; both accounts can be in it. Put everything back at the end.
1. Send a custom emoji of any server, right-click it: "Clone Emoji" in the menu.
2. Press it: popup "Clone (name)" with the emoji, the name in the box, and a list with only servers where you may add one and that have room.
3. Name "a" and "a b": red text, servers are dimmed, a press on one does nothing. A good name: normal again.
4. Press the test server once: dimmed for a moment, toast "Successfully cloned (name) to (server)!", exactly one new emoji there, the popup stays open. Escape, the cross and a press outside each close it.
5. React with a custom emoji, right-click the reaction: "Clone Emoji", with the right name in the popup.
6. Emoji picker, right-click the new emoji: "Clone Emoji", "Edit Emoji", "Delete Emoji". The popup of each opens.
7. Edit Emoji: another name, Save: the popup closes and the picker shows the new name.
8. Right-click an emoji of a server you don't manage in the picker: only "Clone Emoji". A default emoji: none of these.
9. Delete Emoji: "Are you sure you want to delete this emoji?". Cancel: it is still there. Again, Delete: toast "Emoji deleted successfully.", and it is gone.
10. Send a server's sticker, right-click it: "Clone Sticker", "Copy Sticker Link" (toast "Link copied!", the link opens the picture), "Open Sticker Link" (browser).
11. Clone Sticker, press the test server: toast, exactly one new sticker with the picture, and a moving one still moves.
12. Repeat 11 until the test server has 5 stickers (level 0): it leaves the list. With no other server left: "None of your servers has room for this sticker and lets you add it."
13. Sticker picker, right-click the new sticker: the two links, Clone, Edit, Delete. Edit name and description, Save. Delete, toast "Sticker deleted successfully."
14. One of Discord's own stickers (Wumpus): no entries.
15. Send a PNG, right-click it: "Upload as Emoji" with "Save Image". The name is the file's. Press the test server: the emoji is there. The same with a photo over 256 KiB.
16. Refusal: open Clone Emoji as the second account in the test server with a role that has Create Expressions, take the role away with the first one, then press the server: toast "Failed to clone: " and Discord's reason. Nothing is sent again.
17. "Edit And Delete" off: no Edit and Delete in either picker. "Sticker Copy And Open" off: no link entries.
18. CopyEmojiMarkdown off: these entries are still there, its own is gone. ExpressionManager off: only CopyEmojiMarkdown's; every menu as Discord's.
19. Type in the popup: nothing reaches the chat box. After it closes, typing goes to the chat again.

## Seen on screen, 2026-12-28/29

Cloning an emoji and a sticker, editing both (a sticker with its description), deleting with the question and its cancel, copying and opening the link, a 312 KB photo shrunk to an emoji, the reaction's menu, both pickers' menus, every option on and off, with and without CopyEmojiMarkdown, the plugin off, nothing on Discord's own Wumpus sticker, only Clone for another server's emoji, and the keyboard back in the chat after the popup. Two faults only the screen showed, both fixed: a crash on cloning a sticker (fields in the wrong order) and sticker picker rows that did nothing.

Not seen: a server with no free place (12) and Discord refusing (16).
