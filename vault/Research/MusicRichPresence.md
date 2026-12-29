---
tags: [research, plugin]
---
# MusicRichPresence

Port of Vencord's `musicRichPresence` (source of 2026-12-24). Discord 2.0.102170, offsets from the image's start. [V] read in code, [L] seen live, [G] guess.
Code: `crates/vinny/src/plugins/music_rich_presence.rs` (settings, addresses, answers, the status), `crates/loader/src/music_presence.rs` (the thread, requests), `crates/loader/src/rpc.rs` (shared with CustomRPC).

Nothing of Discord's is hooked or patched for this plugin.

## How it works
- **Asking.** One thread, only while the plugin is on. Every 16 s, as Vencord, it reads the settings; without a user name, or while another activity hides the status, nothing is asked. Settings are read at each look, so typing a name sends nothing by itself.
- **What goes out.** One GET to the chosen service, with the user name and (Last.fm) the key. https only, except `http://` to this computer (127.0.0.1, localhost) for a ListenBrainz of your own. No redirects, 15 s limit, 2 MB limit.
  - Last.fm with a key: `ws.audioscrobbler.com/2.0/?method=user.getrecenttracks`.
  - Last.fm without a key, or with one it refuses (429, or 403 other than "login required"): the public page `www.last.fm/user/<name>/partial/recenttracks`.
  - ListenBrainz: `<api>/1/user/<name>/playing-now`.
- **Links and covers for ListenBrainz**, as in Vencord, also for an instance of your own. The user name and key never go there.
  - A song without MusicBrainz ids: `musicbrainz.org/ws/2/recording/`, by ISRC if it has one, then by artist, title and release. At most one request a second.
  - The cover: `coverartarchive.org/release/<id>`, then `/release-group/<id>`, then the YouTube thumbnail, then the logo. The archive sends every such request on to `archive.org` and one of its servers [L, one public release]; only https addresses of those two are followed.
  - Each song and release is asked about once. The answer, also "not known", stays in memory while it is used and 15 minutes after. A failed lookup costs only the links or the cover; it is tried again after 64, 128, 256 and then every 300 s.
  - Requests say `Vinny/<version>` and nothing about who asks. MusicBrainz's search answered three plain test requests with 503 "currently busy" on 2026-12-29 (not Vinny's own), so a real answer hasn't been read yet: its shape is from Vencord's code [G].
- **The key.** Vencord ships no default key, so neither does Vinny. The user's own is saved with the other settings (`storage.json`, as text) and `vinny settings` doesn't print it.
- **Errors.** The status goes, as in Vencord. The next look comes after 16 s, then 32, 64, 128, 256 and at most 300 s, or what `Retry-After` says (at most an hour). An answer or a changed setting ends the wait. The log gets one line for a row of errors: a status code or a kind of error.
- **Off.** The status is cleared at once; an answer that is still on its way is dropped.
- **Showing.** `SET_ACTIVITY` over Discord's own Rich Presence socket, as application 1108588077900898414 (Vencord's; it has the logos and the placeholder).
- **With CustomRPC.** Each has its own connection. Discord keeps local activities in a list keyed by `"rpc:<connection>"` (`+0xc2a06b4`, `+0xb856e70`, `+0xe14a3ec`, `+0xe14a5e8`), not by process, so both show. [V]
- **Your other activities** come from the gateway (READY, SESSIONS_REPLACE) for the account on screen: application and kind of each, on all your devices, kept in memory. `ready.rs` now lets an activity's `application_id` through for this. The log shows session lists arriving with the same sessions as before [L], so something else in them changed; that one comes for each change of your own activity is a guess [G]. Spotify's song (`+0xb1591d0`) and Rich Presence (`+0xc2a06b4`) both go into the list of local activities the presence is made from [V].

## What Discord accepts
`+0xe629f04` checks an activity and refuses all of it for one wrong field [V]: name 1 to 128 characters; details, state and picture texts 2 to 128; links at most 256; pictures at most 300; a button's label 32 and link 512; `status_display_type` 0, 1 or 2. So Vinny cuts longer texts, adds a character that isn't seen to texts of one letter, and leaves a longer link out.

## Differences from Vencord
- A failed MusicBrainz lookup takes Vencord's whole status away and is tried every 16 s; here the song shows without links and the lookup waits. Vencord also asks again every 16 s for a cover that isn't there.
- Quotes and backslashes in a title are escaped in the MusicBrainz search; Vencord sends them as they are, which breaks the search.
- **Last.fm without a key: Vinny asks as Vinny.** Vencord sends the headers and cookies of a Chrome browser to get past Last.fm's anti-spam page, which it says comes about half the time. Vinny doesn't pretend to be a browser. How often that works is not known.
- Vencord's advice to take the API key of another app is left out of the text under the settings.
- Vencord asks every 16 s after errors too.
- Switching Vencord's plugin off leaves the last status up; here it goes. The same for an emptied user name.
- No "Allow Instance" button: Vinny has no list of allowed sites.
- Settings changes show at the next look (up to 16 s), as in Vencord.
- With two accounts signed in, the status goes to the first Rich Presence socket of this Discord, as CustomRPC's does; the "hide" settings look at the account on screen.

