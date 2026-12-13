//! Unix-socket -> `--stdio` bridge for `mtlvk` (e.g. WSL 2 `hvsocket` interop -> Windows `mtlvk.exe --stdio`).
//!
//! metalhostd connects to a local Unix socket and passes guest `MTLBuffer` / `IOSurface` memfds via
//! `SCM_RIGHTS`. This bridge maps those memfds locally on Unix, forwards `(st_dev, st_ino)` in an
//! extended `BUF_NEW` so `VRAM_TARGETS` works unchanged on the helper, and synchronizes 4 KiB
//! dirty pages in both directions (`BUF_WRITE` before `TEX_NEW_BUF` / `CB_COMMIT`, `EV_BUF_SYNC`
//! before `EV_CB_DONE`).
//!
//! No TCP port is opened and `PATH` is never searched: the caller must opt in with an explicit
//! absolute path via `--bridge` or `MTLVK_WIN_EXE`.

use crate::proto::*;
use crate::remote::{collect_cb_refs, diff_dirty_pages, encode_raw_sync_frame, SYNC_PAGE};
use std::collections::HashMap;
use std::io::{BufReader, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

#[derive(Debug, PartialEq, Eq)]
enum BridgeAction {
    ListGpus(String),
    Serve { exe: String, sock: String },
}

fn bridge_disabled(val: &str) -> bool {
    let v = val.trim();
    v == "0" || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("none")
}

fn parse_bridge_cli(args: &[String], env_win_exe: Option<&str>, env_device_id: Option<&str>) -> Result<Option<BridgeAction>, String> {
    let mut bridge_arg: Option<String> = None;
    let mut rest: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--bridge" {
            let Some(val) = args.get(i + 1) else {
                return Err("--bridge requires an explicit absolute path to mtlvk.exe".into());
            };
            bridge_arg = Some(val.clone());
            i += 2;
        } else if let Some(val) = args[i].strip_prefix("--bridge=") {
            bridge_arg = Some(val.to_string());
            i += 1;
        } else {
            rest.push(&args[i]);
            i += 1;
        }
    }
    let first = rest.first().copied();
    let env_exe = || env_win_exe.map(str::trim).filter(|s| !s.is_empty() && !bridge_disabled(s)).map(str::to_string);
    if matches!(first, Some("--list-gpus" | "list-gpus")) {
        return Ok(bridge_arg.or_else(env_exe).map(BridgeAction::ListGpus));
    }
    if matches!(first, Some("--stdio" | "selftest" | "selftest-compute")) {
        return Ok(None);
    }
    let want_cpu = env_device_id.map(str::trim) == Some("cpu");
    let exe = bridge_arg.or_else(|| if want_cpu { None } else { env_exe() });
    Ok(exe.map(|exe| BridgeAction::Serve { exe, sock: first.unwrap_or(crate::DEFAULT_SOCKET).to_string() }))
}

/// Intercepts CLI flags / `MTLVK_WIN_EXE` when Unix bridging is explicitly requested.
/// Returns `None` to fall through untouched to native local Linux `mtlvk`.
pub fn try_handle_cli(args: &[String]) -> Option<i32> {
    let env_win_exe = std::env::var("MTLVK_WIN_EXE").ok();
    let env_device_id = std::env::var("MTLVK_DEVICE_ID").ok();
    let action = match parse_bridge_cli(args, env_win_exe.as_deref(), env_device_id.as_deref()) {
        Ok(Some(a)) => a,
        Ok(None) => return None,
        Err(e) => {
            eprintln!("mtlvk: {e}");
            return Some(2);
        }
    };
    let res = match action {
        BridgeAction::ListGpus(exe) => list_gpus(&exe),
        BridgeAction::Serve { exe, sock } => run(&exe, &sock),
    };
    Some(match res {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("mtlvk: {e}");
            1
        }
    })
}

