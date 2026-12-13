//! Remote `--stdio` helper transport, dirty-page mirroring, and non-Unix shims for `mtlvk`.
//!
//! Isolates the cross-VM / Windows helper code path from `conn.rs` and `main.rs` so native Linux
//! `mtlvk` keeps minimal hooks and stays easy to rebase against upstream.

use crate::conn::{self, Obj, Res, Sink, State, VramKey};
use crate::proto::*;
use metal2vulkan_runtime::{Buffer, Device};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::io::{Read, Write};
use std::sync::{Arc, Condvar, LazyLock, Mutex};

/// Page granularity and per-frame payload cap for dirty-page sync over the `--stdio` bridge.
pub const SYNC_PAGE: usize = 4096;
const MAX_SYNC_CHUNK: usize = 16 << 20;
const OUTBOX_MAX: usize = 64 << 20;

/// Scans `cur` against `shadow` in `SYNC_PAGE` (4 KiB) chunks, coalescing consecutive dirty chunks
/// into runs of at most `MAX_SYNC_CHUNK` bytes, updating `shadow` in place and invoking
/// `emit(offset, dirty_slice)` for each run.
pub fn diff_dirty_pages(cur: &[u8], shadow: &mut [u8], emit: impl FnMut(usize, &[u8])) {
    diff_dirty_pages_with_max(cur, shadow, MAX_SYNC_CHUNK, emit);
}

fn diff_dirty_pages_with_max(cur: &[u8], shadow: &mut [u8], max_chunk: usize, mut emit: impl FnMut(usize, &[u8])) {
    let len = cur.len().min(shadow.len());
    let max_chunk = max_chunk.max(SYNC_PAGE);
    let mut pos = 0usize;
    while pos < len {
        let end = (pos + SYNC_PAGE).min(len);
        if cur[pos..end] == shadow[pos..end] {
            pos = end;
            continue;
        }
        let run_start = pos;
        pos = end;
        while pos < len && (pos - run_start) < max_chunk {
            let next_end = (pos + SYNC_PAGE).min(len);
            if cur[pos..next_end] == shadow[pos..next_end] {
                break;
            }
            pos = next_end;
        }
        let run_end = pos;
        shadow[run_start..run_end].copy_from_slice(&cur[run_start..run_end]);
        emit(run_start, &shadow[run_start..run_end]);
    }
}

/// Builds a complete wire frame (`[u32 op][u32 size][u64 seq=0][u64 id][u64 off][u64 len][bytes]`)
/// into `out`, reusing its capacity.
pub fn encode_raw_sync_frame(out: &mut Vec<u8>, op: u32, id: u64, off: u64, chunk: &[u8]) {
    let raw_len = chunk.len();
    out.clear();
    out.reserve(16 + 24 + raw_len);
    out.extend_from_slice(&op.to_le_bytes());
    out.extend_from_slice(&((24 + raw_len) as u32).to_le_bytes());
    out.extend_from_slice(&0u64.to_le_bytes());
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&off.to_le_bytes());
    out.extend_from_slice(&(raw_len as u64).to_le_bytes());
    out.extend_from_slice(chunk);
}

/// Extracts buffer and texture IDs referenced by a `CB_COMMIT` payload so `bridge.rs` only scans
/// dirty pages for resources touched by this command buffer. Returns `None` on unknown commands so
/// the caller falls back to scanning all mirrored buffers.
#[cfg(any(unix, test))]
pub fn collect_cb_refs(cb_payload: &[u8]) -> Option<(Vec<u64>, Vec<u64>)> {
    let mut r = Rd::new(cb_payload);
    let (_queue, _cb, count, _pad) = (r.u64(), r.u64(), r.u32(), r.u32());
    if r.short {
        return None;
    }
    let (mut bufs, mut texes) = (Vec::new(), Vec::new());
    let push = |v: &mut Vec<u64>, id: u64| {
        if id != 0 && !v.contains(&id) {
            v.push(id);
        }
    };
    for _ in 0..count {
        let (kind, size) = (r.u32(), r.u32());
        let body = r.bytes(size as usize);
        if r.short {
            return None;
        }
        let mut c = Rd::new(body);
        match kind {
            C_COPY_BB => {
                let (src, _, dst) = (c.u64(), c.u64(), c.u64());
                push(&mut bufs, src);
                push(&mut bufs, dst);
            }
            C_COPY_BT => {
                push(&mut bufs, c.u64());
                c.bytes(48);
                push(&mut texes, c.u64());
            }
            C_COPY_TB => {
                push(&mut texes, c.u64());
                c.bytes(56);
                push(&mut bufs, c.u64());
            }
            C_COPY_TT => {
                push(&mut texes, c.u64());
                c.bytes(56);
                push(&mut texes, c.u64());
            }
            C_FILL | C_CS_BUFFER | C_RE_BUFFER | C_CS_DISPATCH_INDIRECT => push(&mut bufs, c.u64()),
            C_MIPMAPS | C_CS_TEXTURE | C_RE_TEXTURE => push(&mut texes, c.u64()),
            C_RENDER_PASS => {
                const REC: usize = 8 + 6 * 4 + 4 * 8 + 8 + 4 + 4;
                for i in 0..(MAX_COLOR + 2) {
                    let base = i * REC;
                    if base + REC > body.len() {
                        break;
                    }
                    push(&mut texes, u64::from_le_bytes(body[base..base + 8].try_into().unwrap()));
                    push(&mut texes, u64::from_le_bytes(body[base + 64..base + 72].try_into().unwrap()));
                }
            }
            C_CS_USE | C_RE_USE => {
                let (res, _, is_tex) = (c.u64(), c.u32(), c.u32());
                push(if is_tex != 0 { &mut texes } else { &mut bufs }, res);
            }
            C_RE_DRAW_INDEXED => {
                c.bytes(16);
                push(&mut bufs, c.u64());
            }
            C_RE_DRAW_INDIRECT => {
                c.bytes(8);
                push(&mut bufs, c.u64());
            }
            C_RE_DRAW_INDEXED_INDIRECT => {
                c.bytes(8);
                let (xb, _, ib) = (c.u64(), c.u64(), c.u64());
                push(&mut bufs, xb);
                push(&mut bufs, ib);
            }
            C_TOUCH => {
                let n = c.u32();
                c.u32();
                for _ in 0..n {
                    let id = c.u64();
                    push(&mut bufs, id);
                    push(&mut texes, id);
                }
                if c.short {
                    return None;
                }
            }
            C_SIGNAL | C_WAIT | C_CS_BEGIN | C_CS_PIPELINE | C_CS_BYTES | C_CS_SAMPLER | C_CS_TGMEM | C_CS_DISPATCH | C_CS_BARRIER | C_CS_END | C_CS_BUFFER_OFFSET | C_CS_STAGE_IN_REGION
            | C_RE_PIPELINE | C_RE_BYTES | C_RE_SAMPLER | C_RE_BUFFER_OFFSET | C_RE_VIEWPORT | C_RE_SCISSOR | C_RE_CULL | C_RE_WINDING | C_RE_FILL | C_RE_DEPTH_BIAS | C_RE_STENCIL_REF
            | C_RE_BLEND_COLOR | C_RE_DSS | C_RE_DEPTH_CLIP | C_RE_DRAW | C_RE_END | C_RE_VIEWPORTS | C_RE_SCISSORS => {}
            _ => return None,
        }
    }
    Some((bufs, texes))
}