## To check on screen
Steps 1 to 24 need no account at a real service (MusicBrainz and the Cover Art Archive are the real ones): run `python3 standin.py` (the coordinator has it; it prints a line per request) and set Scrobbler Backend "ListenBrainz Compatible", both base urls `http://127.0.0.1:8123`. The user name picks the case. Look at your own profile and, for buttons, at the other account's view. Wait up to 16 s after each change.

1. Plugin on, Username empty: no status, no request printed.
2. Username `song`: "some music", "Qwzx Song", "Qwzx Band", the large ListenBrainz logo; one request about every 16 s.
3. Username `nothing`: the status goes.
4. Username `error`: the status goes; requests get rarer (16, 32, 64 s); one log line with "status 503".
5. Username `song` again: the status is back within 16 s.
6. Username `tagged`: a cover with the small ListenBrainz logo; mouse on the cover says "Tagged Album". Username `nocover`: the large logo. Username `lookup`: a cover, and the links open ListenBrainz's pages. If MusicBrainz is busy, the log says "MusicBrainz: status 503" and it comes later. Stay on `tagged` for 7 to 9.
7. `clickableLinks` on: song, artist and cover are links. Off: they aren't.
8. `showLogo` off: the small logo goes. On again.
9. `showAlbumCover` off with `missingArt` "logo": the large logo. With "placeholder": the generic picture with the small logo. Both back.
10. Username `youtube`: a video thumbnail as cover.
11. Username `one`: "7" and "X" show, the status isn't refused.
12. Username `long`: cut texts, the status isn't refused.
13. Username `song`, `shareUsername` on: the other account sees "ListenBrainz Profile". Off: gone.
14. `useListeningStatus` on: "Listening to some music". Off: "Playing".
15. `nameFormat`, each of the seven: "some music", "Test Service", "Qwzx Band - Qwzx Song", "Qwzx Song - Qwzx Band", "Qwzx Band", "Qwzx Song", "Qwzx Album".
16. `statusName` `{title} by {artist} on {album}` with "Use custom status name": "Qwzx Song by Qwzx Band on Qwzx Album".
17. `statusDisplayType`, each of the three: the member list of the test server says the name, the artist, the song.
18. CustomRPC on too: both show. CustomRPC off: only that one goes. On again, this plugin off: only this one goes.
19. `hideWithActivity` on with CustomRPC on: this status goes and requests stop; CustomRPC off: it comes back. A custom status alone doesn't hide it.
20. `hideWithSpotify` on (default), CustomRPC on as "Listening": this status goes. `hideWithSpotify` off: both show. The same with Spotify itself playing.
21. IgnoreActivities on with "Ignore Playing": the status isn't shown. Off: it is back.
22. Plugin off: the status goes within 2 s and no more requests are printed. On: back at once.
23. One base url emptied: "Invalid ListenBrainz compatible instance" under the settings, no requests, no status.
24. Restart Discord with the plugin on: the status comes by itself.
25. Scrobbler Backend "Last.FM": the API key box, "Create API Key" and "About Last.fm API keys" show, the base urls don't. The button opens Last.fm's page in the browser. "ListenBrainz": none of them.
26. Last.fm, a public user who plays something now, no key: song, artist, cover and the Last.fm logo. If not, the log says why.
27. Last.fm with a wrong key: one log line that the key was refused, then as 26.
28. ListenBrainz, a public user who plays something now: song and artist.
29. Last.fm with a working key: only somebody who has one can try it.

**Seen on screen 2026-12-29:** 1 to 25, 27 and 28, except "Don't show" of 17, Spotify itself playing (20) and the page behind "Create API Key" (25).
- **Last.fm without a key doesn't work now (26).** Last.fm answers the public page with a check for bots, which Vinny doesn't get around. The log says "Last.fm's page has no list of songs". ListenBrainz works without a key.
- **Last.fm with a working key was not tried (29):** nobody had one.
- The song shows only after the cover has been looked up. When the Cover Art Archive didn't answer, that took 30 s.
- Switching accounts lost the status, CustomRPC's too: Discord shows nothing for the new account from a connection made before. Fixed: `rpc.rs` connects again when the account on screen changes (seen, about 5 s).
