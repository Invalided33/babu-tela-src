//! Invites in messages: a message with an invite's link shows a card with
//! the server it leads to and a button to join it, or to ask to (a private
//! server). The link is found in the message's text on this PC (the server
//! only keeps its envelope). What it leads to is asked of the server by the
//! code alone (`GET /invites/{code}`), as joining is: the secret after the
//! dot never leaves the app (e2e/members.rs).

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Core, ErrTo, Msg, Then};
use crate::model::InviteInfo;
use crate::net::{self, ApiResult, Req};

/// At most this many invites get a card in one message.
pub const MAX_CARDS: usize = 3;

/// An invite's code (6 bytes in base64) and its link's secret (32).
const CODE_LEN: usize = 8;
const SECRET_LEN: usize = 43;

/// A card on screen asks again after this long: the server may have turned
/// private, or changed its name.
const FRESH: Duration = Duration::from_secs(5 * 60);

/// After no answer, asked again this much later.
const RETRY: Duration = Duration::from_secs(30);

/// The invite links in `text` as the app makes them (the code, a dot and
/// the secret: e2e/members.rs `link`), each once, at most `MAX_CARDS`. A
/// code alone (an invite from an app without keys) is left as text: eight
/// letters could be any word.
pub fn links(text: &str) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    if !text.contains('.') {
        return out;
    }
    let b = text.as_bytes();
    let b64 = |c: u8| c.is_ascii_alphanumeric() || c == b'-' || c == b'_';
    let run_end = |from: usize| (from..b.len()).find(|&j| !b64(b[j])).unwrap_or(b.len());
    let mut i = 0;
    while i < b.len() && out.len() < MAX_CARDS {
        if !b64(b[i]) {
            i += 1;
            continue;
        }
        let end = run_end(i);
        // The code and the secret are whole words: not the end of a name
        // with dots in it.
        let after_dot = i > 0 && b[i - 1] == b'.';
        if !after_dot && end - i == CODE_LEN && b.get(end) == Some(&b'.') {
            let secret_end = run_end(end + 1);
            let link = &text[i..secret_end];
            if secret_end - (end + 1) == SECRET_LEN
                && crate::e2e::members::parse_link(link).1.is_some()
                && !out.iter().any(|l| code_of(l) == code_of(link))
            {
                out.push(link);
            }
            i = secret_end;
            continue;
        }
        i = end;
    }
    out
}

/// The code of a link (what goes to the server).
pub fn code_of(link: &str) -> &str {
    link.split_once('.').map_or(link, |(code, _)| code)
}

/// What a card shows of the server an invite leads to.
pub enum Slot {
    /// Asked; no answer yet.
    Loading,
    Ready(InviteInfo),
    /// No invite by this code: it went with its server, or with the account
    /// that made it.
    Gone,
    /// No answer, or one that made no sense; asked again in a while.
    Failed,
}

struct Entry {
    slot: Slot,
    /// When a card on screen asks again (never, for an invite that is gone).
    again: Option<Instant>,
}

/// The invites the cards on screen show, by code.
#[derive(Default)]
pub struct Invites {
    entries: HashMap<String, Entry>,
    /// Being asked of the server.
    asking: HashSet<String>,
    /// Used from a card, the answer still on its way: the button waits.
    joining: HashSet<String>,
}

impl Invites {
    pub fn slot(&self, code: &str) -> Option<&Slot> {
        self.entries.get(code).map(|e| &e.slot)
    }

    /// Whether the card of `code` was clicked and waits for the server.
    pub fn joining(&self, code: &str) -> bool {
        self.joining.contains(code)
    }

    /// Whether the card of `code`, on screen at `now`, should ask the
    /// server: never asked, old, or failed a while ago.
    pub fn due(&self, code: &str, now: Instant) -> bool {
        !self.asking.contains(code)
            && self
                .entries
                .get(code)
                .is_none_or(|e| e.again.is_some_and(|at| now >= at))
    }

    /// Another account: nothing of the last one's.
    pub fn clear(&mut self) {
        *self = Invites::default();
    }

    /// For the test mode's report: each invite shown, as its card has it.
    pub fn report(&self) -> Value {
        self.entries
            .iter()
            .map(|(code, e)| {
                let state = match &e.slot {
                    Slot::Loading => json!({ "state": "loading" }),
                    Slot::Ready(i) => json!({
                        "state": "ready", "id": i.server.id, "name": i.server.name,
                        "private": i.private, "members": i.members, "online": i.online,
                    }),
                    Slot::Gone => json!({ "state": "gone" }),
                    Slot::Failed => json!({ "state": "failed" }),
                };
                (code.clone(), state)
            })
            .collect::<serde_json::Map<_, _>>()
            .into()
    }
}

impl Core {
    /// The card of invite `code` is on screen: what it leads to is asked of
    /// the server, once, and again when old (`Invites::due`).
    pub fn want_invite(&mut self, code: String) {
        if !self.invites.due(&code, Instant::now()) {
            return;
        }
        self.invites.asking.insert(code.clone());
        // What it showed before stays while the answer comes.
        self.invites.entries.entry(code.clone()).or_insert(Entry {
            slot: Slot::Loading,
            again: None,
        });
        let api = self.api.clone();
        let path = format!("/invites/{}", net::escape(&code));
        self.spawn(async move {
            let res = api.call(&Req::get(path)).await;
            Msg::Invite { code, res }
        });
    }

    /// The server's answer about invite `code`.
    pub(super) fn invite_info(&mut self, code: String, res: ApiResult) {
        self.invites.asking.remove(&code);
        let now = Instant::now();
        let entry = match res {
            Ok(v) if v.get("found").and_then(Value::as_bool) == Some(false) => Entry {
                slot: Slot::Gone,
                again: None,
            },
            Ok(v) => match serde_json::from_value::<InviteInfo>(v) {
                Ok(info) if info.server.id != 0 => Entry {
                    slot: Slot::Ready(info),
                    again: Some(now + FRESH),
                },
                _ => Entry {
                    slot: Slot::Failed,
                    again: Some(now + RETRY),
                },
            },
            Err(e) => {
                if e.expired {
                    self.logout(true);
                    return;
                }
                match self.invites.entries.remove(&code) {
                    // What it said before stays, asked again sooner.
                    Some(Entry {
                        slot: Slot::Ready(info),
                        ..
                    }) => Entry {
                        slot: Slot::Ready(info),
                        again: Some(now + RETRY),
                    },
                    _ => Entry {
                        slot: Slot::Failed,
                        again: Some(now + RETRY),
                    },
                }
            }
        };
        self.invites.entries.insert(code, entry);
    }

    /// The button of an invite's card: into its server, or (a private one)
    /// asking to be let in, as the "+" of the rail does. The code goes to
    /// the server; the link's secret stays here, to sign my entry with
    /// (e2e/members.rs).
    pub fn join_invite(&mut self, link: &str) {
        let (code, secret) = crate::e2e::members::parse_link(link);
        if code.is_empty() || !self.invites.joining.insert(code.clone()) {
            return;
        }
        self.call(
            Req::post(format!("/invites/{}/join", net::escape(&code))),
            Then::Join {
                secret,
                card: Some(code),
            },
            ErrTo::Toast,
        );
    }

    /// A join from the card of `code` came back, in or not: its button is
    /// free again.
    pub(super) fn invite_used(&mut self, code: &str) {
        self.invites.joining.remove(code);
    }
}
