//! Making a folder the same as another in place, writing only what differs (`mirror`): the pool's reset of a member
//! from its template where the file system has no reflinks (ext4: GitHub's runners' /mnt, WSL's disk), on which a
//! copy of a whole phone is a full copy of its gigabytes while a member differs from its template in what one lease
//! changed.
//!
//! What counts as the same is rsync's quick check: the type; a regular file's size and modification time (to the
//! nanosecond); a link's target. Then the mode and the extended attributes are made the same too: the guest and Darling
//! keep metadata in `user.*` attributes (container identities, backup exclusions, logd's), which a lease can change
//! without touching the data. A file that differs is copied whole and given the source's mode, attributes and times; a
//! folder gets its mode, attributes and times after its contents. Hard links within the source stay links. What the
//! destination has beyond the source goes. Sockets, pipes and device nodes are not made (a copy of a device needs
//! none: a socket left in one is run state). Files are the caller's own (no ownership is copied).
use std::collections::{BTreeMap, HashMap};
use std::ffi::{CString, OsString};
use std::fs::Metadata;
use std::io::{Error, ErrorKind, Result};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// What a `mirror` did
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Stats {
    /// regular files written (new, or changed in the destination)
    pub files: u64,
    /// their bytes
    pub bytes: u64,
    /// entries of the destination removed (a folder with what was in it counts once)
    pub removed: u64,
    /// folders, links and hard links made, and entries whose mode, attributes or times only were set
    pub other: u64,
    /// entries of the source looked at
    pub seen: u64,
}

/// Makes the folder `dst` (made if missing) the same tree as `src` (module doc). `skip`: paths below both (relative)
/// that are left as they are in `dst`, neither copied nor removed.
pub fn mirror(src: &Path, dst: &Path, skip: &[&Path]) -> Result<Stats> {
    let sm = src.symlink_metadata().map_err(|e| at(src, e))?;
    if !sm.is_dir() {
        return Err(Error::new(ErrorKind::InvalidInput, format!("{}: not a folder", src.display())));
    }
    match dst.symlink_metadata() {
        Ok(d) if d.is_dir() => {}
        Ok(_) => {
            remove(dst)?;
            std::fs::create_dir(dst).map_err(|e| at(dst, e))?;
        }
        Err(_) => std::fs::create_dir(dst).map_err(|e| at(dst, e))?,
    }
    let mut m = Mirror { skip, links: HashMap::new(), st: Stats::default() };
    m.dir(src, dst, Path::new(""), &sm)?;
    Ok(m.st)
}

struct Mirror<'a> {
    skip: &'a [&'a Path],
    /// a hard-linked source file (device, inode) -> where it was put first
    links: HashMap<(u64, u64), PathBuf>,
    st: Stats,
}

fn at(p: &Path, e: Error) -> Error {
    Error::new(e.kind(), format!("{}: {e}", p.display()))
}

/// Removes a file, a link or a folder with all in it (one left read-only too: instance::remove_own_tree)
fn remove(p: &Path) -> Result<()> {
    let r = match p.symlink_metadata() {
        Ok(m) if m.is_dir() => crate::instance::remove_own_tree(p),
        Ok(_) => std::fs::remove_file(p),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    };
    r.map_err(|e| at(p, e))
}

fn set_mode(p: &Path, mode: u32) -> Result<()> {
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode & 0o7777)).map_err(|e| at(p, e))
}

fn cpath(p: &Path) -> Result<CString> {
    CString::new(p.as_os_str().as_bytes()).map_err(|_| Error::new(ErrorKind::InvalidInput, format!("{}: a NUL in the path", p.display())))
}

/// Not supported here (a file system without user attributes) reads as none
fn unsupported(e: &Error) -> bool {
    matches!(e.raw_os_error(), Some(libc::ENOTSUP) | Some(libc::ENODATA))
}

