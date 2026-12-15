//! Simulator runtimes straight from Apple, no Mac and no Apple ID (`x86sim runtime list|url|fetch`).
//!
//! Xcode's catalogue (devimages-cdn .../index2.dvtdownloadableindex) lists each runtime as a MobileAsset download.
//! mobileassetd asks gdmf.apple.com/v2/assets for the runtime's asset type with Xcode's simulator audience and the build
//! it wants; the answer (a JWT) has an updates.cdn-apple.com URL to an encrypted Apple Archive (AEA) and its decryption
//! key. gdmf's certificate chains to Apple's own root CA (APPLE_ROOT_PEM). Unpacking: `ipsw fw aea`
//! decrypts, crate::aar unpacks, `7z x -snld` reads the APFS image. Runtimes are never committed (runtimes/ is gitignored).
use crate::aot::repo_root;
use anyhow::{bail, Context, Result};
use base64::Engine;
use plist::Value;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const INDEX: &str = "https://devimages-cdn.apple.com/downloads/xcode/simulators/index2.dvtdownloadableindex";
pub const GDMF: &str = "https://gdmf.apple.com/v2/assets";
/// Apple Root CA, the root gdmf's certificate chains to (Apple PKI, https://www.apple.com/certificateauthority/; in
/// every macOS and iOS trust store). Kept here rather than fetched from www.apple.com/appleca at every fetch: that
/// page answers 403 on some networks (Apple's CDN in mainland China), and then no runtime could be downloaded.
/// Valid until 2035-02-09; the test below checks its SHA-256 against Apple's published fingerprint.
const APPLE_ROOT_PEM: &str = "-----BEGIN CERTIFICATE-----\n\
MIIEuzCCA6OgAwIBAgIBAjANBgkqhkiG9w0BAQUFADBiMQswCQYDVQQGEwJVUzET\n\
MBEGA1UEChMKQXBwbGUgSW5jLjEmMCQGA1UECxMdQXBwbGUgQ2VydGlmaWNhdGlv\n\
biBBdXRob3JpdHkxFjAUBgNVBAMTDUFwcGxlIFJvb3QgQ0EwHhcNMDYwNDI1MjE0\n\
MDM2WhcNMzUwMjA5MjE0MDM2WjBiMQswCQYDVQQGEwJVUzETMBEGA1UEChMKQXBw\n\
bGUgSW5jLjEmMCQGA1UECxMdQXBwbGUgQ2VydGlmaWNhdGlvbiBBdXRob3JpdHkx\n\
FjAUBgNVBAMTDUFwcGxlIFJvb3QgQ0EwggEiMA0GCSqGSIb3DQEBAQUAA4IBDwAw\n\
ggEKAoIBAQDkkakJH5HbHkdQ6wXtXnmELes2oldMVeyLGYne+Uts9QerIjAC6Bg+\n\
+FAJ039BqJj50cpmnCRrEdCju+QbKsMflZ56DKRHi1vUFjczy8QPTc4UadHJGXL1\n\
XQ7Vf1+b8iUDulWPTV0N8WQ1IxVLFVkds5T39pyez1C6wVhQZ48ItCD3y6wsIG9w\n\
tj8BMIy3Q88PnT3zK0koGsj+zrW5DtleHNbLPbU6rfQPDgCSC7EhFi501TwN22IW\n\
q6NxkkdTVcGvL0Gz+PvjcM3mo0xFfh9Ma1CWQYnEdGILEINBhzOKgbEwWOxaBDKM\n\
aLOPHd5lc/9nXmW8Sdh2nzMUZaF3lMktAgMBAAGjggF6MIIBdjAOBgNVHQ8BAf8E\n\
BAMCAQYwDwYDVR0TAQH/BAUwAwEB/zAdBgNVHQ4EFgQUK9BpR5R2Cf70a40uQKb3\n\
R01/CF4wHwYDVR0jBBgwFoAUK9BpR5R2Cf70a40uQKb3R01/CF4wggERBgNVHSAE\n\
ggEIMIIBBDCCAQAGCSqGSIb3Y2QFATCB8jAqBggrBgEFBQcCARYeaHR0cHM6Ly93\n\
d3cuYXBwbGUuY29tL2FwcGxlY2EvMIHDBggrBgEFBQcCAjCBthqBs1JlbGlhbmNl\n\
IG9uIHRoaXMgY2VydGlmaWNhdGUgYnkgYW55IHBhcnR5IGFzc3VtZXMgYWNjZXB0\n\
YW5jZSBvZiB0aGUgdGhlbiBhcHBsaWNhYmxlIHN0YW5kYXJkIHRlcm1zIGFuZCBj\n\
b25kaXRpb25zIG9mIHVzZSwgY2VydGlmaWNhdGUgcG9saWN5IGFuZCBjZXJ0aWZp\n\
Y2F0aW9uIHByYWN0aWNlIHN0YXRlbWVudHMuMA0GCSqGSIb3DQEBBQUAA4IBAQBc\n\
NplMLXi37Yyb3PN3m/J20ncwT8EfhYOFG5k9RzfyqZtAjizUsZAS2L70c5vu0mQP\n\
y3lPNNiiPvl4/2vIB+x9OYOLUyDTOMSxv5pPCmv/K/xZpwUJfBdAVhEedNO3iyM7\n\
R6PVbyTi69G3cN8PReEnyvFteO3ntRcXqNx+IjXKJdXZD9Zr1KIkIxH3oayPc4Fg\n\
xhtbCS+SsvhESPBgOJ4V9T0mZyCKM2r3DYLP3uujL/lTaltkwGMzd/c6ByxW69oP\n\
IQ7aunMZT7XZNn/Bh1XZp5m5MkL72NVxnn6hUrcbvZNCJBIqxw8dtk2cXmPIS4AX\n\
UKqK1drk/NAJBzewdXUh\n\
-----END CERTIFICATE-----\n";
pub const XCODE_SIM_AUDIENCE: &str = "02d8e57e-dd1c-4090-aa50-b4ed2aef0062";

