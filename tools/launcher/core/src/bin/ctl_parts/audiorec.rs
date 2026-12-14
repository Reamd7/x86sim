//! x86sim ctl audio: `x86sim audio record [--secs N] OUT.wav`, what the phone plays: every output stream on
//! simaudio's tap (<state>/simaudio-tap.sock, protocol in services/simaudio.rs) mixed into a 48 kHz stereo 16-bit WAV,
//! each chunk placed by when it arrived (the phone writes in ~10 ms IO cycles, as it plays). Then a summary: streams,
//! peak and RMS (dBFS), and the stretches with sound. For checking an app's sounds without listening.
use anyhow::{bail, Context, Result};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};
use x86sim_core::exit;

const RATE: f64 = 48000.0;
const USAGE: &str = "x86sim audio record [--secs N] OUT.wav";

pub fn main(a: Vec<String>) -> Result<i32> {
    if a.first().map(String::as_str) != Some("record") {
        bail!(exit::fail(2, USAGE));
    }
    let mut secs = 10.0f64;
    let mut out = None;
    let mut it = a[1..].iter();
    while let Some(x) = it.next() {
        match x.as_str() {
            "--secs" => secs = it.next().and_then(|s| s.parse().ok()).unwrap_or(secs),
            o if !o.starts_with('-') => out = Some(o.to_string()),
            o => bail!(exit::fail(2, format!("x86sim audio record: {o}? ({USAGE})"))),
        }
    }
    let Some(out) = out else { bail!(exit::fail(2, USAGE)) };
    let inst = x86sim_core::instance::load(&x86sim_core::devlife::configured_device());
    let sock = inst.state_dir.join("simaudio-tap.sock");
    let mut s = UnixStream::connect(&sock).with_context(|| format!("{} (is the phone running?)", sock.display()))?;
    s.set_read_timeout(Some(Duration::from_millis(100)))?;
    eprintln!("recording {secs:.0} s of {} ...", inst.name);
    let t0 = Instant::now();
    let total = (secs * RATE) as usize;
    let mut mix = vec![0f32; total * 2];
    // stream id -> (rate, channels, next output frame)
    let mut streams: std::collections::HashMap<u32, (f64, usize, Option<f64>)> = Default::default();
    let mut opened = 0usize;
    let mut buf: Vec<u8> = Vec::new();
    let mut b = vec![0u8; 1 << 16];
    while t0.elapsed().as_secs_f64() < secs {
        match s.read(&mut b) {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&b[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => continue,
            Err(e) => return Err(e.into()),
        }
        let now = t0.elapsed().as_secs_f64();
        let mut at = 0;
        while buf.len() - at >= 9 {
            let op = buf[at];
            let sid = u32::from_le_bytes(buf[at + 1..at + 5].try_into().unwrap());
            let len = u32::from_le_bytes(buf[at + 5..at + 9].try_into().unwrap()) as usize;
            if buf.len() - at < 9 + len {
                break;
            }
            let p = &buf[at + 9..at + 9 + len];
            match op {
                1 if len >= 8 => {
                    let rate = u32::from_le_bytes(p[0..4].try_into().unwrap()) as f64;
                    let ch = u32::from_le_bytes(p[4..8].try_into().unwrap()).max(1) as usize;
                    streams.insert(sid, (rate.max(1.0), ch, None));
                    opened += 1;
                }
                2 => {
                    if let Some((rate, ch, next)) = streams.get_mut(&sid) {
                        let frames = len / 4 / *ch;
                        let dur = frames as f64 / *rate;
                        // place by arrival, but keep a stream continuous (it arrives in bursts)
                        let start = next.filter(|n| (*n - (now - dur) * RATE).abs() < 0.25 * RATE).unwrap_or(((now - dur).max(0.0)) * RATE);
                        let sample = |f: usize, c: usize| f32::from_le_bytes(p[(f * *ch + c.min(*ch - 1)) * 4..(f * *ch + c.min(*ch - 1)) * 4 + 4].try_into().unwrap());
                        let outn = (dur * RATE) as usize;
                        for k in 0..outn {
                            let o = start as usize + k;
                            if o >= total {
                                break;
                            }
                            let src = ((k as f64) * *rate / RATE) as usize;
                            if src >= frames {
                                break;
                            }
                            mix[o * 2] += sample(src, 0);
                            mix[o * 2 + 1] += sample(src, 1);
                        }
                        *next = Some(start + outn as f64);
                    }
                }
                3 => drop(streams.remove(&sid)),
                _ => {}
            }
            at += 9 + len;
        }
        buf.drain(..at);
    }
    write_wav(&out, &mix)?;
    // summary
    let peak = mix.iter().fold(0f32, |m, x| m.max(x.abs()));
    let rms = (mix.iter().map(|x| (*x as f64) * (*x as f64)).sum::<f64>() / mix.len().max(1) as f64).sqrt();
    let db = |x: f64| if x > 0.0 { 20.0 * x.log10() } else { -120.0 };
    let win = (0.1 * RATE) as usize * 2;
    let mut spans: Vec<(f64, f64)> = vec![];
    for (i, w) in mix.chunks(win).enumerate() {
        let r = (w.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / w.len() as f64).sqrt();
        if db(r) > -50.0 {
            let t = i as f64 * 0.1;
            match spans.last_mut() {
                Some(s) if t - s.1 < 0.25 => s.1 = t + 0.1,
                _ => spans.push((t, t + 0.1)),
            }
        }
    }
    println!("{out}: {secs:.1} s, {opened} stream(s), peak {:.1} dBFS, RMS {:.1} dBFS", db(peak as f64), db(rms));
    println!("sound at: {}", if spans.is_empty() { "nothing (silent)".into() } else { spans.iter().map(|s| format!("{:.1}-{:.1}s", s.0, s.1)).collect::<Vec<_>>().join(", ") });
    Ok(0)
}

fn write_wav(path: &str, mix: &[f32]) -> Result<()> {
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    let data = (mix.len() * 2) as u32;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?;
    f.write_all(&(RATE as u32).to_le_bytes())?;
    f.write_all(&(RATE as u32 * 4).to_le_bytes())?;
    f.write_all(&4u16.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&data.to_le_bytes())?;
    for x in mix {
        f.write_all(&((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())?;
    }
    Ok(())
}
