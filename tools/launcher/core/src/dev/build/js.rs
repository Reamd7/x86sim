//! An app's JavaScript as Node and its package managers see it: its lock file and package manager, the workspace (a
//! monorepo) it is a member of, the Node and package manager it pins (Js), its node_modules and the packages Node finds
//! from it. For every JavaScript app's build: React Native and Expo (pods.rs), Capacitor, Cordova and NativeScript
//! (shells.rs).
use super::{titled, Say};
use crate::dev::command;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// The app's lock file: (its directory, the package manager it is of). An app in a workspace (a monorepo) has none of
/// its own: the workspace's is in its root, and the packages are often all in the root's node_modules too. So the
/// nearest one in the app's scope: its own, or the root's of a workspace it is a member of. Any other package.json above
/// is not the app's: a stray ~/package.json with its lock file and node_modules (an `npm install` run in the home
/// directory), or a repository's root whose workspaces do not list the app (an example/ app next to packages/*), must
/// not stand in for the app's install
fn lock(d: &Path) -> Option<(&Path, &'static str)> {
    scope(d).find_map(|a| {
        let has = |f: &str| a.join(f).exists();
        let pm = if has("yarn.lock") {
            "yarn"
        } else if has("pnpm-lock.yaml") {
            "pnpm"
        } else if has("bun.lock") || has("bun.lockb") {
            "bun"
        } else if has("package-lock.json") {
            "npm"
        } else {
            return None;
        };
        Some((a, pm))
    })
}

/// Where the app's install is decided: its directory, then each directory above it that is the root of a JavaScript
/// workspace the app is a member of (its path from there matches the root's workspace globs, as npm, yarn, bun and pnpm
/// decide)
fn scope(d: &Path) -> impl Iterator<Item = &Path> {
    d.ancestors().filter(move |a| *a == d || d.strip_prefix(a).is_ok_and(|rel| member(&workspace_globs(a), rel)))
}

/// A directory's workspace globs: package.json's "workspaces" (npm, yarn and bun: a list, or {"packages": [...]}) and
/// pnpm-workspace.yaml's "packages"; none when it is no workspace's root
fn workspace_globs(a: &Path) -> Vec<String> {
    let j = std::fs::read(a.join("package.json")).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).unwrap_or_default();
    let w = &j["workspaces"];
    let mut globs: Vec<String> = w.get("packages").unwrap_or(w).as_array().into_iter().flatten().filter_map(|g| g.as_str().map(String::from)).collect();
    globs.extend(std::fs::read_to_string(a.join("pnpm-workspace.yaml")).map(|y| pnpm_packages(&y)).unwrap_or_default());
    globs
}

/// pnpm-workspace.yaml's "packages": a block list (`- 'packages/*'`) or a flow one (`['packages/*']`)
fn pnpm_packages(yaml: &str) -> Vec<String> {
    let unquote = |s: &str| s.trim().trim_matches(|c| c == '\'' || c == '"').to_string();
    let mut lines = yaml.lines().map(|l| l.split(" #").next().unwrap_or(l)).skip_while(|l| !l.starts_with("packages:"));
    let Some(first) = lines.next() else { return vec![] };
    if let Some(flow) = first["packages:".len()..].trim().strip_prefix('[') {
        return flow.trim_end_matches(']').split(',').map(unquote).filter(|g| !g.is_empty()).collect();
    }
    lines
        .take_while(|l| l.trim().is_empty() || l.trim_start().starts_with('#') || l.starts_with([' ', '\t', '-']))
        .filter_map(|l| l.trim().strip_prefix('-'))
        .map(unquote)
        .filter(|g| !g.is_empty())
        .collect()
}

/// Whether REL (a directory's path from a workspace root) is a member by the root's GLOBS: one matches it and none of
/// the "!" ones does
fn member(globs: &[String], rel: &Path) -> bool {
    let rel: Vec<&str> = rel.iter().filter_map(|s| s.to_str()).collect();
    let hit = |g: &str| crate::dev::glob::path_matches(g, &rel);
    globs.iter().any(|g| !g.starts_with('!') && hit(g)) && !globs.iter().any(|g| g.strip_prefix('!').is_some_and(hit))
}

/// The JavaScript package manager the app uses (its lock file, or its workspace's)
pub fn package_manager(d: &Path) -> &'static str {
    lock(d).map_or("npm", |l| l.1)
}

