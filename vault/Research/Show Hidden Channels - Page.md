# Show Hidden Channels - Page

> Written before the live tests of 2026-12-24. The finished plugin was seen on screen: what was, what wasn't and what differs is in [[Show Hidden Channels]].

What Discord Phoenix 2.0.101989 (arm64) does when a server channel is selected, and where Vinny can show its own "locked channel" page. Part of [[Show Hidden Channels]]; the rows are in [[Show Hidden Channels - List]].

Offsets are from the image base. `ws` = `&mut Workspace`, `cx` = gpui context (`[cx]` = `App*`). [V] read in the code, [L] seen live, [G] guess. Nothing here has been seen live yet.

## Short answer

- Discord never checks View Channel on a click. It opens the channel, asks for its messages, and throws the user back to a viewable channel at the next event of that server [V, except what the server answers: G].
- **Opening**: a veto already exists. `+0x35d9164(ws, channel, cx) -> bool` (Discord's report age gate) is asked first by every opener listed below. `true` means "handled, open nothing". It is the one place to catch a locked channel, before any selection, fetch or voice join.
- **Page**: a switch for "this place is unavailable" also exists. `+0x7252530(ws, cx) -> Option<server id>` is used for a server with an outage. When it is `Some`, Discord drops the header buttons, search, member list, side panels, chat and chat box by itself.
- **Mouse down** on a row preloads messages before the click handler runs. This needs its own hook.

## Recommended hooks, smallest first

`locked(channel)`: the record exists in the cache, it belongs to a server, and either the View bit (10) is missing, or its type is 2 or 13 and the Connect bit (20) is missing. Always false while the user is connected to that channel, so the page never replaces the running call.

| # | Hook | Do |
|---|---|---|
| 1 | `+0x6fb265c(ws, guild, cx) -> bool` "the open channel is lost" | return 0 when the route's channel is locked. Without this Discord leaves the page at the next event of the server |
| 2 | `+0x2c215ac(x0 channel, ..)` mouse down on a row | return early when locked. Stops the message preload |
| 3 | `+0x35d9164(ws, channel, cx) -> bool` | when locked: `+0x6ffc7a4(ws, channel, cx)` (sets the route's server), `+0x6ffc508(ws, channel, cx)` (shows the channel as the route, selects nothing in the client), return 1. Otherwise the original |
| 4 | `+0x7252530(ws, cx) -> (x0 0/1, x1 id)` | return `(1, server id)` when the route's channel is locked and no other page covers it. Otherwise the original |
| 5 | `+0x7227c7c`, the region renderer | kind 3: Vinny's page. Kind 2: Vinny's header, or Discord's "Unavailable" one |

Hook 5 in detail: x8 = out `Option<AnyElement>` (0x20 bytes, first word 0 = none), x0 ws, w1 kind, x2 region data (owned: the function drops it), x3 window, x4 cx. For a locked page call the original with **w1 = 0**: it drops the data and writes "none" [V]. Then write Vinny's element over the out buffer. Letting kind 3 run would draw "Looks like we..." (the outage page) and send the `guild-outage-viewed` event through `+0xb78155c` [V].

Safety nets worth having: refuse a locked channel in `+0xbce21ec` (client select), `+0xbcdab0c` (preload) and `+0x3f585c8` (voice join).

## 1. Selection

Row click, all [V]:

`+0x2c4f408` sets the handler, then `+0x2ca2dd8` (click) → `+0x2bd24c0` → `+0x2beed04` → `+0x6fba8dc(ws, ch, flag, window, cx)` → **`+0x6fb9d48(ws, ch, w2 connect, window, cx)`**.

- `+0x6fba8dc` always passes connect = 1. The other user openers (search, inbox, threads, favourites, history: about 45 callers) go through `+0x6fda768(ws, ch, window, cx)`, which passes 0 and never joins voice. `+0x6fb9d48` has only these two callers.
- Command or middle click opens a channel tab (`+0x6ff5df0`) instead.
- Rows with row data `+0xd6` > 1 go to `+0x703782c` and do not pass the veto. What such a row is: [G] not found out.
- By type: 0, 1, 3 → `+0x6fc1eec`; 15, 16 → forum `+0x3c311d0`; 14 → `+0x6ffc5a0`; the rest, 2 and 13 included → `+0x6fb9cd0`.

The veto is fetched with `+0x6ee2a34(app) -> (x0 open veto, x1 second function (ws, cx))` and registered in `discord-desktop-safety/src/lib.rs:173`. It is asked by [V]:

| Asker | What |
|---|---|
| `+0x6fb9d48` | first thing in every user open |
| `+0x6fb14cc(ws, ch, cx)` | show channel: landing, history, links |
| `+0x6fc20c4` | jump to a message |
| `+0x6fa7110` | route walk: back, forward, kept place |
| `+0x6faefa8` | channel links |
| `+0x6f69f6c` | `nav_core.rs:708`, reached from `+0x6fda7c8`, which the route walk uses |
| `+0x7255658` | thread openers of forums and of the thread pane |

`+0x6fb4f20` and `+0x6fac8b8` use the second function only.

Where View Channel is checked [V]:

| Where | What happens |
|---|---|
| Click | no check |
| `+0x6fb265c` | text needs `+0xe050a00`, voice and stage need the View bit. Called for each batch of client events of a server (`+0x6f3e564`) and by `+0x6fb2b3c`. When true, `+0x3c3c640` lands on the default channel |
| Opening a server | `+0xbdc3088(&client, guild)` picks the last channel only if it is viewable, else the default one |
| PlaceModel openers | `+0x94a7bc8` (server + channel) does nothing for a channel that isn't viewable |
| Start-up | `+0x71af56c` walks to the kept place; if the walk reports failure, Friends. The client's own launch place uses the landing check |

"Gated" (`+0xa7a1074`) means a role subscription channel, not an ordinary hidden one.

`+0x6ffc508` is Discord's own path for a gated channel: leaves the old channel, hides the voice view, clears the covering page, sets the route's channel, publishes. No client select. It reaches `ChatPaneView` through `+0x3c1bb08`, which rebinds the list and typing models. No request was seen there, but not every callee was read [G].

## 2. The page

`+0x7227c7c` (`frame_regions.rs`) draws each region of the frame [V]:

| Kind | Region | Drawn by |
|---|---|---|
| 1 | channel list | channel list hooks |
| 2 | channel header: title and toolbar | `+0x51c7620`; if unavailable `+0x9239a3c`, a plain bar "Unavailable" |
| 3 | the page | if unavailable `+0x9239d0c`; else the call view `+0x712aa84`; else `+0x51bdc4c` |
| 4 | side column with the profile of a DM | `+0x51cbb78` |
| above 5 | the column at the right (`+0x722a824`) | chat hooks |

The function table for header, page and so on is at `+0x1a08d538`, fetched by `+0x6ee19e4`.

What else follows `+0x7252530` [V]:

| Caller | Effect when unavailable |
|---|---|
| Frame root `+0x6f99a88` (at `+0x6f9b4c4`) | the member and search column flag is forced off (`+0x6f9b6f8`) |
| Title bar inputs `+0x72479c4` | header inputs cleared, side panels told to close |
| `+0x51cb9c0` | no channel header label |
| `+0x3989980` | chat root focus |

`+0x7252530` returns 0 whenever another page covers the channel; keep that test (`+0x7252480(ws, app)`). **Do not hook the inner `+0x72524c8`**: the channel list's inputs (`+0x71a672c`) use it too and would treat the server as down.

`+0x51bdc4c` (x8 out `AnyElement`, x0 ws, x1 window, x2 cx) chooses between Friends, store, forum, route pages, empty page and chat. The empty page `+0x701bd60` ("No Text Channels") is its only fallback; there is no "No Access" page for a channel. Hooking here alone would leave the header, search and member list in place.

- Both functions get window and cx, so Vinny can build and scroll its own elements [V for the arguments, G for scrolling].
- Window title: `+0x6fa214c` (`window_title.rs`). It builds the text from the route, so it will name the locked channel. Where it takes the name from was not read [G].
- Split view and call popout: `main_split.rs` (`+0x6f98340`, `+0x6f97f9c`, `+0x6f9814c`) and `+0x6fadb90` have their own panes. They were not read through. Popped-out channels may not use hook 5 [G].

## 3. Fetching

| Request | Where |
|---|---|
| Messages before the click | `+0x2c215ac` → `+0xbcd9e94` → `+0xbcdab0c(&client, ch, ..)`, `history.rs:663` "preload" [V]. No View test in it [V]; what the server answers [G] |
| Everything on opening | `+0xbce21ec(&client, ch, main, src, jump, msg)` [V]: server subscription, history, acks, call info, last channel, stored place, analytics |
| From the workspace | only `+0x6fb2ea0` leads there |
| Forum posts | `+0x3c311d0`, after the veto |
| Hover | `+0x2c21440`; no history call seen in it, only app channel and image work [G] |

With hook 3 the client select never runs. Two consequences [G]: the client keeps the previous channel as selected (`+0xbdc16d0`) and might mark its new messages read; and the locked channel is never stored as the last channel, which is wanted. If the first turns out to be real, `+0xbcdf5fc(&client, guild)` selects a server without a channel, as Discord does for Channels & Roles. It does more than that (landing channel, stored place), so test before using it.

## 4. Voice and stage

- Click: after the veto, `+0x6fb9cd0` → `+0x3f80190(ws, ch, cx)` → `+0x3e51f24` → "switch voice channel?" `+0x3f583ec` → join `+0x3f585c8(ws, ch, show, ?, cx)` [V].
- No View or Connect test anywhere on that path [V]. Today a click on a channel without Connect sends the join; the server refuses it [G].
- Hook 3 stops all of it, since the veto is asked first. The question doesn't appear either.
- Joins from menus, overlays and invites call `+0x3f585c8` by other ways (13 callers).
- Connected channel: `+0xbd9ed74(&client, ch) -> bool`, or `+0xbd9ced0(&client) -> Option<channel>` [V].
- A call in another channel goes on; `+0x6ffc508` only hides its view [V], [G] that the small call window then behaves.

## 5. Keys, history, mentions, links

- (Corrected in [[Show Hidden Channels - List]]: channels go through `+0x6fd3c50` only.) Previous/next channel and unread: `+0x6fcaac0`, `+0x6fd3c50`, `+0x6fd41cc` walk the channel list's rows (`+0x6fae420`), then open the place. Locked rows in the list can therefore be reached by keys; the open passes the veto [G for the last step]. The "unread" walk depends on the unread test in the List note.
- Back/forward: `+0x6fa7110` asks the veto before it walks [V]. To have the page in the history, push it as `+0x6fb9d48` does: `+0x6e6acc8(ws, app, &channel, &0u8)`. When the veto says "handled" the walk returns 0, "not opened" (`+0x6fa7a98`) [V]. So after a restart on a locked channel Discord goes on to Friends [G], and Back or Forward onto a locked channel may be taken as failed [G]. Not pushing locked channels to the history avoids both; that is the simpler start.
- Channel links: `+0x6faf124` opens a channel in the cache through `+0x6fafde8`, with no View test on this step [V]; an unknown one is asked from the server first. `+0x71c0bec` is the message "This link is to a server or channel you don't have access to."
- `<#id>` mentions: the "No Access" found in `+0xc1f8fac` belongs to the RPC interface, not to the chat. What a click on such a mention does in the chat was not found out [G].

## Risks

- **Cache lock**: `+0xbc73ac4` takes it, `+0x6eb1d24` releases it. Always release before calling an original or a ws function. Hooks 1, 3 and 4 are entered without the lock [V: the originals take it themselves].
- **Borrows**: reading an entity that is being updated panics (`+0xab1a24c`). Use the ws passed in; never update the Workspace again from inside these hooks.
- **Frame cost**: hooks 4 and 5 run while drawing. Test the route's channel once and return.
- **Cached regions**: each region is its own view. If only the permission changes, header or page may keep the old picture; `+0x6fc840c(ws, cx)` asks for a redraw. A change of channel should redraw both [G].
- **The user gains access** while the page is open: `locked` turns false and the frame draws a chat which the client never selected. Open the channel again with `+0x6fda768` at the next click or event [G].
- **Return registers**: hook 4 returns a pair in x0/x1.

## To check live

1. Click a locked text channel: `+0xbce21ec` and `+0xbcdab0c` are never reached with its id.
2. Wait for events in that server: the page stays.
3. Header, search, member list and chat box are gone, and come back on the next normal channel.
4. Locked voice channel: `+0x3f585c8` isn't reached; the same while in another call.
5. Back, forward, keys, a channel tab, split view, a popout, a restart with the page open.
6. The previous channel's unread state while the page is open.

## Hashes

`(start, end, FNV-1a)`

```
(0x35d9164, 0x35d9200, 0x542b6d05a03ff837)  open veto (hook 3)
(0x7252530, 0x7252578, 0x09db23c50bd179ee)  place unavailable? (hook 4)
(0x7227c7c, 0x7228744, 0x997409b116cf09c4)  region renderer (hook 5)
(0x6fb265c, 0x6fb2880, 0x9081604b72d56cf1)  open channel lost? (hook 1)
(0x2c215ac, 0x2c21790, 0xb2dee5599aee41d1)  mouse down on a row (hook 2)
(0xbcdab0c, 0xbcdb174, 0xf5b7342979c778e3)  message preload
(0xbce21ec, 0xbce3824, 0x3b56adf0ebcbd393)  client select
(0x3f585c8, 0x3f588a8, 0x70c38d1444beeeef)  voice join
(0x3f80190, 0x3f80348, 0x8101cc047091d93f)  voice row click
(0x6ffc508, 0x6ffc5a0, 0x508a9cb9707d4894)  show channel as route only
(0x6ffc7a4, 0x6ffc934, 0x9388679c56c3f12e)  channel type, sets the server
(0x6e6acc8, 0x6e6ad5c, 0x685e933c49da174b)  push history
(0x6fad4c0, 0x6fad904, 0x6c26613a2da0665c)  publish
(0x6fc840c, 0x6fc84e4, 0x6d0d20ad0edb1681)  redraw the frame
(0x6f96b48, 0x6f96bec, 0x53fa581cf474bb43)  route channel (ws, app)
(0x6f96aa4, 0x6f96b48, 0xc609f23bacab4265)  route server (ws, app)
(0x6f969f4, 0x6f96aa4, 0x962f738fb727f82b)  route page (ws, app)
(0x6fb9d48, 0x6fba07c, 0x66842dfd937ccf41)  open channel
(0x6fb14cc, 0x6fb17cc, 0x2525db6a4b74db43)  show channel
(0x6fba8dc, 0x6fba90c, 0x4988dd237b7d570f)  open from a row
(0x6fda768, 0x6fda7c8, 0x3f5b38622a392709)  open, never connects
(0x6fb2ea0, 0x6fb3054, 0x46463ee7e2abd6ef)  workspace to client select
(0x3c3c640, 0x3c3c878, 0x189e7c706c68c727)  land on a channel
(0x6ee2a34, 0x6ee2a54, 0x80f61128e50fa3e0)  fetch the veto
(0x51bdc4c, 0x51be200, 0x6a5e93fb59120e43)  page
(0x51c7620, 0x51cb8fc, 0xe3204a8cf9b2a8a7)  channel header
(0x9239d0c, 0x923a134, 0x4edc82a0067510aa)  outage page
(0x9239a3c, 0x9239d0c, 0x0b49ea6a936a615f)  outage header
(0x72479c4, 0x7247e30, 0x4e31a09c5355122c)  title bar inputs
(0xbd9ed74, 0xbd9ef04, 0x930a912d95a13d1e)  connected to this channel?
(0xbd9ced0, 0xbd9cf64, 0x8d600d212b432048)  connected channel
(0xbc73ac4, 0xbc73ad4, 0xe4fc3e516754011e)  lock the cache
(0x6eb1d24, 0x6eb1d80, 0x1ba0e067a6177ed2)  unlock
(0xe0e8794, 0xe0e88d8, 0x4c0eb9e88a69c9e4)  channel by id (cache + 0x3b00, &id)
(0xe162300, 0xe162b54, 0x6f1b6495c0605691)  permission bits (guard pointer + 0x10, id)
(0x7069110, 0x706919c, 0x190129e65c7dae80)  session (cx)
(0x9567018, 0x9567020, 0x71e0d9b63650a972)  &client (session)
```

Channel record: server Option at `+0`/`+8`, flags `+0x88` (u64), type `+0xbc` (u16).

## Back and forward (2026-12-24) [V]
- The history step `+0x6fa674c` takes the next entry and calls `+0x6fa6558(ws, entry, window, cx)`. For a channel it asks `+0xe056414(cache, channel)` whether the user can go there; a no drops the entry. Only then comes the walk `+0x6fa7110`, which opens the channel through `+0x6fda768`, and that asks the veto `+0x35d9164`.
- The walk's own veto question (before opening) comes only when its x3 is 1; for back and forward x3 is 0.