/// Optional `MTLVK_SYNC_STATS=1`: logs `EV_BUF_SYNC` and `BUF_WRITE` synced MB and diff CPU ms every 100 CBs.
static SYNC_STATS_ON: LazyLock<bool> = LazyLock::new(|| std::env::var_os("MTLVK_SYNC_STATS").is_some());
static SYNC_STATS: Mutex<(u32, u64, u64, u64, u32)> = Mutex::new((0, 0, 0, 0, 0));

pub(crate) fn sync_stats_uplink(bytes: u64) {
    if *SYNC_STATS_ON {
        SYNC_STATS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).3 += bytes;
    }
}

fn sync_stats_add(down_bytes: u64, us: u64, skipped: u32) {
    let mut g = SYNC_STATS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    g.0 += 1;
    g.1 += down_bytes;
    g.2 += us;
    g.4 += skipped;
    if g.0 >= 100 {
        eprintln!(
            "mtlvk sync ({} cbs): down {:.1} MB | up {:.1} MB | diff {:.2} ms/cb | skipped_offscreen {}",
            g.0,
            g.1 as f64 / 1048576.0,
            g.3 as f64 / 1048576.0,
            (g.2 as f64 / g.0 as f64) / 1000.0,
            g.4
        );
        *g = (0, 0, 0, 0, 0);
    }
}

/// Non-blocking bounded writer queue for `--stdio` bridge connections (WSL 2 `hvsocket` pipe).
#[derive(Default)]
struct OutboxQ {
    queued: VecDeque<Vec<u8>>,
    bytes: usize,
    closed: bool,
}

pub(crate) struct StreamOutbox {
    q: Mutex<OutboxQ>,
    more: Condvar,
}

impl StreamOutbox {
    fn new() -> Self {
        Self { q: Mutex::new(OutboxQ::default()), more: Condvar::new() }
    }

    pub(crate) fn send(&self, conn: usize, m: Vec<u8>) {
        let mut q = self.q.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if q.closed {
            return;
        }
        q.bytes += m.len();
        q.queued.push_back(m);
        if q.bytes > OUTBOX_MAX {
            eprintln!("{} mtlvk: conn{conn}: client read nothing of {} MB sent: cut off", conn::log_time(), q.bytes >> 20);
            q.closed = true;
            q.queued.clear();
        }
        self.more.notify_one();
    }

    fn close(&self) {
        let mut q = self.q.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        q.closed = true;
        q.queued.clear();
        self.more.notify_one();
    }

    fn write_queued<W: Write>(&self, writer: W, conn: usize) {
        let mut writer = std::io::BufWriter::with_capacity(512 << 10, writer);
        let mut q = self.q.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            while q.queued.is_empty() && !q.closed {
                q = self.more.wait(q).unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            if q.closed {
                return;
            }
            let took: Vec<Vec<u8>> = q.queued.drain(..).collect();
            q.bytes = 0;
            drop(q);
            let t0 = std::time::Instant::now();
            let ok = took.iter().all(|m| writer.write_all(m).is_ok()) && writer.flush().is_ok();
            let waited = t0.elapsed();
            if waited.as_secs_f64() >= 1.0 {
                eprintln!("{} mtlvk: conn{conn}: client took {:.1} s to read its replies ({})", conn::log_time(), waited.as_secs_f64(), if ok { "read" } else { "gone" });
            }
            q = self.q.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !ok {
                q.closed = true;
                q.queued.clear();
            }
        }
    }
}

/// A buffer mirrored across the Unix <-> `--stdio` bridge. `shadow` records the bytes last known to
/// the bridge so only 4 KiB-dirty GPU writes are streamed back via `EV_BUF_SYNC` before `EV_CB_DONE`.
pub(crate) struct RemoteMirror {
    pub(crate) buffer: Buffer,
    shadow: Vec<u8>,
    pub(crate) len: usize,
}

