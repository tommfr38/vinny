//! Vinny's build tool.
//!
//!   cargo xtask test      core/plugin tests, hook engine tests, native core check
//!   cargo xtask install   build the loader and the `vinny` launcher into ~/Library/Application Support/Vinny
//!   cargo xtask icons     icons/*.png → transparent versions in icons/out and crates/vinny/assets

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{env, fs};


fn main() -> ExitCode {
    let task = env::args().nth(1).unwrap_or_default();
    let result = match task.as_str() {
        "test" => test(),
        "install" => install(),
        "icons" => icons(),
        _ => Err("usage: cargo xtask <test|install|icons>".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => { eprintln!("error: {e}"); ExitCode::FAILURE }
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap().to_path_buf()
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
    cmd.current_dir(root());
    cmd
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

    let mark = crop(&remove_black(&load("vinny.png")?), 0.03, false);
    save(&mark, out.join("vinny-wordmark.png"))?;
    let h = 48;
    let w = mark.width() * h / mark.height();
    save(&image::imageops::resize(&mark, w, h, Lanczos3), assets.join("wordmark-48.png"))?;
    Ok(())
}
