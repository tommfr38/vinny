//! Vencord's ReviewDB: read and write reviews of users and servers (reviewdb.mantikafasi.dev).
//! What ReviewDB's API says and is asked, with no Discord and no network in it.
//! The I/O is the loader's `review_api.rs`. Names, ids and review text are never logged (D15).

use serde_json::{json, Value};

use crate::core::{Category as Section, Ctx, Opt, OptKind, Plugin};

/// Who is reviewed. The name is only drawn, never logged (D15).
#[derive(Clone, PartialEq, Eq)]
pub struct Subject { pub id: u64, pub name: String, pub server: bool }

/// The plugin's settings, as the host needs them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown { pub notify: bool, pub warning: bool, pub hide_timestamps: bool, pub hide_blocked: bool }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { User, Server, Support, System }

#[derive(Clone, PartialEq, Eq)]
pub struct Badge { pub name: String, pub icon: String, pub link: Option<String> }

#[derive(Clone, PartialEq, Eq)]
pub struct Author { pub discord: u64, pub username: String, pub picture: Option<String>, pub badges: Vec<Badge> }

/// `vote`: yours, up or down.
#[derive(Clone, PartialEq, Eq)]
pub struct Review { pub id: i64, pub comment: String, pub score: i64, pub timestamp: i64, pub kind: Kind, pub author: Author, pub vote: Option<bool> }

/// One page of reviews (at most [`PER_PAGE`]).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Page { pub message: String, pub reviews: Vec<Review>, pub count: u64, pub opted_out: bool }

#[derive(Clone, PartialEq, Eq)]
pub struct Notice { pub id: i64, pub title: String, pub content: String, pub ban: bool }

/// ReviewDB's record of you.
#[derive(Clone, PartialEq, Eq)]
pub struct Account { pub discord: u64, pub admin: bool, pub blocked: Vec<u64>, pub last_review: i64, pub notice: Option<Notice> }

/// The card on a profile.
#[derive(Clone, PartialEq, Eq)]
pub enum Summary { Loading, Ready(Page), Failed }

/// Vencord's `REVIEWS_PER_PAGE`.
pub const PER_PAGE: u64 = 50;

/// What ReviewDB is asked.
#[derive(Clone, PartialEq, Eq)]
pub enum Call {
    /// Page 1 is the first. With your votes on them, if you are logged in.
    Reviews { of: u64, page: u64 },
    Write { of: u64, comment: String },
    Delete { review: i64 },
    Report { review: i64 },
    /// `None` takes your vote back.
    Vote { review: i64, up: Option<bool> },
    Block { user: u64, on: bool },
    Blocked,
    Me,
    ReadNotice { id: i64 },
}

#[derive(Clone, PartialEq, Eq)]
pub enum Answer {
    Page(Page),
    Blocked(Vec<Author>),
    Me(Account),
    /// Done, with ReviewDB's own words if it had any.
    Done(Option<String>),
}

/// Vencord's `API_URL`. The token is sent nowhere else.
pub const BASE: &str = "https://manti.vendicated.dev/api/reviewdb";
/// Where ReviewDB's sign-in comes back to (Vencord's `redirectUri`).
pub const AUTH_URL: &str = "https://manti.vendicated.dev/api/reviewdb/auth";

/// The keys of the settings buttons, which the host matches on.
pub const AUTHORIZE: &str = "authorize";
pub const MANAGE_BLOCKED: &str = "manageBlockedUsers";
pub const SUPPORT: &str = "supportReviewDb";
pub const WEBSITE: &str = "reviewDbWebsite";
pub const SERVER: &str = "reviewDbServer";
const NOTIFY: &str = "notifyReviews";
const WARNING: &str = "showWarning";
const HIDE_TIMESTAMPS: &str = "hideTimestamps";
const HIDE_BLOCKED: &str = "hideBlockedUsers";

/// Where the buttons go. Vencord appends the token to the website and appeal addresses (`/api/redirect?token=`);
/// Vinny never puts it in an address, where browsers keep it.
pub const SUPPORT_URL: &str = "https://github.com/sponsors/mantikafasi";
pub const WEBSITE_URL: &str = "https://reviewdb.mantikafasi.dev";
pub const APPEAL_URL: &str = "https://reviewdb.mantikafasi.dev/dashboard/appeal";
pub const SERVER_INVITE: &str = "eWPBSbvznt";

