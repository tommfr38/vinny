# Emoji autocomplete (NoServerEmojis, FavoriteEmojiFirst)

Stable 2.0.102170. [V] read in the binary, [G] a guess. Seen on screen 2026-12-28: a favourite first in the list for ":hea", only Unicode emoji with NoServerEmojis, both off = Discord's list.

Code: `crates/loader/src/emoji_search.rs`, with `emoji_unlock.rs`; `crates/vinny/src/plugins/no_server_emojis.rs`.
- [V] `+0xc6af144` searches all emoji by name for the autocomplete. The picker's own search is another function.
- [V] It asks "may use" about each server emoji that matches (the function `emoji_unlock.rs` hooks). NoServerEmojis answers no there.
- [V] `+0xc6cbae4` `(&mut Vec<find>, limit)` sorts by score and cuts the list. It is called by the search only. FavoriteEmojiFirst raises the favourites' scores right before it.
- [V] `+0xe1d5a90` `(cache) -> Vec<String>`: your favourites, a server emoji by its id, any other by name. `+0xc6a5bf8` gives a default emoji's name.
- The search holds the lock on Discord's cache, so nothing in these hooks may take it.

Differences from Vencord: NoServerEmojis works on ":name" only, as its description says. The picker's own search still lists server emoji.

Not seen on screen: NoServerEmojis' options one by one.
