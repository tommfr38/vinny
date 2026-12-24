# Drive upload: Google's side (design)

Written 2026-12-20 for [[Research/FakeNitro Drive Upload]]. Google's side is now built (see Built below); the rest of this note is the research it follows. Every Google doc below was read on **2026-12-20**. Tags: **[V]** read in Google's docs or in Vinny's code, **[G]** a guess that still needs checking.

## Not checked yet (read this first)

- **The client secret at the token endpoint.** Google's page marks `client_secret` "Optional" for the token exchange and the refresh [V]. Desktop clients commonly fail without it [G]. Design: always send it. Check with a real call before building on "optional".
- **The Keychain prompts on ad hoc builds.** Without a Developer ID, the launcher signs Vinny.app ad hoc (`crates/launcher/src/main.rs:213-217`, [V]). Each rebuild then changes its identity, and macOS asks again before Vinny can read its Keychain item [V, from the code comment and `Log/2026-12-12`]. For users this likely means one "Always Allow" prompt after every Vinny or Discord update [G]. **This is a decision for the owner** (see Keychain below). Confirm it live.
- **The chunk PUT and Authorization.** Whether a chunk PUT still needs a fresh token after an hour [G]. The design refreshes and retries on a 401 either way.
- **The Workspace sharing error name.** When a school or work account's admin blocks "anyone with the link", the API's reason string isn't in the docs I read [G]. Handle any 403 on `permissions.create` the same way.
- **Embedding in Discord** (whether a Drive link shows as media) is not covered here. It is still open in the feature note.

## Built (agent, 2026-12-20)

Google's side is written and unit-tested. When this was written it had not run against a real Google account; since 2026-12-20 it was tested on screen on a paid and a free Discord account ([[Research/FakeNitro Drive Upload]]). It is now wired into Discord by `drive_upload.rs` (see [[Research/Drive Upload Phoenix]] § Built), which has not run in Discord either.

**Done** [V: in the code, `cargo test --release --workspace` passes with no warnings]
- `crates/vinny/src/drive.rs` (pure, 21 tests): PKCE (checked against RFC 7636's own example), the auth URL, reading the loopback request (state check, `access_denied`, other errors, favicons), token answers and expiry, refreshing 5 minutes early, the Keychain blob, sorting errors (§ 5's table), backoff, the folder query and create body, the upload session (8 MiB chunks in 256 KiB steps, `Range` from a 308, no Range = nothing arrived, 404 = new session, an empty file), the session URI accepted only on `https://www.googleapis.com/upload/`, and the link per kind as [[Research/Drive Upload Embeds]] § 4 recommends.
- `crates/loader/src/drive.rs` (I/O, 4 tests + 1 `--ignored`):
  - `connect()`: browser via `/usr/bin/open`, a listener on `127.0.0.1:0`, 5 minutes to come back (a second press cancels), code exchange, scope check, Keychain.
  - `disconnect()`: revoke at Google, then delete the Keychain item either way.
  - `is_connected()`.
  - `start_upload(path) -> Upload`, with `phase()`, `first_ok(limit)` (set when Google returns the session URI), `wait()` and `cancel()`. The result is only reported once `anyone`/`reader` is set.
  - The tests cover the listener (with a preconnect, a favicon and a forged state), the handle, and the connection state with an in-memory vault.