/// runtimes/<key>-... prefix, the catalogue's platform, the MobileAsset type, the .simruntime's name prefix
pub const PLATFORMS: [(&str, &str, &str, &str); 4] = [
    ("ios", "com.apple.platform.iphoneos", "com.apple.MobileAsset.iOSSimulatorRuntime", "iOS"),
    ("tvos", "com.apple.platform.appletvos", "com.apple.MobileAsset.appleTVOSSimulatorRuntime", "tvOS"),
    ("watchos", "com.apple.platform.watchos", "com.apple.MobileAsset.watchOSSimulatorRuntime", "watchOS"),
    ("xros", "com.apple.platform.xros", "com.apple.MobileAsset.xrOSSimulatorRuntime", "xrOS"),
];

fn platform(key: &str) -> Option<&'static (&'static str, &'static str, &'static str, &'static str)> {
    PLATFORMS.iter().find(|p| p.0 == key)
}

pub(crate) fn curl(args: &[&str]) -> Result<Vec<u8>> {
    let out = Command::new("curl").args(["-fsSL", "--connect-timeout", "30"]).args(args).stdin(Stdio::null()).output().context("curl")?;
    if !out.status.success() {
        bail!("curl {}: {}", args.last().unwrap_or(&""), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(out.stdout)
}

/// Xcode's download catalogue
pub fn index() -> Result<plist::Dictionary> {
    Value::from_reader(std::io::Cursor::new(curl(&[INDEX])?))?.into_dictionary().context("the catalogue is not a dictionary")
}

/// `x86sim runtime list --json`: the runtimes in Apple's catalogue
#[derive(Serialize, Default, schemars::JsonSchema)]
pub struct Catalogue {
    pub schema: crate::json::Schema<1>,
    pub runtimes: Vec<Row>,
}

/// A runtime in Apple's catalogue
#[derive(Serialize, Clone, schemars::JsonSchema)]
pub struct Row {
    pub version: String,
    pub build: String,
    pub name: String,
    pub gb: f64,
    pub platform: String,
    /// a beta or release candidate
    pub beta: bool,
    /// a build for particular devices: the general build it stands beside (iOS 27.2 24B91016s, the iPhone Duo's, beside
    /// 24B8117), from Apple's sdkToSimulatorMappings: the group's "preferred" build is the general one
    pub alt_of: String,
    pub downloaded: bool,
}

/// The arm64 27.x (and iOS 26.x) runtimes of these platforms in the catalogue
pub fn catalogue(idx: &plist::Dictionary, platforms: &[&str]) -> Vec<Row> {
    let s = |d: &plist::Dictionary, k: &str| d.get(k).and_then(Value::as_string).unwrap_or("").to_string();
    let maps: Vec<&plist::Dictionary> = idx.get("sdkToSimulatorMappings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_dictionary).collect();
    let group = |m: &plist::Dictionary| m.get("groupTag").and_then(Value::as_string).unwrap_or("none").to_string();
    let preferred: HashMap<String, String> = maps.iter().filter(|m| s(m, "affinity") == "preferred" && group(m) != "none").map(|m| (group(m), s(m, "simulatorBuildUpdate"))).collect();
    let alt: HashMap<String, String> = maps
        .iter()
        .filter(|m| s(m, "affinity") != "preferred")
        .filter_map(|m| preferred.get(&group(m)).filter(|p| **p != s(m, "simulatorBuildUpdate")).map(|p| (s(m, "simulatorBuildUpdate"), p.clone())))
        .collect();
    let downloads: Vec<&plist::Dictionary> = idx.get("downloadables").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_dictionary).collect();
    // Apple lists most 26.x builds twice, arm64 only and universal (arm64 + x86_64): the arm64 one, where there is one
    let universal = |x: &plist::Dictionary| x.get("architectures").and_then(Value::as_array).is_some_and(|a| a.iter().any(|v| v.as_string() != Some("arm64")));
    let build_of = |x: &plist::Dictionary| x.get("simulatorVersion").and_then(Value::as_dictionary).map(|v| s(v, "buildUpdate")).unwrap_or_default();
    let arm64: HashSet<String> = downloads.iter().filter(|x| !universal(x)).map(|x| build_of(x)).collect();
    downloads
        .into_iter()
        .filter(|x| !(universal(x) && arm64.contains(&build_of(x))))
        .filter_map(|x| {
            let v = x.get("simulatorVersion").and_then(Value::as_dictionary)?;
            let key = PLATFORMS.iter().find(|p| platforms.contains(&p.0) && s(x, "platform") == p.1)?.0;
            let (version, build) = (s(v, "version"), s(v, "buildUpdate"));
            // iOS 26.x runtimes ship without a prebuilt shared cache; fetch() builds it on Linux with x86sim-dsc-builder.
            if !(version.starts_with("27") || needs_own_cache(key, &version)) {
                return None;
            }
            let size = x.get("fileSize").and_then(|n| n.as_real().or_else(|| n.as_unsigned_integer().map(|u| u as f64))).unwrap_or(0.0);
            let name = s(x, "name");
            Some(Row {
                downloaded: repo_root().join(format!("runtimes/{key}-{version}-{build}-arm64/RuntimeRoot")).is_dir(),
                gb: (size / 1e8).round() / 10.0,
                platform: key.into(),
                beta: name.contains("beta") || name.contains("Release Candidate"),
                alt_of: alt.get(&build).cloned().unwrap_or_default(),
                version,
                build,
                name,
            })
        })
        .collect()
}

/// Apple's root CA as PEM in `dir` (gdmf's certificate chains to it)
fn apple_ca(dir: &Path) -> Result<PathBuf> {
    let pem = dir.join("apple-root.pem");
    std::fs::write(&pem, APPLE_ROOT_PEM)?;
    Ok(pem)
}

/// gdmf's answer to an asset query (its JWT's payload)
pub fn gdmf(body: &serde_json::Value) -> Result<serde_json::Value> {
    let tmp = std::env::temp_dir().join(format!("x86sim-gdmf-{}", std::process::id()));
    std::fs::create_dir_all(&tmp)?;
    let r = apple_ca(&tmp).and_then(|ca| curl(&["--cacert", &ca.to_string_lossy(), "-H", "Content-Type: application/json", "-X", "POST", "--data", &body.to_string(), GDMF]));
    let _ = std::fs::remove_dir_all(&tmp);
    let jwt = String::from_utf8(r?)?;
    let payload = jwt.trim().split('.').nth(1).context("gdmf's answer is not a JWT")?;
    Ok(serde_json::from_slice(&base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload.trim_end_matches('='))?)?)
}

/// A runtime's asset (its URL, size, key): (version, asset, platform key)
pub fn asset(build: &str) -> Result<(String, serde_json::Value, &'static str)> {
    let idx = index()?;
    let keys: Vec<&str> = PLATFORMS.iter().map(|p| p.0).collect();
    let Some(c) = catalogue(&idx, &keys).into_iter().find(|c| c.build == build) else {
        bail!("build {build} is not in Apple's catalogue (see `x86sim runtime list all`)");
    };
    let p = platform(&c.platform).context("platform")?;
    let body = serde_json::json!({"AssetAudience": XCODE_SIM_AUDIENCE, "AssetType": p.2, "ClientVersion": 2, "CertIssuanceDay": "2023-12-10",
        "RequestedBuild": build, "Build": build, "SimulatorVersion": c.version, "ProductVersion": c.version, "BuildVersion": build});
    let d = gdmf(&body)?;
    match d["Assets"].as_array().into_iter().flatten().find(|a| a["Build"] == build) {
        Some(a) => Ok((c.version, a.clone(), p.0)),
        None => bail!("gdmf has no asset for {build}: {}", d.get("Message").unwrap_or(&d)),
    }
}

pub fn url(a: &serde_json::Value) -> String {
    format!("{}{}", a["__BaseURL"].as_str().unwrap_or(""), a["__RelativePath"].as_str().unwrap_or(""))
}

fn run(c: &mut Command) -> Result<()> {
    let st = c.status().with_context(|| format!("{c:?}"))?;
    if !st.success() {
        bail!("{c:?} failed ({st})");
    }
    Ok(())
}

/// The image's symbolic links (path, target), from 7-Zip's listing
fn image_links(dmg: &Path) -> Result<Vec<(String, String)>> {
    let out = Command::new("7z").args(["l", "-slt"]).arg(dmg).output()?.stdout;
    let (mut v, mut path) = (vec![], None);
    for l in String::from_utf8_lossy(&out).lines() {
        if let Some(p) = l.strip_prefix("Path = ") {
            path = Some(p.to_string());
        } else if let (Some(t), Some(p)) = (l.strip_prefix("Symbolic Link = ").filter(|t| !t.is_empty()), &path) {
            v.push((p.clone(), t.to_string()));
        }
    }
    Ok(v)
}

/// A link's target as it must be: an absolute one points into the runtime, relative to the link inside RuntimeRoot
fn link_target(path: &str, target: &str) -> PathBuf {
    match path.find("/RuntimeRoot/").filter(|_| target.starts_with('/')) {
        Some(i) => {
            let depth = path[i + 1..].matches('/').count() - 1;
            PathBuf::from("../".repeat(depth)).join(&target[1..])
        }
        None => target.into(),
    }
}

fn link_ok(out: &Path, path: &str, target: &str) -> bool {
    std::fs::read_link(out.join(path)).is_ok_and(|t| t == link_target(path, target))
}

/// 7-Zip skips links to links and writes others empty or absolute: each of the image's links is made again
fn fix_links(links: &[(String, String)], out: &Path) -> Result<()> {
    for (path, target) in links.iter().filter(|(p, t)| !link_ok(out, p, t)) {
        let full = out.join(path);
        match full.symlink_metadata() {
            Ok(m) if m.is_dir() => continue,
            Ok(_) => std::fs::remove_file(&full)?,
            Err(_) => std::fs::create_dir_all(full.parent().unwrap_or(out))?,
        }
        std::os::unix::fs::symlink(link_target(path, target), &full)?;
    }
    Ok(())
}

/// The image's `<name> *.simruntime`: a point release's bundle can be named after the release before it (iOS 26.3.1's
/// is "iOS 26.3.simruntime")
fn simruntime(runtimes: &Path, name: &str) -> Option<String> {
    let prefix = format!("{name} ");
    std::fs::read_dir(runtimes).ok()?.flatten().filter_map(|e| e.file_name().into_string().ok()).find(|n| n.starts_with(&prefix) && n.ends_with(".simruntime"))
}

fn files_named(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            files_named(&p, ext, out);
        } else if p.extension().is_some_and(|x| x == ext) {
            out.push(p);
        }
    }
}

