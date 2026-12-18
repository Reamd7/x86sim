//! serve-sim's helper routes, so a viewer made for it (T3 Code's Device panel, through agent-device's device hub on a
//! Mac) shows and drives an x86Sim phone. serve-sim (github.com/EvanBacon/serve-sim) runs beside Apple's Simulator on
//! a Mac; here the same routes come from the hub's own streams and input (video.rs, server.rs `Input`):
//!
//! - `GET /vendor/serve-sim/helper/<phone>/stream.avcc`: H.264 as serve-sim frames it (StreamFormat.swift): chunks of
//!   a u32 big-endian length (tag + payload), a tag, the payload. 1: the avcC record (SPS / PPS), sent before the first
//!   key frame and again when it changes; 2: a key frame; 3: a delta frame (NAL units, each after its u32 length);
//!   4: a JPEG of the screen, sent first so the viewer shows something before the first key frame decodes.
//! - `GET …/stream.mjpeg` (`?raw=1`: the bare JPEGs), `GET …/config`, `GET …/health`.
//! - `GET /vendor/serve-sim/helper/ws?device=<phone>`: input. From us: 0x83 (input admitted), 0x82 + JSON
//!   {width, height, orientation[, inputUnavailable]} at the start and on every turn. From the viewer: 0x03 + JSON
//!   {type: begin|move|end, x, y} (0..1), 0x04 {button: home|app_switcher|lock}, 0x06 {type: down|up, usage},
//!   0x07 {orientation}; serve-sim's binary touches 0x10 / 0x11 too. Duo controls (0x10 + JSON) are answered "not
//!   here" (0x90).
//!
//! The picture is upright as the hub shows it (video::target), and `config` gives its size, so a viewer never turns
//! touches itself (T3 Code does only when a landscape phone reports a portrait size).
use super::server::{device, error, json_resp, socket_origin_ok, Grant, Input, Req};
use super::video::{self, Codec, Out, Screen, StreamKey};
use super::ws;
use super::Role;
use crate::hid;
use crate::instance::Instance;
use serde_json::{json, Value};
use std::io::Write;
use std::net::TcpStream;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const TAG_DESCRIPTION: u8 = 1;
const TAG_KEY: u8 = 2;
const TAG_DELTA: u8 = 3;
const TAG_SEED: u8 = 4;
const MSG_TOUCH: u8 = 0x03;
const MSG_BUTTON: u8 = 0x04;
const MSG_KEY: u8 = 0x06;
const MSG_ORIENTATION: u8 = 0x07;
const MSG_DUO: u8 = 0x10;
const MSG_MULTI: u8 = 0x11;
const TAG_CONFIG: u8 = 0x82;
const TAG_ADMITTED: u8 = 0x83;
const TAG_DUO_REPLY: u8 = 0x90;

/// The hub page's stream settings (server.rs `session` defaults), so a phone watched from both shares one encoder
const WIDTH: u32 = 720;
const QUALITY: u8 = 1;
const FPS: u32 = 30;

/// Answers a `/vendor/serve-sim/…` request (`rest`: the path's segments after those two)
pub fn handle(mut s: TcpStream, req: &Req, g: &Grant, rest: &[&str], visible: impl Fn(&str) -> bool) {
    if req.method != "GET" {
        return error(&mut s, 405, "GET only");
    }
    match rest {
        ["helper", "ws"] => {
            let id = req.query.get("device").map(String::as_str).unwrap_or("");
            if !visible(id) {
                return error(&mut s, 404, "no such device");
            }
            let Some(inst) = device(&mut s, id) else {
                return;
            };
            if !socket_origin_ok(req) {
                return error(&mut s, 403, "cross-origin socket");
            }
            let Some(key) = req.headers.get("sec-websocket-key") else {
                return error(&mut s, 400, "not a websocket");
            };
            let resp = format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n", ws::accept_key(key));
            if s.write_all(resp.as_bytes()).is_ok() {
                input(s, inst, g.role == Role::Control);
            }
        }
        ["helper", id, what] if visible(id) => {
            let Some(inst) = device(&mut s, id) else {
                return;
            };
            match *what {
                "stream.avcc" => avcc(s, &inst),
                "stream.mjpeg" => mjpeg(s, &inst, req.query.contains_key("raw")),
                "config" => json_resp(&mut s, 200, &config(&inst, &mut 0)),
                "health" => json_resp(&mut s, 200, &json!({"status": "ok"})),
                _ => error(&mut s, 404, "not served here"),
            }
        }
        _ => error(&mut s, 404, "not served here"),
    }
}

