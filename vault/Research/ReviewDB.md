# ReviewDB

Port of Vencord's ReviewDB, built 2026-12-24 for Discord stable 2.0.101989. **Works, seen on screen by Claude against a stand-in server.** Not tried with the real ReviewDB login: that grants an app access to an account, so it needs the owner's own click on Authorise.
Vencord's source: `src/plugins/reviewDB` (GPL-3.0-or-later), read at commit 39263b0.

## Goal
1:1 with Vencord: a "User Reviews" card on profiles (popout, bot popout, DM sidebar), "View Reviews" in the user and server menus, the reviews popup (list, votes, report, block, delete, write, pages), Blocked Users, authorizing with ReviewDB, five settings groups, the notice about new reviews. ReviewDB alone, every other plugin off, must work; off means Discord is untouched.

## Parts
| Part | Files | Note |
|---|---|---|
| Logic | `crates/vinny/src/plugins/review_db.rs`, `crates/loader/src/review_api.rs` | this page |
| Popup | `crates/loader/src/review_dialog.rs` | [[ReviewDB - Popup]] |
| Card | `crates/loader/src/review_card.rs` | [[ReviewDB - Card]] |
| Menus | `crates/loader/src/menus.rs`, the menu parts of `crates/vinny/src/core.rs` | [[ReviewDB - Menus]] |
| Login | `crates/loader/src/review_auth.rs` | [[ReviewDB - Login]] |

Wiring: `native.rs`, `lib.rs`, `ui.rs`, `question.rs`, `settings_page.rs`.

## Interface between the parts
Types: `vinny::plugins::review_db`. Everything in the loader runs on Discord's main thread unless it says otherwise; `then` is always called on the main thread.
```rust
// review_api.rs
pub fn follow(shown: Option<Shown>);                 // the plugin's settings
pub fn running(on: bool);                            // off: everything held is dropped
pub fn shown() -> Option<Shown>;
pub fn logged_in(account: u64) -> bool;              // never touches the Keychain
pub fn me(account: u64) -> Option<Account>;          // ReviewDB's record of you, once fetched
pub fn summary(user: u64) -> Summary;                // for the card; asks once, never waits
pub fn on_change(f: fn());                           // called after a summary or `me` changed
pub fn call(account: u64, call: Call, then: impl FnOnce(Result<Answer, String>) + Send + 'static);
pub fn finish_login(account: u64, location: String, then: impl FnOnce(Result<(), String>) + Send + 'static);
// review_dialog.rs
pub fn open(window: u64, app: u64, subject: Subject);
pub fn open_blocked(window: u64, app: u64);          // also over the settings
pub fn owns / clicked / draws_in / draws_over_settings / draw / follow / install   // as category_dialog.rs and translate_dialog.rs
// review_card.rs
pub fn install(..) -> Result<(), String>; pub fn follow(running: bool); pub fn owns(action) -> bool; pub fn clicked(action, window, app);
// review_auth.rs
pub fn install(..) -> Result<(), String>; pub fn ready() -> bool;
pub fn authorize(window: u64, app: u64, then: impl FnOnce(Result<String, String>) + Send + 'static);  // Ok: the location with ?code=
```

## Login and token
- The token is kept in the Keychain (`com.tommfr38.vinny.reviewdb`), per account; `reviewdb.json` only says which accounts have one. A refused Keychain read counts as logged out until the next start.
- A new token is kept only after ReviewDB's `/users` says that it belongs to the account that asked. Authorizing with another account is refused.
- **Which account:** `session + 0x30` is a small session number, not an account id. The account comes from the session's client: `gateway::account_of(gateway::client_key(session + SESSION_CLIENT))`.

## Privacy
With the plugin on, every profile you open asks `manti.vendicated.dev` for that user's reviews, so ReviewDB sees the ids you look at. Vencord does the same. Off, nothing is asked.

## Testing without the real server
`VINNY_RESEARCH_REVIEWDB=http://127.0.0.1:<port>` sends every request to a stand-in; the login is then the fixed word `stand-in-token` and the Keychain isn't touched. The account that counts as logged in is read from `reviewdb-research.json` in Vinny's folder. Delete that file afterwards.

## Seen on screen (2026-12-24)
- **Card:** DM sidebar, user popout, bot popout, an own Nitro-themed profile, no reviews, "User opted out", more than 4 reviews; gone and back at once when the plugin is switched.
- **Popup:** warning, badges, markdown, Read more, scores, pages, scrolling; writing, updating, voting, deleting; a profile opened from a review lies over it; Escape closes one layer at a time. Switching the plugin off closes it.
- **Logged out:** a vote opens Discord's authorize dialog; Cancel brings the popup back with "You didn't authorize ReviewDB."
- **Menus:** a profile's three dots and the server header's dropdown: one item, right place and icon, opens the right popup, gone when off.
- **Settings:** the four switches and the buttons; Blocked Users over the settings; Discord's authorize dialog shows above the settings and closes with Escape.
- The notice at the start, and all of it with the owner's 17 other plugins on.

## Not seen
- The real login and the real server's answers.
- The right-click menus (user, server icon) and "profile actions": they need full-screen control, which was declined. The log says that they are hooked, and tests cover them.
- Support development, website, appeal and support server buttons weren't pressed (they open a browser). Unblocking from the list, a report being sent, Shift+Enter growing the box, light theme, zoom, two windows or accounts, the full profile and account panel without a card.
