//! Voice messages: the microphone recorded into an Ogg Opus file, which
//! goes with a message like any other file, as Discord, WhatsApp and
//! Telegram send theirs.
//!
//! The sound goes through the cleaning a call's voice gets (audio.rs
//! `Cleaner`: the high-pass filter, the noise suppression chosen in the
//! settings, the automatic gain), then into Opus at 32 kbps, mono, 48 kHz,
//! in packets of 20 ms: what Discord sends a voice message as, and more
//! than the 24 kbps the Opus developers give speech in full band. Unlike a
//! call, it has no DTX (a file must not have holes) and no FEC (nothing
//! gets lost on a disk).
//!
//! With the file goes its length and the shape of its sound: its loudness
//! every 100 ms, at most 256 points, as Discord's `waveform`. A message
//! draws it before anything comes down.
//!
//! The microphone opens and closes on a thread of its own (COM, as in
//! audio.rs), which also does all the work; the interface only reads how
//! far it went (`Live`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

use super::audio::{Cleaner, FRAME, RATE};
use super::denoise::Noise;
use super::ogg;
use crate::{t, tf};

/// The bitrate of a voice message.
const BITRATE: i32 = 32_000;

/// The longest one (15 minutes): there it stops by itself.
pub const MAX_MS: u32 = 15 * 60 * 1000;

/// Shorter than this, it was a slip of the mouse: nothing is kept.
pub const MIN_MS: u32 = 1000;

/// One point of the shape per 100 ms: five packets.
const POINT_PACKETS: u32 = 5;

/// At most this many points go with a message (Discord's limit); a longer
/// recording gives each one the loudest of a longer stretch.
pub const MAX_POINTS: usize = 256;

/// What the recording thread hears: sound from the microphone's callback,
/// the device going away, or the interface's word.
enum In {
    Sound(Vec<f32>),
    Lost,
    Stop,
    Cancel,
}

/// How a recording ended.
pub enum Ended {
    /// Stopped: the file is written.
    Recorded(Recorded),
    /// Thrown away; nothing was written.
    Cancelled,
    /// Why there is nothing (no microphone, too short, the disk).
    Failed(String),
}

/// A recording, written (or kept in memory alone: `bytes`).
pub struct Recorded {
    pub path: PathBuf,
    /// Where messages disappear: the file, never written to disk.
    pub bytes: Option<std::sync::Arc<Vec<u8>>>,
    pub ms: u32,
    /// Its loudness every 100 ms or so (0 to 255), MAX_POINTS at most.
    pub wave: Vec<u8>,
    /// It reached MAX_MS and stopped by itself.
    pub full: bool,
    /// The microphone went away in the middle (unplugged, say).
    pub lost: bool,
}

/// What the interface shows of a recording under way.
#[derive(Default)]
pub struct Live {
    /// How long it is so far (ms).
    ms: AtomicU32,
    /// Its loudness every 100 ms (0 to 1).
    levels: Mutex<Vec<f32>>,
}

impl Live {
    pub fn ms(&self) -> u32 {
        self.ms.load(Ordering::Relaxed)
    }

    /// The last `n` points of its shape (all of them, when fewer).
    pub fn last(&self, n: usize) -> Vec<f32> {
        let levels = self.levels.lock().unwrap_or_else(PoisonError::into_inner);
        levels[levels.len().saturating_sub(n)..].to_vec()
    }

    pub fn points(&self) -> usize {
        self.levels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    fn push(&self, level: f32) {
        self.levels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(level);
    }
}

/// A recording under way; dropping it throws it away.
pub struct Recorder {
    to: Sender<In>,
    pub live: Arc<Live>,
}

impl Recorder {
    /// Opens the microphone (the one chosen in the settings, or Windows'
    /// default) and records through `noise` until `stop`, when the file
    /// is written at `path` (or, `in_memory`, kept in memory alone), or
    /// `cancel`. `done` hears how it ended, from the recording's thread.
    pub fn start(
        noise: Noise,
        path: PathBuf,
        in_memory: bool,
        done: impl FnOnce(Ended) + Send + 'static,
    ) -> Result<Recorder, String> {
        let (to, from) = mpsc::channel();
        let live = Arc::new(Live::default());
        let (own, shown) = (to.clone(), live.clone());
        std::thread::Builder::new()
            .name("voz-gravacao".into())
            .spawn(move || done(record(noise, &path, in_memory, &own, &from, &shown)))
            .map_err(|e| e.to_string())?;
        Ok(Recorder { to, live })
    }

