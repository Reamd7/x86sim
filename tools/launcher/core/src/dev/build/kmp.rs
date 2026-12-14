//! Kotlin Multiplatform apps: an xtool app whose xtool.env names the Gradle build of its shared module
//! (KMP_GRADLE_ROOT, relative to the app; KMP_MODULE default :shared; KMP_FRAMEWORK default Shared). The framework is
//! linked for ios_simulator_arm64 (`framework`), wrapped as an .xcframework into the app's Frameworks/, the xtool app
//! built around it, and Compose's resources copied into the .app. It is linked again only when a Gradle source is newer
//! than it (KMP_FORCE=1: always): linking takes minutes.
//!
//! Gradle never links an Apple framework on Linux (Kotlin/Native turns Apple targets down off a Mac), but its klibs
//! build, and the compiler links them once it believes it runs on an Apple-silicon Mac (macos_arm64: the only macOS host
//! since Kotlin 2.5) and finds the Apple parts it expects:
//!   - the iOS runtime of Kotlin/Native's macOS distribution (Maven Central, ~300 MB, once), added to a hard-linked copy
//!     of the Linux one in ~/.cache/omarchy-apple-dev/kmp: the Apple-silicon one, the only macOS host JetBrains publishes
//!     since Kotlin 2.5 (a target's runtime is the same in every host's distribution);
//!   - the host's LLVM and libffi, fetched here from JetBrains' server into the compiler's data dir, checked against
//!     tools/dev/pins.toml ([kmp_x64]; KMP_X64_SUMS, a SHA256SUMS file, for another Kotlin version): the compiler
//!     running "on a Mac" with a JDK before 21 fails its own first connection;
//!   - Xcode's linker: the SDK toolset's ld64.lld behind a wrapper named ld, and llvm-lib as libtool;
//!   - the iOS SDK and clang runtime of the Darwin SDK.
//!
//! KONAN_USE_INTERNAL_SERVER makes the compiler read the toolchain and SDK from its properties, declared extracted. The
//! build is optimized without debug info: the Linux LLVM asserts on Apple targets' debug info. What the framework is
//! made of comes from the project, through tools/dev/kmp/ios-kmp.init.gradle.
//!
//! Linux aarch64: JetBrains ships no Kotlin/Native for it; an unofficial aarch64 build ([kmp_arm64] in pins.toml,
//! KMP_ARM64_VERSION / KMP_ARM64_SUMS for another) stands in, Gradle told it runs on x86_64.
use super::super::project::{entries, env_file, env_setting};
use super::super::{assets, command, home, pins, sdk_bundle, which, xdg};
use super::Say;
use anyhow::{bail, Context, Result};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

const MAVEN: &str = "https://repo.maven.apache.org/maven2";
const DONE: &str = ".omarchy-kmp-complete";

/// The Gradle root of a KMP app (xtool.env's KMP_GRADLE_ROOT)
pub fn gradle_root(d: &Path) -> Option<PathBuf> {
    env_setting(&env_file(d), "KMP_GRADLE_ROOT").map(|r| d.join(r))
}

fn cache() -> PathBuf {
    xdg("XDG_CACHE_HOME", ".cache").join("omarchy-apple-dev/kmp")
}

fn sh(c: &mut Command) -> Result<()> {
    super::super::setup::pods::sh(c)
}

/// Builds the KMP app in D for TRIPLE (iOS simulator only: the framework is linked for ios_simulator_arm64)
pub fn build(d: &Path, triple: &str, release: bool, say: Say) -> Result<PathBuf> {
    let env = env_file(d);
    let module = env_setting(&env, "KMP_MODULE").unwrap_or(":shared".into());
    let fw = env_setting(&env, "KMP_FRAMEWORK").unwrap_or("Shared".into());
    let root = gradle_root(d).context("set KMP_GRADLE_ROOT (the Gradle root, relative to the app) in xtool.env")?;
    let root = root.canonicalize().with_context(|| format!("{}: no such directory", root.display()))?;
    anyhow::ensure!(root.join("gradlew").is_file(), "{} has no gradlew", root.display());
    let triple = env_setting(&env, "TRIPLE").unwrap_or(triple.into());
    anyhow::ensure!(triple == "arm64-apple-ios-simulator", "Kotlin Multiplatform apps build for iOS only (TRIPLE {triple}): the framework is linked for ios_simulator_arm64");
    let target = "ios_simulator_arm64";
    let out = root.join(module.trim_start_matches(':').replace(':', "/")).join("build/omarchy-kmp").join(target);
    let xc = out.join(format!("{fw}.xcframework"));
    if std::env::var("KMP_FORCE").as_deref() != Ok("1") && xc.is_dir() && !newer_source(&root, &xc.join("Info.plist")) {
        say(&format!("[kmp] {fw}.xcframework for {target} is up to date (KMP_FORCE=1 links it again)"));
    } else {
        framework(&root, Some(&module), target, None, true, true, say)?;
    }
    anyhow::ensure!(xc.is_dir(), "no {} after the link", xc.display());
    let fdir = d.join("Frameworks");
    std::fs::create_dir_all(&fdir)?;
    let _ = std::fs::remove_dir_all(fdir.join(format!("{fw}.xcframework")));
    sh(Command::new("cp").arg("-a").arg(&xc).arg(&fdir))?;
    let app = super::xtool::build(d, &triple, release, say)?;
    // Compose Multiplatform reads its resources from compose-resources/ at the root of the .app
    if out.join("compose-resources").is_dir() {
        let _ = std::fs::remove_dir_all(app.join("compose-resources"));
        sh(Command::new("cp").arg("-a").arg(out.join("compose-resources")).arg(&app))?;
        say(&format!("[kmp] Compose resources copied into {}/compose-resources", app.display()));
    }
    Ok(app)
}