/// The screen as streamed: its size upright (device pixels) and serve-sim's name for the device orientation
fn config(inst: &Instance, orient: &mut u32) -> Value {
    let t = video::target(inst, orient);
    let o = match *orient {
        90 => "landscape_left",
        180 => "portrait_upside_down",
        270 => "landscape_right",
        _ => "portrait",
    };
    json!({"width": t.size.0, "height": t.size.1, "orientation": o})
}

/// serve-sim's orientation name as ours (hid::ORIENTATIONS)
fn orientation_name(o: &str) -> Option<&'static str> {
    hid::orientation_name(&o.replace('_', ""))
}

fn stream_head(s: &mut TcpStream, ctype: &str) -> bool {
    let _ = s.set_write_timeout(Some(Duration::from_secs(10)));
    let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n");
    s.write_all(head.as_bytes()).is_ok()
}

/// Joins the hub's stream of `inst` in `codec` and hands each packet's payload (after video.rs's header) to `f`
/// until it returns false or the stream ends
fn watch(inst: &Instance, codec: Codec, mut f: impl FnMut(&[u8], bool) -> bool) {
    let (tx, rx) = mpsc::sync_channel::<Out>(6);
    let key = StreamKey { phone: inst.id.clone(), codec, width: WIDTH, quality: QUALITY, fps: FPS, screen: Screen::Auto };
    let (streamer, sub) = video::join(inst, key, tx);
    for m in rx {
        if let Out::Video(p, key) = m {
            if p.len() > video::HDR_LEN && !f(&p[video::HDR_LEN..], key) {
                break;
            }
        }
    }
    streamer.leave(sub);
}

fn chunk(tag: u8, payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(5 + payload.len());
    v.extend_from_slice(&(payload.len() as u32 + 1).to_be_bytes());
    v.push(tag);
    v.extend_from_slice(payload);
    v
}

fn avcc(mut s: TcpStream, inst: &Instance) {
    if !stream_head(&mut s, "application/octet-stream") {
        return;
    }
    if let Some(j) = video::snapshot_jpeg(inst, WIDTH, 72) {
        if s.write_all(&chunk(TAG_SEED, &j)).is_err() {
            return;
        }
    }
    let mut described: Vec<u8> = vec![];
    watch(inst, Codec::H264, |au, key| {
        let Some(f) = Frame::of(au) else { return true };
        let mut out = vec![];
        if let Some(d) = f.description.filter(|d| *d != described) {
            out.extend(chunk(TAG_DESCRIPTION, &d));
            described = d;
        }
        if described.is_empty() {
            return true; // a decoder can't start before it has the parameter sets
        }
        out.extend(chunk(if key { TAG_KEY } else { TAG_DELTA }, &f.nals));
        s.write_all(&out).is_ok()
    });
}

fn mjpeg(mut s: TcpStream, inst: &Instance, raw: bool) {
    if !stream_head(&mut s, if raw { "application/octet-stream" } else { "multipart/x-mixed-replace; boundary=frame" }) {
        return;
    }
    watch(inst, Codec::Jpeg, |jpeg, _| {
        if raw {
            return s.write_all(jpeg).is_ok();
        }
        let head = format!("--frame\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n", jpeg.len());
        s.write_all(head.as_bytes())
            .and_then(|_| s.write_all(jpeg))
            .and_then(|_| s.write_all(b"\r\n"))
            .is_ok()
    });
}

/// An H.264 access unit from Annex B (OpenH264's output) to AVCC: the avcC record when it carries an SPS and PPS,
/// and its other NAL units each after a u32 big-endian length
struct Frame {
    description: Option<Vec<u8>>,
    nals: Vec<u8>,
}

