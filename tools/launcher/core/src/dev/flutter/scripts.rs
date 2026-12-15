//! The Runner target's shell script phases the app added (a GoogleService-Info.plist copied per flavor, and the like),
//! run on the bundle the Linux build assembles, after its resources and before it is signed, in the target's order.
//! Each runs as xcbuild runs a phase (its step file, `x86sim tool xcbuild step FILE`), with the Runner's settings in its
//! environment and the product settings pointing at the bundle (BUILT_PRODUCTS_DIR/FULL_PRODUCT_NAME is Runner.app).
//! Skipped: phases that run only when installing (runOnlyForDeploymentPostprocessing), Flutter's own (the script
//! calls xcode_backend.sh: the build does their work) and CocoaPods' (named "[CP] ..." or, a pod's own
//! script_phase, "[CP-User] ...": the build installs and embeds the pods itself, and there is no PODS_ROOT).
use super::settings::{self, Settings};
use crate::dev::convert::{ids, nz};
use crate::dev::pbxproj;
use anyhow::Result;
use indexmap::IndexMap;
use std::path::{Path, PathBuf};

/// The build the phases run in
pub struct Build<'a> {
    pub bundle: &'a Path,
    pub sdk: &'a Path,
    pub simulator: bool,
    pub flutter_root: &'a Path,
    pub bundle_id: &'a str,
    pub min_ios: &'a str,
}

/// One script phase of the Runner: the step file that runs it, or why it is skipped
pub struct Phase {
    pub name: String,
    pub run: std::result::Result<PathBuf, &'static str>,
}

fn skip(ph: &plist::Dictionary) -> Option<&'static str> {
    if pbxproj::str(ph, "runOnlyForDeploymentPostprocessing") == Some("1") {
        Some("runs only when installing")
    } else if pbxproj::str(ph, "shellScript").unwrap_or_default().contains("xcode_backend.sh") {
        Some("Flutter's own phase; this build does its work")
    } else if pbxproj::str(ph, "name").is_some_and(|n| n.starts_with("[CP]") || n.starts_with("[CP-")) {
        Some("CocoaPods' phase; this build installs and embeds the pods itself")
    } else {
        None
    }
}

/// The settings Xcode derives for the product, describing the bundle B assembles
fn product_vars(b: &Build) -> Vec<(&'static str, String)> {
    let dir = b.bundle.parent().unwrap_or(Path::new("/")).to_string_lossy().into_owned();
    let (platform, effective) = if b.simulator { ("iphonesimulator", "-iphonesimulator") } else { ("iphoneos", "-iphoneos") };
    let app = "Runner.app";
    vec![
        ("ACTION", "build".into()),
        ("ARCHS", "arm64".into()),
        ("CURRENT_ARCH", "arm64".into()),
        ("PLATFORM_NAME", platform.into()),
        ("EFFECTIVE_PLATFORM_NAME", effective.into()),
        ("SDK_NAME", platform.into()),
        ("SDKROOT", b.sdk.to_string_lossy().into_owned()),
        ("BUILT_PRODUCTS_DIR", dir.clone()),
        ("TARGET_BUILD_DIR", dir.clone()),
        ("CONFIGURATION_BUILD_DIR", dir),
        ("CODESIGNING_FOLDER_PATH", b.bundle.to_string_lossy().into_owned()),
        ("PRODUCT_NAME", "Runner".into()),
        ("FULL_PRODUCT_NAME", app.into()),
        ("WRAPPER_NAME", app.into()),
        ("WRAPPER_EXTENSION", "app".into()),
        ("CONTENTS_FOLDER_PATH", app.into()),
        ("UNLOCALIZED_RESOURCES_FOLDER_PATH", app.into()),
        ("EXECUTABLE_FOLDER_PATH", app.into()),
        ("EXECUTABLE_NAME", "Runner".into()),
        ("EXECUTABLE_PATH", format!("{app}/Runner")),
        ("INFOPLIST_PATH", format!("{app}/Info.plist")),
        ("FRAMEWORKS_FOLDER_PATH", format!("{app}/Frameworks")),
        ("PLUGINS_FOLDER_PATH", format!("{app}/PlugIns")),
        ("PROJECT_NAME", "Runner".into()),
        ("TARGETNAME", "Runner".into()),
        ("FLUTTER_ROOT", b.flutter_root.to_string_lossy().into_owned()),
        ("PRODUCT_BUNDLE_IDENTIFIER", b.bundle_id.into()),
        ("IPHONEOS_DEPLOYMENT_TARGET", b.min_ios.into()),
    ]
}