fn is_exec_file(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0)
}

fn find_dsc_builder() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("X86SIM_DSC_BUILDER").map(PathBuf::from).filter(|p| is_exec_file(p)) {
        return Some(p);
    }
    let root = repo_root();
    for cand in [root.join("bin/x86sim-dsc-builder"), root.join("linux/dsc-builder/target/x86sim-dsc-builder")] {
        if is_exec_file(&cand) {
            return Some(cand);
        }
    }
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|d| d.join("x86sim-dsc-builder"))
            .find(|p| is_exec_file(p))
    })
}

fn find_darling_system_libs() -> Option<PathBuf> {
    let root = repo_root();
    [
        root.join("darling-prefix/libexec/darling/usr/lib/system"),
        PathBuf::from("/opt/x86sim/darling/libexec/darling/usr/lib/system"),
    ]
    .into_iter()
    .find(|d| d.join("libsystem_kernel.dylib").is_file())
}

const NO_DSC_BUILDER: &str = "this runtime does not include a prebuilt dyld_sim_shared_cache_arm64 and x86sim-dsc-builder \
     was not found (build it with `make dsc-builder` or set X86SIM_DSC_BUILDER)";

/// iOS 26.x runtimes ship no dyld shared cache: fetch builds one (ensure_shared_cache)
fn needs_own_cache(key: &str, version: &str) -> bool {
    key == "ios" && version.starts_with("26")
}

