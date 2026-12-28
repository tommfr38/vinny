# READY for plugins (stable 2.0.101652)

Agent ready-data, 2026-12-17. Static reading of the new build, **nothing seen live**. Rules and tags: [[Research/Port 2.0.101652]]. Events and their shape: [[Research/Port Gateway]]. Code: `crates/loader/src/ready.rs`.

**In short**
- READY needs no new hook. On this build it ends in the batch `gateway.apply` already sees [V]. On 687742 it was seen live **not** to arrive there, so lldb checks 1 and 2 come first.
- **As wired today its raw text (token, session id, e-mail, phone) would go to plugins.** `ready::settle` has to sit in `lib.rs` before Vinny runs on this build.
- Your Nitro tier comes from READY. The server of a channel comes from the send hook, not from READY ([[Research/Message Send]]).
- The emoji are the open part: on a normal start, with Discord's cache filled, READY probably leaves out most servers' lists [G]. FakeNitro then leaves those emoji alone. The first launch's log line tells.
- **FakeNitro can hold back a message on such a server** (tested outside Discord): see "Servers can come without their lists".

## Where READY goes
- [V] An ordinary gateway event (9 words). The connection task `+0xaeb3758` finds it by name at `+0xaeb5dac`..`+0xaeb5dd8` and goes to `+0xaeb6378`.
- [V] There `+0xc1ea16c` moves its JSON behind an `Arc` and writes that into the event too (**form 2**): ptr +0x18, len +0x20, start +0x28, end +0x30, a flag +0x38. The `Arc` is also kept at x19+0x750; the last owner frees it.
- [V] "ready.parse" is an async function, `+0xaeb3024(x0 = out, x1 = its state, x2)`. Over 2 MiB, or with the flag set, the text is walked in steps (`+0xd570280`), otherwise parsed whole (`+0xd3059b4`). If that fails, the same frame is cut again (`+0xc1e95b4`), the event gets the new `Arc` (`+0xaeb63d8`..`+0xaeb63e4`) and it is parsed once more.
- [V] Then `+0xaeb4ee4`..`+0xaeb4f08` copies the event's 9 words and `+0xaeb52b4` calls `apply_batch` (`+0xb0f9cc4`): x1 = the event, x2 = the parsed READY. The event moves into the result (`+0xb0faecc`..`+0xb0faf68`), which always goes to `gateway.apply` (`+0xaeb5720`). Traced through `apply_batch`: from READY's branch (`+0xb0fa41c`) every normal path reaches that push, and nothing in the function writes into the event.
- [V] **Nothing in between changes or drops the text.** The whole task was searched for writes to the event's slot (x19+0x6d8..+0x720) and for frees of it. Only the two writes above are on the normal path; the others are panic landing pads and the clean-up after the batch.
- [V] One result of the parse step (-2, `+0xaeb5eec` → `+0xaeb61d4`) ends with the event freed at `+0xaeb6260`, so plugins don't get it either. What -2 stands for is [G]. After any other result the event goes on, and `ready.rs` judges the text itself.
- [V] READY_SUPPLEMENTAL: found by name at `+0xaeb6cc4`..`+0xaeb6d18`, decoded by `+0xd59580c`, then also to `apply_batch`.
- [V] GUILD_CREATE takes the ordinary way.
- RESUMED: handled in the session (`+0xc1ee70c`), then an ordinary event [V]. A resumed connection has no READY, and what plugins know stays. A new launch always gets a READY: `session.json` has no session id in it (keys read only: qos, server_time_ms, user_id).
- Thread: whichever one runs the connection task; that it is a runtime worker and not the main thread is [G].
- Why READY never arrived on 687742: the old `event_at` took word 7 for the text itself, so it dropped forms 1 and 2. [G], that binary is gone. Its strings show the same READY steps.

