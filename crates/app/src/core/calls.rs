//! Calls in direct conversations. Either person starts one with the button
//! in the conversation's header (ui/call.rs), and the other's app rings
//! until they answer, turn it down, or WAIT goes by. The call itself is a
//! voice channel's (voice/), with the conversation's id as its channel: the
//! server lets its two people in (worker gateway.rs `voice_join`) and tells
//! both who is in it (VOICE_STATE). As on a phone, it ends when either one
//! hangs up.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Core, View};
use crate::gateway::op;
use crate::model::{Status, VoiceUser};
use crate::sounds::Cue;

/// A call nobody answers ends after this long, and stops ringing.
const WAIT: Duration = Duration::from_secs(45);

/// The ring, and the tone the caller hears meanwhile, come back this often.
const TONE_EVERY: Duration = Duration::from_secs(3);

/// My call in a direct conversation.
struct Mine {
    cid: i64,
    since: Instant,
    /// The other one has been in it: their leaving ends it.
    met: bool,
    /// The server has had me in it: its leaving me out ends it (one of the
    /// two blocked the other). Not yet after a READY, until my voice_join
    /// is in again.
    listed: bool,
}

#[derive(Default)]
pub struct Calls {
    mine: Option<Mine>,
    /// What rings here, since when: a conversation whose other person is
    /// in its call while I am not.
    ringing: HashMap<i64, Instant>,
    /// Calls that do not ring (any more): turned down, run out, or left by
    /// me while the other one is still in. Until the other leaves too.
    hushed: HashSet<i64>,
    /// When the ring, or the caller's tone, sounds next (none: at once).
    next_tone: Option<Instant>,
}

impl Calls {
    /// The newest call ringing here, for its card.
    pub fn ringing(&self) -> Option<i64> {
        self.ringing
            .iter()
            .max_by_key(|(_, since)| **since)
            .map(|(cid, _)| *cid)
    }

    pub fn rings(&self, cid: i64) -> bool {
        self.ringing.contains_key(&cid)
    }

    /// My call in conversation `cid` waits for the other one to answer.
    pub fn waiting(&self, cid: i64) -> bool {
        self.mine.as_ref().is_some_and(|m| m.cid == cid && !m.met)
    }

    pub fn clear(&mut self) {
        *self = Calls::default();
    }

    /// Everything about conversation `cid` goes with it.
    fn forget(&mut self, cid: i64) {
        self.ringing.remove(&cid);
        self.hushed.remove(&cid);
        if self.mine.as_ref().is_some_and(|m| m.cid == cid) {
            self.mine = None;
        }
    }

    /// For the tests.
    pub fn report(&self) -> Value {
        let mut ringing: Vec<i64> = self.ringing.keys().copied().collect();
        ringing.sort_unstable();
        json!({
            "ringing": ringing,
            "mine": self.mine.as_ref().map(|m| json!({
                "channel": m.cid, "met": m.met, "listed": m.listed,
            })),
        })
    }
}

impl Core {
    /// The call button of conversation `cid`: calls the other person, or
    /// answers the call they are in already.
    pub fn call_dm(&mut self, cid: i64) {
        let Some(dm) = self.dms.iter().find(|d| d.id == cid) else {
            return;
        };
        let met = dm.other_in_call();
        self.join_voice(cid);
        if self.voice.channel_id() != Some(cid) {
            return;
        }
        self.calls.ringing.remove(&cid);
        self.calls.hushed.remove(&cid);
        self.calls.mine = Some(Mine {
            cid,
            since: Instant::now(),
            met,
            listed: false,
        });
        // A caller hears the line calling at once.
        self.calls.next_tone = None;
        self.ctx.request_repaint();
    }

    /// "Entrar na chamada" in a call's view: a voice channel's, or a direct
    /// conversation's (as its call button).
    pub fn enter_call(&mut self, cid: i64) {
        if self.dms.iter().any(|d| d.id == cid) {
            self.call_dm(cid);
        } else {
            self.join_voice(cid);
        }
    }

    /// "Atender" on the card of a call ringing here: its conversation, and
    /// in.
    pub fn answer_call(&mut self, cid: i64) {
        self.go_to(View::Home { channel: Some(cid) });
        self.call_dm(cid);
    }

    /// "Recusar": quiet here, and the caller's app hangs up (and my other
    /// PCs stop ringing).
    pub fn decline_call(&mut self, cid: i64) {
        self.calls.ringing.remove(&cid);
        self.hush(cid);
        self.send_op(&op::voice_decline(cid));
    }

    /// The people in conversation `cid`'s call changed (VOICE_STATE).
    pub(super) fn dm_voice(&mut self, cid: i64, users: Vec<VoiceUser>) {
        self.call_left();
        let me = self.me_id();
        let Some(dm) = self.dms.iter_mut().find(|d| d.id == cid) else {
            return;
        };
        dm.voice = users;
        let other_in = dm.other_in_call();
        let users = dm.voice.clone();
        if self.voice.channel_id() == Some(cid) {
            let me_in = users.iter().any(|u| u.user_id == me);
            let mut over = false;
            if let Some(m) = self.calls.mine.as_mut().filter(|m| m.cid == cid) {
                m.listed |= me_in;
                m.met |= me_in && other_in;
                over = (m.met && !other_in) || (m.listed && !me_in);
            }
            if over {
                // The other one hung up, or the server took us out.
                self.voice.leave(false, Cue::Leave);
                self.calls.mine = None;
                self.hush(cid);
            } else {
                self.call_people(&users);
            }
        }
        self.ring_check(cid);
    }