impl RemoteMirror {
    fn sync_stripe(cur: &[u8], shadow: &mut [u8], base_off: usize, id: u64, conn: usize, ob: &StreamOutbox) -> u64 {
        let mut total = 0u64;
        diff_dirty_pages(cur, shadow, |off, chunk| {
            total += chunk.len() as u64;
            let mut frame = Vec::new();
            encode_raw_sync_frame(&mut frame, EV_BUF_SYNC, id, (base_off + off) as u64, chunk);
            ob.send(conn, frame);
        });
        total
    }

    fn sync_gpu_to_remote(&mut self, id: u64, conn: usize, out: &Sink, raw_out: Option<&Arc<StreamOutbox>>) -> u64 {
        let Some(c) = self.buffer.contents() else { return 0 };
        if self.len == 0 {
            return 0;
        }
        // SAFETY: `self.len` bytes within the runtime's own shared buffer.
        let cur = unsafe { std::slice::from_raw_parts(c.as_ptr(), self.len) };
        if let Some(ob) = raw_out {
            let stripes = if self.len >= (2 << 20) {
                std::thread::available_parallelism().map(|p| p.get()).unwrap_or(1).clamp(1, 4)
            } else {
                1
            };
            if stripes <= 1 {
                return Self::sync_stripe(cur, &mut self.shadow, 0, id, conn, ob);
            }
            let stripe_bytes = self.len.div_ceil(SYNC_PAGE).div_ceil(stripes).max(1) * SYNC_PAGE;
            let mut total = 0u64;
            std::thread::scope(|s| {
                let mut handles = Vec::with_capacity(stripes);
                let (mut cur_rest, mut sh_rest, mut base_off) = (cur, self.shadow.as_mut_slice(), 0usize);
                while !cur_rest.is_empty() {
                    let take = stripe_bytes.min(cur_rest.len());
                    let (c_part, c_next) = cur_rest.split_at(take);
                    let (s_part, s_next) = sh_rest.split_at_mut(take);
                    (cur_rest, sh_rest) = (c_next, s_next);
                    let off = base_off;
                    base_off += take;
                    if cur_rest.is_empty() {
                        total += Self::sync_stripe(c_part, s_part, off, id, conn, ob);
                    } else {
                        handles.push(s.spawn(move || Self::sync_stripe(c_part, s_part, off, id, conn, ob)));
                    }
                }
                for h in handles {
                    total += h.join().unwrap_or(0);
                }
            });
            return total;
        }
        let mut total = 0u64;
        diff_dirty_pages(cur, &mut self.shadow, |off, chunk| {
            total += chunk.len() as u64;
            let mut ev = Wr::default();
            ev.u64(id).u64(off as u64).u64(chunk.len() as u64).bytes(chunk);
            out(EV_BUF_SYNC, 0, ev.0);
        });
        total
    }
}

/// Per-connection state owned exclusively by the `--stdio` remote mirror path.
pub(crate) struct RemoteState {
    mirrors: HashMap<u64, Arc<Mutex<RemoteMirror>>>,
    shared: HashMap<(u64, u64, u64, u64), (Arc<Mutex<RemoteMirror>>, usize)>,
    mirror_keys: HashMap<u64, (u64, u64, u64, u64)>,
    raw_out: Option<Arc<StreamOutbox>>,
    pub(crate) tex_buf: HashMap<u64, u64>,
    vram_consumers: HashMap<u64, VramKey>,
    gpu_consumed_vram: RefCell<HashSet<VramKey>>,
    cb_written: RefCell<BTreeSet<u64>>,
    skip_offscreen_sync: bool,
}

impl RemoteState {
    pub(crate) fn new() -> Self {
        Self {
            mirrors: HashMap::new(),
            shared: HashMap::new(),
            mirror_keys: HashMap::new(),
            raw_out: None,
            tex_buf: HashMap::new(),
            vram_consumers: HashMap::new(),
            gpu_consumed_vram: Default::default(),
            cb_written: Default::default(),
            skip_offscreen_sync: std::env::var("MTLVK_SKIP_OFFSCREEN_SYNC").map(|v| v != "0").unwrap_or(true),
        }
    }

    pub(crate) fn mirror_stats(&self) -> (usize, usize) {
        let bytes = self.mirrors.values().map(|m| m.lock().map(|g| g.len).unwrap_or(0)).sum();
        (self.mirrors.len(), bytes)
    }

    pub(crate) fn mirror_len(&self, id: u64) -> Option<usize> {
        self.mirrors.get(&id).and_then(|m| m.lock().ok().map(|g| g.len))
    }

    #[cfg(not(unix))]
    pub(crate) fn contains_mirror(&self, id: u64) -> bool {
        self.mirrors.contains_key(&id)
    }

    pub(crate) fn skip_offscreen(&self) -> bool {
        self.skip_offscreen_sync && self.raw_out.is_some()
    }

    pub(crate) fn is_gpu_consumed(&self, key: &VramKey) -> bool {
        self.gpu_consumed_vram.borrow().contains(key)
    }

    pub(crate) fn register_vram_consumer(&mut self, tex_id: u64, key: VramKey, buf_id: u64) {
        self.vram_consumers.insert(tex_id, key);
        self.tex_buf.insert(tex_id, buf_id);
    }

    pub(crate) fn mark_tex_consumed(&self, tex_id: u64) {
        if let Some(&k) = self.vram_consumers.get(&tex_id) {
            if self.gpu_consumed_vram.borrow_mut().insert(k) && *SYNC_STATS_ON {
                eprintln!("mtlvk sync: offscreen VRAM surface {}x{} marked GPU-consumed (skipping host readback)", k.4, k.5);
            }
        }
    }

