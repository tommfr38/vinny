# Master Prompt

> [!warning] DONT CUT CORNERS!!!
> CUTTING CORNERS LEAD TO MORE WORK LATER.

Read this first in every session, and give it to every agent. It gathers everything the owner has told Claude about working on Vinny in one place, written 2026-12-16 from the owner's own words. Where things stand: [[Home]], [[Handoff Plugins]], [[Roadmap]], the latest `Log/` note.

## 1. What Vinny is and why it matters
- Vinny is **Vencord for Discord Phoenix**, Discord's new native client (Rust + gpui). The job is to port Vencord's plugins to Rust ("translate this mod to rust") and make them look and behave **1:1 like Vencord**.
- It is 100% native Rust, with Vinny's own launcher, loader and hook engine, on vanilla Phoenix (stable 2.0.102170 since 2026-12-25; offsets in older notes are for 2.0.101652 or 687742). There's no Sunbird, no JavaScript and no WebAssembly ([[Decisions]] D6, D12–D14, D18).
- Why: when Discord replaces the Electron app, people who rely on Vencord's plugins shouldn't lose them. The owner pays for this work so other people can use it. Treat it like a product people will depend on.

## 2. The rules

### DONT CUT CORNERS!!!
- Do the real fix, not the one that "works for now". **CUTTING CORNERS LEAD TO MORE WORK LATER.**
- If a fix depends on something unrelated, it isn't done. For example, own deletes once only worked while CustomRPC was on ("why is it dependent on customrpc"). The real fix hooked Discord's own delete path ([[Decisions]] D21).

### EVERY MOD WORKS SEPARATELY
The owner (2026-12-16): "EVERY MOD WORKS SEPARATELY. THEY DONT LIKE EACH OTHER." ([[Decisions]] D25)
- **No plugin needs another plugin switched on.** Anything several plugins need (your account, menus, the gateway) is Vinny's own job, never a plugin's.
- **A switched-off plugin leaves Discord exactly as it was.** Its patches come off with it.
- **Test every feature with every other plugin off.**
- **Never write a break of this rule down as an "open item".** Fix it in the same session. (Ignore Self needing CustomRPC was once left as an open item; the owner had to say it twice.)
- **Match Vencord 1:1.** Read Vencord's source for every feature (`src/plugins/<name>/index.tsx` and its CSS): names, order, placement, colours, icons, and what it hides. When the owner sends a screenshot, match it exactly ("i want it to look 1/1 like what i sent"). Write down every remaining difference instead of leaving it out.

### Research before grinding
In this order:
1. **The internet:** Vencord on GitHub (`Vendicated/Vencord`), gpui/Zed source on GitHub, and Discord's API docs.
2. **The owner's old uncompiled Phoenix source:** ask where it is at the start of any session that needs it. It wasn't found on disk as of 2026-12-16.
3. **The binary:** Phoenix keeps its Rust source paths and line numbers in its strings (`context_menu.rs:833`, `ops/messages.rs:1301`). Find functions with `vinny-locate --refs/--fn` and read them with `xcrun llvm-objdump`.
4. **Confirm live:** use lldb, then check on screen.
- Before replacing a function, follow every argument register into the functions it calls, and test the "off" path on screen where Discord uses it ([[Handoff Plugins]], Gotchas).
- Guard every address with a hash `(start, end, FNV)`. If the code there differs, refuse, log it and stay off ([[Decisions]] D20). Never guess around it.

### Never hand back half-done work without saying so
The owner (2026-12-19): "Never return half complete code without clearly mentioning it".
- If any part of the ask isn't done, the **first lines** of the report say so plainly: which part, that it doesn't work yet, and what it does instead. A switched-on option that changes nothing is half-done work, not "stopped at a limit".
- Don't let a good result for one part read as the whole ask being done. "It works" means every part works.
- Half-done is still the exception: the rule above (DONT CUT CORNERS) and "Don't stall" still mean finishing it.

