# Vencord parity

Every one of Vencord's 168 plugins (from github.com/Vendicated/Vencord `src/plugins`, Dec 2026) and where it stands in Vinny.

| Status | Count | Meaning |
|---|---|---|
| ⛔ N/A | 22 | can't exist on Phoenix (web/browser/DevTools/Electron), or Sunbird already provides it |
| ✅ Vinny | 17 | ported, in Vinny |
| 🔒 Blocked | 89 | needs a client hook Phoenix doesn't expose yet |
| 🟦 Sunbird | 30 | only Sunbird's catalog has it: **to port** (Vinny must not depend on Sunbird, see D11) |
| 🟨 Next | 10 | possible with today's API, queued |

"100% of Vencord" is the goal. The ⛔ rows can't exist on a native client, and the 🔒 rows wait on Sunbird/Phoenix APIs. Re-check this list whenever Sunbird's WIT grows (`wit/sunbird.wit`).

| Plugin | Status | What it does (Vencord) | Notes |
|---|---|---|---|
| accountPanelServerProfile | 🔒 Blocked | Prioritize Server Profile when left clicking your account panel | needs a hook Phoenix/Sunbird doesn't expose yet |
| addAttachments | 🔒 Blocked | Allows you to add new attachments while editing messages | needs a hook Phoenix/Sunbird doesn't expose yet |
| alwaysAnimate | 🔒 Blocked | Animates anything that can be animated | needs a hook Phoenix/Sunbird doesn't expose yet |
| alwaysExpandRoles | ✅ Vinny | Always expands the role list in profile popouts |  |
| alwaysTrust | 🔒 Blocked | Remove the untrusted domain popup when opening links | needs a hook Phoenix/Sunbird doesn't expose yet |
| anonymiseFileNames | ✅ Vinny | Whether to anonymise file names by default | (Sunbird also has it) |
| arRPC | ⛔ N/A | Client plugin for arRPC to enable RPC on Discord Web (experimental) | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| autoDndWhilePlaying | 🔒 Blocked | Status to set while playing a game | needs a hook Phoenix/Sunbird doesn't expose yet |
| betterFolders | 🔒 Blocked | Display servers from folder on dedicated sidebar | needs a hook Phoenix/Sunbird doesn't expose yet |
| betterGifAltText | 🔒 Blocked | Change GIF alt text from simply being 'GIF' to containing the gif tags / filename | needs a hook Phoenix/Sunbird doesn't expose yet |
| betterGifPicker | 🔒 Blocked | Makes the gif picker open the favourite category by default | needs a hook Phoenix/Sunbird doesn't expose yet |
| betterRoleContext | 🔒 Blocked | File format to use when viewing role icons | needs a hook Phoenix/Sunbird doesn't expose yet |
| betterRoleDot | 🔒 Blocked | Show both role dot and coloured names | needs a hook Phoenix/Sunbird doesn't expose yet |
| betterSearch | 🔒 Blocked | Allows you to use channel message search options that aren't normally available | needs a hook Phoenix/Sunbird doesn't expose yet |
| betterSessions | ✅ Vinny | Check for new sessions in the background, and display notifications when they are detected | new-session notifications (renaming sessions needs a settings-page hook) |
| betterSettings | 🔒 Blocked | Disable the crossfade animation | needs a hook Phoenix/Sunbird doesn't expose yet |
| betterUploadButton | 🔒 Blocked | Upload with a single click, open menu with right click | needs a hook Phoenix/Sunbird doesn't expose yet |
| betterYoutubeEmbeds | 🔒 Blocked | Restore videos blocked from displaying in Discord, for example by UMG | needs a hook Phoenix/Sunbird doesn't expose yet |
| biggerStreamPreview | 🟦 Sunbird | This plugin allows you to enlarge stream previews | Sunbird catalog: bigger-stream-preview |
| blurNsfw | 🟦 Sunbird | Blur Amount (in pixels) | Sunbird catalog: blur-nsfw |
| callTimer | 🟦 Sunbird | The timer format. This can be any valid moment.js format | Sunbird catalog: call-timer |
| characterCounter | 🔒 Blocked | Enable yellow/red colouring as you get closer to the character limit | needs a hook Phoenix/Sunbird doesn't expose yet |
| clearURLs | ✅ Vinny | Automatically removes tracking elements from URLs you send |  |
| clientTheme | 🔒 Blocked | Recreation of the old client theme experiment. Add a color to your Discord client theme | needs a hook Phoenix/Sunbird doesn't expose yet |
| colorSighted | 🔒 Blocked | Removes the colorblind-friendly icons from statuses, just like 2015-2017 Discord | needs a hook Phoenix/Sunbird doesn't expose yet |
| consoleJanitor | ⛔ N/A | Disables Discords loggers | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| consoleShortcuts | ⛔ N/A | Adds shorter Aliases for many things on the window. Run `shortcutList` for a list. | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| copyEmojiMarkdown | 🟨 Next | Copy the raw unicode character instead of :name: for default emojis (👽) | messages.hook-emoji-picks |
| copyFileContents | 🔒 Blocked | Adds a button to text file attachments to copy their contents | needs a hook Phoenix/Sunbird doesn't expose yet |
| copyUserURLs | ✅ Vinny | Adds a 'Copy User URL' option to the user context menu. |  |
| crashHandler | ⛔ N/A | Whether to attempt to prevent Discord crashes. | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| customCommands | 🔒 Blocked | Whether the response should only be visible to you | needs a hook Phoenix/Sunbird doesn't expose yet |
| customIdle | 🟨 Next | Minutes before Discord goes idle (0 to disable auto-idle) | gateway presence write |
| customRPC | 🔒 Blocked | Whether to show the presence | needs a hook Phoenix/Sunbird doesn't expose yet |
| dearrow | 🟦 Sunbird | Hides the Dearrow button from YouTube embeds | Sunbird catalog: dearrow |
| decor | 🔒 Blocked | Create and use your own custom avatar decorations, or pick your favorite from the presets. | needs a hook Phoenix/Sunbird doesn't expose yet |
| devCompanion | ⛔ N/A | Whether to notify when Dev Companion has automatically connected. | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| directFileDownload | ⛔ N/A | Directly download files from Discord instead of opening them in the browser | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| disableCallIdle | 🟦 Sunbird | Disables automatically getting kicked from a DM voice call after 3 minutes and being moved | Sunbird catalog: disable-call-idle |
| dontRoundMyTimestamps | 🔒 Blocked | Always rounds relative timestamps down, so 7.6y becomes 7y instead of 8y | needs a hook Phoenix/Sunbird doesn't expose yet |
| editUsers | 🔒 Blocked | Customize how users appear in your Discord client. | needs a hook Phoenix/Sunbird doesn't expose yet |
| experiments | ⛔ N/A | Enable Access to Experiments & other dev-only features in Discord! | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| expressionManager | 🔒 Blocked | Clone Emotes & Stickers. Adds context menu options to quickly clone, edit, or delete them. | needs a hook Phoenix/Sunbird doesn't expose yet |
| f8break | ⛔ N/A | Pause the client when you press F8 with DevTools (+ breakpoints) open. | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| fakeNitro | 🟦 Sunbird | Allows sending fake emojis (also bypasses missing permission to use custom emojis) | Sunbird catalog: fakeNitro |
| fakeProfileThemes | 🔒 Blocked | Default color source if both are present | needs a hook Phoenix/Sunbird doesn't expose yet |
| favEmojiFirst | 🔒 Blocked | Puts your favorite emoji first in the emoji autocomplete. | needs a hook Phoenix/Sunbird doesn't expose yet |
| fixCodeblockGap | 🔒 Blocked | Removes the gap between codeblocks and text below it | needs a hook Phoenix/Sunbird doesn't expose yet |
| fixImagesQuality | 🔒 Blocked | Also load the original image in Chat. WARNING: Read the caveats above | needs a hook Phoenix/Sunbird doesn't expose yet |
| fixSpotifyEmbeds | 🔒 Blocked | The volume % to set for spotify embeds. Anything above 10% is veeeery loud | needs a hook Phoenix/Sunbird doesn't expose yet |
| forceOwnerCrown | 🟨 Next | Force the owner crown next to usernames even if the server is large. | decoration on member list |
| friendInvites | ✅ Vinny | Create and manage friend invite links via slash commands (/create friend invite, /view fri | slash commands + discord-write.send to /users/@me/invites |
| fullSearchContext | 🔒 Blocked | Makes the message context menu in message search results have all options you'd expect | needs a hook Phoenix/Sunbird doesn't expose yet |
| gameActivityToggle | 🟦 Sunbird | Use the old icon style before Discord icon redesign | Sunbird catalog: game-activity-toggle |
| gifPaste | ✅ Vinny | Makes picking a gif in the gif picker insert a link into the chatbox instead of instantly  |  |
| gifProviderSwitcher | 🟦 Sunbird | The provider to use. You can also change this directly in the GIF picker | Sunbird catalog: gif-provider-switcher |
| greetStickerPicker | 🔒 Blocked | Choose the greet mode | needs a hook Phoenix/Sunbird doesn't expose yet |
| hideAttachments | 🔒 Blocked | Hide attachments and embeds for individual messages via hover button | needs a hook Phoenix/Sunbird doesn't expose yet |
| ignoreActivities | 🔒 Blocked | Change the mode of the filter list | needs a hook Phoenix/Sunbird doesn't expose yet |
| iLoveSpam | 🔒 Blocked | Do not hide messages from 'likely spammers' | needs a hook Phoenix/Sunbird doesn't expose yet |
| imageFilename | 🔒 Blocked | Show the full URL of the image instead of just the file name. Always enabled for GIFs beca | needs a hook Phoenix/Sunbird doesn't expose yet |
| imageLink | 🔒 Blocked | Never hide image links in messages, even if it's the only content | needs a hook Phoenix/Sunbird doesn't expose yet |
| imageZoom | 🔒 Blocked | Whether to save zoom and lens size values | needs a hook Phoenix/Sunbird doesn't expose yet |
| implicitRelationships | 🔒 Blocked | Whether to sort implicit relationships by their affinity to you. | needs a hook Phoenix/Sunbird doesn't expose yet |
| ircColors | 🔒 Blocked | Lightness, in %. Change if the colors are too light or too dark | needs a hook Phoenix/Sunbird doesn't expose yet |
| jumpToTop | 🔒 Blocked | Adds a button to jump to the first message in a channel | needs a hook Phoenix/Sunbird doesn't expose yet |
| keepCurrentChannel | 🔒 Blocked | Attempt to navigate to the channel you were in before switching accounts or loading Discor | needs a hook Phoenix/Sunbird doesn't expose yet |
| loadingQuotes | 🔒 Blocked | Should this plugin also apply during events with special event themed quotes? (e.g. Hallow | needs a hook Phoenix/Sunbird doesn't expose yet |
| memberCount | 🟦 Sunbird | Show member count on the server tooltip | Sunbird catalog: member-count |
| mentionAvatars | 🔒 Blocked | Whether the the @ symbol should be displayed on user mentions | needs a hook Phoenix/Sunbird doesn't expose yet |
| messageClickActions | ✅ Vinny | Enable delete on click while holding backspace | ui.add-double-tap-with-modifier + ui-handler.double-tapped (reply/edit) |
| messageLatency | 🟦 Sunbird | Displays an indicator for messages that took ≥n seconds to send | Sunbird catalog: message-latency |
| messageLinkEmbeds | 🔒 Blocked | Background color for messages in rich embeds | needs a hook Phoenix/Sunbird doesn't expose yet |
| messageLogger | 🟦 Sunbird | The style of deleted messages | Sunbird catalog: message-logger |
| moreQuickReactions | 🟦 Sunbird | Number of reactions (0-42) | Sunbird catalog: more-quick-reactions |
| musicRichPresence | 🔒 Blocked | The scrobbler backend to use. | needs a hook Phoenix/Sunbird doesn't expose yet |
| mutedServersActivityBadge | 🔒 Blocked | Keeps the servers activity badge visible even when server is muted. | needs a hook Phoenix/Sunbird doesn't expose yet |
| mutualGroupDMs | 🟨 Next | Shows mutual group dms in profiles | ui.add-profile-tab + stores |
| newGuildSettings | 🟦 Sunbird | Mute Guild automatically | Sunbird catalog: new-guild-settings |
| noBlockedMessages | 🟦 Sunbird | Completely ignores incoming messages from blocked and ignored (if enabled) users | Sunbird catalog: no-blocked-messages |
| noDeepLinks | ⛔ N/A | Disables Discord's stupid deep linking feature which tries to force you to use their Deskt | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| noDevtoolsWarning | ⛔ N/A | Disables the 'HOLD UP' banner in the console. As a side effect, also prevents Discord from | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| noF1 | ✅ Vinny | Disables F1 help bind. |  |
| noMaskedUrlPaste | 🔒 Blocked | Pasting a link while having text selected will not paste as masked URL | needs a hook Phoenix/Sunbird doesn't expose yet |
| noMiddleClickPaste | ⛔ N/A | Disable Linux middle-click paste - Linux only | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| noMosaic | 🔒 Blocked | Play videos without carousel modal | needs a hook Phoenix/Sunbird doesn't expose yet |
| noOnboardingDelay | 🔒 Blocked | Skips the slow and annoying onboarding delay | needs a hook Phoenix/Sunbird doesn't expose yet |
| noPendingCount | 🟦 Sunbird | Hide incoming friend requests count | Sunbird catalog: no-pending-count |
| noProfileThemes | 🟦 Sunbird | Completely removes Nitro profile themes from everyone but yourself | Sunbird catalog: no-profile-themes |
| noReplyMention | ✅ Vinny | Behaviour |  |
| noServerEmojis | 🔒 Blocked | The types of emojis to show in the autocomplete menu. | needs a hook Phoenix/Sunbird doesn't expose yet |
| noSystemBadge | ⛔ N/A | Disables the taskbar and system tray unread count badge. | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| notificationVolume | 🟦 Sunbird | Notification volume | Sunbird catalog: notification-volume |
| noTypingAnimation | 🔒 Blocked | Disables the CPU-intensive typing dots animation | needs a hook Phoenix/Sunbird doesn't expose yet |
| noUnblockToJump | 🔒 Blocked | Allows you to jump to messages of blocked or ignored users and likely spammers without unb | needs a hook Phoenix/Sunbird doesn't expose yet |
| oneko | 🔒 Blocked | cat follow mouse (real) | needs a hook Phoenix/Sunbird doesn't expose yet |
| onePingPerDM | 🔒 Blocked | Select the type of DM for the plugin to affect | needs a hook Phoenix/Sunbird doesn't expose yet |
| openInApp | 🔒 Blocked | Open Spotify links in the Spotify app | needs a hook Phoenix/Sunbird doesn't expose yet |
| overrideForumDefaults | 🔒 Blocked | Which layout to use as default | needs a hook Phoenix/Sunbird doesn't expose yet |
| pauseInvitesForever | 🔒 Blocked | Brings back the option to pause invites indefinitely that stupit Discord removed. | needs a hook Phoenix/Sunbird doesn't expose yet |
| permissionFreeWill | 🔒 Blocked | Disables the client-side restrictions for channel permission management. | needs a hook Phoenix/Sunbird doesn't expose yet |
| permissionsViewer | 🟦 Sunbird | The sort method used for defining which role grants an user a certain permission | Sunbird catalog: permissions-viewer |
| petpet | 🟨 Next | Adds a /petpet slash command to create headpet gifs from any image | command; GIF encoding in Rust is fine, but sending an upload is unconfirmed |
| pictureInPicture | 🔒 Blocked | Whether to make the PiP video loop or not | needs a hook Phoenix/Sunbird doesn't expose yet |
| pinDms | 🔒 Blocked | Which order should pinned DMs be displayed in? | needs a hook Phoenix/Sunbird doesn't expose yet |
| plainFolderIcon | 🔒 Blocked | Dont show the small guild icons in folders | needs a hook Phoenix/Sunbird doesn't expose yet |
| platformIndicators | 🟦 Sunbird | In the member list | Sunbird catalog: platform-indicators |
| previewMessage | 🔒 Blocked | Lets you preview your message before sending it. | needs a hook Phoenix/Sunbird doesn't expose yet |
| quickMention | ✅ Vinny | Adds a quick mention button to the message actions bar |  |
| quickReply | 🔒 Blocked | Ping reply by default | needs a hook Phoenix/Sunbird doesn't expose yet |
| reactErrorDecoder | ⛔ N/A |  | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| readAllNotificationsButton | 🟨 Next | Read all server notifications with a single button click! | command or user-panel button + ack endpoint |
| relationshipNotifier | 🟦 Sunbird | Notifies you when a friend, group chat, or server removes you. | Sunbird catalog: relationship-notifier |
| replaceGoogleSearch | 🟨 Next | Name of the custom search engine | message action + open-url |
| replyTimestamp | 🔒 Blocked | Shows a timestamp on replied-message previews | needs a hook Phoenix/Sunbird doesn't expose yet |
| revealAllSpoilers | 🔒 Blocked | Reveal all spoilers in a message by Ctrl-clicking a spoiler, or in the chat with Ctrl+Shif | needs a hook Phoenix/Sunbird doesn't expose yet |
| reverseImageSearch | 🟦 Sunbird | Adds ImageSearch to image context menus | Sunbird catalog: reverse-image-search |
| reviewDB | 🔒 Blocked | Review other users (Adds a new settings to profiles) | needs a hook Phoenix/Sunbird doesn't expose yet |
| roleColorEverywhere | 🔒 Blocked | Show role colors in chat mentions (including in the message box) | needs a hook Phoenix/Sunbird doesn't expose yet |
| secretRingTone | 🔒 Blocked | Only play the Snow Halation Theme | needs a hook Phoenix/Sunbird doesn't expose yet |
| sendTimestamps | 🟦 Sunbird | Replace timestamps in message contents | Sunbird catalog: send-timestamps |
| serverInfo | ✅ Vinny | Allows you to view info about a server | slash command + discord.get guild → reply |
| serverListIndicators | 🟦 Sunbird | Mode | Sunbird catalog: server-list-indicators |
| shikiCodeblocks | ⛔ N/A | Brings vscode-style codeblocks into Discord, powered by Shiki | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| showAllMessageButtons | 🔒 Blocked | Always show all message buttons no matter if you are holding the shift key or not. | needs a hook Phoenix/Sunbird doesn't expose yet |
| showConnections | 🟨 Next | Icon size (px) | ui.add-profile-section + profile fetch |
| showHiddenChannels | 🔒 Blocked | Which hidden channels to show. Other hidden channels only show their name and topic if Dis | needs a hook Phoenix/Sunbird doesn't expose yet |
| showHiddenThings | 🔒 Blocked | Displays various hidden & moderator-only things regardless of permissions. | needs a hook Phoenix/Sunbird doesn't expose yet |
| showMeYourName | 🟦 Sunbird | How to display usernames and nicks | Sunbird catalog: show-me-your-name |
| showTimeoutDuration | 🟦 Sunbird | How to display the timeout duration | Sunbird catalog: show-timeout-duration |
| silentMessageToggle | 🟦 Sunbird | Whether to persist the state of the silent message toggle when changing channels | Sunbird catalog: silent-message-toggle |
| silentTyping | ✅ Vinny | Show an icon for toggling the plugin |  |
| sortFriendRequests | 🔒 Blocked | Show dates on friend requests | needs a hook Phoenix/Sunbird doesn't expose yet |
| spotifyControls | 🔒 Blocked | Show controls on hover | needs a hook Phoenix/Sunbird doesn't expose yet |
| spotifyCrack | 🔒 Blocked | Disable Spotify auto-pause | needs a hook Phoenix/Sunbird doesn't expose yet |
| spotifyShareCommands | 🟨 Next | Share your current Spotify track, album or artist via slash command (/track, /album, /arti | needs Spotify state from the client |
| startupTimings | ⛔ N/A | Adds Startup Timings to the Settings menu | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| stickerPaste | 🔒 Blocked | Makes picking a sticker in the sticker picker insert it into the chatbox instead of instan | needs a hook Phoenix/Sunbird doesn't expose yet |
| streamerModeOnStream | 🔒 Blocked | Automatically enables streamer mode when you start streaming in Discord | needs a hook Phoenix/Sunbird doesn't expose yet |
| superReactionTweaks | 🔒 Blocked | Reaction picker will default to Super Reactions | needs a hook Phoenix/Sunbird doesn't expose yet |
| textReplace | ✅ Vinny | Rules for replacing text using string matching. |  |
| themeAttributes | ⛔ N/A | Adds data attributes to various elements for theming purposes | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| translate | 🟦 Sunbird | Translate messages with Google Translate, DeepL or Kagi. | Sunbird catalog: translate |
| typingIndicator | 🟦 Sunbird | Whether to show the typing indicator for the currently selected channel | Sunbird catalog: typing-indicator |
| typingTweaks | 🔒 Blocked | Show avatars in the typing indicator | needs a hook Phoenix/Sunbird doesn't expose yet |
| unindent | ✅ Vinny | Trims leading indentation from codeblocks |  |
| unlockedAvatarZoom | 🔒 Blocked | Zoom multiplier | needs a hook Phoenix/Sunbird doesn't expose yet |
| unsuppressEmbeds | 🟦 Sunbird | Allows you to unsuppress embeds in messages | Sunbird catalog: unsuppress-embeds |
| userMessagesPronouns | 🟨 Next | Adds pronouns to chat user messages | author-name decoration + profile fetch via host.defer/lifecycle.deferred |
| userVoiceShow | 🔒 Blocked | Show a user's Voice Channel indicator in their profile next to the name | needs a hook Phoenix/Sunbird doesn't expose yet |
| usrbg | 🔒 Blocked | Banner to use if both Nitro and USRBG banners are present | needs a hook Phoenix/Sunbird doesn't expose yet |
| validReply | 🔒 Blocked |  | needs a hook Phoenix/Sunbird doesn't expose yet |
| validUser | 🟦 Sunbird | Active Developer | Sunbird catalog: valid-user |
| vcDoubleClick | 🔒 Blocked | Join voice chats via double click instead of single click | needs a hook Phoenix/Sunbird doesn't expose yet |
| vcNarrator | 🔒 Blocked | Announces when users join, leave, or move voice channels via narrator | needs a hook Phoenix/Sunbird doesn't expose yet |
| vencordToolbox | ⛔ N/A | Show the plugins menu in the toolbox | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| viewIcons | ✅ Vinny | Choose the image format to use for non-animated images. Animated images will always use .w |  |
| viewRaw | ✅ Vinny | Change the button to view the raw content/data of any message. |  |
| voiceDownload | 🔒 Blocked | Adds a download to voice messages. (Opens a new browser tab) | needs a hook Phoenix/Sunbird doesn't expose yet |
| voiceMessages | 🔒 Blocked | Allows you to send voice messages like on mobile. To do so, right click the upload button  | needs a hook Phoenix/Sunbird doesn't expose yet |
| volumeBooster | 🔒 Blocked | Volume Multiplier | needs a hook Phoenix/Sunbird doesn't expose yet |
| webContextMenus | ⛔ N/A | Add back the Discord context menus for images, links and the chat input bar | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| webKeybinds | ⛔ N/A | Show the back/forward navigation buttons in the title bar. | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| webPWA | ⛔ N/A | Imagine a place... | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| webScreenShare | ⛔ N/A | Content Hint | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| webScreenShareFixes | ⛔ N/A | MAY CAUSE ISSUES! Enable the AV1 codec, preferred over H264 when your device can encode it | web/browser/DevTools/React/Electron-specific, or Sunbird covers it (staff unlock, devtools) |
| whoReacted | 🔒 Blocked | While this is enabled, clicking a reacting user's avatar will open their profile instead o | needs a hook Phoenix/Sunbird doesn't expose yet |
| xsOverlay | 🔒 Blocked | Websocket port | needs a hook Phoenix/Sunbird doesn't expose yet |
