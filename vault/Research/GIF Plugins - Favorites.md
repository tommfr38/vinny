# BetterGifPicker

Stable 2.0.102170. [V] read in the binary, [G] a guess. Seen on screen 2026-12-28: the picker opens on the favourites with a back arrow; off = Discord's front page, at once.

Code: `crates/loader/src/gif_favorites.rs`.
- [V] The GIF tab has a byte for what it shows: 0xff the front page, 0 trending GIFs, 1 the favourites.
- [V] `+0x63057b4` `(props, scroll handle, cx) -> GIF tab` (x8) makes the tab. Vinny lets it run, sets the byte to 1 and asks for the favourites.
- [V] `+0x6304870` `(&mut tab, &search, cx)` asks for the favourites that match; an empty search is all of them.
- [V] `+0x6328274` does the same two things on a click on the front page's Favourites.

Differences from Vencord: none in what opens. "Back" leads to the front page.