/// Ensures `RuntimeRoot/System/Library/Caches/com.apple.dyld/dyld_sim_shared_cache_arm64` exists.
///
/// iOS 27.x runtimes ship with a prebuilt cache; iOS 26.x runtimes do not, so x86sim-dsc-builder (a Linux port of
/// Apple's open-source dyld shared-cache builder, `build/dsc-builder.sh`) builds it locally from the runtime's
/// on-disk dylibs with `-dylibs_removed_in_mastering` (`dylibsExpectedOnDisk = 0`).
pub fn ensure_shared_cache(runtime_root: &Path) -> Result<()> {
    let cache_dir = crate::dyldcache::Cache::cache_dir(runtime_root);
    if cache_dir.join(crate::dyldcache::CACHE_NAME).is_file() {
        return Ok(());
    }
    let builder = find_dsc_builder().context(NO_DSC_BUILDER)?;
    let canonical_root = runtime_root.canonicalize().unwrap_or_else(|_| runtime_root.to_path_buf());
    let stage = cache_dir.with_file_name("com.apple.dyld.building");
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage)?;
    println!("Building arm64 dyld shared cache on Linux (once per runtime)...");
    let mut cmd = Command::new(&builder);
    cmd.args(["-arch", "arm64", "-dylibs_removed_in_mastering"]);
    if let Some(host_libs) = find_darling_system_libs() {
        cmd.arg("-host_libs_dir").arg(host_libs);
    }
    cmd.arg("-root").arg(&canonical_root).arg("-cache_dir").arg(&stage).arg("-force");
    // the builder's output (hundreds of "not placed in shared cache" warnings) goes to a log beside the runtime
    let log = runtime_root.parent().unwrap_or(runtime_root).join("dsc-builder.log");
    let out = std::fs::File::create(&log).with_context(|| format!("{}", log.display()))?;
    cmd.stdout(out.try_clone()?).stderr(out);
    let res = run(&mut cmd);
    if let Err(e) = res {
        let _ = std::fs::remove_dir_all(&stage);
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        let tail: Vec<&str> = text.lines().rev().take(20).collect();
        for l in tail.into_iter().rev() {
            eprintln!("  {l}");
        }
        return Err(e).context(format!("building dyld_sim_shared_cache_arm64 on Linux (log: {})", log.display()));
    }
    if !stage.join(crate::dyldcache::CACHE_NAME).is_file() {
        let _ = std::fs::remove_dir_all(&stage);
        bail!("x86sim-dsc-builder succeeded but did not produce {}", crate::dyldcache::CACHE_NAME);
    }
    std::fs::create_dir_all(&cache_dir)?;
    for entry in std::fs::read_dir(&stage)? {
        let entry = entry?;
        let name = entry.file_name();
        if name.to_string_lossy().starts_with(crate::dyldcache::CACHE_NAME) {
            std::fs::rename(entry.path(), cache_dir.join(&name))?;
        }
    }
    let _ = std::fs::remove_dir_all(&stage);
    println!("Built {} (builder's log: {})", crate::dyldcache::CACHE_NAME, log.display());
    Ok(())
}

