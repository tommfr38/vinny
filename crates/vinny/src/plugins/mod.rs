//! Every built-in plugin. Add new ones to `all()`.

pub mod account_panel_server_profile;
pub mod add_attachments;
pub mod sort_friend_requests;
pub mod auto_dnd_while_playing;
pub mod ignore_activities;
pub mod expression_manager;
pub mod fake_profile_themes;
pub mod always_animate;
pub mod better_youtube_embeds;
pub mod account_age;
pub mod anonymise_file_names;
pub mod better_folders;
pub mod better_sessions;
pub mod blur_nsfw;
pub mod call_timer;
pub mod character_counter;
pub mod clear_urls;
pub mod copy_emoji_markdown;
pub mod copy_file_contents;
pub mod copy_user_urls;
pub mod custom_idle;
pub mod custom_rpc;
pub mod dearrow;
pub mod direct_file_download;
pub mod fake_nitro;
pub mod link_transform;
pub mod loading_quotes;
pub mod friend_invites;
pub mod game_activity_toggle;
pub mod gif_provider_switcher;
pub mod member_count;
pub mod message_click_actions;
pub mod message_latency;
pub mod message_logger;
pub mod music_rich_presence;
pub mod new_guild_settings;
pub mod no_blocked_messages;
pub mod no_profile_themes;
pub mod no_reply_mention;
pub mod no_server_emojis;
pub mod quick_reply;
pub mod full_search_context;
pub mod custom_commands;
pub mod edit_users;
pub mod reply_timestamp;
pub mod permissions_viewer;
pub mod mention_avatars;
pub mod petpet;
pub mod role_color_everywhere;
pub mod pin_dms;
pub mod plain_folder_icon;
pub mod quick_mention;
pub mod hide_media;
pub mod image_link;
pub mod image_filename;
pub mod image_zoom;
pub mod fix_images_quality;
pub mod read_all_notifications;
pub mod relationship_notifier;
pub mod replace_google_search;
pub mod reverse_image_search;
pub mod review_db;
pub mod secret_ringtone;
pub mod better_gif_alt_text;
pub mod message_link_embeds;
pub mod send_timestamps;
pub mod server_info;
pub mod server_list_indicators;
pub mod show_connections;
pub mod shiki_codeblocks;
pub mod show_hidden_channels;
pub mod show_hidden_things;
pub mod show_me_your_name;
pub mod irc_colors;
pub mod show_timeout_duration;
pub mod silent_message_toggle;
pub mod silent_typing;
pub mod spotify_controls;
pub mod spotify_share_commands;
pub mod sticker_gif;
pub mod text_replace;
pub mod super_reaction_tweaks;
pub mod tweaks;
pub mod translate;
pub mod translate_languages;
pub mod typing_indicator;
pub mod typing_tweaks;
pub mod unindent;
pub mod unsuppress_embeds;
pub mod user_messages_pronouns;
pub mod better_role_context;
pub mod better_role_dot;
pub mod open_in_app;
pub mod one_ping_per_dm;
pub mod keep_current_channel;
pub mod streamer_mode_on_stream;
pub mod valid_reply;
pub mod valid_user;
pub mod vc_narrator;
pub mod view_raw;
pub mod voice_download;
pub mod picture_in_picture;
pub mod view_icons;
pub mod who_reacted;
pub mod volume_booster;
pub mod voice_messages;

use crate::core::Plugin;

