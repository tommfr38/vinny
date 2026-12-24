# Port 989 Drive (Upload to Drive, the question popup): stable 2.0.101989

Agent "drive", 2026-12-22. Plan: [[Research/Port 2.0.101989]]. What each function means: [[Research/Drive Upload Phoenix]], [[Research/FakeNitro Hold On]]. Shared functions agree with [[Research/Port 989 Send]] and [[Research/Port 989 UI]].

Files: `question.rs`, `drive_upload.rs`. Nothing left out. Read and compared in the binary; the upload and "Hold on!" were seen running 2026-12-22 ([[Log/2026-12-22]]). The lldb checks at the end weren't run.

[V] = read in the new code. [G] = guess. "Same" = same instructions apart from call targets, data addresses and the listed fields. Guards are in the source next to each constant.

## What really changed (a new hash alone would have been wrong)
| what | 652 | 989 |
|---|---|---|
| **the upsell's "kind"** | `{2, max +8, premium +0x10}` | `{max +0, premium +8, …, tag byte 3 at +0x38}` [V: built at `+0x7005808` to `+0x7005810`, read by the title `+0x91417f8` and the body `+0x9141250`] |
| item in the add's Vec | 0x3c0, data tag +0x3b0, Arc +0x3b8 | **0x3c8**, tag **+0x3b8** (0 = bytes), Arc **+0x3c0** [V]; name +0x1e8, size +0x388 and the Arc's ptr/len +0x18/+0x20 stay |
| tray entry | 0x410, id +0x3f8 | **0x418**, id **+0x400** [V] |
| pane's box entity | pane +0x1820 | **+0x1a80** [V]; text still at state +0x38/+0x40 |
| `RichTextState` TypeId | `[0x3e09c2eeecd9376a, 0x0984a28b399b447c]` | `[0x3506f3ce1040e63f, 0x960ca65a8c998c7a]` [V, submit's downcast] |
| send refusal alert | closure → alert | closure → **`+0x3c64fec`** (makes the texts) → alert [V] |
| pane's own window anchor | pane +0x2288 | +0x2540 [V] (we don't read it) |

The upsell change would have failed silently: the old check (first word = 2) is not true there, so free accounts would have kept Discord's Nitro popup.

New in Discord: an experiment `uploadFileOver20MB`, looked up when a file is over 20 MB (`+0xaf3afd8`, and at the send in `+0xbf096a4`). At the send its answer doesn't change the size check: the limits still come from `+0xbb3fff8` (one file) and `+0xbb40308` (all together) [V].