/// A source of the Gradle build (.kt, .kts, .gradle, .properties, .toml, a Compose resource) newer than STAMP
fn newer_source(root: &Path, stamp: &Path) -> bool {
    let Ok(t) = stamp.metadata().and_then(|m| m.modified()) else { return true };
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in entries(&d) {
            let n = e.file_name().unwrap().to_string_lossy().into_owned();
            let Ok(m) = e.symlink_metadata() else { continue };
            if m.is_dir() {
                if ![".gradle", ".kotlin", "build", "xtool", ".build", "Frameworks"].contains(&n.as_str()) {
                    stack.push(e);
                }
            } else if m.is_file()
                && (["kt", "kts", "gradle", "properties", "toml"].iter().any(|x| e.extension().is_some_and(|y| y == *x)) || e.to_string_lossy().contains("/composeResources/"))
                && m.modified().is_ok_and(|x| x > t)
            {
                return true;
            }
        }
    }
    false
}

/// `<sum> <file>` lines (a SHA256SUMS file; a `*` before the name is binary mode) as file -> sum
fn parse_sums(text: &str) -> HashMap<String, String> {
    text.lines().filter_map(|l| l.split_once(char::is_whitespace)).map(|(s, f)| (f.trim().trim_start_matches('*').to_string(), s.to_string())).collect()
}

/// The pinned sums of a pins.toml section, or the SHA256SUMS file VAR names
fn sums(section: &str, var: &str) -> Result<HashMap<String, String>> {
    match std::env::var_os(var) {
        Some(f) => Ok(parse_sums(&std::fs::read_to_string(&f).with_context(|| format!("reading {var}"))?)),
        None => Ok(pins::get(section).sha256.clone().into_iter().collect()),
    }
}

