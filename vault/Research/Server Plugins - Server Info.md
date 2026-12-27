# Server Plugins - Server Info (ServerInfo)

Vencord's `serverInfo` for Discord Phoenix stable 2.0.102170. Offsets from vmaddr 0x100000000.
[V] = read in the binary, [G] = a guess. **Status (2026-12-26): works, seen on screen: all four tabs, banner and icon viewer, a person's profile and menu, the owner of a server not opened before and of your own.** See the last section.

## Code
- `server_info.rs`: the switch, both menu lines, everything read from the cache, the member request.
- `server_info_dialog.rs`: the window, presses, keys.
- `menus.rs`: `HeaderLine`, `HEADER_LINES`, `set_header_line`, `add_header_lines`, `line_row` and the test `a_plugins_header_row_ends_the_group_with_privacy` are copied from PermissionsViewer (part D), without its Mute part and its `icons::SAFETY`. Own additions: `icons::INFO`, `USER_MENU`, `open_user`, `run_opening` (split out of `open`), `Opening.items`.
- Small additions: `friends::people`, `question::root_context`, `ui::add_picture_at`; some constants and functions of `name_facts.rs`, `review_dialog.rs`, `pin_dms.rs`, `raw_data.rs` are now `pub(crate)`.
- `crates/vinny/src/plugins/server_info.rs` replaces the `/serverinfo` command.

## Found
- Icons: `CircleInformation` 0x7b, `PrivacyAndSafety` 0x200 [V: icon list].
- **A server's JSON** [V]: `raw_data::read(&Of::Guild(id), account)` on a thread. `properties` (`0xca84e98`) has `id name icon banner splash owner_id description features preferred_locale premium_tier vanity_url_code verification_level premium_subscription_count`; beside it `roles`, `joined_at_ms`, `member_count` (`0xca88478`).
- **Channels** [V]: `CHANNEL (0xe0e91d4, 0xe0e9318, 0x0f1376040cdfaea6)` reads them so: cache+0x3af0+0x28 pointer, +0x30 count, records of 0xc0 bytes, id at +0x58. In a record: has server +0, server +8, type +0xbc. Check each with `CHANNEL(&id) == record`.
- **Asking for members** [V]: `NEEDS (0xbcde0e0, 0xbcde1a8, 0xdbe00a91bdff15e7)` `(&client, view, has server 0/1, server, ids pointer, how many)`. One entry per view in the queue at cache+0x8f00 (list +0x38, count +0x40, 0x40 bytes each: server option +0/+8, ids +0x10, view +0x28, waiting +0x30, due +0x38 = now + 500 ms). No ids: the entry goes. A view's number comes from `VIEW (0xb869270, 0xb8694e8, 0xcc5d54654363537a)` `(&client, &location)`, a counter at cache+0x8f90. Both take the lock themselves.
  - Under it: `(0xb834154, 0xb8342fc, 0x9cfe507ec1c9ae4b)` compares, `(0xb8646a0, 0xb864940, 0x342ca4efc12094ca)` and `(0xe0abeec, 0xe0ac3b0, 0x30435bea182462b9)` store, `(0xbcddfbc, 0xbcde0e0, 0x84ed37fc5d6d2171)` wakes, `(0xdeeebe0, 0xdeeed2c, 0xdf29aba6d3b48fa5)` collects what is due, `(0xe0ac3b0, 0xe0adeec, 0x6d038e469c48acab)` sends, 100 ids at a time.
  - Vinny's window has a view number of its own, so the chat's entry isn't touched. It asks for everybody still missing at once and clears the entry when it closes.
