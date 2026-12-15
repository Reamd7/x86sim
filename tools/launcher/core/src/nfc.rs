//! NFC tag reading with virtual tags for a device's apps (x86sim nfc; libsimshim's simshim_nfc.c,
//! docs/protocols/NFC.md). The simulator's CoreNFC is a stub that has no NFC; with the device feature "nfc" (off by
//! default, as Apple's simulators have none) libsimshim fills it in for third-party apps, and their reader sessions find
//! the tap written here: <device>/data/x86sim-nfc/tap.json, an NDEF message (records made from JSON) on a tag of a kind
//! (MIFARE, ISO 7816, ISO 15693, FeliCa) with an identifier, writable or read-only, held to the phone for a few
//! seconds. The app that read it answers in tap.ack; what apps did is in log.jsonl.
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long a tap is held to the phone
pub const TAP_SECS: f64 = 5.0;

/// NFC Forum URI record prefixes (RTD URI 1.0), by code
#[rustfmt::skip]
const URI_PREFIXES: [&str; 36] = [
    "", "http://www.", "https://www.", "http://", "https://", "tel:", "mailto:", "ftp://anonymous:anonymous@", "ftp://ftp.", "ftps://", "sftp://", "smb://",
    "nfs://", "ftp://", "dav://", "news:", "telnet://", "imap:", "rtsp://", "urn:", "pop:", "sip:", "sips:", "tftp:", "btspp://", "btl2cap://", "btgoep://",
    "tcpobex://", "irdaobex://", "file://", "urn:epc:id:", "urn:epc:tag:", "urn:epc:pat:", "urn:epc:raw:", "urn:epc:", "urn:nfc:",
];

/// The folder apps read (`X86SIM_NFC_DIR` inside the device)
pub fn dir(dev: &Path) -> PathBuf {
    dev.join("data/x86sim-nfc")
}

/// What apps did, one JSON object per line (written by libsimshim)
pub fn log(dev: &Path) -> PathBuf {
    dir(dev).join("log.jsonl")
}

/// Whether the device has NFC: its feature "nfc" (features-def.json), which mksimdevice applies at the next start
pub fn enabled(dev: &Path) -> bool {
    crate::features::load(dev).enabled("nfc")
}

/// One NDEF record: its type name format (1 well-known, 2 MIME), type and payload
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub tnf: u8,
    pub ty: Vec<u8>,
    pub payload: Vec<u8>,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    let s: String = s.chars().filter(|c| *c != ':').collect();
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len() / 2).map(|i| u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok()).collect()
}

/// One record of a tap file: {"uri"}, {"text", "locale"} or {"mime", "payload"} (the payload as text)
pub fn record(r: &Value) -> Result<Record, String> {
    if let Some(u) = r["uri"].as_str() {
        // the longest prefix with a code; the rest of the URI follows it
        let (code, p) = URI_PREFIXES.iter().enumerate().skip(1).filter(|(_, p)| u.starts_with(*p)).max_by_key(|(_, p)| p.len()).map_or((0, ""), |(i, p)| (i, *p));
        let payload = [&[code as u8][..], &u.as_bytes()[p.len()..]].concat();
        return Ok(Record { tnf: 1, ty: b"U".to_vec(), payload });
    }
    if let Some(t) = r["text"].as_str() {
        let lang = r["locale"].as_str().unwrap_or("en");
        if lang.len() > 63 {
            return Err(format!("locale {lang:?}: at most 63 bytes"));
        }
        let payload = [&[lang.len() as u8][..], lang.as_bytes(), t.as_bytes()].concat();
        return Ok(Record { tnf: 1, ty: b"T".to_vec(), payload });
    }
    if let Some(m) = r["mime"].as_str() {
        return Ok(Record { tnf: 2, ty: m.as_bytes().to_vec(), payload: r["payload"].as_str().unwrap_or_default().as_bytes().to_vec() });
    }
    Err(format!("record {r}: uri, text or mime"))
}