/// URL into DEST, checked against SUM; nothing is left on failure
fn fetch(url: &str, dest: &Path, sum: &str, file: &str, say: Say) -> Result<()> {
    let r = (|| {
        let mut c = Command::new("curl");
        c.args(["-fsSL", "--retry", "3", "-o"]).arg(dest).arg(url);
        anyhow::ensure!(super::super::stream(c, say)? == 0, "download failed: {url}");
        let got = crate::ocr::sha256_file(dest)?;
        anyhow::ensure!(got == sum, "{file} does not match its pinned checksum: expected {sum}, got {got} ({url})");
        Ok(())
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(dest);
    }
    r
}

/// Extracts DEP.tar.gz (in DEPS) there and marks it extracted
fn extract_dep(deps: &Path, dep: &str) -> Result<()> {
    let tgz = deps.join(format!("{dep}.tar.gz"));
    let _ = std::fs::remove_dir_all(deps.join(dep));
    let ok = Command::new("tar").arg("-xzf").arg(&tgz).arg("-C").arg(deps).status().is_ok_and(|s| s.success()) && deps.join(dep).is_dir();
    let _ = std::fs::remove_file(&tgz);
    if !ok {
        let _ = std::fs::remove_dir_all(deps.join(dep));
        bail!("{dep}.tar.gz could not be extracted");
    }
    mark(deps, dep)
}

fn extracted(deps: &Path, dep: &str) -> bool {
    std::fs::read_to_string(deps.join(".extracted")).is_ok_and(|t| t.lines().any(|l| l == dep)) && deps.join(dep).is_dir()
}

fn mark(deps: &Path, dep: &str) -> Result<()> {
    let p = deps.join(".extracted");
    let t = std::fs::read_to_string(&p).unwrap_or_default();
    if !t.lines().any(|l| l == dep) {
        std::fs::write(&p, format!("{t}{dep}\n"))?;
    }
    Ok(())
}

fn arm64_version() -> String {
    std::env::var("KMP_ARM64_VERSION").unwrap_or_else(|_| pins::get("kmp_arm64").version.clone())
}

/// The aarch64 release's base URL and its pinned sums (KMP_ARM64_SUMS for another version)
fn arm64_release() -> Result<(String, HashMap<String, String>)> {
    let p = pins::get("kmp_arm64");
    let v = arm64_version();
    let url = p.url.replace("{version}", &v);
    if std::env::var_os("KMP_ARM64_SUMS").is_none() && v != p.version {
        bail!("no pinned checksums for Kotlin/Native {v}: set KMP_ARM64_SUMS to a SHA256SUMS file you trust");
    }
    Ok((url, sums("kmp_arm64", "KMP_ARM64_SUMS")?))
}

fn arm64_fetch(file: &str, dest: &Path, say: Say) -> Result<()> {
    let (base, sums) = arm64_release()?;
    let sum = sums.get(file).with_context(|| format!("no pinned checksum for {file}"))?;
    fetch(&format!("{base}/{file}"), dest, sum, file, say)
}

/// A directory built in DIR.partial and moved into place once BUILD succeeded and marked it complete
fn cached(dir: &Path, build: impl FnOnce(&Path) -> Result<()>) -> Result<PathBuf> {
    if dir.join(DONE).is_file() {
        return Ok(dir.to_path_buf());
    }
    let partial = dir.with_file_name(format!(".{}.partial", dir.file_name().unwrap().to_string_lossy()));
    let _ = std::fs::remove_dir_all(&partial);
    std::fs::create_dir_all(partial.parent().unwrap())?;
    let r = build(&partial).and_then(|_| Ok(std::fs::write(partial.join(DONE), "")?));
    if r.is_err() {
        let _ = std::fs::remove_dir_all(&partial);
        return r.map(|_| dir.to_path_buf());
    }
    let _ = std::fs::remove_dir_all(dir);
    std::fs::rename(&partial, dir)?;
    Ok(dir.to_path_buf())
}

/// The aarch64 Kotlin/Native distribution (extracted into the cache once)
fn arm64_home(say: Say) -> Result<PathBuf> {
    let name = format!("kotlin-native-prebuilt-linux-aarch64-{}", arm64_version());
    cached(&cache().join(&name), |p| {
        say(&format!("[kmp] Kotlin/Native {} for Linux aarch64, unofficial build (about 200 MB, once)", arm64_version()));
        std::fs::create_dir_all(p)?;
        let tgz = cache().join(format!("{name}.tar.gz"));
        arm64_fetch(&format!("{name}.tar.gz"), &tgz, say)?;
        let ok = Command::new("tar").arg("-xzf").arg(&tgz).args(["--strip-components=1", "-C"]).arg(p).status().is_ok_and(|s| s.success()) && p.join("bin/kotlinc-native").is_file();
        let _ = std::fs::remove_file(&tgz);
        anyhow::ensure!(ok, "{name}.tar.gz could not be extracted");
        Ok(())
    })
}

/// A copy of the Linux distribution with the iOS runtimes of the macOS one
fn distribution(version: &str, say: Say) -> Result<PathBuf> {
    let linux = if std::env::consts::ARCH == "aarch64" { arm64_home(say)? } else { home().join(format!(".konan/kotlin-native-prebuilt-linux-x86_64-{version}")) };
    anyhow::ensure!(linux.is_dir(), "Kotlin/Native {version} is not in ~/.konan: Gradle downloads it on its first iOS build");
    cached(&cache().join(format!("kotlin-native-{version}")), |p| {
        say(&format!("[kmp] Kotlin/Native {version}: the iOS runtime of its macOS distribution, from Maven Central (about 300 MB, once)"));
        let tgz = cache().join(format!("kotlin-native-macos-{version}.tar.gz"));
        let url = format!("{MAVEN}/org/jetbrains/kotlin/kotlin-native-prebuilt/{version}/kotlin-native-prebuilt-{version}-macos-aarch64.tar.gz");
        let mut c = Command::new("curl");
        c.args(["-fsSL", "--retry", "3", "-o"]).arg(&tgz).arg(&url);
        if super::super::stream(c, say)? != 0 {
            let _ = std::fs::remove_file(&tgz);
            bail!("download failed: {url}");
        }
        let _ = std::fs::remove_dir(p);
        let r = sh(Command::new("cp").arg("-al").arg(&linux).arg(p)).with_context(|| format!("could not copy {} into {}", linux.display(), cache().display())).and_then(|_| {
            let top = format!("kotlin-native-prebuilt-macos-aarch64-{version}");
            sh(Command::new("tar").arg("-xzf").arg(&tgz).args(["--strip-components=1", "-C"]).arg(p).args(["ios_arm64", "ios_simulator_arm64"].map(|t| format!("{top}/konan/targets/{t}"))))
                .with_context(|| format!("the macOS distribution of Kotlin/Native {version} could not be extracted"))
        });
        let _ = std::fs::remove_file(&tgz);
        r?;
        for t in ["ios_arm64", "ios_simulator_arm64"] {
            anyhow::ensure!(!entries(&p.join("konan/targets").join(t)).is_empty(), "the macOS distribution of Kotlin/Native {version} has no {t} runtime");
        }
        Ok(())
    })
}

fn symlink(to: &Path, at: &Path) -> Result<()> {
    let _ = std::fs::remove_file(at);
    std::os::unix::fs::symlink(to, at).with_context(|| format!("linking {}", at.display()))
}

/// The compiler's data dir: the Apple parts declared extracted
fn data(sdk: &Path, bundle: &Path) -> Result<PathBuf> {
    let tc = cache().join("toolchain");
    std::fs::create_dir_all(tc.join("usr/bin"))?;
    use std::os::unix::fs::PermissionsExt;
    for (name, why, tool) in
        [("ld", "lld in its Mach-O mode (ld64): it picks the mode from the name it is called by", "ld64.lld"), ("libtool", "libtool of Xcode: llvm-libtool-darwin of the SDK toolset", "llvm-lib")]
    {
        let p = tc.join("usr/bin").join(name);
        std::fs::write(&p, format!("#!/bin/sh\n# {why}\nexec {} \"$@\"\n", bundle.join("toolset/bin").join(tool).display()))?;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755))?;
    }
    symlink(&bundle.join("Developer/Toolchains/XcodeDefault.xctoolchain/usr/lib"), &tc.join("usr/lib"))?;
    let data = cache().join("data");
    let deps = data.join("dependencies");
    std::fs::create_dir_all(&deps)?;
    symlink(&tc, &deps.join("omarchy-kmp-toolchain"))?;
    symlink(sdk, &deps.join("omarchy-kmp-sdk"))?;
    mark(&deps, "omarchy-kmp-toolchain")?;
    mark(&deps, "omarchy-kmp-sdk")?;
    Ok(data)
}

