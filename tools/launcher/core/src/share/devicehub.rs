//! Share: Expo's device hub's routes for Apple's simulators, answered for x86Sim's phones. T3 Code's Device panel
//! reaches a device hub through its own server (a token in `Authorization: Bearer`), lists its iOS simulators, plays one
//! as an H.264 stream and drives it over a WebSocket; pointed at this hub (docs/protocols/DEVICE-HUB.md), it shows and
//! drives x86Sim's phones. A thin layer: the phones, their streams (video.rs: one encoder per stream for every viewer,
//! the H.264 rewrapped here, never encoded again), their input (server.rs `Input`: the browser view's touches, keys
//! and buttons) and the tokens are the hub's own.
//!
//! - `GET /api/devices`: the phones (iPhone, iPad) as the device hub lists its simulators; `POST /api/devices/boot`,
//!   `/api/devices/shutdown` start and stop one (control).
//! - Under [`PREFIX`]: `grid/api/start` (is the phone's stream ready), `grid/api/shutdown`; per phone (its UDID, folder
//!   or name) `helper/<udid>/stream.avcc` (the video: [`Rewrap`]), `stream.mjpeg`, `config`, `health`; the input socket
//!   `helper/ws?device=<udid>` (or `helper/<udid>/ws`): [`map_input`].
use super::server::{self, Grant, Input, Req, Server};
use super::video::{self, Codec, Out, Screen, StreamKey};
use super::ws;
use super::Role;
use crate::instance::{self, Instance};
use serde_json::{json, Value};
use std::io::Write;
use std::net::TcpStream;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// Where Expo's device hub serves its simulators: its routes for one below it, as the hub names them
pub const PREFIX: &str = "/vendor/serve-sim";

/// The video stream's messages: a 4-byte big-endian length (the kind byte included), the kind, the payload
pub const DESCRIPTION: u8 = 1;
pub const KEY: u8 = 2;
pub const DELTA: u8 = 3;
/// a JPEG shown until the first picture decodes
pub const SEED: u8 = 4;
pub const END: u8 = 7;

/// The input socket's messages from the server: input taken (control links), the screen (JSON), the answer to a
/// gesture's end (17), to a two-screen phone's pose request (16) and hinge (15, 19)
const ADMITTED: u8 = 131;
const SCREEN: u8 = 130;
const SYNCED: u8 = 145;
const POSE_ANSWER: u8 = 144;
const HINGE_ANSWER: u8 = 143;
const HINGE_STATE: u8 = 147;

/// Whether a path is one of the device hub's routes here
pub fn wants(p: &str) -> bool {
    p == "/api/devices" || p.starts_with("/api/devices/") || p == PREFIX || p.starts_with(&format!("{PREFIX}/"))
}

pub fn handle(srv: &Arc<Server>, mut s: TcpStream, req: Req, g: Grant) {
    // a state change from a web page elsewhere: our header, or a bearer token (neither can a page send cross-site
    // without a preflight this server refuses)
    if req.method == "POST" && !req.headers.contains_key("x-x86sim") && !req.headers.contains_key("authorization") {
        return server::error(&mut s, 403, "missing X-X86sim header or bearer token");
    }
    let control = g.role == Role::Control;
    let rest = req.path.strip_prefix(PREFIX).unwrap_or(&req.path).to_string();
    let seg: Vec<&str> = rest.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
    let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
    let is_hub = req.path.starts_with(PREFIX);
    match (req.method.as_str(), is_hub, seg.as_slice()) {
        ("GET", false, ["api", "devices"]) => server::json_resp(&mut s, 200, &devices(srv, &g)),
        ("POST", false, ["api", "devices", act @ ("boot" | "shutdown")]) => {
            let id = body["id"].as_str().unwrap_or("");
            server::json_resp(&mut s, 200, &power(srv, &g, control, id, *act == "boot"))
        }
        ("POST", true, ["grid", "api", "start"]) => {
            let id = body["udid"].as_str().unwrap_or("");
            let v = match phone(srv, &g, id) {
                Some(i) if crate::devlife::running(&i.dir) => json!({"ok": true, "id": i.udid}),
                Some(_) => json!({"ok": false, "error": format!("{id} is not running")}),
                None => json!({"ok": false, "error": format!("no such device {id}")}),
            };
            server::json_resp(&mut s, 200, &v)
        }
        ("POST", true, ["grid", "api", "shutdown"]) => {
            let id = body["udid"].as_str().unwrap_or("");
            server::json_resp(&mut s, 200, &power(srv, &g, control, id, false))
        }
        ("GET", true, ["helper", "ws"]) => {
            let id = req.query.get("device").cloned().unwrap_or_default();
            socket(srv, s, &req, g, &id)
        }
        ("GET", true, ["helper", id, what]) => {
            let Some(inst) = phone(srv, &g, &server::pct_decode_path(id)) else { return server::error(&mut s, 404, "no such device") };
            match *what {
                "ws" => socket(srv, s, &req, g, &inst.udid),
                "stream.avcc" => stream(srv, s, &req, &g, &inst, Codec::H264),
                "stream.mjpeg" => stream(srv, s, &req, &g, &inst, Codec::Jpeg),
                "config" => server::json_resp(&mut s, 200, &screen(&inst, &mut 0, control)),
                "health" => server::json_resp(&mut s, 200, &json!({"status": "ok"})),
                _ => server::error(&mut s, 404, "not found"),
            }
        }
        _ => server::error(&mut s, 404, "not found"),
    }
}