fn send_frame(w: &mut impl Write, op: u32, seq: u64, payload: &[u8]) -> std::io::Result<()> {
    let mut hdr = [0u8; 16];
    hdr[0..4].copy_from_slice(&op.to_le_bytes());
    hdr[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    hdr[8..16].copy_from_slice(&seq.to_le_bytes());
    if payload.len() <= 65536 {
        let mut buf = Vec::with_capacity(16 + payload.len());
        buf.extend_from_slice(&hdr);
        buf.extend_from_slice(payload);
        w.write_all(&buf)
    } else {
        w.write_all(&hdr)?;
        w.write_all(payload)
    }
}

fn recv_frame_into(r: &mut impl Read, body: &mut Vec<u8>) -> std::io::Result<(u32, u64)> {
    let mut hdr = [0u8; 16];
    r.read_exact(&mut hdr)?;
    let op = u32::from_le_bytes(hdr[0..4].try_into().unwrap());
    let size = u32::from_le_bytes(hdr[4..8].try_into().unwrap()) as usize;
    let seq = u64::from_le_bytes(hdr[8..16].try_into().unwrap());
    body.resize(size, 0);
    if size > 0 {
        r.read_exact(body)?;
    }
    Ok((op, seq))
}

fn recv_frame(r: &mut impl Read) -> std::io::Result<(u32, u64, Vec<u8>)> {
    let mut body = Vec::new();
    let (op, seq) = recv_frame_into(r, &mut body)?;
    Ok((op, seq, body))
}

/// Finds a live WSL 2 interop socket (`/run/WSL/<pid>_interop`) when `WSL_INTEROP` is unset
/// (for example inside a `systemd --user` scope or `x86sim serve`).
fn find_wsl_interop() -> Option<std::path::PathBuf> {
    if let Some(p) = std::env::var_os("WSL_INTEROP").filter(|v| !v.is_empty()).map(std::path::PathBuf::from) {
        if p.exists() {
            return Some(p);
        }
    }
    std::fs::read_dir("/run/WSL")
        .ok()?
        .flatten()
        .filter_map(|e| {
            let pid = e.file_name().to_str()?.strip_suffix("_interop")?.to_string();
            (!pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()) && Path::new(&format!("/proc/{pid}")).exists())
                .then(|| (e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), e.path()))
        })
        .max_by_key(|(t, _)| *t)
        .map(|(_, p)| p)
}

/// Validates an explicit `--bridge` / `MTLVK_WIN_EXE` helper path.
/// Requires an absolute path to an existing file — never resolves a bare name from `PATH`.
pub fn resolve_win_exe(spec: &str) -> Result<String, String> {
    let s = spec.trim();
    let s = s.strip_prefix("exec:").or_else(|| s.strip_prefix("stdio:")).unwrap_or(s).trim();
    if s.is_empty() {
        return Err("empty helper path (pass an explicit absolute path to mtlvk.exe)".into());
    }
    let path = Path::new(s);
    if !path.is_absolute() {
        return Err(format!("refusing non-absolute helper path {s:?} (PATH lookup is disabled; pass an explicit absolute path)"));
    }
    if !path.is_file() {
        return Err(format!("helper executable not found: {s}"));
    }
    Ok(s.to_string())
}

fn spawn_stdio_server(exe: &str) -> Result<Child, String> {
    let mut cmd = Command::new(exe);
    cmd.arg("--stdio").stdin(Stdio::piped()).stdout(Stdio::piped());
    if let Some(interop) = find_wsl_interop() {
        cmd.env("WSL_INTEROP", interop);
    }
    match std::env::var("MTLVK_STDIO_LOG").ok().filter(|p| !p.trim().is_empty()) {
        Some(log_path) => {
            let f = std::fs::OpenOptions::new().create(true).append(true).open(&log_path).map_err(|e| format!("open MTLVK_STDIO_LOG {log_path}: {e}"))?;
            cmd.stderr(Stdio::from(f));
        }
        None => {
            cmd.stderr(Stdio::inherit());
        }
    }
    const FORWARD_VARS: &str = "MTLVK_TIMING:MTLVK_SYNC_STATS:MTLVK_GPU:MTLVK_DEVICE_ID:MTLVK_SKIP_OFFSCREEN_SYNC:MTLVK_VRAM_TARGETS:MTLVK_LOG:MTLVK_HANG_SECS:MTLVK_PIPELINE_CACHE_MB";
    let wslenv = match std::env::var("WSLENV") {
        Ok(cur) if !cur.trim().is_empty() => format!("{cur}:{FORWARD_VARS}"),
        _ => FORWARD_VARS.to_string(),
    };
    cmd.env("WSLENV", wslenv);
    cmd.spawn().map_err(|e| format!("spawn {exe} --stdio: {e}"))
}

fn query_remote_gpus(exe: &str) -> Result<(String, String), String> {
    let mut child = spawn_stdio_server(exe)?;
    let mut stdin = child.stdin.take().ok_or_else(|| format!("{exe}: missing stdin"))?;
    let mut stdout = child.stdout.take().ok_or_else(|| format!("{exe}: missing stdout"))?;
    let res = (|| -> Result<(String, String), String> {
        send_frame(&mut stdin, LIST_GPUS, 1, &[]).map_err(|e| format!("send LIST_GPUS to {exe}: {e}"))?;
        let (op, _, body) = recv_frame(&mut stdout).map_err(|e| format!("read LIST_GPUS from {exe}: {e}"))?;
        if op != (LIST_GPUS | REPLY) {
            return Err(format!("unexpected LIST_GPUS reply op {op:#x}"));
        }
        let mut r = Rd::new(&body);
        let l1 = r.u32() as usize;
        let list_json = String::from_utf8_lossy(r.bytes(l1)).into_owned();
        let l2 = r.u32() as usize;
        let active_json = String::from_utf8_lossy(r.bytes(l2)).into_owned();
        if r.short {
            return Err("truncated LIST_GPUS reply".into());
        }
        Ok((list_json, active_json))
    })();
    drop(stdin);
    drop(stdout);
    let _ = child.wait();
    res
}