    pub(crate) fn mark_buf_written(&self, id: u64) {
        if id != 0 && self.mirrors.contains_key(&id) {
            self.cb_written.borrow_mut().insert(id);
        }
    }

    pub(crate) fn mark_tex_written(&self, tex_id: u64) {
        if let Some(&buf_id) = self.tex_buf.get(&tex_id) {
            self.mark_buf_written(buf_id);
        }
    }

    pub(crate) fn on_buf_write(&self, id: u64, off: usize, data: &[u8]) {
        sync_stats_uplink(data.len() as u64);
        if let Some(rm) = self.mirrors.get(&id) {
            if let Ok(mut g) = rm.lock() {
                let sn = data.len().min(g.len.saturating_sub(off));
                if sn > 0 {
                    g.shadow[off..off + sn].copy_from_slice(&data[..sn]);
                }
            }
        }
    }

    fn release_mirror_key(&mut self, id: u64) {
        if let Some(dk) = self.mirror_keys.remove(&id) {
            if let Some((_, count)) = self.shared.get_mut(&dk) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    self.shared.remove(&dk);
                }
            }
        }
    }

    pub(crate) fn on_tex_view(&mut self, id: u64, parent: u64) {
        if let Some(&buf_id) = self.tex_buf.get(&parent) {
            self.tex_buf.insert(id, buf_id);
        }
        if let Some(&k) = self.vram_consumers.get(&parent) {
            self.vram_consumers.insert(id, k);
        }
    }

    pub(crate) fn clear_cb_written(&self) {
        self.cb_written.borrow_mut().clear();
    }

    pub(crate) fn on_obj_del(&mut self, id: u64) {
        self.mirrors.remove(&id);
        self.release_mirror_key(id);
        self.vram_consumers.remove(&id);
        self.tex_buf.remove(&id);
    }

    pub(crate) fn on_vram_key_gone(&self, key: &VramKey) {
        self.gpu_consumed_vram.borrow_mut().remove(key);
    }

    pub(crate) fn take_cb_sync(&self) -> (Vec<(u64, Arc<Mutex<RemoteMirror>>)>, Option<Arc<StreamOutbox>>) {
        let mirrors = std::mem::take(&mut *self.cb_written.borrow_mut())
            .into_iter()
            .filter_map(|bid| self.mirrors.get(&bid).map(|m| (bid, m.clone())))
            .collect();
        (mirrors, self.raw_out.clone())
    }

    pub(crate) fn flush_cb_sync(mirrors: &[(u64, Arc<Mutex<RemoteMirror>>)], raw_out: Option<&Arc<StreamOutbox>>, out: &Sink, conn_id: usize, skipped_offscreen: u32) {
        let sync_t0 = (*SYNC_STATS_ON && (!mirrors.is_empty() || skipped_offscreen > 0)).then(std::time::Instant::now);
        let mut down_bytes = 0u64;
        for (bid, rm) in mirrors {
            if let Ok(mut g) = rm.lock() {
                down_bytes += g.sync_gpu_to_remote(*bid, conn_id, out, raw_out);
            }
        }
        if let Some(t0) = sync_t0 {
            sync_stats_add(down_bytes, t0.elapsed().as_micros() as u64, skipped_offscreen);
        }
    }
}

impl State {
    /// Handles a bridge-mirrored `BUF_NEW` (`has_fd == false && shared`), deduplicating buffers
    /// sharing the same guest memfd `(dev, ino, off, length)`.
    pub(crate) fn buf_new_remote(&mut self, id: u64, length: u64, off: u64, remote_key: Option<(u64, u64)>) -> Res<bool> {
        let dedup_key = remote_key.filter(|&(d, i)| d != 0 || i != 0).map(|(d, i)| (d, i, off, length));
        if let Some((dev, ino, _, _)) = dedup_key {
            if self.vram_targets {
                self.buf_keys.insert(id, (dev, ino, off));
            }
        }
        self.remote.release_mirror_key(id);
        if let Some(dk) = dedup_key {
            if let Some((existing, count)) = self.remote.shared.get_mut(&dk) {
                *count += 1;
                let existing = existing.clone();
                let b = existing.lock().unwrap_or_else(std::sync::PoisonError::into_inner).buffer.clone();
                self.remote.mirrors.insert(id, existing);
                self.remote.mirror_keys.insert(id, dk);
                self.objs.insert(id, Obj::Buf(b));
                self.record_mirror_kind(id, 0);
                return Ok(false);
            }
        }
        let b = conn::own_buffer(&self.device, length)?;
        if let Some(c) = b.contents() {
            if length > 0 {
                // SAFETY: `length` bytes inside the freshly allocated shared buffer.
                unsafe { std::ptr::write_bytes(c.as_ptr(), 0, length as usize) };
            }
        }
        let rm = Arc::new(Mutex::new(RemoteMirror { buffer: b.clone(), shadow: vec![0u8; length as usize], len: length as usize }));
        if let Some(dk) = dedup_key {
            self.remote.shared.insert(dk, (rm.clone(), 1));
            self.remote.mirror_keys.insert(id, dk);
        }
        self.remote.mirrors.insert(id, rm);
        crate::bufstate::mirrored("stdio bridge");
        self.objs.insert(id, Obj::Buf(b));
        self.record_mirror_kind(id, length);
        Ok(false)
    }
}

