# Vinny

> [!warning] DONT CUT CORNERS!!!
> CUTTING CORNERS LEAD TO MORE WORK LATER. Do the real fix, not the shortcut that "works for now".
>
> **Working solo:** when the owner says "work solo/alone", ask for full system control (full-screen computer use) right away, since they will be away and can't accept or decline prompts, then do the full testing yourself on screen.
> **Research:** use the internet: GitHub (gpui/Zed source, Vencord's plugins), docs, and any Phoenix reference source the owner gives you, before grinding alone in lldb. Don't stop to ask about in-scope steps.

**Read first → [[Master Prompt]]**: how to work on Vinny (the owner's rules, agents, finishing).
**Latest session → [[Log/2026-12-25]]** · the port to Discord 2.0.102170 ([[Research/Port 2.0.102170]]), six right-click menu plugins ([[Research/Menu Plugins]]), eight message plugins ([[Research/Message Plugins]]), eight name plugins ([[Research/Name Plugins]]), and a temporary build switcher that asks which Discord to open ([[Code]]). Before that: [[Log/2026-12-24]] · ReviewDB: reviews on profiles, written, voted on and managed in Discord ([[Research/ReviewDB]]); the real login was tested by the owner (said 2026-12-25). Before that the parts of the ten small plugins that weren't seen before were tested, which found and fixed a crash when idle in a server's voice channel (`439bca3`; commit `7924f2b` has it). Before that the same day, ten small Vencord plugins at once ([[Research/Easy Ports]]). The same day, PinDMs: DMs pinned in categories of your own ([[Research/Pin DMs]]). The same day, ShowHiddenChannels: channels you can't view, nameless, with a locked page ([[Research/Show Hidden Channels]]). The same day, BetterFolders: open server folders in a second server list ([[Research/Better Folders]]). The same day, MessageClickActions: double click to edit or reply, Backspace + click to delete ([[Research/Message Click Actions]]). Before that: [[Log/2026-12-23]] · Translate got DeepL and Kagi ([[Research/Translate DeepL and Kagi]]). Before that: [[Log/2026-12-22]] · Vinny moved to Discord **2.0.101989** ([[Research/Port 2.0.101989]]): all hooks on, each plugin tested alone, menus and attachments seen; another account's edit and delete and the Drive upload too; compact mode not tested yet. New the same day: Translate, PlainFolderIcon, ReadAllNotificationsButton, ServerListIndicators and WhoReacted (chat, forum posts and forum cards; at most 3 pictures). Before that: [[Log/2026-12-20]] · FakeNitro's "Upload and Send from Drive" for files over the limit, tested on a paid and a free account. The same day, MessageLogger's deleted media closer to Vencord: file cards in colour, the 150 ms fade, reactions gray at once, and Discord's own answer to Remove Attachment now rewritten (a second removal no longer loses the first one's gray copy). Before that: [[Log/2026-12-19]] · FakeNitro's `transformStickers`: sticker links and someone else's GIF stickers are drawn as stickers ([[Research/FakeNitro Transform]]). (Discord updated to 2.0.101989 that day; Vinny was moved to it on 2026-12-22.) Before that: [[Log/2026-12-18]] · FakeNitro's two "Hold on!" dialogs (embed links for sends and edits, attach files), as in Vencord ([[Research/FakeNitro Hold On]]). Before that, a sticker picked from an empty box goes at once, as in Vencord. FakeNitro's stickers: the sticker picker offers every sticker; one you can't send goes as a link to its picture, and an animated one as a GIF file with the text in one message (seen with only FakeNitro on, each bypass alone, and FakeNitro off). Earlier that day, FakeNitro's emoji picker: Discord's picker, edit-box picker, autocomplete and typed `:name:` offer emoji you can't use, and they go out as links; reactions stay locked (Vencord 1:1). RelationshipNotifier's server name seen by the owner. Before that: [[Log/2026-12-17]] (Discord 2.0.101652, plugins change messages before sending), [[Log/2026-12-16]]. Older: [[Claude Handoff 2026-12-13]].

A client mod for **Discord Phoenix**, Discord's new native Rust client. It plays the role Vencord plays for the old Electron client. Vinny runs natively with its own launcher and loader.

**As of 2026-12-25** · runs on vanilla Phoenix (stable 2.0.102170 since 2026-12-25) with no Sunbird. 53 of 70 registered plugins work (eight name plugins since 2026-12-25, [[Research/Name Plugins]]: AccountAge, ForceOwnerCrown, MessageLatency, PlatformIndicators, ShowMeYourName, ShowTimeoutDuration, TypingIndicator and UserMessagesPronouns; eight message plugins since 2026-12-25, [[Research/Message Plugins]]: AnonymiseFileNames, GifPaste, MoreQuickReactions, NoBlockedMessages, NoReplyMention, QuickMention, SilentMessageToggle and UnsuppressEmbeds; six right-click menu plugins since 2026-12-25, [[Research/Menu Plugins]]: CopyEmojiMarkdown, CopyUserURLs, ReplaceGoogleSearch, ReverseImageSearch, ViewIcons and ViewRaw; **ReviewDB**, ShowAllMessageButtons, DontRoundMyTimestamps, ColorSighted, NoTypingAnimation, AlwaysExpandRoles, LoadingQuotes, DisableCallIdle, NoF1, NoOnboardingDelay, NoPendingCount, **PinDMs**, **ShowHiddenChannels**, **BetterFolders** and **MessageClickActions** since 2026-12-24; Translate, **PlainFolderIcon**, **ReadAllNotificationsButton**, **ServerListIndicators** and **WhoReacted** since 2026-12-22), 18 are on: all but BetterFolders, CustomRPC, Translate, the ten small ones, the six menu plugins, the eight message plugins and the eight name plugins. Among them **SilentTyping** (with a keyboard button in the message bar), **GameActivityToggle** (controller button next to mute) and **MessageLogger** (deleted messages stay red, edits keep their old versions, clear items in the context menus). **CustomRPC** (your own Rich Presence status) works but is switched off; nothing else needs it. Five change what you send: **ClearURLs**, **TextReplace**, **Unindent**, **SendTimestamps** and **FakeNitro**. Discord's settings has a "Vinny Settings" section: Vinny, Plugins, Themes, Updater (signed releases), Backup & Restore and the Patch Helper.

```sh
"$HOME/Library/Application Support/Vinny/vinny"
```

## Start here
- [[Master Prompt]]: **read first**, every session and every agent.
- [[Handoff Plugins]]: **start here** for plugins: what works, how it reaches Discord, the functions used, what's next.
- [[Handoff Settings Pages]]: the settings pages inside Discord and how they're drawn.
- [[Handoff Themes]]: themes and the colour picker.
- [[Handoff 2026-12-12]] covers the native runtime. The [[Morning Summary 2026-12-13]] describes an earlier Sunbird build.

## Notes
- [[Research/Vencord]]: what Vencord is and how it works
- [[Research/Discord Phoenix]]: the new client and why Vencord's tricks don't carry over
- [[Research/Sunbird]]: the current Phoenix loader, taken apart on this machine
- [[Research/Sunbird API]]: the plugin API we build on
- [[Architecture]]: how Vinny works
- [[Code]]: what's in the repo
- [[Vencord Parity]]: all 168 Vencord plugins and where each one stands (69 ported, 52 of them run, 82 blocked, 17 can't exist)
- [[Roadmap]]: build order
- [[Decisions]]: open questions and choices made
- [[Risks]]: ToS, security, and breakage
- Log: [[Log/2026-12-12]] · [[Log/2026-12-13]] · [[Log/2026-12-14]] · [[Log/2026-12-15]] · [[Log/2026-12-16]] · [[Log/2026-12-17]] · [[Log/2026-12-18]] · [[Log/2026-12-19]] · [[Log/2026-12-20]] · [[Log/2026-12-22]] · [[Log/2026-12-23]] · [[Log/2026-12-24]] · [[Log/2026-12-25]]