fn merge_gpu_list_json(remote_json: &str, local_cpu_rows: &[String]) -> String {
    if local_cpu_rows.is_empty() || remote_json.contains("\"type\":\"cpu\"") {
        return remote_json.to_string();
    }
    let Some(inner) = remote_json.trim().strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
        return remote_json.to_string();
    };
    if inner.trim().is_empty() {
        format!("[{}]", local_cpu_rows.join(",\n "))
    } else {
        format!("[{inner},\n {}]", local_cpu_rows.join(",\n "))
    }
}

pub fn list_gpus(spec: &str) -> Result<(), String> {
    let exe = resolve_win_exe(spec)?;
    let (list_json, _) = query_remote_gpus(&exe)?;
    let local_cpu = crate::gpus::local_cpu_json_rows(list_json.matches("\"index\":").count());
    println!("{}", merge_gpu_list_json(&list_json, &local_cpu));
    Ok(())
}

fn replace_pid_in_json(json: &str, pid: u32) -> String {
    let Some(pos) = json.rfind("\"pid\":") else { return json.to_string() };
    let val_start = pos + 6;
    let Some(rel_end) = json[val_start..].find([',', '}']) else { return json.to_string() };
    format!("{}{pid}{}", &json[..val_start], &json[val_start + rel_end..])
}

fn extract_json_str(json: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\":\"");
    let start = json.find(&pat)? + pat.len();
    let (mut out, mut esc) = (String::new(), false);
    for c in json[start..].chars() {
        if esc {
            out.push(c);
            esc = false;
        } else if c == '\\' {
            esc = true;
        } else if c == '"' {
            return Some(out);
        } else {
            out.push(c);
        }
    }
    None
}

fn write_atomic(path: &Path, content: &str) {
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    if std::fs::write(&tmp, content).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

struct MappedBuf {
    map_base: *mut u8,
    map_len: usize,
    ptr: *mut u8,
    len: usize,
    shadow: Vec<u8>,
}
// SAFETY: `MappedBuf` owns a `MAP_SHARED` mapping and is only accessed while holding its `Mutex`.
unsafe impl Send for MappedBuf {}

impl Drop for MappedBuf {
    fn drop(&mut self) {
        if !self.map_base.is_null() && self.map_len > 0 {
            // SAFETY: unmapping the mapping we created in `map_memfd`.
            unsafe { libc::munmap(self.map_base.cast(), self.map_len) };
        }
    }
}

impl MappedBuf {
    fn map_memfd(fd: &OwnedFd, off: u64, length: u64) -> std::io::Result<Self> {
        let page = SYNC_PAGE as u64;
        let map_off = off & !(page - 1);
        let delta = off - map_off;
        let map_len = ((delta + length.max(1) + page - 1) & !(page - 1)) as usize;
        // SAFETY: mapping a memfd passed over SCM_RIGHTS.
        let base = unsafe { libc::mmap(std::ptr::null_mut(), map_len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd.as_raw_fd(), map_off as libc::off_t) };
        if base == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error());
        }
        let map_base = base.cast::<u8>();
        // SAFETY: `delta + length <= map_len`.
        let ptr = unsafe { map_base.add(delta as usize) };
        Ok(MappedBuf { map_base, map_len, ptr, len: length as usize, shadow: vec![0u8; length as usize] })
    }

    fn as_slice(&self) -> &[u8] {
        // SAFETY: `ptr..ptr+len` lies within our live `mmap`.
        if self.len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(self.ptr, self.len) } }
    }

    fn write_synced(&mut self, off: usize, data: &[u8]) {
        if off <= self.len && data.len() <= self.len - off && !data.is_empty() {
            // SAFETY: `off + data.len() <= self.len` within our live `MAP_SHARED` mapping.
            unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), self.ptr.add(off), data.len()) };
            self.shadow[off..off + data.len()].copy_from_slice(data);
        }
    }
}