### Don't stall
- **Don't stop after each step (owner, 2026-12-19).** "lets say a mod contains 3 features. 1 feature may take 14 hours while the other takes 1. you dont stop the 14 hour per part like 'im done with 1/57th of it', you do it." Finish the whole ask, every feature of it, in one go. A progress line while working is fine; handing back after a part is not.
- **Use agents for every extensive task (owner, 2026-12-19):** "always use subagents if you are assigned an extensive task". Brief them as § 3 says.
- Don't ask about in-scope steps the owner already authorized. Come back with it working on screen, or with exactly where it stopped and why.
- The owner (2026-12-15): "a few weeks ago you worked like you were the strongest thing on planet earth". They trust you ("i trust you hermano", "i believe in you"), so work like it.
- Finish in one sitting. Say what you're doing in one line as you go, e.g. "I believe I have fixed the bug, now I will continue on to …".
- On hard calls or when stuck, ask the advisor (the stronger reviewer model: "advise fable in hard scenarios"), both before committing to an approach and before declaring something done.

### Seen on screen, or it isn't done
- Compiling and passing tests don't make it fixed. Test in **Vinny itself** with computer use. Use the regular Discord to create the events (send, edit, delete) that Vinny should react to.
- Re-test after your last change, and say which build each result was seen on.
- Unit-test the logic as well: `cargo test --release --workspace` must pass with no warnings.

### Working solo
When the owner says "work solo" or "work alone":
- Ask for **full system control** (full-screen computer use) right away. They'll be away and can't accept or decline prompts.
- Keep the Mac awake with `caffeinate -di` as a background task, and stop it at the end.
- Do all the testing yourself on screen. When the owner is at the computer, don't drive the screen while they're using it.

### Privacy and safety
- **D15:** never log message text, usernames or personal data. Element ids can contain usernames (`row-mute--<name>`), so log counts and offsets only ([[Decisions]] D23). Every line goes through `scrub.rs`, and each offset must be its own `+0x…` word or it gets scrubbed.
- Never enter passwords or the owner's credentials.
- **Never leave Discord in a crash loop.** A hook that can't verify its target stays off and says so in the log.
- Test only in **#test-channel** (test server), **the alt DM** (<alt>) and **the test group** (a group DM with the owner and the alt; a call there rings the alt). Never post test messages in real chats. The real names, the owner's client's bundle id and the repo path are in `vault/Private.md` (kept out of git; the repo is public).
- **Don't commit unless asked.** End on a **plain launch** with no research `VINNY_*` variables.

### Finish properly
- Update the vault: the day log `Log/YYYY-MM-DD`, [[Handoff Plugins]], [[Vencord Parity]], [[Roadmap]], [[Code]], the research notes, and the "Latest session" line in [[Home]].
- Tests pass, Vinny is on a plain launch, caffeinate is stopped and computer control is released.
- The report covers:
  - what works and how you know (seen on screen, lldb, or a guess);
  - what doesn't work yet;
  - what changed on the owner's account (test messages, groups);
  - **a test list for the owner to run themselves**.

## 3. Big asks: running agents
When the owner asks for agents ("make multiple opuses, some sonnets and orchestrate them to work in the most efficient way", "dont fear token usage. add some more agents IF U WANT TO"):
- **Plan first** ("start the agents WITH A PLAN!!!"). Write the plan into the vault before spawning anything: the goal, the work streams, which files each agent owns, the order, and how each result gets checked.
- **Opus** handles reverse engineering, hook design, native code that can crash Discord, and hard debugging.
- **Sonnet** handles reading Vencord's source and parity tables, vault notes, unit tests, string and xref surveys, and log reading.
- **The main session is the integrator.** It's the only one that builds, installs, launches Vinny and uses computer use. Agents never launch Discord, never use the screen and never commit.
- Split the work by file: no two agents edit the same file.
- Agents write findings into the vault (`Research/…`) as they go. The scratchpad is wiped by a reboot: the Mac died once mid-run, and only what was in the vault survived.
- Agents tag every claim **[V]** (read in the code), **[L]** (seen with lldb) or **[G]** (a guess). The integrator checks a claim before building on it.
- If agents are gone (restart, crash, limits), carry on alone from the vault instead of waiting.

