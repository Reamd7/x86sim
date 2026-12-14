//! `x86sim tool manifest-swiftc` (SwiftPM's SWIFT_EXEC_MANIFEST while sweetpad builds): the swiftc that compiles
//! package manifests, with each manifest's source first made what Xcode evaluates.
//!
//! - Xcode evaluates every package manifest on a Mac, as macOS. Here SwiftPM compiles them for this Linux host, so
//!   `#if os(Linux)` / `canImport(Glibc)` branches pick another package graph than Xcode's (wordpress-rs: a
//!   systemLibrary at a Rust build path in place of its release xcframework; combine-schedulers: OpenCombine; nio and
//!   crypto: no privacy manifests). The platform conditions of `#if` / `#elseif` lines are decided for macOS: os(X)
//!   holds for macOS only, canImport(M) when the Darwin SDK's macOS SDK (or the manifest API) has M. `import Darwin`
//!   becomes `import Glibc`: the manifest still runs on this host.
//! - sweetpad's SweetPadPackages manifest (the Xcode project's package references) has each requirement's version as
//!   the project wrote it; Xcode takes "1.2" for 1.2.0, PackageDescription refuses it: padded to three components.
//!
//! - Manifests and package plugins are code for the machine SwiftPM runs on (SwiftPM compiles plugins with this
//!   compiler too): an SDKROOT naming a Darwin SDK is dropped. On a Mac a script phase's `swift package plugin` takes
//!   the macOS SDK it pins (WordPress's SwiftLint: SDKROOT=$(xcrun --sdk macosx --show-sdk-path)) or the build's own;
//!   here that SDK's headers would stand in for Glibc's.
//!
//! SwiftPM hands the compiler the manifest through a VFS overlay (the manifest's path mapped to its temp copy): that
//! copy is rewritten, so diagnostics keep the manifest's own path.
use crate::dev::tools::strings;
use anyhow::{Context, Result};
use regex_lite::{Captures, Regex};
use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

/// The swiftc SwiftPM would have run: a user's own SWIFT_EXEC_MANIFEST / SWIFT_EXEC (handed over by sweetpad::build_env)
fn real_swiftc() -> Option<PathBuf> {
    crate::dev::var("X86SIM_SWIFT_EXEC_MANIFEST").map(PathBuf::from).or_else(|| crate::dev::which("swiftc"))
}

/// Whether module M is one a manifest compiled on a Mac can import: the macOS SDK's, or one in the manifest API's
/// include dirs (PackageDescription)
fn mac_module(m: &str, sdk: &Path, includes: &[PathBuf]) -> bool {
    let m = m.split('.').next().unwrap_or(m);
    let swift = |d: &Path| d.join(format!("{m}.swiftmodule")).exists() || d.join(format!("{m}.swiftinterface")).exists();
    swift(&sdk.join("usr/lib/swift")) || sdk.join(format!("System/Library/Frameworks/{m}.framework")).exists() || includes.iter().any(|d| swift(d))
}

/// A manifest's source as on a Mac: platform conditions decided for macOS, Darwin imported as Glibc
pub fn as_macos(src: &str, has: &dyn Fn(&str) -> bool) -> String {
    static COND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*#\s*(?:if|elseif)\b").unwrap());
    static OS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bos\(\s*(\w+)\s*\)").unwrap());
    static CAN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bcanImport\(\s*([\w.]+)[^)]*\)").unwrap());
    static DARWIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\s*(?:@\w+\s+)*import\s+)Darwin(?:\.\w+)*\s*$").unwrap());
    let b = |t: bool| if t { "true" } else { "false" };
    let mut out: Vec<String> = vec![];
    for line in src.split('\n') {
        let l = if COND.is_match(line) {
            let l = OS.replace_all(line, |c: &Captures| b(matches!(&c[1], "macOS" | "OSX")).to_string());
            CAN.replace_all(&l, |c: &Captures| b(has(&c[1])).to_string()).into_owned()
        } else {
            DARWIN.replace(line, "${1}Glibc").into_owned()
        };
        out.push(l);
    }
    out.join("\n")
}