#[derive(Default)]
struct BridgeMirrors {
    by_id: HashMap<u64, Arc<Mutex<MappedBuf>>>,
    by_key: HashMap<(u64, u64, u64, u64), (Arc<Mutex<MappedBuf>>, usize)>,
    id_keys: HashMap<u64, (u64, u64, u64, u64)>,
}

impl BridgeMirrors {
    fn remove_id(&mut self, id: u64) {
        self.by_id.remove(&id);
        if let Some(k) = self.id_keys.remove(&id) {
            if let Some((_, count)) = self.by_key.get_mut(&k) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    self.by_key.remove(&k);
                }
            }
        }
    }
}

struct BridgeConn {
    mirrors: Mutex<BridgeMirrors>,
}

impl BridgeConn {
    fn push_dirty_buf<W: Write>(remote: &mut W, scratch: &mut Vec<u8>, id: u64, m: &mut MappedBuf) -> std::io::Result<()> {
        if m.len == 0 {
            return Ok(());
        }
        // SAFETY: `m.ptr..m.ptr+m.len` is a live mmap disjoint from `m.shadow`.
        let cur = unsafe { std::slice::from_raw_parts(m.ptr, m.len) };
        let mut res = Ok(());
        diff_dirty_pages(cur, &mut m.shadow, |off, chunk| {
            if res.is_ok() {
                encode_raw_sync_frame(scratch, BUF_WRITE, id, off as u64, chunk);
                res = remote.write_all(scratch);
            }
        });
        res
    }

    fn push_dirty_items<W: Write>(&self, remote: &mut W, scratch: &mut Vec<u8>, ids: Option<&[u64]>) -> std::io::Result<()> {
        let items: Vec<(u64, Arc<Mutex<MappedBuf>>)> = {
            let map = self.mirrors.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match ids {
                Some(ids) => ids.iter().filter_map(|&id| map.by_id.get(&id).map(|m| (id, m.clone()))).collect(),
                None => map.by_id.iter().map(|(&id, m)| (id, m.clone())).collect(),
            }
        };
        for (id, arc) in items {
            Self::push_dirty_buf(remote, scratch, id, &mut arc.lock().unwrap_or_else(std::sync::PoisonError::into_inner))?;
        }
        Ok(())
    }

    fn run_remote_to_unix<R: Read>(&self, mut remote: R, mut unix: UnixStream) {
        let mut body = Vec::new();
        while let Ok((op, seq)) = recv_frame_into(&mut remote, &mut body) {
            if op == EV_BUF_SYNC && body.len() >= 24 {
                let mut r = Rd::new(&body);
                let (id, off, raw_len) = (r.u64(), r.u64() as usize, r.u64() as usize);
                let data = r.bytes(raw_len);
                if !r.short {
                    if let Some(arc) = self.mirrors.lock().unwrap_or_else(std::sync::PoisonError::into_inner).by_id.get(&id).cloned() {
                        arc.lock().unwrap_or_else(std::sync::PoisonError::into_inner).write_synced(off, data);
                    }
                }
                continue;
            }
            if send_frame(&mut unix, op, seq, &body).is_err() {
                break;
            }
        }
        let _ = unix.shutdown(Shutdown::Both);
    }

