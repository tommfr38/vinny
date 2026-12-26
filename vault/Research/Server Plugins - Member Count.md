# Server Plugins - Member Count

Vencord's `memberCount`. Stable 2.0.102170, offsets from vmaddr `0x100000000`. [V] read in the binary, [G] a guess. **Status: works, seen on screen on 2026-12-26: server tooltip, counts on the member list, all three counts' tooltips (the voice one with a made-up number).** Code: `crates/loader/src/member_count.rs`, settings: `crates/vinny/src/plugins/member_count.rs`.

## How it works
- **Server tooltip**: Vinny replaces `+0x1bd124c`, which makes what is below the name. Discord's runs, then the counts go above its result. Both copies of the server list use this function, so BetterFolders' second one gets the counts too [V].
- **Member list**: Vinny replaces `+0x2bb1424`, the step that puts the heading for screen readers (`Option<Div>`, "member-list-heading", from `+0x2baec90`) into the box "member-list-aside". It has one caller, `+0x2bbe894`, reached only when there is a list to show. Discord then adds a banner (`+0x2bbe8c0`) and the list (`+0x2bbe920`), and the box is a column, so counts added after the heading are on top [V]. Without a server (a group) nothing is added.
- **Tooltips in the member list**: an ordinary child would be painted under the rows. An invisible area over each count holds the tooltip and is gpui's `deferred`, painted after the window's other boxes. The area is deferred too, because a hover group is only known while it is painted. The area also has an element id and an empty hover style, so that gpui draws again when the mouse comes or goes (next section).
- **Under Vinny's own windows** (question, ViewRaw, translate, reviews, Server Info, permissions, new category, timestamp picker) the counts have no tooltips: those windows aren't deferred, so a tooltip would show through. Asked while the list is drawn; when the mouse comes to a count the list is drawn again first, so an area left from before shows nothing. A list drawn that way is drawn again once the window is gone (looked for every 0.25 s on a thread), because the list is a view of its own and may otherwise keep its old picture [G].
- **Numbers** are read from Discord's cache under its lock while drawing. Discord's own code takes that lock in both places, and none is held at the hook points [V].
- **Changes**: 0.4 s after an event that can change a number, a thread reads again what was drawn. Windows are drawn again only if a number differs, at most every 1.5 s. The last four member lists are followed, so two windows can show different ones. A server's tooltip is followed for 8 s after it was last drawn, since nothing tells when it goes.
- **A thread's members** are counted on Vinny's thread, never while drawing. The last count is shown; "?" before the first.
- **A server without an online count**: Vinny has Discord ask for the list of its default channel, once per server and sign-in, 200 ms apart (Vencord's preload). If nothing could be sent, it tries again every 5 s while "?" is shown, five times; after that the next draw asks again. No web request of Vinny's own.

## Why the total's tooltip never showed
- `group_hover` only chooses the style **when the box is drawn**. Something must ask for that draw when the mouse comes or goes. gpui's listeners do (a box's own hover style: `+0xaae991c`; a group's: `+0xaae9e30`): on a change they notify the view that was drawing. Both return without doing anything if the box has no hover state [V].
- The hover state is made while the box is laid out for painting (`+0xa9878b8`, at `+0xa9879ec`), for a box with a hover style or a group hover, and only if the box has an element id: at `+0xa9879b0` a box without one is skipped [V]. Vinny's areas and tooltips had no id, so nothing was ever drawn again for them.
- So a tooltip showed only if something else drew the member list again while the mouse was on the count. For the online count something did; **what it was is not known**. That the total got no such draw is the explanation that fits the code, not something measured [G].
- Ruled out in the binary [V]: the loop over deferred draws treats the second as the first (id stack, view, offset, own range of mouse areas); Discord's own order for hit tests (`discord_hit_order.rs`, `+0xaa4fc3c`) keeps every range; the hit test (`+0xa9eea78`) stops only at a blocking box, and these don't block, so the first's 300 px wide part can't cover the second; a group is found by its whole name.
- **Fix**: each area has its group's name as id and an empty hover style. All three counts are made by the same code with different names, so the voice count's works by the same reasoning. One deferred element for the whole row would not help: it would have no hover state either.
- **For other tooltips made with `composer::tip_at`**: a box without an id doesn't draw itself again on hover. They work where something else redraws. A shared fix would belong in `ui.rs`.

## Functions
| Range and hash | What |
|---|---|
| `(0x1bd124c, 0x1bd2044, 0x9b64a8657a5fb8de)` | `(&self, window, app) -> Option<element>` (x8, 0x20 bytes, first word 0: none). **Replaced** [V] |
| `(0x2bb1424, 0x2bb148c, 0xc71b9cc4e2842fa0)` | `(box, Option<heading>) -> box` (x8, 0x88 bytes). **Replaced** [V] |
| `(0xa0789a8, 0xa078a24, 0xf2e5313fcc2f4839)`, `(0xa077f4c, 0xa077fd4, 0x3bc58eee346c19c2)` | `(box, &child) -> box`: the banner, then the list [V] |
| `(0x9fcae20, 0x9fcb014, 0xda7fc964ca43a9bf)` | `(&{element, priority}) -> element`: gpui's `deferred`, 0x28 bytes [V] |
| `(0xab7cba4, 0xab7cbfc, 0x96e5bdd5f3f5a5f0)`, `(0xab7cbfc, 0xab7cc74, 0x7513c429f7ba7090)` | a deferred element: lays its child out; hands it to `defer_draw` (`+0xa9f6528`) [V] |
| `(0xab74b48, 0xab74ba4, 0x6302e14a7c23e645)` | `(&Div) -> *Interactivity` [V] |
| `(0xab763a4, 0xab763fc, 0xd8fe727088d1429d)` | a box's id, `+0x3c8` in it (0xff: none; 2: a string at `+8`) [V] |
| `(0xa9878b8, 0xa987cec, 0x78ec01162f9751eb)` | makes a box's hover state [V] |
| `(0xaae991c, 0xaae9adc, 0x673a178430758b1f)` | on a mouse move: notifies the view (`+0xa9e8e0c`) when that state changes [V] |
| `(0x2bbc328, 0x2bbfcf4, 0x8d3a111d9a904bb7)` | draws the member list; its frame is read [V] |
| `(0x2bba78c, 0x2bba924, 0xa4fb5486a2fdd23f)` | `(has server, server, has channel, channel, &client)` -> the same four for the list to show [V] |
| `(0xe0796d8, 0xe0797f0, 0xde99960caf7cb909)` | `(cache, server) -> (has, total)` [V] |
| `(0xc619398, 0xc6193f4, 0x2cd316986911c375)` | `(cache, channel) -> channel`: a news thread's parent [V] |
| `(0xe160e78, 0xe16127c, 0x75685d1401efcfc8)` | `(cache, channel) -> &member list` or 0 [V] |
| `(0xc61a6a0, 0xc61b37c, 0x55513eefc341fb60)` | `(cache, &channel record) -> 0x38 bytes`: a thread's rows [V] |
| `(0xc61598c, 0xc6159c8, 0x25720458f93306b3)` | `(&that)`: frees it [V] |
| `(0xdebef60, 0xdec1644, 0x4379e4e0a52c58c4)` | applies GUILD_MEMBER_LIST_UPDATE [V] |
| `(0xde2778c, 0xde279a4, 0x0178afb752dbc13b)` | `(table, id, number)`: a general insert, used there for the online count [V] |
| `(0xde4baf0, 0xde4bfb4, 0xa2eac30c78eb36e2)` | `(voice states, &state)`: puts one in [V] |
| `(0xe164e58, 0xe1651b0, 0x5168f280ebc7bc75)` | `(cache, channel)` -> its voice states [V] |
| `(0xe174554, 0xe17456c, 0xa40472c9c490a8bc)` | `(cache, channel) -> bool`: you can view it (ShowHiddenChannels' hook; it answers truly here) [V] |
| `(0xe050f00, 0xe051284, 0xc84bfb083fd21801)` | `(cache, server) -> (has, default channel)` [V] |
| `(0xe16af8c, 0xe16b094, 0x60a214fc137fd3dc)` | `(cache, server) -> bool` (entry end `-0x8`): opening such a server asks for no list [V]; what kind it is [G] |
| `(0xc62c2e0, 0xc62c330, 0xabfc927caf08f974)` | `() -> [[0, 99]]` [V] |
| `(0xbce3fe0, 0xbce410c, 0x5940d79545caa8cb)` | `(&client, server, channel, &ranges moved in, flag)`: asks for a list, from any thread [V] |
| `(0xbce96e4, 0xbce9864, 0x9f7e7eaa3664e13b)` | opening a server; calls the last three, but does nothing while the member list is hidden [V] |

The flag of `+0xbce3fe0`: with 1, a channel that already has ranges keeps them and nothing is sent; with 0 they are replaced, which would undo the scrolling of an open list. Vinny passes 1, as Discord does. Discord keeps 5 channels per server [V].

## Offsets
- Tooltip closure: `&client` `+0x38`, server `+0x40`, "invites paused" `+0x48` [V].
- Member list's frame at the call: the four words of `+0x2bba78c` at sp `+0x120`, client at `+0x160`; the context is in x20, its first word is the App; the window is in x21 (argument x1, kept at sp `+0x50`, loaded again at `+0x2bbe300`, which every way to the call passes) [V].
- Member list: groups pointer `+0x20`, length `+0x28`; each 0x20: id pointer `+8`, length `+0x10`, count u32 `+0x18` [V].
- Thread rows: Vec (cap, pointer, length) of 0x30; first word `1<<63` or `(1<<63)+1`: not a heading; else id pointer `+8`, length `+0x10`, count u32 `+0x28` [V].
- Cache: servers `+0xbde8` (0x3c8 each); online counts `+0xc2c0` (`{server, count}`, 0x10 each). A table is: control bytes, mask, left, count, hasher; entries lie before the control bytes [V].
- Server entry, from its end: total `-0x1b8` has, `-0x1b0` count; voice states `-0xb0` (0x70 each: person, then the state; in the entry `+0x18` has channel, `+0x20` channel) [V].
- Channel record: type u16 `+0xbc` [V].

## Different from Vencord
- The counts stand above "invites paused" in the tooltip, not below it.
- The microphone is Discord's own `icons/Microphone.svg`, not Vencord's drawing.
- `green-360` and `primary-400` have no names in this Discord: fixed colours `#23a55a` and `#80848e` [G]. The dot and ring use `status-online` and `icon-status-offline`.
- All three options work at once; two need a restart in Vencord.
- When no list has come since the plugin was switched on, the default channel's cached list counts, then Discord's own online count.
- Vencord also follows the member list while it is hidden. Vinny doesn't; tooltips use the default channel's list.
- Thousands are always separated with commas.

## Unsure
- FakeNitro's Drive popup is not among the windows that turn the tooltips off: `drive_upload::draws_in` is also true while files only wait above the chat box, and the module offers nothing for the popup alone. A tooltip can show through that popup. The same for translate and reviews opened over Vinny's settings.
- A tooltip already open when a window of Vinny's opens by a key may stay until the mouse moves away [G].
- A server's tooltip kept open for more than 8 s may not follow a change any more, and "?" may stay in it until it is opened again [G].
- The deferred tooltips have priority 0. Whether Discord's dialogs and popouts are painted above that [G]; if not, a tooltip could show through one while the mouse is over the counts' place.
- Text sizes 14 (tooltip) and 16 (list) [G].
- Whether an open tooltip changes from "?" to the number by itself [G].
- Whether READY fills the total of every server [G]; without it nothing is shown.

## To see on screen
1. Tooltip of an opened server, and of one never opened ("?" first, then a number). Also in BetterFolders' second list, and one with "invites paused" or people in voice.
2. On top of the member list: centred, list below it, still scrolls to its end.
3. Its three tooltips, each reached from below, from the side, from the count beside it, and with a fast jump of the mouse; each gone when the mouse leaves, also when it goes to the next count (only one at a time): below the counts, not cut off, over the rows; also with a dialog or popout open above the counts.
4. Join and leave voice: the number changes and disappears at 0.
5. A thread ("?" for a moment, then the number), a news thread, a private channel; a DM and a group show nothing.
6. Member list hidden and shown again; a narrow window.
7. Open ViewRaw or Server Info in a window that shows the counts, and move the mouse to where they lie: no tooltip. Close it: within a second they work again. The review and timestamp messages at the edge ("toasts") turn them off too, while they show.
8. Each option off, then the plugin off: Discord as before.
9. A second account on screen; two windows with different lists.

## Tests
The tests of `vinny` and `vinny-loader` pass without warnings, and the module's guard test (`--ignored member_count::`) against the frozen build passes.


## A false alarm (2026-12-26)
The total's tooltip "never showed" in four screen tests. Claude's own floating panel lay over the window from there to the right: it takes the mouse and screenshots don't show it (the same happened on 2026-12-25, [[Log/2026-12-25]]). With the window moved it worked. The id and hover style on each count (see the fix) stay: read in the binary, gpui needs them to draw again by itself.
To list what really lies on the screen: `CGWindowListCopyWindowInfo` in a few lines of Swift.
