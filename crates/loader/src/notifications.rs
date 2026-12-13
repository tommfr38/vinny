//! Bottom-right notifications shared by plugins and the updater. Only the
//! updater can create a restart action. Nothing here logs message contents.
use std::time::Duration;

#[cfg(target_os = "macos")]
#[path = "notifications/mac.rs"]
mod mac;
#[cfg(target_os = "macos")]
use mac::post;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Update { Available, Installed }

#[derive(Debug)]
struct Notice {
    title: String,
    body: Option<String>,
    timeout: Option<Duration>,
    update: Option<Update>,
}

pub fn plugin(title: String, body: Option<String>, timeout: Option<Duration>) {
    post(Notice { title, body, timeout, update: None });
}

pub fn update(update: Update) {
    let (title, body) = match update {
        Update::Available => ("A Vinny update is available", "Open Vinny Settings → Updater to install it."),
        Update::Installed => ("Vinny has updated!", "Click me to restart"),
    };
    post(Notice {
        title: title.into(),
        body: Some(body.into()),
        timeout: None,
        update: Some(update),
    });
}

#[cfg(not(target_os = "macos"))]
fn post(_: Notice) {}