/// Clones raw binary stdin/stdout OS handles as `File`s so stdio framing bypasses Rust's `LineWriter`.
fn raw_stdio_files() -> std::io::Result<(std::fs::File, std::fs::File)> {
    #[cfg(unix)]
    {
        use std::os::fd::{AsFd, OwnedFd};
        let inp: OwnedFd = std::io::stdin().as_fd().try_clone_to_owned()?;
        let out: OwnedFd = std::io::stdout().as_fd().try_clone_to_owned()?;
        Ok((std::fs::File::from(inp), std::fs::File::from(out)))
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::{AsHandle, OwnedHandle};
        let inp: OwnedHandle = std::io::stdin().as_handle().try_clone_to_owned()?;
        let out: OwnedHandle = std::io::stdout().as_handle().try_clone_to_owned()?;
        Ok((std::fs::File::from(inp), std::fs::File::from(out)))
    }
}

/// Serves a single VKMTL bridge session over raw binary stdin/stdout (WSL 2 interop `hvsocket` pipe).
pub fn serve_stdio(device: Device, gpu_info: Arc<(String, String)>) {
    let (inp, out_file) = match raw_stdio_files() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{} mtlvk: stdio handles: {e}", conn::log_time());
            return;
        }
    };
    let mut reader = std::io::BufReader::with_capacity(256 << 10, inp);
    let outbox = Arc::new(StreamOutbox::new());
    let ob = outbox.clone();
    let writer_thread = match std::thread::Builder::new().name("conn0-out".into()).spawn(move || ob.write_queued(out_file, 0)) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("{} mtlvk: conn0 (stdio): no writer thread: {e}", conn::log_time());
            return;
        }
    };
    let ob = outbox.clone();
    let out: Sink = Arc::new(move |op, seq, payload: Vec<u8>| {
        let mut m = Vec::with_capacity(16 + payload.len());
        m.extend_from_slice(&op.to_le_bytes());
        m.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        m.extend_from_slice(&seq.to_le_bytes());
        m.extend_from_slice(&payload);
        ob.send(0, m);
    });
    struct CloseOutbox(Arc<StreamOutbox>, Option<std::thread::JoinHandle<()>>);
    impl Drop for CloseOutbox {
        fn drop(&mut self) {
            self.0.close();
            if let Some(h) = self.1.take() {
                let _ = h.join();
            }
        }
    }
    let state_outbox = outbox.clone();
    let _close = CloseOutbox(outbox, Some(writer_thread));
    let mut state: Option<State> = None;
    let mut payload = Vec::new();
    let closed = |why: String, state: Option<State>| {
        if let Some(state) = state {
            let in_flight = crate::hang::in_flight(0);
            drop(state);
            crate::hang::closed(0);
            crate::bufstate::indices(true);
            eprintln!("{} mtlvk: conn0: closed ({why}; stdio; {in_flight} command buffer(s) in flight); {}", conn::log_time(), conn::index_use());
        }
    };
    loop {
        let mut hdr = [0u8; 16];
        if let Err(e) = reader.read_exact(&mut hdr) {
            closed(e.to_string(), state);
            return;
        }
        let op = u32::from_le_bytes(hdr[0..4].try_into().unwrap());
        let size = u32::from_le_bytes(hdr[4..8].try_into().unwrap()) as usize;
        let seq = u64::from_le_bytes(hdr[8..16].try_into().unwrap());
        payload.resize(size, 0);
        if size > 0 && reader.read_exact(&mut payload).is_err() {
            closed("truncated message".into(), state);
            return;
        }
        if op == LIST_GPUS {
            if seq != 0 {
                let mut w = Wr::default();
                w.text(&gpu_info.0).text(&gpu_info.1);
                out(op | REPLY, seq, w.0);
            }
            continue;
        }
        let st = match state.as_mut() {
            Some(s) => s,
            None => {
                let mut s = match State::new(device.clone(), out.clone()) {
                    Ok(s) => s,
                    Err(e) => {
                        eprintln!("{} mtlvk: conn0 (stdio): {e}", conn::log_time());
                        return;
                    }
                };
                s.conn = 0;
                s.peer = "stdio".into();
                s.remote.raw_out = Some(state_outbox.clone());
                crate::hang::connected(0, "stdio");
                crate::bufstate::indices(true);
                eprintln!("{} mtlvk: conn0: connected (stdio); {}", conn::log_time(), conn::index_use());
                state.insert(s)
            }
        };
        if st.log {
            eprintln!("mtlvk: conn0: remote op {op} size {size} seq {seq}");
        }
        if let Some(reply) = st.handle(op, &payload, None) {
            if seq != 0 {
                out(op | REPLY, seq, reply);
            }
        }
    }
}

/// UTC wall-clock timestamp for non-Unix hosts (`localtime_r` is Unix-only).
#[cfg(not(unix))]
pub fn log_time() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let secs = now.as_secs();
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe as i64 + era * 400 + i64::from(m <= 2);
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}Z", y, m, d, rem / 3600, (rem % 3600) / 60, rem % 60, now.subsec_millis())
}

