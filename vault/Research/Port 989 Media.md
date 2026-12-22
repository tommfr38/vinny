# Port to 2.0.101989: media (`deleted_media.rs`, `deleted_remove.rs`, `attachment_requests.rs`)

Started 2026-12-22. Read [[Research/Port 2.0.101989]] first; what each hook does is in [[Research/MessageLogger Media]]. Offsets are old (2.0.101652) -> new (2.0.101989). Tags: [V] read in the new code, [G] guess.

## attachment_requests.rs: ported, every contract re-read [V]
The build now has linker branch islands (`b target`, 40951 of them, `+0x7c08968`-`+0x7c30940`): a call may go to an island first. `--refs` then names the island.

| what | old | new | proof |
|---|---|---|---|
| CACHED_IDS `messages.rs:933` | `0xb0875a8` | `(0xbc11084, 0xbc113f8, 0x02e64035e4d5d377)` | only function naming that line. x0..x2 the same, x8 out: tag -1 at +0, Vec at +8; items at message `+0xa8`/`+0xb0`, stride 0x230; id compared at arc `+0x1f8`. Only the cache's own offsets moved |
| ID_COPY | `0xb2ed098` | `(0xbeb3b58, 0xbeb3ca0, 0xc49510cea49f49c8)` | same down to the numbers (0x230, id +0x1f0); called by CACHED_IDS only |
| REMOVE `attachments.rs:194` | `0x547d34c` | `(0x3b7e144, 0x3b7ea40, 0x504c648cc14d7c8b)` | calls CACHED_IDS at `+0x3b7e1e8`, tag -1 test, Vec read, filter `+0x6586bf8` (one `b`) -> REMOVE_FILTER |
| REMOVE_FILTER | `0x5570b08` | `(0x65710b4, 0x65711f0, 0xafbe688eda5e8210)` | identical |
| ID_JSON | `0x557d4a8` | `(0x65769a4, 0x6576b44, 0x578c25b79bd7830b)` | identical but constants; skips id == `[x10]`, key bytes "id" (`+0x6576a20`) |
| MODIFY `modify.rs:267` | `0x7088d74` | `(0x6a24984, 0x6a25748, 0x57d0f61492de720e)` | CACHED_IDS at `+0x6a24a68`, contains at `+0x6a24b14`, list map at `+0x6a24b70` |
| CONTAINS | `0xa13f6a4` | `(0xab7e6bc, 0xab7e780, 0xc068675b5d08eb6b)` | identical code, 40 bytes of zero padding after it |
| MODIFY_LIST | `0x708b1dc` | `(0x6a273dc, 0x6a274a4, 0x3017f36af04bd95b)` | what MODIFY calls. **The matcher's `0xb4e64ec` is a twin used elsewhere** |
| FORUM_POST | `0x654f14c` | `(0x60a9578, 0x60aa828, 0xcd06563126dd8791)` | `forum_post_media.rs:144/162/167`; calls FORUM_EXISTING at `+0x60a9950` with (&channel, &message) |
| FORUM_EXISTING | `0x6539bd4` | `(0x608da00, 0x608da9c, 0x40bcb5ec4655d5e7)` | identical; `ldr x2, [x20]` = message id; list at `+0xa8`, 0x230 |
| FIND_MESSAGE | `0xd270734` | `(0xe1945a4, 0xe194788, 0xbad81740383b884d)` | hash inlined to a call, map entry 0x2e8 (was 0x2b8); `[arc+0x1f8] == x2`, returns arc+0x10 |
| FORUM_MAP | `0x6558158` | `(0x60b19c8, 0x60b1b60, 0x5254c31dc8ecabb6)` | identical; only caller FORUM_EXISTING |
| FORUM_ITEM | `0x6531d14` | `(0x6085ef4, 0x6085fb8, 0xa81b20c98f243510)` | error drop inlined; hands `&item` to the serializer `+0xe849b4c` -> `+0xe81d580` ("Attachment", `"id"` from item `+0x1f0` at `+0xe81d650`), which takes `&self` |
| FORUM_LOOP | `0x653a9f8` | `(0x608f08c, 0x608f1f8, 0x3f395990c82cb7c4)` | identical; calls FORUM_ITEM |

The PATCH with `attachments` (`endpoints.rs:793/796`, was 754/757) is built by the same three functions only. The text edit (`+0x3b8d700`, outbox `+0xba79f48`) sends content/allowed_mentions/components, Suppress Embeds (`+0x3b9014c`) flags.

