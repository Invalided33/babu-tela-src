//! Voice messages in the composer: the microphone button records one
//! (voice/memo.rs), which then waits in the composer's bar to be heard,
//! sent or thrown away. It goes like any file, encrypted to the server,
//! with its length and the shape of its sound in the envelope.
//!
//! One at a time, for one conversation. Leaving that conversation, or
//! joining a call, stops the microphone, and the recording waits there. A
//! call under way keeps one from starting: the call has the microphone,
//! and the others in it would hear the message being recorded.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{Core, Msg, PendingFile};
use crate::model::{Attachment, VoiceNote};
use crate::voice::memo::{Ended, Recorder};
use crate::{t, tf};

/// The voice message of conversation `cid`.
pub struct Memo {
    pub cid: i64,
    /// Its number: news of an older recording is not about it.
    id: u64,
    pub stage: Stage,
}

pub enum Stage {
    /// The microphone is on. `stopping`: told to stop, its file is being
    /// written; `send`: it goes as soon as it is.
    Recording {
        recorder: Recorder,
        stopping: bool,
        send: bool,
    },
    /// Recorded, waiting in the composer.
    Ready(Box<PendingFile>),
}

impl Memo {
    /// The player that plays it in the composer before it goes.
    pub fn key(&self) -> Option<String> {
        match &self.stage {
            Stage::Ready(f) => Some(key(&f.path)),
            Stage::Recording { .. } => None,
        }
    }
}

/// The name of the player of the recording at `path`, apart from the
/// messages' addresses ("/uploads/…").
fn key(path: &Path) -> String {
    format!("gravacao:{}", path.display())
}

impl Core {
    /// The microphone button: records a voice message for the open
    /// conversation.
    pub fn start_memo(&mut self) {
        let Some(cid) = self.view.channel() else {
            return;
        };
        if !self.may_attach_here() {
            return;
        }
        if let Some(m) = &self.memo {
            if m.cid != cid {
                self.toast(t!("memo.elsewhere"));
            }
            return;
        }
        if self.voice.channel_id().is_some() {
            self.toast(t!("memo.in_call"));
            return;
        }
        // Nothing else plays over it.
        self.media.pause_all();
        self.memo_seq += 1;
        let id = self.memo_seq;
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let name = format!("{}-{stamp}.ogg", t!("memo.file_name"));
        // Where messages disappear it stays in memory: nothing of it on
        // disk (the path is then only its name).
        let in_memory = self.ttl_of(cid) > 0;
        let path = if in_memory {
            PathBuf::from(&name)
        } else {
            crate::clip::place_for(&self.paste_dir, &name)
        };
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        let done = move |ended| {
            let _ = tx.send(Msg::Memo { id, ended });
            ctx.request_repaint();
        };
        match Recorder::start(self.voice.noise(), path, in_memory, done) {
            Ok(recorder) => {
                self.memo = Some(Memo {
                    cid,
                    id,
                    stage: Stage::Recording {
                        recorder,
                        stopping: false,
                        send: false,
                    },
                });
            }
            Err(e) => self.toast(tf!("memo.failed", e = e)),
        }
    }

    /// The square: the microphone stops, and the recording waits to be
    /// heard before it goes.
    pub fn stop_memo(&mut self) {
        if let Some(Memo {
            stage: Stage::Recording {
                recorder, stopping, ..
            },
            ..
        }) = &mut self.memo
        {
            recorder.stop();
            *stopping = true;
        }
    }

    /// The arrow: the voice message goes, as soon as it is written when it
    /// is still being recorded.
    pub fn send_memo(&mut self) {
        let Some(memo) = self.memo.take() else {
            return;
        };
        match memo.stage {
            Stage::Recording { recorder, .. } => {
                recorder.stop();
                self.memo = Some(Memo {
                    cid: memo.cid,
                    id: memo.id,
                    stage: Stage::Recording {
                        recorder,
                        stopping: true,
                        send: true,
                    },
                });
            }
            Stage::Ready(file) => {
                self.media.close(&key(&file.path));
                self.post_memo(memo.cid, *file);
            }
        }
    }

    /// The bin: the voice message goes away, unsent.
    pub fn cancel_memo(&mut self) {
        // Dropping the recorder throws away what it had.
        if let Some(Memo {
            stage: Stage::Ready(file),
            ..
        }) = self.memo.take()
        {
            self.media.close(&key(&file.path));
            self.forget_recording(file.path);
        }
    }

    /// Plays or pauses the recording waiting in the composer.
    pub fn play_memo(&mut self) {
        let Some(Memo {
            stage: Stage::Ready(file),
            ..
        }) = &self.memo
        else {
            return;
        };
        let key = key(&file.path);
        let playing = self.media.get(&key).is_some_and(|p| p.playing());
        if playing {
            if let Some(p) = self.media.get(&key) {
                p.pause();
            }
        } else {
            let file = (**file).clone();
            self.play_recording(&key, &file);
        }
    }

    /// The recording waiting in the composer, from its file or from memory.
    fn play_recording(&mut self, key: &str, file: &PendingFile) {
        match &file.bytes {
            Some(bytes) => self.media.play_bytes(key, &file.name, bytes.clone()),
            None => self.media.play_file(key, &file.path),
        }
    }