/// konan.properties as key -> value
fn properties(p: &Path) -> Result<HashMap<String, String>> {
    let t = std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
    Ok(t.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim_end().to_string(), v.trim().to_string())).collect())
}

/// The host's LLVM and libffi from the server the compiler would use (dependenciesUrl and the <name>.default paths of
/// konan.properties), checked against their pinned digests; one without a digest is not downloaded
fn x64_deps(deps: &Path, props: &HashMap<String, String>, wanted: &[&str], say: Say) -> Result<()> {
    let sums = sums("kmp_x64", "KMP_X64_SUMS")?;
    let base = props.get("dependenciesUrl").cloned().unwrap_or_default();
    for dep in wanted {
        if extracted(deps, dep) {
            continue;
        }
        let file = format!("{dep}.tar.gz");
        let sum = sums.get(&file).with_context(|| format!("no pinned checksum for {file}: set KMP_X64_SUMS to a SHA256SUMS file you trust"))?;
        let sub = props.get(&format!("{dep}.default")).map(|s| s.trim_start_matches("remote:public:").to_string()).filter(|s| !s.is_empty());
        let url = format!("{base}/{}{file}", sub.map(|s| s + "/").unwrap_or_default());
        say(&format!("[kmp] {dep}, from {url} (once)"));
        fetch(&url, &deps.join(&file), sum, &file, say)?;
        extract_dep(deps, dep)?;
    }
    Ok(())
}

fn arm64_deps(deps: &Path, wanted: &[&str], say: Say) -> Result<()> {
    for dep in wanted {
        if !extracted(deps, dep) {
            say(&format!("[kmp] {dep}, from the aarch64 release (once)"));
            arm64_fetch(&format!("{dep}.tar.gz"), &deps.join(format!("{dep}.tar.gz")), say)?;
            extract_dep(deps, dep)?;
        }
    }
    Ok(())
}

/// The newest <Platform>N.sdk of a platform in the SDK bundle
fn platform_sdk(bundle: &Path, plat: &str) -> Option<PathBuf> {
    let key = |p: &PathBuf| p.file_name().unwrap().to_string_lossy()[plat.len()..].trim_end_matches(".sdk").split('.').map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    entries(&crate::dev::sdks_dir(bundle, plat))
        .into_iter()
        .filter(|p| p.file_name().unwrap().to_string_lossy().strip_prefix(plat).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()) && r.ends_with(".sdk")))
        .max_by_key(key)
}

/// The compiler arguments of one framework's dump lines: each library once (an exported one too), the distribution's
/// own klibs (platform libraries, and the stdlib Kotlin 2.5 lists too) and JVM jars left out, as the Gradle plugin does
fn link_args(block: &str) -> Vec<String> {
    let mut args = vec![];
    let mut given = HashSet::new();
    for (kind, value) in block.lines().filter_map(|l| l.split_once('\t')) {
        if kind == "LIBRARY" && (value.contains("/klib/platform/") || value.ends_with("/klib/common/stdlib") || value.ends_with(".jar")) {
            continue;
        }
        if matches!(kind, "INCLUDE" | "LIBRARY" | "EXPORT") && given.insert(value.to_string()) {
            args.extend(["-library".to_string(), value.to_string()]);
        }
        match kind {
            "INCLUDE" => args.push(format!("-Xinclude={value}")),
            "EXPORT" => args.push(format!("-Xexport-library={value}")),
            "ARG" => args.push(value.into()),
            "LINKER" => args.extend(["-linker-option".to_string(), value.into()]),
            "BINOPT" => args.push(format!("-Xbinary={value}")),
            _ => {}
        }
    }
    args
}

