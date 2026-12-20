# Vinny: rules for Claude

**DONT CUT CORNERS!!!**
**CUTTING CORNERS LEAD TO MORE WORK LATER.** Do the real fix, not the shortcut that "works for now". If a fix depends on something unrelated (e.g. a feature needing another plugin switched on), it isn't done.

- **EVERY MOD WORKS SEPARATELY.** No plugin may need another plugin switched on, and a switched-off plugin leaves Discord as it was (Decisions D25). Test every feature with every other plugin off. Never write a break of this down as an "open item": fix it.
- **Never return half-complete work without clearly saying so.** If any part of the ask doesn't work yet, say that first, plainly.
- **Working solo:** when the owner says "work solo/alone", ask for full system control (full-screen computer use) right away, since they will be away and can't accept or decline permission prompts, then do the full testing yourself on screen.
- **Research:** use the internet first: GitHub (gpui/Zed source, Vencord's plugins), docs, and any Phoenix reference source the owner provides. Then confirm in the binary.
- **Don't stall:** don't stop to ask about in-scope steps the owner already authorized. Come back with it working on screen, or with exactly where it stopped.
- **Don't stop after each step:** a mod with 3 features, one taking 14 hours, is done in one go, all of it. No handing back "1/57th done".
- **Always use subagents for an extensive task.**
- **Read `vinny/Master Prompt.md` first** (the owner's full rules: research order, working solo, agents and how to brief them, finishing). Give it to every agent.
- The vault is `vinny/` (start at `vinny/Home.md` and `vinny/Handoff Plugins.md`).
- Never log message text or personal data (D15). Don't commit unless asked. End on a plain launch (no research env vars). Never leave Discord in a crash loop.

**DONT CUT CORNERS!!!**
