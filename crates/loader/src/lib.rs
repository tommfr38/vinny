//! vinny-loader: the library injected into Discord Phoenix by vinny-launcher.
//!
//! Stage 1 (now): prove injection works without Sunbird. On load it writes one line
//! to `Vinny/loader.log` (pid, executable, the address Phoenix's image was loaded at)
//! and does nothing else. It must never crash Discord: everything is best-effort.
//!
//! Next stages: embed wasmtime and run vinny.wasm; locate Phoenix functions by
//! signature (the binary is stripped) and hook them to implement the plugin API.

use std::io::Write;

fn log_dir() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(std::path::Path::new(&home).join("Library/Application Support/Vinny"))
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    /// The main executable's Mach-O header (image 0 may be an inserted library).
    fn _NSGetMachExecuteHeader() -> *const u8;
}

extern "C" fn on_load() {
    // Never let a panic cross into Discord.
    let _ = std::panic::catch_unwind(|| {
        let Some(dir) = log_dir() else { return };
        let _ = std::fs::create_dir_all(&dir);
        let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
        #[cfg(target_os = "macos")]
        // Phoenix is a PIE linked at 0x100000000, so slide = base - that.
        let (base, slide) = unsafe { let b = _NSGetMachExecuteHeader() as usize; (b, b as isize - 0x1_0000_0000) };
        #[cfg(not(target_os = "macos"))]
        let (base, slide) = (0usize, 0isize);
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("loader.log")) {
            let _ = writeln!(f, "{secs} vinny-loader {} loaded in pid {} ({exe}), image base {base:#x}, slide {slide:#x}", env!("CARGO_PKG_VERSION"), std::process::id());
        }
    });
}

// Runs when dyld loads the library, before Discord's main().
#[used]
#[unsafe(link_section = "__DATA,__mod_init_func")]
static ON_LOAD: extern "C" fn() = on_load;
