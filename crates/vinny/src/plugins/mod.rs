//! Every built-in plugin. Add new ones to `all()`.

pub mod account_age;
pub mod anonymise_file_names;
pub mod better_folders;
pub mod better_sessions;
pub mod bigger_stream_preview;
pub mod blur_nsfw;
pub mod call_timer;
pub mod clear_urls;
pub mod copy_emoji_markdown;
pub mod copy_user_urls;
pub mod custom_rpc;
pub mod dearrow;
pub mod fake_nitro;
pub mod link_transform;
pub mod loading_quotes;
pub mod force_owner_crown;
pub mod friend_invites;
pub mod game_activity_toggle;
pub mod gif_provider_switcher;
pub mod member_count;
pub mod message_click_actions;
pub mod message_latency;
pub mod message_logger;
pub mod mutual_group_dms;
pub mod new_guild_settings;
pub mod no_blocked_messages;
pub mod no_profile_themes;
pub mod no_reply_mention;
pub mod permissions_viewer;
pub mod pin_dms;
pub mod plain_folder_icon;
pub mod platform_indicators;
pub mod profiles;
pub mod quick_mention;
pub mod read_all_notifications;
pub mod relationship_notifier;
pub mod replace_google_search;
pub mod reverse_image_search;
pub mod review_db;
pub mod send_timestamps;
pub mod server_info;
pub mod server_list_indicators;
pub mod show_connections;
pub mod shiki_codeblocks;
pub mod show_hidden_channels;
pub mod show_me_your_name;
pub mod show_timeout_duration;
pub mod silent_message_toggle;
pub mod silent_typing;
pub mod spotify_share_commands;
pub mod sticker_gif;
pub mod text_replace;
pub mod tweaks;
pub mod translate;
pub mod translate_languages;
pub mod typing_indicator;
pub mod unindent;
pub mod unsuppress_embeds;
pub mod user_messages_pronouns;
pub mod valid_user;
pub mod view_raw;
pub mod view_icons;
pub mod who_reacted;

use crate::core::Plugin;

pub fn all() -> Vec<Box<dyn Plugin>> {
    let mut plugins: Vec<Box<dyn Plugin>> = vec![
        Box::new(account_age::AccountAge),
        Box::new(anonymise_file_names::AnonymiseFileNames),
        Box::new(better_sessions::BetterSessions::default()),
        Box::new(friend_invites::FriendInvites),
        Box::new(shiki_codeblocks::ShikiCodeblocks),
        Box::new(copy_emoji_markdown::CopyEmojiMarkdown),
        Box::new(spotify_share_commands::SpotifyShareCommands::default()),
        Box::new(bigger_stream_preview::BiggerStreamPreview::default()),
        Box::new(call_timer::CallTimer::default()),
        Box::new(game_activity_toggle::GameActivityToggle),
        Box::new(gif_provider_switcher::GifProviderSwitcher),
        Box::new(server_list_indicators::ServerListIndicators),
        Box::new(permissions_viewer::PermissionsViewer::default()),
        Box::new(member_count::MemberCount::default()),
        Box::new(message_latency::MessageLatency::default()),
        Box::new(show_timeout_duration::ShowTimeoutDuration::default()),
        Box::new(typing_indicator::TypingIndicator::default()),
        Box::new(mutual_group_dms::MutualGroupDms::default()),
        Box::new(read_all_notifications::ReadAllNotifications),
        Box::new(force_owner_crown::ForceOwnerCrown::default()),
        Box::new(replace_google_search::ReplaceGoogleSearch),
        Box::new(show_connections::ShowConnections::default()),
        Box::new(user_messages_pronouns::UserMessagesPronouns::default()),
        Box::new(fake_nitro::FakeNitro),
        Box::new(valid_user::ValidUser::default()),
        Box::new(dearrow::Dearrow::default()),
        Box::new(blur_nsfw::BlurNsfw::default()),
        Box::new(no_profile_themes::NoProfileThemes),
        Box::new(new_guild_settings::NewGuildSettings::default()),
        Box::new(message_logger::MessageLogger::default()),
        Box::new(no_blocked_messages::NoBlockedMessages::default()),
        Box::new(translate::Translate),
        Box::new(plain_folder_icon::PlainFolderIcon),
        Box::new(better_folders::BetterFolders),
        Box::new(show_hidden_channels::ShowHiddenChannels),
        Box::new(pin_dms::PinDms),
        Box::new(loading_quotes::LoadingQuotes),
        Box::new(platform_indicators::PlatformIndicators::default()),
        Box::new(silent_message_toggle::SilentMessageToggle),
        Box::new(show_me_your_name::ShowMeYourName),
        Box::new(send_timestamps::SendTimestamps),
        Box::new(unsuppress_embeds::UnsuppressEmbeds),
        Box::new(relationship_notifier::RelationshipNotifier::default()),
        Box::new(reverse_image_search::ReverseImageSearch),
        Box::new(review_db::ReviewDb),
        Box::new(message_click_actions::MessageClickActions),
        Box::new(server_info::ServerInfo),
        Box::new(clear_urls::ClearUrls),
        Box::new(copy_user_urls::CopyUserUrls),
        Box::new(custom_rpc::CustomRpc::default()),
        Box::new(no_reply_mention::NoReplyMention),
        Box::new(quick_mention::QuickMention),
        Box::new(silent_typing::SilentTyping),
        Box::new(text_replace::TextReplace::default()),
        Box::new(unindent::Unindent),
        Box::new(view_raw::ViewRaw),
        Box::new(view_icons::ViewIcons),
        Box::new(who_reacted::WhoReacted),
    ];
    plugins.extend(tweaks::all().into_iter().map(|t| Box::new(t) as Box<dyn Plugin>));
    plugins.extend(tweaks::sets().into_iter().map(|t| Box::new(t) as Box<dyn Plugin>));
    plugins.extend(tweaks::numbers().into_iter().map(|t| Box::new(t) as Box<dyn Plugin>));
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