/// Links the iOS framework(s) a KMP project declares (binaries.framework) from the klibs Gradle builds. MODULE picks
/// one project (every one that declares a framework otherwise); OUT defaults to <module>/build/omarchy-kmp/<target>;
/// DYNAMIC links a dynamic framework even when the project declares a static one (swift build loads every member of a
/// static archive, which Compose's Skia objects do not survive); XCFRAMEWORK also wraps it for a SwiftPM binary target.
pub fn framework(root: &Path, module: Option<&str>, target: &str, out: Option<&Path>, dynamic: bool, xcframework: bool, say: Say) -> Result<()> {
    let gt = match target {
        "ios_arm64" => "iosArm64",
        "ios_simulator_arm64" => "iosSimulatorArm64",
        _ => bail!("unknown target {target}: ios_arm64 or ios_simulator_arm64"),
    };
    let mut c = command(root.join("gradlew"));
    c.args(["-q", "--console=plain"]);
    match std::env::consts::ARCH {
        "x86_64" => {}
        "aarch64" => {
            let h = arm64_home(say)?;
            c.args(["--no-daemon", "-PomarchyKmpHostArch=amd64"]).arg(format!("-Pkotlin.native.home={}", h.display()));
        }
        _ => bail!("linux x86_64 or aarch64 only"),
    }
    which("java").context("Gradle needs a JDK on the PATH (java)")?;
    c.arg("-I").arg(assets().join("kmp/ios-kmp.init.gradle")).arg(format!("-PomarchyKmpTarget={gt}"));
    c.arg(module.map(|m| format!("{m}:omarchyKmpFrameworks")).unwrap_or("omarchyKmpFrameworks".into())).current_dir(root);
    say(&format!("[kmp] Gradle: the klibs of the iOS framework and what it exports ({gt})"));
    let o = crate::cancel::output(c.stdin(std::process::Stdio::null())).context("running gradlew")?;
    String::from_utf8_lossy(&o.stderr).lines().for_each(&mut *say);
    anyhow::ensure!(o.status.success(), "Gradle failed, see above");
    let dump = String::from_utf8_lossy(&o.stdout);
    anyhow::ensure!(
        dump.lines().any(|l| l.starts_with("FRAMEWORK\t")),
        "no framework declared for {gt}{} (kotlin {{ {gt} {{ binaries.framework {{ }} }} }})",
        module.map(|m| format!(" in {m}")).unwrap_or_default()
    );
    for b in blocks(&dump) {
        link(&b, target, out, dynamic, xcframework, say)?;
    }
    Ok(())
}

/// The Gradle dump as one block a framework, from its VERSION line to the next one
fn blocks(dump: &str) -> Vec<String> {
    let mut blocks: Vec<String> = vec![];
    for l in dump.lines() {
        if l.starts_with("VERSION\t") {
            blocks.push(String::new());
        }
        if let Some(b) = blocks.last_mut() {
            b.push_str(l);
            b.push('\n');
        }
    }
    blocks
}

/// A block's FRAMEWORK line: (project path, build dir, base name, static)
fn framework_line(block: &str) -> Result<(&str, &str, &str, bool)> {
    let f: Vec<&str> = block.lines().find_map(|l| l.strip_prefix("FRAMEWORK\t")).context("no FRAMEWORK line in the Gradle dump")?.split('\t').collect();
    let [path, build, name, is_static] = f[..] else { bail!("a FRAMEWORK line of {} fields", f.len()) };
    Ok((path, build, name, is_static == "true"))
}

/// Links one framework (one block of the Gradle dump)
fn link(block: &str, target: &str, out: Option<&Path>, dynamic: bool, xcframework: bool, say: Say) -> Result<()> {
    let field = |k: &str| block.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('\t'));
    let mut version = field("VERSION").unwrap_or_default().to_string();
    let mut host = "linux_x64";
    if std::env::consts::ARCH == "aarch64" {
        let v = arm64_version();
        if version != v {
            say(&format!("[kmp] the project's Kotlin plugin is {version}; Kotlin/Native {v} (the aarch64 build) compiles and links"));
        }
        (version, host) = (v, "linux_arm64");
    }
    let (path, build, name, is_static) = framework_line(block)?;
    let out = out.map(Path::to_path_buf).unwrap_or_else(|| Path::new(build).join("omarchy-kmp").join(target));
    let bundle = sdk_bundle();
    let plat = if target == "ios_arm64" { "iPhoneOS" } else { "iPhoneSimulator" };
    let sdk = platform_sdk(&bundle, plat).with_context(|| format!("no {plat} SDK in {}: x86sim dev setup sdk", bundle.display()))?;
    let dist = distribution(&version, say)?;
    let data = data(&sdk, &bundle).with_context(|| format!("could not set up the compiler data in {}", cache().display()))?;
    let props = properties(&dist.join("konan/konan.properties"))?;
    let llvm = props.get(&format!("llvm.{host}.user")).cloned().unwrap_or_default();
    let ffi = props.get(&format!("libffiDir.{host}")).cloned().unwrap_or_default();
    let deps = data.join("dependencies");
    if host == "linux_arm64" {
        arm64_deps(&deps, &[&llvm, &ffi], say)?;
    } else {
        x64_deps(&deps, &props, &[&llvm, &ffi], say)?;
    }
    let overrides = format!(
        "llvmHome.macos_arm64={llvm};libffiDir.macos_arm64={ffi};dependencies.macos_arm64={llvm} {ffi};dependencies.macos_arm64-{target}=;targetToolchain.macos_arm64-{target}=omarchy-kmp-toolchain;additionalToolsDir.macos_arm64=omarchy-kmp-toolchain;targetSysRoot.{target}=omarchy-kmp-sdk"
    );
    let mut args = link_args(block);
    if is_static && !dynamic {
        args.push("-Xstatic-framework".into());
    }
    say(&format!("[kmp] {path}: {name}.framework for {target} (Kotlin/Native {version}, {}, several minutes)", sdk.file_name().unwrap().to_string_lossy()));
    std::fs::create_dir_all(&out)?;
    let _ = std::fs::remove_dir_all(out.join(format!("{name}.framework")));
    let log = out.join("kotlinc.log");
    let mut c = Command::new(dist.join("bin/kotlinc-native"));
    c.env("KONAN_USE_INTERNAL_SERVER", "1")
        // "arm64": Kotlin's name for an Apple-silicon host; the JDK's own foreign linker knows only "aarch64" and would
        // pick that ABI on this x86_64 JVM, so the compiler's base classes (Unsafe) are used, not its JDK 25+ ones (FFM)
        .args(["-Dos.name=Mac OS X", "-Dos.arch=arm64", "-Djdk.util.jar.enableMultiRelease=false"])
        .arg(format!("-Xoverride-konan-properties={overrides}"))
        .arg(format!("-Xkonan-data-dir={}", data.display()));
    c.args(["-opt", "-Xadd-light-debug=disable", "-produce", "framework", "-target", target, "-module-name", name, "-o"]).arg(out.join(name)).args(&args);
    let f = std::fs::File::create(&log)?;
    let ok = c.stdout(f.try_clone()?).stderr(f).stdin(std::process::Stdio::null()).status().is_ok_and(|s| s.success());
    if !ok {
        let t = std::fs::read_to_string(&log).unwrap_or_default();
        t.lines().filter(|l| !l.trim_start().starts_with("at ") && (l.to_lowercase().contains("error") || l.to_lowercase().contains("exception"))).take(20).for_each(&mut *say);
        bail!("the link failed, the whole output is in {}", log.display());
    }
    if let Some(res) = field("RESOURCES") {
        let to = out.join("compose-resources");
        let _ = std::fs::remove_dir_all(&to);
        if !Path::new(res).is_dir() || sh(Command::new("cp").arg("-r").arg(res).arg(&to)).is_err() {
            let _ = std::fs::remove_dir_all(&to);
            bail!("could not copy the Compose resources from {res}");
        }
        say(&format!("[kmp] Compose resources: {}, to copy into the .app as compose-resources/", to.display()));
    }
    say(&format!("[kmp] framework: {}/{name}.framework", out.display()));
    if xcframework {
        wrap(&out.join(format!("{name}.framework")), target, say)?;
    }
    Ok(())
}

