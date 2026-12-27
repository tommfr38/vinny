# Message Plugins

Eight Vencord plugins around chat messages, built 2026-12-25 for Discord stable 2.0.102170. **Status: built, tests pass, installed. Seven of the eight were seen working on screen the same evening;** NoBlockedMessages hiding a message was seen by the owner (said 2026-12-27). They are off for the owner.

Five agents built them, each in its own copy of the repo; the main session merged them.

| Part | Plugins | Note |
|---|---|---|
| Sending | SilentMessageToggle, NoReplyMention | [[Message Plugins - Sending]] |
| Hover toolbar | QuickMention, MoreQuickReactions | [[Message Plugins - Hover Toolbar]] |
| Embeds | UnsuppressEmbeds | [[Message Plugins - Embeds]] |
| Blocked | NoBlockedMessages | [[Message Plugins - Blocked]] |
| Files and GIFs | AnonymiseFileNames, GifPaste | [[Message Plugins - Files and GIFs]] |

## Not seen
> Not seen by Claude. Seen by the owner (said 2026-12-27). The forum bar without a button and the original file name are limits, and stay.

- NoBlockedMessages hiding a message, and its two options: nobody is blocked, and blocking is the owner's to do.
- QuickMention in a thread: the test server has none left.
- SilentMessageToggle with two windows open.
- UnsuppressEmbeds on someone else's message, and Discord's own X on an embed while the plugin is on.
- AnonymiseFileNames on a new forum post: the second attachment bar (`+0x3aff458`) has no button.
- The original file name may still reach Discord's servers, because the upload starts when a file is added.

## Seen on screen (2026-12-25)
- **AnonymiseFileNames:** the button comes first on the file. Random gives `b6b7rk6.tar.gz`, consistent `image.tar.gz`, timestamp the time in ms; with the button off the name stays.
- **SilentMessageToggle:** text with a file, a GIF and a sticker into an empty box all get Discord's silent mark. The bell turns off after a send and on a channel change.
- **NoReplyMention:** in a server the bar starts at "@ OFF" from the menu, the toolbar and a double click, and still switches; "@ ON" with the plugin off. Discord shows no "@" switch in DMs and groups.
- **UnsuppressEmbeds:** suppress and unsuppress on an own GIF; its silent flag stayed.
- **QuickMention:** own message and someone else's, at the caret; not on a deleted message.
- **MoreQuickReactions:** 0, 5, 10 and 42 while the chat is open, three when off; the fifth emoji reacts as itself. 42 don't fit: the bar runs over the left edge of the chat.
- **GifPaste:** the link goes into the box, unsent; with it off a GIF sends at once.