/// The extended attributes of `p` (not following a link), by name
fn xattrs(p: &Path) -> Result<BTreeMap<Vec<u8>, Vec<u8>>> {
    let c = cpath(p)?;
    let mut out = BTreeMap::new();
    let names = loop {
        // SAFETY: a NUL-terminated path; a null buffer asks for the size
        let n = unsafe { libc::llistxattr(c.as_ptr(), std::ptr::null_mut(), 0) };
        if n < 0 {
            let e = Error::last_os_error();
            return if unsupported(&e) { Ok(out) } else { Err(at(p, e)) };
        }
        if n == 0 {
            return Ok(out);
        }
        let mut buf = vec![0u8; n as usize];
        // SAFETY: buf has the room asked for; ERANGE (it grew meanwhile) asks again
        let got = unsafe { libc::llistxattr(c.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
        if got >= 0 {
            buf.truncate(got as usize);
            break buf;
        }
        let e = Error::last_os_error();
        if e.raw_os_error() != Some(libc::ERANGE) {
            return Err(at(p, e));
        }
    };
    for name in names.split(|b| *b == 0).filter(|n| !n.is_empty()) {
        let cn = CString::new(name).map_err(|_| Error::new(ErrorKind::InvalidData, "attribute name"))?;
        let value = loop {
            // SAFETY: as above
            let n = unsafe { libc::lgetxattr(c.as_ptr(), cn.as_ptr(), std::ptr::null_mut(), 0) };
            if n < 0 {
                let e = Error::last_os_error();
                if unsupported(&e) {
                    break None;
                }
                return Err(at(p, e));
            }
            let mut v = vec![0u8; n as usize];
            // SAFETY: v has the room asked for
            let got = unsafe { libc::lgetxattr(c.as_ptr(), cn.as_ptr(), v.as_mut_ptr().cast(), v.len()) };
            if got >= 0 {
                v.truncate(got as usize);
                break Some(v);
            }
            let e = Error::last_os_error();
            if e.raw_os_error() != Some(libc::ERANGE) {
                return Err(at(p, e));
            }
        };
        if let Some(v) = value {
            out.insert(name.to_vec(), v);
        }
    }
    Ok(out)
}

/// Gives `dst`, which has the attributes `have`, the attributes `want` (and no others)
fn set_xattrs(dst: &Path, have: &BTreeMap<Vec<u8>, Vec<u8>>, want: &BTreeMap<Vec<u8>, Vec<u8>>) -> Result<()> {
    let c = cpath(dst)?;
    for name in have.keys().filter(|k| !want.contains_key(*k)) {
        let cn = CString::new(name.as_slice()).map_err(|_| Error::new(ErrorKind::InvalidData, "attribute name"))?;
        // SAFETY: NUL-terminated path and name
        if unsafe { libc::lremovexattr(c.as_ptr(), cn.as_ptr()) } != 0 {
            return Err(at(dst, Error::last_os_error()));
        }
    }
    for (name, v) in want.iter().filter(|(k, v)| have.get(*k) != Some(v)) {
        let cn = CString::new(name.as_slice()).map_err(|_| Error::new(ErrorKind::InvalidData, "attribute name"))?;
        // SAFETY: NUL-terminated path and name, `v` is valid for its length
        if unsafe { libc::lsetxattr(c.as_ptr(), cn.as_ptr(), v.as_ptr().cast(), v.len(), 0) } != 0 {
            return Err(at(dst, Error::last_os_error()));
        }
    }
    Ok(())
}

/// Gives `dst` the access and modification times of `m` (not following a link)
fn set_times(dst: &Path, m: &Metadata) -> Result<()> {
    let c = cpath(dst)?;
    let ts = [libc::timespec { tv_sec: m.atime(), tv_nsec: m.atime_nsec() }, libc::timespec { tv_sec: m.mtime(), tv_nsec: m.mtime_nsec() }];
    // SAFETY: a NUL-terminated path and two timespecs
    if unsafe { libc::utimensat(libc::AT_FDCWD, c.as_ptr(), ts.as_ptr(), libc::AT_SYMLINK_NOFOLLOW) } != 0 {
        return Err(at(dst, Error::last_os_error()));
    }
    Ok(())
}

fn same_mtime(a: &Metadata, b: &Metadata) -> bool {
    a.mtime() == b.mtime() && a.mtime_nsec() == b.mtime_nsec()
}

impl Mirror<'_> {
    fn skipped(&self, rel: &Path) -> bool {
        self.skip.contains(&rel)
    }

    fn dir(&mut self, src: &Path, dst: &Path, rel: &Path, sm: &Metadata) -> Result<()> {
        // writable while its contents change (its own mode is set after them)
        let dm = dst.symlink_metadata().map_err(|e| at(dst, e))?;
        if dm.mode() & 0o700 != 0o700 {
            set_mode(dst, dm.mode() | 0o700)?;
        }
        let mut want: BTreeMap<OsString, Metadata> = BTreeMap::new();
        for e in std::fs::read_dir(src).map_err(|e| at(src, e))? {
            let e = e.map_err(|e| at(src, e))?;
            want.insert(e.file_name(), e.path().symlink_metadata().map_err(|x| at(&e.path(), x))?);
        }
        for e in std::fs::read_dir(dst).map_err(|e| at(dst, e))? {
            let e = e.map_err(|e| at(dst, e))?;
            if !want.contains_key(&e.file_name()) && !self.skipped(&rel.join(e.file_name())) {
                remove(&e.path())?;
                self.st.removed += 1;
            }
        }
        for (name, m) in &want {
            let r = rel.join(name);
            if !self.skipped(&r) {
                self.entry(&src.join(name), &dst.join(name), &r, m)?;
            }
        }
        self.meta(src, dst, sm, true)
    }

    fn entry(&mut self, src: &Path, dst: &Path, rel: &Path, m: &Metadata) -> Result<()> {
        self.st.seen += 1;
        let ft = m.file_type();
        let have = dst.symlink_metadata().ok();
        if ft.is_dir() {
            if !have.as_ref().is_some_and(Metadata::is_dir) {
                if have.is_some() {
                    remove(dst)?;
                }
                std::fs::create_dir(dst).map_err(|e| at(dst, e))?;
                self.st.other += 1;
            }
            return self.dir(src, dst, rel, m);
        }
        if ft.is_symlink() {
            let target = std::fs::read_link(src).map_err(|e| at(src, e))?;
            let same = have.as_ref().is_some_and(|h| h.file_type().is_symlink()) && std::fs::read_link(dst).ok().as_ref() == Some(&target);
            if !same {
                if have.is_some() {
                    remove(dst)?;
                }
                std::os::unix::fs::symlink(&target, dst).map_err(|e| at(dst, e))?;
                set_times(dst, m)?;
                self.st.other += 1;
            }
            return Ok(());
        }
        if !ft.is_file() {
            // a socket, pipe or device node: not made; the destination's of another type goes
            if have.as_ref().is_some_and(|h| h.file_type() != ft) {
                remove(dst)?;
                self.st.removed += 1;
            }
            return Ok(());
        }
        if m.nlink() > 1 {
            let key = (m.dev(), m.ino());
            if let Some(first) = self.links.get(&key) {
                let linked = have.as_ref().zip(first.symlink_metadata().ok()).is_some_and(|(h, f)| h.dev() == f.dev() && h.ino() == f.ino());
                if !linked {
                    if have.is_some() {
                        remove(dst)?;
                    }
                    std::fs::hard_link(first, dst).map_err(|e| at(dst, e))?;
                    self.st.other += 1;
                }
                return Ok(());
            }
            self.links.insert(key, dst.to_path_buf());
        }
        if have.as_ref().is_some_and(|h| h.is_file() && h.len() == m.len() && same_mtime(h, m)) {
            return self.meta(src, dst, m, false);
        }
        // (also undoes a hard link the old copy had to another of its files)
        if have.is_some() {
            remove(dst)?;
        }
        std::fs::copy(src, dst).map_err(|e| at(dst, e))?;
        self.st.files += 1;
        self.st.bytes += m.len();
        self.meta(src, dst, m, true)
    }

    /// Attributes, mode and times of `dst` made `src`'s (whose metadata is `m`); `written`: its data was just written
    /// (counted already), else a change here counts as one
    fn meta(&mut self, src: &Path, dst: &Path, m: &Metadata, written: bool) -> Result<()> {
        let d = dst.symlink_metadata().map_err(|e| at(dst, e))?;
        let (want, have) = (xattrs(src)?, xattrs(dst)?);
        let mut changed = false;
        if want != have {
            // user attributes need the file writable by its owner (a read-only one gets its own mode right after)
            if d.mode() & 0o200 == 0 {
                set_mode(dst, d.mode() | 0o200)?;
            }
            set_xattrs(dst, &have, &want)?;
            changed = true;
        }
        if changed || d.mode() & 0o7777 != m.mode() & 0o7777 {
            set_mode(dst, m.mode())?;
            changed = true;
        }
        if written || !same_mtime(&d, m) {
            set_times(dst, m)?;
            changed = true;
        }
        if changed && !written {
            self.st.other += 1;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("x86sim-mirror-{tag}-{}", std::process::id()));
        let _ = crate::instance::remove_own_tree(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn setx(p: &Path, k: &str, v: &str) -> bool {
        let (c, n) = (cpath(p).unwrap(), CString::new(k).unwrap());
        // SAFETY: test paths and names, valid buffers
        unsafe { libc::lsetxattr(c.as_ptr(), n.as_ptr(), v.as_ptr().cast(), v.len(), 0) == 0 }
    }

    /// Everything that must match, entry by entry: type, content, link target, mode, mtime, attributes; hard links as
    /// (first path of the group)
    fn listing(root: &Path) -> Vec<String> {
        let mut out = vec![];
        let mut groups: HashMap<(u64, u64), String> = HashMap::new();
        fn walk(root: &Path, d: &Path, out: &mut Vec<String>, groups: &mut HashMap<(u64, u64), String>) {
            let mut es: Vec<_> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path()).collect();
            es.sort();
            for p in es {
                let m = p.symlink_metadata().unwrap();
                let rel = p.strip_prefix(root).unwrap().display().to_string();
                let x = xattrs(&p).unwrap();
                let what = if m.is_dir() {
                    "dir".to_string()
                } else if m.file_type().is_symlink() {
                    format!("link {}", std::fs::read_link(&p).unwrap().display())
                } else {
                    let g = if m.nlink() > 1 { groups.entry((m.dev(), m.ino())).or_insert(rel.clone()).clone() } else { String::new() };
                    format!("file {:?} {g}", std::fs::read(&p).unwrap())
                };
                let mtime = if m.file_type().is_symlink() { 0 } else { m.mtime() * 1_000_000_000 + m.mtime_nsec() };
                out.push(format!("{rel}: {what} mode {:o} mtime {mtime} xattrs {x:?}", m.mode() & 0o7777));
                if m.is_dir() {
                    walk(root, &p, out, groups);
                }
            }
        }
        walk(root, root, &mut out, &mut groups);
        out
    }

    #[test]
    fn makes_the_tree_the_same_writing_only_what_differs() {
        let t = tmp("same");
        let (src, dst) = (t.join("src"), t.join("dst"));
        std::fs::create_dir_all(src.join("data/Library/Prefs")).unwrap();
        std::fs::create_dir_all(src.join("data/var/log")).unwrap();
        std::fs::write(src.join("data/Library/Prefs/a.plist"), "template a").unwrap();
        std::fs::write(src.join("data/Library/b"), "template b").unwrap();
        std::fs::write(src.join("data/var/log/keep-out"), "template log").unwrap();
        std::fs::write(src.join("runtime"), "ios\n").unwrap();
        symlink("Library/b", src.join("data/link")).unwrap();
        std::fs::write(src.join("data/h1"), "linked").unwrap();
        std::fs::hard_link(src.join("data/h1"), src.join("data/h2")).unwrap();
        std::fs::create_dir_all(src.join("data/ro")).unwrap();
        std::fs::write(src.join("data/ro/f"), "in a read-only folder").unwrap();
        set_mode(&src.join("data/ro/f"), 0o444).unwrap();
        set_mode(&src.join("data/ro"), 0o555).unwrap();
        let xattrs_here = setx(&src.join("data/Library/b"), "user.x86sim.test", "tpl") && setx(&src.join("data/Library"), "user.x86sim.dir", "1");

        // the first time: everything is written
        let s = mirror(&src, &dst, &[]).unwrap();
        assert_eq!(listing(&src), listing(&dst));
        assert!(s.files >= 5, "{s:?}");
        // nothing differs: nothing is written
        let s = mirror(&src, &dst, &[]).unwrap();
        assert_eq!((s.files, s.removed, s.other), (0, 0, 0), "{s:?}");

        // a lease: a changed file (same size), a new file and folder, a changed attribute, a link replaced by a file,
        // a broken hard link, a folder where a file was, a mode change, a file in a skipped folder
        set_mode(&dst.join("data/ro"), 0o755).unwrap();
        std::fs::write(dst.join("data/Library/Prefs/a.plist"), "changed!!!").unwrap();
        std::fs::create_dir_all(dst.join("data/Containers/Bundle/App.app")).unwrap();
        std::fs::write(dst.join("data/Containers/Bundle/App.app/x"), "an app").unwrap();
        std::fs::write(dst.join("data/new"), "new").unwrap();
        std::fs::remove_file(dst.join("data/link")).unwrap();
        std::fs::write(dst.join("data/link"), "not a link now").unwrap();
        std::fs::remove_file(dst.join("data/h2")).unwrap();
        std::fs::write(dst.join("data/h2"), "linked").unwrap();
        std::fs::remove_file(dst.join("runtime")).unwrap();
        std::fs::create_dir(dst.join("runtime")).unwrap();
        set_mode(&dst.join("data/Library/b"), 0o600).unwrap();
        std::fs::write(dst.join("data/var/log/lease.log"), "kept: skipped").unwrap();
        if xattrs_here {
            assert!(setx(&dst.join("data/Library/b"), "user.x86sim.test", "lease"));
            assert!(setx(&dst.join("data/Library/b"), "user.x86sim.extra", "lease"));
        }
        let skip = [Path::new("data/var/log")];
        let s = mirror(&src, &dst, &skip).unwrap();
        // the skipped folder is left as it is (what the lease put there stays)
        assert!(dst.join("data/var/log/lease.log").exists());
        std::fs::remove_file(dst.join("data/var/log/lease.log")).unwrap();
        set_times(&dst.join("data/var/log"), &src.join("data/var/log").symlink_metadata().unwrap()).unwrap();
        assert_eq!(listing(&src), listing(&dst));
        // the changed file and the runtime file written again, not the unchanged ones
        assert_eq!(s.files, 2, "{s:?}");
        // the app folder and the new file (a link or a file of another type is replaced, not counted)
        assert_eq!(s.removed, 2, "{s:?}");
        assert_eq!(std::fs::read_link(dst.join("data/link")).unwrap(), Path::new("Library/b"));
        let (h1, h2) = (dst.join("data/h1").metadata().unwrap(), dst.join("data/h2").metadata().unwrap());
        assert_eq!(h1.ino(), h2.ino());

        set_mode(&src.join("data/ro"), 0o755).unwrap();
        set_mode(&dst.join("data/ro"), 0o755).unwrap();
        crate::instance::remove_own_tree(&t).unwrap();
    }

    #[test]
    fn a_source_that_is_no_folder_is_refused() {
        let t = tmp("nofolder");
        std::fs::write(t.join("f"), "").unwrap();
        assert!(mirror(&t.join("f"), &t.join("d"), &[]).is_err());
        assert!(mirror(&t.join("missing"), &t.join("d"), &[]).is_err());
        assert!(!t.join("d").exists());
        crate::instance::remove_own_tree(&t).unwrap();
    }
}
