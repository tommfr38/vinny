# Porting Vinny to stable 2.0.101652 (from 687742 = 2.0.101321)

Read [[Master Prompt]] first, then this. It holds for every agent on the port and on the send/edit hooks. Background: [[Log/2026-12-17]].

## What there is to work with
| what | where |
|---|---|
| **New build** (the target) | `~/Library/Application Support/Vinny/reference/stable-2.0.101652/Discord.app/Contents/MacOS/Discord` (frozen; offsets from vmaddr 0x100000000) |
| **Development build** (a whole reference binary; matches the "Development" table in `builds.rs`) | `~/Applications/Discord Development.app/Contents/MacOS/Discord Development` |
| **Old stable 687742** (the binary is gone) | leftovers in `~/Library/Application Support/Vinny/reference/stable-687742/`: `region.s` (disassembly of `+0x4400000`–`+0x4700000`), `outlined.txt` (109 runs), `strings.txt`, `fn_strings.txt`, `research/hover`, `research/uparrow` |
| **What each hook relies on** | the module's own comments, and the vault: [[Handoff Plugins]], `Research/*.md`. Every `+0x` offset in notes from before 2026-12-17 is for 687742: **stale** here |

Tools (repo root, `target/release/vinny-locate <binary> …`):
- `--lines <source file>…`: functions naming that source file, by line. **Start here**: paths survive an update, line numbers move a little.
- `<text>…`: functions using a string. `--fn <offset>…`: strings a function uses. `--refs <offset>…`: callers and data that points at it. `--at <offset>…`: the function holding an address.
- `--rematch <old binary> <offset>…`: same function in another build by shape. Use it Development → new. It is weak here: the new build is compiled with far less outlining (802,053 functions, 226 MB of code; before 1,258,653 and 161 MB).
- `--hash <start>[:<end>]`: the `(start, end, FNV)` guard.
- `xcrun llvm-objdump -d --no-show-raw-insn --start-address=0x1… --stop-address=0x1… <binary>`. Keep ranges small: the whole binary is gigabytes of text.

## Rules for a port
1. **Port by contract, hash last.** For each hook write down what the module needs to be true: what the function does, which register or field holds what, what it returns and how, who calls it, what the callers keep in registers across the call, who frees what. Then prove each of those again **in the new code**. The old offsets and layouts prove nothing.
2. **Finding the function and re-hashing it is not a port.** It makes the guard pass on a layout nobody checked, which is how Discord crashes. A new guard goes in only when every fact it stands for is tagged [V].
3. Where a function has no source line of its own, walk the calls from one that has (and check the same walk in the Development build).
4. **If a function was inlined away or its shape no longer fits the hook, stop:** leave that module refusing to install, and say exactly what changed and what a new design would need. Don't bend the hook.
5. Struct fields move between builds. Re-derive every field offset from code that reads or writes it; never carry one over because "it looks the same".
6. Tag every claim **[V]** (read in the new code), **[L]** (seen live; only the integrator can), **[G]** (a guess). Anything the hook depends on that stays [G] must be listed as an lldb check.
7. Write how to find each address again (one line: "the only function naming X.rs near line N that calls Y") next to it in your note. The next update will come.
8. Never log message text, names or ids (D15): counts, lengths and offsets only.

## Working side by side
- Agents never launch Discord, never attach to it, never use the screen, never commit, never run `xtask install`.
- **Edit only the files in your brief.** Several agents work at once, so never build in the repo. First thing: `cp -cR <repo> <your scratchpad folder>/ws` (`target` included: an APFS clone, free, and it saves recompiling every dependency). Build and test there with `PATH=/opt/homebrew/opt/rustup/bin:$PATH nice cargo test --release --workspace -j 2`. Copy only your own files back, once they compile and pass there.
- The Mac has 10 cores and 24 GB for everyone: one heavy command at a time per agent, no whole-binary disassembly.
- Leave other modules' guards alone. Don't change `lib.rs`, `native.rs` or `core.rs`: ask for what you need in your report.
- Write findings into your note in `vault/Research/` **as you go**, not at the end.

## What to hand back
- The module(s), compiling, tests passing in your copy, no warnings.
- Your note: each address with its contract, evidence, guard and re-find line.
- **lldb checks for the integrator:** exact breakpoints, what to do on screen, and the register or memory words that prove it (pointers, ids, tags, lengths; never text).
- What is not done or not certain, said plainly.

## The send and edit API (already in the core; build hooks on it)
```rust
// crate::native — call from Discord's thread, before Discord uses the text.
pub fn outgoing(kind: vinny::core::Outgoing, text: &str, place: vinny::core::Place) -> vinny::core::Verdict
// Outgoing::Send | Outgoing::Edit; Place { channel: Option<u64>, guild: Option<u64> }
// Verdict::Keep | Drop (send nothing, keep the text box) | Replace(String)
```
It is one atomic load when no send plugin runs, waits 250 ms at most, and runs every plugin in order.

## Who has what
| agent | files | note |
|---|---|---|
| port-gateway | `gateway.rs`, then `account.rs`, `own_delete.rs`, `forget.rs` | [[Research/Port Gateway]] |
| port-rows | `message_row.rs`, `edit_last.rs`, then (last) `hover_bar.rs` | [[Research/Port Rows]] |
| port-ui | `builds.rs` (new table), `composer.rs`, `panel.rs`, `rpc.rs`, `typing.rs` | [[Research/Port UI]] |
| port-menus | `menus.rs` | [[Research/Port Menus]] |
| send-hook | `send_hook.rs` (new) | [[Research/Message Send]] |
| edit-hook | `edit_hook.rs` (new) | [[Research/Message Edit Save]] |
| ready-data | `ready.rs` (new) | [[Research/Ready For Plugins]] |
| parity | the five send plugins in `crates/vinny/src/plugins/` | [[Research/Vencord Message Events]] |
