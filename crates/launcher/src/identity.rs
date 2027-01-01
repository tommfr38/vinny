//! Who signs the patched Discord. Discord keeps its sign-in in the keychain, which knows an
//! app by its signature: signed ad hoc, each patch makes a new app, and Discord's next update
//! would sign the user out. So without a Developer ID, this Mac makes a certificate of its own
//! once and keeps using it. It is trusted for nothing and lives in a keychain of its own in
//! Vinny's folder, outside the user's keychains.
use crate::run;
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::process::Command;
use std::fs;

const KEYCHAIN: &str = "vinny.keychain-db";
const PASSWORD: &str = "password";
const CERTIFICATE: &str = "certificate.pem";

/// Openssl's settings for a certificate that can only sign code.
const REQUEST: &str = "[req]\ndistinguished_name=name\nx509_extensions=use\nprompt=no\n[name]\nCN=Vinny on this Mac\n\
                       [use]\nbasicConstraints=critical,CA:false\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=critical,codeSigning\n";

/// What `codesign` needs to sign as the same app every time.
pub fn codesign_args(vinny: &Path) -> Vec<String> {
    let sign = |who: String| vec!["--sign".to_string(), who];
    if let Some(identity) = developer_id() { return sign(identity); }
    own(&vinny.join("signing")).unwrap_or_else(|e| {
        eprintln!("vinny: couldn't make a certificate, so Discord may ask you to sign in after each update ({e})");
        sign("-".into())
    })
}

/// The SHA-1 of the first "Developer ID Application" signing identity, if any.
fn developer_id() -> Option<String> {
    let out = Command::new("/usr/bin/security").args(["find-identity", "-v", "-p", "codesigning"]).output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines()
        .find(|l| l.contains("\"Developer ID Application:"))
        .and_then(|l| l.split_whitespace().nth(1).map(str::to_owned))
}

fn security(args: &[&str], keychain: &Path) -> Result<(), String> {
    // Not `run`'s message: it would repeat the keychain's password.
    let out = Command::new("/usr/bin/security").args(args).arg(keychain).output().map_err(|e| format!("security: {e}"))?;
    if out.status.success() { Ok(()) } else { Err(format!("security {} failed", args[0])) }
}

/// This Mac's own certificate in `dir`, made the first time.
fn own(dir: &Path) -> Result<Vec<String>, String> {
    if !dir.join(CERTIFICATE).exists() {
        let new = dir.with_extension(format!("new-{}", std::process::id()));
        let _ = fs::remove_dir_all(&new);
        let made = make(&new).and_then(|()| {
            // Left from a try that was cut short: without its certificate it signs nothing.
            let _ = fs::remove_dir_all(dir);
            fs::rename(&new, dir).map_err(|e| e.to_string())
        });
        if made.is_err() { let _ = fs::remove_dir_all(&new); }
        made?;
    }
    let keychain = dir.join(KEYCHAIN);
    let password = fs::read_to_string(dir.join(PASSWORD)).map_err(|e| e.to_string())?;
    security(&["unlock-keychain", "-p", &password], &keychain)?;
    let out = Command::new("/usr/bin/openssl").args(["x509", "-noout", "-fingerprint", "-sha1", "-in"]).arg(dir.join(CERTIFICATE)).output().map_err(|e| e.to_string())?;
    let sha1: String = String::from_utf8_lossy(&out.stdout).split_once('=').map(|(_, h)| h.chars().filter(char::is_ascii_hexdigit).collect()).unwrap_or_default();
    if sha1.len() != 40 { return Err("the certificate can't be read".into()); }
    Ok(vec!["--keychain".into(), keychain.to_str().ok_or("your home folder's name isn't readable text")?.into(), "--sign".into(), sha1])
}

fn make(dir: &Path) -> Result<(), String> {
    let text = |e: std::io::Error| e.to_string();
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(text)?;
    let write = |name: &str, what: &str| fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(dir.join(name)).and_then(|mut f| f.write_all(what.as_bytes())).map_err(text);
    let mut random = [0u8; 24];
    fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut random)).map_err(text)?;
    let password: String = random.iter().map(|b| format!("{b:02x}")).collect();
    write(PASSWORD, &password)?;
    write("request", REQUEST)?;
    let (key, certificate, both, keychain) = (dir.join("key.pem"), dir.join("new.pem"), dir.join("both.p12"), dir.join(KEYCHAIN));
    let openssl = || Command::new("/usr/bin/openssl");
    run(openssl().args(["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "7300", "-config"]).arg(dir.join("request")).arg("-keyout").arg(&key).arg("-out").arg(&certificate))?;
    run(openssl().args(["pkcs12", "-export", "-passout"]).arg(format!("file:{}", dir.join(PASSWORD).display())).arg("-inkey").arg(&key).arg("-in").arg(&certificate).arg("-out").arg(&both))?;
    security(&["create-keychain", "-p", &password], &keychain)?;
    // Never locks by itself.
    security(&["set-keychain-settings"], &keychain)?;
    security(&["import", both.to_str().ok_or("your home folder's name isn't readable text")?, "-P", &password, "-T", "/usr/bin/codesign", "-k"], &keychain)?;
    // Lets codesign use the key without asking the user.
    security(&["set-key-partition-list", "-S", "apple-tool:,apple:", "-s", "-k", &password], &keychain)?;
    for used in [key, both, dir.join("request")] { fs::remove_file(used).map_err(text)?; }
    // Last: with it here, all the rest is too.
    fs::rename(certificate, dir.join(CERTIFICATE)).map_err(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn two_builds_signed_on_this_mac_are_the_same_app() {
        let keychains = || Command::new("/usr/bin/security").arg("list-keychains").output().unwrap().stdout;
        let before = keychains();
        let root = std::env::temp_dir().join(format!("vinny identity {}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        // As if making it had been cut short.
        fs::create_dir_all(root.join("signing")).unwrap();
        let app = |name: &str, from: &str| {
            let app = root.join(name);
            fs::write(&app, fs::read(from).unwrap()).unwrap();
            fs::set_permissions(&app, fs::Permissions::from_mode(0o755)).unwrap();
            run(Command::new("/usr/bin/codesign").args(["--force", "--identifier", "com.example.vinny-test"]).args(own(&root.join("signing")).unwrap()).arg(&app)).unwrap();
            run(Command::new("/usr/bin/codesign").arg("--verify").arg(&app)).unwrap();
            let out = Command::new("/usr/bin/codesign").args(["-d", "-r-"]).arg(&app).output().unwrap();
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        let (one, two) = (app("one", "/usr/bin/true"), app("two", "/usr/bin/false"));
        assert!(one.contains("certificate leaf") && one == two, "{one} / {two}");
        for secret in ["key.pem", "both.p12", "request"] { assert!(!root.join("signing").join(secret).exists()); }
        assert_eq!(fs::metadata(root.join("signing")).unwrap().permissions().mode() & 0o77, 0, "only its user may look");
        assert_eq!(keychains(), before, "the user's list of keychains is left alone");
        let _ = Command::new("/usr/bin/security").arg("delete-keychain").arg(root.join("signing").join(KEYCHAIN)).output();
        fs::remove_dir_all(&root).unwrap();
    }
}
