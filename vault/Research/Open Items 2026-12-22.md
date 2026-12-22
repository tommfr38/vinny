# Open items, 2026-12-22 (plan)

Owner: push, then fix everything on the open list in one go, solo and with agents. Base: `3fef7cf`, Discord 2.0.101989.

| Stream | Goal | Files | Note |
|---|---|---|---|
| bulk (agent) | MESSAGE_DELETE_BULK keeps its messages, as Vencord | `gateway.rs`, `native.rs`, `inject.rs`, `own_delete.rs`, `core.rs` (rewriting); in `message_logger.rs` only the bulk arm and its tests | [[Bulk Deletes]] |
| history (agent) | MessageLogger also keeps messages that were loaded, not only ones that arrived while Vinny ran | `message_logger.rs` (all but the bulk arm), a new loader module | [[MessageLogger History]] |
| calendar (agent) | SendTimestamps' calendar button and its picker, as Vencord | `composer.rs`, `send_timestamps.rs`, a new loader module | [[SendTimestamps Calendar]] |
| threads (agent) | Plugins change the first message of a new thread and forum post | `send_hook.rs`, or a new loader module | [[Thread and Forum Send]] |
| sticker button, Drive test, "Hold on!" while editing, all merging, installing and screen tests | main session | whatever is left; `lib.rs`, `builds.rs` merged here | this note |

Rules: every plugin works alone; off = Discord untouched; hash-guarded addresses; nothing is done until it was seen on screen in the merged build, with all plugins on and each one alone.

Order: agents work in their own copies of the repo and hand over a diff. The main session merges one at a time, runs every test, installs, then tests on screen.