/// sweetpad's SweetPadPackages manifest with each requirement version of one or two components given three, as Xcode
/// reads them ("1.2" is 1.2.0)
pub fn padded_versions(src: &str) -> String {
    const V: &str = r#""(\d+(?:\.\d+)*)([-+][^"]*)?""#;
    static RANGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"{V}( ?\.\.< ?){V}")).unwrap());
    static REQ: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"((?:exact|from): ){V}")).unwrap());
    let v = |c: &Captures, i: usize| format!("\"{}{}{}\"", &c[i], ".0".repeat(2usize.saturating_sub(c[i].matches('.').count())), c.get(i + 1).map_or("", |m| m.as_str()));
    src.split('\n')
        .map(|l| match l.trim_start().starts_with(".package(url:") {
            true => {
                let l = RANGE.replace_all(l, |c: &Captures| format!("{}{}{}", v(c, 1), &c[3], v(c, 4)));
                REQ.replace_all(&l, |c: &Captures| format!("{}{}", &c[1], v(c, 2))).into_owned()
            }
            false => l.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// sweetpad's manifest for an Xcode target's build-tool plugins (ProjectPlugins/<hash>/Package.swift, a link farm of the
/// project's folder): each target's path is a folder of the project (often "."), its sources and resources the Xcode
/// target's. SwiftPM also takes every file there it processes on its own (asset catalogs, xibs, storyboards, .lproj
/// folders) that the manifest does not name, so another target's catalog joins this one ("multiple resources named
/// 'Assets.xcassets' in target 'Clendar'": the widget's Assets.xcassets beside the app's), where Xcode hands the plugin
/// the target's own files only. Each target gets every entry under its path it does not name excluded, so SwiftPM sees
/// the Xcode target's files and no others. DIR is the package's folder
pub fn project_plugin_excludes(src: &str, dir: &Path) -> String {
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(at) = rest.find(".target(") {
        let end = rest[at + 1..].find(".target(").map_or(rest.len(), |n| at + 1 + n);
        out.push_str(&rest[..at]);
        out.push_str(&target_excludes(&rest[at..end], dir));
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// One `.target(...)` of project_plugin_excludes (the text up to the next target)
fn target_excludes(t: &str, dir: &Path) -> String {
    let Some(path) = string_arg(t, "path:") else { return t.to_string() };
    let list = |key: &str| bracket_list(t, key).map(|(_, items)| items).unwrap_or_default();
    let declared: Vec<String> = [list("exclude:"), list("sources:"), list("resources:")].concat();
    let declared: Vec<&str> = declared.iter().map(|d| d.trim_end_matches('/')).collect();
    let mut more = vec![];
    undeclared(&dir.join(&path), "", &declared, 0, &mut more);
    if more.is_empty() {
        return t.to_string();
    }
    let quoted: String = more.iter().map(|m| format!("{}, ", swift_string(m))).collect();
    match bracket_list(t, "exclude:") {
        Some((open, _)) => format!("{}{quoted}{}", &t[..open + 1], &t[open + 1..]),
        None => {
            // after the path argument: exclude comes next in PackageDescription's order
            let p = t.find("path:").unwrap_or(0);
            let close = p + t[p..].find(',').unwrap_or(t.len() - p);
            format!("{}, exclude: [{}]{}", &t[..close], quoted.trim_end_matches(", "), &t[close..])
        }
    }
}

/// The entries under ROOT/REL that are no declared path and hold none (their paths relative to ROOT): files and
/// folders the target does not name. Hidden entries are left out (SwiftPM skips them)
fn undeclared(root: &Path, rel: &str, declared: &[&str], depth: usize, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(root.join(rel)) else { return };
    let mut names: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with('.')).collect();
    names.sort();
    for n in names {
        let p = if rel.is_empty() { n } else { format!("{rel}/{n}") };
        if p == "Package.swift" || declared.iter().any(|d| *d == p || p.starts_with(&format!("{d}/"))) {
            continue;
        }
        let holds = declared.iter().any(|d| d.starts_with(&format!("{p}/")));
        // a link farm's folders are links: followed (metadata), at most a few levels (a link loop)
        if holds && depth < 32 && std::fs::metadata(root.join(&p)).is_ok_and(|m| m.is_dir()) {
            undeclared(root, &p, declared, depth + 1, out);
        } else if !holds {
            out.push(p);
        }
    }
}

/// The string literal after KEY (`path: "x"`), unescaped
fn string_arg(t: &str, key: &str) -> Option<String> {
    let at = t.find(key)? + key.len();
    let s = t[at..].trim_start();
    s.starts_with('"').then(|| literal(s).map(|(v, _)| v))?
}

/// A Swift string literal at the start of S: its value and the byte length it takes
fn literal(s: &str) -> Option<(String, usize)> {
    let mut v = String::new();
    let mut it = s.char_indices().skip(1);
    while let Some((i, c)) = it.next() {
        match c {
            '"' => return Some((v, i + 1)),
            '\\' => v.push(it.next()?.1),
            c => v.push(c),
        }
    }
    None
}

/// The list after KEY (`exclude: [...]`): the offset of its `[` in T and each string literal in it
fn bracket_list(t: &str, key: &str) -> Option<(usize, Vec<String>)> {
    let k = t.find(key)?;
    let open = k + key.len() + t[k + key.len()..].find('[')?;
    if !t[k + key.len()..open].trim().is_empty() {
        return None;
    }
    let mut items = vec![];
    let mut i = open + 1;
    while i < t.len() {
        match t.as_bytes()[i] {
            b']' => return Some((open, items)),
            b'"' => {
                let (v, n) = literal(&t[i..])?;
                items.push(v);
                i += n;
            }
            _ => i += 1,
        }
    }
    None
}

/// S as a Swift string literal
fn swift_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Whether DIR is an Apple platform SDK (its SDKSettings)
fn darwin_sdk(dir: &Path) -> bool {
    dir.join("SDKSettings.json").is_file() || dir.join("SDKSettings.plist").is_file()
}

pub fn main(argv: Vec<OsString>) -> Result<i32> {
    let args = strings(argv);
    let Some(swiftc) = real_swiftc() else {
        eprintln!("manifest-swiftc: no swiftc on PATH");
        return Ok(127);
    };
    let sdk = crate::dev::sdk_path(&super::sweetpad::sdk_bundle()?, "MacOSX");
    let includes: Vec<PathBuf> = args.windows(2).filter(|w| w[0] == "-I").map(|w| PathBuf::from(&w[1])).collect();
    let has = |m: &str| mac_module(m, &sdk, &includes);
    for o in args.windows(2).filter(|w| w[0] == "-vfsoverlay").map(|w| &w[1]) {
        let doc: serde_json::Value = serde_json::from_slice(&std::fs::read(o).with_context(|| o.clone())?)?;
        for r in doc["roots"].as_array().into_iter().flatten().filter(|r| r["type"] == "file") {
            let (Some(name), Some(file)) = (r["name"].as_str(), r["external-contents"].as_str()) else { continue };
            let Ok(src) = std::fs::read_to_string(file) else { continue };
            let mut new = as_macos(&src, &has);
            if name.ends_with("/SweetPad/SweetPadPackages/Package.swift") {
                new = padded_versions(&new);
            }
            let pkg = Path::new(name).parent();
            if name.ends_with("/Package.swift") && pkg.and_then(Path::parent).is_some_and(|d| d.ends_with("SweetPad/ProjectPlugins")) {
                new = project_plugin_excludes(&new, pkg.unwrap_or(Path::new("/")));
            }
            if new != src {
                std::fs::write(file, new).with_context(|| file.to_string())?;
            }
        }
    }
    let mut cmd = Command::new(&swiftc);
    if crate::dev::var("SDKROOT").is_some_and(|s| darwin_sdk(Path::new(&s))) {
        cmd.env_remove("SDKROOT");
    }
    let e = cmd.args(&args).exec();
    anyhow::bail!("{}: {e}", swiftc.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_conditions_decided_for_macos() {
        let src = "import PackageDescription\n#if canImport(Darwin)\nimport Darwin.C\n#elseif canImport(Glibc)\nimport Glibc\n#endif\n\
                   #if os(Linux)\nlet t = 1\n#elseif os(macOS) || os(Windows)\nlet t = 2\n#endif\n#if !canImport(Darwin) && canImport(Compression, _version: 1)\n#endif\nlet s = \"os(Linux)\"";
        let has = |m: &str| matches!(m, "Darwin" | "Compression" | "PackageDescription");
        let want = "import PackageDescription\n#if true\nimport Glibc\n#elseif false\nimport Glibc\n#endif\n\
                    #if false\nlet t = 1\n#elseif true || false\nlet t = 2\n#endif\n#if !true && true\n#endif\nlet s = \"os(Linux)\"";
        assert_eq!(as_macos(src, &has), want);
    }

    #[test]
    fn darwin_sdks_known_by_their_settings() {
        let d = std::env::temp_dir().join(format!("x86sim-sdkroot-{}", std::process::id()));
        std::fs::create_dir_all(d.join("MacOSX.sdk")).unwrap();
        std::fs::write(d.join("MacOSX.sdk/SDKSettings.json"), "{}").unwrap();
        assert!(darwin_sdk(&d.join("MacOSX.sdk")));
        assert!(!darwin_sdk(&d));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn project_plugin_targets_take_their_own_files() {
        let d = std::env::temp_dir().join(format!("x86sim-projplugins-{}", std::process::id()));
        for f in ["App/Resources/Assets.xcassets/Contents.json", "App/Main.swift", "App/Old.xib", "Widget/Assets.xcassets/Contents.json", "Widget/W.swift", "Widget/de.lproj/W.strings", "README.md", ".hidden"] {
            std::fs::create_dir_all(d.join(f).parent().unwrap()).unwrap();
            std::fs::write(d.join(f), "").unwrap();
        }
        let src = "    targets: [\n        .target(\n            name: \"App\", path: \".\", exclude: [\"README.md\"], sources: [\"App/Main.swift\", \"Widget/W.swift\"],\n            \
                   resources: [.copy(\"App/Resources/Assets.xcassets\")], plugins: []\n        ),\n        .target(name: \"B\", path: \"Widget\", sources: [\"W.swift\"])\n    ]";
        let want = "    targets: [\n        .target(\n            name: \"App\", path: \".\", exclude: [\"App/Old.xib\", \"Widget/Assets.xcassets\", \"Widget/de.lproj\", \"README.md\"], sources: [\"App/Main.swift\", \"Widget/W.swift\"],\n            \
                    resources: [.copy(\"App/Resources/Assets.xcassets\")], plugins: []\n        ),\n        .target(name: \"B\", path: \"Widget\", exclude: [\"Assets.xcassets\", \"de.lproj\"], sources: [\"W.swift\"])\n    ]";
        assert_eq!(project_plugin_excludes(src, &d), want);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn sweetpad_requirements_padded() {
        let src = "        .package(path: \"/p/1.2\"),\n        .package(url: \"https://h/x\", exact: \"1.2\"),\n        .package(url: \"https://h/y\", from: \"3\"),\n        \
                   .package(url: \"https://h/z\", .upToNextMinor(from: \"1.2-beta.1\")),\n        .package(url: \"https://h/r\", \"1.2\"..<\"2\"),\n        \
                   .package(url: \"https://h/b\", branch: \"1.2\"),\n        .package(url: \"https://h/k\", exact: \"1.2.3\"),\nlet v = \"1.2\"";
        let want = "        .package(path: \"/p/1.2\"),\n        .package(url: \"https://h/x\", exact: \"1.2.0\"),\n        .package(url: \"https://h/y\", from: \"3.0.0\"),\n        \
                    .package(url: \"https://h/z\", .upToNextMinor(from: \"1.2.0-beta.1\")),\n        .package(url: \"https://h/r\", \"1.2.0\"..<\"2.0.0\"),\n        \
                    .package(url: \"https://h/b\", branch: \"1.2\"),\n        .package(url: \"https://h/k\", exact: \"1.2.3\"),\nlet v = \"1.2\"";
        assert_eq!(padded_versions(src), want);
    }
}
