//! Share: the phone's sound for the browser, and a browser's microphone for the phone. x86sim ctl simaudio (the
//! phone's coreaudiod, one a boot) offers every output stream of the phone on its tap, `<state dir>/simaudio-tap.sock`
//! (protocol there). An `Audio` a phone, started by the first listener, mixes those streams to 48 kHz stereo on a
//! 10 ms clock and encodes each 10 ms once for every listener: Opus (libopus, built from source into the binary) or
//! 16-bit PCM for a browser without WebCodecs. A stream is held back until it has a cycle and 10 ms queued (the phone
//! writes in IO cycles of ~10 ms) and trimmed when it piles up, so the server adds ~10-20 ms. Nothing is sent while
//! the phone is silent (no stream open). A listener's microphone (16-bit mono 48 kHz from the page) goes back on the
//! tap; simaudio gives it to the phone's input streams while it arrives.
use super::video::{self, Out};
use crate::instance::Instance;
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const RATE: u32 = 48000;
/// frames a packet (10 ms)
pub const FRAMES: usize = 480;
pub const KIND_OPUS: u8 = 3;
pub const KIND_PCM: u8 = 4;
/// a browser's microphone frame on the socket (first byte of a binary message, then s16 LE mono 48 kHz)
pub const KIND_MIC: u8 = 5;

const OP_OPEN: u8 = 1;
const OP_DATA: u8 = 2;
const OP_CLOSE: u8 = 3;
const OP_MIC: u8 = 4;
const OP_MIC_OFF: u8 = 5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Codec {
    Opus,
    Pcm,
}

struct Sub {
    id: u64,
    tx: SyncSender<Out>,
    codec: Codec,
    /// lost a packet or just joined: the next packet is marked as a new start (the page re-anchors its schedule)
    restart: bool,
}

pub struct Audio {
    phone: String,
    tap: PathBuf,
    subs: Mutex<Vec<Sub>>,
    /// the tap's write side (the microphone)
    tap_w: Mutex<Option<UnixStream>>,
    mic_owner: Mutex<Option<u64>>,
}

fn hub() -> &'static Mutex<HashMap<String, Arc<Audio>>> {
    static H: OnceLock<Mutex<HashMap<String, Arc<Audio>>>> = OnceLock::new();
    H.get_or_init(Default::default)
}

/// Subscribes `tx` to the phone's sound, starting its mixer if needed. Returns an id for `leave`.
pub fn join(inst: &Instance, tx: SyncSender<Out>, codec: Codec) -> (Arc<Audio>, u64) {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut h = hub().lock().unwrap();
    let a = h
        .entry(inst.id.clone())
        .or_insert_with(|| {
            let a = Arc::new(Audio { phone: inst.id.clone(), tap: crate::rundir::sockets(&inst.state_dir).join("simaudio-tap.sock"), subs: Mutex::new(vec![]), tap_w: Mutex::new(None), mic_owner: Mutex::new(None) });
            let a2 = a.clone();
            std::thread::Builder::new().name(format!("audio-{}", inst.id)).spawn(move || a2.run()).ok();
            a
        })
        .clone();
    a.subs.lock().unwrap().push(Sub { id, tx, codec, restart: true });
    (a, id)
}

/// The phone's mixer for the microphone of a viewer who is not listening (joins with no sound)
pub fn get(inst: &Instance) -> Arc<Audio> {
    let (a, id) = join(inst, std::sync::mpsc::sync_channel(1).0, Codec::Pcm);
    a.leave(id);
    a
}

/// One output stream of the phone, as 48 kHz stereo
struct Stream {
    rate: u32,
    ch: usize,
    buf: VecDeque<f32>,
    /// resampler (44.1 kHz): the position in the input after the last frame, the last input frame
    frac: f64,
    prev: [f32; 2],
    /// frames in the phone's last write (its IO cycle)
    chunk: usize,
    starved: bool,
    closed: bool,
    /// the least queued after a tick over the last second: what never got used is latency, dropped
    low: usize,
    ticks: u32,
}

impl Stream {
    fn new(rate: u32, ch: usize) -> Stream {
        Stream { rate, ch, buf: VecDeque::new(), frac: 0.0, prev: [0.0; 2], chunk: FRAMES, starved: true, closed: false, low: usize::MAX, ticks: 0 }
    }