/// The tap as the phone reads it (tap.json): `text` is a tap file, held to the phone from `t` (seconds since 1970)
/// for TAP_SECS
pub fn tap_json(text: &[u8], t: f64) -> Result<Value, String> {
    let v: Value = serde_json::from_slice(text).map_err(|e| e.to_string())?;
    let rs = if v.is_array() { &v } else { &v["records"] };
    let records = rs.as_array().ok_or("no \"records\"")?.iter().map(record).collect::<Result<Vec<_>, _>>()?;
    let tag = &v["tag"];
    let kind = tag["type"].as_str().unwrap_or("miFare");
    // NFTag's type and technology as nfcd numbers them (-[NFCTagReaderSession didDetectTags:connectedTagIndex:] picks
    // the tag class by them)
    let (ty, tech) = match kind {
        "miFare" => (9, 1),
        "iso7816" => (3, 1),
        "iso15693" => (8, 4),
        "feliCa" => (7, 3),
        k => return Err(format!("tag {k}: miFare, iso7816, iso15693 or feliCa")),
    };
    // a 7-byte NXP-style UID (04 ...) unless one is given
    let uid = tag["identifier"].as_str().map(str::to_string).unwrap_or_else(|| format!("04{:012x}", (t * 1e6) as u64 & 0xffff_ffff_ffff));
    let uid = unhex(&uid).filter(|u| !u.is_empty()).ok_or(format!("identifier {uid}: hex"))?;
    Ok(json!({
        // microseconds: exact in a double, and in the guest's NSNumber
        "seq": (t * 1e6) as u64, "t": t, "until": t + TAP_SECS,
        "tag": { "kind": kind, "type": ty, "technology": tech, "identifier": hex(&uid), "ndef": if tag["readOnly"] == true { 3 } else { 2 }, "capacity": tag["capacity"].as_u64().unwrap_or(868) },
        "records": records.iter().map(|r| json!({ "tnf": r.tnf, "type": hex(&r.ty), "payload": hex(&r.payload) })).collect::<Vec<_>>(),
    }))
}

/// Holds a tap (tap_json) to the phone: tap.json, written whole (a rename), then up to its time for the app that read it
/// (tap.ack with its seq). That app's answer {seq, app, pid, session}, or None when no app's session was reading.
pub fn tap(dev: &Path, tap: &Value) -> Result<Option<Value>> {
    let d = dir(dev);
    std::fs::create_dir_all(&d).with_context(|| d.display().to_string())?;
    let _ = std::fs::remove_file(d.join("tap.ack"));
    let tmp = d.join("tap.json.new");
    std::fs::write(&tmp, serde_json::to_vec(tap)?).with_context(|| tmp.display().to_string())?;
    std::fs::rename(&tmp, d.join("tap.json"))?;
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs_f64(TAP_SECS) {
        let ack = std::fs::read(d.join("tap.ack")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        if let Some(a) = ack.filter(|a| a["seq"] == tap["seq"]) {
            return Ok(Some(a));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(tnf: u8, ty: &[u8], payload: &[u8]) -> Record {
        Record { tnf, ty: ty.to_vec(), payload: payload.to_vec() }
    }

    #[test]
    fn records() {
        assert_eq!(record(&json!({ "uri": "https://example.com/a" })).unwrap(), rec(1, b"U", b"\x04example.com/a"));
        assert_eq!(record(&json!({ "uri": "https://www.x86sim.dev" })).unwrap().payload[0], 2);
        assert_eq!(record(&json!({ "uri": "geo:1,2" })).unwrap().payload, b"\x00geo:1,2");
        assert_eq!(record(&json!({ "text": "Hi", "locale": "en" })).unwrap().payload, b"\x02enHi");
        assert_eq!(record(&json!({ "mime": "text/plain", "payload": "x" })).unwrap(), rec(2, b"text/plain", b"x"));
        assert!(record(&json!({ "payload": "00" })).is_err());
    }

    #[test]
    fn taps() {
        let t = tap_json(br#"{"records": [{"uri": "https://example.com"}], "tag": {"type": "iso7816", "identifier": "0102", "readOnly": true}}"#, 100.0).unwrap();
        assert_eq!((t["tag"]["type"].as_u64(), t["tag"]["identifier"].as_str(), t["until"].as_f64(), t["records"][0]["type"].as_str()), (Some(3), Some("0102"), Some(105.0), Some("55")));
        assert_eq!((t["seq"].as_u64(), t["tag"]["ndef"].as_u64()), (Some(100_000_000), Some(3)));
        assert_eq!(tap_json(br#"[{"text": "a"}]"#, 1.0).unwrap()["tag"]["technology"].as_u64(), Some(1));
        assert!(tap_json(br#"{"records": [], "tag": {"type": "nfcB"}}"#, 1.0).is_err());
        assert!(tap_json(b"{}", 1.0).is_err());
    }
}