    /// A call was turned down: by the one I called (my call ends), or by
    /// me on another PC (it stops ringing here).
    pub(super) fn call_declined(&mut self, cid: i64, uid: i64) {
        if uid == self.me_id() {
            self.calls.ringing.remove(&cid);
            self.hush(cid);
            return;
        }
        if !self.calls.waiting(cid) {
            return;
        }
        self.voice.leave(false, Cue::Leave);
        self.calls.mine = None;
        let name = self.dm_name(cid);
        self.toast(crate::tf!("call.declined", name = name));
    }

    /// After READY: what rings now. My call's place is taken again by the
    /// voice_join that follows READY, so the lists without me until then
    /// do not end it.
    pub(super) fn calls_ready(&mut self) {
        self.call_left();
        if let Some(m) = &mut self.calls.mine {
            m.listed = false;
        }
        let ids: Vec<i64> = self.dms.iter().map(|d| d.id).collect();
        self.calls.ringing.retain(|cid, _| ids.contains(cid));
        self.calls.hushed.retain(|cid| ids.contains(cid));
        for cid in ids {
            self.ring_check(cid);
        }
    }

    /// Conversation `cid` went (the other one deleted their account): its
    /// call too.
    pub(super) fn call_gone(&mut self, cid: i64) {
        if self.voice.channel_id() == Some(cid) {
            self.voice.leave(false, Cue::Disconnect);
        }
        self.calls.forget(cid);
    }

    /// Every pump: rings and calls that ran out, and the tones.
    pub(super) fn calls_tick(&mut self) {
        self.call_left();
        let now = Instant::now();
        let run_out: Vec<i64> = self
            .calls
            .ringing
            .iter()
            .filter(|(_, since)| now.saturating_duration_since(**since) >= WAIT)
            .map(|(cid, _)| *cid)
            .collect();
        for cid in run_out {
            self.calls.ringing.remove(&cid);
            self.hush(cid);
        }
        if let Some(m) = &self.calls.mine
            && !m.met
            && now.saturating_duration_since(m.since) >= WAIT
        {
            let cid = m.cid;
            self.voice.leave(false, Cue::Leave);
            self.calls.mine = None;
            let name = self.dm_name(cid);
            self.toast(crate::tf!("call.no_answer", name = name));
        }
        let waiting_since = self.calls.mine.as_ref().filter(|m| !m.met).map(|m| m.since);
        if self.calls.ringing.is_empty() && waiting_since.is_none() {
            self.calls.next_tone = None;
            return;
        }
        // Awake for what runs out, and for the next tone.
        let mut next = self
            .calls
            .ringing
            .values()
            .chain(waiting_since.as_ref())
            .map(|since| *since + WAIT)
            .min()
            .unwrap_or(now + WAIT);
        let dnd = self.me.as_ref().is_some_and(|u| u.status == Status::Dnd);
        let tone = if !self.calls.ringing.is_empty() && !dnd {
            Some(Cue::Ring)
        } else if waiting_since.is_some() {
            Some(Cue::Calling)
        } else {
            None
        };
        match tone {
            Some(cue) => {
                let at = *self.calls.next_tone.get_or_insert(now);
                if now >= at {
                    self.sounds.play(cue);
                    self.calls.next_tone = Some(now + TONE_EVERY);
                }
                next = next.min(self.calls.next_tone.unwrap_or(now + TONE_EVERY));
            }
            None => self.calls.next_tone = None,
        }
        self.ctx
            .request_repaint_after(next.saturating_duration_since(now));
    }

    /// The call of conversation `cid` rings here while the other person is
    /// in it and I am not (on no PC of mine), unless it was hushed.
    fn ring_check(&mut self, cid: i64) {
        let me = self.me_id();
        let Some(dm) = self.dms.iter().find(|d| d.id == cid) else {
            self.calls.ringing.remove(&cid);
            return;
        };
        let other_in = dm.other_in_call();
        if !other_in {
            // That call is over: the next one rings.
            self.calls.hushed.remove(&cid);
        }
        let rings = other_in
            && !dm.voice.iter().any(|u| u.user_id == me)
            && self.voice.channel_id() != Some(cid)
            && !self.calls.hushed.contains(&cid)
            && !self.blocks.contains(&dm.user.id);
        if !rings {
            self.calls.ringing.remove(&cid);
            return;
        }
        if self.calls.ringing.contains_key(&cid) {
            return;
        }
        let name = dm.user.name().to_owned();
        self.calls.ringing.insert(cid, Instant::now());
        self.calls.next_tone = None;
        let dnd = self.me.as_ref().is_some_and(|u| u.status == Status::Dnd);
        if !self.focused && !dnd {
            let text = crate::t!("call.notification").to_owned();
            self.notify(name, text, View::Home { channel: Some(cid) });
        }
        self.ctx.request_repaint();
    }

    /// My call in a conversation ended on my side (hung up, another call,
    /// the server): it does not ring here while the other one is still in.
    fn call_left(&mut self) {
        let Some(cid) = self.calls.mine.as_ref().map(|m| m.cid) else {
            return;
        };
        if self.voice.channel_id() != Some(cid) {
            self.calls.mine = None;
            self.hush(cid);
        }
    }

    /// Keeps conversation `cid`'s call from ringing until the other one
    /// leaves it too.
    fn hush(&mut self, cid: i64) {
        if self.dms.iter().any(|d| d.id == cid && d.other_in_call()) {
            self.calls.hushed.insert(cid);
        }
    }

    fn dm_name(&self, cid: i64) -> String {
        self.dms
            .iter()
            .find(|d| d.id == cid)
            .map(|d| d.user.name().to_owned())
            .unwrap_or_default()
    }
}