- **Discord's user menu** [V]: `USER_ITEMS (0x725b600, 0x725b68c, 0x2a26fbc91c7bb0a3)` `(user, has server, server, has channel, channel, &mut Workspace, &mut Context<Workspace>) -> Vec<item>` through x8, called inside an update of the Workspace. It goes through `(0x713771c, 0x713780c, 0x554c30aa4ab03eb7)` and `(0x7133fb4, 0x71342b8, 0xb6d764f0cb52a440)`. The items go to `OPEN (0x713756c, 0x7137670, 0xdb761e37761a9580)` in the same update.
- **Presence record** [V], from `RECORD (0xe157ca0, 0xe157da0, 0x215d4baadf74b728)` `(cache, user)`: activities pointer +0, count +8, own status byte +0x15. Status numbers there: 0 online, 1 idle, 2 dnd as in `platform_status.rs`; 3 invisible and 4 offline [G].
- **Activities** [V]: entries start 0x10 past the pointer, 0x190 bytes each. Application id option +0x0/+0x8; name +0x128/+0x130, state +0x138/+0x140, details +0x148/+0x150 (shared texts: pointer, length); which one to show +0x189 (0 name, 1 state, 2 details); type +0x18a (0 playing, 1 streaming, 2 listening, 3 watching, 4 custom, 5 competing). Read by `0xb7c2610`, `0xb829bf8`, `0xa8a9808`, `0xb8405c0`, and Discord's own status line `(0xe872680, 0xe872a70, 0xba51158094d702fa)` `(&activity, flag)`.
- Is a member: `MEMBER (0xca4d360, 0xca4d454, 0x93d8ffd42b3660a7)` `(cache, server, user) -> member or 0` (`name_facts.rs`).

## Vencord's details to keep
- Fields in order: Server Owner ("Loading..." until known), Created At, Joined At ("-"), Vanity Link (`discord.gg/CODE` or "-"), Preferred Locale ("-"), Verification Level (None, Low, Medium, High, Highest, or "?"), Server Boosts `N (Level N)`, Channels (count, or "?" for 0), Roles (without @everyone).
- Tabs get their ` (n)` only once opened. The banner (334 high, viewer 1024 wide) is on the first tab only. Icon 48, viewer 512 by 512; the acronym without one.
- One member request per people tab per opening.
- Channels are those you can see, categories counted: Vencord takes only "- null category" off the count (GuildInfoModal.tsx:202).

## Differences from Vencord
- Times are the Mac's short date and time; Vencord writes "Today at" and the like.
- The user menu is opened without a channel; Vencord passes the one selected in that server.
- Rows are drawn by Vinny: the status is a plain round dot (no phone or moon shape), and a custom status shows its text without its emoji.
- On the people tabs the header, with the description on one line, and the tabs stay in place while the list scrolls; the scroll bar can't be dragged.
- The status and activity are read when a list is read, and don't change while it is open.
- The activity text is made in English from the activity's fields, not by Discord's own function.
- The banner is laid out as 16:9 and cut at top and bottom; one of another shape is not measured.

## Unsure
- The member request has never been seen to go out; its path was only read.
- [G] The right-click menu's group id `privacy`. [G] What Discord's user menu does for a user it hasn't cached.
- [G] Discord's user menu and profile are painted above this window and get the keyboard.

## Tests
First full run: all passed, no warnings (vinny 369, loader 642). The ignored guard test found one wrong constant in the test itself (the encoding of `ldrb w10, [x0, #0x18a]`, now 0x3946280a); the ignored tests of `menus`, `review_dialog` and `name_facts` pass. Then the guard of `0xe872680` was added; the run after that: all passed, no warnings, and the ignored guard test passes too.

## To check on screen
1. "Server Info" in a server's right-click menu, and with the icon in the server header's menu; both gone when the plugin is off. Order with PermissionsViewer on.
2. The first tab against Vencord's: every field, a server with and without icon, banner, description and vanity link.
3. Icon, banner and owner's picture open the viewer, above the window; Escape closes the viewer first, then the window.
4. The people tabs: numbers appear once opened, lists start at the top, statuses and activities are right.
5. A big server where a friend hasn't been seen yet: they appear a second or so after the tab is opened.
6. Click a person and the owner: profile. Right click: Discord's user menu, its items work, keys go to it.
7. Two windows, two accounts, a narrow window, light theme.

## Review, 2026-12-26: the list as received; all of 1 to 5 fixed, results below
1. Member request: one entry per server; `0xe0abeec` (called at `0xb8646a0`) finds it by server at +0x28 and overwrites it when ids or channel differ (`0xe0ac1fc..234`); due 500 ms later. Owner, Friends, Blocked and Ignored opened quickly cancel each other, and `asked` / `first` stop a repeat. Send the union of all still missing at each ask; ask again when an answer came and some were never requested.
2. The chat uses the same entry (`0xc217278` in `0xc21716c`, `0xc217558` in `0xc217504`; compare `0xe0ae640`). Does it ask again when ours replaces it? Don't disturb it: a path without the shared entry, or ask only when none is pending and retry later.
3. The sender (woken by `0xbcddfbc`, spawned at `0xb8cff28`): does an entry without a channel become a request; may it be woken from our thread; what happens past 100 ids?
4. `menus.rs` `open_user`: free the item list with Discord's own drop when the update didn't run (`!o.done`).
5. Draw only the rows in view.
6. Not reviewed yet: inside `0x713771c` and `0x7133fb4` (uncached user, locks); member, user, presence and activity offsets and the status numbers against Discord's own readers; whether Vencord's channel number includes categories.