/// Compact non-Unix selftest exercising `RemoteMirror`, `EV_BUF_SYNC`, VRAM clear + stride copy-back,
/// `TEX_REPLACE`/`TEX_GETBYTES`, and shared sampler deduplication.
#[cfg(not(unix))]
pub fn selftest(device: &Device) -> Res<()> {
    let (tx, rx) = std::sync::mpsc::channel::<(u32, Vec<u8>)>();
    let tx = Mutex::new(tx);
    let mut s = State::new(device.clone(), Arc::new(move |op, _, p| { let _ = tx.lock().unwrap().send((op, p)); }))?;
    let drain = |bid: u64, dst: &mut [u8]| -> Res<()> {
        loop {
            let (op, p) = rx.recv_timeout(std::time::Duration::from_secs(30)).map_err(|e| format!("completion: {e}"))?;
            let mut r = Rd::new(&p);
            if op == EV_BUF_SYNC {
                let (id, off, len) = (r.u64(), r.u64() as usize, r.u64() as usize);
                let data = r.bytes(len);
                if id == bid && off + len <= dst.len() {
                    dst[off..off + len].copy_from_slice(data);
                }
                continue;
            }
            let (_, status) = (r.u64(), r.u32());
            return if op == EV_CB_DONE && status == 4 { Ok(()) } else { Err(format!("cb failed: op {op} status {status}")) };
        }
    };
    let make_clear = |tex: u64, w: u64, h: u64, rgba: [f64; 4]| -> Vec<u8> {
        let mut p = Wr::default();
        for i in 0..MAX_COLOR {
            p.u64(if i == 0 { tex } else { 0 }).u32(0).u32(0).u32(0).u32(2).u32(1).u32(0);
            p.f64(rgba[0]).f64(rgba[1]).f64(rgba[2]).f64(rgba[3]).u64(0).u32(0).u32(0);
        }
        for _ in 0..2 {
            p.u64(0).u32(0).u32(0).u32(0).u32(0).u32(0).u32(0).f64(0.0).f64(0.0).f64(0.0).f64(0.0).u64(0).u32(0).u32(0);
        }
        p.u64(w).u64(h).u64(0).u64(1);
        p.0
    };

    // 1. RemoteMirror buffer + render clear + TB/BB copy + EV_BUF_SYNC + event
    const LEN: usize = 64 * 64 * 4;
    let mut app = vec![0u8; 2 * LEN];
    for (i, b) in app[..LEN].iter_mut().enumerate() {
        *b = (i % 251) as u8;
    }
    let mut w = Wr::default();
    w.u64(1).u64((2 * LEN) as u64).u64(0).u64(0).u32(0).u32(1).u64(1).u64(1);
    if Rd::new(&s.handle(BUF_NEW, &w.0, None).unwrap()).u32() != 0 || !s.remote.contains_mirror(1) {
        return Err("BUF_NEW remote mirror failed".into());
    }
    let mut w = Wr::default();
    w.u64(1).u64(0).u64(LEN as u64).bytes(&app[..LEN]);
    s.handle(BUF_WRITE, &w.0, None);
    let mut w = Wr::default();
    w.u64(2).u32(2).u32(70).u64(64).u64(64).u64(1).u32(1).u32(1).u64(1).u64(0x20).u64(0x5).u32(0x05040302).u32(1);
    if s.handle(TEX_NEW, &w.0, None).unwrap()[0] != 0 {
        return Err("TEX_NEW failed".into());
    }
    let mut w = Wr::default(); w.u64(3); s.handle(QUEUE_NEW, &w.0, None);
    let mut w = Wr::default(); w.u64(4).u32(1).u32(0); s.handle(EVENT_NEW, &w.0, None);

    let pass = make_clear(2, 64, 64, [0.25, 0.5, 0.75, 1.0]);
    let mut tb = Wr::default();
    tb.u64(2).u32(0).u32(0).u64(0).u64(0).u64(0).u64(64).u64(64).u64(1).u64(1).u64(LEN as u64).u64(256).u64(LEN as u64).u64(0);
    let mut bb = Wr::default(); bb.u64(1).u64(0).u64(1).u64((LEN - 16) as u64).u64(16);
    let mut sg = Wr::default(); sg.u64(4).u64(7);
    let mut cmds = Wr::default();
    cmds.u32(C_RENDER_PASS).u32(pass.len() as u32).bytes(&pass);
    cmds.u32(C_COPY_TB).u32(tb.0.len() as u32).bytes(&tb.0);
    cmds.u32(C_COPY_BB).u32(bb.0.len() as u32).bytes(&bb.0);
    cmds.u32(C_SIGNAL).u32(sg.0.len() as u32).bytes(&sg.0);
    let mut w = Wr::default(); w.u64(3).u64(10).u32(4).u32(0).bytes(&cmds.0);
    s.handle(CB_COMMIT, &w.0, None);
    drain(1, &mut app)?;
    if app[LEN..LEN + 4].iter().zip([64u8, 128, 191, 255]).any(|(&g, want)| g.abs_diff(want) > 1) || app[LEN - 16..LEN] != app[0..16] {
        return Err("EV_BUF_SYNC pixel or copy mismatch".into());
    }
    let mut w = Wr::default(); w.u64(4);
    if u64::from_le_bytes(s.handle(EVENT_GET, &w.0, None).unwrap()[..8].try_into().unwrap()) != 7 {
        return Err("event mismatch".into());
    }

    // 2. 1206x900 padded IOSurface VRAM proxy copy-back stride check
    const W: u64 = 1206;
    const H: u64 = 900;
    const BPR: u64 = 4864;
    let bytes = (BPR * H) as usize;
    let mut surf = vec![0xCDu8; bytes];
    let mut w = Wr::default(); w.u64(0x101).u64(bytes as u64).u64(0).u64(0).u32(0).u32(1).u64(7).u64(42);
    if Rd::new(&s.handle(BUF_NEW, &w.0, None).unwrap()).u32() != 0 { return Err("stride BUF_NEW".into()); }
    let mut w = Wr::default(); w.u64(0x101).u64(0).u64(bytes as u64).bytes(&surf);
    s.handle(BUF_WRITE, &w.0, None);
    let mut w = Wr::default();
    w.u64(0x102).u64(0x101).u32(2).u32(80).u64(W).u64(H).u64(1).u32(1).u32(1).u64(1).u64(0).u64(0x5).u32(0x05040302).u32(1).u64(0).u64(BPR).u32(1).u32(0);
    if s.handle(TEX_NEW_BUF, &w.0, None).unwrap()[0] != 0 { return Err("stride TEX_NEW_BUF".into()); }
    let pass = make_clear(0x102, W, H, [1.0, 0.0, 0.0, 1.0]);
    let mut cmds = Wr::default(); cmds.u32(C_RENDER_PASS).u32(pass.len() as u32).bytes(&pass);
    let mut w = Wr::default(); w.u64(3).u64(0x11).u32(1).u32(0).bytes(&cmds.0);
    s.handle(CB_COMMIT, &w.0, None);
    drain(0x101, &mut surf)?;
    for y in 0..H as usize {
        let row = y * BPR as usize;
        if surf[row] > 1 || surf[row + 1] > 1 || surf[row + 2] < 254 || surf[row + 3] < 254 {
            return Err("stride texel mismatch".into());
        }
        if surf[row + (W * 4) as usize..row + BPR as usize].iter().any(|&b| b != 0xCD) {
            return Err("stride pad clobbered".into());
        }
    }
    conn::selftest_shared_samplers(device, &mut s)
}