impl Frame {
    fn of(annexb: &[u8]) -> Option<Frame> {
        let (mut sps, mut pps, mut nals) = (None, None, vec![]);
        for n in annexb_nals(annexb) {
            match n[0] & 0x1f {
                7 => sps = Some(n),
                8 => pps = Some(n),
                _ => {
                    nals.extend_from_slice(&(n.len() as u32).to_be_bytes());
                    nals.extend_from_slice(n);
                }
            }
        }
        if nals.is_empty() {
            return None;
        }
        let description = match (sps, pps) {
            (Some(sps), Some(pps)) if sps.len() >= 4 => {
                // AVCDecoderConfigurationRecord: version, profile, compatibility, level, 4-byte lengths, one SPS, one PPS
                let mut d = vec![1, sps[1], sps[2], sps[3], 0xff, 0xe1];
                d.extend_from_slice(&(sps.len() as u16).to_be_bytes());
                d.extend_from_slice(sps);
                d.push(1);
                d.extend_from_slice(&(pps.len() as u16).to_be_bytes());
                d.extend_from_slice(pps);
                Some(d)
            }
            _ => None,
        };
        Some(Frame { description, nals })
    }
}

/// The NAL units of an Annex B stream (between 00 00 01 / 00 00 00 01 start codes)
fn annexb_nals(b: &[u8]) -> Vec<&[u8]> {
    let mut starts = vec![];
    let mut i = 0;
    while i + 3 <= b.len() {
        if b[i] == 0 && b[i + 1] == 0 && b[i + 2] == 1 {
            starts.push((i, i + 3));
            i += 3;
        } else {
            i += 1;
        }
    }
    starts
        .iter()
        .enumerate()
        .map(|(k, &(_, from))| {
            let mut to = starts.get(k + 1).map_or(b.len(), |n| n.0);
            // a 4-byte start code's leading zero belongs to the next code, not this unit
            while to > from && b[to - 1] == 0 && k + 1 < starts.len() {
                to -= 1;
            }
            &b[from..to]
        })
        .filter(|n| !n.is_empty())
        .collect()
}

