//! Vinny's build tool.
//!
//!   cargo xtask test      core/plugin tests, hook engine tests, native core check
//!   cargo xtask install   build the loader and the `vinny` launcher into ~/Library/Application Support/Vinny
//!   cargo xtask installer build "Vinny Installer.app" and its zip into dist/;
//!                         --notarize also has Apple check it, so other Macs open it
//!   cargo xtask icons     icons/*.png → transparent versions in icons/out and crates/vinny/assets

use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::{env, fs};


fn main() -> ExitCode {
    let task = env::args().nth(1).unwrap_or_default();
    let result = match task.as_str() {
        "test" => test(),
        "install" => install(),
        "installer" => installer(env::args().any(|a| a == "--notarize")).map(|_| ()),
        "icons" => icons(),
        "keygen" => keygen(),
        "release" => release(env::args().any(|a| a == "--dry-run")),
        _ => Err("usage: cargo xtask <test|install|installer [--notarize]|icons|keygen|release [--dry-run]>".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => { eprintln!("error: {e}"); ExitCode::FAILURE }
    }
}

fn root() -> PathBuf {
    // Cargo names the folder at run time: a copied target/ keeps the xtask built in
    // the original, whose compiled-in path would install the wrong tree.
    let here = env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    here.ancestors().nth(2).unwrap().to_path_buf()
}

/// `cargo`, preferring rustup's toolchain.
fn cargo() -> Command {
    let rustup = ["/opt/homebrew/opt/rustup/bin", "/usr/local/opt/rustup/bin"]
        .into_iter()
        .map(PathBuf::from)
        .find(|d| d.join("cargo").exists());
    let mut cmd = Command::new("cargo");
    if let Some(dir) = rustup {
        let path = env::var_os("PATH").unwrap_or_default();
        let joined = env::join_paths(std::iter::once(dir.clone()).chain(env::split_paths(&path))).unwrap();
        cmd = Command::new(dir.join("cargo"));
        cmd.env("PATH", joined);
    }
    // Don't let xtask's own (host) cargo settings leak into the wasm build.
    cmd.env_remove("RUSTC").env_remove("RUSTUP_TOOLCHAIN").env_remove("CARGO");
    // The loader's build.rs can't watch a file that isn't there without rebuilding every
    // time, so this tells it when the Google client file appeared (see crates/loader/build.rs).
    // Set only while the file exists, so a plain `cargo build` sees the same as xtask otherwise.
    if let Some(stamp) = google_client_stamp() { cmd.env("VINNY_GOOGLE_CLIENT_STAMP", stamp); }
    cmd.current_dir(root());
    cmd
}

/// The Google client file's size and change time, if it is there.
fn google_client_stamp() -> Option<String> {
    let meta = fs::metadata(root().join("vinny-google-client.json")).ok()?;
    let changed = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    Some(format!("{}-{changed}", meta.len()))
}

fn run(mut cmd: Command) -> Result<(), String> {
    let status = cmd.status().map_err(|e| format!("couldn't run {cmd:?}: {e}"))?;
    status.success().then_some(()).ok_or_else(|| format!("{cmd:?} failed"))
}

fn test() -> Result<(), String> {
    // Core and plugins.
    let mut cmd = cargo();
    cmd.args(["test", "--package", "vinny", "--package", "vinny-launcher", "--package", "vinny-loader"]);
    run(cmd)?;
    // Vinny's own hook engine: locator and inline hooks.
    let mut cmd = cargo();
    cmd.args(["test", "--quiet", "--release", "--package", "vinny-hook"]);
    run(cmd)?;
    // Vinny's native core on its own hooks (no Sunbird).
    let mut cmd = cargo();
    cmd.args(["run", "--quiet", "--release", "--package", "vinny-loader", "--bin", "vinny-loader-check"]);
    run(cmd)
}

fn install() -> Result<(), String> {
    let home = env::var_os("HOME").map(PathBuf::from).ok_or("HOME is unset")?;
    if env::consts::OS != "macos" { return Err("Vinny's own loader is macOS-only for now".into()); }
    // Vinny runs natively in its own loader, not as a Sunbird plugin (Decisions D13, D14).
    let mut cmd = cargo();
    cmd.args(["build", "--release", "--package", "vinny-loader", "--package", "vinny-launcher"]);
    run(cmd)?;
    let vinny = home.join("Library/Application Support/Vinny");
    fs::create_dir_all(&vinny).map_err(|e| e.to_string())?;
    let target = root().join("target/release");
    // Vinny now runs natively inside the loader: an old vinny.wasm is no longer used.
    let _ = fs::remove_file(vinny.join("vinny.wasm"));
    for (from, to) in [(target.join("libvinny_loader.dylib"), "libvinny_loader.dylib"), (target.join("vinny"), "vinny")] {
        // Writing into a library a running Discord has loaded can kill it: replace the file.
        let _ = fs::remove_file(vinny.join(to));
        fs::copy(&from, vinny.join(to)).map_err(|e| format!("{}: {e}", from.display()))?;
        println!("installed {}", vinny.join(to).display());
    }
    // An older Vinny was a Sunbird plugin: take it out so Sunbird doesn't run it.
    let data = env::var_os("LIBDISCORD_DATA_DIR").map(PathBuf::from).unwrap_or_else(|| home.join("Library/Application Support/libdiscord"));
    for old in ["vinny.wasm", "vinny.js"] {
        let p = data.join("sunbird/plugins").join(old);
        if fs::remove_file(&p).is_ok() { println!("removed {} (Vinny is no longer a Sunbird plugin)", p.display()); }
    }
    // What this Vinny was built from, for the Updater page.
    let git = |args: &[&str]| Command::new("git").arg("-C").arg(root()).args(args).output().ok()
        .filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    if let Some(commit) = git(&["rev-parse", "HEAD"]) {
        let local_changes = git(&["status", "--porcelain", "--untracked-files=no"]).is_some_and(|s| !s.is_empty());
        let source = format!("{{\"repo\":{:?},\"commit\":{commit:?},\"local_changes\":{local_changes}}}", root().display().to_string());
        fs::write(vinny.join("source.json"), source).map_err(|e| e.to_string())?;
    }
    println!("Start Discord with Vinny: \"{}\"", vinny.join("vinny").display());
    Ok(())
}

/// Removes a black background: alpha comes from brightness, and color is un-premultiplied,
/// so anti-aliased edges fade out instead of leaving a dark fringe. Black areas inside
/// the art (the logo's eyes) become cut-outs, which is what a logo wants.
fn remove_black(img: &image::RgbaImage) -> image::RgbaImage {
    let mut out = img.clone();
    for p in out.pixels_mut() {
        let [r, g, b, _] = p.0;
        let a = r.max(g).max(b);
        if a == 0 { p.0 = [0, 0, 0, 0]; continue; }
        let un = |c: u8| ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
        p.0 = [un(r), un(g), un(b), a];
    }
    out
}

/// Crops to the visible pixels plus `pad` (fraction of the larger side); `square` centers it in a square.
fn crop(img: &image::RgbaImage, pad: f32, square: bool) -> image::RgbaImage {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, p) in img.enumerate_pixels() {
        if p.0[3] > 8 { x0 = x0.min(x); y0 = y0.min(y); x1 = x1.max(x); y1 = y1.max(y); }
    }
    let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
    let pad = (w.max(h) as f32 * pad) as u32;
    let (cw, ch) = if square { let s = w.max(h) + 2 * pad; (s, s) } else { (w + 2 * pad, h + 2 * pad) };
    let mut canvas = image::RgbaImage::new(cw, ch);
    image::imageops::overlay(&mut canvas, &image::imageops::crop_imm(img, x0, y0, w, h).to_image(), ((cw - w) / 2) as i64, ((ch - h) / 2) as i64);
    canvas
}