Checked so far:
- 1 is right about the overwriting [V], but the key is a view's number, not the server (see the correction below): `0xe0abeec` compares view (+0x28), server option (+0, +8) and ids (+0x18, count +0x20); the same leaves the entry alone, anything else replaces it with due = now + 0x1f4 (+0x38). No ids: removes the entry. Entries are sorted by view, 0x40 bytes, at queue+0x38, count +0x40.
- Vencord's own comment says only the null category is taken off the count, so real categories count [V: GuildInfoModal.tsx:202].
- Fixed in code: 4, `open_user` drops its items if they weren't used. The sender is in `0xe0ac3b0..0xe0adeec` (builds `gmv:` at `0xe0ad5cc`), called by `0xe0a7a64`.
- 3 [V], sender `0xe0ac3b0`: more than 100 ids are sent in several requests of 100 (loop at `0xe0ad2d0`), nothing is dropped. Waking only spawns a task on Discord's runtime. Due entries are collected by `0xdeeebe0` at `0xe0acec8`; **one whose first word is 0 is skipped at `0xe0acf20`**: that word is "has a server", so an entry without one is never requested.
- **Correction [V]: the member request's arguments were misread.** `NEEDS (0xbcde0e0)` is `(&client, VIEW id, has server, SERVER, ids, count)`: the entry's key +0x28 is a view's number, +0/+8 is the server option. The chat gets its number from `0xb869270` `(&client, &location)` (at `0xc217214`, kept at its +0x10) and clears it with `(view, 0, 0, 0, 0)` (`0xc217504`). The sender skips an entry without a server (`0xe0acf20`), so the first version (server as view, no server) never sent anything. With a view number of our own nothing is shared with the chat, which answers 1 and 2. Ids already asked for are skipped by the sender for some time (0x493e0 ms).
- Written in code: a view of its own (`need`), the union of all missing, cleared on close.
- User menu [V]: `0x713771c` gives an empty list when the workspace has no builder (`0x7137754`); `open_user` then answers false. We hold no lock when calling it. What the builder does for an uncached user wasn't read; Vinny opens the menu only for people it has just read from the cache.
- Status [V]: at `0xa8a985c` a presence whose +0x15 is 4 counts as having no activities, so 4 is taken for offline [G]; Vinny shows everything from 3 up as offline; +0x10..+0x14 are the five platforms (`platform_status.rs`), so 0 online, 1 idle, 2 dnd as there.
- Only the rows in view are built (own scroll by wheel and keys).
- Rerun after these changes: vinny 369, loader 644, no warnings; the ignored guard tests of `server_info_dialog`, `menus`, `review_dialog` and `name_facts` pass.

## First screen test, 2026-12-26: right click on a person crashed Discord
- Seen working: the window, the first tab, the Friends tab. The crash: reading 0xa6e at `0x6e4b8a0`, under the user menu's builder (`0x73d3e4c`), called by `open_user`.
- **Cause [V]: the sixth argument of `0x725b600` is `&mut Workspace`, not the window.** The builder's context is (cx, that argument) (`0x713775c`); `0x7271494` hands it to `0x72556b0`, which reads a list at +0x1620 of it. In a window that place holds something else.
- Proof from Discord's own code: `0x72556b0` passes the same pointer to `0x6fa8190` (`0x725571c`), and the opener's body `0x725760c` passes its Workspace to `0x6fa8190` (`0x7257774..8`). The opener's Workspace is the `dyn Any` checked for Workspace's type id in Discord's update callback (`0x41f4288..0x41f4324`, `0x4ae0e8f979a64bb4 eaf9cb88df5d46f9`). A caller of `0x725b600` (`0x5128184`) reads the RouteModel's id at +0x1630 of the same argument (`0x6f96aa4`).
- All 23 callers were checked: 21 pass their own second and third arguments on as the sixth and seventh; `0x1ea7970` and `0x30a79ec` pass others they were given. [G] That they run as the menu's closures inside the Workspace's update: those looked at have no direct callers, and `&mut Workspace` can't be had otherwise.
- Fix: the items are made inside the update of the Workspace that opens the menu (`opened`), with its pointer and Context. An empty list opens nothing.
- New guards: `(0x1c047cc, 0x1c0481c, 0x3bc90e5ab8d44dcc)` a caller, `(0x72556b0, 0x7255744, 0x8199d8e77661e94c)`, `(0x6fa8190, 0x6fa8418, 0xf7bf061cd973b6ad)`.
- Left click, `PROFILE (0x2855298)` `(session name (2 words), app, &who)` [V]: takes no window and no Workspace. Discord's only caller (`0x2665fec`) gives {1, server, user, tag and place}, as Vinny does; `who` is copied to the heap and handed to the session's handler (`0x7002870`). WhoReacted and the typing list call it the same way from a press. Seen by the owner (said 2026-12-27).
- Tests after the fix, in the main folder: vinny 370, loader 681, no warnings; the ignored guard tests of `server_info_dialog` and `menus` pass.

