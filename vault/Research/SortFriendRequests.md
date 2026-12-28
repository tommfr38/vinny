# SortFriendRequests

Stable 2.0.102170. `crates/loader/src/sort_friend_requests.rs`, `crates/vinny/src/plugins/sort_friend_requests.rs`.

## The Pending tab
- [V] The friends page's list builder (`+0x1e89e80`) takes its tab from a byte; tab 2 hands the people, already filtered, to `+0x1f269e4 (into_iter, x8: out)`, its only caller.
- [V] It moves each 0x70-byte item into one of two lists: byte `+0x6a` = 3 (received), else sent. The result is two `(capacity, pointer, len)`; the headers "Received — N" and "Sent — N" follow.
- [V] `+0x60` of an item is the user's id when its first word is 0 (the "All" tab and a picture prefetch read it so). The items are plain data: nothing is dropped per item.
- [L] Tab 2 is Pending.
- [L] Discord sorts received requests newest first by itself. Sent ones it does not.

## What Vinny does
- Lets Discord split, then sorts each list by `since`, newest first. People with no known `since` keep Discord's order, after the rest.
- `since` is from the gateway (READY and RELATIONSHIP_ADD), kept per account in `friends.rs`; READY's reduction now keeps it. [L] READY has it for friends, blocked people and a received request; the one real sent request looked at had none. Whether any sent request gets one is not known, so with real ones the sent list may stay as Discord has it.

## Differences from Vencord
- Vencord's sort has the same source (`RelationshipStore.getSince`), so a request without a date isn't sorted there either.
- No "Show dates on friend requests": the text under a row's name is built inside the row's draw (`+0x1e97c24`, its labels at `+0x1e981e0`), and no place to add a date was proven. The option is left out, not shown dead.

Seen on screen 2026-12-28 with made-up requests (a temporary build handed Discord RELATIONSHIP_ADD events locally, all with a date): four received were newest first with the plugin on and off; three sent were unsorted with it off and newest first with it on, after switching tabs. Not seen: real requests being sorted.
