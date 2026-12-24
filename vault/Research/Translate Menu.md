# Translate Menu (message menu, hover toolbar, the message's text)

2026-12-22. Build: **stable 2.0.101989** only. Offsets from vmaddr 0x100000000. **[V]** read in the code, **[G]** guess. Code: `crates/loader/src/menus.rs`, `hover_bar.rs`, `message_text.rs`, `cached_messages.rs`. **Seen on screen 2026-12-22 ([[Log/2026-12-22]]).** Plan: [[Translate]].

## The text (`message_text.rs`)
Vencord's `getMessageContent`: `content`, else `message_snapshots[0].message.content`, else the `description` of the first embed of type `auto_moderation_message`.
- Read from Discord's cache as Discord's own JSON ([[MessageLogger History]]). Discord feeds that JSON back to itself as a MESSAGE_UPDATE, so its shape is the API's; that forwards and AutoMod embeds are in it complete is [G]. Embed types are kept as text (`+0xd6e1a28` compares them, this one included) [V].
- `rawDescription` = the embed's `description` as sent: from Vencord's types and the name, Discord's web code wasn't read [G].
- Only while a running plugin asks (`native::message_text_wanted`). Kept in memory for at most 256 hovered messages, dropped at the next toolbar after no plugin asks. Never logged.

## Where the cache's lock may be taken
Discord ends itself if a thread takes the lock twice (`+0xc0a460c`).
| place | nobody holds it? | Vinny |
|---|---|---|
| message menu, builder's start | **yes [V]**: the builder takes the read lock itself as an early step, on every path: `+0x3c3e71c` → `+0x3a30934` → `+0x7c1a734` → `+0xbc73ac4` → LOCK `+0xc106ea4` | reads there, before the builder |
| hover toolbar's draw | **not shown**: no lock call within 4 calls of the bar `+0x661f244` | own thread `vinny-text`; the draw waits 5 ms at most, once per message |
| toolbar click (the three delivers) | not shown | own thread, no waiting |
| menu click | not looked at | own thread, no waiting |

- The toolbar only knows the message's id. The thread looks in the channel it last found a message in, then in every channel with messages loaded: table at cache `+0xbe88` (control bytes, mask, room, count), entries 0x2e8, channel first, as FIND `+0xe1945a4` reads it [V].
- **When the toolbar reads again:** first draw of a message; a new hover (no draw for 1 s); an edit (`cached_messages.rs` sees every MESSAGE_UPDATE and your own edits on their way in), then at most every 100 ms until 1 s after it, since the edit is seen before Discord applies it. Never on every draw.
- **`native::hover_changed`** isn't needed for a text that comes or goes: `native.rs` keeps the buttons per message *and* whether it had text, and `message_text.rs` redraws the row.
- **Until the text is read** plugins are asked without it, so MessageLogger's button is there at once and Translate's isn't. When it is read they are asked again with it; if that answer is late, the first one stays on screen, so nothing flickers.
- Click: the text is read again; if the message can't be read any more, a menu's is the one it opened with. Clicks of other plugins' items pass through the same thread while a plugin asks for text.

## Selected text
**The menu's props have it:** `Option<String>` at `+0x10` (capacity, pointer `+0x18`, length `+0x20`; capacity -1 = none).
- `+0x3c3e90c`..`+0x3c3e920`: the builder hands it to `+0xa8fc5f0`, which makes `https://www.google.com/search?q=` of it, for "Search with Google" [V]. The same text goes into AutoMod's "Add selection" [V]. `+0x3c3df10` leaves the quick reactions out if it is there [V].
- That it is the text as shown (as the browser's `getSelection().toString()`), not the markdown: [G]. What fills it wasn't found.
- Discord's **Copy Text** gets no selection when it is built, only the chat's context and the message id (`+0x3d03b24`) [V]; what its click does wasn't read. For selected text the builder has an item of its own, id `copy`, from another string at props `+0x28` (that it is the selection too: [G]).
- A selection is taken as it was when the menu opened, as Vencord does. The toolbar uses no selection, as Vencord.

## Copy Text and the place after it
- Id **`copy-text`** [V]: `+0x3bdb2d0` (action → id), action 6, text at `+0x10cc8212`.
- `MenuStyle::after`: Discord's items are hidden first, then each item with `after` goes right behind the one it names (two after the same: the later one is nearest, as Vencord's `splice`); if that isn't there, it isn't added, and no separator is either. `after: None` as before.
- MessageLogger doesn't take `copy-text` out on a kept delete, so Translate stays there.

## Icon
**`icons/Language.svg`, number 0x178** [V]. Discord's own Translate action (7) uses it: `+0x3bdb4e4` → `+0x3bdb588`. The names list has "Language" at 0x178.
- The picture, unpacked (zstd with the dictionary at `+0x152c6b68`, frame at `+0x152dd1df`): "文A", as Vencord's, with rounded strokes. Not the same path.
- Menus and toolbar take numbers, so Vencord's own path can't be used there without drawing the button by hand.
- Phoenix has an AI Translate item of its own (action 7, `+0x3c4b65c`: "Translate", "Translating...", "Revert Translation"; ids `translate`, `revert-translation`) [V]. It looks switched by an experiment (`message_translate_entry`) [G]. An account that has it sees two Translates.

## Order in the toolbar
Vencord draws its buttons in the order plugins started (a `Map`, `api/MessagePopover.tsx`), before Discord's: MessageLogger, then Translate. Vinny sorts plugins by name: the same. In Vencord a plugin switched on later goes last; in Vinny it doesn't.

## Guards
| what | guard |
|---|---|
| search address of the selected text | `(0xa8fc5f0, 0xa8fc684, 0xd861849350684f37)` |
| quick reactions shown? | `(0x3c3df10, 0x3c3df9c, 0x6e4caa59d5d31171)` |
| the builder's first lock | `(0x3a30934, 0x3a309b0, 0xacd4f698b69a985e)`, `(0x7c1a734, 0x7c1a738, 0xacfa9e92632a736b)`, `(0xbc73ac4, 0xbc73ad4, 0xe4fc3e516754011e)` |

If one differs, menus have no text (so no Translate), the rest stays. The frozen-build tests also decode the props' offsets, the two calls, the id, the icon and FIND's table.

**Find again.** "Search with Google" in the message menu's builder: the two loads before it are the selected text. The search address function has the Google address as text. The icon: `icons/Language.svg` in the names list, and the action → icon function next to action → id.

## To prove on screen
See [[Translate]]. `S` = slide + 0x100000000; no breakpoint in the first 16 bytes of a hooked function.
1. Selected text: select a **bold** word and a mention, right-click it, stop at `S+0x3c3e918`: `[x19+0x18]`, length `[x19+0x20]` is the text.
2. No abort: open 20 menus and hover many rows while messages come in.