/// A phone by UDID (simctl's, what the device hub names it by), folder or name, if this grant sees it: only the
/// devices in the list, never a folder named by a path in a request
fn phone(srv: &Server, g: &Grant, id: &str) -> Option<Instance> {
    if id.is_empty() || id.contains('/') {
        return None;
    }
    let by_udid = || instance::list().into_iter().find(|i| !i.udid.is_empty() && i.udid.eq_ignore_ascii_case(id));
    by_udid().or_else(|| instance::find(id)).filter(|i| srv.visible(g, &i.id))
}

/// The device hub's simulator list: the phones this grant sees (iPhone, iPad: the device hub lists iOS ones), each by
/// its UDID; booted as simctl says
fn devices(srv: &Server, g: &Grant) -> Value {
    let scan = crate::simdevice::Scan::now();
    let sims: Vec<Value> = instance::list()
        .into_iter()
        .filter(|i| i.platform == "ios" && i.runtime_present && !i.udid.is_empty() && !crate::pool::is_template(&i.id) && srv.visible(g, &i.id))
        .map(|i| {
            json!({"id": i.udid, "name": i.name, "version": i.ios, "platform": "ios", "booted": scan.state(&i.dir) == crate::simdevice::State::Booted,
                   "physical": false, "model": i.model, "supported": i.model.starts_with("iPhone")})
        })
        .collect();
    json!({"simulators": sims, "emulators": [], "errors": []})
}

/// Start or stop a phone as the hub's own Start / Stop do (control links)
fn power(srv: &Server, g: &Grant, control: bool, id: &str, on: bool) -> Value {
    if !control {
        return json!({"ok": false, "error": "this link can only watch"});
    }
    let Some(inst) = phone(srv, g, id) else { return json!({"ok": false, "error": format!("no such device {id}")}) };
    let r = if on { server::start_phone(&inst) } else { Ok(server::stop_phone(&inst)) };
    srv.forget_phones();
    match r {
        Ok(_) => json!({"ok": true, "id": inst.udid}),
        Err(e) => json!({"ok": false, "id": inst.udid, "error": format!("{e:#}")}),
    }
}

// ---- video

/// One message of the video stream
pub fn message(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(5 + payload.len());
    v.extend_from_slice(&(payload.len() as u32 + 1).to_be_bytes());
    v.push(kind);
    v.extend_from_slice(payload);
    v
}