    fn push(&mut self, pcm: &[u8]) {
        let n = pcm.len() / 4 / self.ch;
        let frame = |i: usize| -> [f32; 2] {
            let s = |k: usize| f32::from_le_bytes(pcm[(i * self.ch + k) * 4..(i * self.ch + k) * 4 + 4].try_into().unwrap());
            if self.ch == 1 {
                let v = s(0);
                [v, v]
            } else {
                [s(0), s(1)]
            }
        };
        if n == 0 {
            return;
        }
        let before = self.buf.len() / 2;
        if self.rate == RATE {
            for i in 0..n {
                self.buf.extend(frame(i));
            }
        } else {
            // linear: position 0 is the previous frame, 1 the first new one
            let step = self.rate as f64 / RATE as f64;
            let mut t = self.frac;
            while t < n as f64 {
                let i = t.floor() as usize;
                let a = if i == 0 { self.prev } else { frame(i - 1) };
                let b = frame(i);
                let f = (t - i as f64) as f32;
                self.buf.extend([a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]);
                t += step;
            }
            self.frac = t - n as f64;
            self.prev = frame(n - 1);
        }
        self.chunk = self.buf.len() / 2 - before;
    }

    /// adds this tick's frames to `mix`; false while the stream is held back
    fn mix_into(&mut self, mix: &mut [f32]) -> bool {
        let have = self.buf.len() / 2;
        let chunk = self.chunk.max(FRAMES);
        if self.starved {
            if have < FRAMES + chunk && !(self.closed && have > 0) {
                return false;
            }
            self.starved = false;
        }
        // piled up (the phone's clock ran ahead, or we were descheduled): back to the start level
        if have > chunk + FRAMES * 10 {
            let drop = have - (chunk + FRAMES * 2);
            self.buf.drain(..drop * 2);
        }
        let take = FRAMES.min(self.buf.len() / 2);
        for (k, v) in self.buf.drain(..take * 2).enumerate() {
            mix[k] += v;
        }
        if take < FRAMES {
            self.starved = true;
            self.low = usize::MAX;
            self.ticks = 0;
        } else {
            // a hiccup (the phone's IO thread or ours late, then catching up) leaves frames queued for good: a second
            // in which the queue never went below 10 ms gives back all but 5 ms of it
            self.low = self.low.min(self.buf.len() / 2);
            self.ticks += 1;
            if self.ticks >= 100 {
                if self.low > FRAMES {
                    self.buf.drain(..(self.low - FRAMES / 2) * 2);
                }
                self.low = usize::MAX;
                self.ticks = 0;
            }
        }
        true
    }
}

fn read_msg(s: &mut UnixStream) -> std::io::Result<(u8, u32, Vec<u8>)> {
    let mut h = [0u8; 9];
    s.read_exact(&mut h)?;
    let n = u32::from_le_bytes(h[5..9].try_into().unwrap()) as usize;
    if n > 1 << 22 {
        return Err(std::io::Error::other("tap message too large"));
    }
    let mut p = vec![0u8; n];
    s.read_exact(&mut p)?;
    Ok((h[0], u32::from_le_bytes(h[1..5].try_into().unwrap()), p))
}

fn tap_msg(op: u8, payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(9 + payload.len());
    v.push(op);
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    v.extend_from_slice(payload);
    v
}

fn now_us() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_micros() as u64).unwrap_or(0)
}

impl Audio {
    pub fn leave(&self, id: u64) {
        self.subs.lock().unwrap().retain(|s| s.id != id);
        self.mic_off(id);
    }

    /// 16-bit mono 48 kHz frames from viewer `id`'s microphone (the last viewer to send one owns the microphone)
    pub fn mic(&self, id: u64, s16: &[u8]) {
        *self.mic_owner.lock().unwrap() = Some(id);
        let f: Vec<u8> = s16.as_chunks::<2>().0.iter().flat_map(|c| (i16::from_le_bytes(*c) as f32 / 32768.0).to_le_bytes()).collect();
        self.tap_write(&tap_msg(OP_MIC, &f));
    }

    pub fn mic_off(&self, id: u64) {
        let mut o = self.mic_owner.lock().unwrap();
        if *o == Some(id) {
            *o = None;
            drop(o);
            self.tap_write(&tap_msg(OP_MIC_OFF, &[]));
        }
    }