    /// Ends it, to keep it: the file is written.
    pub fn stop(&self) {
        let _ = self.to.send(In::Stop);
    }
}

impl Drop for Recorder {
    /// Throws it away, unless it was stopped (the thread is gone by then,
    /// or reads the stop first).
    fn drop(&mut self) {
        let _ = self.to.send(In::Cancel);
    }
}

/// The recording's thread: from the microphone opening to the file.
fn record(
    noise: Noise,
    path: &Path,
    in_memory: bool,
    to: &Sender<In>,
    from: &Receiver<In>,
    live: &Live,
) -> Ended {
    let host = cpal::default_host();
    let mut opened = None;
    for device in crate::devices::inputs(&host) {
        match open(&device, to) {
            Ok(o) => {
                opened = Some(o);
                break;
            }
            Err(e) => crate::logln!("voz: mensagem de voz: {e}"),
        }
    }
    let Some((stream, channels, rate)) = opened else {
        return Ended::Failed(t!("voice.no_mic").into());
    };
    crate::logln!("voz: gravando uma mensagem de voz ({channels} canais, {rate} Hz)");
    let made = Cleaner::new(channels, rate, noise).and_then(|c| Ok((c, Take::new()?)));
    let (mut cleaner, mut take) = match made {
        Ok(m) => m,
        Err(e) => return Ended::Failed(tf!("memo.failed", e = e)),
    };
    let mut clean = Vec::new();
    let mut lost = false;
    let mut feed = |data: &[f32], take: &mut Take| -> Result<(), String> {
        cleaner.feed(data, &mut clean);
        let fed = take.push(&clean, live);
        clean.clear();
        fed
    };
    let kept = loop {
        // A microphone that stops sending (one Windows took away without
        // a word) still lets a stop through.
        match from.recv_timeout(Duration::from_millis(500)) {
            Ok(In::Sound(data)) => {
                if let Err(e) = feed(&data, &mut take) {
                    return Ended::Failed(tf!("memo.failed", e = e));
                }
                if take.ms() >= MAX_MS {
                    break true;
                }
            }
            Ok(In::Stop) => break true,
            Ok(In::Lost) => {
                lost = true;
                break true;
            }
            Ok(In::Cancel) | Err(RecvTimeoutError::Disconnected) => break false,
            Err(RecvTimeoutError::Timeout) => {}
        }
    };
    // Closed here, on the thread it opened on.
    drop(stream);
    if !kept {
        return Ended::Cancelled;
    }
    // What the microphone caught before it closed.
    while let Ok(In::Sound(data)) = from.try_recv() {
        if take.ms() < MAX_MS && feed(&data, &mut take).is_err() {
            break;
        }
    }
    let full = take.ms() >= MAX_MS;
    if take.ms() < MIN_MS {
        return Ended::Failed(t!("memo.too_short").into());
    }
    let (bytes, ms, wave) = match take.finish() {
        Ok(done) => done,
        Err(e) => return Ended::Failed(tf!("memo.failed", e = e)),
    };
    crate::logln!("voz: mensagem de voz de {} ms, {} bytes", ms, bytes.len());
    if in_memory {
        return Ended::Recorded(Recorded {
            path: path.to_path_buf(),
            bytes: Some(Arc::new(bytes)),
            ms,
            wave,
            full,
            lost,
        });
    }
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(path, &bytes));
    if let Err(e) = written {
        return Ended::Failed(tf!("memo.failed", e = e));
    }
    Ended::Recorded(Recorded {
        path: path.to_path_buf(),
        bytes: None,
        ms,
        wave,
        full,
        lost,
    })
}

/// Opens one microphone, sending what it hears to the recording's thread:
/// the stream, and its channels and rate.
fn open(device: &cpal::Device, to: &Sender<In>) -> Result<(cpal::Stream, usize, u32), String> {
    let supported = device.default_input_config().map_err(|e| e.to_string())?;
    let format = supported.sample_format();
    let config = supported.config();
    let (channels, rate) = (usize::from(config.channels.max(1)), config.sample_rate);
    let stream = match format {
        SampleFormat::F32 => input::<f32>(device, config, to.clone()),
        SampleFormat::I16 => input::<i16>(device, config, to.clone()),
        SampleFormat::I32 => input::<i32>(device, config, to.clone()),
        SampleFormat::U16 => input::<u16>(device, config, to.clone()),
        other => return Err(format!("formato de microfone sem suporte: {other:?}")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, channels, rate))
}

fn input<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    to: Sender<In>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let lost = to.clone();
    device
        .build_input_stream::<T, _, _>(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                let sound = data
                    .iter()
                    .map(|&s| <f32 as FromSample<T>>::from_sample_(s))
                    .collect();
                let _ = to.send(In::Sound(sound));
            },
            // An overrun needs nothing; a device that went away ends the
            // recording, keeping what it had (audio.rs `device_error`).
            move |err: cpal::Error| {
                use cpal::ErrorKind;
                if matches!(
                    err.kind(),
                    ErrorKind::StreamInvalidated
                        | ErrorKind::DeviceNotAvailable
                        | ErrorKind::DeviceChanged
                ) {
                    let _ = lost.send(In::Lost);
                }
            },
            None,
        )
        .map_err(|e| e.to_string())
}

