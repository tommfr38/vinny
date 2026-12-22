# Porting Vinny to stable 2.0.101989 (from 2.0.101652)

Started 2026-12-22. Read [[Master Prompt]], then [[Research/Port 2.0.101652]] (its **Rules for a port** all hold here), then this. The old build expires about 2026-12-26.

## Goal
Every hook that works on 2.0.101652 works on 2.0.101989, proven in the new code, then seen on screen. No feature work.

## What there is
| what | where |
|---|---|
| **New build** (target) | `~/Library/Application Support/Vinny/reference/stable-2.0.101989/Discord.app/Contents/MacOS/Discord` |
| **Old build** (whole, the best reference yet) | `~/Library/Application Support/Vinny/reference/stable-2.0.101652/Discord.app/Contents/MacOS/Discord` |
| Matcher results, all addresses in the source | `vault/Research/Port 2.0.101989 data/rematch.txt` (`old -> new`; "fields the same" = same down to the numbers) |
| Per module | `vault/Research/Port 2.0.101989 data/by-module.txt` ("inside" = range ends, return addresses, or not addresses) |

First pass: 1221 numbers, 529 matched, 153 of those with identical fields, 127 ambiguous. Both builds have source paths and line numbers in their strings (`--lines`).

- A match is a **lead, not a proof**. "Fields the same" proves that function's own body only, not the layout of types it passes on.
- A match without "fields the same" means some number differs: diff old and new disassembly, and explain every difference.
- Lost functions: walk from a matched caller or callee (`VINNY_PAIR=old:new` with `--rematch` prints both functions' calls side by side), or from `--lines`.

## Decisions
- Module constants move to 2.0.101989 in place; git keeps the old ones. Vinny stops supporting 2.0.101652 when this lands.
- `builds.rs` gets a new table; the old tables stay.
- Each module's `--ignored` frozen-build test points at `stable-2.0.101989`.

## Streams (no two agents edit the same file)
| agent | files in `crates/loader/src/` | note in `vault/Research/` |
|---|---|---|
| ui | `builds.rs` `composer.rs` `panel.rs` `rpc.rs` `typing.rs` `ui.rs` `settings_menu.rs` `settings_page.rs` `theme.rs` `colours.rs` `patch_helper.rs` `window_refresh.rs` | Port 989 UI |
| gateway | `gateway.rs` `account.rs` `ready.rs` `auth_sessions.rs` `own_delete.rs` `own_removal.rs` `forget.rs` `inject.rs` `server_names.rs` | Port 989 Gateway |
| rows | `message_row.rs` `edit_last.rs` `hover_bar.rs` `menus.rs` | Port 989 Rows |
| media | `deleted_media.rs` `deleted_remove.rs` `attachment_requests.rs` | Port 989 Media |
| send | `send_hook.rs` `edit_hook.rs` `sticker_send.rs` `sticker_file.rs` `sticker_facts.rs` `sticker_unlock.rs` | Port 989 Send |
| emoji | `emoji_facts.rs` `emoji_unlock.rs` `link_transform.rs` `link_stickers.rs` | Port 989 Emoji |
| drive | `drive_upload.rs` `question.rs` | Port 989 Drive |

The main session owns everything else (`lib.rs`, `native.rs`, `crates/hook`, `crates/vinny`, this note), merges, builds, installs, runs Vinny and lldb, and tests on screen.

## Order and checks
1. Agents port and prove in their own copies, then hand back files plus lldb checks.
2. Main session reviews each guard against its evidence, merges, runs all tests and the frozen-build tests.
3. Launch on 2.0.101989: every hook's log line says hooked, no crash; then the lldb checks.
4. On screen, one plugin at a time with the rest off, then all of the owner's together, then all off.
5. Vault updated, plain launch, caffeinate stopped, screen released.

## Result (2026-12-22)
Landed: every hook on, 583 tests and 35 frozen-build checks pass, each plugin alone and all off seen on screen. Step 3's lldb checks were not run. What wasn't tested: [[Log/2026-12-22]].