    fn tap_write(&self, m: &[u8]) {
        let mut w = self.tap_w.lock().unwrap();
        if let Some(s) = w.as_mut() {
            if s.write_all(m).is_err() {
                *w = None;
            }
        }
    }

    fn run(self: Arc<Self>) {
        let mut empty_since: Option<Instant> = None;
        loop {
            // no listener and no microphone for a while: the mixer ends (a new listener starts a new one)
            {
                let mut h = hub().lock().unwrap();
                if self.idle() {
                    if empty_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(5) {
                        h.remove(&self.phone);
                        return;
                    }
                } else {
                    empty_since = None;
                }
            }
            match UnixStream::connect(&self.tap) {
                Ok(s) => {
                    self.session(s);
                    // ended for want of listeners: gone unless one joined meanwhile
                    let mut h = hub().lock().unwrap();
                    if self.idle() {
                        h.remove(&self.phone);
                        return;
                    }
                }
                Err(_) => std::thread::sleep(Duration::from_millis(1000)),
            }
        }
    }

    /// One connection to the tap: a reader thread fills the streams, this thread mixes and sends every 10 ms
    fn session(&self, s: UnixStream) {
        let _ = s.set_write_timeout(Some(Duration::from_millis(200)));
        *self.tap_w.lock().unwrap() = s.try_clone().ok();
        let streams: Arc<Mutex<HashMap<u32, Stream>>> = Default::default();
        let alive = Arc::new(AtomicBool::new(true));
        let reader = {
            let (streams, alive) = (streams.clone(), alive.clone());
            let Ok(mut r) = s.try_clone() else { return };
            std::thread::spawn(move || {
                while let Ok((op, sid, p)) = read_msg(&mut r) {
                    let mut st = streams.lock().unwrap();
                    match op {
                        OP_OPEN if p.len() >= 8 => {
                            let rate = u32::from_le_bytes(p[0..4].try_into().unwrap());
                            let ch = u32::from_le_bytes(p[4..8].try_into().unwrap()).clamp(1, 2) as usize;
                            st.insert(sid, Stream::new(rate, ch));
                        }
                        OP_DATA => {
                            if let Some(x) = st.get_mut(&sid) {
                                x.push(&p);
                            }
                        }
                        OP_CLOSE => {
                            if let Some(x) = st.get_mut(&sid) {
                                x.closed = true;
                            }
                        }
                        _ => {}
                    }
                }
                alive.store(false, Ordering::Relaxed);
            })
        };
        let mut opus: Option<opus::Encoder> = None;
        let mut mix = vec![0f32; FRAMES * 2];
        let mut out = vec![0u8; 4000];
        let tick = Duration::from_micros(1_000_000 * FRAMES as u64 / RATE as u64);
        let mut next = Instant::now();
        let mut quiet = 0u32;
        while alive.load(Ordering::Relaxed) {
            next += tick;
            let now = Instant::now();
            if next > now {
                std::thread::sleep(next - now);
            } else if now - next > Duration::from_millis(200) {
                next = now;
            }
            if self.subs.lock().unwrap().is_empty() {
                // the microphone alone keeps the connection; nobody for 5 s ends it
                quiet = if self.idle() { quiet + 1 } else { 0 };
                if quiet > 500 {
                    break;
                }
                continue;
            }
            quiet = 0;
            mix.iter_mut().for_each(|v| *v = 0.0);
            let mut any = false;
            let mut open = false;
            {
                let mut st = streams.lock().unwrap();
                for x in st.values_mut() {
                    any |= x.mix_into(&mut mix);
                    open |= !x.closed;
                }
                st.retain(|_, x| !(x.closed && x.buf.is_empty()));
            }
            if !any && !open {
                // silent: nothing to send; the next sound starts fresh
                if let Some(e) = opus.as_mut() {
                    let _ = e.reset_state();
                }
                for s in self.subs.lock().unwrap().iter_mut() {
                    s.restart = true;
                }
                continue;
            }
            let t = now_us();
            let mut subs = self.subs.lock().unwrap();
            let mut opus_pkt: Option<(Vec<u8>, Vec<u8>)> = None;
            let mut pcm_pkt: Option<(Vec<u8>, Vec<u8>)> = None;
            subs.retain_mut(|sub| {
                let slot = if sub.codec == Codec::Opus { &mut opus_pkt } else { &mut pcm_pkt };
                if slot.is_none() {
                    let payload = match sub.codec {
                        Codec::Opus => {
                            let e = opus.get_or_insert_with(|| {
                                let mut e = opus::Encoder::new(RATE, opus::Channels::Stereo, opus::Application::LowDelay).expect("opus");
                                let _ = e.set_bitrate(opus::Bitrate::Bits(128_000));
                                e
                            });
                            let n = e.encode_float(&mix, &mut out).unwrap_or(0);
                            out[..n].to_vec()
                        }
                        Codec::Pcm => mix.iter().flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect(),
                    };
                    let kind = if sub.codec == Codec::Opus { KIND_OPUS } else { KIND_PCM };
                    *slot = Some((video::packet(kind, false, RATE, 2, t, &payload), video::packet(kind, true, RATE, 2, t, &payload)));
                }
                let (cont, start) = slot.as_ref().unwrap();
                match sub.tx.try_send(Out::Bin(if sub.restart { start.clone() } else { cont.clone() })) {
                    Ok(()) => {
                        sub.restart = false;
                        true
                    }
                    Err(TrySendError::Full(_)) => {
                        sub.restart = true;
                        true
                    }
                    Err(TrySendError::Disconnected(_)) => false,
                }
            });
        }
        let _ = s.shutdown(std::net::Shutdown::Both);
        let _ = reader.join();
        *self.tap_w.lock().unwrap() = None;
    }

