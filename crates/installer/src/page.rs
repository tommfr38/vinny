//! What the window shows: one page per [`Screen`], in the website's style.

/// What a button asks for. In the page it is a link to `vinny:<name>`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action { Install, Uninstall, Open, Folder, Settings }

const ACTIONS: [(Action, &str); 5] = [(Action::Install, "install"), (Action::Uninstall, "uninstall"), (Action::Open, "open"), (Action::Folder, "folder"), (Action::Settings, "settings")];

impl Action {
    pub fn from_link(link: &str) -> Option<Self> {
        let name = link.strip_prefix("vinny:")?;
        ACTIONS.iter().find(|(_, n)| *n == name).map(|(a, _)| *a)
    }
    fn name(self) -> &'static str { ACTIONS.iter().find(|(a, _)| *a == self).map_or("", |(_, n)| n) }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Screen {
    Start { installed: bool },
    Working(Action),
    Installed,
    Uninstalled,
    /// Discord has to be quit before it can start with Vinny.
    QuitFirst,
    /// macOS kept Vinny out of Discord's folder during this action. Choosing the folder lets it in.
    ChooseFolder(Action),
    /// It still does after that.
    NotAllowed(Action),
    Failed(Action, String),
}

impl Screen {
    /// The heading, the text under it (HTML), and the buttons, the main one first.
    fn content(&self) -> (&'static str, String, Vec<(Action, &'static str)>) {
        use Action::*;
        match self {
            Screen::Start { installed: false } => (
                "Client mod for Discord Phoenix",
                "<p>Vinny adds plugins and themes to Discord's native desktop client. You need Discord Phoenix on this Mac.</p>\
                 <p>Client mods are against Discord's Terms of Service. Use at your own risk.</p>".into(),
                vec![(Install, "Install")],
            ),
            Screen::Start { installed: true } => (
                "Vinny is installed",
                "<p>Install again to repair Vinny or to put this version in. Uninstalling gives you Discord's own Phoenix back. Your settings stay either way.</p>".into(),
                vec![(Install, "Install again"), (Uninstall, "Uninstall")],
            ),
            Screen::Working(Uninstall) => ("Uninstalling Vinny", "<p>Putting Discord's own Phoenix back.</p>".into(), vec![]),
            Screen::Working(Open) => ("Opening Discord", "<p>This takes a few seconds.</p>".into(), vec![]),
            Screen::Working(_) => ("Installing Vinny", "<p>Saving a copy of Discord's Phoenix, then putting Vinny in it.</p>".into(), vec![]),
            Screen::Installed => (
                "Vinny is installed",
                "<p>Discord may ask you to sign in again. You'll find Vinny in Discord's settings. Plugins are off until you turn them on.</p>".into(),
                vec![(Open, "Open Discord")],
            ),
            Screen::Uninstalled => (
                "Vinny is uninstalled",
                "<p>Discord's own Phoenix is back. If Discord is open, restart it.</p>\
                 <p>Your settings and Vinny's copies of Discord are still in Library/Application Support/Vinny. You can delete that folder.</p>".into(),
                vec![(Install, "Install again")],
            ),
            Screen::QuitFirst => (
                "Quit Discord first",
                "<p>Discord is still open without the new Vinny. Quit it with Cmd+Q, then open it here.</p>".into(),
                vec![(Open, "Open Discord")],
            ),
            Screen::ChooseFolder(_) => (
                "Let Vinny into Discord's folder",
                "<p>macOS protects that folder until you choose it yourself. It is already open in the next window: press Allow there.</p>".into(),
                vec![(Folder, "Choose the folder")],
            ),
            Screen::NotAllowed(action) => (
                "macOS needs your OK",
                "<p>macOS still protects Discord's folder. In System Settings, under Full Disk Access, turn on Vinny Installer, then open the installer again.</p>\
                 <p>You can turn it off again afterwards.</p>".into(),
                vec![(Settings, "Open System Settings"), (*action, "Try again")],
            ),
            Screen::Failed(action, error) => (
                match action { Uninstall => "Vinny couldn't be uninstalled", Open => "Discord couldn't be opened", _ => "Vinny couldn't be installed" },
                format!("<p class=\"error\">{}</p>", escape(error)),
                vec![(*action, "Try again")],
            ),
        }
    }

    /// Whether this screen has a button for `action`.
    pub fn offers(&self, action: Action) -> bool { self.content().2.iter().any(|(a, _)| *a == action) }

    pub fn html(&self) -> String {
        let (title, text, buttons) = self.content();
        let buttons: String = buttons.iter().enumerate()
            .map(|(i, (action, label))| format!("<a role=\"button\" href=\"vinny:{}\"{}>{label}</a>", action.name(), if i == 0 { " class=\"main\"" } else { "" }))
            .collect();
        let below = if buttons.is_empty() { "<div class=\"bar\" role=\"progressbar\" aria-label=\"Working\"><i></i></div>".into() } else { format!("<div class=\"buttons\">{buttons}</div>") };
        format!(
            "<!DOCTYPE html><html lang=\"en\"><meta charset=\"utf-8\"><title>{title}</title><style>{}</style>\
             <main><img alt=\"Vinny\" src=\"data:image/png;base64,{}\"><div role=\"status\"><h1>{title}</h1>{text}{below}</div></main>\
             <footer><p>Vinny isn't affiliated with or endorsed by Discord Inc.</p><span>Version {}</span></footer></html>",
            include_str!("page.css"),
            vinny::util::base64(include_bytes!("../../../icons/out/vinny-wordmark-560.png")),
            env!("CARGO_PKG_VERSION"),
        )
    }
}

fn escape(text: &str) -> String { text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;") }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_only_does_what_its_buttons_say() {
        for (action, name) in ACTIONS { assert_eq!(Action::from_link(&format!("vinny:{name}")), Some(action)); }
        for link in ["https://example.com", "vinny:", "vinny:format", "about:blank"] { assert_eq!(Action::from_link(link), None); }
        assert!(!Screen::Start { installed: false }.offers(Action::Uninstall));
        assert!(ACTIONS.iter().all(|(a, _)| !Screen::Working(Action::Install).offers(*a)), "nothing can be pressed twice");
        assert!(Screen::NotAllowed(Action::Uninstall).offers(Action::Uninstall), "try again repeats what failed");
    }

    #[test]
    fn an_error_is_shown_as_text() {
        let html = Screen::Failed(Action::Install, "<a href=vinny:uninstall> & more".into()).html();
        assert!(html.contains("&lt;a href=vinny:uninstall&gt; &amp; more") && !html.contains("<a href=vinny"));
    }
}