/// The Node a project pins (.nvmrc / .node-version in its directory or above, as nvm and fnm look): (version, file)
pub fn node_pin(d: &Path) -> Option<(String, PathBuf)> {
    d.ancestors().flat_map(|a| [a.join(".nvmrc"), a.join(".node-version")]).find_map(|f| {
        let v = std::fs::read_to_string(&f).ok()?.lines().next()?.trim().trim_start_matches('v').to_string();
        (!v.is_empty()).then_some((v, f))
    })
}

/// The package manager a project pins in package.json (`packageManager`, else `devEngines.packageManager`): its name.
/// The app's own pin, else its workspace root's (as its lock file: scope)
pub fn pm_pin(d: &Path) -> Option<String> {
    scope(d).find_map(|a| {
        let j: serde_json::Value = serde_json::from_slice(&std::fs::read(a.join("package.json")).ok()?).ok()?;
        let dev = &j["devEngines"]["packageManager"];
        let name = j["packageManager"].as_str().and_then(|p| p.split('@').next()).or_else(|| dev.get(0).unwrap_or(dev)["name"].as_str())?;
        Some(name.to_string()).filter(|n| !n.is_empty())
    })
}

/// Whether node --version's V (v24.15.0) is the pinned PIN (24.15.0, 24.15 or 24)
fn node_is(v: &str, pin: &str) -> bool {
    let v: Vec<&str> = v.trim().trim_start_matches('v').split('.').collect();
    let p: Vec<&str> = pin.split('.').collect();
    p.len() <= v.len() && p.iter().zip(&v).all(|(a, b)| a == b)
}

/// What runs an app's JavaScript tools, as on a Mac with the project's own versions: the Node it pins (on PATH when that
/// is the one, else mise's install of it) and the package manager package.json pins, run by Corepack (which downloads
/// and runs the pinned version) when that is pnpm or yarn, else the one its lock file names
pub struct Js {
    path: Vec<PathBuf>,
    pub pm: String,
}

impl Js {
    pub fn of(d: &Path) -> Result<Js> {
        let mut path = vec![];
        if let Some((pin, file)) = node_pin(d) {
            let on_path = crate::dev::which("node").and_then(|n| crate::dev::output(&n, &["--version"]));
            if !on_path.is_some_and(|v| node_is(&v, &pin)) {
                let mise = crate::dev::which("mise").and_then(|m| crate::dev::output(&m, &["where", &format!("node@{pin}")]));
                let bin = mise.map(|w| PathBuf::from(w.trim()).join("bin")).filter(|b| b.join("node").is_file());
                path.push(bin.with_context(|| format!("{} pins Node {pin}, which is not installed: mise install node@{pin}", file.display()))?);
            }
        }
        // Corepack runs pnpm and yarn; npm comes with Node, bun is its own (its pin counts without a bun.lock too)
        let pin = pm_pin(d);
        let Some(pm) = pin.clone().filter(|p| p == "pnpm" || p == "yarn") else { return Ok(Js { path, pm: pin.filter(|p| p == "bun").unwrap_or_else(|| package_manager(d).into()) }) };
        let shims = crate::dev::work_dir().join("corepack");
        std::fs::create_dir_all(&shims)?;
        let mut js = Js { path, pm };
        let mut c = js.cmd("corepack");
        c.args(["enable", "--install-directory"]).arg(&shims).arg(&js.pm).stdin(std::process::Stdio::null());
        let ok = c.output().is_ok_and(|o| o.status.success());
        anyhow::ensure!(ok, "{}: package.json pins {}, run by Corepack, which this Node lacks (Node 25 and later ship without it): npm install -g corepack", d.display(), js.pm);
        js.path.insert(0, shims);
        Ok(js)
    }

    /// The pinned tools first on C's PATH; Corepack downloads without asking. sharp (image processing, in many apps'
    /// dev dependencies) installs its prebuilt binary, as on a Mac, even where this host has a libvips of its own: with
    /// one, sharp's install compiles itself against it instead, which fails when the host's libvips or Node is newer
    /// than that sharp knows (Joplin's sharp 0.34.3 against libvips 8.18: "'NewOrCopy' is not a member of
    /// 'Napi::Buffer<char>'"). A user's own SHARP_IGNORE_GLOBAL_LIBVIPS is kept
    pub fn apply(&self, c: &mut std::process::Command) {
        super::path_first(c, &self.path);
        c.env("COREPACK_ENABLE_DOWNLOAD_PROMPT", "0");
        if std::env::var_os("SHARP_IGNORE_GLOBAL_LIBVIPS").is_none() {
            c.env("SHARP_IGNORE_GLOBAL_LIBVIPS", "1");
        }
    }