    fn idle(&self) -> bool {
        self.subs.lock().unwrap().is_empty() && self.mic_owner.lock().unwrap().is_none()
    }
}

/// What the phone played: every output stream of the tap mixed to 48 kHz stereo (interleaved), `x86sim audio record`
pub struct Recording {
    pub mix: Vec<f32>,
    /// output streams seen (open, or already open when the recording started)
    pub streams: usize,
}

/// Records the phone's output for `secs` seconds from its tap. Each write is placed by when it arrived (the phone writes
/// in IO cycles of ~10 ms, as it plays) and a stream is kept continuous across its bursts; streams at other rates or
/// mono are converted as for a listener (Stream). `stop` (a signal the recorder caught: `x86sim audio record stop`,
/// Ctrl-C) ends it early with what it has; an MCP call that is cancelled ends it early too, as an error.
pub fn record(inst: &Instance, secs: f64, stop: &dyn Fn() -> bool) -> std::io::Result<Recording> {
    record_from(UnixStream::connect(tap(inst))?, secs, stop)
}

/// The phone's tap socket (simaudio's): there while the phone runs
pub fn tap(inst: &Instance) -> PathBuf {
    crate::rundir::sockets(&inst.state_dir).join("simaudio-tap.sock")
}

/// The longest recording (`x86sim audio record --secs`, MCP sim_record_audio secs): the mix is held in memory, an hour
/// is ~1.4 GB
pub const MAX_SECS: f64 = 3600.0;

/// `secs` when it is a recording's length: more than 0, at most MAX_SECS
pub fn valid_secs(secs: f64) -> Option<f64> {
    Some(secs).filter(|s| *s > 0.0 && *s <= MAX_SECS)
}

/// A recording of what the phone played, written as a WAV (`x86sim audio record --json`, MCP sim_record_audio)
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default, schemars::JsonSchema)]
pub struct Recorded {
    pub schema: crate::json::Schema<1>,
    pub phone: String,
    /// the .wav: 16-bit PCM, 48 kHz stereo
    pub path: PathBuf,
    /// its size
    pub bytes: u64,
    /// how long it recorded (less than asked when it was stopped early)
    pub duration_ms: u64,
    /// output streams the phone had open while it recorded (0: it played nothing)
    pub streams: usize,
    /// the loudest sample, dBFS (-120: silence)
    pub peak_dbfs: f64,
    /// the whole recording's RMS level, dBFS (-120: silence)
    pub rms_dbfs: f64,
    /// where there was sound (100 ms windows above -50 dBFS, gaps under 250 ms joined), in seconds from the start;
    /// empty: silent
    pub sound: Vec<Span>,
}

/// A stretch with sound, in seconds from the recording's start
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, Default, schemars::JsonSchema)]
pub struct Span {
    pub start: f64,
    pub end: f64,
}

