//! `exutil`: a stand-in for Xcode's ExtensionKit tool (Xcode.app/Contents/Developer/usr/bin/exutil), which has no
//! Linux build. Swift Build runs it for two tasks (its EXUtil.xcspec):
//!
//! - "Generate AppExtension plist" (`exutil generate-appextension-plist ... --output PLIST CONSTVALUES...`) for every
//!   ExtensionKit extension target (product type extensionkit-extension), unless
//!   EX_DISABLE_APPEXTENSION_ATTRIBUTES_GENERATION. Swift Build merges PLIST into the extension's Info.plist. For an
//!   extension whose Info.plist declares its EXAppExtensionAttributes itself (a DeviceActivity report extension, for
//!   one), Xcode 27.3's exutil writes an empty dictionary from the same .swiftconstvalues; so does this one, and the
//!   extension's own keys are what it gets. An extension that leaves them to exutil (its extension point declared only
//!   in Swift) gets none here: docs/WORKAROUNDS.md.
//! - "Extract extension points" (`exutil extract-extension-points`) for an app with
//!   EX_ENABLE_EXTENSION_POINT_GENERATION, which declares extension points of its own: not done; it fails saying so.
use anyhow::{bail, Context, Result};
use std::ffi::OsString;
use std::path::Path;

/// The --output of an exutil command line
fn output(args: &[String]) -> Option<&str> {
    args.iter().position(|a| a == "--output").and_then(|i| args.get(i + 1)).map(String::as_str)
}

pub fn run(argv: Vec<OsString>) -> Result<i32> {
    let args = super::tools::strings(argv);
    match args.first().map(String::as_str) {
        Some("generate-appextension-plist") => {
            let out = output(&args).context("generate-appextension-plist: no --output")?;
            let out = Path::new(out);
            if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(dir)?;
            }
            crate::mksimdevice::write_xml(out, plist::Dictionary::new())?;
            Ok(0)
        }
        Some("extract-extension-points") => bail!(
            "extract-extension-points: x86Sim's exutil cannot extract the extension points an app declares in Swift \
             (EX_ENABLE_EXTENSION_POINT_GENERATION); turn that setting off for the build (docs/WORKAROUNDS.md)"
        ),
        Some(other) => bail!("{other}: not one of x86Sim's (generate-appextension-plist)"),
        None => bail!("usage: exutil generate-appextension-plist ... --output PLIST [CONSTVALUES...]"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_args(a: &[&str]) -> Result<i32> {
        run(a.iter().map(OsString::from).collect())
    }

    #[test]
    fn generate_writes_an_empty_dictionary() {
        let dir = crate::dev::tempdir(&std::env::temp_dir(), "exutil-test").unwrap();
        let out = dir.0.join("tmp/Report-appextension-generated-info.plist");
        let o = out.display().to_string();
        let args = ["generate-appextension-plist", "--module-name", "Report", "--sdk-root", "/sdk", "--platform-family", "iOS", "--output", &o, "/b/Report.swiftconstvalues"];
        assert_eq!(run_args(&args).unwrap(), 0);
        let v = plist::Value::from_file(&out).unwrap();
        assert_eq!(v.as_dictionary().map(|d| d.len()), Some(0));
    }

    #[test]
    fn other_commands_fail_with_a_reason() {
        let e = run_args(&["extract-extension-points", "--output", "/x/App.appexpt"]).unwrap_err().to_string();
        assert!(e.contains("EX_ENABLE_EXTENSION_POINT_GENERATION"), "{e}");
        assert!(run_args(&["generate-appextension-plist"]).is_err());
        assert!(run_args(&["frobnicate"]).is_err());
    }
}