/// The input socket: serve-sim's messages as the hub page's (server.rs `Input`)
fn input(s: TcpStream, inst: Instance, control: bool) {
    let Ok(mut w) = s.try_clone() else { return };
    let mut r = s;
    let _ = r.set_read_timeout(Some(Duration::from_millis(500)));
    let send = |w: &mut TcpStream, tag: u8, v: &Value| {
        let mut b = vec![tag];
        b.extend_from_slice(v.to_string().as_bytes());
        ws::write(w, 2, &b).is_ok()
    };
    let mut orient = 0;
    let screen = |orient: &mut u32| {
        let mut c = config(&inst, orient);
        if !control {
            c["inputUnavailable"] = json!(true);
        }
        c
    };
    let mut last = screen(&mut orient);
    if ws::write(&mut w, 2, &[TAG_ADMITTED]).is_err() || !send(&mut w, TAG_CONFIG, &last) {
        return;
    }
    let mut input = Input::new(&inst);
    let mut checked = Instant::now();
    loop {
        if checked.elapsed() >= Duration::from_millis(500) {
            checked = Instant::now();
            let c = screen(&mut orient);
            if c != last {
                last = c;
                if !send(&mut w, TAG_CONFIG, &last) {
                    break;
                }
            }
        }
        match ws::read(&mut r) {
            Ok(ws::Msg::Binary(b)) if !b.is_empty() => {
                if b[0] == MSG_DUO && b.len() > 1 && b[1] == b'{' {
                    let id = serde_json::from_slice::<Value>(&b[1..]).ok().and_then(|v| v["requestId"].as_i64()).unwrap_or(0);
                    if !send(&mut w, TAG_DUO_REPLY, &json!({"requestId": id, "ok": false, "error": "Duo controls are in x86Sim's own hub"})) {
                        break;
                    }
                    continue;
                }
                if !control {
                    continue;
                }
                if let Some(v) = hub_input(&b) {
                    if let Err(e) = input.handle(&v) {
                        tracing::debug!(phone = %inst.id, "serve-sim input: {e}");
                    }
                }
            }
            Ok(ws::Msg::Ping(p)) => {
                if ws::write(&mut w, 0xa, &p).is_err() {
                    break;
                }
            }
            Ok(ws::Msg::Close) => break,
            Ok(_) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
    }
    input.release();
    let _ = ws::write(&mut w, 8, &[]);
}

/// One serve-sim input message as the hub page's input JSON (server.rs `Input::handle`), None for what has no match
fn hub_input(b: &[u8]) -> Option<Value> {
    let phase = |t: &str| match t {
        "begin" | "down" => Some("down"),
        "move" => Some("move"),
        "end" | "up" | "cancel" => Some("up"),
        _ => None,
    };
    let f32_at = |i: usize| b.get(i..i + 4).map(|x| f32::from_le_bytes(x.try_into().unwrap()));
    let binary_phase = |p: u8| ["down", "move", "up"].get(p as usize).copied();
    match b[0] {
        // serve-sim's binary touches: [0x10][phase][x f32][y f32][seq u16][edge?], [0x11][phase][x1][y1][x2][y2][seq]
        MSG_DUO if b.len() >= 12 => Some(json!({"t": "touch", "p": binary_phase(b[1])?, "x": f32_at(2)?, "y": f32_at(6)?})),
        MSG_MULTI if b.len() >= 20 => Some(json!({"t": "touch2", "p": binary_phase(b[1])?, "x1": f32_at(2)?, "y1": f32_at(6)?, "x2": f32_at(10)?, "y2": f32_at(14)?})),
        tag => {
            let v: Value = serde_json::from_slice(&b[1..]).ok()?;
            match tag {
                MSG_TOUCH => Some(json!({"t": "touch", "p": phase(v["type"].as_str()?)?, "x": v["x"], "y": v["y"]})),
                MSG_BUTTON => match v["button"].as_str()? {
                    "app_switcher" => Some(json!({"t": "sys", "a": "app_switcher"})),
                    "home" => Some(json!({"t": "button", "n": "home"})),
                    "lock" | "power" | "side" => Some(json!({"t": "button", "n": "lock"})),
                    _ => None,
                },
                MSG_KEY => Some(json!({"t": "key", "u": v["usage"], "d": v["type"].as_str()? == "down"})),
                MSG_ORIENTATION => Some(json!({"t": "orientation", "o": orientation_name(v["orientation"].as_str()?)?})),
                _ => None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annexb_to_avcc() {
        let sps = [0x67, 0x42, 0xc0, 0x1f, 0xaa];
        let pps = [0x68, 0xce, 0x3c, 0x80];
        let idr = [0x65, 0x88, 0x84, 0x00, 0x21];
        let mut au = vec![0, 0, 0, 1];
        au.extend(sps);
        au.extend([0, 0, 0, 1]);
        au.extend(pps);
        au.extend([0, 0, 1]);
        au.extend(idr);
        let f = Frame::of(&au).unwrap();
        let d = f.description.unwrap();
        assert_eq!(&d[..8], &[1, 0x42, 0xc0, 0x1f, 0xff, 0xe1, 0, 5]);
        assert_eq!(&d[8..13], &sps);
        assert_eq!(&d[13..16], &[1, 0, 4]);
        assert_eq!(&d[16..], &pps);
        assert_eq!(f.nals, [&[0, 0, 0, 5][..], &idr].concat());
        let delta = [0, 0, 0, 1, 0x41, 0x9a, 0x02];
        let f = Frame::of(&delta).unwrap();
        assert!(f.description.is_none());
        assert_eq!(f.nals, [0, 0, 0, 3, 0x41, 0x9a, 0x02]);
    }

    #[test]
    fn chunk_frames_like_serve_sim() {
        assert_eq!(chunk(TAG_KEY, &[9, 9]), [0, 0, 0, 3, 2, 9, 9]);
    }

    #[test]
    fn serve_sim_input_as_hub_input() {
        let tagged = |t: u8, v: Value| [vec![t], v.to_string().into_bytes()].concat();
        assert_eq!(hub_input(&tagged(MSG_TOUCH, json!({"type": "begin", "x": 0.5, "y": 0.25}))), Some(json!({"t": "touch", "p": "down", "x": 0.5, "y": 0.25})));
        assert_eq!(hub_input(&tagged(MSG_BUTTON, json!({"button": "app_switcher"}))), Some(json!({"t": "sys", "a": "app_switcher"})));
        assert_eq!(hub_input(&tagged(MSG_KEY, json!({"type": "up", "usage": 4}))), Some(json!({"t": "key", "u": 4, "d": false})));
        assert_eq!(hub_input(&tagged(MSG_ORIENTATION, json!({"orientation": "landscape_left"}))), Some(json!({"t": "orientation", "o": "landscapeLeft"})));
        assert_eq!(hub_input(&tagged(MSG_ORIENTATION, json!({"orientation": "sideways"}))), None);
        let mut b = vec![MSG_DUO, 2];
        b.extend(0.5f32.to_le_bytes());
        b.extend(1.0f32.to_le_bytes());
        b.extend([7, 0]);
        assert_eq!(hub_input(&b), Some(json!({"t": "touch", "p": "up", "x": 0.5, "y": 1.0})));
    }
}
