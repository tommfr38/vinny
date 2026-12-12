//! Vinny's build tool.
//!
//!   cargo xtask build     build dist/vinny.wasm (a Sunbird WebAssembly plugin)
//!   cargo xtask test      unit tests, build + check the component, then run it in the harness
//!   cargo xtask install   build, then copy into Sunbird's plugins folder
//!   cargo xtask icons     icons/*.png → transparent versions in icons/out and crates/vinny/assets

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{env, fs};

const TARGET: &str = "wasm32-unknown-unknown";

fn main() -> ExitCode {
    let task = env::args().nth(1).unwrap_or_default();
    let result = match task.as_str() {
        "build" => build().map(|p| println!("built {}", p.display())),
        "test" => test(),
        "install" => build().and_then(|p| install(&p)),
        "icons" => icons(),
        _ => Err("usage: cargo xtask <build|test|install|icons>".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => { eprintln!("error: {e}"); ExitCode::FAILURE }
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap().to_path_buf()
}

/// `cargo`, preferring rustup's: Homebrew's Rust has no wasm32 standard library.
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

fn build() -> Result<PathBuf, String> {
    let mut cmd = cargo();
    cmd.args(["build", "--package", "vinny", "--release", "--target", TARGET]);
    run(cmd)?;

    let root = root();
    let core = fs::read(root.join(format!("target/{TARGET}/release/vinny.wasm"))).map_err(|e| e.to_string())?;

    // wit-bindgen embedded the world in the module; turn the module into a component.
    let mut component = wit_component::ComponentEncoder::default()
        .module(&core)
        .map_err(|e| format!("componentize: {e:#}"))?
        .validate(true)
        .encode()
        .map_err(|e| format!("componentize: {e:#}"))?;

    append_custom_section(&mut component, "sunbird:manifest", manifest().as_bytes());

    let out = root.join("dist/vinny.wasm");
    fs::create_dir_all(out.parent().unwrap()).map_err(|e| e.to_string())?;
    fs::write(&out, &component).map_err(|e| e.to_string())?;
    Ok(out)
}

/// The JSON Sunbird reads from its plugins' `sunbird:manifest` section.
fn manifest() -> String {
    let version = env!("CARGO_PKG_VERSION");
    format!(r#"{{"description":"Vinny: a client mod for Discord Phoenix","version":"{version}","author":"Vinny"}}"#)
}

fn leb128(mut n: usize, out: &mut Vec<u8>) {
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 { out.push(byte); break; }
        out.push(byte | 0x80);
    }
}

/// Custom sections are id 0: size, then a length-prefixed name, then the payload.
fn append_custom_section(wasm: &mut Vec<u8>, name: &str, data: &[u8]) {
    let mut body = Vec::new();
    leb128(name.len(), &mut body);
    body.extend_from_slice(name.as_bytes());
    body.extend_from_slice(data);
    wasm.push(0);
    leb128(body.len(), wasm);
    wasm.extend_from_slice(&body);
}

/// Checks the built component: it decodes, carries the manifest, and only imports
/// interfaces from Sunbird's package (anything else would fail to link at load time).
fn check(path: &Path) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let decoded = wit_component::decode(&bytes).map_err(|e| format!("not a valid component: {e:#}"))?;
    let wit_component::DecodedWasm::Component(resolve, world) = decoded else {
        return Err("expected a component, found a WIT package".into());
    };
    let world = &resolve.worlds[world];
    let mut imports = Vec::new();
    for key in world.imports.keys().chain(world.exports.keys()) {
        let name = resolve.name_world_key(key);
        if !name.starts_with("sunbird:plugin/") {
            return Err(format!("component uses {name}, which Sunbird doesn't provide"));
        }
        imports.push(name);
    }
    let needle = b"sunbird:manifest";
    if !bytes.windows(needle.len()).any(|w| w == needle) {
        return Err("manifest section missing".into());
    }
    println!("component OK ({} KB): {}", bytes.len() / 1024, imports.join(", "));
    Ok(())
}

fn test() -> Result<(), String> {
    let mut cmd = cargo();
    cmd.args(["test", "--package", "vinny"]);
    run(cmd)?;
    let path = build()?;
    check(&path)?;
    // Run the real component in wasmtime behind a fake Sunbird.
    let mut cmd = cargo();
    cmd.args(["run", "--quiet", "--package", "harness", "--"]).arg(&path);
    run(cmd)?;
    // And under Vinny's own loader host (no Sunbird).
    let mut cmd = cargo();
    cmd.args(["run", "--quiet", "--release", "--package", "vinny-loader", "--bin", "vinny-loader-check", "--"]).arg(&path);
    run(cmd)?;
    // Vinny's own hook engine: locator and inline hooks.
    let mut cmd = cargo();
    cmd.args(["test", "--quiet", "--release", "--package", "vinny-hook"]);
    run(cmd)
}

fn install(built: &Path) -> Result<(), String> {
    check(built)?;
    let home = env::var_os("HOME").map(PathBuf::from).ok_or("HOME is unset")?;
    if env::consts::OS != "macos" { return Err("Vinny's own loader is macOS-only for now".into()); }
    // Vinny runs on its own loader, not as a Sunbird plugin (Decision D13).
    let mut cmd = cargo();
    cmd.args(["build", "--release", "--package", "vinny-loader", "--package", "vinny-launcher"]);
    run(cmd)?;
    let vinny = home.join("Library/Application Support/Vinny");
    fs::create_dir_all(&vinny).map_err(|e| e.to_string())?;
    let target = root().join("target/release");
    for (from, to) in [(built.to_path_buf(), "vinny.wasm"), (target.join("libvinny_loader.dylib"), "libvinny_loader.dylib"), (target.join("vinny"), "vinny")] {
        fs::copy(&from, vinny.join(to)).map_err(|e| format!("{}: {e}", from.display()))?;
        println!("installed {}", vinny.join(to).display());
    }
    // An older Vinny was a Sunbird plugin: take it out so Sunbird doesn't run it.
    let data = env::var_os("LIBDISCORD_DATA_DIR").map(PathBuf::from).unwrap_or_else(|| home.join("Library/Application Support/libdiscord"));
    for old in ["vinny.wasm", "vinny.js"] {
        let p = data.join("sunbird/plugins").join(old);
        if fs::remove_file(&p).is_ok() { println!("removed {} (Vinny is no longer a Sunbird plugin)", p.display()); }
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
