# Vinny Installer
`cargo xtask installer` makes `dist/Vinny Installer.app` and `dist/Vinny-Installer.zip`; `cargo xtask release` adds the zip to the release. Code: `crates/installer`.

- One window in the website's colours, with its wordmark and buttons. The page is HTML in macOS's own web view, without scripts or internet. The colours are copied from `site/style.css` (the site isn't in the repo): change both.
- The app carries the loader and the `vinny` command, so nothing is downloaded. Install puts them in Vinny's folder and runs `vinny patch`; Uninstall runs `vinny unpatch` and removes them. Settings and the kept copies of Discord stay. See [[Official Phoenix]].
- Installing removes `source.json`, since that Vinny wasn't built from source. `cargo xtask install` writes it again.

## Getting into Discord's folder
macOS refuses other apps that folder ("Operation not permitted", without asking). An app may enter a folder its user picks in an open panel, and so may the programs it starts **[V, macOS 27.3]**. So the installer opens the panel in the right folder and the user presses Allow. The path comes from the user's home folder, so it's right for everybody. Full Disk Access is only explained if that isn't enough.

## Checked (2027-01-01)
- On a practice copy: install, install again, uninstall (Discord's own signature is valid again), a blocked folder, no Discord, and Discord still open.
- On the real Discord, by the owner: choosing the folder, uninstall and install. The patched app is the same as before, down to its signature.
- Notarized; Gatekeeper accepts a copy marked as downloaded.
- Not checked: another Mac, and Full Disk Access.

## The website
The prototype's install page offers the installer and keeps the source build under it. Its button goes to `releases/latest/download/Vinny-Installer.zip` on GitHub, which works from the first release on: until then it finds nothing.

## Signing
`cargo xtask installer` signs with the Developer ID in the keychain (ad hoc without one), and `--notarize` has Apple check the app and attaches the answer. `cargo xtask release` always does. Vinny has its own app ids (`com.tommfr38.vinny.installer`, `.command`, `.loader`) and its own notary login, `vinny-notary`; nothing of the owner's other apps is used. The certificate itself belongs to the developer, not to an app, so Apple withdrawing it would hit all of the owner's apps.

The login is made once, by the owner: `xcrun notarytool store-credentials vinny-notary`.
