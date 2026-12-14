//! x86sim ctl audio: `x86sim audio record [--secs N] [--json] OUT.wav`, what the phone plays (share/audio.rs's
//! record_wav: every output stream on simaudio's tap mixed to 48 kHz stereo, as a 16-bit WAV, the same as MCP
//! sim_record_audio). Then a summary: streams, peak and RMS (dBFS), and the stretches with sound. For checking an app's
//! sounds without listening. Ctrl-C or SIGTERM ends it early: the WAV has what it recorded until then.
//! `x86sim audio record start OUT.wav [--max S] | stop | status`: the same in the background (core record.rs, which runs
//! this command as its recorder and stops it with SIGTERM), JSON answers as MCP sim_record_audio action=start|stop|status.
use super::{catch, stopped};
use anyhow::{bail, Result};
use x86sim_core::exit;
use x86sim_core::record::{self, Kind};
use x86sim_core::share::audio;

const USAGE: &str = "x86sim audio record [--secs N] [--json] OUT.wav | record start OUT.wav [--max S] | record stop | record status";

pub fn main(a: Vec<String>) -> Result<i32> {
    if a.first().map(String::as_str) != Some("record") {
        bail!(exit::fail(2, USAGE));
    }
    let inst = || x86sim_core::instance::load(&x86sim_core::devlife::configured_device());
    match a.get(1).map(String::as_str) {
        Some("start") => {
            let mut max = 300.0;
            let mut out = None;
            let mut it = a[2..].iter();
            while let Some(x) = it.next() {
                match x.as_str() {
                    "--max" => match it.next().and_then(|s| s.parse::<f64>().ok()).and_then(audio::valid_secs) {
                        Some(s) => max = s,
                        None => bail!(exit::fail(2, format!("x86sim audio record start: --max takes seconds, more than 0 and at most {}", audio::MAX_SECS))),
                    },
                    o if !o.starts_with('-') && out.is_none() => out = Some(o.to_string()),
                    o => bail!(exit::fail(2, format!("x86sim audio record start: {o}? ({USAGE})"))),
                }
            }
            let Some(out) = out else { bail!(exit::fail(2, USAGE)) };
            x86sim_core::json::print(&record::start_audio(&inst(), std::path::Path::new(&out), max)?)?;
            return Ok(0);
        }
        Some("stop") if a.len() == 2 => {
            x86sim_core::json::print(&record::stop_audio(&inst())?)?;
            return Ok(0);
        }
        Some("status") if a.len() == 2 => {
            x86sim_core::json::print(&record::status(&inst(), Kind::Audio)?)?;
            return Ok(0);
        }
        _ => {}
    }
    let mut secs = 10.0f64;
    let mut json = false;
    let mut out = None;
    let mut it = a[1..].iter();
    while let Some(x) = it.next() {
        match x.as_str() {
            "--secs" => match it.next().and_then(|s| s.parse::<f64>().ok()).and_then(audio::valid_secs) {
                Some(s) => secs = s,
                None => bail!(exit::fail(2, format!("x86sim audio record: --secs takes seconds, more than 0 and at most {}", audio::MAX_SECS))),
            },
            "--json" => json = true,
            o if !o.starts_with('-') && out.is_none() => out = Some(o.to_string()),
            o => bail!(exit::fail(2, format!("x86sim audio record: {o}? ({USAGE})"))),
        }
    }
    let Some(out) = out else { bail!(exit::fail(2, USAGE)) };
    let inst = inst();
    // a stop (record.rs's SIGTERM) or Ctrl-C ends it with what it has
    catch(&[libc::SIGINT, libc::SIGTERM]);
    eprintln!("recording {secs:.0} s of {} ...", inst.name);
    let r = audio::record_wav(&inst, secs, std::path::Path::new(&out), &stopped)?;
    if json {
        x86sim_core::json::print(&r)?;
        return Ok(0);
    }
    println!("{out}: {:.1} s, {} stream(s), peak {:.1} dBFS, RMS {:.1} dBFS", r.duration_ms as f64 / 1000.0, r.streams, r.peak_dbfs, r.rms_dbfs);
    let spans: Vec<String> = r.sound.iter().map(|s| format!("{:.1}-{:.1}s", s.start, s.end)).collect();
    println!("sound at: {}", if spans.is_empty() { "nothing (silent)".into() } else { spans.join(", ") });
    Ok(0)
}