- **Keychain:** one item (`security-framework`) holds `{refresh_token, folder_id}`. A marker file `google-drive.json` (no token in it) says "connected", so drawing the settings never reads the Keychain. The Keychain is read only to upload or disconnect.
- **Client:** `crates/loader/build.rs` bakes in the gitignored `vinny-google-client.json` from the repo root (Google's Desktop-client JSON, `"installed"`). Without it the button is replaced by "This build of Vinny has no Google client…".
  - Adding the file is picked up by `cargo xtask install`, which passes the file's stamp in `VINNY_GOOGLE_CLIENT_STAMP` (only while the file exists).
  - A plain `cargo build` after adding it needs `touch crates/loader/build.rs` once.
  - Measured: watching a missing file made Cargo rebuild the loader on every build, and any rerun of the script recompiles the loader. So only the file is watched while it's there, and only the stamp while it isn't. Two builds in a row are a no-op either way.
  - The owner's file appeared at the repo root at 16:44. The tests pass both with it and without it.
- **Settings:** a new `OptKind::Action` (a button, nothing saved).
  - FakeNitro's last option is `googleDrive`: "Connect my Drive", "Cancel" while signing in, and "Disconnect" (red) once connected, with a status line under it.
  - It doesn't depend on any of FakeNitro's other options.
  - It writes nothing to `storage.json` and shows no restart banner.
  - `vinny set FakeNitro googleDrive …` is refused.
  - While a sign-in or disconnect runs, an open popup asks for a frame each frame (like the Backup page while it works), so the frame after the job ends draws the new label. [G] that this shows at once; it hasn't been seen.

**Untested (needs a real Google account and the client file)**
- The whole sign-in: Google's page, the redirect, the exchange (and whether the secret is needed), the scope check, the Keychain write from the ad hoc–signed Vinny.app, and the prompt problem below.
- Refresh, revoke, the folder lookup and create, the resumable upload with real chunks and 308s, sharing, the Workspace "sharing blocked" case, Drive full, and the network dropping mid-upload.
- The links in Discord ([[Research/Drive Upload Embeds]] test list).
- The settings row on screen: its look, the label changes, and the redraw when sign-in finishes.
- `cargo test --release -p vinny-loader live_upload -- --ignored` is the live check.
  - It uploads 600 KiB, fetches the file's bytes from `drive.usercontent…&export=download` with no sign-in, compares them, then deletes the file.
  - It skips if this build has no client or the Keychain has no item, and it never writes the real Keychain.
  - It ran once, before the client file existed (it skipped). It wasn't run with the client: reading the Keychain from the test binary may show a macOS password prompt on screen, so the main session runs it.

**Open decisions (owner)**
- The Keychain prompt after each re-sign (§ 4): accept it, or sign releases with a Developer ID.
- `SCAN_LIMIT` = 40 MiB, the size above which a video's link gets `&confirm=t`. It was measured only to lie between 44 and 76 MB. Alternatively, add `confirm=t` to every video.
- Images use the plain `lh3…/d/ID` (resized to 1600 px by Google). The other choice is `=s0` (the original) for GIFs.
- What the queue does when Vinny quits mid-upload (the session URI lasts a week; nothing is saved yet).
- Clippy isn't installed here (`rustup component add clippy`), so it wasn't run.
- For whoever wires the popup and the send hook:
  - `drive::is_connected()` doesn't look at whether FakeNitro is switched on; the caller must check that.
  - `Upload::first_ok` gives `None` when 5 s pass with no answer; the upload goes on.
  - The `Uploaded` fields (id and links) are personal data: never log them (D15).
- Discord's button has no disabled look that Vinny knows of. So a build with no client shows the row's words and the reason, without a button.

## 1. Signing in (OAuth for a desktop app)

Source: https://developers.google.com/identity/protocols/oauth2/native-app (page "Last updated 2026-12-10").

### The flow

1. **Make a PKCE pair** [V].
   - `code_verifier`: 43 to 128 characters from `A-Z a-z 0-9 - . _ ~`. Use 32 random bytes as base64url with no padding (43 characters).
   - `code_challenge` = base64url(SHA-256(verifier)), no padding. `code_challenge_method=S256`.
   - Google: "Always use PKCE … when requesting authorization codes."
2. **Listen on the loopback address** [V]. Bind `std::net::TcpListener` to `127.0.0.1:0`; the system picks a free port. The redirect is `http://127.0.0.1:<port>`.
   - Google recommends loopback for "macOS, Linux, and Windows desktop apps".
   - Custom URI schemes are "no longer supported", and so is the copy-paste (OOB) way.
   - `localhost` also works but "may cause issues with client firewalls", so use `127.0.0.1`.
3. **Open the browser** at `https://accounts.google.com/o/oauth2/v2/auth` with these parameters [V]:
   - `client_id`
   - `redirect_uri=http://127.0.0.1:<port>`
   - `response_type=code`
   - `scope=https://www.googleapis.com/auth/drive.file`
   - `code_challenge`, `code_challenge_method=S256`
   - `state`: 16 random bytes, checked on the way back (CSRF).

   Open it with `/usr/bin/open <url>` and `env_remove("DYLD_INSERT_LIBRARIES")`, exactly as `open_in_finder` does in `crates/loader/src/settings_page.rs:592` [V].
4. **Wait for the redirect.** Allow up to 5 minutes, then give up. The browser sends `GET /?state=…&code=…&scope=…` (or `error=access_denied`).
   - Check `state`.
   - Answer with a small HTML page: "Vinny is connected. You can close this tab."
   - Close the listener.
5. **Exchange the code** [V]: `POST https://oauth2.googleapis.com/token`, form-encoded.
   - Fields: `client_id`, `client_secret`, `code`, `code_verifier`, `grant_type=authorization_code`, `redirect_uri` (the same one).
   - The answer holds `access_token`, `expires_in` (about 3600), `refresh_token`, `scope` and `token_type`.
6. **Check the scope** [V]. Users may leave out scopes on the consent screen, so the app "must verify which scopes were actually granted". If `scope` lacks `drive.file`, show "Drive access wasn't granted" and keep nothing.

### Refresh

`POST https://oauth2.googleapis.com/token` with `client_id`, `client_secret`, `grant_type=refresh_token` and `refresh_token` [V].
- Refresh before an upload if less than 5 minutes are left, and again on any 401.
- `invalid_grant` means the token "may have expired or has been invalidated" [V]. Delete the Keychain item, show the button as "Connect my Drive" again, and tell the user to reconnect.

Ways a refresh token dies [V] (https://developers.google.com/identity/protocols/oauth2):
- the user revoked access;
- it went unused for 6 months;
- **the project is in Testing: it lasts 7 days** ("is issued a refresh token expiring in 7 days");
- the limit is 100 refresh tokens per Google Account per client ID, and the oldest stop working.

### Revoke (Disconnect)

`POST https://oauth2.googleapis.com/revoke`, `Content-Type: application/x-www-form-urlencoded`, body `token=<refresh token>` [V].
- Revoking a token "removes all OAuth 2.0 scopes previously granted to a project". 200 means done.
- The doc's own curl example is malformed (`-d -X -POST`, token in the query) [V]. Send the token in the body instead.
- Delete the Keychain item even if Google can't be reached; the user asked to disconnect. Say "Disconnected here; Google didn't answer, you can also remove Vinny at myaccount.google.com/permissions."

### The client secret

- Google: "Desktop apps are public clients and cannot keep secrets confidential" (native-app page) [V].
- Google: for installed apps "the client secret is obviously not treated as a secret" (oauth2 overview) [V].
- So Vinny ships it inside the binary. PKCE is what protects the flow.
- **Since 2025 the Cloud Console shows the secret only once, at creation** (https://support.google.com/cloud/answer/15549257; Google Developers Blog, "Usability and safety updates to Google Auth Platform", April 2025) [V, from search summaries]. The owner must save it at once (download the JSON).
- **Where it lives in the repo:** the repo is public. Recommendation: keep both out of git. `xtask` bakes them in at release build time from a gitignored file (`option_env!` at compile time; nothing at launch, so no runtime env vars). Without them the Drive row says "This build has no Google client". Committing them is allowed by Google's own words, but GitHub secret scanning flags `GOCSPX-` strings [G], and anyone could copy the client into their own app.
- The same blog post says OAuth clients unused for 6 months are deleted automatically, and can be restored for 30 days [V, search summary].

## 2. The scope and Google's review

### `drive.file` only

Source: https://developers.google.com/workspace/drive/api/guides/api-specific-auth [V]
- `drive.file` is **Non-sensitive**: "Create new Drive files, or modify existing files, that you open with an app or that the user shares with an app".
- Vinny sees only what it made: its folder and its uploads. It can't see the rest of the user's Drive.
- `permissions.create` accepts `drive.file` (https://developers.google.com/workspace/drive/api/reference/rest/v3/permissions/create) [V].

### What Google requires for a public app

- **App verification: not needed.** "If your app utilizes only non-sensitive scopes, it is not mandatory for your app to complete the app verification process." (https://support.google.com/cloud/answer/13463073) [V]
- **No "unverified app" screen and no 100-user cap** [V]. Both apply only to "unapproved sensitive or restricted scopes" (https://support.google.com/cloud/answer/15549945). The cap there is "100 new users in total, after the app presents the unverified app screen".
- **Testing vs In production** [V] (same page):
  - Testing: "limited to up to 100 test users", and their sign-ins "expire seven days from the time of consent".
  - **The owner must press "Publish app"** before release, or every user is blocked and everyone else gets 7-day tokens.
  - In production the app is "available to any user with a Google Account".
- **Brand verification: optional, but needed to show "Vinny" and the logo.** Without it, "only your application domain will be visible to users" on the consent screen (https://support.google.com/cloud/answer/15549049) [V]. It is lighter than app verification. What it needs [V, from Google's help pages via search]:
  - a homepage on a domain the owner verified in Google Search Console, saying what Vinny does (not a bare login page);
  - a privacy policy on that domain, linked from the homepage and from the consent screen, saying how Vinny uses Google data;
  - terms of service;
  - the domain added under Authorized domains.
  - **Ask the owner whether Vinny has a website and domain.** A GitHub Pages site on the owner's own domain would do [G].
- Google's pages say that adding name and logo to an External production app needs verification. Plan for brand verification before the public release, so the screen says "Vinny" and not a bare project.

### Cloud Console steps (for the owner)

Sources: https://developers.google.com/workspace/guides/enable-apis, …/configure-oauth-consent, …/create-credentials [V].

1. Go to console.cloud.google.com and sign in with the Google account that will own Vinny's project. Create a project named "Vinny" (top bar → project picker → New project).
2. Turn on the Drive API: **Menu → APIs & Services → Library**, search "Google Drive API", click **Enable**.
3. Set up sign-in: **Menu → Google Auth platform → Branding → Get Started**.
   - App name: `Vinny`. User support email: an address you're happy to show users.
   - Audience: **External**.
   - Contact email: yours, for Google's notices.
   - Tick the Google API Services User Data Policy, then **Create**.
4. **Data Access → Add or Remove Scopes**: tick only `.../auth/drive.file` ("See, edit, create, and delete only the specific Google Drive files you use with this app"). Save.
5. **Audience → Test users**: add your own account so you can try it while in Testing.
6. **Clients → Create Client → Application type: Desktop app**, name it "Vinny desktop", then **Create**. **Download the JSON or copy the Client ID and Client secret now**: the secret is never shown again. Give them to Claude to put in the gitignored file. Don't paste them into notes or chat logs.
7. Before release: **Audience → Publish app** (to "In production").
8. Before release, for the name and logo: under **Branding**, fill in the homepage, privacy policy, terms of service and logo. Add the domain under Authorized domains, verify it in Search Console, then press **Verify Branding**.

## 3. Uploading

Source: https://developers.google.com/workspace/drive/api/guides/manage-uploads [V].

### The folder "Vinny uploads"

- **Find it** [V] (q syntax from https://developers.google.com/workspace/drive/api/guides/search-files):
  `GET https://www.googleapis.com/drive/v3/files?q=<q>&spaces=drive&fields=files(id)`, where
  `q = mimeType = 'application/vnd.google-apps.folder' and appProperties has { key='vinny' and value='uploads' } and trashed = false`.
  `appProperties` are "private to the requesting app", so a user's own folder with the same name never matches. With `drive.file`, only files Vinny made can match anyway [G, per the scope's meaning].
- **If none is found, create it**: `POST https://www.googleapis.com/drive/v3/files?fields=id` with `{"name":"Vinny uploads","mimeType":"application/vnd.google-apps.folder","appProperties":{"vinny":"uploads"}}` [V] (https://developers.google.com/workspace/drive/api/guides/folder).
- Remember its id next to the tokens. Search again on any 404 or `trashed` (the user deleted it), then create a new one.

### Resumable upload

1. **Start** [V]: `POST https://www.googleapis.com/upload/drive/v3/files?uploadType=resumable&fields=id,name,mimeType,size,webViewLink,webContentLink`
   - Headers: `Authorization: Bearer …`, `Content-Type: application/json; charset=UTF-8`, `X-Upload-Content-Type: <mime>`, `X-Upload-Content-Length: <size>`.
   - Body: `{"name":"<file name>","parents":["<folder id>"]}`.
   - The answer is `200 OK` with an empty body and a `Location:` header, the session URI.
   - Put `fields` on this URL: the last chunk's answer is the file, so `fields` decides what comes back [G that it carries over; ask for it with `files.get` after if it doesn't].
2. **Send chunks** [V]: `PUT <session URI>` with `Content-Length` and `Content-Range: bytes START-END/TOTAL`.
   - Chunks are multiples of 256 KiB (262,144 bytes); the last may be smaller. Use **8 MiB** (32 × 256 KiB): progress moves often and a retry repeats little.
   - `308 Resume Incomplete` means more is wanted. Read `Range: bytes=0-N` and continue from N+1. "Don't assume the server received everything you sent." No `Range` means nothing arrived.
   - `200` or `201` means done; the body is the file (id and links).
3. **Status check** [V]: an empty `PUT <session URI>` with `Content-Range: bytes */TOTAL`. The answer is 200/201 (done), 308 + Range (go on from there) or **404 (the session expired: start over)**. A session URI "expires after one week".
4. **Errors during upload** [V]:
   - 5xx: do a status check, then resume.
   - 403 `rateLimitExceeded` / 429: retry.
   - Any other 4xx: start a new session.

### Sharing

`POST https://www.googleapis.com/drive/v3/files/<id>/permissions?fields=id` with `{"type":"anyone","role":"reader","allowFileDiscovery":false}` [V] (https://developers.google.com/workspace/drive/api/guides/manage-sharing; …/reference/rest/v3/permissions).
- "If `type` is `anyone`, no extra information is required."
- `sendNotificationEmail` is only for users and groups; leave it out.
- `allowFileDiscovery: false` keeps it out of search (link-only). Its default isn't stated, so send it.
- **If sharing fails** (Workspace admins can block it [G]): the file stays private. Don't send a link nobody can open. Tell the user "Uploaded, but your Google account doesn't allow public links", and keep the message.

### What the plugin gets back

`id`, `webViewLink` ("for opening the file in … a browser") and `webContentLink` ("for downloading the content") [V] (https://developers.google.com/workspace/drive/api/reference/rest/v3/files). Which one goes in the message is the embedding question in the feature note.

## 4. Tokens: the macOS Keychain

- **Never in `storage.json`.** One generic-password item holds `{refresh_token, folder_id}` as JSON. Service `com.tommfr38.vinny.google-drive`, account `default`. The access token stays in memory only.
- **Nothing in Cargo.lock does Keychain today** [V]. Choices:
  - **`security-framework`** (recommended): `passwords::{set_generic_password, get_generic_password, delete_generic_password}`. It is small, the standard crate for this, and brings `core-foundation` + `security-framework-sys`.
  - `keyring`: wraps `security-framework` on macOS. Extra layers Vinny doesn't need (cross-platform).
  - `objc2-security`: matches the objc2 crates the loader already uses, but SecItem is a C API, so its CF dictionaries would be built by hand. More code for no gain.
  - Raw FFI to Security.framework: the same calls with no crate, but unsafe CF plumbing. Not worth it.
- **The prompt problem (owner decision) [G]:** the item's access list remembers the app that made it. Vinny runs inside `Vinny.app`. If that's signed with a Developer ID, "Always Allow" lasts across rebuilds (seen 2026-12-12). If it's signed ad hoc (most users have no Developer ID), every re-sign after a Vinny or Discord update is a new app to macOS, and the user gets a password prompt. Options:
  1. Accept one prompt after each update. If the user says Deny, treat it as disconnected.
  2. Sign Vinny's releases with the owner's Developer ID, so the clone keeps one identity. That needs a release-signing design: users' machines re-sign locally today.
  3. Make the item readable by any app. **Not recommended**: any program could take the user's Drive token.

  Data-protection Keychain (`kSecUseDataProtectionKeychain`) needs a team-signed app with entitlements, so it is out for ad hoc builds [G].
- **Disconnect** = revoke at Google, then `delete_generic_password`, then clear the memory copy.

## 5. Error cases

| Case | What Google says | What Vinny does |
|---|---|---|
| Drive full | 403 `storageQuotaExceeded` [V] | Stop. Tell the user that their Drive is full and Vinny didn't send. Keep the message. |
| Token expired mid-upload | 401 `authError`: refresh, else re-auth [V] | Refresh, then a status check on the same session URI, then resume. If refresh gives `invalid_grant`: disconnected (below). |
| Network lost | — | Retry the status check with backoff: 1, 2, 4 … 60 s, for up to 10 minutes. Then fail the upload, keep the message, and offer Retry (the session URI lasts a week [V]). |
| Session gone | 404 on status check [V] | Start a new session from byte 0. |
| Rate limit / server error | 403 `rateLimitExceeded`/`userRateLimitExceeded`, 429, 5xx: exponential backoff [V] (https://developers.google.com/workspace/drive/api/guides/handle-errors) | Backoff with jitter, at most 5 tries per request. |
| User revoked Vinny in their Google account | Refresh fails with `invalid_grant` [V] | Delete the Keychain item, show "Connect my Drive", and tell the user that Drive was disconnected in their Google account. Keep the message. |
| Workspace admin blocks the app | 403 `domainPolicy` [V] | Say so; their admin has to allow it. |
| Sharing blocked | 403 on `permissions.create` [G reason] | The file stays private (see Sharing). |
| Folder deleted/trashed | 404, or found trashed | Find or create it again, once. |

**D15:** never log tokens, the auth code, the auth URL, file names, paths, file ids or links. Log the step and the status code only (`drive: chunk 308`, `drive: token refresh 400 invalid_grant`).

## 6. Rust design

### What Vinny already has [V]

- **HTTP:** `ureq 2.12.1` (blocking, rustls) in `crates/loader` only (`features = ["tls"]`). It's used by `updater.rs` (an Agent with a 30 s overall timeout), `sticker_file.rs` (FakeNitro's sticker fetch) and `native.rs`. There's no async runtime: jobs run on `std::thread::spawn` (`backup.rs`, `updater.rs`). **Keep it that way: ureq on a thread, no tokio.**
- **ureq and 308:** in ureq 2.12.1 (`src/unit.rs:165-178`), a 3xx with no `Location` is returned as is, and redirects can be switched off. Only status ≥ 400 becomes `Err(Status)` (`request.rs:169`). **So use a separate Agent with `.redirects(0)`**: Drive's 308 then always comes back as `Ok(resp)`. Never use `.timeout()` (overall) for chunks; it would kill a slow 8 MiB PUT. Use `.timeout_connect(15s)`, `.timeout_read(60s)` and `.timeout_write(60s)` instead.
- **Body length:** if the request has a `Content-Length` header, ureq doesn't chunk it (`unit.rs:66-80`). Set it on every chunk PUT and send the chunk through `.send(reader.take(n))` [V].
- **Crypto:** `sha2` is a direct loader dependency. `base64`, `getrandom` and `url` are only in the lock through ureq/rustls. **Add `getrandom = "0.2"` and `base64 = "0.22"` as direct dependencies** (already compiled, same versions, so nothing new to download). Form and query encoding: `url::form_urlencoded` (add `url = "2"`) or a 10-line percent-encoder. Add `security-framework` for the Keychain.

### Where code goes

- `crates/vinny/src/drive.rs`: pure logic with unit tests and no I/O. It covers:
  - PKCE from given bytes;
  - the auth URL;
  - parsing the loopback request line (code/state/error);
  - parsing token answers and the scope check;
  - a chunk planner (`next_range(total, received) -> (start, end)`, multiples of 262,144);
  - parsing `Range: bytes=0-N`;
  - the search `q`;
  - sorting answers into `Next::{Continue(at), Done(file), Refresh, Restart, Backoff, Fail(reason)}`.
- `crates/loader/src/drive.rs`: the I/O. It covers ureq, the loopback listener, `open`, the Keychain and the job threads. It follows `backup.rs`'s shape: a `static STATE: Mutex<…>` and a `NEWS: AtomicBool` that the settings page reads to redraw.

### API (loader)

```rust
pub enum Conn { Off, Connecting, On, Failed(String) }
pub fn state() -> Conn;                 // for the settings row
pub fn is_connected() -> bool;          // Keychain item present (checked once, then cached)
pub fn connect();                       // spawns the sign-in thread
pub fn disconnect();                    // spawns revoke + Keychain delete

pub struct Upload(Arc<Shared>);         // cheap to clone; one per file
pub enum Phase { Starting, Sending { sent: u64, total: u64 }, Sharing, Done(Uploaded), Failed(String) }
pub struct Uploaded { pub id: String, pub view: String, pub download: String }

pub fn start_upload(path: PathBuf) -> Upload;          // spawns the thread right away
impl Upload {
    pub fn phase(&self) -> Phase;
    /// Blocks until Google's first good answer or a failure, at most `limit`.
    pub fn first_ok(&self, limit: Duration) -> Result<(), String>;  // Condvar
    pub fn wait(&self) -> Result<Uploaded, String>;    // for the send queue
    pub fn cancel(&self);
}
```

- **The "first OK" (the popup's 5 seconds)** fires when the **initiate POST returns 200 with a session URI**. That proves the token works, the folder exists and Google accepted the file's size and type. Before it come a refresh (if needed) and the folder lookup (cached after the first time), usually 2 to 3 round trips [G on timing]. If 5 s pass first, the popup closes anyway and the upload goes on. A later failure is shown as the feature note's "upload failed after the popup closed".
- One thread per upload. A cancel flag is checked between chunks. Progress is `sent/total` from the last 308's Range.
- **Quitting with a message queued:** the session URI and offset could be saved so a restart resumes. That is the send queue's design, not this module's [G].

### The settings button [V]

- `OptKind` (`crates/vinny/src/core.rs:557`) has no button.
- The only plugin-popup button, "Reset all", is a CustomRPC special case (`RESET_ROW` in `settings_page.rs` tabs; `RESET_PLUGIN = 0x80_0000`).
- Proposal: add `OptKind::Action` with a label the plugin chooses from the current state ("Connect my Drive" / "Connecting…" / "Disconnect"). Give it its own action range in `settings_page.rs`, and add it to the overlap test near line 2345. On press, the loader calls `drive::connect()` or `drive::disconnect()`.
- Under it, a muted line: "Uploads are shared as 'anyone with the link can view'."
- It is FakeNitro's row and works with both bypasses off (D25).

## Sources (all read 2026-12-20)

- https://developers.google.com/identity/protocols/oauth2/native-app
- https://developers.google.com/identity/protocols/oauth2
- https://developers.google.com/workspace/drive/api/guides/api-specific-auth
- https://developers.google.com/workspace/drive/api/guides/manage-uploads
- https://developers.google.com/workspace/drive/api/guides/search-files
- https://developers.google.com/workspace/drive/api/guides/folder
- https://developers.google.com/workspace/drive/api/guides/manage-sharing
- https://developers.google.com/workspace/drive/api/reference/rest/v3/permissions and …/permissions/create
- https://developers.google.com/workspace/drive/api/reference/rest/v3/files
- https://developers.google.com/workspace/drive/api/guides/handle-errors
- https://developers.google.com/workspace/guides/enable-apis, …/configure-oauth-consent, …/create-credentials
- https://support.google.com/cloud/answer/13463073 (verification), /15549945 (audience, caps), /15549049 (branding), /15549257 (clients)
- ureq 2.12.1 source in `~/.cargo/registry` (`src/unit.rs`, `src/request.rs`)
