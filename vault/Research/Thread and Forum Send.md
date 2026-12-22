# Thread and Forum Send

Discord Phoenix stable 2.0.101989. The first message of a new thread and of a new forum or media post, and how Vinny's sending plugins (ClearURLs, TextReplace, Unindent, SendTimestamps, FakeNitro) reach it. Offsets are from vmaddr 0x100000000. [V] = read in the code, [G] = guess.

## What Vencord does

- [V] Vencord's only pre-send patch is in the chat composer's module (the one with `.handleSendMessage,onResize:`): `_handlePreSend(channel.id, parsedMessage, options, props)`.
- [V] Discord web's thread creation (main bundle, module 971389) POSTs `CHANNEL_THREADS` or `CHANNEL_MESSAGE_THREADS`, then calls `sendMessage(thread.id, ...)`, `sendStickers` or the upload handler itself. The forum hook POSTs `CHANNEL_THREADS?use_nested_fields=true` with `{name, auto_archive_duration, applied_tags, message: {content, sticker_ids, flags, attachments}}`. Neither calls `handleSendMessage` nor `_handlePreSend`.
- [G] So Vencord's listeners don't see these messages at all, and Vinny covering them goes further than Vencord. (The composer's lazy chunk wasn't obtained, so whether its components reach the hooks another way is not read.)

## A new thread

From the channel's thread button and "Create Thread" on a message: the same view and the same function [V]. `self[0]` = 1 with the message's id at `+0x8` when started from a message.

**Submit: `+0x20c22d4 .. +0x20c2ec4`** (nav/threads.rs:560-653), `(self, &mut Option<String> text, &mut Option<Vec<u64>> stickers, cx)`. No window argument. UI thread, no Discord lock held by it.

Callers [V]:
| caller | what | text | stickers |
|---|---|---|---|
| `+0x20a5f0c`, `+0x20b92c0` | Enter in the box (asks `+0x9262588` first) | None | None |
| `+0x215c1f4`, `+0x2168fa8` | the Create button | None | None |
| `+0x20a4c78` | a GIF picked | Some(link) | None |
| `+0x20c3514` | a sticker picked, sent at once | Some("") | Some([id]) |

In order [V]:
1. `self+0x84c` set (one is being created): frees both arguments, returns.
2. The parent channel is `self+0x810`; the client `&Arc<Client>` comes from `+0x9567018(self+0x368)`.
3. Text: the argument as it is, or (None) the starter box, entity `self+0x7a0/+0x7a4`, its text at `+0x38` ptr, `+0x40` len, trimmed.
4. Stickers: the argument, or (None) those waiting above the box, `+0x60df2a4(&client, channel, 2)`.
5. The title is its own field (`self+0x780/+0x784`); a missing title or an empty message shows Discord's error and returns.
6. `+0xbb40220(x8; &client, channel, ptr, len)` turns `:name:` into `<:name:id>` and checks the length. Too long: Discord's notice, and it returns with nothing created. Only this function calls it.
7. Busy byte = 1, then the task that creates the thread (`+0x20ab394`), and after its answer `+0x20ea210` sends the first message with `+0xbdb68b8` and takes the stickers off (`+0x60df314`).

So the last safe point for the text is the entry of the submit: nothing has been read, taken or created.

## A new forum or media post