fn icons() -> Result<(), String> {
    use image::imageops::FilterType::Lanczos3;
    let root = root();
    let load = |name: &str| image::open(root.join("icons").join(name)).map(|i| i.to_rgba8()).map_err(|e| format!("{name}: {e}"));
    let out = root.join("icons/out");
    let assets = root.join("crates/vinny/assets");
    for d in [&out, &assets] { fs::create_dir_all(d).map_err(|e| e.to_string())?; }
    let save = |img: &image::RgbaImage, path: PathBuf| img.save(&path).map(|_| println!("wrote {}", path.display())).map_err(|e| e.to_string());

    let logo = crop(&remove_black(&load("vinnylogo.png")?), 0.04, true);
    save(&logo, out.join("vinny-logo.png"))?;
    for size in [512, 256, 128, 64, 32, 16] {
        save(&image::imageops::resize(&logo, size, size, Lanczos3), out.join(format!("vinny-logo-{size}.png")))?;
    }
    // Small sizes are embedded in the plugin (menu header, settings button).
    for size in [24, 64] {
        save(&image::imageops::resize(&logo, size, size, Lanczos3), assets.join(format!("logo-{size}.png")))?;
    }

    // The Vinny Plugin Guide's logo. Its art isn't in the middle of the source: the crop puts it there.
    let vpg = crop(&remove_black(&load("vpg.png")?), 0.06, true);
    save(&image::imageops::resize(&vpg, 288, 288, Lanczos3), out.join("vpg-logo-288.png"))?;

    let mark = crop(&remove_black(&load("vinny.png")?), 0.03, false);
    save(&mark, out.join("vinny-wordmark.png"))?;
    let h = 48;
    let w = mark.width() * h / mark.height();
    save(&image::imageops::resize(&mark, w, h, Lanczos3), assets.join("wordmark-48.png"))?;
    Ok(())
}