## deleted_remove.rs: ported, contracts re-read [V]
| what | old | new | proof |
|---|---|---|---|
| PROPS (replaced) | `0x51f4340` | `(0x3c5eb40, 0x3c5f0e4, 0x8f7e886cbd42beff)` | same six arguments, x8 out, none = -1 at +0. **The answer grew from 0xa8 to 0xb8 bytes**: `Props` is 23 words now (a too small one would let Discord write past it). Slot `+0x218` of the table `+0x19f555e0` (handed out by `+0x397b758`). The matcher's `+0x3c6168c` / `+0x19f78ce8` is another host type |
| MESSAGE_OF (called) | `0x6fc888c` | `(0x7af426c, 0x7af428c, 0x15ad938917db472d)` | identical; PROPS calls it with its x0 |
| flags read | `0xc6f4f98` | `(0xd23cd98, 0xd23ce04, 0xddb884d7242c7bb7)` | identical, byte 1 kept |
| (flag, kind) pairs | `0xc6ac46c` | `(0xd20b3bc, 0xd20b3f0, 0x83860a950ffe4ce9)` | identical: Modify 0, Remove 1, Download 2 |
| collect, its jump | `0xba8369c` | `(0xc66c964, 0xc66c968, 0x636185397205fd53)` | one `b +0xc66d760` |
| collect | `0xba84644` | `(0xc66d760, 0xc66d850, 0xdc3efe6c411b28bf)` | keeps kinds whose bit 0 is set |
| buttons | `0x8ac7a04` | `(0x95eccd8, 0x95eea4c, 0xd4b41006feb1eeef)` | kind 0 Modify props `+0x70`, 1 Remove `+0x80`, else Download `+0x90` |
| Remove's action | `0x52b9708` | `(0x3a1126c, 0x3a11330, 0x0ac548bb41656488)` | sets props `+0x80`, copies 0xb8 bytes; only called by PROPS (`+0x3c5ef48`) |

Find again: string `REMOVE_ATTACHMENT_TOOLTIP_TEXT` -> buttons builder -> who sets props `+0x80` -> PROPS.

