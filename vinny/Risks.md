# Risks

- **Discord ToS**: client mods break Discord's Terms of Service, as they always have for Vencord. Account action is rare but possible. Vinny avoids self-botting, API abuse, and anything that automates the account. Say so plainly in the README.
- **Staff-gated client**: Phoenix isn't public yet. Running it through unlockers is a grey area beyond normal client mods, and Discord can change or revoke access at any time.
- **Breakage**: every Phoenix update can move hooked functions. Keep the API layer stable and the hooks few. Rely on Sunbird's locators at first.
- **Security**: a mod loader runs inside an app that holds the user's token. Plugins are compiled in, there are no native plugins, and downloads are signed. The ad-hoc signing without hardened runtime weakens macOS protections for that copy of Discord, and users should be told.
- **Host dependency**: if Sunbird disappears or changes its API, Phase 1 breaks. That is the reason for the adapter layer and Phase 3.