    fn run_unix_to_remote<W: Write>(&self, mut unix: UnixStream, mut remote: W) {
        let unix_fd = unix.as_raw_fd();
        let (mut tex_buf, mut body, mut scratch) = (HashMap::<u64, u64>::new(), Vec::new(), Vec::new());
        while let Ok((hdr, passed)) = crate::conn::recv_header(unix_fd) {
            // SAFETY: `recv_header` received this fd via SCM_RIGHTS; we own it exclusively.
            let fd = passed.map(|f| unsafe { OwnedFd::from_raw_fd(f) });
            let op = u32::from_le_bytes(hdr[0..4].try_into().unwrap());
            let size = u32::from_le_bytes(hdr[4..8].try_into().unwrap()) as usize;
            let seq = u64::from_le_bytes(hdr[8..16].try_into().unwrap());
            body.resize(size, 0);
            if size > 0 && unix.read_exact(&mut body).is_err() {
                break;
            }

            if op == BUF_NEW && body.len() >= 40 {
                if let Some(fd) = fd {
                    let mut r = Rd::new(&body);
                    let (id, length, _, off, _, shared) = (r.u64(), r.u64(), r.u64(), r.u64(), r.u32(), r.u32());
                    // SAFETY: fstat of our own OwnedFd.
                    let mut st: libc::stat = unsafe { std::mem::zeroed() };
                    let (dev, ino) = if unsafe { libc::fstat(fd.as_raw_fd(), &mut st) } == 0 { (st.st_dev as u64, st.st_ino as u64) } else { (0, 0) };
                    if shared != 0 {
                        let dk = (dev != 0 || ino != 0).then_some((dev, ino, off, length));
                        let reused = dk.and_then(|dk| {
                            let mut map = self.mirrors.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                            map.remove_id(id);
                            let arc = map.by_key.get_mut(&dk).map(|(arc, count)| {
                                *count += 1;
                                arc.clone()
                            })?;
                            map.by_id.insert(id, arc.clone());
                            map.id_keys.insert(id, dk);
                            Some(arc)
                        });
                        let mapped = match reused {
                            Some(arc) => Ok((arc, true)),
                            None => MappedBuf::map_memfd(&fd, off, length).map(|m| {
                                let arc = Arc::new(Mutex::new(m));
                                let mut map = self.mirrors.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                                map.remove_id(id);
                                map.by_id.insert(id, arc.clone());
                                if let Some(dk) = dk {
                                    map.by_key.insert(dk, (arc.clone(), 1));
                                    map.id_keys.insert(id, dk);
                                }
                                (arc, false)
                            }),
                        };
                        match mapped {
                            Ok((arc, was_reused)) => {
                                drop(fd);
                                let mut ext = Vec::with_capacity(56);
                                ext.extend_from_slice(&body[..32]);
                                ext.extend_from_slice(&0u32.to_le_bytes());
                                ext.extend_from_slice(&1u32.to_le_bytes());
                                ext.extend_from_slice(&dev.to_le_bytes());
                                ext.extend_from_slice(&ino.to_le_bytes());
                                if send_frame(&mut remote, BUF_NEW, seq, &ext).is_err() {
                                    break;
                                }
                                let mut m = arc.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                                if (was_reused || m.as_slice().iter().any(|&b| b != 0)) && Self::push_dirty_buf(&mut remote, &mut scratch, id, &mut m).is_err() {
                                    break;
                                }
                                continue;
                            }
                            Err(e) => eprintln!("mtlvk bridge: mmap failed for buf {id:#x} ({e}); falling back to copied=1"),
                        }
                    }
                    drop(fd);
                    if send_frame(&mut remote, op, seq, &body).is_err() {
                        break;
                    }
                    continue;
                }
            }
            drop(fd);

            if op == TEX_NEW_BUF && body.len() >= 16 {
                let (tex_id, buf_id) = (u64::from_le_bytes(body[0..8].try_into().unwrap()), u64::from_le_bytes(body[8..16].try_into().unwrap()));
                tex_buf.insert(tex_id, buf_id);
                if self.push_dirty_items(&mut remote, &mut scratch, Some(&[buf_id])).is_err() {
                    break;
                }
            } else if op == TEX_VIEW && body.len() >= 16 {
                let (tex_id, parent_id) = (u64::from_le_bytes(body[0..8].try_into().unwrap()), u64::from_le_bytes(body[8..16].try_into().unwrap()));
                if let Some(&buf_id) = tex_buf.get(&parent_id) {
                    tex_buf.insert(tex_id, buf_id);
                }
            } else if op == CB_COMMIT {
                let refs = collect_cb_refs(&body).map(|(mut bufs, texes)| {
                    for t in texes {
                        if let Some(&b) = tex_buf.get(&t) {
                            if !bufs.contains(&b) {
                                bufs.push(b);
                            }
                        }
                    }
                    bufs
                });
                if self.push_dirty_items(&mut remote, &mut scratch, refs.as_deref()).is_err() {
                    break;
                }
            } else if op == OBJ_DEL && body.len() >= 8 {
                let id = u64::from_le_bytes(body[0..8].try_into().unwrap());
                tex_buf.remove(&id);
                self.mirrors.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove_id(id);
            }

            if send_frame(&mut remote, op, seq, &body).is_err() {
                break;
            }
        }
        let _ = unix.shutdown(Shutdown::Both);
        drop(remote);
    }
}

fn serve_conn(n: usize, unix: UnixStream, exe: &str) {
    let mut child = match spawn_stdio_server(exe) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{} mtlvk bridge: conn{n}: {e}", crate::conn::log_time());
            return;
        }
    };
    let (Some(stdin), Some(stdout), Ok(unix_down)) = (child.stdin.take(), child.stdout.take(), unix.try_clone()) else {
        let _ = child.kill();
        let _ = child.wait();
        return;
    };
    let state = Arc::new(BridgeConn { mirrors: Mutex::new(BridgeMirrors::default()) });
    let s2 = state.clone();
    let down = std::thread::Builder::new().name(format!("bridge{n}-down")).spawn(move || {
        s2.run_remote_to_unix(BufReader::with_capacity(256 << 10, stdout), unix_down);
    });
    state.run_unix_to_remote(unix, stdin);
    if let Ok(h) = down {
        let _ = h.join();
    }
    let _ = child.wait();
}

