//! BetterFolders (port of Vencord's, by juby, AutumnVN and Nuckyz): the servers of open folders
//! in a sidebar of their own, and folders that open and close by themselves.
//!
//! The host draws the sidebar and opens and closes folders; which ones is decided here
//! ([`Folders::server_changed`], [`Folders::toggled`]).

use crate::core::{Category, Ctx, FolderIcon, Folders, Opt, OptKind, Plugin};

pub struct BetterFolders;

impl Plugin for BetterFolders {
    fn name(&self) -> &'static str { "BetterFolders" }
    fn description(&self) -> &'static str { "Shows server folders on dedicated sidebar and adds folder related improvements" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("betterFolders") }
    fn options(&self) -> Vec<Opt> {
        let switch = |key, title, description, on| Opt { key, title, description, kind: OptKind::Bool(on) };
        vec![
            switch("sidebar", "Sidebar", "Display servers from folder on dedicated sidebar", true),
            switch("sidebarAnim", "Sidebar Anim", "Animate opening the folder sidebar", true),
            switch("closeAllFolders", "Close All Folders", "Close all folders when selecting a server not in a folder", false),
            switch("closeAllHomeButton", "Close All Home Button", "Close all folders when clicking on the home button", false),
            switch("closeOthers", "Close Others", "Close other folders when opening a folder", false),
            switch("closeServerFolder", "Close Server Folder", "Close folder when selecting a server in that folder", false),
            switch("forceOpen", "Force Open", "Force a folder to open when switching to a server of that folder", false),
            switch("keepIcons", "Keep Icons", "Keep showing guild icons in the primary guild bar folder when it's open in the BetterFolders sidebar", false),
            Opt { key: "showFolderIcon", title: "Show Folder Icon", description: "Show the folder icon above the folder guilds in the BetterFolders sidebar", kind: OptKind::Select {
                options: &[("never", "Never"), ("always", "Always"), ("several", "When more than one folder is expanded")], default: "always" } },
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let on = |key| ctx.config.bool(key);
        let folders = Folders {
            sidebar: on("sidebar"),
            animate: on("sidebarAnim"),
            close_all: on("closeAllFolders"),
            close_all_home: on("closeAllHomeButton"),
            close_others: on("closeOthers"),
            close_own: on("closeServerFolder"),
            force_open: on("forceOpen"),
            keep_icons: on("keepIcons"),
            icon: match ctx.config.str("showFolderIcon") { "never" => FolderIcon::Never, "several" => FolderIcon::Several, _ => FolderIcon::Always },
        };
        ctx.folders(folders)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Runtime, tests::FakeHost};
    use serde_json::json;

    const OFF: Folders = Folders { sidebar: true, animate: true, close_all: false, close_all_home: false, close_others: false, close_own: false, force_open: false, keep_icons: false, icon: FolderIcon::Always };

    const NONE: [u64; 0] = [];

    #[test]
    fn a_server_in_no_folder_closes_all_if_asked() {
        assert_eq!(OFF.server_changed(&[1, 2], None), NONE);
        assert_eq!(Folders { close_all: true, ..OFF }.server_changed(&[1, 2], None), [1, 2]);
        assert_eq!(Folders { close_all: true, ..OFF }.server_changed(&[1, 2], Some(3)), NONE, "a server in a folder closes nothing");
    }

    #[test]
    fn a_servers_own_folder_opens_or_closes() {
        let open = Folders { force_open: true, ..OFF };
        let close = Folders { close_own: true, ..OFF };
        assert_eq!(open.server_changed(&[2], Some(1)), [1]);
        assert_eq!(open.server_changed(&[1], Some(1)), NONE, "open already");
        assert_eq!(close.server_changed(&[1, 2], Some(1)), [1]);
        assert_eq!(close.server_changed(&[2], Some(1)), NONE);
        // Vencord looks at the folder once, before either.
        let both = Folders { force_open: true, close_own: true, ..OFF };
        assert_eq!((both.server_changed(&[], Some(1)), both.server_changed(&[1], Some(1))), (vec![1], vec![1]));
    }

    #[test]
    fn one_folder_at_a_time_if_asked() {
        let one = Folders { close_others: true, ..OFF };
        assert_eq!(OFF.toggled(3, &[1, 2, 3]), NONE);
        assert_eq!(one.toggled(3, &[1, 2, 3]), [1, 2]);
        assert_eq!(one.toggled(3, &[3]), NONE);
        assert_eq!(one.toggled(3, &[1]), NONE, "closing one leaves the only other one open");
        assert_eq!(one.toggled(3, &[1, 2]), [1, 2], "closing one of three closes the others, as in Vencord");
    }

    #[test]
    fn the_folder_icon_in_the_sidebar() {
        let icon = |icon, open| Folders { icon, ..OFF }.shows_icon(open);
        assert_eq!([icon(FolderIcon::Never, 2), icon(FolderIcon::Always, 1), icon(FolderIcon::Several, 1), icon(FolderIcon::Several, 2)], [false, true, false, true]);
    }

    #[test]
    fn the_settings_reach_the_host_and_off_leaves_nothing() {
        // The only plugin there is: it needs no other.
        let mut rt = Runtime::new(vec![Box::new(BetterFolders)]);
        let mut host = FakeHost::default();
        rt.set_enabled(&mut host, "BetterFolders", true);
        let now = |h: &FakeHost| h.folders.values().copied().collect::<Vec<_>>();
        assert_eq!(now(&host), [OFF], "Vencord's defaults");
        for (key, value) in [("sidebar", json!(false)), ("closeOthers", json!(true)), ("showFolderIcon", json!("several"))] { rt.set_option(&mut host, "BetterFolders", key, value); }
        assert_eq!(now(&host), [Folders { sidebar: false, close_others: true, icon: FolderIcon::Several, ..OFF }]);
        rt.set_enabled(&mut host, "BetterFolders", false);
        assert!(host.folders.is_empty() && host.live.is_empty());
    }
}
