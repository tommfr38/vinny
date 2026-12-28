# BetterYouTubeEmbeds

Stable 2.0.102170. [V] read in the binary, [L] seen with lldb, [G] a guess. `crates/loader/src/youtube_embeds.rs`, scripts in `crates/vinny/src/plugins/better_youtube_embeds.rs`. Nothing here is [L] yet: the click probe below is still to be run.

## How Discord plays a YouTube embed

In a web view, not in a player of its own and not in the browser.

- [V] `+0x4a19cd0`, the embed player's task, builds a small HTML page (base `https://discord.com/`) with YouTube's embed page in an `<iframe>`. The sandbox allows scripts and the frame's own origin.
- [V] `+0x4a2a494 (origin, html, player) -> page` makes the web view's description (0x170 bytes, through x8). Its one caller is that task. It adds a script of Discord's with `+0x84a73dc (page, script, length) -> page`; that script tests the host name for `youtube.com`, `youtube-nocookie.com` and `tiktok.com`, so Discord itself relies on it reaching the frame.
- [V] `+0x8517ce4` picks the engine: for this kind of page macOS's WKWebView (through `wry`), unless the variable `DISCORD_DESKTOP_WEBVIEW_BACKEND` says otherwise. Chromium (CEF) is only for another kind.
- [V] WebKit gets each script of the page at `+0x883ffe4 (view, script, length, only the top page)`: at document start, in the page's own world, and with 0 last, so in every frame.
- [V] The page sets no rule for navigation, and `wry` allows what has none. That the frame may go to youtube-nocookie.com is [G] until seen.

## What Vinny does

Hooks `+0x4a2a494` and gives its page one script more per option, with Discord's own `+0x84a73dc`. No other web view of Discord's gets them (activities, sign-in, captcha).

- **Block Ads**: Vencord's `playerFilter.js`. In what YouTube answers its own player (`/youtubei/v1/player`, `/youtubei/v1/navigation/resolve_url`) it deletes `adPlacements`, `playerAds` and `adSlots`.
- **Fix Blocked Embeds**: Vencord's `recoverEmbed.js`. When YouTube says the video may not be embedded, the frame goes to the same address on youtube-nocookie.com.

Both first test the page's address with Vencord's own patterns and do nothing anywhere else, Discord's page and TikTok included. They send nothing: the only request is the frame's own, to youtube-nocookie.com.

## Differences from Vencord

- No restart: an option counts from the next video that is started. One that plays keeps what it had.
- WatchTogether isn't covered, so the option's text doesn't name it. It is an activity with a web view of its own.
- Vencord runs `recoverEmbed.js` from outside when a frame has loaded; here it waits for the frame's own `load`.
- On youtube-nocookie.com Vencord reloads once if the video is still refused, and tells a second time by the referrer. Vinny opens the same address again instead of reloading, because WebKit may keep the old referrer on a reload ([G]) and would then reload forever.
- Discord's page only talks to `https://www.youtube.com`. After the change of host its "pause" and "is playing" messages don't reach the player ([V] for the page's text, [G] for the effect). In Vencord the same change of host happens; what Discord's client does there wasn't checked.

## Click probe

`betteryoutubeembeds_player.py` (counts, lengths, flags). While it is attached, press play on one YouTube embed.

- `add length=946 from_embed_page=True`, then `webkit length=946 only_top_page=0`: as read. With this build installed and both options on there are two more of each, with the lengths of Vinny's scripts.
- `add` but no `webkit`: it isn't WebKit; the scripts still go with the page, but how they reach the frame has to be read again.
- Neither: the player isn't made here, and the plugin does nothing.

## To check on screen

Videos: (A) an ordinary video of a large channel that shows ads in a browser without an ad blocker, best one of ten minutes or more; (B) an official music video of a major label (Universal/Vevo) whose embed says "Video unavailable" with "Watch on YouTube" while the plugin is off. Post each link once in the test server.

- Log after the start: "hooked the page of an embed's player".
- Plugin off, play A: plays as always, perhaps with an ad; the log gets no "BetterYouTubeEmbeds" line.
- Plugin off, play B: "Video unavailable". If it plays, it isn't a blocked one: take another.
- Plugin on, both options on, play A five times: no ad, the video plays with sound, and the log says "2 scripts given to an embed's player" each time.
- Same, play B: the player loads twice and then plays. If it stays refused, it must not keep reloading.
- While B plays: pause and play in the player, full screen, then start another embed. Note whether B stops by itself as A does.
- Only "Block Ads" on: A without ads, B refused; the log says 1.
- Only "Fix Blocked Embeds" on: B plays, A may show an ad; the log says 1.
- Both off with the plugin on: as with the plugin off, no line in the log.
- Switch the plugin off while A plays: A goes on; the next video is Discord's own again.
- A YouTube Short and a link with a start time (`&t=60`): play, the second from its minute.
- A TikTok and a Spotify embed: play as without the plugin.

Seen on screen: not yet.
