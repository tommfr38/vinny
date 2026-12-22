//! PlainFolderIcon (port of Vencord's, by botato): a closed folder in the server
//! list shows a plain folder icon in place of its servers' small icons. The host
//! draws it ([`crate::core::Host::plain_folders`]); there are no settings, as in Vencord.

use crate::core::{Category, Ctx, Plugin};

pub struct PlainFolderIcon;

impl Plugin for PlainFolderIcon {
    fn name(&self) -> &'static str { "PlainFolderIcon" }
    fn description(&self) -> &'static str { "Dont show the small guild icons in folders" }
    fn category(&self) -> Category { Category::Appearance }
    fn vencord(&self) -> Option<&'static str> { Some("plainFolderIcon") }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> { ctx.plain_folders() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Runtime, tests::FakeHost};

    #[test]
    fn folders_are_plain_only_while_it_is_on() {
        // The only plugin there is: it needs no other.
        let mut rt = Runtime::new(vec![Box::new(PlainFolderIcon)]);
        let mut host = FakeHost::default();
        rt.start_enabled(&mut host);
        assert!(host.plain_folders.is_empty(), "off until you switch it on");
        for _ in 0..3 {
            rt.set_enabled(&mut host, "PlainFolderIcon", true);
            rt.set_enabled(&mut host, "PlainFolderIcon", true);
            assert!(rt.is_running("PlainFolderIcon"));
            assert_eq!((host.plain_folders.len(), host.live.len()), (1, 1), "asked for once, and for nothing else");
            rt.set_enabled(&mut host, "PlainFolderIcon", false);
            assert!(!rt.is_running("PlainFolderIcon"));
            assert!(host.plain_folders.is_empty() && host.live.is_empty(), "off leaves nothing behind");
        }
    }

    #[test]
    fn it_does_not_run_where_folders_cannot_be_changed() {
        let mut rt = Runtime::new(vec![Box::new(PlainFolderIcon)]);
        let mut host = FakeHost::default();
        host.refuse = true;
        rt.set_enabled(&mut host, "PlainFolderIcon", true);
        assert!(!rt.is_running("PlainFolderIcon") && host.live.is_empty());
    }

    #[test]
    fn no_other_plugin_makes_folders_plain() {
        let mut rt = Runtime::new(crate::plugins::all());
        let mut host = FakeHost::default();
        let names: Vec<&str> = rt.plugins().map(|p| p.name).collect();
        assert!(names.contains(&"PlainFolderIcon"));
        for name in names.iter().filter(|n| **n != "PlainFolderIcon") { rt.set_enabled(&mut host, name, true); }
        assert!(host.plain_folders.is_empty());
        rt.set_enabled(&mut host, "PlainFolderIcon", true);
        assert_eq!(host.plain_folders.len(), 1);
        for name in names.iter().filter(|n| **n != "PlainFolderIcon") { rt.set_enabled(&mut host, name, false); }
        assert_eq!(host.plain_folders.len(), 1, "it stays on without them");
    }
}
