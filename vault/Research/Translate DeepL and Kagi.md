# Translate: DeepL and Kagi (2026-12-23)

Goal: the other three choices of Vencord's Translate, 1:1: DeepL Free, DeepL Pro, Kagi Translate. Source: `Vendicated/Vencord` `src/plugins/translate`, read 2026-12-23. Follows [[Research/Translate]]. No new hooks.

## What Vencord does
- **Settings, in this order:** four hidden languages; `service` ("Translation provider": Google Translate, DeepL Free — API key required, DeepL Pro — API key required, Kagi Translate — API key required); `deeplApiKey` ("DeepL API Key", only shown for the two DeepLs); `kagiSession` (only shown for Kagi); `autoTranslate`; `showAutoTranslateTooltip`; the button.
- **Choosing a service** puts the languages back: Google and Kagi `auto`/`en`, DeepL `""`/`en-us`, for both directions.
- **The dialog's lists** are the chosen service's.
- **DeepL:** POST `https://api-free.deepl.com/v2/translate` (Pro: `api.deepl.com`), header `Authorization: DeepL-Auth-Key <key>`, JSON `{"text":[text],"target_lang","source_lang"}`, the source cut at its first `-`.
  - No key: toast "DeepL API key is not set. Resetting to Google", the service goes back to Google with its languages, and this text is translated by Google with the languages it had.
  - 403: "Invalid DeepL API key or version". 456: once per run "Deepl API quota exceeded. Falling back to Google Translate", then Google. No connection: "Failed to connect to DeepL API: <why>". Else the general failure.
- **Kagi:** POST `https://translate.kagi.com/api/translate`, header `Cookie: kagi_session=<token>`, JSON `{"text","from","to","model":"standard"}`. 401: "Invalid or expired Kagi session token". Else the general failure. Kagi's list has no `en`, so after the reset its output lists show the placeholder, and `en` is sent.

## The shared interface (`crates/vinny/src/core.rs`, written first)
`Body` (`Form`, `Json` with its secret header; `Debug` prints neither), `Read` (`Text`, `Failed`, `Instead`), `Wait { body, read, instead, tell, after }`, `Effect::Post { body }`, `Effect::SetOwnOption { by }`, `Plugin::{option_follows, option_shown_when, option_secret}`, the page's `Setting::shown_when`.

The languages of a DeepL without a key are only reset once the waiting message went (`Wait::after`): the plugin is asked again for the very same request as it goes.

## Streams (each agent in its own copy; the main session merges, builds, installs, tests)
| Stream | Owns |
|---|---|
| A · the plugin | `crates/vinny/src/plugins/translate.rs`, new `translate_languages.rs` |
| B · requests | `crates/loader/src/native.rs`, `send_wait.rs`, `send_hook.rs` |
| C · settings and dialog | `crates/loader/src/settings_page.rs`, `translate_dialog.rs`, `crates/launcher/src/settings.rs` |
| Review | reads all of it after the merge, edits nothing |

## Checks
Real answers from DeepL and Kagi need the owner's own key and session, which Claude may not enter. On screen instead: their real refusals (made-up key), and a stand-in server on this Mac (`VINNY_RESEARCH_TRANSLATE=http://127.0.0.1:<port>`, never on a plain launch) for answers, 456, 500 and no connection. Translate alone, then with all plugins, then off.

## How it ended up (2026-12-23)
- **Requests:** `native::fetch` POSTs JSON with one secret header, never follows a redirect with it, and gives a fixed phrase for "no connection". A key with characters no header can hold is refused before anything is asked.
- **Second request:** `Read::Instead` asks `Wait::instead` on the same thread; the ticket keeps the first question.
- **A plugin's own settings** (`Wait::after`, `Effect::SetOwnOption`) change only when no message of that plugin waits any more, and not if the user changed them meanwhile. Lock order: the tickets, `SHOWN`, `TEXTS`, `DEFAULTS`, `UNSAVED`, `TX`.
- **Settings that follow another** (`option_follows`) are shown, applied and saved together, from the page, the dialog, the plugin and `vinny set`/`reset`.
- **Text boxes** save only what was typed; a change from outside refills them.
- **Keys** print as `(set)`/`(not set)` and are in no log, `Debug` or toast. A backup holds them (the page says so).
- **Test switch:** `VINNY_RESEARCH_TRANSLATE=http://127.0.0.1:<port>`; only requests with a key go there. With `VINNY_RESEARCH_WAIT=<ms>` answers are held back.

## Differences from Vencord
- DeepL's detected language shows by name ("Spanish"); Vencord shows "ES". Codes not in its list ("EN", "PT", "ZH") show as they are, as in Vencord.
- The key and session are trimmed; a DeepL key of only spaces counts as not set.
- A saved language the service doesn't know falls back to the service's default (Vencord sends it).
- An empty translation, or an answer without the detected language, is a failure.
- Without a DeepL key, your own message goes first and the service changes after it.
- An open languages dialog follows the service; Vencord keeps the lists it opened with.
- "Failed to connect to DeepL API:" ends in Vinny's own words.

## Seen on screen [L]
Alone: the four choices, each key box at once, keys kept when switching, a change by `vinny set` with the popup and with a list open, each service's lists, placeholder with Kagi, search. In the alt DM: own messages by DeepL Free, Kagi and the quota fallback (told once), 403, no connection, no key (German, then back to Google), a clicked translation by DeepL Pro and Kagi, Kagi's 401, and a click on Translate while a message without a key waits. With 14 other plugins on, plain launch: the real DeepL's and Kagi's refusals of a made-up key, Google; then Translate off: no buttons, text as typed.

**Not seen:** a real translation by DeepL or Kagi (needs the owner's key and session).
