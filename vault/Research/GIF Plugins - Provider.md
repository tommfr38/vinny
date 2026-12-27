# GIF Plugins - Provider

GifProviderSwitcher on stable 2.0.102170, arm64. Written 2026-12-27; seen on screen the same day. Offsets without the vmaddr. [V] read in the code, [S] seen on screen.
Code: `crates/vinny/src/plugins/gif_provider_switcher.rs` (questions and answers), `crates/loader/src/gif_provider.rs` (requests), `gif_picker.rs` (picker).

## Requests
- [V] Discord's five GIF routes (search, selected, suggest, categories, trending) each return a boxed future. Vinny replaces them. With Tenor or Giphy chosen it returns its own future, answered by a worker thread; with Klipy or the plugin off, Discord's.
- Vinny's answers are read by Discord's own readers, so the picker can't tell them apart.

## Front page
- [V] The GIF tab reads its front page once, in its constructor (`+0x63057b4`): `+0xbb8efac` looks in the cache, `+0xbb8f300` asks. The page is an `Rc` at tab `+0x410`, the format at `+0x47f`, the client at `+0x20`.
- [V] The cache's key is language and format (`+0xbb8ede4`). Vinny adds `+tenor` or `+giphy` to the format, as Vencord's `useTrendingKey` does, so Discord keeps one page per provider. The request then carries the mark, and Vinny takes it off again.
- [S] An open picker follows a switch: before the tab draws (`+0x6327e00`), Vinny looks for the chosen provider's page with the constructor's own functions, asks for it once, and puts its `Rc` in. Until it is there (16 s at most) the old page stays.
- `+0xbb8f244` (refetch) was tried first. It renews the cache, but the open tab never reads it again.

## Picker
- [S] A button beside the search field shows the provider and opens a list (Tenor, Giphy, Klipy). "Search Klipy" becomes "Search Tenor" or "Search Giphy". A pick is saved as the plugin's `provider` option and the current search runs again.
- [V] Clicks are Discord's own messages: a box's click message is an `Rc<dyn Any>`; `GifMsg` 0 is "text changed", 1 "back".

## Seen on screen
Each provider's front page, in an open and a reopened picker; search again after a pick; trending for Tenor and Giphy; a category; a Giphy and a Tenor GIF sent to the alt; plugin off live gives Discord's picker back.

## Differences from Vencord
- Vencord's `/tenor` command isn't added: Discord's `/gif` goes through the same search.
- Not checked on screen: suggestions while typing.