/// Vencord's words.
pub const NETWORK_ERROR: &str = "Network error: Failed to connect to ReviewDB.";
pub const TOO_FAST: &str = "You are sending requests too fast. Wait a few seconds and try again.";
pub const FETCH_ERROR: &str = "An Error occured while fetching reviews. Please try again later.";
pub const AUTH_ERROR: &str = "An error occured while authorizing";
pub const LOGGED_IN: &str = "Successfully logged in!";
pub const NEW_REVIEWS: &str = "You have new reviews on your profile!";
pub const AUTHORIZE_TO_ADD: &str = "Please authorize to add a review.";
pub const AUTHORIZE_TO_VOTE: &str = "Please authorize to vote on reviews.";
pub const NOT_LOGGED_IN: &str = "You must be logged in to perform this action!";
pub const OWN_VOTE: &str = "You cannot vote on your own review.";
pub const OPENING_AUTHORIZATION: &str = "Opening authorization window...";
pub const NO_BLOCKED: &str = "No blocked users.";
pub const BLOCKED_LOGGED_OUT: &str = "You are not logged into ReviewDB!";
pub const CARD_TITLE: &str = "User Reviews";
pub const OPTED_OUT: &str = "User opted out";
pub const NO_REVIEWS: &str = "No reviews yet";

/// The picture of the review Vencord makes up for a failed fetch.
const ERROR_PICTURE: &str = "https://cdn.discordapp.com/avatars/1134864775000629298/3f87ad315b32ee464d84f1270c8d1b37.png?size=256&format=webp&quality=lossless";
const BOT: u64 = 1134864775000629298;
/// `showWarning` off, as ReviewDB's `flags`.
const WARNING_FLAG: u64 = 2;
/// The card asks for this many.
const CARD_LIMIT: u64 = 4;

fn reviews_path(of: u64, offset: u64, limit: u64, warning: bool) -> String {
    let flags = if warning { String::new() } else { format!("flags={WARNING_FLAG}&") };
    let offset = if offset == 0 { String::new() } else { format!("offset={offset}&") };
    format!("/users/{of}/reviews?{flags}{offset}limit={limit}")
}