pub fn run(spec: &str, sock_path: &str) -> Result<(), String> {
    // SAFETY: standard POSIX signal disposition so client disconnect yields EPIPE.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
    let exe = resolve_win_exe(spec)?;
    let (_, active_json) = query_remote_gpus(&exe)?;
    let sp = Path::new(sock_path);
    if let Some(dir) = sp.parent().filter(|p| !p.as_os_str().is_empty()) {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::remove_file(sp);
    write_atomic(&sp.with_extension("gpu"), &replace_pid_in_json(&active_json, std::process::id()));
    let gpu_name = extract_json_str(&active_json, "name").unwrap_or_else(|| "Windows Vulkan GPU".into());
    let state_json = format!(
        "{{\"gpu\":{},\"udmabuf\":\"off: stdio-bridge\",\"direct\":0,\"udmabuf_buffers\":0,\"mirrored\":0,\"mirror_reason\":\"stdio-bridge\",\"indices\":{{\"sampler_used\":0,\"sampler_max\":3999,\"sampler_objects\":0,\"sampler_states\":0,\"texture_used\":0,\"texture_max\":65535}}}}",
        crate::gpus::json_str(&format!("{gpu_name} (stdio hvsocket bridge)"))
    );
    write_atomic(Path::new(&format!("{sock_path}.state")), &state_json);
    let listener = UnixListener::bind(sp).map_err(|e| format!("bind {sock_path}: {e}"))?;
    eprintln!("mtlvk: bridge listening on {sock_path} -> {exe} --stdio (GPU: {gpu_name})");
    crate::start_idle_exit(sock_path.to_string());
    for (n, stream) in listener.incoming().enumerate() {
        match stream {
            Ok(s) => {
                let (exe, guard) = (exe.clone(), crate::ConnGuard::new());
                let _ = std::thread::Builder::new().name(format!("bridge{n}")).spawn(move || {
                    let _g = guard;
                    serve_conn(n, s, &exe);
                });
            }
            Err(e) => eprintln!("mtlvk bridge: accept: {e}"),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_cli_requires_explicit_opt_in_and_respects_cpu() {
        let s = |v: &[&str]| v.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
        assert_eq!(parse_bridge_cli(&s(&[]), None, None).unwrap(), None);
        assert_eq!(parse_bridge_cli(&s(&["--list-gpus"]), None, None).unwrap(), None);
        assert_eq!(parse_bridge_cli(&s(&["--stdio"]), Some("/mnt/c/mtlvk.exe"), None).unwrap(), None);
        assert_eq!(parse_bridge_cli(&s(&["/tmp/a.sock"]), Some("0"), None).unwrap(), None);
        assert_eq!(parse_bridge_cli(&s(&["/tmp/a.sock"]), Some("/mnt/c/mtlvk.exe"), Some("cpu")).unwrap(), None);
        assert_eq!(
            parse_bridge_cli(&s(&["--bridge", "/mnt/c/mtlvk.exe", "/tmp/a.sock"]), None, None).unwrap(),
            Some(BridgeAction::Serve { exe: "/mnt/c/mtlvk.exe".into(), sock: "/tmp/a.sock".into() })
        );
        assert_eq!(
            parse_bridge_cli(&s(&["--list-gpus"]), Some("/mnt/c/mtlvk.exe"), None).unwrap(),
            Some(BridgeAction::ListGpus("/mnt/c/mtlvk.exe".into()))
        );
    }

    #[test]
    fn resolve_win_exe_rejects_path_lookup_and_requires_absolute_file() {
        for bad in ["", "   ", "mtlvk.exe", "./mtlvk.exe", "exec:mtlvk.exe", "127.0.0.1:7390", "/nonexistent/mtlvk.exe"] {
            assert!(resolve_win_exe(bad).is_err(), "{bad:?} should be rejected");
        }
        let abs = std::env::current_exe().unwrap();
        let abs = abs.to_str().unwrap();
        assert_eq!(resolve_win_exe(abs).unwrap(), abs);
        assert_eq!(resolve_win_exe(&format!("exec:{abs}")).unwrap(), abs);
        assert_eq!(resolve_win_exe(&format!("stdio:{abs}")).unwrap(), abs);
    }

    #[test]
    fn json_and_gpu_list_helpers() {
        let j = "{\"want\":\"auto\",\"name\":\"AMD Radeon \\\"RX\\\" 6750 XT\",\"pid\":3672}\n";
        assert_eq!(replace_pid_in_json(j, 9999), "{\"want\":\"auto\",\"name\":\"AMD Radeon \\\"RX\\\" 6750 XT\",\"pid\":9999}\n");
        assert_eq!(extract_json_str(j, "name").as_deref(), Some("AMD Radeon \"RX\" 6750 XT"));
        let cpu = vec!["{\"index\":1,\"type\":\"cpu\",\"name\":\"llvmpipe\",\"auto\":false}".to_string()];
        let merged = merge_gpu_list_json("[{\"index\":0,\"type\":\"discrete\",\"name\":\"RX\",\"auto\":true}]", &cpu);
        assert!(merged.contains("RX") && merged.contains("llvmpipe"));
        assert_eq!(merge_gpu_list_json(&merged, &cpu), merged);
    }

    fn send_with_fd(sock: &UnixStream, op: u32, seq: u64, payload: &[u8], fd: i32) {
        let mut hdr = [0u8; 16];
        hdr[0..4].copy_from_slice(&op.to_le_bytes());
        hdr[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        hdr[8..16].copy_from_slice(&seq.to_le_bytes());
        let mut iov = libc::iovec { iov_base: hdr.as_mut_ptr().cast(), iov_len: hdr.len() };
        let mut cbuf = [0u64; 8];
        // SAFETY: sending a valid SCM_RIGHTS control message over a Unix stream socket.
        unsafe {
            let mut msg: libc::msghdr = std::mem::zeroed();
            msg.msg_iov = &mut iov;
            msg.msg_iovlen = 1;
            msg.msg_control = cbuf.as_mut_ptr().cast();
            msg.msg_controllen = libc::CMSG_SPACE(std::mem::size_of::<i32>() as u32) as usize;
            let cm = libc::CMSG_FIRSTHDR(&msg);
            (*cm).cmsg_level = libc::SOL_SOCKET;
            (*cm).cmsg_type = libc::SCM_RIGHTS;
            (*cm).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<i32>() as u32) as _;
            std::ptr::copy_nonoverlapping(&fd as *const i32 as *const u8, libc::CMSG_DATA(cm), std::mem::size_of::<i32>());
            assert_eq!(libc::sendmsg(sock.as_raw_fd(), &msg, 0), 16);
        }
        let mut s = sock;
        s.write_all(payload).unwrap();
    }

    #[test]
    fn bridge_stdio_pipe_roundtrip_memfd_dedup_and_ev_buf_sync() {
        let make_pipe = || -> (std::fs::File, std::fs::File) {
            let mut fds = [0i32; 2];
            assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
            unsafe { (std::fs::File::from_raw_fd(fds[0]), std::fs::File::from_raw_fd(fds[1])) }
        };
        let (mut srv_in, bridge_out) = make_pipe();
        let (bridge_in, mut srv_out) = make_pipe();

        const LEN: usize = SYNC_PAGE * 3;
        let mfd = unsafe { libc::memfd_create(c"bridge-test".as_ptr(), 0) };
        assert!(mfd >= 0 && unsafe { libc::ftruncate(mfd, LEN as i64) } == 0);
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        assert_eq!(unsafe { libc::fstat(mfd, &mut st) }, 0);
        let expected_key = (st.st_dev as u64, st.st_ino as u64);
        let base = unsafe { libc::mmap(std::ptr::null_mut(), LEN, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, mfd, 0) } as *mut u8;
        assert_ne!(base as *mut libc::c_void, libc::MAP_FAILED);
        let mem = unsafe { std::slice::from_raw_parts_mut(base, LEN) };
        mem[0..16].fill(0x11);

        let mock_srv = std::thread::spawn(move || {
            let mut remote_buf = vec![0u8; LEN];
            let (op, seq, body) = recv_frame(&mut srv_in).unwrap();
            assert_eq!((op, body.len()), (BUF_NEW, 56));
            let mut r = Rd::new(&body);
            let (id, length, _, _, has_fd, shared, dev, ino) = (r.u64(), r.u64(), r.u64(), r.u64(), r.u32(), r.u32(), r.u64(), r.u64());
            assert_eq!((id, length, has_fd, shared, dev, ino), (42, LEN as u64, 0, 1, expected_key.0, expected_key.1));
            let mut rep = Wr::default(); rep.i32(0).u32(0).u64(0xDEAD_BEEF);
            send_frame(&mut srv_out, BUF_NEW | REPLY, seq, &rep.0).unwrap();

            loop {
                let (op, _, body) = recv_frame(&mut srv_in).unwrap();
                if op == BUF_WRITE {
                    let mut r = Rd::new(&body);
                    let (bid, off, blen) = (r.u64(), r.u64() as usize, r.u64() as usize);
                    assert_eq!(bid, 42);
                    remote_buf[off..off + blen].copy_from_slice(r.bytes(blen));
                } else if op == CB_COMMIT {
                    assert!(remote_buf[0..16].iter().all(|&b| b == 0x11));
                    assert!(remote_buf[SYNC_PAGE * 2..SYNC_PAGE * 2 + 8].iter().all(|&b| b == 0x22));
                    let mut sync_frame = Vec::new();
                    encode_raw_sync_frame(&mut sync_frame, EV_BUF_SYNC, 42, SYNC_PAGE as u64, &vec![0x77u8; SYNC_PAGE]);
                    srv_out.write_all(&sync_frame).unwrap();
                    let mut done = Wr::default(); done.u64(99).u32(4).u32(0).f64(0.0).f64(0.0);
                    send_frame(&mut srv_out, EV_CB_DONE, 0, &done.0).unwrap();
                    break;
                } else {
                    panic!("unexpected op {op}");
                }
            }
            let (op, seq, body) = recv_frame(&mut srv_in).unwrap();
            assert_eq!((op, Rd::new(&body).u64()), (BUF_NEW, 43));
            let mut rep = Wr::default(); rep.i32(0).u32(0).u64(0xCAFE_BABE);
            send_frame(&mut srv_out, BUF_NEW | REPLY, seq, &rep.0).unwrap();
            assert_eq!(recv_frame(&mut srv_in).unwrap().0, CB_COMMIT, "secondary BUF_NEW must not bounce BUF_WRITE");
            let mut done = Wr::default(); done.u64(100).u32(4).u32(0).f64(0.0).f64(0.0);
            send_frame(&mut srv_out, EV_CB_DONE, 0, &done.0).unwrap();
            for expect in [42u64, 43] {
                let (op, _, body) = recv_frame(&mut srv_in).unwrap();
                assert_eq!((op, Rd::new(&body).u64()), (OBJ_DEL, expect));
            }
        });

        let (mut client, bridge_unix) = UnixStream::pair().unwrap();
        let bridge_unix_down = bridge_unix.try_clone().unwrap();
        let state = Arc::new(BridgeConn { mirrors: Mutex::new(BridgeMirrors::default()) });
        let s2 = state.clone();
        let down = std::thread::spawn(move || s2.run_remote_to_unix(BufReader::new(bridge_in), bridge_unix_down));
        let up = std::thread::spawn(move || state.run_unix_to_remote(bridge_unix, bridge_out));

        let mut bnew = Wr::default(); bnew.u64(42).u64(LEN as u64).u64(0).u64(0).u32(1).u32(1);
        send_with_fd(&client, BUF_NEW, 1, &bnew.0, mfd);
        assert_eq!(recv_frame(&mut client).unwrap().0, BUF_NEW | REPLY);

        mem[SYNC_PAGE * 2..SYNC_PAGE * 2 + 8].fill(0x22);
        let mut u = Wr::default(); u.u64(42).u32(3).u32(0);
        let mut cb = Wr::default(); cb.u64(1).u64(99).u32(1).u32(0).u32(C_CS_USE).u32(u.0.len() as u32).bytes(&u.0);
        send_frame(&mut client, CB_COMMIT, 0, &cb.0).unwrap();
        let (op, _, done) = recv_frame(&mut client).unwrap();
        assert_eq!((op, Rd::new(&done).u64()), (EV_CB_DONE, 99));
        assert!(mem[SYNC_PAGE..SYNC_PAGE * 2].iter().all(|&b| b == 0x77));

        let mut bnew2 = Wr::default(); bnew2.u64(43).u64(LEN as u64).u64(0).u64(0).u32(1).u32(1);
        send_with_fd(&client, BUF_NEW, 2, &bnew2.0, mfd);
        assert_eq!(recv_frame(&mut client).unwrap().0, BUF_NEW | REPLY);
        let mut u2 = Wr::default(); u2.u64(43).u32(1).u32(0);
        let mut cb2 = Wr::default(); cb2.u64(1).u64(100).u32(1).u32(0).u32(C_CS_USE).u32(u2.0.len() as u32).bytes(&u2.0);
        send_frame(&mut client, CB_COMMIT, 0, &cb2.0).unwrap();
        assert_eq!(recv_frame(&mut client).unwrap().0, EV_CB_DONE);

        for id in [42u64, 43] {
            let mut del = Wr::default(); del.u64(id);
            send_frame(&mut client, OBJ_DEL, 0, &del.0).unwrap();
        }
        drop(client);
        mock_srv.join().unwrap();
        up.join().unwrap();
        down.join().unwrap();
        unsafe {
            libc::munmap(base.cast(), LEN);
            libc::close(mfd);
        }
    }
}
