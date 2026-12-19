//! x86Sim's phones as Flutter custom devices: `flutter devices`, `flutter run -d <phone>` (hot reload and restart, the
//! Dart VM service for IDE breakpoints and DevTools), `flutter screenshot` and `flutter test integration_test -d
//! <phone>`, as Flutter works with Apple's simulator on a Mac. `x86sim dev flutter devices` writes one entry per
//! iPhone and iPad into Flutter's custom_devices.json (the user's own entries kept) and turns the feature on. Each
//! entry runs x86sim:
//! - ping: `hook ping`, the phone is booted and reached its home screen (Flutter lists only those, as it lists only
//!   booted simulators)
//! - postBuild: `hook build`, the simulator build (`x86sim dev flutter build --simulator`) with the kernel snapshot
//!   Flutter just compiled for the run (its entry point, `-t` or an integration test, and its --dart-defines; FLAVOR in
//!   the environment picks the flavor's native configuration, as for the build)
//! - install: `x86sim install` of that build; uninstall does nothing, as `flutter run` on a Mac installs over the app
//!   and keeps its data
//! - runDebug: `hook run`, the app launched with Flutter's engine switches; its log as Flutter shows it on Apple's
//!   simulator (the runtime's `log stream`, filtered as Flutter's predicate does: the engine's syslog lines, where it
//!   writes "The Dart VM service is listening on http://127.0.0.1:PORT/..." and Dart's `print` goes, Swift's and the
//!   app's own) comes out on the hook's stdout, which Flutter reads. The phone is on the host's network, so the VM
//!   service needs no port forwarding. It ends with the app; Flutter's stop (SIGTERM), its `q` (the hook's parent
//!   gone) or Ctrl-C terminates the app.
//! - screenshot: `hook screenshot`, the newest frame as a base64 PNG
use crate::instance::{self, Instance};
use crate::simctl::{self as sc, Dev};
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

/// What the entries run after the x86sim binary
const HOOK: [&str; 3] = ["dev", "flutter", "hook"];
/// The simulator build, relative to the app (Flutter runs every hook in the app's directory)
const APP: &str = "build/ios-linux-sim/Runner.app";

/// Flutter's custom devices file: ~/.flutter_custom_devices.json when that exists, else custom_devices.json in
/// $XDG_CONFIG_HOME (itself, as Flutter reads it) or ~/.config/flutter
pub fn config_path() -> PathBuf {
    let old = crate::dev::home().join(".flutter_custom_devices.json");
    if old.is_file() {
        return old;
    }
    crate::dev::xdg("XDG_CONFIG_HOME", ".config/flutter").join("custom_devices.json")
}

/// The entry of one phone; `exe` the x86sim the hooks run
fn entry(i: &Instance, exe: &str) -> Value {
    let hook = |h: &str, rest: &[&str]| -> Vec<String> { [exe].iter().chain(&HOOK).chain(&[h]).chain(rest).map(|s| s.to_string()).collect() };
    let udid = Some(i.udid.clone()).filter(|u| !u.is_empty()).unwrap_or_else(|| crate::mksimdevice::udid(&crate::devlife::realpath(&i.dir)));
    json!({
        "id": udid,
        "label": i.name,
        "sdkNameAndVersion": format!("{} Simulator ({}, x86Sim)", i.ios, i.model),
        // the only platforms Flutter takes for a custom device; it only decides how the asset bundle is built, which
        // the build replaces but for the kernel snapshot (not specialized to an OS in debug)
        "platform": "linux-arm64",
        "enabled": true,
        "ping": hook("ping", &[&i.id]),
        "pingSuccessRegex": null,
        "postBuild": hook("build", &["${localPath}"]),
        "install": [exe, "--phone", &i.id, "install", APP],
        "uninstall": ["true"],
        "runDebug": hook("run", &[&i.id, "${engineOptions}"]),
        "forwardPort": null,
        "forwardPortSuccessRegex": null,
        "screenshot": hook("screenshot", &[&i.id]),
    })
}

