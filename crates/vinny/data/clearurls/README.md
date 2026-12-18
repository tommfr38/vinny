# ClearURLs rules

`data.min.json` is the ClearURLs project's rule list, the same file Vencord's ClearURLs
plugin downloads when it starts (`CLEAR_URLS_JSON_URL`):
https://raw.githubusercontent.com/ClearURLs/Rules/master/data.min.json

- Source: github.com/ClearURLs/Rules, commit dd46755c3956 (2026-12-12), fetched 2026-12-18.
- License: GNU LGPL-3.0, see `LICENSE` in this folder (unchanged copy of the project's).
- Vinny's plugins have no network, so the list ships with Vinny. To update it, replace
  `data.min.json` with a newer copy from the same URL and run the tests.

`vencord_results.json` holds (message, result) pairs from running Vencord's own `createRules`,
`replacer` and `cleanMessage` in node on this `data.min.json` (2026-12-18). The test
`same_results_as_vencord_on_the_shipped_list` checks Vinny gives the same results. Regenerate it
whenever the list changes.