/// The installer's icon: the logo on a rounded tile of the website's grey, as macOS wants it (824 of 1024 px).
fn app_icon(to: &std::path::Path) -> Result<(), String> {
    use image::imageops::{overlay, resize, FilterType::Lanczos3};
    let logo = image::open(root().join("icons/out/vinny-logo.png")).map_err(|e| format!("vinny-logo.png: {e}"))?.to_rgba8();
    let mut icon = image::RgbaImage::from_fn(1024, 1024, |x, y| {
        // How far the pixel is outside a 824 px square with 185 px corners.
        let side = |v: u32| ((v as f32 + 0.5 - 512.0).abs() - (412.0 - 185.0)).max(0.0);
        let out = side(x).hypot(side(y)) - 185.0;
        image::Rgba([0x28, 0x28, 0x28, ((0.5 - out).clamp(0.0, 1.0) * 255.0) as u8])
    });
    overlay(&mut icon, &resize(&logo, 620, 620, Lanczos3), 202, 202);
    let set = to.with_extension("iconset");
    let _ = fs::remove_dir_all(&set);
    fs::create_dir_all(&set).map_err(|e| e.to_string())?;
    for size in [16, 32, 128, 256, 512] {
        for (px, name) in [(size, format!("icon_{size}x{size}.png")), (size * 2, format!("icon_{size}x{size}@2x.png"))] {
            resize(&icon, px, px, Lanczos3).save(set.join(name)).map_err(|e| e.to_string())?;
        }
    }
    let mut cmd = Command::new("/usr/bin/iconutil");
    cmd.args(["-c", "icns", "-o"]).arg(to).arg(&set);
    run(cmd)?;
    fs::remove_dir_all(&set).map_err(|e| e.to_string())
}

/// Vinny's own login for Apple's notary service, kept in the keychain.
const NOTARY: &str = "vinny-notary";

/// The Developer ID certificate in the keychain.
fn developer_id() -> Option<String> {
    let out = Command::new("/usr/bin/security").args(["find-identity", "-v", "-p", "codesigning"]).output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines().find(|l| l.contains("\"Developer ID Application:"))
        .and_then(|l| l.split_whitespace().nth(1).map(str::to_owned))
}

/// Signs `path` as `id`: with the Developer ID as Apple's notary wants it, or ad hoc without one.
fn sign(path: &std::path::Path, id: &str) -> Result<(), String> {
    let mut cmd = Command::new("/usr/bin/codesign");
    cmd.args(["--force", "--identifier", id]);
    match developer_id() {
        Some(identity) => cmd.args(["--options", "runtime", "--timestamp", "--sign", &identity]),
        None => cmd.args(["--sign", "-"]),
    };
    cmd.arg(path);
    run(cmd)
}