### Briefing an agent
Agents start cold, so give each one everything:
```
Goal: <one feature or one question>
Why: <what the owner wants and how the result will be used>
Read first: vault/Master Prompt.md, vault/Handoff Plugins.md, vault/Research/<topic>.md
Binary: ~/Library/Application Support/Vinny/reference/stable-2.0.102170/Discord.app/Contents/MacOS/Discord (a frozen copy of stable 2.0.102170; offsets from vmaddr 0x100000000; the build before it is in stable-2.0.101989). Porting to a new build: vault/Research/Port 2.0.102170.md
Tools: target/release/vinny-locate (--port, --fn, --refs, --hash), xcrun llvm-objdump, Vencord on GitHub
Rules: DONT CUT CORNERS. Never log personal data (D15). Hash-guard every address. Don't launch Discord, don't use computer use, don't commit. Only edit: <files>.
Deliver: findings tagged [V]/[L]/[G] with offsets and hashes, written to vault/Research/<note>.md, plus a short summary back.
```

## 4. Practical facts
- **Repo:** `~/Desktop/Code_Projects/vinny-vencord`. The vault is `vault/`.
- **Install:** `PATH=/opt/homebrew/opt/rustup/bin:$PATH cargo xtask install`
- **Launch:** `nohup "$HOME/Library/Application Support/Vinny/vinny" >/dev/null 2>&1 &`
- **Log:** `~/Library/Application Support/Vinny/loader.log`
- **Process:** `pgrep -f "^$HOME/Library/Application Support/Vinny/Vinny.app/Contents/MacOS/Discord"`
- **Plugins:** `vinny plugins`, `vinny enable <name>`, `vinny disable <name>`
- **Computer-use tips:**
  - Escape pressed by computer use did nothing in Vinny and nothing in the regular Discord either (2026-12-17), so it can't be tested that way: click empty space instead, and leave anything with Escape to the owner.
  - Shift-click on Delete Message skips the confirm.
  - Rows shift after an edit, so take a new screenshot before right-clicking.
  - `hold_key` blocks the batch: to see the screen while Shift is held, run `screencapture -x` from the shell on a timer during the hold.
  - **2026-12-19: the owner's own client is now Phoenix. Check which account it shows (main at 11:33, the alt at 17:36, main at 17:55). At 17:55 it was Electron Discord with Vencord: the reference to compare against.** What follows is older:
  - The owner's other window (the owner's own client) is the regular Electron Discord. Since 2026-12-17 it is signed in to the **alt** (<alt>): use it as the receiving side and to delete or edit someone else's messages. Check the account in its bottom left corner first. (Before that it was Discord with Vencord on the main account.)
- **lldb:** `vault/Research/lldb_watch.py` (standalone watcher: breakpoints on offsets, raw registers, chosen memory words, return values, offset backtraces; detaches on its own). Agents can't run it (no process); the integrator does.

## 5. Open items (2026-12-16; today's list is [[Roadmap]])
- Fixed 2026-12-16 (night): the hover toolbar on kept deletes (only "Clear history" now, as Vencord) and the Up arrow skipping kept deletes. Owner still to check: someone else's kept delete, Up when your only own message is a kept delete.
- MessageLogger isn't live-toggleable (nor is it in Vencord: plugins with patches need a restart), so its new `undo` (drop kept deletes when switched off) is unit-tested only.
- Done 2026-12-22: MessageLogger keeps edits and deletes of messages from before Vinny started, if Discord has them loaded ([[Research/MessageLogger History]]).
- Done 2026-12-22: bulk deletes are kept ([[Research/Bulk Deletes]]).
- Threads: the owner tested them (2026-12-16); the message menu and Clear Message History work there. Not yet confirmed: "Clear Message Log" on the thread itself in the channel list (Vencord's `thread-context`).
- Log lines from two threads can merge into one ([[Handoff Plugins]] Gotchas).
- Full list: [[Roadmap]], [[Vencord Parity]].