    pub fn cmd(&self, prog: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
        let mut c = command(prog);
        self.apply(&mut c);
        c
    }
}

/// `PM install` when the app has no node_modules: none of its own and none in its workspace's root (where a workspace's
/// install puts the packages; the app's directory then often has none)
pub fn node_modules(d: &Path, say: Say) -> Result<Js> {
    let js = Js::of(d)?;
    let root = lock(d).map_or(d, |l| l.0);
    if !d.join("node_modules").is_dir() && !root.join("node_modules").is_dir() {
        let mut c = js.cmd(&js.pm);
        // without the package manager's update notice and Node's deprecation warnings (pnpm 9 on Node 26: DEP0169)
        c.arg("install").current_dir(d).env("npm_config_update_notifier", "false").env("NODE_NO_WARNINGS", "1");
        titled(c, &format!("{} install", js.pm), say)?;
    }
    Ok(js)
}

/// FILE of an installed package (react-native/package.json) as Node finds it from D: in the node_modules of D or of the
/// nearest directory above that has it (an app in a workspace often has its packages in the root's)
pub fn node_module(d: &Path, file: &str) -> Option<PathBuf> {
    d.ancestors().filter(|a| a.file_name().is_none_or(|n| n != "node_modules")).map(|a| a.join("node_modules").join(file)).find(|f| f.exists())
}