pub fn all() -> Vec<Box<dyn Plugin>> {
    let mut plugins: Vec<Box<dyn Plugin>> = vec![
        Box::new(voice_download::VoiceDownload),
        Box::new(picture_in_picture::PictureInPicture),
        Box::new(image_link::ImageLink),
        Box::new(image_filename::ImageFilename),
        Box::new(fix_images_quality::FixImagesQuality),
        Box::new(direct_file_download::DirectFileDownload),
        Box::new(copy_file_contents::CopyFileContents),
        Box::new(account_age::AccountAge),
        Box::new(anonymise_file_names::AnonymiseFileNames),
        Box::new(better_sessions::BetterSessions::default()),
        Box::new(friend_invites::FriendInvites),
        Box::new(shiki_codeblocks::ShikiCodeblocks),
        Box::new(copy_emoji_markdown::CopyEmojiMarkdown),
        Box::new(spotify_share_commands::SpotifyShareCommands::default()),
        Box::new(spotify_controls::SpotifyControls),
        Box::new(call_timer::CallTimer),
        Box::new(character_counter::CharacterCounter),
        Box::new(game_activity_toggle::GameActivityToggle),
        Box::new(gif_provider_switcher::GifProviderSwitcher),
        Box::new(server_list_indicators::ServerListIndicators),
        Box::new(permissions_viewer::PermissionsViewer),
        Box::new(member_count::MemberCount),
        Box::new(message_latency::MessageLatency),
        Box::new(show_timeout_duration::ShowTimeoutDuration),
        Box::new(show_hidden_things::ShowHiddenThings),
        Box::new(typing_indicator::TypingIndicator),
        Box::new(super_reaction_tweaks::SuperReactionTweaks),
        Box::new(account_panel_server_profile::AccountPanelServerProfile),
        Box::new(add_attachments::AddAttachments),
        Box::new(sort_friend_requests::SortFriendRequests),
        Box::new(auto_dnd_while_playing::AutoDndWhilePlaying),
        Box::new(ignore_activities::IgnoreActivities),
        Box::new(expression_manager::ExpressionManager),
        Box::new(fake_profile_themes::FakeProfileThemes),
        Box::new(always_animate::AlwaysAnimate),
        Box::new(typing_tweaks::TypingTweaks),
        Box::new(read_all_notifications::ReadAllNotifications),
        Box::new(replace_google_search::ReplaceGoogleSearch),
        Box::new(show_connections::ShowConnections),
        Box::new(user_messages_pronouns::UserMessagesPronouns),
        Box::new(fake_nitro::FakeNitro),
        Box::new(valid_user::ValidUser),
        Box::new(valid_reply::ValidReply),
        Box::new(better_role_context::BetterRoleContext),
        Box::new(better_role_dot::BetterRoleDot),
        Box::new(open_in_app::OpenInApp),
        Box::new(one_ping_per_dm::OnePingPerDm),
        Box::new(keep_current_channel::KeepCurrentChannel),
        Box::new(streamer_mode_on_stream::StreamerModeOnStream),
        Box::new(vc_narrator::VcNarrator),
        Box::new(dearrow::Dearrow),
        Box::new(blur_nsfw::BlurNsfw),
        Box::new(no_profile_themes::NoProfileThemes),
        Box::new(new_guild_settings::NewGuildSettings),
        Box::new(message_logger::MessageLogger::default()),
        Box::new(no_blocked_messages::NoBlockedMessages),
        Box::new(translate::Translate),
        Box::new(plain_folder_icon::PlainFolderIcon),
        Box::new(better_folders::BetterFolders),
        Box::new(show_hidden_channels::ShowHiddenChannels),
        Box::new(mention_avatars::MentionAvatars),
        Box::new(petpet::Petpet),
        Box::new(role_color_everywhere::RoleColorEverywhere),
        Box::new(pin_dms::PinDms),
        Box::new(loading_quotes::LoadingQuotes),
        Box::new(silent_message_toggle::SilentMessageToggle),
        Box::new(show_me_your_name::ShowMeYourName),
        Box::new(irc_colors::IrcColors),
        Box::new(send_timestamps::SendTimestamps),
        Box::new(unsuppress_embeds::UnsuppressEmbeds),
        Box::new(relationship_notifier::RelationshipNotifier::default()),
        Box::new(reverse_image_search::ReverseImageSearch),
        Box::new(review_db::ReviewDb),
        Box::new(message_click_actions::MessageClickActions),
        Box::new(server_info::ServerInfo),
        Box::new(clear_urls::ClearUrls),
        Box::new(copy_user_urls::CopyUserUrls),
        Box::new(custom_idle::CustomIdle),
        Box::new(custom_rpc::CustomRpc::default()),
        Box::new(music_rich_presence::MusicRichPresence),
        Box::new(no_reply_mention::NoReplyMention),
        Box::new(no_server_emojis::NoServerEmojis),
        Box::new(quick_reply::QuickReply),
        Box::new(full_search_context::FullSearchContext),
        Box::new(custom_commands::CustomCommands),
        Box::new(edit_users::EditUsers),
        Box::new(reply_timestamp::ReplyTimestamp),
        Box::new(hide_media::HideMedia),
        Box::new(quick_mention::QuickMention),
        Box::new(silent_typing::SilentTyping),
        Box::new(text_replace::TextReplace::default()),
        Box::new(unindent::Unindent),
        Box::new(view_raw::ViewRaw),
        Box::new(view_icons::ViewIcons),
        Box::new(who_reacted::WhoReacted),
        Box::new(volume_booster::VolumeBooster),
        Box::new(voice_messages::VoiceMessages),
        Box::new(secret_ringtone::SecretRingTone),
        Box::new(better_gif_alt_text::BetterGifAltText),
        Box::new(message_link_embeds::MessageLinkEmbeds),
        Box::new(image_zoom::ImageZoom),
        Box::new(better_youtube_embeds::BetterYouTubeEmbeds),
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