/// <Name>.framework wrapped as <Name>.xcframework next to it (a SwiftPM .binaryTarget(path:)), with its target's
/// slice: ios-arm64, or ios-arm64-simulator (variant simulator)
fn wrap(framework: &Path, target: &str, say: Say) -> Result<()> {
    let (id, variant) = if target == "ios_arm64" { ("ios-arm64", None) } else { ("ios-arm64-simulator", Some("simulator")) };
    let name = framework.file_stem().unwrap().to_string_lossy().into_owned();
    let xc = framework.with_extension("xcframework");
    let _ = std::fs::remove_dir_all(&xc);
    let r = (|| -> Result<()> {
        std::fs::create_dir_all(xc.join(id))?;
        sh(Command::new("cp").arg("-a").arg(framework).arg(xc.join(id)))?;
        let mut lib: plist::Dictionary =
            [("LibraryIdentifier", id.to_string()), ("LibraryPath", format!("{name}.framework")), ("BinaryPath", format!("{name}.framework/{name}")), ("SupportedPlatform", "ios".into())]
                .into_iter()
                .map(|(k, v)| (k.to_string(), plist::Value::from(v)))
                .collect();
        lib.insert("SupportedArchitectures".into(), plist::Value::Array(vec!["arm64".into()]));
        if let Some(v) = variant {
            lib.insert("SupportedPlatformVariant".into(), v.into());
        }
        let d: plist::Dictionary =
            [("AvailableLibraries".to_string(), plist::Value::Array(vec![lib.into()])), ("CFBundlePackageType".into(), "XFWK".into()), ("XCFrameworkFormatVersion".into(), "1.0".into())]
                .into_iter()
                .collect();
        std::fs::write(xc.join("Info.plist"), super::xtool::xml(d.into())?)?;
        Ok(())
    })();
    if let Err(e) = r {
        let _ = std::fs::remove_dir_all(&xc);
        return Err(e.context(format!("could not write {}", xc.display())));
    }
    say(&format!("[kmp] xcframework: {}", xc.display()));
    Ok(())
}

// ------------------------------------------------------------------------------------------------ Xcode projects
//
// An Xcode project of a KMP app builds its framework in a script phase, `./gradlew :<module>:embedAndSignAppleFrameworkForXcode`,
// a task Gradle registers only on a Mac. The xcodebuild stand-in gives its build phases X86SIM_KMP_INIT and
// X86SIM_KMP_XCODE (`xcode_env`), and an init script in the Gradle user home's init.d applies ios-kmp.init.gradle in such
// a run only. That registers the task where Kotlin/Native left it out: it builds the framework's klibs and hands their
// dump to `x86sim tool kmp-xcode` (`xcode_main`), which does what the Kotlin Gradle plugin's task does on a Mac.

/// The init.d script: does nothing outside the xcodebuild stand-in's build phases
const INIT_D: &str = "// x86Sim (x86sim dev): in a build phase of its xcodebuild, registers the Kotlin Multiplatform task\n\
// embedAndSignAppleFrameworkForXcode, which Kotlin/Native leaves out on Linux. Does nothing in any other Gradle run.\n\
def script = System.getenv('X86SIM_KMP_INIT')\n\
if (script) apply from: script\n";

