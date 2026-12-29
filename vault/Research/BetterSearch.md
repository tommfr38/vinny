# BetterSearch

Port of Vencord's: ten filters for the message search that the server knows and Discord's box doesn't offer. `crates/loader/src/better_search.rs`, stable 2.0.102170.

includeNsfw, repliedToMessageId, repliedToUserId, mentionsRoleId, mentionEveryone, embedType, embedProvider, commandId, commandName, slop. Each is `key:answer` in the search box.

## How Discord does it
- [V] The kinds of filter are a closed enum of twelve (from, in, has, mentions, during, before, after, authorType, pinned, linkFrom, fileType, fileName). A thirteenth can't be added.
- [L] `+0xc5d6574` turns the text into the search, one text per call, on every key typed: `(&[&str], 1, .., x6 &mut Vec<Place>) -> Search` (x8, 0x148 bytes). A `Place` is `{from, to, kind u8, is_value u8}`, byte offsets. The box colours them and the popup reads the last one.
- [V], the last two and the file names [L] (2, 2, 0 for a plain search) In `Search`: replied-to users 0x50 and roles 0x68 (Discord's box fills neither), file names 0x110, content 0x128, mention_everyone 0x145 and include_nsfw 0x147 (2: not said).
- [V] The request is written by `+0xd1962f4`: a server or channel gets a query string (`+0xd19eba4`, [L] for a server), all private chats a JSON body (`+0xd19e3ac`, with `+0xd19d1e0` for the tab; [V] only, not reached live yet). The body keeps the map on its stack right before the next key, 72 bytes, and calls the same insert and number functions in the same way.
- [V] Running a search (`+0x687bdec`) parses twice: `+0xc5d62f4 (text, places)` first cuts every key that isn't followed by a value place out of the text, and what is left is searched. So `apple slop:500` with only its key coloured became `apple 500` and found nothing (seen on screen 2026-12-29). The parser's own words were right all along.
- [L] The popup's list is `+0x687afbc`, a row `+0x7703ec`, its spoken name `+0x687918c`, a click `+0x687c40c`. Rows and names look the filter up in a table of four and panic past it, so all four are hooked together. Live, the empty box has two sections: four filters and "More filters" (kinds 1 1 1 1 2), then the history (kind 4). A click on a filter is kind 1 and answers 1 (only change the text). The history has no "More filters" and no kind 1, so Vinny leaves it alone.

## What Vinny does
Chosen: take the new filters out of the text and add the parameters, since the enum is closed.
1. The parser is given the text with the filters blanked to spaces (same length). Their places are added as Discord's fileName kind, so the box colours them.
2. What they ask for goes into the search's list of file names as marked entries. Every copy of the search has them, so paging, sorting and tabs should keep them [G].
3. The writers get the search without the marks. Everyone, age-restricted, replied-to users and roles are set in Discord's own fields; the other six are added with Discord's own functions.
4. The list of filters gets ten rows before "More filters"; after includeNsfw:, mentionEveryone: and embedType: the popup offers the values.

A text without a new filter is passed on as it is, and a search without marks is written from the original [V]. Nothing is requested by Vinny and nothing of a search is logged.

- [V] A false is sent. For mention_everyone and include_nsfw both writers skip only "not said" (2): the query string gets `=true` or `=false`, the body a JSON true or false. That `mentionEveryone:false` still finds a message with @everyone (seen on screen 2026-12-29) is therefore the server's doing.
- [V] mentionsRoleId is written as `mentions_role_id`, Vencord's name, with the whole id as a number in digits. The query string writes it in the same loop as `replied_to_user_id`, which works on screen; the body with the same function as the other lists of ids. Nothing found for a role made a minute before: the server's index is late, or it doesn't answer this [G].
- [G] Special characters in an answer are escaped like the words of a search, which go through the same list of parameters.
- [G] The server answers each parameter as Vencord's users see it.

## Differences from Vencord
- A key counts at the start or after a space, and not inside "quotes".
- `TRUE` means true; Vencord sends false for it.
- A number that is no answer (`slop:500`, a too short id) asks for nothing and isn't searched for; Vencord searches for it as a word. It gets a value place, so the box colours it like an answer and Discord doesn't cut its key off.
- includeNsfw, mentionEveryone and slop: the last one in the text counts.
- The new rows stand before "More filters". Their colour is Discord's fileName one.

## To check on screen
1. Off: click the search box. Discord's own list, no new rows; `slop:3` is searched as words.
2. On, click the search box: ten new rows, includeNsfw: to slop:, before "More filters". Arrow keys go through all of them, no crash.
3. Click each new row: its key is put in the box, no search starts.
4. After includeNsfw: and mentionEveryone: the popup shows true and false; after embedType: image, video, gif, sound, article; `embedType:v` leaves video. A click puts the value and a space in the box.
5. Post an image link that embeds and a message without; search `embedType:image`: only the first.
6. Post a YouTube link; `embedProvider:YouTube` finds it.
7. With the second account, reply to a message of the first: `repliedToMessageId:<that message>` and `repliedToUserId:<first account>` find the reply only.
8. Mention a test role, wait some minutes: `mentionsRoleId:<role>` finds it. Post one @everyone in the test server: `mentionEveryone:true` finds it; with `false` the server decides.
9. Use a slash command of any app: `commandName:<name>` and `commandId:<id>` find its answer.
10. Post `red big apple`: `red apple slop:0` and `red apple slop:5` differ or not as the server decides; no error.
11. Mark a test channel age-restricted, post there, search the server with and without `includeNsfw:true`.
12. `from:<you> embedType:image`: both hold. Change the sort, the tab and, with more than 25 results, the page: still filtered.
13. (First run of the body and tab hooks.) The same `embedType:image` in a DM's search and in the search of all DMs.
14. `slop:500` and `repliedToUserId:12`: both parts coloured, and the other words are found: `apple slop:500` finds what `apple` finds, also when run a second time.
15. A plain search and `has:link`: as with the plugin off. Switch it off with a filter still in the box, and search again: no crash.

Seen on screen 2026-12-29: all steps but the ones named here.
- `mentionsRoleId` finds a new mention only after some minutes (Discord's index).
- `mentionEveryone:false` and `commandName:<anything>` filter nothing: Discord's server ignores them. `commandId` does filter.
- `includeNsfw` was used without an error; what it changes in an age-restricted channel isn't recorded.
- Not tried: `from:` together with `embedType:` (12). `has:link` with a new filter was.
