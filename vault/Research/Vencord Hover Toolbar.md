# Vencord Hover Toolbar (MessageLogger)

Spec for Vinny to copy 1:1. Source: Vendicated/Vencord `main` (tree sha a27255465f7c, fetched 2026-12-16). Copies in `/private/tmp/claude-501/s/792231229464/scratchpad/vencord/`. Line numbers are from those copies. [V] = read in source, [G] = guess.

Files: `index.tsx` = `src/plugins/messageLogger/index.tsx`; `messageLogger.css`; `MessagePopover.tsx` = `src/api/MessagePopover.tsx`; `messagePopover.ts` = `src/plugins/_api/messagePopover.ts`; `Icons.tsx` = `src/components/Icons.tsx`; `PluginManager.ts` = `src/api/PluginManager.ts`.

## 1. messagePopoverButton (index.tsx 278-297)
- Registered via the plugin field `messagePopoverButton: { icon: HistoryIcon, render }` [V index.tsx:278-279]. `PluginManager.ts:261` calls `addMessagePopoverButton(name, render, icon)` on plugin start, and `:322` removes it on stop. The `icon` field is only for the Settings UI; the render result carries the real icon [V MessagePopover.tsx:44-49].
- render(message): re-reads `MessageStore.getMessage(channel_id, id)`; returns `null` (no button) if the message is gone or `!doesMessageHaveHistory(current)` [V 281-284].
- `doesMessageHaveHistory` = `message.deleted || !!message.editHistory?.length || message.attachments?.some(a => a.deleted)` [V ~176-181]. So the button shows on: kept-deleted messages, messages with at least one logged edit, messages with a deleted attachment. Not on any other message.
- Returned item: `{ label: "Clear history", icon: HistoryIcon, onClick }` [V 286-295]. No `dangerous`, no `separator`, no `tooltipText`, no `iconProps`.
- onClick: re-fetch latest message, return if missing, call `clearMessageHistory(latest)` [V 290-293].
- `clearMessageHistory` [V 156-171]:
  - deleted: `FluxDispatcher.dispatch({type:"MESSAGE_DELETE", channelId: msg.channel_id, id: msg.id, mlDeleted: true})`. The `mlDeleted` flag makes the patched store really remove it (message vanishes from UI and MessageStore).
  - not deleted (edited / has deleted attachments): `updateMessage(channel_id, id, { editHistory: [], attachments: msg.attachments.filter(a => !a.deleted) })`. The message stays; edit copies and deleted attachments go away.
- Same function backs the context-menu item "Clear Message History" (danger colour, HistoryIcon) [V 213-226], and the channel menu "Clear Message Log" [V 233-247].