#[cfg(test)]
mod tests {
    #[test]
    fn pins() {
        let t = crate::aot::scratch().join(format!("jspin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let app = t.join("repo/app");
        std::fs::create_dir_all(&app).unwrap();
        // the nearest pin wins; nvm's leading v goes
        std::fs::write(t.join("repo/.node-version"), "22\n").unwrap();
        assert_eq!(super::node_pin(&app), Some(("22".into(), t.join("repo/.node-version"))));
        std::fs::write(app.join(".nvmrc"), "v24.15.0\n").unwrap();
        assert_eq!(super::node_pin(&app).unwrap().0, "24.15.0");
        assert!(super::node_is("v24.15.0\n", "24.15.0") && super::node_is("v24.15.0", "24") && !super::node_is("v26.13.1", "24"));
        assert!(!super::node_is("v24.1.0", "24.15"));
        // packageManager (Corepack's field), else devEngines (one or a list)
        assert_eq!(super::pm_pin(&app), None);
        std::fs::write(app.join("package.json"), r#"{"devEngines": {"packageManager": {"name": "pnpm", "version": "12.16.1"}}}"#).unwrap();
        assert_eq!(super::pm_pin(&app).as_deref(), Some("pnpm"));
        std::fs::write(app.join("package.json"), r#"{"devEngines": {"packageManager": [{"name": "bun"}]}}"#).unwrap();
        assert_eq!(super::pm_pin(&app).as_deref(), Some("bun"));
        // a bun pin without bun.lock runs bun, not npm (#461)
        let bun = t.join("bun");
        std::fs::create_dir_all(&bun).unwrap();
        std::fs::write(bun.join("package.json"), r#"{"packageManager": "bun@1.3.0"}"#).unwrap();
        assert_eq!(super::Js::of(&bun).unwrap().pm, "bun");
        std::fs::write(app.join("package.json"), r#"{"packageManager": "yarn@4.5.0+sha512.abc"}"#).unwrap();
        assert_eq!(super::pm_pin(&app).as_deref(), Some("yarn"));
        std::fs::remove_dir_all(&t).unwrap();
    }

    #[test]
    fn workspace() {
        let t = crate::aot::scratch().join(format!("jsws-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let (root, app) = (t.join("repo"), t.join("repo/packages/app"));
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(root.join("package.json"), r#"{"workspaces": ["packages/*"]}"#).unwrap();
        std::fs::write(app.join("package.json"), "{}").unwrap();
        // the workspace's lock file, in its root
        std::fs::write(root.join("bun.lock"), "").unwrap();
        assert_eq!(super::lock(&app), Some((root.as_path(), "bun")));
        assert_eq!(super::package_manager(&app), "bun");
        // the app's own, nearer, wins
        std::fs::write(app.join("package-lock.json"), "{}").unwrap();
        assert_eq!(super::lock(&app), Some((app.as_path(), "npm")));
        std::fs::write(app.join("yarn.lock"), "").unwrap();
        assert_eq!(super::package_manager(&app), "yarn");
        std::fs::remove_file(app.join("package-lock.json")).unwrap();
        std::fs::remove_file(app.join("yarn.lock")).unwrap();
        // a lock file above in a package that is no workspace root (a stray ~/package.json) is not the app's
        std::fs::write(root.join("package.json"), "{}").unwrap();
        assert_eq!(super::lock(&app), None);
        assert_eq!(super::package_manager(&app), "npm");
        // pnpm's workspace root
        std::fs::write(root.join("pnpm-workspace.yaml"), "packages: ['packages/*']\n").unwrap();
        assert_eq!(super::lock(&app), Some((root.as_path(), "bun")));
        std::fs::remove_file(root.join("pnpm-workspace.yaml")).unwrap();
        // a lock file in a directory above that is no package is not the app's
        std::fs::remove_file(root.join("package.json")).unwrap();
        assert_ne!(super::package_manager(&app), "bun");
        std::fs::remove_dir_all(&t).unwrap();
    }

    /// An app is in a workspace only when the root's globs list it: an example/ app beside packages/* has its own
    /// install, lock file and pin
    #[test]
    fn workspace_members() {
        let t = crate::aot::scratch().join(format!("jsmember-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let (root, member, example) = (t.join("repo"), t.join("repo/packages/app"), t.join("repo/example"));
        for d in [&member, &example] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("package.json"), "{}").unwrap();
        }
        std::fs::write(root.join("bun.lock"), "").unwrap();
        for ws in [r#"{"workspaces": ["packages/*"], "packageManager": "pnpm@9.1.0"}"#, r#"{"workspaces": {"packages": ["./packages/*"], "nohoist": ["**"]}, "packageManager": "pnpm@9.1.0"}"#] {
            std::fs::write(root.join("package.json"), ws).unwrap();
            assert_eq!(super::lock(&member), Some((root.as_path(), "bun")), "{ws}");
            assert_eq!(super::lock(&example), None, "{ws}");
            assert_eq!(super::pm_pin(&member).as_deref(), Some("pnpm"));
            assert_eq!(super::pm_pin(&example), None);
        }
        // the app's own pin wins over its root's
        std::fs::write(member.join("package.json"), r#"{"packageManager": "yarn@4.5.0"}"#).unwrap();
        assert_eq!(super::pm_pin(&member).as_deref(), Some("yarn"));
        // pnpm's, block or flow, with its other settings and comments; "!" globs leave a directory out
        std::fs::write(root.join("package.json"), "{}").unwrap();
        for yaml in ["catalog:\n  react: ^19\npackages:\n  # the apps\n  - 'packages/*'\n  - \"!**/test/**\"\nonlyBuiltDependencies: []\n", "packages: [packages/*, '!**/test/**']\n"] {
            std::fs::write(root.join("pnpm-workspace.yaml"), yaml).unwrap();
            assert_eq!(super::workspace_globs(&root), ["packages/*", "!**/test/**"], "{yaml}");
            assert_eq!(super::lock(&member), Some((root.as_path(), "bun")));
            assert_eq!(super::lock(&example), None);
        }
        assert!(!super::member(&super::workspace_globs(&root), std::path::Path::new("packages/test")));
        // ** reaches any depth, * one part
        let globs = ["apps/**".to_string(), "libs/*-ui".into()];
        for (rel, is) in [("apps/a/b", true), ("apps", true), ("libs/web-ui", true), ("libs/web-ui/x", false), ("libs/web", false), ("example", false)] {
            assert_eq!(super::member(&globs, std::path::Path::new(rel)), is, "{rel}");
        }
        // Node's lookup: the nearest node_modules with the package, never node_modules/node_modules
        assert_eq!(super::node_module(&example, "hermes-compiler/package.json"), None);
        std::fs::create_dir_all(root.join("node_modules/hermes-compiler")).unwrap();
        std::fs::write(root.join("node_modules/hermes-compiler/package.json"), "{}").unwrap();
        assert_eq!(super::node_module(&member, "hermes-compiler/package.json"), Some(root.join("node_modules/hermes-compiler/package.json")));
        std::fs::create_dir_all(member.join("node_modules/hermes-compiler")).unwrap();
        std::fs::write(member.join("node_modules/hermes-compiler/package.json"), "{}").unwrap();
        assert_eq!(super::node_module(&member, "hermes-compiler/package.json"), Some(member.join("node_modules/hermes-compiler/package.json")));
        assert_eq!(super::node_module(&root.join("node_modules/x"), "y"), None);
        std::fs::remove_dir_all(&t).unwrap();
    }
}