/// The recording so far: its packets and the shape of its sound.
struct Take {
    encoder: opus::Encoder,
    /// The encoder's delay, in samples: what a player skips at the start.
    pre_skip: u16,
    /// Sound waiting to fill a packet.
    waiting: Vec<f32>,
    packets: Vec<Vec<u8>>,
    /// The samples taken in (at 48 kHz).
    samples: u64,
    /// The energy of the 100 ms being measured (the sum of its squares),
    /// and how many of its packets went in.
    energy: f32,
    measured: u32,
    levels: Vec<f32>,
}

impl Take {
    fn new() -> Result<Take, String> {
        let mut encoder = opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Voip)
            .map_err(|e| e.to_string())?;
        encoder
            .set_bitrate(opus::Bitrate::Bits(BITRATE))
            .map_err(|e| e.to_string())?;
        let _ = encoder.set_signal(opus::Signal::Voice);
        let pre_skip = encoder
            .get_lookahead()
            .ok()
            .and_then(|n| u16::try_from(n).ok())
            .unwrap_or(312);
        Ok(Take {
            encoder,
            pre_skip,
            waiting: Vec::with_capacity(2 * FRAME),
            packets: Vec::new(),
            samples: 0,
            energy: 0.0,
            measured: 0,
            levels: Vec::new(),
        })
    }

    fn ms(&self) -> u32 {
        u32::try_from(self.samples * 1000 / u64::from(RATE)).unwrap_or(u32::MAX)
    }

    /// Cleaned sound in (48 kHz); each new point of its shape to `live`.
    fn push(&mut self, sound: &[f32], live: &Live) -> Result<(), String> {
        self.samples += sound.len() as u64;
        live.ms.store(self.ms(), Ordering::Relaxed);
        self.waiting.extend_from_slice(sound);
        while self.waiting.len() >= FRAME {
            let packet: Vec<f32> = self.waiting.drain(..FRAME).collect();
            self.energy += packet.iter().map(|s| s * s).sum::<f32>();
            self.measured += 1;
            if self.measured == POINT_PACKETS {
                let level = self.level();
                self.levels.push(level);
                live.push(level);
                (self.energy, self.measured) = (0.0, 0);
            }
            self.encode(&packet)?;
        }
        Ok(())
    }

    /// How loud the 100 ms measured so far are, as a point of the shape.
    fn level(&self) -> f32 {
        let n = self.measured.max(1) as f32 * FRAME as f32;
        height((self.energy / n).sqrt())
    }

    fn encode(&mut self, pcm: &[f32]) -> Result<(), String> {
        let mut out = [0u8; 1500];
        let n = self
            .encoder
            .encode_float(pcm, &mut out)
            .map_err(|e| e.to_string())?;
        self.packets.push(out[..n].to_vec());
        Ok(())
    }

    /// The file, its length (ms) and its shape. The last packet is filled
    /// with silence, and the encoder gets its delay's worth more, so the
    /// end of the sound comes out of it.
    fn finish(mut self) -> Result<(Vec<u8>, u32, Vec<u8>), String> {
        let needed = self.samples + u64::from(self.pre_skip);
        while (self.packets.len() as u64) * ogg::PACKET < needed {
            let mut pcm = std::mem::take(&mut self.waiting);
            pcm.resize(FRAME, 0.0);
            self.encode(&pcm)?;
        }
        if self.measured > 0 {
            self.levels.push(self.level());
        }
        let serial = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(1, |d| d.subsec_nanos() ^ std::process::id());
        let bytes = ogg::opus_file(
            &self.packets,
            self.pre_skip,
            self.samples,
            serial,
            opus::version(),
        );
        Ok((bytes, self.ms(), shape(&self.levels)))
    }
}

/// How tall a point of the shape is (0 to 1) for the loudness (RMS) of its
/// 100 ms: the square root of it against a loud voice (-6 dBFS), so the
/// syllables stand out from the pauses without the quiet ones vanishing.
fn height(rms: f32) -> f32 {
    (rms / 0.5).sqrt().clamp(0.0, 1.0)
}

/// The points that go with the message (0 to 255): one per 100 ms, or for
/// a longer one MAX_POINTS, each the loudest of its stretch.
fn shape(levels: &[f32]) -> Vec<u8> {
    let n = levels.len();
    let points = n.min(MAX_POINTS);
    (0..points)
        .map(|i| {
            let from = i * n / points;
            let to = ((i + 1) * n / points).max(from + 1);
            let loudest = levels[from..to].iter().copied().fold(0.0, f32::max);
            (loudest * 255.0).round() as u8
        })
        .collect()
}
