//! x86sim ctl audio: `x86sim audio record [--secs N] OUT.wav`, what the phone plays (share/audio.rs's record: every
//! output stream on simaudio's tap mixed to 48 kHz stereo) as a 16-bit WAV. Then a summary: streams, peak and RMS
//! (dBFS), and the stretches with sound. For checking an app's sounds without listening.
use anyhow::{bail, Context, Result};
use std::io::Write;
use x86sim_core::exit;
use x86sim_core::share::audio;

const RATE: f64 = audio::RATE as f64;
/// an hour: the mix is held in memory (~1.4 GB)
const MAX_SECS: f64 = 3600.0;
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
            "--secs" => match it.next().and_then(|s| s.parse::<f64>().ok()).filter(|s| *s > 0.0 && *s <= MAX_SECS) {
                Some(s) => secs = s,
                None => bail!(exit::fail(2, format!("x86sim audio record: --secs takes seconds, more than 0 and at most {MAX_SECS}"))),
            },
            o if !o.starts_with('-') => out = Some(o.to_string()),
            o => bail!(exit::fail(2, format!("x86sim audio record: {o}? ({USAGE})"))),
        }
    }
    let Some(out) = out else { bail!(exit::fail(2, USAGE)) };
    let inst = x86sim_core::instance::load(&x86sim_core::devlife::configured_device());
    eprintln!("recording {secs:.0} s of {} ...", inst.name);
    let rec = audio::record(&inst, secs).with_context(|| format!("{}'s sound (is the phone running?)", inst.name))?;
    let mix = rec.mix;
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
    println!("{out}: {secs:.1} s, {} stream(s), peak {:.1} dBFS, RMS {:.1} dBFS", rec.streams, db(peak as f64), db(rms));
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