## The point, and why no hook
`gateway.apply`, already hooked: the event is whole, in order with the others, and Discord is done with it. A probe on `+0xaeb3024` (acting when the state byte x1+0x203 is 0; text through `+0xc1e9544` at `*(x1+0x1f8)`) would also work. It is the fallback if check 1 or 2 below fails; it is described here, not coded. Its guards: `(0xaeb3024, 0xaeb3450, 0x8cd092c29af4c32c)` (find it by "ready.parse") and `(0xc1e9544, 0xc1e95b4, 0xf6e70b5c71891558)`. Never both, or plugins get READY twice. Never `+0xc1f0938`: that builds IDENTIFY and holds the token.

`ready::install` changes nothing in Discord. It checks four ranges and lets READY through; if one differs, READY is dropped, never passed on raw.

| what | guard | find it again |
|---|---|---|
| the connection task, whole | `(0xaeb3758, 0xaeb8648, 0x8d54d93a22d44cec)` | the only function using "ready.attach_store"; it calls `apply_batch` and `gateway.apply` |
| `apply_batch`, whole | `(0xb0f9cc4, 0xb0fc04c, 0xe257f22a71834b28)` | [[Research/Port Gateway]] |
| JSON moves behind an `Arc` | `(0xc1ea16c, 0xc1ea310, 0x4c72f3260f65d277)` | the first call in the task's READY branch, with the event's JSON (+0x30) in x0 |
| JSON is read | `(0xc1ea084, 0xc1ea16c, 0x6507f889304959a6)` | [[Research/Port Gateway]] |