/// The card's request: four reviews, no votes, no token.
pub fn card_request(of: u64, warning: bool) -> (&'static str, String, Option<String>) { ("GET", reviews_path(of, 0, CARD_LIMIT, warning), None) }
/// Your votes on the reviews of `of`, asked beside [`Call::Reviews`] when logged in.
pub fn votes_request(of: u64) -> (&'static str, String, Option<String>) { ("GET", format!("/users/{of}/reviews/votes"), None) }

/// Method, path after [`BASE`], and JSON body.
pub fn request(call: &Call, warning: bool) -> (&'static str, String, Option<String>) {
    let body = |v: Value| Some(v.to_string());
    match call {
        Call::Reviews { of, page } => ("GET", reviews_path(*of, page.saturating_sub(1).saturating_mul(PER_PAGE), PER_PAGE, warning), None),
        Call::Write { of, comment } => ("PUT", format!("/users/{of}/reviews"), body(json!({ "userid": of.to_string(), "comment": comment }))),
        // The review's id in the path, as Vencord has it.
        Call::Delete { review } => ("DELETE", format!("/users/{review}/reviews"), body(json!({ "reviewid": review }))),
        Call::Report { review } => ("PUT", "/reports".into(), body(json!({ "reviewid": review }))),
        Call::Vote { review, up: Some(up) } => ("POST", format!("/reviews/{review}/vote"), body(json!({ "isUpvote": up }))),
        Call::Vote { review, up: None } => ("DELETE", format!("/reviews/{review}/vote"), None),
        Call::Block { user, on } => ("PATCH", "/blocks".into(), body(json!({ "action": if *on { "block" } else { "unblock" }, "discordId": user.to_string() }))),
        Call::Blocked => ("GET", "/blocks".into(), None),
        Call::Me => ("POST", "/users".into(), None),
        Call::ReadNotice { id } => ("PATCH", format!("/notifications?id={id}"), None),
    }
}

/// What is said instead of asking, when `call` needs a token and there is none. Reading reviews needs none.
pub fn logged_out(call: &Call) -> Option<&'static str> {
    match call {
        Call::Reviews { .. } => None,
        Call::Write { .. } => Some(AUTHORIZE_TO_ADD),
        Call::Vote { .. } => Some(AUTHORIZE_TO_VOTE),
        Call::Blocked => Some(BLOCKED_LOGGED_OUT),
        _ => Some(NOT_LOGGED_IN),
    }
}

// Ids come as strings or numbers.
fn int(v: &Value) -> Option<i64> { v.as_i64().or_else(|| v.as_str()?.parse().ok()) }
fn id(v: &Value) -> Option<u64> { v.as_u64().or_else(|| v.as_str()?.parse().ok()) }
fn text(v: &Value) -> String { v.as_str().unwrap_or("").into() }
fn filled(v: &Value) -> Option<String> { v.as_str().filter(|s| !s.is_empty()).map(Into::into) }
fn list(v: &Value) -> impl Iterator<Item = &Value> { v.as_array().into_iter().flatten().filter(|v| v.is_object()) }

/// ReviewDB's own words in an answer.
pub fn message(body: &Value) -> Option<String> { filled(&body["message"]) }

fn author(v: &Value) -> Author {
    Author {
        discord: id(&v["discordID"]).unwrap_or(0),
        username: text(&v["username"]),
        picture: filled(&v["profilePhoto"]),
        badges: list(&v["badges"]).map(|b| Badge { name: text(&b["name"]), icon: text(&b["icon"]), link: filled(&b["redirectURL"]) }).collect(),
    }
}

fn review(v: &Value) -> Review {
    Review {
        id: int(&v["id"]).unwrap_or(0),
        comment: text(&v["comment"]),
        score: int(&v["score"]).unwrap_or(0),
        timestamp: int(&v["timestamp"]).unwrap_or(0),
        kind: match int(&v["type"]) { Some(1) => Kind::Server, Some(2) => Kind::Support, Some(3) => Kind::System, _ => Kind::User },
        author: author(&v["sender"]),
        vote: v["userVote"].as_bool(),
    }
}

/// `None`: not a page of reviews.
pub fn parse_page(body: &Value) -> Option<Page> {
    body.is_object().then(|| Page {
        message: text(&body["message"]),
        reviews: list(&body["reviews"]).map(review).collect(),
        count: id(&body["reviewCount"]).unwrap_or(0),
        opted_out: body["hasOptedOut"].as_bool().unwrap_or(false),
    })
}

/// Vencord's stand-in for reviews that couldn't be fetched: one system review saying why.
pub fn error_page(status: u16) -> Page {
    let why = if status == 429 { TOO_FAST } else { FETCH_ERROR };
    let author = Author { discord: BOT, username: "ReviewDB".into(), picture: Some(ERROR_PICTURE.into()), badges: vec![] };
    Page { message: why.into(), reviews: vec![Review { id: 0, comment: why.into(), score: 0, timestamp: 0, kind: Kind::System, author, vote: None }], count: 0, opted_out: false }
}

pub fn parse_votes(body: &Value) -> Vec<(i64, bool)> {
    list(&body["votes"]).filter_map(|v| Some((int(&v["reviewID"])?, v["isUpvote"].as_bool()?))).collect()
}

pub fn merge_votes(reviews: &mut [Review], votes: &[(i64, bool)]) {
    for r in reviews { r.vote = votes.iter().find(|(id, _)| *id == r.id).map(|&(_, up)| up); }
}

/// `None`: not your record.
pub fn parse_me(body: &Value) -> Option<Account> {
    let n = &body["notification"];
    Some(Account {
        discord: id(&body["discordID"])?,
        admin: int(&body["type"]) == Some(1),
        blocked: body["blockedUsers"].as_array().into_iter().flatten().filter_map(id).collect(),
        last_review: int(&body["lastReviewID"]).unwrap_or(0),
        notice: int(&n["id"]).map(|id| Notice { id, title: text(&n["title"]), content: text(&n["content"]), ban: int(&n["type"]) == Some(1) }),
    })
}

/// What an answer to `call` means. `Err`: the words to show.
pub fn parse(call: &Call, status: u16, body: &str) -> Result<Answer, String> {
    let ok = (200..300).contains(&status);
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let failed = || format!("ReviewDB: Request failed with status {status}");
    if matches!(call, Call::Reviews { .. }) {
        return if !ok { Ok(Answer::Page(error_page(status))) } else { parse_page(&v).map(Answer::Page).ok_or_else(|| FETCH_ERROR.into()) };
    }
    if !ok { return Err(message(&v).unwrap_or_else(failed)); }
    match call {
        Call::Blocked => v.is_array().then(|| Answer::Blocked(list(&v).map(author).collect())).ok_or_else(failed),
        Call::Me => parse_me(&v).map(Answer::Me).ok_or_else(failed),
        Call::Block { on, .. } => Ok(Answer::Done(Some(format!("Successfully {}ed user", if *on { "block" } else { "unblock" })))),
        // Vencord says nothing of its own after a vote or a read notice.
        Call::Vote { .. } | Call::ReadNotice { .. } => Ok(Answer::Done(None)),
        _ => Ok(Answer::Done(message(&v))),
    }
}

/// The reviews as listed: without those of people you blocked in Discord, system ones first.
pub fn arrange(reviews: &mut Vec<Review>, hide_blocked: bool, blocked: impl Fn(u64) -> bool) {
    if hide_blocked { reviews.retain(|r| !blocked(r.author.discord)); }
    reviews.sort_by_key(|r| r.kind != Kind::System);
}

/// Which buttons a review has on the profile `of`. `admin`: [`Account::admin`]. Id 0 (warning, error) has none.
pub fn can_delete(of: u64, review: &Review, me: u64, admin: bool) -> bool { review.id != 0 && (me == of || review.author.discord == me || admin) }
pub fn can_block(of: u64, review: &Review, me: u64) -> bool { review.id != 0 && of == me && review.author.discord != me }
pub fn can_report(review: &Review, me: u64) -> bool { review.id != 0 && review.author.discord != me }

/// Pressing an arrow: the vote to send (`None` takes it back) and the score shown once it is taken.
pub fn voted(vote: Option<bool>, score: i64, up: bool) -> (Option<bool>, i64) {
    let step: i64 = if up { 1 } else { -1 };
    match vote {
        Some(v) if v == up => (None, score.saturating_sub(step)),
        Some(_) => (Some(up), score.saturating_add(2 * step)),
        None => (Some(up), score.saturating_add(step)),
    }
}

/// What the card on a profile shows.
#[derive(Clone, PartialEq, Eq)]
pub struct Card {
    /// Instead of faces.
    pub words: Option<&'static str>,
    /// Up to four reviewers.
    pub faces: Vec<Author>,
    /// Over the fourth face.
    pub more: Option<String>,
    /// A click opens the reviews.
    pub opens: bool,
}

/// Loading and a failed fetch read "No reviews yet", as in Vencord.
pub fn card(summary: &Summary) -> Card {
    let page = match summary { Summary::Ready(p) => Some(p), _ => None };
    let opted_out = page.is_some_and(|p| p.opted_out);
    let count = page.map_or(0, |p| p.count);
    let faces: Vec<Author> = page.filter(|_| count > 0).map_or_else(Vec::new, |p| p.reviews.iter().filter(|r| r.id != 0).take(4).map(|r| r.author.clone()).collect());
    Card {
        words: (count == 0).then_some(if opted_out { OPTED_OUT } else { NO_REVIEWS }),
        more: (faces.len() == 4 && count > 4).then(|| format!("+{}", count - 3)),
        faces,
        opens: !opted_out,
    }
}

pub fn title(name: &str) -> String { format!("{name}'s Reviews") }
pub fn title_count(count: u64) -> Option<String> { (count > 0).then(|| format!(" ({count} Reviews)")) }
pub fn nobody(server: bool) -> String { format!("Looks like nobody reviewed this {} yet. You could be the first!", if server { "server" } else { "user" }) }
/// The text box. `reviewed`: one of these reviews is yours.
pub fn placeholder(logged_in: bool, reviewed: bool, name: &str) -> String {
    match (logged_in, reviewed) {
        (false, _) => "You need to authorize to review users!".into(),
        (true, true) => format!("Update review for @{name}"),
        (true, false) => format!("Review @{name}"),
    }
}

/// Whether to tell of new reviews, and the id to remember. Vencord only ever compares with a saved id it
/// never first saves, so it tells no one: here the first sight is remembered quietly.
pub fn news(saved: Option<i64>, now: i64, notify: bool) -> (bool, Option<i64>) {
    match saved {
        _ if !notify => (false, None),
        None => (false, Some(now)),
        Some(old) if old < now => (now != 0, Some(now)),
        Some(_) => (false, None),
    }
}

pub struct ReviewDb;

impl Plugin for ReviewDb {
    fn name(&self) -> &'static str { "ReviewDB" }
    fn description(&self) -> &'static str { "Review other users (Adds a new settings to profiles)" }
    fn category(&self) -> Section { Section::Utility }
    fn vencord(&self) -> Option<&'static str> { Some("reviewDB") }
    fn options(&self) -> Vec<Opt> {
        let button = |key, title| Opt { key, title, description: "", kind: OptKind::Action };
        let switch = |key, title, description, on| Opt { key, title, description, kind: OptKind::Bool(on) };
        vec![
            button(AUTHORIZE, "Authorize with ReviewDB"),
            switch(NOTIFY, "Notify Reviews", "Notify about new reviews on startup", true),
            switch(WARNING, "Show Warning", "Display warning to be respectful at the top of the reviews list", true),
            switch(HIDE_TIMESTAMPS, "Hide Timestamps", "Hide timestamps on reviews", false),
            switch(HIDE_BLOCKED, "Hide Blocked Users", "Hide reviews from blocked users", true),
            button(MANAGE_BLOCKED, "Manage Blocked Users"),
            button(SUPPORT, "Support ReviewDB development"),
            button(WEBSITE, "ReviewDB website"),
            button(SERVER, "ReviewDB Support Server"),
        ]
    }
    fn start(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let c = ctx.config;
        ctx.reviews(Shown { notify: c.bool(NOTIFY), warning: c.bool(WARNING), hide_timestamps: c.bool(HIDE_TIMESTAMPS), hide_blocked: c.bool(HIDE_BLOCKED) })?;
        ctx.menu_opener(crate::core::MenuOpener::Reviews)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rev(id: i64, author: u64, kind: Kind) -> Review {
        Review { id, comment: String::new(), score: 0, timestamp: 0, kind, author: Author { discord: author, username: String::new(), picture: None, badges: vec![] }, vote: None }
    }

    #[test]
    fn requests_are_vencords() {
        let get = |call, warning| { let (m, p, b) = request(&call, warning); format!("{m} {p} {}", b.unwrap_or_default()) };
        assert_eq!(get(Call::Reviews { of: 5, page: 1 }, true), "GET /users/5/reviews?limit=50 ");
        assert_eq!(get(Call::Reviews { of: 5, page: 3 }, false), "GET /users/5/reviews?flags=2&offset=100&limit=50 ");
        assert_eq!(card_request(5, true).1, "/users/5/reviews?limit=4");
        assert_eq!(card_request(5, false).1, "/users/5/reviews?flags=2&limit=4");
        assert_eq!(votes_request(5).1, "/users/5/reviews/votes");
        assert_eq!(get(Call::Write { of: 5, comment: "a\"b".into() }, true), r#"PUT /users/5/reviews {"comment":"a\"b","userid":"5"}"#);
        assert_eq!(get(Call::Delete { review: 9 }, true), r#"DELETE /users/9/reviews {"reviewid":9}"#);
        assert_eq!(get(Call::Report { review: 9 }, true), r#"PUT /reports {"reviewid":9}"#);
        assert_eq!(get(Call::Vote { review: 9, up: Some(false) }, true), r#"POST /reviews/9/vote {"isUpvote":false}"#);
        assert_eq!(get(Call::Vote { review: 9, up: None }, true), "DELETE /reviews/9/vote ");
        assert_eq!(get(Call::Block { user: 7, on: false }, true), r#"PATCH /blocks {"action":"unblock","discordId":"7"}"#);
        assert_eq!(get(Call::Blocked, true), "GET /blocks ");
        assert_eq!(get(Call::Me, true), "POST /users ");
        assert_eq!(get(Call::ReadNotice { id: 3 }, true), "PATCH /notifications?id=3 ");
    }

    #[test]
    fn pages_are_read_tolerantly() {
        let body = json!({ "message": "", "reviewCount": "12", "reviews": [
            { "id": 1, "sender": { "discordID": "42", "username": "u", "profilePhoto": "", "badges": null }, "type": 9 },
            { "id": "2", "sender": { "discordID": 43, "badges": [{ "name": "b", "icon": "i", "redirectURL": "" }] }, "comment": "c", "score": -1, "timestamp": 5, "type": 3 },
            null, {} ] });
        let p = parse_page(&body).unwrap();
        assert_eq!((p.count, p.opted_out, p.reviews.len()), (12, false, 3));
        assert!(p.reviews[0].kind == Kind::User && p.reviews[0].author.discord == 42 && p.reviews[0].author.picture.is_none());
        let two = &p.reviews[1];
        assert!(two.id == 2 && two.kind == Kind::System && two.score == -1 && two.author.badges[0].link.is_none());
        assert!(parse_page(&json!([1])).is_none());
        assert_eq!(parse_page(&json!({ "reviews": null, "hasOptedOut": true })).map(|p| p.opted_out), Some(true));
    }

    #[test]
    fn errors_are_vencords() {
        let reviews = Call::Reviews { of: 1, page: 1 };
        for (status, words) in [(429, TOO_FAST), (500, FETCH_ERROR), (301, FETCH_ERROR)] {
            let Ok(Answer::Page(p)) = parse(&reviews, status, r#"{"message":"no"}"#) else { panic!() };
            assert!(p.message == words && p.reviews[0].comment == words && p.reviews[0].kind == Kind::System && p.count == 0);
        }
        assert!(matches!(parse(&reviews, 200, "<html>"), Err(e) if e == FETCH_ERROR));
        assert!(matches!(parse(&Call::Report { review: 1 }, 403, r#"{"message":"You are banned"}"#), Err(e) if e == "You are banned"));
        assert!(matches!(parse(&Call::Me, 500, ""), Err(e) if e == "ReviewDB: Request failed with status 500"));
        assert!(matches!(parse(&Call::Me, 200, "{}"), Err(_)));
        assert!(matches!(parse(&Call::Blocked, 200, "null"), Err(_)));
        assert!(matches!(parse(&Call::Write { of: 1, comment: "x".into() }, 200, r#"{"message":"Added"}"#), Ok(Answer::Done(Some(m))) if m == "Added"));
        assert!(matches!(parse(&Call::Block { user: 1, on: true }, 200, "{}"), Ok(Answer::Done(Some(m))) if m == "Successfully blocked user"));
        assert!(matches!(parse(&Call::Vote { review: 1, up: None }, 200, r#"{"message":"x"}"#), Ok(Answer::Done(None))));
    }

    #[test]
    fn your_record_and_votes() {
        let me = parse_me(&json!({ "discordID": "7", "type": 1, "lastReviewID": 90, "blockedUsers": ["8", 9], "notification": { "id": 2, "title": "t", "content": "c", "type": 1 } })).unwrap();
        assert!(me.admin && me.blocked == [8, 9] && me.last_review == 90 && me.notice.unwrap().ban);
        let plain = parse_me(&json!({ "discordID": 7, "type": -1, "blockedUsers": null, "notification": null })).unwrap();
        assert!(!plain.admin && plain.blocked.is_empty() && plain.notice.is_none());
        let mut reviews = vec![rev(1, 2, Kind::User), rev(3, 2, Kind::User)];
        merge_votes(&mut reviews, &parse_votes(&json!({ "votes": [{ "reviewID": 3, "isUpvote": false }, { "reviewID": 1 }] })));
        assert_eq!(reviews.iter().map(|r| r.vote).collect::<Vec<_>>(), [None, Some(false)]);
        let Ok(Answer::Blocked(b)) = parse(&Call::Blocked, 200, r#"[{"discordID":"5","username":"n"}]"#) else { panic!() };
        assert_eq!(b[0].discord, 5);
    }

    #[test]
    fn who_may_do_what() {
        let (me, other, third) = (1, 2, 3);
        let theirs = rev(5, other, Kind::User);
        assert!(can_delete(me, &theirs, me, false) && can_block(me, &theirs, me) && can_report(&theirs, me), "on my profile");
        assert!(!can_delete(third, &theirs, me, false) && can_delete(third, &theirs, me, true) && !can_block(third, &theirs, me));
        let mine = rev(6, me, Kind::User);
        assert!(can_delete(third, &mine, me, false) && !can_report(&mine, me) && !can_block(me, &mine, me));
        let warning = rev(0, other, Kind::System);
        assert!(!can_delete(me, &warning, me, true) && !can_block(me, &warning, me) && !can_report(&warning, me));
        let mut list = vec![rev(1, other, Kind::User), rev(2, third, Kind::User), rev(0, 9, Kind::System)];
        arrange(&mut list, false, |a| a == other);
        assert_eq!(list.iter().map(|r| r.id).collect::<Vec<_>>(), [0, 1, 2]);
        arrange(&mut list, true, |a| a == other);
        assert_eq!(list.iter().map(|r| r.id).collect::<Vec<_>>(), [0, 2]);
    }

    #[test]
    fn votes_move_the_score() {
        assert_eq!(voted(None, 0, true), (Some(true), 1));
        assert_eq!(voted(None, 0, false), (Some(false), -1));
        assert_eq!(voted(Some(true), 1, true), (None, 0));
        assert_eq!(voted(Some(false), -1, false), (None, 0));
        assert_eq!(voted(Some(false), -1, true), (Some(true), 1));
        assert_eq!(voted(Some(true), 1, false), (Some(false), -1));
    }

    #[test]
    fn the_card() {
        let page = |count, ids: &[i64], opted_out| Summary::Ready(Page { message: String::new(), reviews: ids.iter().map(|&i| rev(i, 1, Kind::User)).collect(), count, opted_out });
        for s in [Summary::Loading, Summary::Failed, page(0, &[], false), Summary::Ready(error_page(429))] {
            let c = card(&s);
            assert!(c.words == Some(NO_REVIEWS) && c.faces.is_empty() && c.opens);
        }
        let c = card(&page(0, &[], true));
        assert!(c.words == Some(OPTED_OUT) && !c.opens);
        let c = card(&page(9, &[0, 1, 2, 3, 4], false));
        assert!(c.words.is_none() && c.faces.len() == 4 && c.more.as_deref() == Some("+6"));
        assert!(card(&page(4, &[1, 2, 3, 4], false)).more.is_none());
        let c = card(&page(9, &[0, 1, 2, 3], false));
        assert!(c.faces.len() == 3 && c.more.is_none(), "the warning takes one of the four asked for, as in Vencord");
    }

    #[test]
    fn words() {
        assert_eq!((title("A"), title_count(0), title_count(3)), ("A's Reviews".into(), None, Some(" (3 Reviews)".into())));
        assert!(nobody(true).contains("this server yet"));
        assert_eq!(placeholder(false, true, "A"), "You need to authorize to review users!");
        assert_eq!((placeholder(true, true, "A"), placeholder(true, false, "A")), ("Update review for @A".into(), "Review @A".into()));
        assert_eq!(logged_out(&Call::Reviews { of: 1, page: 1 }), None);
        assert_eq!(logged_out(&Call::Delete { review: 1 }), Some(NOT_LOGGED_IN));
    }

    #[test]
    fn new_reviews_are_told_once() {
        assert_eq!(news(None, 5, true), (false, Some(5)));
        assert_eq!(news(Some(5), 9, true), (true, Some(9)));
        assert_eq!(news(Some(9), 9, true), (false, None));
        assert_eq!(news(Some(9), 4, true), (false, None));
        assert_eq!(news(Some(5), 9, false), (false, None));
    }

    #[test]
    fn options_are_in_vencords_order() {
        let keys: Vec<_> = ReviewDb.options().iter().map(|o| o.key).collect();
        assert_eq!(keys, [AUTHORIZE, NOTIFY, WARNING, HIDE_TIMESTAMPS, HIDE_BLOCKED, MANAGE_BLOCKED, SUPPORT, WEBSITE, SERVER]);
    }
}