fn zip_app(app: &std::path::Path, zip: &std::path::Path) -> Result<(), String> {
    let mut cmd = Command::new("/usr/bin/ditto");
    cmd.args(["-c", "-k", "--keepParent"]).arg(app).arg(zip);
    run(cmd)
}

/// Has Apple check the app, and attaches its answer so that it opens without internet too.
fn notarize(app: &std::path::Path, zip: &std::path::Path) -> Result<(), String> {
    if developer_id().is_none() { return Err("notarizing needs a Developer ID Application certificate in the keychain".into()); }
    let mut cmd = Command::new("/usr/bin/xcrun");
    cmd.args(["notarytool", "submit", "--wait", "--keychain-profile", NOTARY]).arg(zip);
    run(cmd).map_err(|e| format!("{e}\nVinny's notary login is made once with: xcrun notarytool store-credentials {NOTARY}"))?;
    // A refused app has no ticket, so this fails for it.
    let mut cmd = Command::new("/usr/bin/xcrun");
    cmd.args(["stapler", "staple"]).arg(app);
    run(cmd).map_err(|e| format!("{e}\nApple refused it if the status above isn't Accepted; see `xcrun notarytool log <id> --keychain-profile {NOTARY}`"))?;
    zip_app(app, zip)
}

/// Builds `dist/Vinny Installer.app`, with Vinny's files in it, and the zip people download.
fn installer(notarized: bool) -> Result<PathBuf, String> {
    let mut cmd = cargo();
    cmd.args(["build", "--release", "--package", "vinny-loader", "--package", "vinny-launcher", "--package", "vinny-installer"]);
    run(cmd)?;
    let (target, dist) = (root().join("target/release"), root().join("dist"));
    let app = dist.join("Vinny Installer.app");
    let _ = fs::remove_dir_all(&app);
    let (program, resources) = (app.join("Contents/MacOS"), app.join("Contents/Resources"));
    for d in [&program, &resources] { fs::create_dir_all(d).map_err(|e| e.to_string())?; }
    let copy = |name: &str, to: PathBuf| fs::copy(target.join(name), to).map(|_| ()).map_err(|e| format!("{name}: {e}"));
    copy("vinny-installer", program.join("vinny-installer"))?;
    for name in RELEASE_FILES { copy(name, resources.join(name))?; }
    app_icon(&resources.join("icon.icns"))?;
    let entries: String = [
        ("CFBundleName", "Vinny Installer"), ("CFBundleIdentifier", "com.tommfr38.vinny.installer"), ("CFBundleExecutable", "vinny-installer"),
        ("CFBundlePackageType", "APPL"), ("CFBundleIconFile", "icon"), ("CFBundleShortVersionString", env!("CARGO_PKG_VERSION")),
        ("CFBundleVersion", env!("CARGO_PKG_VERSION")), ("LSMinimumSystemVersion", "13.0"),
    ].iter().map(|(k, v)| format!("<key>{k}</key><string>{v}</string>\n")).collect();
    fs::write(app.join("Contents/Info.plist"), format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>\n{entries}<key>NSHighResolutionCapable</key><true/>\n</dict></plist>\n")).map_err(|e| e.to_string())?;
    // From the inside out: the app's signature covers the files in it.
    sign(&resources.join("libvinny_loader.dylib"), "com.tommfr38.vinny.loader")?;
    sign(&resources.join("vinny"), "com.tommfr38.vinny.command")?;
    sign(&app, "com.tommfr38.vinny.installer")?;
    let zip = dist.join("Vinny-Installer.zip");
    zip_app(&app, &zip)?;
    if notarized { notarize(&app, &zip)?; }
    println!("made {}\nmade {}", app.display(), zip.display());
    Ok(zip)
}

/// Where the release signing key is kept: outside the repo, readable only by you.
/// VINNY_SIGNING_KEY overrides it.
fn signing_key_path() -> Result<PathBuf, String> {
    if let Some(p) = env::var_os("VINNY_SIGNING_KEY") { return Ok(PathBuf::from(p)); }
    let home = env::var_os("HOME").map(PathBuf::from).ok_or("HOME is unset")?;
    Ok(home.join(".config/vinny/release-signing.key"))
}

fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }

/// Makes the key releases are signed with (once). Prints the public half, which
/// goes into the loader as `updater::RELEASE_KEY`.
fn keygen() -> Result<(), String> {
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    let path = signing_key_path()?;
    if path.exists() { return Err(format!("{} exists already: a new key would make every installed Vinny refuse your updates", path.display())); }
    let mut seed = [0u8; 32];
    fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut seed)).map_err(|e| e.to_string())?;
    let key = ed25519_dalek::SigningKey::from_bytes(&seed);
    fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    fs::write(&path, hex(&seed)).map_err(|e| e.to_string())?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    println!("private key: {} (keep it safe and backed up; never commit it)", path.display());
    println!("public key:  {}", hex(key.verifying_key().as_bytes()));
    Ok(())
}

fn load_signing_key() -> Result<ed25519_dalek::SigningKey, String> {
    let path = signing_key_path()?;
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e} (run `cargo xtask keygen` once)", path.display()))?;
    let bytes: Vec<u8> = (0..text.trim().len()).step_by(2).filter_map(|i| u8::from_str_radix(text.trim().get(i..i + 2)?, 16).ok()).collect();
    let seed: [u8; 32] = bytes.try_into().map_err(|_| format!("{}: not a key", path.display()))?;
    Ok(ed25519_dalek::SigningKey::from_bytes(&seed))
}

/// The files a release carries, by the name they're installed under.
const RELEASE_FILES: [&str; 2] = ["libvinny_loader.dylib", "vinny"];

/// Builds Vinny, writes `dist/vinny-release.json` (version, and each file's size
/// and SHA-256), signs it into `vinny-release.json.sig`, and (without --dry-run)
/// publishes all of it as GitHub release `v<version>` of the repo's origin.
fn release(dry_run: bool) -> Result<(), String> {
    use ed25519_dalek::Signer;
    use sha2::{Digest, Sha256};
    let key = load_signing_key()?;
    let mut cmd = cargo();
    cmd.args(["build", "--release", "--package", "vinny-loader", "--package", "vinny-launcher"]);
    run(cmd)?;
    let version = env!("CARGO_PKG_VERSION");
    let dist = root().join("dist").join(format!("v{version}"));
    let _ = fs::remove_dir_all(&dist);
    fs::create_dir_all(&dist).map_err(|e| e.to_string())?;
    let mut files = Vec::new();
    for name in RELEASE_FILES {
        let bytes = fs::read(root().join("target/release").join(name)).map_err(|e| format!("{name}: {e}"))?;
        fs::write(dist.join(name), &bytes).map_err(|e| e.to_string())?;
        files.push(serde_json::json!({ "name": name, "size": bytes.len(), "sha256": hex(&Sha256::digest(&bytes)) }));
    }
    let manifest = serde_json::to_vec_pretty(&serde_json::json!({
        "version": version,
        "platform": "macos-arm64",
        "files": files,
    })).map_err(|e| e.to_string())?;
    fs::write(dist.join("vinny-release.json"), &manifest).map_err(|e| e.to_string())?;
    fs::write(dist.join("vinny-release.json.sig"), hex(&key.sign(&manifest).to_bytes())).map_err(|e| e.to_string())?;
    fs::rename(installer(!dry_run)?, dist.join("Vinny-Installer.zip")).map_err(|e| e.to_string())?;
    println!("release v{version} in {}", dist.display());
    if dry_run { return Ok(()); }
    let mut gh = Command::new("gh");
    gh.current_dir(root()).args(["release", "create", &format!("v{version}"), "--title", &format!("Vinny {version}"), "--generate-notes"]);
    for f in RELEASE_FILES.iter().copied().chain(["vinny-release.json", "vinny-release.json.sig", "Vinny-Installer.zip"]) { gh.arg(dist.join(f)); }
    run(gh)?;
    println!("published v{version}");
    Ok(())
}
