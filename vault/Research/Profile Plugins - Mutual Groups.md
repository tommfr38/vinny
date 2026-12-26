# Profile Plugins - Mutual Groups

MutualGroupDMs in the full profile. Stable 2.0.102170, offsets from vmaddr `0x100000000`. [V] read in the binary, [G] a guess.
**Status 2026-12-26: works, seen on screen: the tab with its number, empty and with groups, with six tabs (the bar scrolls sideways), a click opens the group.**

## How it works
1. Hook TABS. Plugin on, not a bot, not yourself: note the drawing in a thread-local. Vinny's tab open: call the original with tab 4 (argument only).
2. Hook LABEL: while ours is open, its first call in TABS (the page's spoken name) gives our label.
3. Hook DONE: while ours is open, the first call (before BAR) gets Vinny's page instead; drop Discord's box. BAR ends that phase.
4. Hook BAR: add an item `fp-tab:vinny-mutual-groups`, gap 24 to 16, replace the selected id if open.
5. Hook PRESS, then always call the original (it frees the event). Our tab: SELECT(view, 0, cx), remember (view's entity id, user). Another `fp-tab:`: forget it, notify. `fp-vinny-group:{id}`: open the group.
6. Ours stays open only while view `+0x922` == 0 and `+0x925` == 0 and the user is the same. That also covers tabs Discord changes by itself, so SELECT needs no hook.
7. Groups: a Vinny thread reads the cache (first draw waits 5 ms at most, asked again after 1 s, window redrawn if changed).
8. Wiring: a `Tweak` in `plugins/tweaks.rs`, `native.rs` (TWEAKS, LIVE), `lib.rs` (after cached messages). The old text-only `plugins/mutual_group_dms.rs` is gone. `name_facts.rs` lends its name readers.

## Hooked
| Name | Range, hash | What |
|---|---|---|
| TABS | `0x7502dbc`..`0x7505f24` `39ced1207d5d25a9` | `(&ctx, tab w1) -> box`: page first, then bar; one caller, `0x7582968` [V] |
| LABEL | `0x755cfa8`..`0x755d150` `57f0c98fdf637ef6` | `(x8 out string, tab, 4 more words)`; first call in TABS is the panel's spoken name [V] |
| BAR | `0x753344c`..`0x753351c` `f6b8ae1a429a8a90` | `(&builder, theme) -> box`; only TABS calls it [V] |
| DONE | `0x744c9a4`..`0x744ca08` `60645f7ee4c20a17` | `(box) -> box`; in TABS at `0x75049ac` (page of tab 4/5) and then `0x750369c` (bar) [V]. Used elsewhere in profiles: only act inside TABS |
| PRESS | `0x7584598`..`0x75867d4` `e0aad46b617e096f` | `(view, &event, &cx)`; unknown ids end in nothing [V] |

## Called
| Name | Range, hash | What |
|---|---|---|
| SELECT | `0x7554a14`..`0x7554bb4` `4ef440cd246500ce` | `(view, tab, &cx)`: always notifies; tab 0 sends no analytics [V] |
| NAME | `0x9567020`..`0x956704c` `5f19d91b9c525786` | `(view) -> (u64, u64)` session name; Discord calls it on the view itself [V] |
| IN_WORKSPACE | `0x7002870`..`0x70028a0` `a1d6efbfcc0ea958` | `(name0, name1, app, data, table, 1, table if skipped)`; runs `table+0x18(data, workspace, window, &cx)` deferred; table = drop, size, align, call [V]; frees the box (`0x7286c1c`, when it unwinds too) [V] |
| skipped table | `0x19e19b80` | from `0x2137564`..`0x21375ec` `066c7f17074ede49`, which opens a channel this way [V] |
| CLOSE_ALL | `0x6ff6fa4`..`0x6ff6fd0` `ea1c23b747e04afb` | `(workspace, &cx)`: closes every dialog in every window (`0x6fda2b0`..`0x6fda384` `f9b82f5546d22ac8`, workspace `+0x8b8` and the list at `+0x6c8`), then `0x6ff6ed0`..`0x6ff6fa4` `46da19bc75bb5d5f`. The full profile is such a dialog (`USER_PROFILE_MODAL_KEY:`). Discord calls it right before opening a DM from a profile (`0x3083920`) [V] |
| OPEN | `0x6fda768`..`0x6fda7c8` `3f5b38622a392709` | `(workspace, channel, window, &cx)` [V] |
| ALLOC | `0x5063058`..`0x50630c8` `4b093a0992eee73d` | `(size, align)` |
| TEXT_OF | `0xab87f04`..`0xab87f40` `3358b26630209de8` | `(&string) -> (pointer, length)` |
| DROP_STRING / DROP_NODE | `0x9be4c`..`0x9be7c` `6afedb3e9d010487` / `0x9d405e8`..`0x9d40600` `6d9d7b6b5c87bbcc` | `(&it)` |
| GROW | `0xec7028c`..`0xec702ac` `a93913b15edc91c9` | `(&vec, length, more, align 8, size 0x68)` |
| new box | `0x55018e8`..`0x55018ec` `edc3bbe49fd7ece2` | `() -> box` |
| id | `0x9a5a4e8`..`0x9a5a5dc` `5b493d2177afb2a5` | `(box, pointer, length)` |
| child | `0x9a5a5dc`..`0x9a5a65c` `eee8f6dcc7ef5e74` | `(box, box)` |
| column | `0x9da085c`..`0x9da092c` `e84f5307df7b909a`, `0x9da1914`..`0x9da19e4` `ff6d9ad67c00d816` | |
| rest of the room | `0x7719940`..`0x77199b0` `1d1d105593fe8d98`, `0x7719b54`..`0x7719ba0` `1aa1aa34d8cf8fde` | |
| one line | `0x7a74e30`..`0x7a74e8c` `5cb4f57e9862d7a5`, `0x75b19b0`..`0x75b1a00` `389c7011e98d0af2`, `0x75b1920`..`0x75b19b0` `af85efe8a3bf9b46` | |
| text style | `0x7719d14`..`0x7719d68` `8cef8e494f4a5d16` | `(box, w1)`: 0x13 name, 0xd small |
| colour | `0x7719c64`..`0x7719cbc` `1ac5f733ee81d167` | `(box, w1)`: small line = u32 at theme `+0xad0` |
| name text / text | `0x7490244`..`0x749032c` `4201280cddcb4ec0` / `0x76a831c`..`0x76a836c` `e10316a98963d89d` | `(box, &string moved)` |
| row | `0x755caa0`..`0x755ccfc` `a450de0a2836b130` | `(&key, &spoken, &press id, theme)`, strings moved |
| avatar | `0x963fda0`..`0x963fe04` `514495051d5453b1` | `(x8 out 0xa8 bytes, &key, &name)` |
| its address | `0x963ff24`..`0x96400e8` `b732cf64664cc437` | `(x8 out, &avatar moved, &address or 0xff)`; then byte `+0x90` = 4 for 40 px |
| avatar's box | `0x98e6824`..`0x98e6b24` `af1145fa4a31c942` | `(&avatar, theme)`, then `0x76e085c`..`0x76e08d0` `34fa6b4deb948894` `(box, 1)` |
| empty page | `0x755bdfc`..`0x755c198` `fc96b56a1ce19b36` | `(&heading, &body or 0xff, 0, theme)` |

List: new, id, column, rows. Row: row, avatar, then (new, rest, column) with name (new, line, style 0x13, name text) and small line (new, line, style 0xd, colour, text) [V: servers' and friends' rows].

## Relied on
Full profile `0x757f90c`..`0x7584598` `ed18b4c247229db4`; which tab is open `0x7554f5c`..`0x75554cc` `60a9729f3dd5f6f6`; pages drawn elsewhere `0x73976c0`..`0x7397744` `4c08d4c6510ecf78` (tabs 1, 3, 6, so not 4) ; items `0x72ed728`..`0x72edb68` `709c3be979e0f22e`; builder `0x744af28`..`0x744b104` `d6ec5728c619e278`, `0x744b104`..`0x744b14c` `c6074dfb10a34774`, `0x744b1c4`..`0x744b23c` `b0a9f33a75d1e48a`; keys `0x755cedc`..`0x755cefc` `d3362098aa78a1cd`; rows of servers `0x7431c6c`..`0x7432a04` `493e2963ab820dba` and friends `0x7432a04`..`0x7433d34` `eb2dd01fa61e542f`; a channel as JSON `0xca62a14`..`0xca63154` `9d14298f2b1d3604`; Discord's opener closure `0x2169994`..`0x21699b4` `8192646f123a35b2`.

## Layouts [V]
- ctx: `+0x00` view, `+0x08` &cx, `+0x18` theme holder, `+0x30` the tabs. Theme = holder `+0x18`, plus 0 / 0x70 / 0x10 for holder `+0x10` = 0 / 1 / 2. cx: `+0x00` App, `+0x08` entity id.
- View: client `+0x20`, user `+0x788`, chosen tab `+0x922`, "no longer counts" `+0x925`.
- Tabs: 0 about, 1 commands, 2 activity, 3 board, 4 mutual-servers, 5 mutual-friends, 6 wishlist, 7 data-access; ids are `fp-tab:` and the key.
- Builder (0x120 bytes): items `Vec` `+0x00` (capacity, pointer, length), gap `+0x20` = u32 1, f32 `+0x24` (24), selected id `+0x58`.
- Item (0x68): 0 at `+0x00`, spoken label `+0x10` (0xff none), id `+0x28`, label `+0x40`, badge `+0x58` (0xff none), zeros `+0x60`.
- Event of a press: `+0x00` = 0, `+0x08` = `1 << 63`, id string `+0x10`.
- Channels: cache `+0x3af0`; entries' pointer `+0x28`, count `+0x30`, 0xc0 each. Entry = record: last message `+0x20` (1, then the id), id `+0x58`, name `+0x60` (shared text), private part `+0x90` (0 none), type u16 `+0xbc` (3 = group).
- Private part: recipient ids `+0x18`/count `+0x20`, icon `+0x40` (shared text), records `+0x58` -> pointer `+0x08`, count `+0x10`, 0x90 each, used if there are no ids.
- User: username `+0x18`, id `+0x28`, display name `+0x30`, bot byte `+0x82`. Signed in: cache `+0x3870` (2 = nobody), its id `+0x28`.
- Group picture: `https://cdn.discordapp.com/channel-icons/{id}/{hash}.webp?size=80`, else `group_dms/icon{(id >> 22) & 7}.png`, a picture in the app.

Checks for the frozen-build test: `0x7554fcc` = `39420afb` (bot byte), `0xca62b50` = `91018263` (name), `0xca62c24` = `91008263` (last message), `0xca62aec` = `9102f263` (type), `0xca62ac0` = `91016263` (id), `0xca62d30` = `f94012e8` (recipient count), `0xca62d4c` = `910042e3` (recipients), `0xca62dec` = `910102e3` (icon).

## Differences from Vencord
- The gap between tabs is 16 px [G: chosen by eye for Discord's 24].
- The list follows the cache while the profile is drawn; Vencord's stays as it was when opened.
- No tab where Discord shows no tab bar at all.

- Rows and their spacing are those of Discord's own Mutual Servers page. Vencord sets a 12 px gap and moves its list 12 px to the left, to look like the web client's neighbouring tabs [G].

## Unsure
- Whether six tabs fit the width. Whether something of Discord's changes `+0x922` right after opening, which would close Vinny's tab.

## To see on screen
1. A friend with shared groups: the tab stands last, "N Mutual Groups"; one: "1 Mutual Group"; none: "No Mutual Groups" and the empty text.
2. Open it: marked as selected, rows look like Mutual Servers, pictures with and without an icon, names, "N Members", DM list order.
3. Click a group: the profile closes, the group opens.
4. From Vinny's tab to each of Discord's, About too, and back. Close and reopen; another person's profile.
5. No tab for a bot or yourself. Plugin off while the tab is open: Discord's own page at once.
6. With two accounts signed in: the groups of the one on screen.

## Review 2026-12-26
No crash fault found (the review was cut short). Fixed:
- [x] 1. Groups without an icon: no `data:` address any more. Discord's own `0x94c79f4`..`0x94c7be4` `f3c35e5195a12fc5` (a group's picture) answers with the name `group_dms/icon{n}.png` (template at `0x16350b64`, n = `(id >> 22) & 7` from `0xd32dd30`..`0xd32de64` `20f850defe37d265`) and its caller at `0x6bb168c` hands that to AVATAR_URL and AVATAR (`0x6bb1830`, `0x6bb1878`) [V]. Vinny gives the same name.
- [x] 2. Empty name or icon hash: `emoji_facts::shared_text` already answers None for length 0; test added.
- [x] 3. `known()` waits 5 ms only when the key is new.
- [x] 4. List spacing: left as a difference, see above.

Checked:
- [x] 5. Callers [V]: TABS `0x7582968`; LABEL `0x72ed7c8` (a tab's item), `0x7503410`; BAR `0x7503698`; PRESS `0x741f020`; DONE eleven, in `0x72e64b0`, `0x7502324`, TABS and the full profile `0x757f90c`. Only calls inside TABS on the same thread can meet Vinny's state.
- [x] 6. In the full profile each cache lock before `0x7582968` (`0xbc73944`) is dropped again (`0x746d1d0`) before TABS is called [V, read in order, not every branch]; whoever draws the profile wasn't traced. The wait ends after 5 ms in any case, so it can't hang. The thread holds only the cache's lock while it reads, none of Vinny's.
- [x] 7. CLOSE_ALL goes through the main window's dialogs and then each entry of the list at workspace `+0x6c8` [V], so a dialog open in another window closes too, as with Discord's own "message" button in a profile. It does nothing while workspace byte `+0x328` is set (meaning unknown).
- [x] 8. PRESS compares the id with its list and ends at `0x7585cc0`, which frees the id once; the general clean-up at `0x7585d28` skips this kind of event [V]. `fp-tab:` with an unknown key matches none of the eight.
- [x] 9. The call behind view `+0x927` is `VIEW_NEW_CONTENT_TAB_BADGE`: sent once if tab 6 (Wishlist) has its badge and isn't the tab drawn. Drawn as 4 or as About, it is the same; no tab is reported as opened [V].
- [x] 10. Account 0 in `with_client` falls back to the newest client, which with several signed in can be the wrong account. Vinny's tab is now left out while the account isn't known.