/// Downloads, decrypts and unpacks a runtime into runtimes/<platform>-<version>-<build>-arm64/ (RuntimeRoot)
pub fn fetch(build: &str) -> Result<PathBuf> {
    let (version, a, key) = asset(build)?;
    // before the 8 GB download: without the builder the runtime could not be used
    if needs_own_cache(key, &version) && find_dsc_builder().is_none() {
        bail!("{NO_DSC_BUILDER}");
    }
    let name = platform(key).map_or("iOS", |p| p.3);
    let dst = repo_root().join(format!("runtimes/{key}-{version}-{build}-arm64"));
    let dl = dst.join("download");
    std::fs::create_dir_all(&dl)?;
    let aar = dl.join("runtime.aar");
    let url = url(&a);
    let size = a["_DownloadSize"].as_u64().context("no _DownloadSize")?;
    println!("{name} {version} ({build}): {:.1} GB from {url}", size as f64 / 1e9);
    let have = || std::fs::metadata(&aar).map(|m| m.len()).unwrap_or(0);
    if have() != size {
        run(Command::new("curl").args(["-f", "-C", "-", "-o"]).arg(&aar).arg(&url))?;
    }
    if have() != size {
        bail!("size mismatch");
    }
    // Apple's measurement of the download (SHA-1): not yet checked which bytes Apple measures, so only a warning
    if a["_MeasurementAlgorithm"] == "SHA-1" {
        if let Some(want) = a["_Measurement"].as_str().and_then(|m| base64::engine::general_purpose::STANDARD.decode(m).ok()) {
            let mut h = sha1_smol::Sha1::new();
            let mut f = std::fs::File::open(&aar)?;
            let mut buf = vec![0u8; 1 << 24];
            loop {
                let n = std::io::Read::read(&mut f, &mut buf)?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
            if h.digest().bytes()[..] != want[..] {
                eprintln!("runtime-fetch: WARNING: SHA-1 of the download differs from Apple's _Measurement");
            }
        }
    }
    let out = dst.join("decrypted");
    std::fs::create_dir_all(&out)?;
    run(Command::new("ipsw").args(["fw", "aea"]).arg(&aar).args(["-b", a["ArchiveDecryptionKey"].as_str().unwrap_or("")]).arg("-o").arg(&out))?;
    // the decrypted AEA is an Apple Archive holding AssetData/Restore/<n>.dmg
    for e in std::fs::read_dir(&out)?.flatten() {
        let p = e.path();
        let mut magic = [0u8; 4];
        let aa = std::fs::File::open(&p).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut magic)).is_ok() && &magic == b"AA01";
        if p.extension().is_none_or(|x| x != "dmg") && aa {
            crate::aar::extract(&p, &dst.join("bundle"))?;
            std::fs::remove_file(&p)?;
        }
    }
    let mut dmgs = vec![];
    files_named(&out, "dmg", &mut dmgs);
    files_named(&dst.join("bundle"), "dmg", &mut dmgs);
    let dmg = dmgs.into_iter().max_by_key(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)).with_context(|| format!("no disk image in {}", out.display()))?;
    let extracted = dst.join("extracted");
    let _ = Command::new("7z").args(["x", "-snld", "-y"]).arg(format!("-o{}", extracted.display())).arg(&dmg).stdout(Stdio::null()).status();
    let rts = Path::new("extracted/Library/Developer/CoreSimulator/Profiles/Runtimes");
    let rr = rts.join(simruntime(&dst.join(rts), name).unwrap_or_else(|| format!("{name} {version}.simruntime"))).join("Contents/Resources/RuntimeRoot");
    if !dst.join(&rr).is_dir() {
        bail!("no {} after unpacking", rr.display());
    }
    // 7z writes some links as empty files and others as absolute host paths missing RuntimeRoot (lsd then registered no
    // apps): every link is made again from the image's listing, then checked
    let links = image_links(&dmg)?;
    fix_links(&links, &extracted)?;
    let wrong: Vec<&String> = links.iter().filter(|(p, t)| !link_ok(&extracted, p, t)).map(|l| &l.0).take(20).collect();
    if !wrong.is_empty() {
        bail!("symlinks still wrong after repair: {wrong:?}");
    }
    // the image is kept (bundle/AssetData/Restore/*.dmg), the 8 GB download and decrypt are not
    std::fs::remove_file(&aar)?;
    let _ = std::fs::remove_dir(&out);
    let _ = std::fs::remove_dir(&dl);
    let link = dst.join("RuntimeRoot");
    if link.symlink_metadata().is_err() {
        std::os::unix::fs::symlink(&rr, &link)?;
    }
    ensure_shared_cache(&link)?;
    crate::cachefw::ensure_or_warn(&link, &crate::aot::scratch());
    Ok(dst)
}