**Submit: `+0x60f6378 .. +0x60f6958`** `(self, cx)`, one caller (`+0x610dff4`, the form's event dispatcher). UI thread. [G] The media channel uses the same form (flags read through `+0x60f5984`).

- `self+0x520` the forum's id, `+0x585` busy, body text `String` at `+0x2f8` (cap, ptr `+0x300`, len `+0x308`), title elsewhere (`+0x528/+0x52c`, `+0x530`), tags `+0x2e0` [V].
- Order [V]: validation (`+0x60f2680`); permission check (`+0x60f6958`); length of the trimmed body (`+0xbdb5b54`), too long shows Discord's notice (form event 0x11) and returns with nothing created; saves the draft (`+0x60f6cdc`); clones the body; stickers `+0x60df2a4(.., 2)`; busy = 1; spawns the task `+0x60e6f20`.
- The task trims the body, turns `:name:` into emoji and checks the length again (`+0xb4740a8`), takes `@silent` off, uploads, and makes one request holding title, tags and message. A refusal there also comes before the request.
- Its end (`+0x60f6e38`): made = the form is reset (`+0x60f62e0`, which also takes the sticker off), failed = the form stays, with Discord's error [V].
- Waiting files: a post's are the forum channel's kind 0 (`+0xb8dafac`), a thread's are kind 2 (`+0xb8db168(.., 2)`). Waiting stickers are kind 2 in both [V].

Other senders [V]: `+0xbdb68b8` (a created thread's first message) has one caller, the thread view's. The post request builder `+0x60e89f8` has two: the form's task and the game invite post (`+0x60e92e8`), which Vinny leaves alone. A media channel has no second form that submits, so it uses this one [G: seen on screen would prove it]. Creating a thread by slash command wasn't looked for.

## The hooks: `crates/loader/src/thread_send.rs`

A module of its own: other arguments, other views and other functions than the chat box. `send_hook.rs` only shares its `plan` and `length`.

**Thread.** Nothing on: one atomic load, then Discord's submit. Otherwise it reads the text and the sticker as the submit would, puts the text through Discord's own `:name:` conversion (`+0xbb40220`), and asks the plugins, with the **parent** as the channel.
- Changed: the new String goes in the text argument, as the GIF picker does it. The box isn't touched. Discord's own length check follows, before anything is created.
- Sticker as a link: an empty list in the sticker argument.
- Stopped: the arguments are freed and the submit isn't called.

**Post.** Discord's own checks come first (`+0x60f69cc`, then `+0x60f2680` with the bits the submit tests, 0x1_0100_0100), so a post without a title isn't asked about. The new String stands at `self+0x2f8` only while the submit runs; then the typed one goes back, and the draft is saved again (the submit had saved the new text). A sticker sent as a link is taken off for the submit and put back right after: Discord takes it off when the post is made, and keeps it if that fails.

**Animated sticker as a GIF, both.** Built as Discord's pasted image is (`+0x3c88b8c`: the file from `+0xc5366e8`, `"clipboard"` at `+0x390`, an Arc of the bytes at `+0x3c0`) and given to the view's own add (`+0x20c14a4`, `+0x60f22f4`). If the number of waiting files didn't grow, nothing is created. The GIF is started by the first try, not when the sticker is picked, so that first try creates nothing and says so in the log only.

### Differences from the chat box
- "Send Anyway?" (no Embed Links) can't send from here: `question.rs` can only run the chat pane's submit. About text alone the message **goes out as typed**. With a sticker **nothing is created**, and a dialog with only OK says why: Discord would make the thread first and then refuse the sticker, leaving a thread without its message.
- The dialog needs the window, and neither submit is given one: Vinny shows it only while one Discord window has been drawn. Otherwise the log says so.
- Discord converts `:name:` again after the plugins. A TextReplace rule that makes `:smile:` gives an emoji here, and plain text in the chat box.
- A missing thread title is Discord's to refuse after the plugins were asked, so a sticker dialog can come before it, and a GIF can be left among the files.
- A sticker sent at once from the thread's picker isn't put back when nothing is created: it has to be picked again.
- FakeNitro's Drive links (`drive_upload.rs`) aren't added to a first message.

### Guards
Every called function, both submits and 19 more ranges are hashed; one that differs leaves both hooks off, with a line in the log. The list is `CALLED` and `MEANING` in the module, and the ignored test `this_is_the_discord_it_is_for` checks them and the field offsets against the frozen build.

### Finding it again
- Thread submit: `--lines` for `nav/threads.rs:560`. It is the function that tests one byte of the view, then frees its second and third arguments. Its one call with (client, channel, ptr, len) before the busy byte is set is the text conversion (premium.rs:315).
- Post submit: `post_form_view.rs:1604` and `:1607`. The body's offset is what it clones after the length check; the missing bits are its one 64-bit `tst`.
- Waiting stickers: the calls with kind 2 in both. File adds: `chat/uploads/staging.rs:31` for the thread, the caller of `+0x60ba49c` in the form for the post.

## Proof so far
Read in the code, unit tests with stand-ins, and the frozen build's hashes. **Nothing was run in Discord.**

### On screen (a test server)
1. ClearURLs and TextReplace on. Thread button, title with a tracking link, first message with one and a TextReplace word: the message is changed, the title isn't. Log: `thread send: plugins changed the thread's first message`.
2. The same from "Create Thread" on a message, with a file, and with an allowed sticker.
3. A forum post and a media post with title, tags and a file; then open a new post in the same forum: the box is empty.
4. TextReplace making more than 2000 characters (4000 with Nitro): Discord's notice, nothing created, the typed text still there. Both views.
5. FakeNitro: an emoji you can't use becomes a link; a sticker you can't use becomes a link, in both views; an animated one: the first try creates nothing, the second sends a GIF.
6. No Embed Links: an emoji goes as typed; a sticker shows the dialog and creates nothing.
7. All sending plugins off: a thread and a post as typed, no `thread send` line.

### lldb (main session, only if something above fails)
- `+0x20c22d4`, create a thread: x0+0x810 = the parent's id, x1 and x2 point at -1 on Enter.
- `+0x60f6378`, post in a media channel: it stops here = the same form. x0+0x520 = the channel's id.
- `+0x60e6f20`: the first poll's thread (libdiscord's, not main) [G].
- `+0x60f6cdc`, post with a changed body: it stops twice, and x0+0x300/+0x308 is the typed text the second time.
