# Port 2.0.102170: review

A second check of the move from 2.0.101989, 2026-12-25, made to prove it wrong. [V]: read in both binaries or in the code. [G]: a guess. Nothing here was seen running. The port itself: [[Research/Port 2.0.102170]].

**Result: no wrong address, field or hash was found in code that runs.** Four frozen-build checks had old numbers when the review started (19:35), and were fixed by others while it ran.

## Errors found, all fixed since [V]

| Where | Old | New | Kind |
|---|---|---|---|
| `who_reacted.rs:55` `STORED` | `(0xc433668, 0xc433ccc, ..)` | `(0xc553588, 0xc553bf4, 0x511a5946adf43872)` | guard that runs: the module would have refused, not crashed |
| `menus.rs:1771` | `0x10cc_9cc6` | `0x10cc_a8d6` | test only |
| `emoji_menu.rs:323` | `0x163e_8238` | `0x163e_89e8` | test only |
| `gateway.rs:866` | `0x1a802890`, `0x1a8028a8` | `0x1a802930`, `0x1a802948` | test only |

With them fixed, the loader's frozen-build tests give 76 passed, 0 failed (`--ignored --skip live`, in a copy).

## How it was checked
A separate program, sharing no code with `rematch.rs`, compared old and new functions. It follows page registers along every branch instead of line by line, compares what each address leads to (calls, texts, constants, vtables, jump tables), and does the same for everything reached from there.

- 2602 pairs of numbers from the source, in 1959 functions. All of these functions have the same instructions, registers, constants and field offsets [V]. One is no real pair: `0xa4cf` in `raw_dialog.rs:171` is not an address.
- 13 were flagged for a loaded address. All are harmless: text templates that end before the difference, plain numbers that look like addresses, and address zero [V].
- 270399 functions are reached from them; 269774 have nothing flagged. About 80 have other code [V].
- Each of the 1089 `(start, end, hash)` ranges for the new build matches the new file. The only others are in older builds' tables [V].
- Callers: every function we name has as many callers in both builds, apart from alloc, free and three other widely shared ones. So none was merged with another or split in two [V].
- Source lines: of 87365 places in Discord's data that name a source line, one differs (`native_backtrace.rs`) [V]. So this is close to a plain rebuild.

## Callees that changed
Of the functions we name, one directly calls a function with other code: `+0xbbce40c` -> `+0xbbce28c` (`timestamp_picker.rs:58`) calls `+0xc1a7f30` -> `+0xc1486b8`, which looks up translated text. It differs in one clean-up call near its end. Arguments and result are used the same way [V].

Deeper down, the differences are padding, instruction order and inlining [V for the ones read, G for the rest]. One type did grow: a map entry behind `ops/push.rs`, by 4 bytes (`+0xc1abcf8` -> `+0xc14bf90`). No module of ours names that code [V].

## Layouts in `builds.rs`
Read again in the new code [V]:
- `hitbox_behavior` 0x4ef, `group` 0x3f0, `hover_style` 0x498, `group_hover` 0x408: `+0xab32ce8`; the last two also in `+0xab35714`.
- `element_id` 0x3c8: `+0xab30030`. Style box 0x448: `+0xab73f40`. Img `source` 0x4f8: `+0x9e25c5c`.
- Button click 0x2e8: `+0x33cd4c0`. Variant 0x357: `+0x95f5290`. Switch change 0x248: `+0x7c4cfbc`.
- `page_at` 0x3e8: `+0x18d1b0`. `notify_table` 0x578: `+0xa9e8e84`. `list_from_slot`: `+0x1b40d8` and `+0x1b4168`.
- `logout_id` is "us-logout". The icon list has the same names in the same order, and all eight numbers fit.
- `colour_table`: the lookup and the setter are the same code as before. The sizes were not worked out again from scratch.
- Tables of older builds, in `builds.rs` and `panel.rs`: unchanged.

## Weak spots in `vinny-locate --port`
None gave a wrong answer this time, but a bigger update could.
1. **A forgotten page is silent.** The comment in `differences` says that forgetting too many "only means more to look at". Not so: if the register is forgotten and the instruction word is the same, nothing is reported, even if the page differs. It happened once here (a harmless move).
2. **A function can vouch for itself.** `propagate` accepts a match on one vote, and that vote can come from the function being checked. For data nothing else is compared, so a changed text or global can read as PROVEN.
3. **PROVEN is about the body only.** A called function only has to be matched, not the same. Vtables and jump tables aren't compared.
4. **False alarms:** zero padding behind a function counts as length ("code"), and branch islands aren't followed ("calls", "lost").
5. **`apply.py` skips numbers with underscores.** That is where two of the test errors came from.

## Not checked
- Anything live.
- `section_page` 25 and the numbers of settings were taken over because the code that uses them is the same.
- The matches of functions reached only through data, beyond the first few vtable entries, are less certain [G].