    /// A click on the shape of the recording waiting in the composer,
    /// `fraction` of the way along: it plays from there.
    pub fn play_memo_at(&mut self, fraction: f32) {
        let Some(Memo {
            stage: Stage::Ready(file),
            ..
        }) = &self.memo
        else {
            return;
        };
        let key = key(&file.path);
        let length = file.voice.as_ref().map_or(0, |v| v.ms);
        if !self
            .media
            .peek(&key)
            .is_some_and(crate::media::Player::playing)
        {
            let file = (**file).clone();
            self.play_recording(&key, &file);
        }
        seek(self.media.get(&key), fraction, length);
    }

    /// A click on the shape of a message's voice message, `fraction` of the
    /// way along: it plays from there.
    pub fn play_voice_at(&mut self, a: &Attachment, fraction: f32) {
        let length = a.voice.as_ref().map_or(0, |v| v.ms);
        if !self
            .media
            .peek(&a.url)
            .is_some_and(crate::media::Player::playing)
        {
            self.media.play(&a.url, &a.name, a.kind);
        }
        seek(self.media.get(&a.url), fraction, length);
    }

    /// How a recording ended, from its thread.
    pub(super) fn memo_ended(&mut self, id: u64, ended: Ended) {
        let current = self
            .memo
            .as_ref()
            .is_some_and(|m| m.id == id && matches!(m.stage, Stage::Recording { .. }));
        match ended {
            Ended::Recorded(r) if current => {
                let Some(memo) = self.memo.take() else {
                    return;
                };
                if r.full {
                    self.toast(tf!(
                        "memo.full",
                        time = crate::media::clock(f64::from(crate::voice::memo::MAX_MS) / 1000.0)
                    ));
                } else if r.lost {
                    self.toast(t!("memo.lost"));
                }
                let name = r
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let size = match &r.bytes {
                    Some(b) => b.len() as u64,
                    None => std::fs::metadata(&r.path).map_or(0, |m| m.len()),
                };
                let file = PendingFile {
                    size,
                    bytes: r.bytes,
                    path: r.path,
                    name,
                    uploaded: None,
                    direct: false,
                    key: None,
                    voice: Some(VoiceNote {
                        ms: r.ms,
                        wave: r.wave,
                    }),
                };
                if matches!(memo.stage, Stage::Recording { send: true, .. }) {
                    self.post_memo(memo.cid, file);
                } else {
                    self.memo = Some(Memo {
                        cid: memo.cid,
                        id,
                        stage: Stage::Ready(Box::new(file)),
                    });
                }
            }
            // Thrown away while it was being written.
            Ended::Recorded(r) => self.forget_recording(r.path),
            Ended::Failed(why) => {
                if current {
                    self.memo = None;
                    self.toast(why);
                }
            }
            Ended::Cancelled => {}
        }
    }

    /// A voice message that did not go (its send failed or was stopped)
    /// comes back to its bar, to go again: None when it took `files`.
    pub(super) fn memo_back(
        &mut self,
        cid: i64,
        mut files: Vec<PendingFile>,
    ) -> Option<Vec<PendingFile>> {
        if self.memo.is_some() || files.len() != 1 || files[0].voice.is_none() {
            return Some(files);
        }
        self.memo_seq += 1;
        self.memo = Some(Memo {
            cid,
            id: self.memo_seq,
            stage: Stage::Ready(Box::new(files.remove(0))),
        });
        None
    }

    /// The voice message goes to conversation `cid`, a message of its own
    /// (answering the one being replied to there).
    fn post_memo(&mut self, cid: i64, file: PendingFile) {
        let replying = self.reply.take_if(|r| r.channel_id == cid);
        self.stick_bottom = true;
        let out = self.outgoing(cid, String::new(), None, replying.as_ref());
        self.post_message(out, vec![file]);
    }

    /// Deletes a recording no longer wanted, with its folder.
    fn forget_recording(&self, path: PathBuf) {
        let dir = self.paste_dir.clone();
        self.rt
            .spawn_blocking(move || crate::clip::forget(&dir, &path));
    }

    /// For the tests: where the voice message stands.
    pub fn memo_report(&self) -> Value {
        let Some(m) = &self.memo else {
            return Value::Null;
        };
        match &m.stage {
            Stage::Recording {
                recorder,
                stopping,
                send,
            } => json!({
                "cid": m.cid,
                "stage": "gravando",
                "ms": recorder.live.ms(),
                "points": recorder.live.points(),
                "stopping": stopping,
                "send": send,
            }),
            Stage::Ready(f) => json!({
                "cid": m.cid,
                "stage": "pronta",
                "name": f.name,
                "size": f.size,
                "ms": f.voice.as_ref().map(|v| v.ms),
                "points": f.voice.as_ref().map(|v| v.wave.len()),
                "player": m.key(),
            }),
        }
    }
}

/// Moves `player` to `fraction` of a sound `length` ms long (or of what the
/// player found it to be).
fn seek(player: Option<&mut crate::media::Player>, fraction: f32, length: u32) {
    if let Some(p) = player {
        let length = p.duration().unwrap_or(f64::from(length) / 1000.0);
        p.seek(f64::from(fraction.clamp(0.0, 1.0)) * length);
    }
}