/// The Runner's settings with the product's on top, expanded (an unset reference is empty, as in Xcode)
fn environment(ios: &Path, st: &Settings, b: &Build, work: &Path) -> IndexMap<String, String> {
    let mut over: IndexMap<String, String> = product_vars(b).into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    let tmp = work.to_string_lossy().into_owned();
    for k in ["TARGET_TEMP_DIR", "DERIVED_FILE_DIR", "TEMP_DIR"] {
        over.insert(k.into(), tmp.clone());
    }
    over.insert("PROJECT_FILE_PATH".into(), ios.join("Runner.xcodeproj").to_string_lossy().into_owned());
    over.insert("SOURCE_ROOT".into(), st.raw("SRCROOT").unwrap_or_default());
    let mut env: IndexMap<String, String> = st.names().into_iter().filter(|k| !over.contains_key(k)).map(|k| (k, String::new())).collect();
    env.extend(over.clone());
    let lookup = |name: &str| over.get(name).cloned().or_else(|| st.raw(name)).unwrap_or_default();
    let keys: Vec<String> = env.keys().cloned().collect();
    for k in keys {
        let v = settings::expand(&lookup(&k), &mut |n| Ok(if n == k { String::new() } else { lookup(n) })).unwrap_or_default();
        env.insert(k, v);
    }
    env
}

/// The Runner's script phases in its order, a step file and the environment file written in WORK for each one that
/// runs. PATH: the build's.
pub fn prepare(ios: &Path, st: &Settings, b: &Build, work: &Path, path: &str, sdk_bundle: &Path) -> Result<Vec<Phase>> {
    let gen = settings::generator(ios, Some("Runner"))?;
    let (_, target) = gen.pick_target()?;
    std::fs::create_dir_all(work)?;
    let env = environment(ios, st, b, work);
    let env_file = work.join("env.sh");
    std::fs::write(&env_file, crate::dev::xcbuild::script_env(env.clone(), path, &sdk_bundle.to_string_lossy()))?;
    let vars: std::collections::HashMap<&str, &str> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let mut out = vec![];
    for id in ids(target, "buildPhases") {
        let ph = gen.obj(id);
        if pbxproj::str(ph, "isa") != Some("PBXShellScriptBuildPhase") {
            continue;
        }
        let name = nz(ph, "name").unwrap_or("Run Script").to_string();
        if let Some(why) = skip(ph) {
            out.push(Phase { name, run: Err(why) });
            continue;
        }
        let paths = |k: &str| ids(ph, k).into_iter().map(|x| super::package::expand(x, &vars)).collect::<Vec<_>>();
        let step = crate::dev::xcbuild::Step::Script {
            script: pbxproj::str(ph, "shellScript").unwrap_or_default().into(),
            script_path: work.join(format!("Script-{id}.sh")).to_string_lossy().into_owned(),
            shell: nz(ph, "shellPath").unwrap_or("/bin/sh").into(),
            env: Some(env_file.to_string_lossy().into_owned()),
            cwd: env.get("SRCROOT").cloned().unwrap_or_default(),
            inputs: paths("inputPaths"),
            outputs: paths("outputPaths"),
            input_lists: paths("inputFileListPaths"),
            output_lists: paths("outputFileListPaths"),
            stamp: work.join(format!("Script-{id}.stamp")).to_string_lossy().into_owned(),
            name: name.clone(),
        };
        let mut v = serde_json::to_value(&step)?;
        v["target"] = "Runner".into();
        let file = work.join(format!("{:02}-script-{id}.json", out.len() + 1));
        std::fs::write(&file, serde_json::to_vec_pretty(&v)?)?;
        out.push(Phase { name, run: Ok(file) });
    }
    Ok(out)
}
