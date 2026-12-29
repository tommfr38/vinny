---
tags: [research, plugin]
---
# Experiments

Port of Vencord's `experiments`. Discord 2.0.102170, offsets from the image's start. [V] read in code, [L] seen live, [G] guess. Nothing here has been seen live yet.

## What Discord has
The native client has all of it, only closed to people who aren't staff. [V] The page is Discord's own; Vinny builds none.
- **Staff?** `+0xbb75bf0(client) -> bool`, 27 callers, among them network captures and calls. Vinny leaves it alone.
- **Settings pages.** Numbered: `0x16` Experiments, `0x17` Build Overrides, `0x18` Developer Options, `0x19` Phoenix (staff). `+0x90c8bbc(page, facts) -> bool` says for the list, the gear's menu and links into the settings whether a page is there. [V] Vinny answers yes for `0x16` and `0x18`.
- **The experiments page** is put together at start for everyone (`+0x452d15c`), drawn by `+0x4601700`: search box, then the list or "No Experiments Found". No staff check inside was found. [V]
- **What it lists:** 23 experiments built into the client (table at `+0x1a804188`, 0x58 bytes each), those the server has assigned to the account, and those from `GET /apex/experiments/metadata`. [V] Discord sends that request when the page opens. What the server answers to someone who isn't staff: not known. [G] Without an answer the first two kinds are still listed.
- **Links in messages.** `+0xd75f828` reads `dev://` links for everyone. `+0xbb74f9c(client, &link) -> bool` decides whether one gets its card, when messages are prepared and again when they are drawn. The link's first word: `1<<63` a build override, `(1<<63)+1` an experiment, else a playground. [V] Vinny answers yes for the last two.
- **Playgrounds.** `dev://playground/<collection>/<story>`: 20 collections with some 370 stories are in this build (table at `+0x19ff6010`), `mana/badge` for one. [V]
  - The card's button only works when the link names a story the build has. For `dev://playground/mana` alone Discord switches the button off, for staff too (`+0x45837b8`). [V]
  - Pressing it sends `devtools::OpenPlayground` (`+0x725c7cc`), which first asks `+0xb077908(client) -> bool`: staff, or in the experiment `2026-02-mana-playground-access`. On no, nothing happens and nothing is shown. [V] Vinny answers yes there. Only the opening of the playground asks it, also from Discord's other ways to it.
  - After it the handler (`+0x46ab5c4`) opens the layer `component-playground`. No staff check was found on that way or in making the view. [V]
- **Treatments below zero.** `+0xd75be6c(text, len)` takes only digits after the slash. The value itself is signed all the way to the override. [V] Vinny shows it `/01` for `/-1`, then changes the sign, and the text kept for Copy Link.
- An experiment the client doesn't know gets no card (`+0xbb75184` answers none). [V] Vencord's fixes for names that crash the web client have nothing to fix here: names are looked up in a hash table.

## Overrides
- Set and cleared by `+0xbb76540(client, &what)`, saved on this computer under `libdiscord.experiment_overrides`. No staff check. [V]
- **Reports to Discord.** Setting one (not clearing) queues an analytics event, `experiment_…_exposure_suppressed`, reason `client_override` (`+0xbca2cb0`). [V] Vinny leaves that call out while the plugin is on, only for that reason.
- An overridden experiment is not reported as seen: Discord's evaluator (`+0xe1e15d8`) makes no exposure when the answer came from an override. [V] The older kind of exposure (`legacy_exposures.rs`) was not read. [G]
- What a switched on feature sends by itself is that feature's own doing, as in Vencord.
- **At start** `+0xbb5eac0` reads the saved ones back, also after an account switch, and hands them to `+0xb85ab34(client, _, _, &[&setting; 4], _)`. The third setting is the overrides. No staff check, so they would go on working without Vinny's plugin. [V]
- **Plugin off:** on the web, overrides only count while `isDeveloper` is true, and stay saved. Vinny does the same: when `storage.json` says the user switched Experiments off, the overrides are left out there. They stay saved and are back when the plugin is on. If the plugin was never touched, Vinny leaves out nothing.
- **If an override crashes Discord at start:** `vinny disable Experiments`, start: Discord runs without any override. To get rid of it for good, switch the plugin on and clear the override before anything uses it; there is no way to delete a single one from outside.

## Differences from Vencord
- "Vinny" in place of "Vencord" in the card's text. The card stands above the search box; the installation ID isn't on this page.
- The card is made of Vinny's own box with Discord's colours.
- "Clear Treatment"/"Apply Treatment", the playground and its button, and the page's switches are Discord's. So a playground link without a story has a button that does nothing.
- The gear's quick menu lists Experiments, probably not Developer Options (`+0x5e9e4b4` asks for staff again) [G]. The settings window has both.
- Build Overrides stays closed: the web client asks for staff there, which Vencord doesn't change.
- Left out: the tip about cmd+opt+O. It is about Chromium's DevTools, which this client doesn't have.
- Left out: the layout fix for the installation ID's row.
- With the plugin switched off in Vinny, a Discord employee's own overrides are left out too.
- Vencord doesn't stop the "exposure suppressed" event.
- Overrides stay in Discord's settings after Vinny is removed, and that Discord would use them. Clear them first.

## To check on screen
Turn the plugin on and restart Discord. `2021-02_staff_qc_debugging` is described by Discord as "Not a real experiment", so it is safe to override. One test server and one account are enough.
1. User settings, sidebar: Experiments and Developer Options are there. Build Overrides isn't.
2. Open Experiments: the card "Hold on!!" above the search box, four texts, the third with "Vinny", the last one bold. Below it a list, not "No Experiments Found".
3. Make the window narrow, then wide: the card's text wraps and the list still scrolls to its end.
4. Search "voice": fewer rows, the card stays. Search "zzzz": "No Experiments Found", the card stays.
5. Open Developer Options: it opens and shows Discord's switches. Change nothing.
6. Send `dev://experiment/2021-02_staff_qc_debugging/1` in the test server: a card with "Apply Treatment 1".
7. Press it: the button becomes "Clear Treatment 1", and the Experiments page shows the override. Press again: gone in both places.
8. Send the same link with `/-1`: a card with "Apply Treatment -1". Its Copy Link gives the link with `-1`. Apply, then clear.
9. The same link without a treatment: a card; what stands in place of the apply button was not read [G].
10. Send `dev://playground/mana/badge`: a card with a button. Press it: Discord's playground opens on that story. Close it. Look only: what a story of the payment or Nitro collections does when used was not read [G]. `dev://playground/mana` gives a card whose button is switched off.
11. Apply 6 again. Switch the plugin off, restart: no Experiments and no Developer Options in the settings, no cards on the three messages. `loader.log` has "Discord starts without the overrides set with it".
12. Switch it on, restart: Experiments still shows the override of 11. Clear it.
13. Crash way out: with an override set and Discord closed, `vinny disable Experiments` in a terminal, start: as 11.
14. Switch to the second account and back with the plugin on: both pages are there for both accounts.

## Seen on screen
2026-12-29: every step, with these notes. What the card's Copy Link puts on the clipboard (8) wasn't checked.
- The playground opens on the story of the link. Only looked at, nothing in it was used.
- Way out (13): with an override set and Discord closed, `vinny disable Experiments` starts Discord without it. Switched on again, the override is back.
- A card that is already drawn goes at the next redraw after switching off.