/// An entry this module wrote: its ping is `<x86sim> dev flutter hook ping ...`
fn is_ours(d: &Value) -> bool {
    let p: Vec<&str> = d["ping"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    p.len() > 4 && p[1..4] == HOOK && p[4] == "ping"
}

/// The custom devices file with x86Sim's entries replaced by `ours` (after the user's own, which are kept as they are,
/// with every other key of the file)
fn merge(mut file: Value, ours: Vec<Value>) -> Result<Value> {
    if file.is_null() {
        file = json!({});
    }
    anyhow::ensure!(file.is_object() && (file["custom-devices"].is_null() || file["custom-devices"].is_array()), "not a Flutter custom devices file (an object with a \"custom-devices\" array)");
    let theirs = file["custom-devices"].as_array().into_iter().flatten().filter(|d| !is_ours(d)).cloned();
    file["custom-devices"] = Value::Array(theirs.chain(ours).collect());
    Ok(file)
}

/// `x86sim dev flutter devices [--remove]`: x86Sim's entries in Flutter's custom devices file, one per iPhone and iPad
/// (or none: `remove`), and Flutter's custom devices turned on
pub fn sync(remove: bool, say: &mut dyn FnMut(&str)) -> Result<()> {
    let path = config_path();
    let file: Value = match std::fs::read(&path) {
        Ok(b) => serde_json::from_slice(&b).with_context(|| format!("{}: not JSON (fix it or move it away)", path.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Value::Null,
        Err(e) => return Err(e).with_context(|| path.display().to_string()),
    };
    let phones: Vec<Instance> = if remove { vec![] } else { instance::list().into_iter().filter(|i| i.platform == "ios" && i.unavailable.is_none()).collect() };
    let exe = crate::dev::tools::exe();
    let ours = phones.iter().map(|i| entry(i, &exe.to_string_lossy())).collect();
    let merged = merge(file, ours).with_context(|| path.display().to_string())?;
    crate::net::write_atomic(&path, format!("{}\n", serde_json::to_string_pretty(&merged)?).as_bytes())?;
    for i in &phones {
        say(&format!("{}  {}  ({}, {})", i.name, i.udid, i.model, i.ios));
    }
    say(&format!("{} x86Sim phone(s) in {}", phones.len(), path.display()));
    if remove {
        return Ok(());
    }
    // the flutter that builds an app in this directory (FLUTTER, an FVM pin, PATH): custom devices are off by default,
    // and the simulator build needs the iOS engine
    let flutter = match crate::dev::build::flutter::flutter_for(Path::new(".")) {
        Ok((f, _)) => f,
        Err(e) => {
            say(&format!("{e:#}: then run `flutter config --enable-custom-devices` and `flutter precache --ios`"));
            return Ok(());
        }
    };
    let o = crate::cancel::output(std::process::Command::new(&flutter).args(["config", "--enable-custom-devices"]))?;
    anyhow::ensure!(o.status.success(), "{} config --enable-custom-devices: {}", flutter.display(), String::from_utf8_lossy(&o.stderr).trim());
    crate::dev::setup::flutter::precache_ios(&flutter, say)?;
    say(&format!("custom devices on in {}; booted phones show in `flutter devices`, `flutter run -d <name>`", flutter.display()));
    Ok(())
}

/// The phone a hook names (its folder)
fn phone(id: &str) -> Result<Instance> {
    instance::find(id).ok_or_else(|| crate::exit::fail(1, format!("no x86Sim phone {id}: x86sim dev flutter devices updates Flutter's list")))
}

/// The phone is booted and at home (or past it)
pub fn ping(id: &str) -> Result<bool> {
    let i = phone(id)?;
    Ok(instance::Monitor::lifecycle(std::slice::from_ref(&i)).first().is_some_and(|s| s.phase == instance::Phase::Running && s.home))
}

/// The simulator build of the app in this directory, with the kernel snapshot in Flutter's asset bundle `assets`
pub fn build(assets: &Path, say: &mut dyn FnMut(&str)) -> Result<PathBuf> {
    // the engine must be the one of the flutter that compiles the reloads: the flutter running this hook
    if crate::dev::var("FLUTTER").is_none() {
        if let Some(root) = std::env::var_os("FLUTTER_ROOT") {
            std::env::set_var("FLUTTER", Path::new(&root).join("bin/flutter"));
        }
    }
    crate::dev::build::flutter::build_sim(Path::new("."), &[], Some(&assets.join("kernel_blob.bin")), say)
}

/// The newest frame as base64 (no newline: Flutter decodes the whole output)
pub fn screenshot(id: &str) -> Result<String> {
    use base64::Engine;
    let png = sc::screenshot_png(&phone(id)?.ring)?;
    Ok(base64::engine::general_purpose::STANDARD.encode(png))
}

/// Flutter's ${engineOptions}, one string ("--enable-dart-profiling=true --enable-checked-mode=true ..."), as the
/// app's arguments: a word that does not start with "--" belongs to the switch before it
fn engine_args(s: &str) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for w in s.split_whitespace() {
        match v.last_mut() {
            Some(last) if !w.starts_with("--") => {
                last.push(' ');
                last.push_str(w);
            }
            _ => v.push(w.to_string()),
        }
    }
    v
}

/// What Flutter shows of an app's log on Apple's simulator (its `log stream` predicate, flutter_tools ios/simulators.dart):
/// the message of a log event of process `pid` from the Flutter engine (where Dart's `print` and the VM service's
/// address go), Swift's runtime or the app's own executable, but for a few known system messages
fn flutter_message(e: &Value, pid: i64) -> Option<&str> {
    let s = |k: &str| e[k].as_str().unwrap_or("");
    let m = e["eventMessage"].as_str()?;
    let from = s("senderImagePath").ends_with("/Flutter")
        || s("senderImagePath").ends_with("/libswiftCore.dylib")
        || (!s("senderImageUUID").is_empty() && s("processImageUUID") == s("senderImageUUID"))
        || ["UIScene life cycle is required", "`UIScene` lifecycle will soon be required", "This process does not adopt UIScene lifecycle."].iter().any(|t| m.contains(t));
    let noise = m.contains(": could not find icon for representation -> com.apple.") || m.starts_with("assertion failed: ") || m.contains(" libxpc.dylib ");
    (s("eventType") == "logEvent" && e["processID"].as_i64() == Some(pid) && from && !noise).then_some(m)
}

/// Launches the app built in this directory on the phone with Flutter's engine switches and passes on its log as
/// Flutter shows it on Apple's simulator (the runtime's `log stream`, [`flutter_message`]) until the app exits or
/// `stop()` (then it is terminated)
pub fn run(id: &str, engine: &str, stop: &dyn Fn() -> bool) -> Result<i32> {
    let dev = Dev::of(&phone(id)?);
    let info = crate::mksimdevice::load_dict(&Path::new(APP).join("Info.plist"))?;
    let key = |k: &str| info.get(k).and_then(|v| v.as_string()).map(String::from).with_context(|| format!("{APP}/Info.plist: no {k}"));
    let (bid, exe) = (key("CFBundleIdentifier")?, key("CFBundleExecutable")?);
    let mut l = sc::Launch { bundle: bid.clone(), args: engine_args(engine), terminate: true, ..Default::default() };
    sc::simctl_child_env(&mut l.env);
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let done = AtomicBool::new(false);
    std::thread::scope(|s| {
        // the device's log, from before the launch: the engine says where the VM service listens in its first second
        let reader = s.spawn(|| {
            let q = sc::LogQuery { process: Some(exe.clone()), style: Some("ndjson".into()), ..Default::default() };
            sc::log_stream(&dev, Some(&exe), None, Some(&q), &mut |l| drop(tx.send(l.to_string())), &mut |_| {}, &|| done.load(Ordering::SeqCst))
        });
        // the app's pid, None when the device's log ended before the launch
        let follow = || -> Result<Option<i64>> {
            // its first line ("Filtering the log data ...") says it runs
            if let Err(RecvTimeoutError::Disconnected) = rx.recv_timeout(Duration::from_secs(30)) {
                return Ok(None);
            }
            let pid = sc::launch(&dev, &l)?;
            // Flutter's `q` ends Flutter without stopping this hook (its custom devices look the session up by another
            // app package than the run's): a new parent stops it too, as `q` terminates the app on Apple's simulator
            // SAFETY: getppid has no preconditions
            let parent = unsafe { libc::getppid() };
            let watch = sc::AppWatch::default();
            let mut checked = Instant::now();
            loop {
                match rx.recv_timeout(Duration::from_millis(200)) {
                    Ok(l) => print_message(&l, pid)?,
                    Err(RecvTimeoutError::Disconnected) => return Ok(Some(pid)),
                    Err(RecvTimeoutError::Timeout) => {}
                }
                // SAFETY: as above
                if stop() || unsafe { libc::getppid() } != parent {
                    let _ = sc::terminate(&dev, &bid);
                    return Ok(Some(pid));
                }
                if checked.elapsed() > Duration::from_secs(2) {
                    checked = Instant::now();
                    if !watch.follows(&dev, pid) {
                        return Ok(Some(pid));
                    }
                }
            }
        };
        let r = follow();
        // the device's log ended and the rest of it passed on (its error: when it ended by itself)
        done.store(true, Ordering::SeqCst);
        let ended = reader.join().map_err(|_| anyhow::anyhow!("the log reader panicked"))?;
        if let Some(pid) = r? {
            for l in rx.try_iter() {
                print_message(&l, pid)?;
            }
        }
        ended.map(|_| 0)
    })
}

/// A line of the device's log (ndjson) on stdout, when Flutter would show it
fn print_message(l: &str, pid: i64) -> std::io::Result<()> {
    let Some(m) = serde_json::from_str::<Value>(l).ok().and_then(|e| flutter_message(&e, pid).map(String::from)) else { return Ok(()) };
    let mut o = std::io::stdout().lock();
    writeln!(o, "{m}")?;
    o.flush()
}
#[cfg(test)]
mod tests {
    use super::*;

    fn phone(id: &str, name: &str) -> Instance {
        let mut i = instance::load(Path::new(&format!("/nonexistent/var/{id}")));
        (i.id, i.name, i.udid, i.ios, i.model) = (id.into(), name.into(), format!("UDID-{id}"), "iOS 27.2".into(), "iPhone 17 Pro".into());
        i
    }

    #[test]
    fn merge_keeps_the_users_entries_and_replaces_ours() {
        let theirs = json!({"id": "pi", "label": "Raspberry Pi", "ping": ["ping", "-c", "1", "pi"], "extra": 1});
        let stale = entry(&phone("device-a64-old", "Old"), "/x/x86sim");
        let file = json!({"$schema": "file:///flutter/schema.json", "custom-devices": [theirs, stale], "other": true});
        let ours = vec![entry(&phone("device-a64-qa", "QA"), "/y/x86sim")];
        let m = merge(file, ours).unwrap();
        assert_eq!(m["$schema"], "file:///flutter/schema.json");
        assert_eq!(m["other"], true);
        let d = m["custom-devices"].as_array().unwrap();
        assert_eq!(d.len(), 2);
        assert_eq!(d[0], theirs);
        assert_eq!(d[1]["id"], "UDID-device-a64-qa");
        assert_eq!(d[1]["label"], "QA");
        assert_eq!(d[1]["ping"], json!(["/y/x86sim", "dev", "flutter", "hook", "ping", "device-a64-qa"]));
        assert_eq!(d[1]["runDebug"], json!(["/y/x86sim", "dev", "flutter", "hook", "run", "device-a64-qa", "${engineOptions}"]));
        assert_eq!(d[1]["install"], json!(["/y/x86sim", "--phone", "device-a64-qa", "install", APP]));
        // removing: only the user's are left
        assert_eq!(merge(m, vec![]).unwrap()["custom-devices"], json!([theirs]));
    }

    #[test]
    fn merge_starts_a_new_file_and_refuses_a_foreign_one() {
        let m = merge(Value::Null, vec![entry(&phone("device-a64", "a64"), "x86sim")]).unwrap();
        assert_eq!(m["custom-devices"].as_array().unwrap().len(), 1);
        assert!(merge(json!([1, 2]), vec![]).is_err());
        assert!(merge(json!({"custom-devices": {}}), vec![]).is_err());
    }

    #[test]
    fn entries_are_what_flutter_takes() {
        let e = entry(&phone("device-a64-qa", "QA"), "x86sim");
        // Flutter refuses an entry without these, or with another platform
        for k in ["id", "label", "sdkNameAndVersion", "enabled", "ping", "install", "uninstall", "runDebug"] {
            assert!(!e[k].is_null(), "{k}");
        }
        assert_eq!(e["platform"], "linux-arm64");
        assert!(is_ours(&e));
        assert!(!is_ours(&json!({"ping": ["x86sim", "dev", "flutter", "build"]})));
    }

    #[test]
    fn engine_options_split_into_switches() {
        assert_eq!(engine_args(""), Vec::<String>::new());
        assert_eq!(engine_args("--enable-dart-profiling=true --enable-checked-mode=true"), ["--enable-dart-profiling=true", "--enable-checked-mode=true"]);
        assert_eq!(engine_args("--route=/a b --trace-startup=true"), ["--route=/a b", "--trace-startup=true"]);
    }

    #[test]
    fn only_what_flutter_shows_of_the_log() {
        let ev = |sender: &str, msg: &str, pid: i64| json!({"eventType": "logEvent", "processID": pid, "processImageUUID": "A", "senderImageUUID": if sender.ends_with("/Runner") { "A" } else { "B" }, "senderImagePath": sender, "eventMessage": msg});
        let fl = "/x/Runner.app/Frameworks/Flutter.framework/Flutter";
        let vm = "flutter: The Dart VM service is listening on http://127.0.0.1:1234/a=/";
        assert_eq!(flutter_message(&ev(fl, vm, 7), 7), Some(vm));
        assert_eq!(flutter_message(&ev("/x/Runner.app/Runner", "app: hi", 7), 7), Some("app: hi"));
        assert_eq!(flutter_message(&ev("/usr/lib/swift/libswiftCore.dylib", "Fatal error", 7), 7), Some("Fatal error"));
        // another launch's, UIKit's, a known system message, not an event
        assert_eq!(flutter_message(&ev(fl, vm, 6), 7), None);
        assert_eq!(flutter_message(&ev("/System/Library/PrivateFrameworks/UIKitCore.framework/UIKitCore", "trace", 7), 7), None);
        assert_eq!(flutter_message(&ev(fl, "assertion failed: x", 7), 7), None);
        let mut e = ev(fl, vm, 7);
        e["eventType"] = json!("activityCreateEvent");
        assert_eq!(flutter_message(&e, 7), None);
    }
}
