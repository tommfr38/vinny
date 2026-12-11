//! Every built-in plugin. Add new ones to `all()`.

pub mod account_age;
pub mod clear_urls;
pub mod copy_user_urls;
pub mod no_reply_mention;
pub mod quick_mention;
pub mod silent_typing;
pub mod text_replace;
pub mod tweaks;
pub mod unindent;
pub mod view_raw;

use crate::core::Plugin;

pub fn all() -> Vec<Box<dyn Plugin>> {
    let mut plugins: Vec<Box<dyn Plugin>> = vec![
        Box::new(account_age::AccountAge),
        Box::new(clear_urls::ClearUrls),
        Box::new(copy_user_urls::CopyUserUrls),
        Box::new(no_reply_mention::NoReplyMention),
        Box::new(quick_mention::QuickMention),
        Box::new(silent_typing::SilentTyping),
        Box::new(text_replace::TextReplace::default()),
        Box::new(unindent::Unindent),
        Box::new(view_raw::ViewRaw),
    ];
    plugins.extend(tweaks::all().into_iter().map(|t| Box::new(t) as Box<dyn Plugin>));
    plugins.sort_by_key(|p| p.name().to_ascii_lowercase());
    plugins
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_are_unique() {
        let all = super::all();
        let mut names: Vec<_> = all.iter().map(|p| p.name()).collect();
        names.dedup();
        assert_eq!(names.len(), all.len());
    }
}