Open:
- Who calls the slot (so x1's meaning) is still not found, as in the old build [G]; it worked live there.
- **New: a second Remove.** `mosaic-hover-remove` is built by `+0x7f62b74`, used by `+0x7f62d78` (from `+0x67899a0`) and `+0x7f634b0` (from the non-visual list, `+0x65c0710`), only when an extra state pointer is there. It looks like the editor's own "edit this message's attachments" [G]. PROPS doesn't go through it, so a deleted attachment may show Remove there. No new request with `attachments` was found.

## deleted_media.rs: ported, contracts re-read [V]
### What changed for Vinny
| what | old | new | proof |
|---|---|---|---|
| box saturation, in the rare part | byte `+0x2b3` = 1 (bool) | byte `+0x2d6` = 1 (**1 + percentage**, 0 = not set) | setter `+0x7d5b580`: round(s*100), at most 255, `add #1`, `strb [x0,#0x2d6]`; the story asks for 0 (`+0x7d5700c`); lowering decodes (b-1)/100 (`+0x9caf9e4`) |
| element's rare part | `+0xa8` | `+0xa8` | `+0x9c4594c` |
| rare part size | 0x2f0 | 0x2e8 | NEW_RARE; made and copied by Discord only |
| window entity stack | `+0x2ca0` | `+0x2e38` (len `+0x2e40`) | push `+0xaa1438c`, pop `+0xaa14ba4` |
| window mouse | `+0x4048` | `+0x42e0` | ten `str d0,[x21,#0x42e0]` in DISPATCH |
| Img source, grayscale | `+0x4f0`, `+0x531` | `+0x4f8`, `+0x539` | `Img::new` `+0xa6c48e0`; Discord's setter `+0x5a1e17c` (`strb w1,[x9,#0x539]`, only gift_accept) |
| effect saturation | `+0x78` | `+0x78` | EFFECT `+0x9daf9b8` |
| fill closure | 0, 0x38, 0x50 | same | `+0xa994e14`, `+0xa9951d8`, `+0xa9953f0`, `+0xa9951e8` |
| emoji loader vtable | `0x18c994e0` | `0x1a37e520` (0xd8, call `+0x9498390`) | stored at `+0x947d6b8` |
| URL loader vtable | `0x18d53bb8` | `0x1a423b28` (0x90, call `+0xa56e870`) | stored at `+0xa595d44` |

### Functions
| what | old | new | proof |
|---|---|---|---|
| SET_ID (replaced) | `0x85c4324` | `(0x916ca70, 0x916cb54, 0x08162dd0674f1ec0)` | x0 handle, x1 `&mut {cap, ptr, len}` freed inside, handle back. Every id string Vinny reads goes through it (template uses checked one by one) |
| MAKE_MUT | `0x8eea2f8` | `(0x9d01204, 0x9d012d0, 0xbdc7beb43f2a3699)` | identical; `+0x9d40600` is one `b` to it |
| NEW_RARE | `0x8fb9efc` | `(0x9d95440, 0x9d955e8, 0xb16132cc6ff41ae4)` | no arguments, counts 1/1 |
| RARE_MUT | `0x8e7fbcc` | `(0x9c97394, 0x9c974a8, 0xde992e16a417846f)` | x0 = slot, returns arc+0x10 |
| story | `0x8d968fc` | `(0x7d56ad8, 0x7d57444, 0x3679f98cc8399d34)` | sets saturation 0 |
| setter | new | `(0x7d5b580, 0x7d5b61c, 0x45ebe4939d0c6fe6)` | the byte's value |
| setter's way to the rare part | new | `(0x9c4594c, 0x9c45984, 0xf0996bb99e0282b1)` | NEW_RARE when empty, then RARE_MUT |
| rare reset | `0x8fbb3f8` | `(0x9d95aac, 0x9d95e78, 0x05e773f2485488e7)` | clears the byte |
| lowering | `0x927b4c0` | `(0x9caf2c0, 0x9cb4e80, 0x515dc4f4cbc12b3d)` | byte -> element `+0x120`/`+0x124` (`+0x9cb3810`) |
| needs the full lowering | new | `(0x9be9658, 0x9be96b0, 0x2ef3215ab20cc03e)` | yes when the byte is set |
| may take the light lowering | new | `(0x9cc7594, 0x9cc7704, 0x34130db332c6bd4a)` | no for any box with a rare part |
| div builder | `0xe0091f4` | `(0xecceea4, 0xecd8400, 0xc516aac8aaa98cad)` | wraps when saturation isn't 1; wrapper `+0xa8` = value * a global accessibility saturation (0 stays 0) |
| wrapper maker | `0x94a9da4` | `(0x9e54144, 0x9e54268, 0x57c1cee91f18f001)` |  |
| wrapper paint | `0x95b947c` | `(0x9f61364, 0x9f61880, 0xca01a71656abc35c)` | calls EFFECT at `+0x9f617d4`: x0 window, x1 bounds, x2 a fresh stack copy, x3 closure |
| the copy | new | `(0x9eef088, 0x9eef350, 0x37ab9311d7d9897f)` | wrapper `+0x90..0xb0` -> effect `+0x60..0x80`, each paint |
| wrapper prepaint | `0x95b9988` | `(0x9f61880, 0x9f61c54, 0xfe15217408289b50)` |  |
| tile | `0x5745c70` | `(0x677c6d8, 0x677cca4, 0x17852a324a6a2125)` | `media-{x0 message}-{x1 = item +0x2b8}` at `+0x677c9a4` |
| file list | `0x571f994` | `(0x65bff7c, 0x65c0950, 0x14ba0ceb0ccaf19a)` | spoiler ids at `+0x65c00b8`, `+0x65c02bc`, `+0x65c0474`, then `non-visual-` at `+0x65c0788`; both from the same message id; voice has no spoiler id |
| sticker accessory | `0x28591ac` | `(0x6568c7c, 0x65699d8, 0x408cde46a11330c5)` | index + 0xbb8 (`+0x6568f50`), message = x0, `media-` set at `+0x6568fa4` |
| sticker loop | `0x28b7578` | `(0x65c1718, 0x65c17ec, 0xb2a05b403f38d54d)` | hands on accessory `+0x28` |
| sticker row | `0x28a33a0` | `(0x6568bb0, 0x6568c7c, 0x02dd9694cce809f5)` | callers `+0x2350d2c`, `+0x675f570` |
| sticker builder | `0x28ac510` | `(0x6526500, 0x65265b8, 0x35315383be2fb851)` | accessory `+0x28` = message `+0x1e8`, its id |
| EFFECT (probed, called) | `0x93fe2e0` | `(0x9daf964, 0x9db0140, 0x997c5b0a4029e856)` | same arguments, effect and closure layout; paints the child once on each of five ways (`+0x9dafcd0`, `+0x9daff14`, `+0x9daffb4`, `+0x9db0048`, `+0x9db00e8`) |
| CHILD_PAINT | `0x9fc8db4` | `(0xab487fc, 0xab48838, 0x4fb3b8eeb8ce6f1f)` | same seven words |
| effects check | `0xa0e0144` | `(0xa9dd81c, 0xa9dd85c, 0x504756c53f3cd051)` | window `+0x3980` |
| begin effect | `0x9fc44f8` | `(0xab40790, 0xab41084, 0xffb672f5a7760a72)` | op 0x11 (was 0xf), nesting `+0x848`, skipped `+0x840`, stack `+0x5e0` |
| end effect | `0x9fc39c0` | `(0xab3fc40, 0xab40790, 0x77979b752a9c7c7c)` | op 0x12 (was 0x10), same counters |
| DISPATCH (probed) | `0xa107480` | `(0xaa02080, 0xaa05854, 0x2c41c57006e582a3)` | x0 window, x1 event, x2 App |
| FILL (replaced) | `0xa0ac858` | `(0xa994de4, 0xa995678, 0x9211843661a0ac86)` | x0 closure (now `sp+0x10` in the caller), x1 window; nothing after its four calls reads x0 |
| fill's caller | `0xa03167c` | `(0xa94d400, 0xa94d6a8, 0x45a846f67d05675b)` |  |
| Img paint | `0xa004ba4` | `(0xab7e43c, 0xab7e6a0, 0x98d2fca82a53fcd1)` | hands on `&Img+0x539` |
| closure chain | new | `(0xa95065c, 0xa950abc, 0xdafa7a0fcd23d164)` |  |
| closure chain | `0xa0a0220` | `(0xa987594, 0xa9878b8, 0x352ae8c73e7a7d81)` |  |
| closure chain | new | `(0xa934c04, 0xa9350fc, 0x1556413bd722191b)` |  |
| closure chain | new | `(0xa94c488, 0xa94c61c, 0xef60777abb9f82ec)` |  |
| closure chain | new | `(0xa993214, 0xa993474, 0xfcef1e349c0f302e)` |  |
| Img::new | `0x9b1f4e4` | `(0xa6c48e0, 0xa6c4964, 0x943c5da55ffa8de2)` |  |
| paint_image | `0xa105d68` | `(0xaa007c0, 0xaa01480, 0xecee951fc9b91cff)` | w6 -> sprite's grayscale (`+0xaa01244`) |
| custom emoji source | `0x8a0bb7c` | `(0x947d5dc, 0x947d70c, 0xe638983bd03bddfd)` |  |
| custom emoji request | `0x8a4cc5c` | `(0x94c933c, 0x94c93c0, 0x44aea923569fdd4b)` |  |
| URL source | `0x9ba7244` | `(0xa595c78, 0xa595d94, 0xe14f6f9678107db6)` |  |
| emoji loader's call | `0x8a250b0` | `(0x9498390, 0x94983cc, 0xaa9f9a4a67e1ae66)` |  |
| URL loader's call | `0x9b7d9cc` | `(0xa56e870, 0xa56e8ac, 0x51a52f7473e8679c)` |  |
| reads `emoji/...svg` | `0x741c8e0` | `(0x7eefa0c, 0x7eefaa0, 0xa9d2ff434a7a0d5f)` |  |
| writes it | `0x74074f4` | `(0x7edc614, 0x7edc990, 0x383636a001025be5)` |  |
| rich text | `0x8ed7380` | `(0x9972b40, 0x9973c48, 0x7c938e9428e44298)` |  |
| its icon node | `0x9286574` | `(0x99067d0, 0x9906ca8, 0xab2321540083671e)` | arguments moved, same branches |
| path -> source | `0x9ba5254` | `(0xa593e10, 0xa593e84, 0x34c9b4bd4db014b3)` |  |
| is it a URL | `0x9b9d2b0` | `(0xa58c008, 0xa58c108, 0x8ae39750801cb37d)` |  |
| URL -> loader | `0x90af208` | `(0x96d9230, 0x96d9354, 0xbec052d6201630f6)` | identical |
| small string reader | `0xa149884` | `(0xab87f04, 0xab87f40, 0x3358b26630209de8)` | identical |
| view paint | `0xa118e98` | `(0xaa1427c, 0xaa15104, 0xc6fdb188d4fcabc2)` | pushes and pops the entity stack |

Find again: `media-` template -> SET_ID; leyline story strings -> setter -> byte; `{}/brightness-keyframes` -> lowering; `{}/transform-loop` -> div builder -> wrapper; wrapper paint -> EFFECT; `reentrant call to with_element_state` -> Img's closure chain -> FILL.

### Guesses, to see live
- Item `+0x2b8` is the attachment's place [G]: field, stride 0x2d8 and every copy of it (`+0x6797584`, `+0x67c7374`, `+0x65a4804`) are as before, but the first writer wasn't found.
- The sprite shader's on/off test of `grayscale` wasn't read again [G].
- The timeline's own sticker path (`+0x675f570`) uses the same accessory struct; only the registered path's fill was read, its id at `+0x28` is [G] there.
- Discord multiplies its accessibility saturation into the wrapper. Below 100 %, a hovered deleted picture still goes to full colour, not to that setting.

## Tests
Clone, 2026-12-22: the three modules with `--include-ignored` (guards, hook points, instruction words, vtables against stable-2.0.101989) and the whole workspace pass, no warnings. Nothing run in Discord yet.