## 2. Vencord MessagePopover API
- Plugin `MessagePopoverAPI` patches Discord's bar component (find `#{intl::MESSAGE_UTILITIES_A11Y_LABEL}),children`) [V messagePopover.ts:28-33]. Replacement output: `...]}):null,Vencord.Api.MessagePopover._buildPopoverElements(ButtonComponent,message),showReactButton?ReactButton:null,`.
- Position [V]: Vencord's buttons are inserted AFTER Discord's main action group (the group ending at the `togglePopout` "more"/options element is closed by `]}):null,`) and BEFORE the React/add-reaction button (`showReactButton ? ReactButton : null`). The regex captures the React button element and the `togglePopout` context and re-emits the React button after Vencord's. [G on exact Discord order: Phoenix-web bar is react / edit / reply / forward / thread / more, so Vencord's buttons end up between the first group and the add-reaction button; verify on web Discord DOM if the integrator needs the pixel order.]
- Order among plugins: `MessagePopoverButtonMap` is a `Map`, iterated in insertion order [V MessagePopover.tsx:51,82]. Insertion = plugin start order (`startAllPlugins` loops `Plugins` by name, dependencies first) [V PluginManager.ts:120-130,153]. Practical: first started = leftmost. Per-button enable toggle `uiElements.messagePopoverButtons[key].enabled !== false` [V MessagePopover.tsx:80,83]. Each is wrapped in an ErrorBoundary (noop) [V :85].
- Button component: Vencord does not draw it. It passes Discord's own button `Component` (the `ButtonComponent` capture) and spreads the item as props: `<Component {...item}/>` [V :74-77]. So label, tooltip, hover style, size and aria are Discord's. The item type [V :26-39]: `key, label, icon, ariaLabel?, buttonClassName?, dangerous?, disabled?, iconProps?, onTooltipShow?, onTooltipHide?, separator?, tooltipText?` plus HTML div props (onClick).
- Label: `label` is the tooltip text and (by Discord's component) the aria-label; `tooltipText` is an optional override element [V type; G on Discord internals]. The CSS selector `[aria-label="Clear history"]` [V messageLogger.css:1] proves the rendered button gets `aria-label` = the label.
- Icon size: Vencord's `Icon` wrapper defaults `width=24 height=24` and class `vc-icon`, `role="img"` [V Icons.tsx:31-43]. Discord's bar component may pass `iconProps`/size or resize through its own CSS [G]; Vencord's MessageLogger passes none.
- Separator: none added by Vencord. Only per-item `separator?: boolean` exists as an opt-in prop, which MessageLogger does not set [V]. Discord renders its own separator element (`[class*="separator"]` inside `buttonsInner`), which the CSS hides on deleted messages.

## 3. HistoryIcon (Icons.tsx:744-775)
- `viewBox="0 0 24 24"`, `fill="none"`, default 24x24, all three paths stroke `currentColor`, `strokeWidth 2.5`, round caps and joins, `style fill:none` [V].
- Path 1 (arc, almost full circle opening at left): `M5.63606 18.3639C9.15077 21.8786 14.8493 21.8786 18.364 18.3639C21.8787 14.8492 21.8787 9.1507 18.364 5.63598C14.8493 2.12126 9.15077 2.12126 5.63606 5.63598C3.87757 7.39447 2.99889 9.6996 3.00002 12.0044L3 13.9999`
- Path 2 (arrowhead pointing down at left): `M1 11.9999L3 13.9999L5 11.9999`
- Path 3 (clock hands): `M11 7.99994L11 12.9999L16 12.9999`
- It is a "counter-clockwise history" icon: circle with a down-pointing arrowhead on the left (the "restore"/history glyph) and clock hands. Compare with Phoenix's icon set by shape: if Phoenix has a "history"/"clock-rewind" glyph, use that; otherwise draw these three strokes.

## 4. CSS (messageLogger.css:1-4)
```
.messagelogger-deleted [class*="buttonsInner"] [role="button"]:not([aria-label="Clear history"]),
.messagelogger-deleted [class*="buttonsInner"] [class*="separator"] { display: none; }
```
- Hidden on a `.messagelogger-deleted` message: every `role="button"` inside the hover bar's `buttonsInner` container (react, edit, reply, forward, thread, more/options, etc.) EXCEPT the one with `aria-label="Clear history"`, plus every separator in the bar [V].
- Stays: only the "Clear history" button. So a deleted message's hover bar = one button (HistoryIcon, tooltip "Clear history"), no separators.
- Not hidden: anything not `role="button"` inside `buttonsInner` and not separator-classed [V by selector]. [G: Discord's bar chrome (the rounded container) still draws around the single button.]
- Class source: Discord's message `<li>` gets `messagelogger-deleted ` prefixed when `message.deleted` (patch `Message must not be a thread starter message`, index.tsx:578-581) [V]. The deleteStyle setting (text or overlay) only swaps two managed colour sheets (index.tsx:36-37,126-131). The toolbar rule lives in messageLogger.css, a plain `import "./messageLogger.css"` (index.tsx:19), so it is not tied to the deleteStyle setting; it applies whenever the class is present. Vinny must apply it with every deleteStyle value and the toggle off [V]. (Vencord's plain css import is bundled with the plugin; in Vinny it must still vanish when the plugin is off, D25.)
- Toggle Deleted Highlight: menu item shown only for deleted messages whose DOM element `chat-messages-<channel>-<id>` exists; action `domElement.classList.toggle("messagelogger-deleted")` [V 198-210]. Removing the class means the toolbar rule no longer matches, so Discord's buttons come back (and the red colours and grayscale go). Toggling again hides them again. It is a pure DOM class toggle, lost when React re-renders the row and re-adds the class [G on re-render; the class is rendered from `message.deleted`, so it returns]. Discord's own buttons that return (Edit, Reply, Delete) are not otherwise blocked by Vencord [V, see 5].

## 5. Edit last message (index.tsx 516-519)
```
find: '"MessageStore"'   // same patch group as MESSAGE_DELETE
match: /(?<=getLastEditableMessage\(\i\)\{.{0,200}\.find\((\i)=>)/
replace: "!$1.deleted &&"
```
- Comment: "fix up key (edit last message) attempting to edit a deleted message" [V 515].
- Effect: Discord's `getLastEditableMessage(channelId)` is `messages.findLast/find(m => <own, editable conditions>)`. The patch prepends `!m.deleted &&` to the find predicate, so kept-deleted messages are never candidates [V]. Up arrow in an empty composer therefore edits the next older own message that is still editable (not deleted, own, normal type, etc). If every own message is a kept delete, nothing is edited [G, follows from find returning undefined].
- Edited messages and messages with history are still editable; only `deleted` is excluded.
- Same idea elsewhere: `getReactionTarget(channelId)` returns `msgs.findLast(msg => !msg.deleted)` so reacting shortcuts skip deleted messages [V index.tsx:496-500, issue #4063].
- Other things stopping edits on a deleted message:
  - Hover bar: Edit button hidden by the CSS above [V].
  - Context menu: `buttonsToRemove` = edit, reply, forward, thread, pin, delete, mark-unread, apps, bookmark, reminder [V 135-146]. For deleted messages each id found via `findGroupChildrenByChildId` is spliced out of its group [V 188-194]. Menu keeps copy-ish entries, then adds Toggle Deleted Highlight + Clear Message History (menu applies only if `doesMessageHaveHistory`).
  - Message context base menu patch (`.MESSAGE,commandTargetId:`): `children:arguments[0].message.deleted?[]:$1` removes the first section (the quick-reaction/emoji row) for deleted messages [V 626-630].
  - Attachments of deleted messages cannot be removed (`canRemoveItem && !item.originalItem.deleted`) [V ~563-568].
  - No patch removes the Edit hover button other than the CSS; no patch blocks `onBeforeMessageEdit` [V by absence].

## 6. Other hover/edit-related behaviour
- Edit marker: `EditMarker` span replaces Discord's "(edited)" span via patch on `#{intl::MESSAGE_EDITED}` (`$self.EditMarker,{message:arguments[0].message,`), class `messagelogger-edit-marker` (+ Discord's class), `role="button"`, onClick `openHistoryModal(message)` [V index.tsx:~419-430, 596-602]. CSS `cursor: pointer` [V css]. The modal shows edit/deleted history tabs (`vc-ml-modal-*` classes).
- Inline edits: edit copies rendered as `div.messagelogger-edited` above the current content (`renderEdits`, setting `inlineEdits`), each followed by a `Timestamp` and "(edited)" [V index.tsx:299-325]. Dark theme: `filter: brightness(80%)`; light: `opacity: .5` [V css:25-31].
- Edit logging: on MESSAGE_UPDATE with `edited_timestamp` and changed content, push `{timestamp, content: old content}` into `editHistory` (ignored if flags & 64 or `shouldIgnore`) [V 506-516 area].
- Deleted styling: text colour vars to danger red (`deleteStyleText.css`) or `background-color: hsl(var(--red-430-hsl) / 15%) !important` (`deleteStyleOverlay.css`); deleted attachments/emoji/stickers/embeds grayscale until hover (150ms) [V css].
- ReferencedMessageStore MESSAGE_DELETE(_BULK) handlers are no-ops, so replies keep showing the deleted original [V 612-620].
- Settings `ignoreBots`, `ignoreSelf` (index.tsx:95-104) and `shouldIgnore` decide which deletes/edits are kept; outside toolbar scope.

## Checklist for Vinny
1. Deleted message: hover bar shows exactly one button, HistoryIcon, tooltip/aria "Clear history"; no other button, no separators.
2. Any message with edit history, a deleted attachment or deleted flag: add "Clear history" button; none otherwise.
3. Button sits after Discord's own action group and before add-reaction; order among mods = start order. No separator added.
4. Click on deleted = remove from UI and store; on edited = clear editHistory and deleted attachments, keep message.
5. Toggle Deleted Highlight off restores Discord's buttons (and Edit works as Discord does); on hides them again.
6. Up arrow: skip every kept-deleted message, edit the next older own editable one.
7. Edit marker click opens history modal.
8. With MessageLogger off, none of the above exists (D25).