/// What the xcodebuild stand-in adds to its build phases' environment for KMP's script phase; the init.d script is
/// written into the Gradle user home (GRADLE_USER_HOME, or ~/.gradle) when missing
pub fn xcode_env() -> Result<Vec<(String, String)>> {
    let gradle = std::env::var_os("GRADLE_USER_HOME").filter(|h| !h.is_empty()).map(PathBuf::from).unwrap_or_else(|| home().join(".gradle"));
    let init = gradle.join("init.d/x86sim-kmp-xcode.gradle");
    if std::fs::read_to_string(&init).ok().as_deref() != Some(INIT_D) {
        std::fs::create_dir_all(init.parent().unwrap())?;
        std::fs::write(&init, INIT_D).with_context(|| format!("writing {}", init.display()))?;
    }
    let tool = super::super::tools::shim_path("kmp", "kmp-xcode").context("no kmp-xcode wrapper")?;
    Ok(vec![("X86SIM_KMP_INIT".into(), assets().join("kmp/ios-kmp.init.gradle").display().to_string()), ("X86SIM_KMP_XCODE".into(), tool.display().to_string())])
}

/// Where embedAndSignAppleFrameworkForXcode puts a framework (FRAMEWORK_SEARCH_PATHS of KMP's Xcode projects)
fn xcode_dir(build: &str, configuration: &str, sdk: &str) -> PathBuf {
    Path::new(build).join("xcode-frameworks").join(configuration).join(sdk)
}

/// The newest modification time under P
fn newest(p: &Path) -> Option<std::time::SystemTime> {
    let m = p.symlink_metadata().ok()?;
    let t = m.modified().ok();
    if !m.is_dir() {
        return t;
    }
    entries(p).iter().filter_map(|e| newest(e)).chain(t).max()
}

/// Whether OUT has NAME.framework linked from BLOCK (the dump it was linked from, kept next to it) and no input of it
/// changed since
fn linked(block: &str, out: &Path, name: &str) -> bool {
    let bin = out.join(format!("{name}.framework/{name}"));
    let (Ok(stamp), Some(t)) = (std::fs::read_to_string(out.join(format!(".{name}.kmp-inputs"))), newest(&bin)) else { return false };
    stamp == block
        && block.lines().filter_map(|l| l.split_once('\t')).filter(|(k, _)| matches!(*k, "INCLUDE" | "LIBRARY" | "EXPORT")).all(|(_, v)| newest(Path::new(v)).is_some_and(|m| m <= t))
}

