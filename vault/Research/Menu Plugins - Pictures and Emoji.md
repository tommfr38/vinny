# Menu Plugins - Pictures and Emoji

ReverseImageSearch and CopyEmojiMarkdown, part of [[Menu Plugins]]. Discord stable 2.0.101989, arm64. Offsets are from 0x100000000. **[V]** read in the code, **[G]** guess. **Status: seen on screen on 2026-12-25; what wasn't is at the end.**

## Not done, and differences from Vencord
- **No favicons** beside the search engines. Discord's menu entries can show a picture [V]: the entry's first word 7 or 11 is a gpui image source, as quick-reaction emoji use (`+0x71ff9c8` sets it, `+0x99a6680` draws it). Not checked: whether a plain web address loads there. Vencord takes them from `icons.duckduckgo.com`.
- A GIF that Discord plays as a video has no "Search Image" (form 2 below). Whether Vencord offers it there is [G].
- Vencord's CopyEmojiMarkdown returns early for an emoji without an id, so default emoji get no item there although it has the `copyUnicode` setting for them. Vinny gives them the item.
- With `copyUnicode` off, a skin tone is not part of the name (`:wave:`). [G] how Vencord's name has it.
- `encode` also escapes `!*'()`, which JavaScript's `encodeURIComponent` leaves. The site reads the same address.
- The emoji menus have no separators, so the item is the last of their one group.

## ReverseImageSearch
**Message menu.** Props +0xa8 is the clicked media, `Option<Box<Media>>` [V: `+0x3c3ed04`]. No media means the message itself was clicked: no item.

| `Media` (0x2f8 bytes) | |
|---|---|
| +0x40 | String, the address it is shown from |
| +0x88 | String, its own address; what "Copy Link" gives (`+0xa903244`) |
| +0x2f1 | form: 0 image, 1 video, 2 GIF played as video |

Address used: +0x88, else +0x40 (Vencord: `itemHref ?? itemSrc`). Place: end of the group with `copy-link`.

**Media viewer.** `+0x4a1edb0` makes the menu `image-context`. `+0x49a7818` (hooked; one caller) makes its items: x0 groups, x1 `&Rc<Media>` (the media is 0x10 in), x2 the address, x8 out: two Vecs of the usual 0x220-byte items. The second is the link's group (`copy-native-link`). `+0x4a06b98` joins them and skips an empty one. `+0x4a01730` turns each item into the viewer's own row: it keeps a submenu's content closure and `+0x4a131fc` calls it when the submenu opens [V]. So `Line::Sub` works there. **Its clicks need `Line::Viewless`:** an item's second word is its click's kind. The viewer runs only kind 1 `(closure, window, app)` and ignores kind 0, which asks for the menu's view (`+0x49c6050` starts with `cbz`) [V]. With a kind 0 item the menu closed and nothing happened.

Other menus with images (role icon, event image, onboarding, the viewer's "more") are not `image-context` in Vencord and are left alone.

## CopyEmojiMarkdown
There are two emoji menus. Neither uses the 0x220-byte items.

| | Chat menu | Picker menu |
|---|---|---|
| Crate | `discord-desktop-expressions` | `discord-desktop-expression-picker-view`, also "refresh" |
| Builder | `+0x62a7510` | `+0x63ccf74` |
| Rows | 0xe8 bytes, in a menu of 0xb0 | 0x4b0 bytes, in a plain Vec |
| New row | `+0x9455f50`, icon `+0x9835b94`, add `+0x9456b28` | `+0x945c2cc`, icon number at +0x496, room `+0x5940b68` |
| Click | each row's own `Rc<dyn Fn>`, set by `+0x627b8d0` | one handler `+0x62ebe54`, by the row's id; an unknown id does nothing |

Both also make sticker menus: byte +0x60 of x0 is 1 for a sticker.

`+0xb4d9980` says what can be copied of an emoji (x1); only the emoji menus call it (three callers) [V]. It gives unicode, id and markdown only in Developer Mode, so Vinny reads the emoji itself there:

| Emoji | |
|---|---|
| +0 / +8 | custom / its id |
| +0x20 | String, name |
| +0x50 / +0x58 | characters of a default emoji, address / length |
| +0x74 | animated |

A default emoji's name: `+0xd732e6c(address, length)` gives its entry; +0x10 is its names, +0x18 how many. Discord makes its favourites' keys the same way (`+0xc6a7f24`).

Hooks: `+0xb4d9980` (keeps the text to copy), both builders (add the row), `+0x62ebe54` (the picker menu's click).

## Finding it again
- Viewer: the string `image-context`; the call before the one that joins the sections.
- Emoji menus: the strings `Copy Emoji`, `COPY_EMOJI`, `devmode-copy-id`. The format `<`, `:`, `:`, `>` at `+0x163e8238` is Discord's own markdown and shows the emoji's fields (`+0xb4c8a18`).
- Guards (start, end, FNV) are in `picture_menu.rs` and `emoji_menu.rs`; `cargo test -p vinny-loader -- --ignored` checks them and the instructions that show the offsets.

## Seen on screen (2026-12-25)

- **ReverseImageSearch:** last in the link's group of a picture's message menu and of the viewer's menu, with 7 engines and All. TinEye from the chat and ImgOps from the viewer opened in the browser with the picture's address. No item on plain text.
- **CopyEmojiMarkdown:** in the chat picker, on a default and an animated custom emoji, with `copyUnicode` on and off, and the toast. No item on stickers, gone when off.
- **Not seen by Claude; seen by the owner (said 2026-12-27):** "All" (seven tabs), embeds and videos; the reaction picker, a custom emoji that isn't animated, Developer Mode off.
- **Found and fixed:** the thumbs-up emoji was copied as `üëç`. `pbcopy` was started without a locale and read UTF-8 as Mac Roman. This was wrong for everything Vinny ever copied with letters outside ASCII. `native.rs` now sets `LC_CTYPE=UTF-8`.