## Privacy
- **An allowlist, with types.** `READY` and `SUPPLEMENTAL` in `ready.rs` list every field that may stay. The rest is passed over while reading and never stored, so a new secret in a later READY stays out by itself. An id only passes if it is all digits.
- **Out**, among the rest: auth_token, session_id, resume_gateway_url, analytics_token, the user's e-mail, phone, name and MFA state, connected_accounts (access tokens), session ids (in `sessions` and inside activities), activity and party secrets, settings, other members, role and channel names, topics.
- **In**: `user` {id, premium_type}; `relationships` {id, user_id, type, user {id, username, global_name}}; `private_channels` {id, type, name, recipients' ids}; `guilds` {id, unavailable, data_mode, owner_id, name, properties {name, owner_id}, channels {id, nsfw, last_message_id, permission_overwrites}, threads {id, parent_id, last_message_id}, emojis {id, name, animated, available, managed, roles}, roles {id, permissions}, partial_updates of the same}; `merged_members`, only you {user_id, roles}; `read_state.entries`; `sessions[].activities` (the Spotify fields). Friends' and servers' names stay because RelationshipNotifier and MutualGroupDMs show them.
- **A plugin that needs another field of READY must add it to the list in `ready.rs`**, or it won't see it. The list fits the FakeNitro of 2026-12-17 (roles, overwrites, your member).
- Lists keep their places: FakeNitro pairs `merged_members[i]` with `guilds[i]`.
- The raw text exists in Vinny only inside the `gateway.apply` hook. Log: that it came, servers, emoji. A parser's own error text is never logged, it can quote the JSON.
- READY lists users once, in `users`. `ready.rs` puts the name back into each relationship, where plugins look for it, and drops `users`.
- `ready.rs` reads no memory of Discord's itself. `gateway.rs` does, with `safe_read` and its bounds checks.
- Not READY, but similar (known from the API, not checked here): USER_UPDATE has your e-mail and phone and goes to FakeNitro as it is. SESSIONS_REPLACE and VOICE_STATE_UPDATE have session ids; the plugins that want them (SpotifyShareCommands, CallTimer, BiggerStreamPreview) get them raw once they can start.

## Cost
One run on this Mac, made-up READY: 4.6 MB cut to 2.8 MB in about 17 ms, 13 MB to 8 MB in about 48 ms; copying it out took under 0.1 ms. Once per connect, on the connection task, after Discord applied it. Parsing it all on the vinny thread instead would be a little faster (10 and 30 ms), but then the raw text leaves the hook.

## Servers can come without their lists
- [V] IDENTIFY sends `client_state` with `guild_versions` (`+0xc1c12b4`), and Discord's server parser (`+0xda59940`) has `data_mode` and `partial_updates`. By the unofficial docs (docs.discord.food), a server whose version matches comes without `channels`; the same for `emojis` fits Discord's own counters. [G] until the log shows it.
- A missing list means unknown. `ready.rs` keeps it missing, keeps `data_mode` and the deltas, and never drops a server.
- **Out of date (checked 2026-12-28): `can()` is gone, `emoji_facts.rs` answers this now.** FakeNitro, to fix in `fake_nitro.rs`: `can()` counts a server whose roles aren't known as "no permissions". If such a server's channel is known (a CHANNEL_UPDATE or THREAD_CREATE came by), a message with an emoji to fake is **dropped** instead of sent. Tried in my copy: roles and channel unknown → link; roles unknown, channel known → Drop. `g.roles.get(&guild)?` instead of `.unwrap_or(0)` makes it "don't know".
- **Second source [G], not built:** Discord's own `~/Library/Application Support/libdiscord/store/<user>/cache.sqlite` (WAL). `guild_emojis`: key = server id, value = JSON list (58 servers, 7781 emoji here). `channels`: key = `<server>:<channel>` (6636). READY's `partial_updates` on top of it. **Read it from a separate process** (`/usr/bin/sqlite3 -readonly`), never inside Discord: closing a second SQLite's file there can drop Discord's locks and damage the cache.
- INITIAL_GUILD is one of 18 names the task treats apart. By the docs it carries one whole server before READY. Whether it reaches `gateway.apply` wasn't followed [G].

## Which server a channel is in
1. **The send hook asks Discord itself:** `+0xb120de0(cache, channel) -> (some, id)` [V, agent send-hook, [[Research/Message Send]]]. Nothing from READY is needed. If that lookup isn't the known code, `place.guild` is missing, and FakeNitro then takes a server channel for a direct message: it links the server's own emoji too.
2. READY `guilds[].channels[].id` and `threads[].id`, reduced READY keeps them; on a partial server only `partial_updates.channels` (what changed) [G].
3. `guild_id` in CHANNEL_CREATE and THREAD_CREATE, by the docs; FakeNitro reads it there already.
4. The keys of `channels` in Discord's cache, `<server>:<channel>` [G].

## lldb checks (S = slide; counts, tags and lengths only, never the text)
Start lldb with `process attach --name Discord --waitfor`, since READY comes within seconds of the start. Losing the network gives RESUMED, not READY.
1. `br s -a 0x10b0f9cc4+S -c '*(uint64_t*)($x1+0x20)==5 && *(uint32_t*)(*(uint64_t*)($x1+0x18))==0x44414552'` (name of 5 letters starting "READ"). `x/9gx $x1`: low byte of word 6 = **2**. `x/8gx <word 7>`: word 0 ≥ 1, start (word 5) ≤ end (word 6) ≤ len (word 4). x2 isn't 0. Note word 7.
2. `br s -a 0x10afb35a4+S`, continue to the next stop: `x/3gx $x1` = cap, ptr, len; `x/9gx ptr`: name length 5, the same word 7 as in check 1. `thread info`: not thread 1.
3. Plain launch, log: "READY goes to plugins, reduced …", then "ready: READY arrived: N servers (E with their emoji list, C with their channels), M emoji". **E and C settle the question above.** Then "ready: READY_SUPPLEMENTAL arrived".
4. FakeNitro off, then on in settings without a restart: it must work at once (that is `catch_up` in the wiring).

## Not done, not certain
- FakeNitro doesn't read `partial_updates`. If E is far below N in check 3, it knows few emoji and does little until the second source is built.
- `read_state` is kept as `{entries}`, the form Discord gets when it sends `read_state_version` [G]. A bare list is dropped.
- `native.rs` keeps the reduced READY in memory (megabytes, with friends' names) for plugins that start later.
- Nothing seen live. The wiring in `lib.rs`, `gateway.rs`, `native.rs` and `Cargo.toml` is a tested patch, not applied.
- The emoji on a normal start (above).
- A plugin switched on later gets READY as it was at the last connect. Servers joined and emoji added since then are missing until the next one.
- Of the 12 plugins that want READY or READY_SUPPLEMENTAL, only FakeNitro and RelationshipNotifier start today. The other ten also ask for something Vinny's own hooks don't have yet (a command, a decoration, responses, a panel).