#[cfg(test)]
mod tests {
    #[test]
    fn absolute_links_stay_in_the_runtime() {
        let p = "L/RuntimeRoot/usr/lib/libinfo.dylib";
        assert_eq!(super::link_target(p, "/System/Library/F"), std::path::Path::new("../../System/Library/F"));
        assert_eq!(super::link_target("L/RuntimeRoot/x", "/y"), std::path::Path::new("y"));
        assert_eq!(super::link_target(p, "libSystem.dylib"), std::path::Path::new("libSystem.dylib"));
    }

    #[test]
    fn apple_root_is_apples() {
        use base64::Engine;
        use sha2::{Digest, Sha256};
        let b64: String = super::APPLE_ROOT_PEM.lines().filter(|l| !l.starts_with("-----")).collect();
        let der = base64::engine::general_purpose::STANDARD.decode(b64).unwrap();
        // Apple Root CA's SHA-256 fingerprint, as Apple's trust stores list it
        assert_eq!(crate::hex(&Sha256::digest(&der)), "b0b1730ecbc7ff4505142c49f1295e6eda6bcaed7e2c68c5be91b5a11001f024");
    }

    #[test]
    fn catalogue_includes_ios_26_and_all_27() {
        use plist::{Dictionary, Value};
        let row = |plat: &str, ver: &str, build: &str| {
            let mut sv = Dictionary::new();
            sv.insert("version".into(), Value::String(ver.into()));
            sv.insert("buildUpdate".into(), Value::String(build.into()));
            let mut d = Dictionary::new();
            d.insert("platform".into(), Value::String(plat.into()));
            d.insert("name".into(), Value::String(format!("Sim {ver}")));
            d.insert("fileSize".into(), Value::Integer(8_000_000_000u64.into()));
            d.insert("simulatorVersion".into(), Value::Dictionary(sv));
            Value::Dictionary(d)
        };
        let mut idx = Dictionary::new();
        idx.insert(
            "downloadables".into(),
            Value::Array(vec![
                row("com.apple.platform.iphoneos", "18.5", "22F77"),
                row("com.apple.platform.iphoneos", "26.5", "23F77"),
                // the same build again, universal: listed once
                {
                    let mut d = row("com.apple.platform.iphoneos", "26.5", "23F77").into_dictionary().unwrap();
                    d.insert("architectures".into(), Value::Array(vec![Value::String("arm64".into()), Value::String("x86_64".into())]));
                    Value::Dictionary(d)
                },
                // a build only universal: kept
                {
                    let mut d = row("com.apple.platform.iphoneos", "26.0", "23A5260l").into_dictionary().unwrap();
                    d.insert("architectures".into(), Value::Array(vec![Value::String("arm64".into()), Value::String("x86_64".into())]));
                    Value::Dictionary(d)
                },
                row("com.apple.platform.iphoneos", "27.2", "24B8117"),
                row("com.apple.platform.appletvos", "26.5", "23L77"),
                row("com.apple.platform.appletvos", "27.2", "24K150"),
            ]),
        );
        let builds: Vec<String> = super::catalogue(&idx, &["ios", "tvos"]).into_iter().map(|r| r.build).collect();
        assert_eq!(builds, vec!["23F77", "23A5260l", "24B8117", "24K150"]);
    }

    #[test]
    fn simruntime_is_the_one_in_the_image() {
        let dir = std::env::temp_dir().join(format!("x86sim-simruntime-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("iOS 26.3.simruntime")).unwrap();
        assert_eq!(super::simruntime(&dir, "iOS").as_deref(), Some("iOS 26.3.simruntime"));
        assert_eq!(super::simruntime(&dir, "tvOS"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ensure_shared_cache_skips_when_present() {
        let dir = std::env::temp_dir().join(format!("x86sim-dsc-skip-{}", std::process::id()));
        let cd = crate::dyldcache::Cache::cache_dir(&dir);
        std::fs::create_dir_all(&cd).unwrap();
        std::fs::write(cd.join(crate::dyldcache::CACHE_NAME), b"dyld_v1").unwrap();
        assert!(super::ensure_shared_cache(&dir).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
