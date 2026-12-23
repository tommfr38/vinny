# Translate: plan (2026-12-22)

Goal: Vencord's Translate, 1:1, on Vinny's own hooks. Source: `Vendicated/Vencord` `src/plugins/translate` (read 2026-12-22). Google first (owner agreed); DeepL and Kagi came on 2026-12-23: [[Research/Translate DeepL and Kagi]].

## What Vencord does
- **Message menu:** "Translate" right after "Copy Text" (`copy-text`), in its group; not there when the message has no text or Discord has no Copy Text. Translates the selected text if there is one, else the message's (content, else the forwarded message's, else an AutoMod embed's `rawDescription`).
- **Hover toolbar:** the same as a button, tooltip "Translate"; not on a message with no text.
- **Under the message:** icon 16 px, the text (Discord's markdown), then "(translated from {language} - Dismiss)". Kept only while the row is mounted; not on forwarded snapshots.
- **Message bar button:** tooltip "Open Translate Modal"; click opens the "Translate" modal; Shift+click or right-click turns Auto Translate on or off, and turning it on asks once ("Vencord Auto-Translate Enabled", Vinny's name in Vinny; confirm "Disable Auto-Translate", cancel "Got it", with "Don't show again"). The icon is green while on. Main chat box only.
- **Modal:** four searchable language lists (`receivedInput`, `receivedOutput`, `sentInput`, `sentOutput`; "Detect language" only for inputs), a divider, the Auto Translate switch.
- **Auto Translate:** a sent message waits for its translation; if that fails, a toast and nothing is sent, the box keeps its text. For 2 s the button shows "Auto Translate Enabled" (`showAutoTranslateTooltip`).
- Differences on purpose: Google's keyless address (`translate.googleapis.com`, gtx) instead of the one with Vencord's built-in key; same text, tested with emoji, mentions and markdown.

## The shared interface (`crates/vinny/src/core.rs`, written first)
`MenuSubject::text`, `MenuStyle::after`, `MenuIcon::Translate`, `HoverIcon::Translate`, `Verdict::Wait(Wait)` + `Clock::answer`, `Effect::Translation`, `Translated`, `Ctx::message_text`, `Ctx::translations`, `OptKind::Hidden`. In `native.rs`: `Again`, `message_text_wanted()`, web requests on a thread of their own, never logging the address (D15).

## Streams (each agent in its own copy; the main session merges, builds, installs, tests)
| Stream | Owns | Note |
|---|---|---|
| A · under the message | `translation_row.rs`, `message_row.rs` | [[Research/Translate Row]] |
| B · menu, hover, text | `menus.rs`, `hover_bar.rs`, new `message_text.rs`, `cached_messages.rs` | [[Research/Translate Menu]] |
| C · button and modal | `composer.rs`, new `translate_dialog.rs`, `question.rs`, `settings_page.rs`, `timestamp_*.rs` | [[Research/Translate Dialog]] |
| D · waiting send | `send_hook.rs`, new `send_wait.rs`, `thread_send.rs`, `drive_upload.rs` | [[Research/Translate Send]] |
| E · the plugin | `crates/vinny/src/plugins/translate.rs`, language list | none |

## Checks on screen (Translate alone, then with all plugins, then off)
Menu and hover, text under own/other/deleted/edited messages, Dismiss, long text, markdown and emoji; modal search and choices kept after a restart; Auto Translate on/off, its question, a failed request (network cut by a research switch), a changed message while waiting, two chats, files, reply kept.