## The owner that stayed "Loading...", 2026-12-26: fixed; seen by the owner (said 2026-12-27)
- Found: `FETCH_USERS 0xbb7b380` `(&client, ids pointer, count)` (client/src/ops/users/user_fetch.rs): skips users in the cache and those already being fetched, starts one task each (`0xba47040` -> `0xba46a90`), whose answer is stored by `0xbc0bd80`. Discord's only caller: `0xc1a2920`.
- **Cause [V]: `NEEDS` never asks for somebody without a member record.** Both the filter (`0xe0ae104`) and the sender (`0xe0ad4c4`) call `0xe033d00` -> `0xe22fcd0`, which looks in the member table `MEMBER` reads (cache+0xbde8). No record gives 2, and only 0 (a record without its details, bit 4 of +0x88 clear) is asked for. So `need()` did nothing for the owner, for missing friends, and for PermissionsViewer.
- `NEEDS`'s queue is state-core `member_requests/verify.rs`: it checks members Discord already has. The request for unknown members is likely `0xbc105c8` `(&client, server, ids, count)`, 20 callers (being read).
- **The right function [V]: `0xbc105c8` `(&client, server, ids, count)`.** `0xe0a7638` looks the server up in the table of all servers (cache+0xbde8, `emoji_facts::SERVERS`), so it needn't be open; an id without a member record passes unless it is in flight or was refused lately (`0xe1c5320`). `0xbede1c8` builds the requests, `0xbb4b81c` sends each at once, `0xbcddfbc` handles retries.
- Discord's `USER` store doesn't hold the account's own user (`view_icons::person`: cache+ME): an owner who is you was silently left out.
- Not the cause: the client (the same `with_client` reads the server's facts, which were shown) and the sender (it runs on Discord's runtime, without a chat). The reread did hang on `GUILD_MEMBERS_CHUNK` alone, and a member without a user record was neither found nor missing.
- Fix: `need()` calls `0xbc105c8`, at most 100 ids at a time (no split was found in Discord's own path). It keeps its signature; the view number now only says "asked" (1), which PermissionsViewer checks. `NEEDS` and `VIEW` are gone.
- Owner: Discord's users first (or cache+ME if it's you), member or not; if not there, `FETCH_USERS` (GET /users/{id}, Discord's own). The member is asked for too, for the nickname and the server picture.
- Rereads: 500 ms after a chunk, without asking again (so an answer without them can't go round in circles), and 1, 2, 4 and 8 s after one another, asking again; Discord leaves out what is under way or was just refused.
- Log: "asked for N members (list)", "still missing N members (list)", "no longer waiting, still missing N members (list)", "the owner isn't among Discord's users: fetching them", "owner found ...".
- `FETCH_USERS` does nothing while a thread-local counter (`0xc5c3b98`) is up. The place that raises it which was read (`0xc56a644`) lowers it again before it returns; Vinny calls from the UI queue.
- PermissionsViewer: `need()` did nothing for unloaded members there either, open server or not. It should work now, through the same function; its window still rereads only after a chunk.
- [G] The answer's users are stored with the members; the refused ids stay refused long enough. Neither request has been seen to go out.
- A friend with a member record but no user would stay missing; only the owner is fetched.
- Tests in the main folder: vinny 371, loader 681, no warnings; the ignored guard tests of `server_info` and `menus` pass.

To check on screen: from the friends page, right-click a big server not opened in this run, Server Info: the owner appears, with one "owner found" line in the log; the Friends tab there; a server you own; PermissionsViewer in a big server with an unloaded member.
