//! Flutter apps built on Linux: `x86sim dev flutter build` for real iPhones (build/flutter.rs; `x86sim dev device`
//! builds and installs) or, with `--simulator`, for the simulator (what `x86sim dev build` / `run` do in a Flutter app),
//! `x86sim dev flutter ship` (= `x86sim dev ship` in a Flutter app: the App Store .ipa), and the pieces they use: the Runner's build settings and Info.plist (settings.rs), its script phases (scripts.rs), the Runner and plugin package
//! (package.rs), the app extensions (extensions.rs), Mach-O edits (macho.rs). `x86sim dev setup flutter` builds the
//! Linux-hosted iOS gen_snapshot Flutter needs (setup/flutter.rs). `x86sim dev flutter devices` makes the phones
//! Flutter custom devices (`flutter run -d <phone>` with hot reload, devices.rs).
pub mod devices;
pub mod extensions;
pub mod macho;
pub mod package;
pub mod scripts;
pub mod settings;
pub mod ship;
#[cfg(test)]
mod tests;

use anyhow::Result;
use std::path::{Path, PathBuf};

#[derive(clap::Parser, Debug)]
#[command(name = "x86sim dev flutter")]
enum Cmd {
    /// Build the app for a real iPhone: build/ios-linux/Runner.ipa (unsigned) and dSYMs; with --simulator, a debug
    /// build for the simulator: build/ios-linux-sim/Runner.app. KEY=VALUE arguments are --dart-defines. Env: FLUTTER,
    /// BUNDLE_ID, BUILD_NAME, BUILD_NUMBER, MIN_IOS, FLAVOR, TARGET, STRIP_FRAMEWORKS, SPLIT_DEBUG_INFO, DART_OBFUSCATION,
    /// WEAK_FRAMEWORKS, WEAK_IMPORTS
    Build {
        /// then install it on the USB iPhone (xtool signs it with the Apple ID)
        #[arg(long, conflicts_with = "simulator")]
        install: bool,
        /// for the simulator (debug, the JIT engine), as `flutter build ios --simulator`
        #[arg(long)]
        simulator: bool,
        /// [DIR] [KEY=VALUE ...]
        args: Vec<String>,
    },
    /// The built app for the App Store: signed (the TEST identity unless ASC_KEY_ID or ASC_PROFILE is set), validated
    /// offline, build/ios-linux/Runner-store.ipa; --upload sends it to TestFlight
    Ship {
        #[arg(long)]
        upload: bool,
        dir: Option<PathBuf>,
    },
    /// Every iPhone and iPad as a Flutter custom device (in Flutter's custom_devices.json, the user's own entries kept;
    /// custom devices turned on): booted ones show in `flutter devices`; `flutter run -d <name>` with hot reload and
    /// the VM service, `flutter test integration_test -d <name>`. Again after adding or removing phones
    Devices {
        /// take x86Sim's entries out
        #[arg(long)]
        remove: bool,
    },
    /// What the custom devices run (x86sim dev flutter devices writes them)
    #[command(hide = true, subcommand)]
    Hook(Hook),
}

#[derive(clap::Subcommand, Debug)]
enum Hook {
    /// exit 0 when the phone is booted and at home
    Ping { phone: String },
    /// the simulator build of the app here, with Flutter's kernel snapshot from its asset bundle ASSETS
    Build { assets: PathBuf },
    /// launch the app built here with Flutter's engine switches; its output until it exits
    Run {
        phone: String,
        #[arg(default_value = "", allow_hyphen_values = true)]
        engine: String,
    },
    /// the screen as a base64 PNG
    Screenshot { phone: String },
}

/// `x86sim dev flutter ARGS`; `stop`: a signal came that ends `hook run` (the caller catches them for it)
pub fn main(args: &[String], stop: &dyn Fn() -> bool) -> Result<i32> {
    match crate::exit::parse::<Cmd>("x86sim dev flutter", args)? {
        Cmd::Build { install, simulator, mut args } => {
            let dir = if args.first().is_some_and(|a| !a.contains('=') && Path::new(a).is_dir()) { PathBuf::from(args.remove(0)) } else { PathBuf::from(".") };
            if simulator {
                crate::dev::build::flutter::build_sim(&dir, &args, None, &mut |l| println!("{l}"))?;
            } else {
                crate::dev::build::flutter::build(&dir, &args, install, &mut |l| println!("{l}"))?;
            }
            Ok(0)
        }
        Cmd::Ship { upload, dir } => ship::ship(&dir.unwrap_or_else(|| ".".into()), upload),
        Cmd::Devices { remove } => devices::sync(remove, &mut |l| println!("{l}")).map(|_| 0),
        Cmd::Hook(Hook::Ping { phone }) => Ok(if devices::ping(&phone)? { 0 } else { 1 }),
        Cmd::Hook(Hook::Build { assets }) => devices::build(&assets, &mut |l| println!("{l}")).map(|_| 0),
        Cmd::Hook(Hook::Run { phone, engine }) => devices::run(&phone, &engine, stop),
        Cmd::Hook(Hook::Screenshot { phone }) => {
            print!("{}", devices::screenshot(&phone)?);
            Ok(0)
        }
    }
}

/// `x86sim dev ship [--upload]` in a Flutter app (any other argument is a usage error)
pub fn ship_args(dir: &Path, args: &[String]) -> Result<i32> {
    match args {
        [] => ship::ship(dir, false),
        [u] if u == "--upload" => ship::ship(dir, true),
        _ => Err(crate::exit::fail(2, "usage: x86sim dev ship [DIR] [--upload] (a Flutter app)")),
    }
}
