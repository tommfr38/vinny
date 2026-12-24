# ReviewDB: "View Reviews" in Discord's menus

Stable 2.0.101989; offsets from the image base. [V] read in the code, [G] a guess. Nothing here was seen on screen yet. Code: `crates/loader/src/menus.rs` ("openers"), `core.rs` `MenuOpener`. See [[Research/ReviewDB]], [[Research/Context Menus and Clearing]], [[Research/Pin DMs - Menus]].

## How it is built

A plugin calls `ctx.menu_opener(MenuOpener::Reviews)`. While it runs, the item stands in a group of its own at the end of every menu below (Vencord pushes its own there too). The click runs on Discord's UI thread and calls `native::menu_opened(opener, window, app, MenuAbout { id, name, server })`.

Plugins' other items (`menu_item`) don't change: the five builders hooked before ask the plugins as ever, and the new ones don't ask them at all. A menu with the item's id in it gets no second one, and an empty menu stays empty. With no opener, no menu is changed.

## The builders

All give a `Vec<MenuItem>` through x8, take the user or server id in x0 and nothing on the stack [V].

| Menu | Builder (start, end, hash) | Before |
|---|---|---|
| Any user's: chat, member list, DM list, friends, voice, quick switcher, forum; with or without a DM | `0xf26454` | hooked (User) |
| Server's | `0x2cbf074` | hooked (Guild) |
| Profile's actions (`user-profile-actions`) | `0xf16e9c 0xf17248 85683bfffee1f16f` | new |
| Profile's three dots (`user-profile-overflow-menu`) | `0x725b314 0x725b394 7c17cf93568d1c9c` | new |
| Member in server settings, moderation | `0xf15a04 0xf15ce4 e31afacf21d8509c` | new |
| Audit log user ("audit-user-menu") | `0xf2871c 0xf28b44 bfeac34bdc105f70` | new |
| Banned user ("banned-user-menu") | `0xf13f68 0xf143b0 7454ceb8c5722a82` | new |

- The profile functions sit in a table of 13 pointers at `+0x19d42e68` [V]. Fourteen makers reach `0xf26454` through its first slot, so every ordinary user menu ends there [V].
- The three dots' own builder `0xf15ce4` takes its ninth argument on the stack, so it must not get an `around`. `0x725b314` is the only way in from the profile: x0 user, x1 has server, x2 server, x3 and x5 flags, x4 context, x6 and x7 [V]. The actions call `0xf15ce4` themselves, not through `0x725b314`, so nothing is added twice [V]. A frozen-build test checks that no hooked builder calls another.
- `0xf14f50` (the members page) calls `0xf15a04`: only the latter is hooked [V].
- Left alone: `0xf144a8`/`0xf23e60` (also the content of a submenu, `builders.rs:700`; what it lists is not known); `0xf144f0` (a user Discord doesn't know: only "Copy User ID", and Vencord adds nothing without a user); `0xf15728` (the friend button's menu; not one of Vencord's [G]).

Handlers: `(closure, &mut Workspace, window, &mut Context)`, the Context starting with the app. The table's readers wrap each item (`0x7133fb4`, wrapper `0x71c51e0`), and the wrapper defers the call but hands on the same arguments [V]. The server's menu has no such wrapper: its handlers are called directly, as in the menu PinDMs opens itself, which works with the same handler; Discord's own handlers there read the Context from x3 [V], the window from x2 [G].

## The server header's dropdown

Not a Vec of menu items: a `Vec<Option<Row>>`, 0x38 bytes a row (`server_menu.rs`) [V].

- `0x5709e20` `(&client, server, icons)` makes the rows; hash `2e4e1a60624cdcb8`. Called for the draw (`0x56eb4a8`) and again for a click (`0x5709c4c`) [V].
- A row's first word is its kind. `u64::MAX` is a separator; `0x8000000000000019` is a "copy" row: a `String` at +0x8, and which copy at +0x20 (0 id, 1 icon link, 2 banner link) [V].
- What a row shows comes from its kind: id `0x56f9e24` (`0e5d2ee9f5835f72`), icon `0x56f9fbc` (`e3ab9223a46b3a7e`), label `0x56fa0b8` (`15aba6add41563b2`) [V].
- A click: `0x2c08cc0` (`6c80c2f26b330e9c`) `(&{handle, handle, server}, &id, app)`, no window [V].

Vinny adds a separator and a copy row whose text is `vinny-view-reviews`. The three functions above are replaced and know the row by that text; every other row goes to Discord's. The click is taken before Discord looks the row up, so nothing is copied. It reaches a window as Discord's rows do: `0x90f5820(handle, app)` says whether the workspace is there, `0x2c84734(app)` gives the function that takes `(handle, app, boxed FnOnce)`, and the closure gets `(&mut Workspace, window, &mut Context)` (`0x2c128a8`, `0x2c302e0`) [V]. The rows' hook goes in last: if one of the others is refused, no row is added.

The row's drop, clone and comparison treat it as any copy row; its text comes from Discord's allocator [V]. The list also asks `0x7235d40` whether to leave out the row `guild-header-popout-<id>`; what answers was not followed. It gets Vinny's constant id and nothing about the user or server.

## Names

Read from the cache of the account on screen (a username on the click, a server's name when its menu opens or its header row is clicked): a user by `who_reacted::USER` in users at +0x3a90, username at +0x18 (pointer, length; `0xf15728` reads it so) [V]; a server by `emoji_facts::servers`, name 0x228 back from the entry's end (`0xe15f9b4`) [V].

The cache's lock must not be held by the thread already.
- Users, on the click: Discord's own handler of the profile menus' items (`0xe6ff80`, `user_menu.rs:1126`) takes that lock on a click, through the same wrapper [V].
- Servers, right after the builder: `0x2cbf074` calls `0x5705bdc`, whose first step (`0x55d0864`) takes the lock and gives it back [V].
- Header: the name is read at the point where Discord's `0x5709c4c` takes the lock on the same stack [V].

Without a name, `MenuAbout::name` is `None`. Names and ids are never logged.

## Icon

`LinkExternalMedium`, number **0x17f** [V]. Discord's icon list (`+0x1a43a870` is Clock, 0x50 bytes each: name, length) has Clock 0x88, Trash 0x288, Eye 0x11f and Language 0x178, all numbers Discord's own items use, and Link 0x17e is what it gives "Copy Server Icon Link". The number is read from that list, not counted from strings. `LinkExternalSmall` is 0x180. That Medium is the one nearest to Vencord's is [G].

## Relied on

`PEOPLE_WITNESSES`, `NAME_WITNESSES` and `HEADER_WITNESSES` in `menus.rs` have every other address with its hash. Tests: `opener_guards_match_the_frozen_menu_build` and the unit tests beside it.

## On screen
What was seen and what wasn't: [[ReviewDB]].
