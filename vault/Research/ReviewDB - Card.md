# ReviewDB - Card

Since 2026-12-26 ShowConnections' row goes in with the same two hooks, right before the card: [[Profile Plugins - Popout]].
The "User Reviews" card on profiles, for [[ReviewDB]]. Discord stable 2.0.101989, offsets from the image base. Code: `crates/loader/src/review_card.rs`. Read from the frozen build only; **nothing here has been seen running yet**.
[V] = read in the code, [G] = a guess.

## Where profiles are drawn
- **One function draws all three surfaces** [V]: the user popout, the bot popout and the profile beside a DM are one view, `ProfileView` (`discord-desktop-profile/src/nav/profile/`). So the card has one hook, not one per surface; if a guard refuses, all three stay as they are.
- Chain [V]: render `+0xced9ec` builds the profile's data on its stack (`+0xcf953c`) → `+0xcf268c` → **BODY `+0xcc59e8`** (one caller, `+0xcf2960`).
- BODY `(0xcc59e8, 0xccca0c, 0x3650bc1df72bcb42)`: `x0` view, `x1` &data, `x2` window, `x3` cx (`[cx]` = App, `+8`/`+0xc` = the view's entity id), `x8` = `Option<AnyElement>`. `x4`..`x7` are overwritten before any use, nothing on the stack [V].

| What | Where | |
|---|---|---|
| user id | view `+0x2630` | [V] |
| user the view was opened with (tag 2: none) | view `+0x8d0` | [V] |
| place | byte, view `+0x2c41` (written by the constructor `+0xcd0c90` from `w3`) | [V] |
| account's own panel it is part of (`AccountPopout` entity, 0: none) | u32, view `+0x2bd0` | [V] |
| colours of this profile | data `+0xc0`: tag, pointer (0: at it, 1: `+0x70`, 2: `+0x10`) | [V] |
| `&client` | data `+0x7d8` | [V] |
| is you / bot / system user or webhook | data `+0x83e` / `+0x83f` / `+0x840` | [V] |

Places: 0 = popout [V: BODY's popout-only parts], 2 = beside a DM [V: BODY's sidebar-only parts, gap 20, "member since"], 1 = the server profile editor and one more caller (`+0xbffd8c`, `+0xbfe810`) [V], 3 = mostly opened with your own id, so previews of your profile [G]. The full profile is other code (`+0xcb2d30`). Only 0 and 2, without an account panel, get the card.
A system user's or webhook's popout has only a bio (`+0xcc5cb4` → `+0xd297f4`), no list of blocks, so no card [V].

## The place in the column
BODY's column, top to bottom [V]: mutuals, notices, a bot's add/open-app buttons, bio, member since, **the blocks**, roles.
- **BLOCKS** `(0xf53958, 0xf53a70, 0xd666059e603040ea)`: `x0` = &parts (0xf0 bytes, moved in), `x8` = `Vec<AnyElement>` (room, pointer, length; 0x20 bytes each). No other argument. One caller, `+0xcc89d8` [V].
- Order (`+0xdaca28`) [V]: a notice only beside a DM (state `+0xa0`, element `+0xa8`), **widgets** (`+0xc8`, `+0xd0`; made by `+0xefeb40`), activity (`+0x78`), bot commands (`+0x50`), wishlist (`+0x28`), sidebar referral (`+0x0`). State 1 and a first word that isn't 0: it is there. State 2 on an inner half: that half and all before it are used up.
- So the card's index = notice + widgets. Beside a DM the list then goes into its own column with gap 8, in a popout straight into the column with gap 12 [V].
- Room is made by Discord's own `Vec::reserve`, `(0x203ca3c, 0x203ca64, 0x2cfd05f607df82c8)`: `x0` vec, `x1` how many more [V].
- **Bot popout** [G]: Vencord's patch there matches `user,currentUser,…onOpenUserProfileModal`, which in the sidebar patch's lookahead is what directly follows the widgets. Taken as the same place. Discord's add-app buttons are above the bio here, so "before the add-app part" would be a different place.

Both hooks are plain replacements (`inline::install`), not `around`: a Discord panic can unwind through them.

## The username
In a user's record `+0x18` pointer, `+0x20` length (shared text), tag 2 at `+0x0`: no user [V]. The card reads it from the client's cache (`USER`, under the read lock) the first time a user's card is drawn, else from view `+0x8d0`. `+0xcf953c` itself holds two read locks of the cache at once while drawing, so reading there is Discord's own practice [V].

## The look
Discord's own port of the card Vencord borrows its classes from is `GameBreadcrumbCard` (`profile_widget_cards.rs`), drawn by `+0x8261c7c`, its pictures by `+0x826c6c8` [V]:
- column, padding 8, corners 8, background `user-profile-overlay-background`, on hover `user-profile-overlay-background-hover`, border `border-muted` only if theme byte `+0xb8` is 1;
- one line 24 high: title left, pictures right, gap 4; text variant 13, or 16 with the card's flag set;
- pictures 24 x 24, **corners 4**; the last one at half opacity under black 60 % with "+N" in `#e0e0e3`.

Colour names: Discord's lookup (`+0xa733698`) was run on its own, on a copy of the code, for every known name: `+0xb94`, `+0xb98`, `+0x1a8`, `+0xab4` `text-default` [V].
- Vinny uses 12 px (popout) and 14 px (beside a DM), Vencord's `text-xs` / `text-sm`, medium. That variants 13 and 16 are those sizes is [G].
- Text colour `text-default` is [G]: Discord's card inherits it.
- **Vinny's pictures are round, as the task asked. Discord's card, and so probably Vencord's, has 4 px corners** [G for Vencord]. `ui::add_round_picture` can only do round ones.
- Opted out: 40 % opacity, no hover, no press (Vencord's `.vc-rdb-profile-popout-disabled`). The "not allowed" cursor is missing.
- A picture that fails to load isn't replaced by the default avatar (Vencord's `onError`); one that is missing is.

## Redraw
`review_api::on_change` and `follow` call `window_refresh::soon(app)`, which draws every cached view once, only if a card was drawn since the last time.

## Guards
Besides BODY and BLOCKS: `(0xdaca28, 0xdacbe4, 0xcdbab06f4d82ecaf)`, `(0xf7a1a0, 0xf7a32c, 0x55f809d2627077ca)`, reserve, colour lookup `(0xa733698, 0xa73d55c, 0xc239851f3b9d7e25)`, theme in use `(0xa182034, 0xa1822f4, 0x7b6d873d4e799da6)`, and the shared LOCK, UNLOCK, USER, STRING. The ignored test also checks the instructions that read each field.

## On screen
What was seen and what wasn't: [[ReviewDB]].