## question.rs
| what | 652 | 989 | contract, how to find it again |
|---|---|---|---|
| ROOT (window root's draw) | 5bdcec0 | 4f4da0c | (state x0, cx x1 = {app, weak root}, window x2, out x8) [V]. Slot 0 of the workspace's host table; veneer `+0x5074464` swaps window and cx. Bigger only by inlining |
| READ | a0d0398 | ab1a24c | (app+0x28, id lo, id hi) -> (data, vtable) or null [V]. Next to LEASE's take `+0xab1a318` |
| UPDATE | a0e9fdc | a9e7b14 | (app, &entity, name, len, &mut closure, vtable) [V] same; app counter +0x5e0 → +0x5e8 |
| LEASE | 9fe35b0 | ab645a4 | called by UPDATE; `call_mut` from the closure's vtable +0x20 at `+0xab64608` [V] |
| NOTIFY | a0eb220 | a9e8e0c | (app, id lo, id hi) [V] |
| NEXT_FRAME | 97dd668 | a1d86ac | (window, app) [V]; `current_view` is `+0xaa0160c` |
| SUBMIT | 52038dc | 3c6ff0c | (pane, 1, window, cx) [V]; veneer `+0x39fb464` sets the 1 |
| SAVE | 5236a48 | 3ca318c | (pane, window, cx) [V]; thunk `+0x3a00c04` |

Unchanged [V]: entities at app +0x28, the pane's channel at +8 (`+0x3c8a11c`), the Workspace TypeId.
Discord's own "pane action" runners, the pattern we copy: `+0x39181e8`, `+0x3919348`, `+0x3919698`, `+0x3919d54`. Same shape; which one is the old `+0x54bd444` isn't settled and doesn't matter (only a comment).

## drive_upload.rs: wrapped
| what | 652 | 989 | contract, how to find it again |
|---|---|---|---|
| PANE_ADD | 521bae8 | 3c88e5c | (pane, channel, &Vec<item>, &vec, cx) -> w0 added [V]; two callers, `+0x3affdd0` and `+0x3b4b558` |
| SHOW_ERROR | 5f41dcc | 7005768 | (workspace, &error, cx): tag byte [x1], limit +8 [V]; caller `+0x38d4060` |
| UPSELL_OPEN | 5f462b0 | 723bfec | (workspace, &kind, rc x2, _, cx x4) [V] same; rc is 0 here |
| ALERT_OPEN | 5e49ff0 | 6ed9314 | same [V]; string "upload-error" |
| SUBMIT | 52038dc | 3c6ff0c | as above; empty box leaves at `+0x3c703f4` → `+0x3c70558` [V] |
| PANE_ANSWER | 518ec2c | 3c1abac | (pane, channel, &answer, …): tag [x2] (1 refused), error +8, limit +0x10 [V] same |
| SEND_ERROR | 5459edc | 38d87b0 | FnOnce (env, workspace, vtable, app), slot +0x20 of table `+0x19f47928`; [env] → error [V] |
| SEND_ALERT | 539b148 | 3abad4c | (workspace, &title, &body, cx x3), cx {app, …} [V] same; only caller `+0x3c64fec` |

**Every way to add a file still reaches PANE_ADD** [V, by callers]: the rewritten paste handler `+0x3c970c4` calls the same three as before (paste image `+0x3c88b8c`, `+0x3c8a188`, `+0x3c8a940`), and those go through the same inner gate `+0x3c8a398`. Nothing here hooks or reads the paste handler itself.

## drive_upload.rs: called
| what | 652 | 989 |
|---|---|---|
| TEXT_REPLACE (state, &Option<Range>, text, len, window, &cx) | 95cae40 | a232b4c |
| DOWNGRADE | a0d8db4 | ab29d18 |
| FORMAT_SIZE | c62ec6c | d23d024 |
| FREE | 5cac458 | 50630c8 |
| STAGED (&client, channel, out x8) | ad726c8 | b8dafac (store at client +0x86c8) |
| STAGED_DROP | 4fd6510 | 3a7a69c |
| CLIENT / CLIENT_REF | 5299ecc / 89a461c | 3d06ea0 / 9567018 |
| TRAY_REMOVE (pane, id, cx) | 521ccb8 | 3c8a0f0 |

All [V], same arguments.

## drive_upload.rs: what the reads rest on (MEANING)
c6301a4→d23e510, 653a790→60ba49c, 5310c08→37d69d4, 54a453c→3904dd8, 5455588→38d4060, 8790870→92676a4, c60aef8→d20b408, c60aee0→d20b3f0, 5b13374→4ff07e4, ad72a70→b8db350, a4dd924→af65d10, 5311ca0→37d7a5c, 54a772c→3907ff4, afe2830→bb7d318, afe200c→bb7caf4, afe2a38→bb7d510, a4e4a3c→af6e0f8, 518e824→3c1a7a0, 5205014→3c716f4, b9d2414→c09f2a4, b2f7e20→bebedcc, a4a8ce4→af6dab8 (its arguments moved up by one), 5f42974→7005ed8. New: 3c64fec (send alert's texts), 91417f8 (upsell title by kind).

- Free accounts: `+0xbb7d510` returns the "skip" flag by tier; the ops add `+0xaf68eac` refuses, stages nothing, and PANE_ADD answers 0 [V].
- Paid accounts: `+0xbb7d318` checks at the send. The check itself is now `+0xbf096a4`: 0xff fine, 2 one file too big, 1 all together too big. `+0xbb7caf4` turns 2 into an error with tag 0 and the limit at +8; 1 becomes tag 2 [V].

## Checks
- `cargo test --release -p vinny-loader -- question:: drive_upload:: --include-ignored`: 13 pass, with both frozen-build tests on 2.0.101989 (every guard, and the instructions behind the offsets above).
- Not run: Google's side, the Keychain.
- The popup's look (sizes, colours in `question.rs`) was measured on 652 and not measured again.

## lldb, for the first run (numbers only, never text)
| break at | do | expect |
|---|---|---|
| `+0x4f4da0c` | anything that redraws | [x1+8] = root's id, the same every time in one window |
| `+0x3c88e5c` | add a small file | [x0+8] = x1 = channel; item's byte +0x3b8 is its data tag, +0x388 its size |
| `+0x7005768` | free account, add a too big file | byte [x1] = 0, [x1+8] = the limit |
| `+0x723bfec` | the same, Drive off | byte [x1+0x38] = 3, [x1] = max, [x1+8] = 0x1f400000 or 0x40000000, x2 = 0 |
| `+0x3c1abac` | paid account, Enter with a file over the limit | [x2] = 1, byte [x2+8] = 0, [x2+0x10] = the limit |
| `+0x38d87b0`, then `+0x3abad4c` | the same, Drive off | byte [[x0]] = 0; then [x3] = the app |
| `+0x3c8a0f0` | the tile's ✕ | [x0+8] = channel, x1 = the file's id |