/// Compact non-Unix compute selftest (`vadd`, `fconst`, `via_ptr`).
#[cfg(not(unix))]
pub fn selftest_compute(device: &Device, metallib: &[u8]) -> Res<()> {
    let (tx, rx) = std::sync::mpsc::channel::<(u32, Vec<u8>)>();
    let tx = Mutex::new(tx);
    let mut s = State::new(device.clone(), Arc::new(move |op, _, p| { let _ = tx.lock().unwrap().send((op, p)); }))?;
    let mut w = Wr::default(); w.u64(100).u64(metallib.len() as u64).bytes(metallib);
    if s.handle(LIB_NEW, &w.0, None).unwrap()[0..4] != [0; 4] { return Err("LIB_NEW failed".into()); }
    let mk_pipe = |s: &mut State, id: u64, name: &str| -> Res<()> {
        let mut w = Wr::default(); w.u64(id).u64(100).u32(name.len() as u32).u32(0).bytes(name.as_bytes());
        if s.handle(FUNC_NEW, &w.0, None).unwrap()[0..4] != [0; 4] { return Err(format!("FUNC_NEW {name}")); }
        let mut w = Wr::default(); w.u64(id + 1).u64(id).u32(0).u32(0);
        if Rd::new(&s.handle(CPS_NEW, &w.0, None).unwrap()).u32() != 0 { return Err(format!("CPS_NEW {name}")); }
        Ok(())
    };
    mk_pipe(&mut s, 200, "vadd")?;
    mk_pipe(&mut s, 230, "via_ptr")?;

    const N: usize = 1024;
    let mk_buf = |s: &mut State, id: u64, vals: &[f32]| -> Res<()> {
        let bytes: Vec<u8> = vals.iter().flat_map(|f| f.to_le_bytes()).collect();
        let mut w = Wr::default(); w.u64(id).u64(bytes.len() as u64).u64(0).u64(0).u32(0).u32(0);
        if s.handle(BUF_NEW, &w.0, None).unwrap()[0..4] != [0; 4] { return Err("BUF_NEW".into()); }
        let mut w = Wr::default(); w.u64(id).u64(0).u64(bytes.len() as u64).bytes(&bytes);
        s.handle(BUF_WRITE, &w.0, None);
        Ok(())
    };
    let a: Vec<f32> = (0..N).map(|i| i as f32).collect();
    let b: Vec<f32> = (0..N).map(|i| 2.0 * i as f32).collect();
    let neg = vec![-1.0f32; N];
    mk_buf(&mut s, 301, &a)?;
    mk_buf(&mut s, 302, &b)?;
    mk_buf(&mut s, 303, &neg)?;
    mk_buf(&mut s, 306, &neg)?;
    let mut w = Wr::default(); w.u64(400); s.handle(QUEUE_NEW, &w.0, None);

    let mut cmds = Wr::default();
    let mut n = 0u32;
    let mut cmd = |k: u32, body: &Wr| { cmds.u32(k).u32(body.0.len() as u32).bytes(&body.0); n += 1; };
    let mut x = Wr::default(); x.u32(0).u32(0); cmd(C_CS_BEGIN, &x);
    let mut x = Wr::default(); x.u64(201); cmd(C_CS_PIPELINE, &x);
    for (i, id) in [301u64, 302, 303].iter().enumerate() {
        let mut x = Wr::default(); x.u64(*id).u64(0).u32(i as u32).u32(0); cmd(C_CS_BUFFER, &x);
    }
    let mut x = Wr::default(); x.u32(0).u32(0).u64(N as u64).u64(1).u64(1).u64(64).u64(1).u64(1); cmd(C_CS_DISPATCH, &x);
    let mut x = Wr::default(); x.u64(231); cmd(C_CS_PIPELINE, &x);
    let mut ptrs = Wr::default(); ptrs.u64(s.buf_gpu_address(301)?).u64(s.buf_gpu_address(306)?).u32(N as u32).u32(0);
    let mut x = Wr::default(); x.u32(0).u32(ptrs.0.len() as u32).bytes(&ptrs.0); cmd(C_CS_BYTES, &x);
    for (id, usage) in [(301u64, 1u32), (306, 2)] {
        let mut x = Wr::default(); x.u64(id).u32(usage).u32(0); cmd(C_CS_USE, &x);
    }
    let mut x = Wr::default(); x.u32(0).u32(0).u64(N as u64).u64(1).u64(1).u64(64).u64(1).u64(1); cmd(C_CS_DISPATCH, &x);
    cmd(C_CS_END, &Wr::default());
    let mut w = Wr::default(); w.u64(400).u64(500).u32(n).u32(0).bytes(&cmds.0);
    s.handle(CB_COMMIT, &w.0, None);
    let (_, p) = rx.recv_timeout(std::time::Duration::from_secs(20)).map_err(|e| format!("completion: {e}"))?;
    if Rd::new(&p[8..]).u32() != 4 { return Err("compute cb failed".into()); }

    let read_f32 = |s: &mut State, id: u64| -> Res<Vec<f32>> {
        let mut w = Wr::default(); w.u64(id).u64(0).u64((N * 4) as u64);
        let rep = s.handle(BUF_READ, &w.0, None).unwrap();
        if rep[0..4] != [0; 4] { return Err("BUF_READ".into()); }
        Ok(rep[8..].chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect())
    };
    let c = read_f32(&mut s, 303)?;
    let e = read_f32(&mut s, 306)?;
    if (0..N).any(|i| c[i] != a[i] + b[i] || e[i] != a[i] * 2.0 + 1.0) {
        return Err("compute results mismatch".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_dirty_pages_coalesces_splits_and_updates_shadow() {
        let mut emitted = Vec::new();
        diff_dirty_pages(&[], &mut [], |o, d| emitted.push((o, d.len())));
        assert!(emitted.is_empty());

        let mut cur = vec![0u8; SYNC_PAGE * 5 + 123];
        let mut shadow = cur.clone();
        diff_dirty_pages(&cur, &mut shadow, |o, d| emitted.push((o, d.len())));
        assert!(emitted.is_empty());

        cur[17] = 0xAA;
        cur[SYNC_PAGE + 5] = 0xBB;
        cur[SYNC_PAGE * 2 + 4095] = 0xCC;
        cur[SYNC_PAGE * 5 + 100] = 0xDD;

        let mut chunks: Vec<(usize, Vec<u8>)> = Vec::new();
        diff_dirty_pages_with_max(&cur, &mut shadow, SYNC_PAGE * 2, |o, d| chunks.push((o, d.to_vec())));
        assert_eq!(chunks.iter().map(|(o, d)| (*o, d.len())).collect::<Vec<_>>(), vec![(0, SYNC_PAGE * 2), (SYNC_PAGE * 2, SYNC_PAGE), (SYNC_PAGE * 5, 123)]);
        assert_eq!(shadow, cur);

        let mut again = 0usize;
        diff_dirty_pages(&cur, &mut shadow, |_, _| again += 1);
        assert_eq!(again, 0);
    }

    #[test]
    fn collect_cb_refs_finds_buffers_textures_and_touch() {
        let mut cmds = Wr::default();
        let mut bb = Wr::default(); bb.u64(10).u64(0).u64(20).u64(0).u64(64);
        cmds.u32(C_COPY_BB).u32(bb.0.len() as u32).bytes(&bb.0);
        let mut rt = Wr::default(); rt.u64(30).u32(1).u32(0);
        cmds.u32(C_RE_TEXTURE).u32(rt.0.len() as u32).bytes(&rt.0);
        let mut cu = Wr::default(); cu.u64(40).u32(2).u32(0);
        cmds.u32(C_CS_USE).u32(cu.0.len() as u32).bytes(&cu.0);
        let mut di = Wr::default(); di.u32(3).u32(6).u32(0).u32(1).u64(50).u64(0).i32(0).u32(0);
        cmds.u32(C_RE_DRAW_INDEXED).u32(di.0.len() as u32).bytes(&di.0);
        let mut touch = Wr::default(); touch.u32(2).u32(0).u64(60).u64(70);
        cmds.u32(C_TOUCH).u32(touch.0.len() as u32).bytes(&touch.0);

        let mut cb = Wr::default(); cb.u64(1).u64(2).u32(5).u32(0).bytes(&cmds.0);
        let (bufs, texes) = collect_cb_refs(&cb.0).unwrap();
        assert_eq!(bufs, vec![10, 20, 40, 50, 60, 70]);
        assert_eq!(texes, vec![30, 60, 70]);

        let mut bad = Wr::default(); bad.u64(1).u64(2).u32(1).u32(0).u32(9999).u32(0);
        assert!(collect_cb_refs(&bad.0).is_none());
    }

    #[test]
    fn encode_raw_sync_frame_encodes_header_and_payload() {
        let mut frame = Vec::new();
        let data = vec![0x5Au8; 4096];
        encode_raw_sync_frame(&mut frame, EV_BUF_SYNC, 7, 4096, &data);
        assert_eq!(frame.len(), 16 + 24 + 4096);
        assert_eq!(u32::from_le_bytes(frame[0..4].try_into().unwrap()), EV_BUF_SYNC);
        assert_eq!(u64::from_le_bytes(frame[16..24].try_into().unwrap()), 7);
        assert_eq!(&frame[40..], &data[..]);
    }

    #[cfg(unix)]
    #[test]
    fn stream_outbox_never_blocks_and_keeps_order() {
        let (mut client, server) = std::os::unix::net::UnixStream::pair().unwrap();
        let ob = Arc::new(StreamOutbox::new());
        let o = ob.clone();
        let writer = std::thread::spawn(move || o.write_queued(server, 0));
        for i in 0..500u32 {
            let mut m = vec![(i % 251) as u8; 4096];
            m[..4].copy_from_slice(&i.to_le_bytes());
            ob.send(0, m);
        }
        let mut m = vec![0u8; 4096];
        for i in 0..500u32 {
            client.read_exact(&mut m).unwrap();
            assert_eq!(u32::from_le_bytes(m[..4].try_into().unwrap()), i);
        }
        ob.close();
        writer.join().unwrap();
    }
}