/// Records `secs` seconds of what the phone plays (`record`; `stop` ends it early) into a WAV at `out`, and its levels:
/// what `x86sim audio record` (and so record.rs's audio recordings) and MCP sim_record_audio do
pub fn record_wav(inst: &Instance, secs: f64, out: &std::path::Path, stop: &dyn Fn() -> bool) -> anyhow::Result<Recorded> {
    use anyhow::Context;
    let secs = valid_secs(secs).with_context(|| format!("secs {secs}: more than 0 and at most {MAX_SECS}"))?;
    let rec = record(inst, secs, stop).with_context(|| format!("{}'s sound (is the phone running?)", inst.name))?;
    write_wav(out, &rec.mix).with_context(|| format!("{}", out.display()))?;
    let (peak_dbfs, rms_dbfs, sound) = levels(&rec.mix);
    Ok(Recorded {
        phone: inst.name.clone(),
        path: out.to_path_buf(),
        bytes: std::fs::metadata(out)?.len(),
        duration_ms: (rec.mix.len() / 2) as u64 * 1000 / RATE as u64,
        streams: rec.streams,
        peak_dbfs,
        rms_dbfs,
        sound,
        ..Default::default()
    })
}

fn dbfs(x: f64) -> f64 {
    let d = if x > 0.0 { 20.0 * x.log10() } else { -120.0 };
    // one decimal: the summary's precision
    (d.max(-120.0) * 10.0).round() / 10.0
}

/// A 48 kHz stereo mix's peak and RMS (dBFS) and the stretches with sound
fn levels(mix: &[f32]) -> (f64, f64, Vec<Span>) {
    let peak = mix.iter().fold(0f32, |m, x| m.max(x.abs()));
    let rms = (mix.iter().map(|x| (*x as f64) * (*x as f64)).sum::<f64>() / mix.len().max(1) as f64).sqrt();
    let win = (0.1 * RATE as f64) as usize * 2;
    let mut spans: Vec<Span> = vec![];
    for (i, w) in mix.chunks(win).enumerate() {
        let r = (w.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / w.len() as f64).sqrt();
        if r > 0.0 && 20.0 * r.log10() > -50.0 {
            let t = i as f64 / 10.0;
            match spans.last_mut() {
                Some(s) if t - s.end < 0.25 => s.end = (i + 1) as f64 / 10.0,
                _ => spans.push(Span { start: t, end: (i + 1) as f64 / 10.0 }),
            }
        }
    }
    (dbfs(peak as f64), dbfs(rms), spans)
}