/// The NAL units of an Annex B byte stream, without their start codes (and the zero bytes before one)
pub fn nal_units(b: &[u8]) -> Vec<&[u8]> {
    let mut starts = vec![];
    let mut i = 0;
    while i + 3 <= b.len() {
        if b[i] == 0 && b[i + 1] == 0 && b[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    starts
        .iter()
        .enumerate()
        .filter_map(|(k, &s)| {
            let end = starts.get(k + 1).map_or(b.len(), |&n| n - 3);
            let mut n = &b[s..end.max(s)];
            while let [rest @ .., 0] = n {
                n = rest;
            }
            (!n.is_empty()).then_some(n)
        })
        .collect()
}

/// The avcC record (ISO/IEC 14496-15 AVCDecoderConfigurationRecord) of one SPS and PPS, with 4-byte NAL lengths; a
/// High profile's 4:2:0 8-bit fields (the encoder makes no other)
pub fn avcc_record(sps: &[u8], pps: &[u8]) -> Vec<u8> {
    let mut v = vec![1, sps.get(1).copied().unwrap_or(66), sps.get(2).copied().unwrap_or(0), sps.get(3).copied().unwrap_or(30), 0xff, 0xe1];
    v.extend_from_slice(&(sps.len() as u16).to_be_bytes());
    v.extend_from_slice(sps);
    v.push(1);
    v.extend_from_slice(&(pps.len() as u16).to_be_bytes());
    v.extend_from_slice(pps);
    if matches!(sps.get(1), Some(100 | 110 | 122 | 144)) {
        v.extend_from_slice(&[0xfc | 1, 0xf8, 0xf8, 0]);
    }
    v
}

/// The hub's H.264 (video.rs: an Annex B access unit a packet) as the device hub's AVCC stream: a description each
/// time the parameter sets change, then every access unit's other NAL units, each after its 4-byte length, as a key or
/// delta sample. Nothing goes out before a description and a key frame after it.
#[derive(Default)]
pub struct Rewrap {
    sps: Vec<u8>,
    pps: Vec<u8>,
    described: bool,
    keyed: bool,
}

impl Rewrap {
    /// The messages for one access unit (`key`: the encoder made it a key frame)
    pub fn push(&mut self, annexb: &[u8], key: bool) -> Vec<Vec<u8>> {
        let mut out = vec![];
        let (mut sps, mut pps, mut idr) = (None, None, false);
        let mut sample = vec![];
        for n in nal_units(annexb) {
            match n[0] & 0x1f {
                7 => sps = Some(n),
                8 => pps = Some(n),
                // access unit delimiter, SEI and filler: nothing a decoder given the record needs
                9 | 6 | 12 => {}
                t => {
                    idr |= t == 5;
                    sample.extend_from_slice(&(n.len() as u32).to_be_bytes());
                    sample.extend_from_slice(n);
                }
            }
        }
        if let (Some(s), Some(p)) = (sps, pps) {
            if !self.described || s != self.sps || p != self.pps {
                self.sps = s.to_vec();
                self.pps = p.to_vec();
                self.described = true;
                self.keyed = false;
                out.push(message(DESCRIPTION, &avcc_record(s, p)));
            }
        }
        let key = key || idr;
        if sample.is_empty() || !self.described || !(key || self.keyed) {
            return out;
        }
        self.keyed = true;
        out.push(message(if key { KEY } else { DELTA }, &sample));
        out
    }
}

/// The viewer closed its end (a still screen sends nothing that would find out)
fn gone(s: &TcpStream) -> bool {
    if s.set_nonblocking(true).is_err() {
        return true;
    }
    let closed = matches!(s.peek(&mut [0u8; 1]), Ok(0));
    let _ = s.set_nonblocking(false);
    closed
}

/// An HTTP/1.1 response whose body comes in chunks as it is made
fn chunk(s: &mut TcpStream, b: &[u8]) -> std::io::Result<()> {
    if b.is_empty() {
        return Ok(());
    }
    s.write_all(format!("{:x}\r\n", b.len()).as_bytes())?;
    s.write_all(b)?;
    s.write_all(b"\r\n")
}

/// `stream.avcc` (H.264 as [`Rewrap`] makes it, after a JPEG of the screen now) or `stream.mjpeg` (multipart JPEGs) of
/// a running phone, from the hub's stream of it (`?w=`, `q=`, `fps=` as the hub's socket takes them), until the viewer
/// goes, the phone stops (the end message) or the token ends
fn stream(srv: &Arc<Server>, mut s: TcpStream, req: &Req, g: &Grant, inst: &Instance, codec: Codec) {
    if !crate::devlife::running(&inst.dir) {
        return server::error(&mut s, 409, "the device is not running");
    }
    let (width, quality, fps) = server::stream_params(&req.query);
    let ctype = if codec == Codec::H264 { "application/octet-stream" } else { "multipart/x-mixed-replace; boundary=frame" };
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nTransfer-Encoding: chunked\r\nConnection: close\r\nCache-Control: no-cache, no-store\r\nX-Content-Type-Options: nosniff\r\n\r\n"
    );
    let _ = s.set_write_timeout(Some(Duration::from_secs(10)));
    if s.write_all(head.as_bytes()).is_err() {
        return;
    }
    let jpeg_part = |j: &[u8]| {
        let mut b = format!("--frame\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n", j.len()).into_bytes();
        b.extend_from_slice(j);
        b.extend_from_slice(b"\r\n");
        b
    };
    if let Some(j) = video::snapshot_jpeg(inst, width, 70) {
        let first = if codec == Codec::H264 { message(SEED, &j) } else { jpeg_part(&j) };
        if chunk(&mut s, &first).is_err() {
            return;
        }
    }
    let (tx, rx) = mpsc::sync_channel::<Out>(6);
    let key = StreamKey { phone: inst.id.clone(), codec, width, quality, fps, screen: Screen::Auto };
    let (streamer, sub) = video::join(inst, key, tx);
    let mut rewrap = Rewrap::default();
    let mut checked = Instant::now();
    loop {
        let sent = match rx.recv_timeout(Duration::from_millis(500)) {
            Ok(Out::Video(pkt, key)) if pkt.len() > video::HDR_LEN => {
                let payload = &pkt[video::HDR_LEN..];
                match codec {
                    Codec::H264 => rewrap.push(payload, key).iter().try_for_each(|m| chunk(&mut s, m)),
                    Codec::Jpeg => chunk(&mut s, &jpeg_part(payload)),
                }
            }
            Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => Ok(()),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        if sent.is_err() {
            break;
        }
        if checked.elapsed() >= Duration::from_secs(1) {
            checked = Instant::now();
            if !crate::devlife::running(&inst.dir) {
                if codec == Codec::H264 {
                    let _ = chunk(&mut s, &message(END, &[]));
                }
                break;
            }
            if !srv.still_valid(g) || gone(&s) {
                break;
            }
        }
    }
    streamer.leave(sub);
    let _ = s.write_all(b"0\r\n\r\n");
}

// ---- input

/// The device hub's name of the turn the hub shows a phone at (hid::orientation_rot)
fn orientation_of(rot: u32) -> &'static str {
    match rot % 360 {
        90 => "landscape_left",
        180 => "portrait_upside_down",
        270 => "landscape_right",
        _ => "portrait",
    }
}

/// The screen as the input socket tells it: the picture's size upright (device pixels; a touch's x, y are 0..1 of it),
/// the device orientation; input taken or not
pub fn screen(inst: &Instance, orient: &mut u32, input: bool) -> Value {
    let t = video::target(inst, orient);
    json!({"width": t.size.0, "height": t.size.1, "orientation": orientation_of(t.main_rot), "inputUnavailable": !input, "keyboardUnavailable": !input})
}

/// What a message on the input socket comes to
#[derive(Debug, PartialEq)]
pub enum Action {
    /// the hub's own input messages (server.rs `Input`: as the browser view sends them)
    Input(Vec<Value>),
    /// an answer on the socket
    Reply(Vec<u8>),
    /// the end of a scripted gesture (with its request id): answered once what came before it is done
    Sync(Option<u64>),
    Ignore,
}

/// A message of the device hub's input socket (a kind byte, then JSON) as the hub's input. `size`: the screen
/// upright (a scroll's deltas are parts of it)
pub fn map_input(msg: &[u8], size: (u32, u32)) -> Action {
    let Some((&kind, rest)) = msg.split_first() else { return Action::Ignore };
    let v: Value = serde_json::from_slice(rest).unwrap_or(Value::Null);
    let f = |k: &str| v[k].as_f64();
    let one = |m: Value| Action::Input(vec![m]);
    let phase = || match v["type"].as_str() {
        Some("begin") => Some("down"),
        Some("move") => Some("move"),
        Some("end") => Some("up"),
        _ => None,
    };
    let answer = |code: u8, body: Value| {
        let mut b = vec![code];
        b.extend_from_slice(body.to_string().as_bytes());
        Action::Reply(b)
    };
    match kind {
        // a touch, x and y 0..1 of the screen upright; edges as Apple's Simulator marks them (the hub's rule)
        3 => match (phase(), f("x"), f("y")) {
            (Some(p), Some(x), Some(y)) => one(json!({"t": "touch", "p": p, "x": x, "y": y})),
            _ => Action::Ignore,
        },
        5 => match (phase(), f("x1"), f("y1"), f("x2"), f("y2")) {
            (Some(p), Some(x1), Some(y1), Some(x2), Some(y2)) => one(json!({"t": "touch2", "p": p, "x1": x1, "y1": y1, "x2": x2, "y2": y2})),
            _ => Action::Ignore,
        },
        4 => match (v["button"].as_str(), v["page"].as_u64(), v["usage"].as_u64()) {
            (Some(b @ ("home" | "lock" | "side")), ..) => one(json!({"t": "button", "n": b})),
            (Some("app_switcher"), ..) => one(json!({"t": "sys", "a": "app_switcher"})),
            // a consumer-page usage (the only page the hub's input sends)
            (None, Some(0x0c), Some(u)) if v["phase"].as_str().is_none_or(|p| p == "press") => one(json!({"t": "usage", "u": u})),
            _ => Action::Ignore,
        },
        6 => match (v["type"].as_str(), v["usage"].as_u64()) {
            (Some(d @ ("down" | "up")), Some(u)) => one(json!({"t": "key", "u": u, "d": d == "down"})),
            _ => Action::Ignore,
        },
        7 => match v["orientation"].as_str() {
            Some("portrait") => one(json!({"t": "orientation", "o": "portrait"})),
            Some("portrait_upside_down") => one(json!({"t": "orientation", "o": "portraitUpsideDown"})),
            Some("landscape_left") => one(json!({"t": "orientation", "o": "landscapeLeft"})),
            Some("landscape_right") => one(json!({"t": "orientation", "o": "landscapeRight"})),
            _ => Action::Ignore,
        },
        9 => one(json!({"t": "sys", "a": "memory_warning"})),
        10 => f("delta").map_or(Action::Ignore, |d| one(json!({"t": "crown", "d": d}))),
        // a scroll: the deltas are parts of the screen (the hub's wheel in pages), the pointer 0..1
        11 => match (f("dx"), f("dy")) {
            (Some(dx), Some(dy)) => one(json!({"t": "wheel", "m": 2, "dx": dx, "dy": dy, "x": f("x").unwrap_or(0.5), "y": f("y").unwrap_or(0.5), "w": size.0, "h": size.1})),
            _ => Action::Ignore,
        },
        12 => one(json!({"t": "sys", "a": "soft_keyboard"})),
        // a two-screen phone's hinge and poses are the hub page's own (its screen says it has none to drive here)
        15 => answer(HINGE_ANSWER, json!({"ok": false, "error": "the hinge is driven from x86Sim's hub page"})),
        16 => answer(POSE_ANSWER, json!({"requestId": v["requestId"], "ok": false, "error": "the hinge is driven from x86Sim's hub page"})),
        19 => answer(HINGE_STATE, json!({"ok": false, "error": "Hinge state is unavailable"})),
        17 if rest.is_empty() => Action::Sync(None),
        17 => v["requestId"].as_u64().filter(|r| *r > 0).map_or(Action::Ignore, |r| Action::Sync(Some(r))),
        _ => Action::Ignore,
    }
}

/// The answer to a gesture's end
pub fn synced(id: Option<u64>, ok: bool) -> Vec<u8> {
    match id {
        None => vec![SYNCED, ok as u8],
        Some(r) => {
            let mut b = vec![SYNCED];
            b.extend_from_slice(json!({"requestId": r, "ok": ok}).to_string().as_bytes());
            b
        }
    }
}

/// The input socket of a phone: input taken (control links), the screen and its changes, then the viewer's touches,
/// keys and buttons into the hub's input path, one after another (so a gesture's end is answered when it is done)
fn socket(srv: &Arc<Server>, mut s: TcpStream, req: &Req, g: Grant, id: &str) {
    let Some(inst) = phone(srv, &g, id) else { return server::error(&mut s, 404, "no such device") };
    // a bearer token (a server-side client such as T3 Code's) can't be replayed by a page; a token in the URL or a
    // cookie only from this page's own origin
    if !req.headers.contains_key("authorization") && !server::socket_origin_ok(req) {
        return server::error(&mut s, 403, "cross-origin socket");
    }
    if !server::upgrade(&mut s, req) {
        return;
    }
    let control = g.role == Role::Control;
    let send = |s: &mut TcpStream, b: &[u8]| ws::write(s, 2, b);
    let mut orient = 0;
    let screen_msg = |v: &Value| {
        let mut b = vec![SCREEN];
        b.extend_from_slice(v.to_string().as_bytes());
        b
    };
    let mut last = screen(&inst, &mut orient, control);
    if (control && send(&mut s, &[ADMITTED]).is_err()) || send(&mut s, &screen_msg(&last)).is_err() {
        return;
    }
    let mut r = match s.try_clone() {
        Ok(r) => r,
        Err(_) => return,
    };
    let _ = r.set_read_timeout(Some(Duration::from_millis(900)));
    let mut input = Input::new(&inst);
    let mut failed = false;
    let mut checked = Instant::now();
    loop {
        if checked.elapsed() >= Duration::from_millis(900) {
            checked = Instant::now();
            let now = screen(&inst, &mut orient, control);
            if now != last {
                last = now;
                if send(&mut s, &screen_msg(&last)).is_err() {
                    break;
                }
            }
            if !srv.still_valid(&g) {
                break;
            }
        }
        match ws::read(&mut r) {
            Ok(ws::Msg::Binary(b)) => {
                let size = (last["width"].as_u64().unwrap_or(0) as u32, last["height"].as_u64().unwrap_or(0) as u32);
                let reply = match map_input(&b, size) {
                    Action::Input(ms) if control => {
                        for m in ms {
                            failed |= input.handle(&m).is_err();
                        }
                        None
                    }
                    Action::Sync(id) => Some(synced(id, control && !std::mem::take(&mut failed))),
                    Action::Reply(b) => Some(b),
                    Action::Input(_) | Action::Ignore => None,
                };
                if reply.is_some_and(|b| send(&mut s, &b).is_err()) {
                    break;
                }
            }
            Ok(ws::Msg::Ping(p)) => {
                if ws::write(&mut s, 0xa, &p).is_err() {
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
    let _ = ws::write(&mut s, 8, &[]);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An access unit as the encoder writes one: start codes, an AUD, SPS, PPS, an IDR slice
    fn idr_unit(sps: &[u8], pps: &[u8], slice: &[u8]) -> Vec<u8> {
        let mut b = vec![0, 0, 0, 1, 0x09, 0xf0];
        b.extend_from_slice(&[0, 0, 0, 1]);
        b.extend_from_slice(sps);
        b.extend_from_slice(&[0, 0, 1]);
        b.extend_from_slice(pps);
        b.extend_from_slice(&[0, 0, 0, 1]);
        b.extend_from_slice(slice);
        b
    }

    const SPS: [u8; 8] = [0x67, 0x42, 0xc0, 0x1f, 0xda, 0x01, 0x40, 0x16];
    const PPS: [u8; 4] = [0x68, 0xce, 0x3c, 0x80];

    #[test]
    fn annexb_units() {
        // three- and four-byte start codes; a zero byte before a start code belongs to it
        let b = [0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 3, 0, 0, 0, 0, 1, 0x65, 4, 5];
        assert_eq!(nal_units(&b), vec![&[0x67, 1, 2][..], &[0x68, 3][..], &[0x65, 4, 5][..]]);
        assert!(nal_units(&[1, 2, 3]).is_empty());
    }

    #[test]
    fn avcc_record_layout() {
        let r = avcc_record(&SPS, &PPS);
        // version, profile / compatibility / level from the SPS, 4-byte lengths, one SPS, one PPS
        assert_eq!(&r[..6], &[1, 0x42, 0xc0, 0x1f, 0xff, 0xe1]);
        assert_eq!(&r[6..8], &(SPS.len() as u16).to_be_bytes());
        assert_eq!(&r[8..16], &SPS);
        assert_eq!(r[16], 1);
        assert_eq!(&r[17..19], &(PPS.len() as u16).to_be_bytes());
        assert_eq!(&r[19..], &PPS);
        // High profile: 4:2:0, 8 bits
        let high = [0x67, 100, 0, 0x28, 0xac];
        assert_eq!(&avcc_record(&high, &PPS)[avcc_record(&high, &PPS).len() - 4..], &[0xfd, 0xf8, 0xf8, 0]);
    }

    #[test]
    fn message_framing() {
        // the length counts the kind byte (the page's reader takes length - 1 bytes of payload)
        assert_eq!(message(SEED, &[9, 8, 7]), vec![0, 0, 0, 4, SEED, 9, 8, 7]);
        assert_eq!(message(END, &[]), vec![0, 0, 0, 1, END]);
    }

    #[test]
    fn rewrap_annexb_to_avcc() {
        let mut w = Rewrap::default();
        // a delta before anything: nothing to decode it with
        assert!(w.push(&[0, 0, 0, 1, 0x41, 9, 9], false).is_empty());
        let out = w.push(&idr_unit(&SPS, &PPS, &[0x65, 0x88, 0x84]), true);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], message(DESCRIPTION, &avcc_record(&SPS, &PPS)));
        // the IDR slice alone, after its 4-byte length: no start codes, parameter sets or delimiter in the sample
        assert_eq!(out[1], message(KEY, &[0, 0, 0, 3, 0x65, 0x88, 0x84]));
        // a P frame of two slices: one delta sample
        let p = [0, 0, 0, 1, 0x41, 1, 2, 0, 0, 1, 0x41, 3];
        assert_eq!(w.push(&p, false), vec![message(DELTA, &[0, 0, 0, 3, 0x41, 1, 2, 0, 0, 0, 2, 0x41, 3])]);
        // the same parameter sets again: no new description
        assert_eq!(w.push(&idr_unit(&SPS, &PPS, &[0x65, 1]), true).len(), 1);
        // new ones (a new size): a description, then deltas only after the key frame
        let sps2 = [0x67, 0x42, 0xc0, 0x20, 0xda];
        let out = w.push(&idr_unit(&sps2, &PPS, &[0x65, 2]), true);
        assert_eq!(out[0], message(DESCRIPTION, &avcc_record(&sps2, &PPS)));
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn rewraps_the_encoders_output() {
        // a real key frame from the hub's encoder (video.rs) and a P frame after it
        let rgb = video::Rgb { w: 64, h: 128, px: (0..64 * 128 * 3).map(|i| (i % 251) as u8).collect() };
        let mut e = openh264::encoder::Encoder::with_api_config(openh264::OpenH264API::from_source(), openh264::encoder::EncoderConfig::new()).unwrap();
        let (y, u, v) = rgb.i420();
        let yuv = openh264::formats::YUVSlices::new((&y, &u, &v), (64, 128), (64, 32, 32));
        e.force_intra_frame();
        let first = e.encode(&yuv).unwrap().to_vec();
        let second = e.encode(&yuv).unwrap().to_vec();
        let mut w = Rewrap::default();
        let out = w.push(&first, true);
        assert_eq!(out.iter().map(|m| m[4]).collect::<Vec<_>>(), vec![DESCRIPTION, KEY]);
        // the record names the stream's profile and level (the page's codec string: avc1.PPCCLL)
        let record = &out[0][5..];
        let sps = nal_units(&first).into_iter().find(|n| n[0] & 0x1f == 7).unwrap();
        assert_eq!(&record[1..4], &sps[1..4]);
        // every sample walks as length-prefixed NAL units to its end
        let walk = |s: &[u8]| {
            let mut i = 0;
            let mut n = 0;
            while i < s.len() {
                let len = u32::from_be_bytes(s[i..i + 4].try_into().unwrap()) as usize;
                assert!(len > 0 && i + 4 + len <= s.len());
                assert!(!matches!(s[i + 4] & 0x1f, 7 | 8 | 9));
                i += 4 + len;
                n += 1;
            }
            n
        };
        assert!(walk(&out[1][5..]) >= 1);
        for m in w.push(&second, false) {
            assert_eq!(u32::from_be_bytes(m[..4].try_into().unwrap()) as usize, m.len() - 4);
            if m[4] != DESCRIPTION {
                walk(&m[5..]);
            }
        }
    }

    fn msg(kind: u8, v: Value) -> Vec<u8> {
        let mut b = vec![kind];
        b.extend_from_slice(v.to_string().as_bytes());
        b
    }

    #[test]
    fn input_mapping() {
        let size = (1206, 2622);
        let m = |k, v| map_input(&msg(k, v), size);
        assert_eq!(m(3, json!({"type": "begin", "x": 0.5, "y": 0.25})), Action::Input(vec![json!({"t": "touch", "p": "down", "x": 0.5, "y": 0.25})]));
        assert_eq!(m(3, json!({"type": "move", "x": 0.5, "y": 0.3, "edge": 0})), Action::Input(vec![json!({"t": "touch", "p": "move", "x": 0.5, "y": 0.3})]));
        assert_eq!(m(3, json!({"type": "end", "x": 0.5, "y": 0.3})), Action::Input(vec![json!({"t": "touch", "p": "up", "x": 0.5, "y": 0.3})]));
        assert_eq!(m(3, json!({"type": "tap", "x": 0.5, "y": 0.3})), Action::Ignore);
        assert_eq!(m(5, json!({"type": "begin", "x1": 0.4, "y1": 0.4, "x2": 0.6, "y2": 0.6})), Action::Input(vec![json!({"t": "touch2", "p": "down", "x1": 0.4, "y1": 0.4, "x2": 0.6, "y2": 0.6})]));
        assert_eq!(m(4, json!({"button": "home"})), Action::Input(vec![json!({"t": "button", "n": "home"})]));
        assert_eq!(m(4, json!({"button": "lock"})), Action::Input(vec![json!({"t": "button", "n": "lock"})]));
        assert_eq!(m(4, json!({"button": "app_switcher"})), Action::Input(vec![json!({"t": "sys", "a": "app_switcher"})]));
        assert_eq!(m(4, json!({"button": "back"})), Action::Ignore);
        assert_eq!(m(4, json!({"page": 12, "usage": 0xcd})), Action::Input(vec![json!({"t": "usage", "u": 0xcd})]));
        assert_eq!(m(6, json!({"type": "down", "usage": 4})), Action::Input(vec![json!({"t": "key", "u": 4, "d": true})]));
        assert_eq!(m(6, json!({"type": "up", "usage": 225})), Action::Input(vec![json!({"t": "key", "u": 225, "d": false})]));
        assert_eq!(m(7, json!({"orientation": "landscape_left"})), Action::Input(vec![json!({"t": "orientation", "o": "landscapeLeft"})]));
        assert_eq!(m(7, json!({"orientation": "portrait_upside_down"})), Action::Input(vec![json!({"t": "orientation", "o": "portraitUpsideDown"})]));
        assert_eq!(m(7, json!({"orientation": "faceUp"})), Action::Ignore);
        assert_eq!(
            m(11, json!({"dx": 0.0, "dy": 0.1, "x": 0.5, "y": 0.5})),
            Action::Input(vec![json!({"t": "wheel", "m": 2, "dx": 0.0, "dy": 0.1, "x": 0.5, "y": 0.5, "w": 1206, "h": 2622})])
        );
        assert_eq!(m(12, json!({})), Action::Input(vec![json!({"t": "sys", "a": "soft_keyboard"})]));
        // a gesture's end, bare or with its request id
        assert_eq!(map_input(&[17], size), Action::Sync(None));
        assert_eq!(m(17, json!({"requestId": 7})), Action::Sync(Some(7)));
        assert_eq!(synced(None, true), vec![SYNCED, 1]);
        assert_eq!(synced(Some(7), false), msg(SYNCED, json!({"requestId": 7, "ok": false})));
        assert!(matches!(m(16, json!({"requestId": 3, "command": {"control": "orientation"}})), Action::Reply(b) if b[0] == POSE_ANSWER && String::from_utf8_lossy(&b[1..]).contains("\"requestId\":3")));
        assert_eq!(map_input(&[], size), Action::Ignore);
        assert_eq!(map_input(&[3, b'{'], size), Action::Ignore);
        assert_eq!(m(99, json!({})), Action::Ignore);
    }

    #[test]
    fn routes() {
        for p in ["/api/devices", "/api/devices/boot", "/vendor/serve-sim/helper/ws", "/vendor/serve-sim/helper/U/stream.avcc"] {
            assert!(wants(p), "{p}");
        }
        for p in ["/api/phones", "/vendor/serve-simx", "/ws/x"] {
            assert!(!wants(p), "{p}");
        }
        assert_eq!(orientation_of(90), "landscape_left");
        assert_eq!(orientation_of(270), "landscape_right");
    }
}