/// `x86sim tool kmp-xcode DUMP`: embedAndSignAppleFrameworkForXcode in an Xcode script phase, from the dump of the
/// framework's inputs (ios-kmp.init.gradle). As the Kotlin Gradle plugin's task: each framework linked into
/// <build>/xcode-frameworks/$CONFIGURATION/$SDK_NAME (again only when an input changed); a dynamic one also copied
/// into the app's $FRAMEWORKS_FOLDER_PATH and signed with $EXPANDED_CODE_SIGN_IDENTITY; Compose resources copied into
/// the app's compose-resources/
pub fn xcode_main(argv: Vec<OsString>) -> Result<i32> {
    let args = super::super::tools::strings(argv);
    let [dump] = &args[..] else { bail!("usage: x86sim tool kmp-xcode DUMP (run by embedAndSignAppleFrameworkForXcode)") };
    let dump = std::fs::read_to_string(dump).with_context(|| format!("reading {dump}"))?;
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty()).with_context(|| format!("{k} is not set: embedAndSignAppleFrameworkForXcode runs in an Xcode build phase"));
    let target = match env("PLATFORM_NAME")?.as_str() {
        "iphonesimulator" => "ios_simulator_arm64",
        "iphoneos" => "ios_arm64",
        p => bail!("Kotlin Multiplatform frameworks link for iOS only, not {p}"),
    };
    let (configuration, sdk, products) = (env("CONFIGURATION")?, env("SDK_NAME")?, PathBuf::from(env("TARGET_BUILD_DIR")?));
    let say = &mut |l: &str| println!("{l}");
    for b in blocks(&dump) {
        let (_, build, name, is_static) = framework_line(&b)?;
        let out = xcode_dir(build, &configuration, &sdk);
        if linked(&b, &out, name) {
            say(&format!("[kmp] {}/{name}.framework is up to date", out.display()));
        } else {
            link(&b, target, Some(&out), false, false, say)?;
            std::fs::write(out.join(format!(".{name}.kmp-inputs")), &b)?;
        }
        if !is_static {
            let to = products.join(env("FRAMEWORKS_FOLDER_PATH")?);
            std::fs::create_dir_all(&to)?;
            let _ = std::fs::remove_dir_all(to.join(format!("{name}.framework")));
            sh(Command::new("cp").arg("-a").arg(out.join(format!("{name}.framework"))).arg(&to))?;
            if let Ok(id) = env("EXPANDED_CODE_SIGN_IDENTITY") {
                sh(Command::new("codesign").args(["--force", "--sign", &id, "--preserve-metadata=identifier,entitlements"]).arg(to.join(format!("{name}.framework"))))?;
            }
        }
        if let Some(res) = b.lines().find_map(|l| l.strip_prefix("RESOURCES\t")) {
            let to = products.join(env("CONTENTS_FOLDER_PATH")?).join("compose-resources");
            let _ = std::fs::remove_dir_all(&to);
            std::fs::create_dir_all(to.parent().unwrap())?;
            sh(Command::new("cp").arg("-r").arg(res).arg(&to)).with_context(|| format!("could not copy the Compose resources from {res}"))?;
            say(&format!("[kmp] Compose resources copied into {}", to.display()));
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fork's tests/kmp-framework rows 8, 10, 13: what reaches the compiler
    #[test]
    fn dump_to_args() {
        let b = "VERSION\t9.9.9\nFRAMEWORK\t:shared\t/b\tShared\tfalse\nINCLUDE\t/s.klib\nEXPORT\t/s.klib\nLIBRARY\t/k/klib/platform/ios_arm64/UIKit\nLIBRARY\t/deps/markdown.klib\nLIBRARY\t/k/klib/common/stdlib\nLIBRARY\t/g/annotations-23.0.0.jar\nBINOPT\tbundleId=app.repro.bundle\nLINKER\t-lsqlite3\n";
        let a = link_args(b).join(" ");
        assert_eq!(a, "-library /s.klib -Xinclude=/s.klib -Xexport-library=/s.klib -library /deps/markdown.klib -Xbinary=bundleId=app.repro.bundle -linker-option -lsqlite3");
    }

    #[test]
    fn sums_and_pins() {
        let s = parse_sums("abc  llvm-x.tar.gz\ndef *ffi-x.tar.gz\n");
        assert_eq!((s["llvm-x.tar.gz"].as_str(), s["ffi-x.tar.gz"].as_str()), ("abc", "def"));
        assert_eq!(pins::get("kmp_x64").sha256.len(), 3);
        assert!(pins::get("kmp_arm64").sha256.contains_key(&format!("kotlin-native-prebuilt-linux-aarch64-{}.tar.gz", pins::get("kmp_arm64").version)));
    }

    /// rows 6 and 7: the xcframework's slice and metadata; rows 1-3 / 14: a failed or mismatched download leaves nothing
    #[test]
    fn xcframework_and_fetch() {
        let tmp = std::env::temp_dir().join(format!("x86sim-kmp-{}", std::process::id()));
        let fw = tmp.join("Shared.framework");
        std::fs::create_dir_all(&fw).unwrap();
        std::fs::write(fw.join("Shared"), "bin").unwrap();
        wrap(&fw, "ios_simulator_arm64", &mut |_| {}).unwrap();
        let p = plist::Value::from_file(tmp.join("Shared.xcframework/Info.plist")).unwrap();
        let lib = p.as_dictionary().unwrap()["AvailableLibraries"].as_array().unwrap()[0].as_dictionary().unwrap().clone();
        assert_eq!(lib["LibraryIdentifier"].as_string(), Some("ios-arm64-simulator"));
        assert_eq!(lib["SupportedPlatformVariant"].as_string(), Some("simulator"));
        assert!(tmp.join("Shared.xcframework/ios-arm64-simulator/Shared.framework/Shared").is_file());
        std::fs::write(tmp.join("x.tar.gz"), "data").unwrap();
        let url = format!("file://{}", tmp.join("x.tar.gz").display());
        let e = fetch(&url, &tmp.join("dl"), &"0".repeat(64), "x.tar.gz", &mut |_| {}).unwrap_err().to_string();
        assert!(e.contains("x.tar.gz does not match its pinned checksum: expected 0000") && e.contains("got 3a6eb0790f39ac87"), "{e}");
        assert!(!tmp.join("dl").exists());
        assert!(fetch("file:///nonexistent/x", &tmp.join("dl"), "0", "x", &mut |_| {}).is_err());
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    /// KMP's Xcode script phase: two frameworks' blocks split from one dump, each one's xcode-frameworks dir, and a
    /// framework linked again only when its dump or an input (a file in a klib dir) changed
    #[test]
    fn xcode_frameworks_relink() {
        let tmp = std::env::temp_dir().join(format!("x86sim-kmp-xcode-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let klib = tmp.join("shared.klib");
        std::fs::create_dir_all(klib.join("default/linkdata")).unwrap();
        std::fs::write(klib.join("default/linkdata/a"), "x").unwrap();
        let b = tmp.join("build").display().to_string();
        let dump = format!("noise\nVERSION\t2.5.0\nFRAMEWORK\t:app:shared\t{b}\tshared\ttrue\nINCLUDE\t{}\nVERSION\t2.5.0\nFRAMEWORK\t:b\t/b\tB\tfalse\n", klib.display());
        let bl = blocks(&dump);
        assert_eq!(bl.len(), 2);
        assert_eq!(framework_line(&bl[0]).unwrap(), (":app:shared", b.as_str(), "shared", true));
        assert_eq!(framework_line(&bl[1]).unwrap().3, false);
        let out = xcode_dir(&b, "Debug", "iphonesimulator27.0");
        assert_eq!(out, tmp.join("build/xcode-frameworks/Debug/iphonesimulator27.0"));
        assert!(!linked(&bl[0], &out, "shared"));
        std::fs::create_dir_all(out.join("shared.framework")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(out.join("shared.framework/shared"), "bin").unwrap();
        std::fs::write(out.join(".shared.kmp-inputs"), &bl[0]).unwrap();
        assert!(linked(&bl[0], &out, "shared"));
        assert!(!linked(&bl[0].replace("2.5.0", "2.5.1"), &out, "shared"));
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(klib.join("default/linkdata/a"), "y").unwrap();
        assert!(!linked(&bl[0], &out, "shared"));
        std::fs::remove_dir_all(&tmp).unwrap();
    }
}