/// A 16-bit PCM WAV of a 48 kHz stereo mix
fn write_wav(path: &std::path::Path, mix: &[f32]) -> std::io::Result<()> {
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    let data = (mix.len() * 2) as u32;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?;
    f.write_all(&RATE.to_le_bytes())?;
    f.write_all(&(RATE * 4).to_le_bytes())?;
    f.write_all(&4u16.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&data.to_le_bytes())?;
    for x in mix {
        f.write_all(&((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())?;
    }
    f.flush()
}

fn record_from(s: UnixStream, secs: f64, stop: &dyn Fn() -> bool) -> std::io::Result<Recording> {
    let total = (secs.max(0.0) * RATE as f64) as usize;
    let mut mix = vec![0f32; total * 2];
    // a reader thread (whole messages, blocking), the arrival time taken as each message is read
    let (tx, rx) = std::sync::mpsc::channel::<(Instant, u8, u32, Vec<u8>)>();
    let mut r = s.try_clone()?;
    let t0 = Instant::now();
    let reader = std::thread::spawn(move || {
        while let Ok((op, sid, p)) = read_msg(&mut r) {
            if tx.send((Instant::now(), op, sid, p)).is_err() {
                break;
            }
        }
    });
    let end = t0 + Duration::from_secs_f64(secs.max(0.0));
    // stream id -> (its converter, the output frame after its last write)
    let mut streams: HashMap<u32, (Stream, Option<f64>)> = HashMap::new();
    let mut seen = 0usize;
    loop {
        let now = Instant::now();
        if now >= end {
            break;
        }
        if crate::cancel::requested() {
            let _ = s.shutdown(std::net::Shutdown::Both);
            let _ = reader.join();
            return Err(std::io::Error::other("cancelled"));
        }
        if stop() {
            // what it has: the mix up to now
            mix.truncate(((now - t0).as_secs_f64() * RATE as f64) as usize * 2);
            break;
        }
        // wakes every 100 ms to see whether the call was cancelled
        let (at, op, sid, p) = match rx.recv_timeout((end - now).min(Duration::from_millis(100))) {
            Ok(m) => m,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => break,
        };
        match op {
            OP_OPEN if p.len() >= 8 => {
                let rate = u32::from_le_bytes(p[0..4].try_into().unwrap()).max(1);
                let ch = u32::from_le_bytes(p[4..8].try_into().unwrap()).clamp(1, 2) as usize;
                streams.insert(sid, (Stream::new(rate, ch), None));
                seen += 1;
            }
            OP_DATA => {
                if let Some((st, next)) = streams.get_mut(&sid) {
                    st.push(&p);
                    let frames = st.buf.len() / 2;
                    let arrived = (at - t0).as_secs_f64() * RATE as f64 - frames as f64;
                    // by arrival, unless it continues the stream's last write (within 250 ms)
                    let start = next.filter(|n| (*n - arrived).abs() < 0.25 * RATE as f64).unwrap_or(arrived.max(0.0));
                    let o = start as usize * 2;
                    for (k, v) in st.buf.drain(..).enumerate() {
                        if let Some(m) = mix.get_mut(o + k) {
                            *m += v;
                        }
                    }
                    *next = Some(start + frames as f64);
                }
            }
            OP_CLOSE => drop(streams.remove(&sid)),
            _ => {}
        }
    }
    let _ = s.shutdown(std::net::Shutdown::Both);
    let _ = reader.join();
    Ok(Recording { mix, streams: seen })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm(v: &[f32]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_le_bytes()).collect()
    }

    #[test]
    fn resamples_and_holds_back() {
        let mut s = Stream::new(44100, 1);
        s.push(&pcm(&vec![0.5; 441]));
        // 10 ms at 44.1 kHz is 10 ms at 48 kHz, stereo
        assert!((s.buf.len() / 2).abs_diff(480) <= 1);
        assert!(s.buf.iter().skip(4).all(|v| (*v - 0.5).abs() < 1e-6));
        let mut mix = vec![0f32; FRAMES * 2];
        assert!(!s.mix_into(&mut mix), "held back until a cycle and 10 ms are queued");
        for _ in 0..3 {
            s.push(&pcm(&vec![0.5; 441]));
        }
        assert!(s.mix_into(&mut mix));
        assert!((mix[100] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn trims_a_pile_up() {
        let mut s = Stream::new(48000, 2);
        s.push(&pcm(&vec![0.1; 512 * 2]));
        for _ in 0..30 {
            s.push(&pcm(&vec![0.1; 512 * 2]));
        }
        let mut mix = vec![0f32; FRAMES * 2];
        assert!(s.mix_into(&mut mix));
        assert!(s.buf.len() / 2 <= 512 + FRAMES * 2);
    }

    #[test]
    fn gives_back_unused_queue() {
        let mut s = Stream::new(48000, 2);
        let mut mix = vec![0f32; FRAMES * 2];
        // 60 ms more than the ticks use, steadily
        s.push(&pcm(&vec![0.1; (FRAMES * 6 + FRAMES * 2) * 2]));
        s.chunk = FRAMES;
        for _ in 0..100 {
            s.push(&pcm(&vec![0.1; FRAMES * 2]));
            s.chunk = FRAMES;
            assert!(s.mix_into(&mut mix));
        }
        assert!(s.buf.len() / 2 <= FRAMES, "{}", s.buf.len() / 2);
    }

    #[test]
    fn opus_encodes_10ms() {
        let mut e = opus::Encoder::new(RATE, opus::Channels::Stereo, opus::Application::LowDelay).unwrap();
        let mut out = [0u8; 4000];
        let n = e.encode_float(&[0.0; FRAMES * 2], &mut out).unwrap();
        assert!(n > 0);
    }
    #[test]
    fn records_by_arrival_converted() {
        let (mut a, b) = UnixStream::pair().unwrap();
        // a mono 24 kHz stream: 0.1 s of 0.5, as stereo 48 kHz (linear: the first frame ramps from the previous, 0)
        a.write_all(&tap_msg_sid(OP_OPEN, 7, &[24000u32.to_le_bytes(), 1u32.to_le_bytes()].concat())).unwrap();
        a.write_all(&tap_msg_sid(OP_DATA, 7, &pcm(&vec![0.5; 2400]))).unwrap();
        a.write_all(&tap_msg_sid(OP_CLOSE, 7, &[])).unwrap();
        let r = record_from(b, 0.3, &|| false).unwrap();
        assert_eq!(r.streams, 1);
        assert_eq!(r.mix.len(), (0.3 * RATE as f64) as usize * 2);
        let loud: Vec<_> = r.mix.chunks(2).filter(|f| (f[0] - 0.5).abs() < 1e-6 && (f[1] - 0.5).abs() < 1e-6).collect();
        assert!(loud.len().abs_diff(4800) <= 2, "{} frames of 0.5", loud.len());
        assert!(r.mix.iter().all(|v| (0.0..=0.5 + 1e-6).contains(v)));
    }

    #[test]
    fn levels_and_spans() {
        // 1 s of 48 kHz stereo: 0.5 from 0.2 to 0.5 s, 0.25 from 0.6 to 0.7 s (a gap under 250 ms: one span)
        let mut mix = vec![0f32; 48000 * 2];
        let mut fill = |a: f64, b: f64, v: f32| mix[(a * 48000.0) as usize * 2..(b * 48000.0) as usize * 2].fill(v);
        fill(0.2, 0.5, 0.5);
        fill(0.6, 0.7, 0.25);
        let (peak, rms, spans) = levels(&mix);
        assert_eq!(peak, -6.0);
        assert!((rms - dbfs(((0.3 * 0.25 + 0.1 * 0.0625) / 1.0f64).sqrt())).abs() < 0.05, "{rms}");
        assert_eq!(spans, [Span { start: 0.2, end: 0.7 }]);
        // apart by 300 ms: two
        mix.fill(0.0);
        mix[..(0.1 * 48000.0) as usize * 2].fill(0.1);
        mix[(0.4 * 48000.0) as usize * 2..(0.5 * 48000.0) as usize * 2].fill(0.1);
        assert_eq!(levels(&mix).2, [Span { start: 0.0, end: 0.1 }, Span { start: 0.4, end: 0.5 }]);
        assert_eq!(levels(&[0.0; 960]), (-120.0, -120.0, vec![]));
    }

    #[test]
    fn wav_header_and_bounds() {
        let dir = crate::aot::scratch().join(format!("audio-wav-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.wav");
        write_wav(&p, &[0.5, -0.5, 2.0, -2.0]).unwrap();
        let b = std::fs::read(&p).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(b.len(), 44 + 8);
        assert_eq!(&b[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(b[4..8].try_into().unwrap()), 36 + 8);
        assert_eq!(u16::from_le_bytes(b[22..24].try_into().unwrap()), 2, "stereo");
        assert_eq!(u32::from_le_bytes(b[24..28].try_into().unwrap()), 48000);
        assert_eq!(u32::from_le_bytes(b[40..44].try_into().unwrap()), 8);
        let s: Vec<i16> = b[44..].chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
        assert_eq!(s, [16383, -16383, 32767, -32767], "clamped to full scale");
        assert_eq!(valid_secs(0.5), Some(0.5));
        assert_eq!(valid_secs(3600.0), Some(3600.0));
        for bad in [0.0, -1.0, 3600.5, f64::NAN, f64::INFINITY] {
            assert_eq!(valid_secs(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_cancelled_call_ends_the_recording() {
        let (_a, b) = UnixStream::pair().unwrap();
        let flag = std::sync::Arc::new(AtomicBool::new(false));
        crate::cancel::set(Some(flag.clone()));
        let f2 = flag.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            f2.store(true, Ordering::Relaxed);
        });
        let t0 = Instant::now();
        let r = record_from(b, 30.0, &|| false);
        crate::cancel::set(None);
        assert!(r.is_err() && t0.elapsed() < Duration::from_secs(2), "{:?}", t0.elapsed());
    }

    #[test]
    fn a_stop_keeps_what_it_has() {
        let (_a, b) = UnixStream::pair().unwrap();
        let t0 = Instant::now();
        let r = record_from(b, 30.0, &|| t0.elapsed() > Duration::from_millis(300)).unwrap();
        let secs = r.mix.len() as f64 / 2.0 / RATE as f64;
        assert!((0.3..1.0).contains(&secs) && t0.elapsed() < Duration::from_secs(2), "{secs} s");
    }

    fn tap_msg_sid(op: u8, sid: u32, p: &[u8]) -> Vec<u8> {
        let mut v = tap_msg(op, p);
        v[1..5].copy_from_slice(&sid.to_le_bytes());
        v
    }
}
