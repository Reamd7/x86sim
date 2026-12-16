//! The host programs x86Sim runs, in one table: what needs each, how much x86Sim needs it, and its package on apt
//! (Debian, Ubuntu), dnf (Fedora) and pacman (Arch) systems. Setup's check (setup::checks, `x86sim check`), `x86sim dev
//! status`, dev setup's warnings and the toolchain's package line (dev::status::packages_command) all read it.
//! `install_missing` installs what Setup's check misses through pkexec, or says the command to run in a terminal
//! (`x86sim aot setup install-missing`, the hub's Setup → This computer). x86Sim bundles none of these: a feature that
//! runs one that is missing says so with `missing`.
use crate::dev::shims::on_path;
use anyhow::{bail, Result};
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// x86Sim can't run without it
    Required,
    /// one feature degrades without it
    Optional,
    /// app builds (x86sim dev): optional for x86Sim, also in dev status
    Build,
    /// building the app toolchain (x86sim dev setup): dev status and setup only, never in Setup's check
    Toolchain,
}

pub struct Tool {
    /// the program, or alternatives any one of which will do
    pub names: &'static [&'static str],
    /// what needs it
    pub feature: &'static str,
    pub need: Need,
    /// its package on apt, dnf, pacman ("" when it has none: ipsw comes with the AppImage)
    pub pkg: [&'static str; 3],
}

const fn t(names: &'static [&'static str], feature: &'static str, need: Need, pkg: [&'static str; 3]) -> Tool {
    Tool { names, feature, need, pkg }
}

use Need::*;
pub const TOOLS: &[Tool] = &[
    t(&["curl"], "Programs", Required, ["curl", "curl", "curl"]),
    t(&["openssl"], "Programs", Required, ["openssl", "openssl", "openssl"]),
    t(&["setsid"], "Programs", Required, ["util-linux", "util-linux", "util-linux"]),
    t(&["ip"], "Programs", Required, ["iproute2", "iproute", "iproute2"]),
    // 7-Zip and ipsw unpack iOS; the AppImage has both
    t(&["7z"], "Programs", Required, ["p7zip-full", "p7zip-plugins", "7zip"]),
    t(&["ipsw"], "Programs", Required, ["", "", ""]),
    t(&["unzip"], "Installing .ipa files", Optional, ["unzip", "unzip", "unzip"]),
    t(&["ffmpeg"], "Screen recordings, camera", Optional, ["ffmpeg", "ffmpeg-free", "ffmpeg"]),
    t(&["ffprobe"], "Screen recordings, camera", Optional, ["ffmpeg", "ffmpeg-free", "ffmpeg"]),
    t(&["tesseract"], "Answering permission prompts (x86sim dismiss)", Optional, ["tesseract-ocr", "tesseract tesseract-langpack-eng", "tesseract tesseract-data-eng"]),
    t(&["wl-copy", "xclip", "xsel"], "Clipboard with this computer", Optional, ["wl-clipboard", "wl-clipboard", "wl-clipboard"]),
    // pw-cat only with its raw mode (PipeWire 1.4+), as simaudio picks it: pacat works on every PipeWire and PulseAudio
    t(&["pw-cat", "pacat"], "Device sound", Optional, ["pulseaudio-utils", "pulseaudio-utils", "libpulse"]),
    t(&["xdg-open"], "Opening the hub in a browser", Optional, ["xdg-utils", "xdg-utils", "xdg-utils"]),
    // AssetKit (x86Sim's actool) runs these for a catalog's SVG, PDF and HEIC images
    t(&["rsvg-convert"], "Asset catalogs with SVG images", Build, ["librsvg2-bin", "librsvg2-tools", "librsvg"]),
    t(&["pdftocairo"], "Asset catalogs with PDF images", Build, ["poppler-utils", "poppler-utils", "poppler"]),
    t(&["heif-dec", "heif-convert"], "Asset catalogs with HEIC images", Build, ["libheif-examples", "libheif-tools", "libheif"]),
    t(&["zip"], "Building xtool, app archives", Toolchain, ["zip", "zip", "zip"]),
    t(&["git"], "Building xtool", Toolchain, ["git", "git", "git"]),
    t(&["cc"], "Building xtool", Toolchain, ["build-essential", "gcc gcc-c++ make", "base-devel"]),
    t(&["python3"], "Building xtool", Toolchain, ["python3 python3-venv", "python3", "python"]),
    t(&["pkg-config"], "Building xtool", Toolchain, ["pkg-config", "pkgconf-pkg-config", "pkgconf"]),
];

/// The package manager family of this Linux
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Distro {
    Apt,
    Dnf,
    Pacman,
}

impl Distro {
    /// From os-release's ID and ID_LIKE
    pub fn of(id: &str, like: &str) -> Option<Distro> {
        let fam = format!("{id} {like}");
        let has = |w: &str| fam.split_whitespace().any(|x| x == w);
        if has("arch") {
            Some(Distro::Pacman)
        } else if has("debian") || has("ubuntu") {
            Some(Distro::Apt)
        } else if has("fedora") || has("rhel") {
            Some(Distro::Dnf)
        } else {
            None
        }
    }

    /// The command that installs `pkgs`, without sudo or pkexec
    pub fn install(self, pkgs: &[&str]) -> Vec<String> {
        let head: &[&str] = match self {
            Distro::Apt => &["apt-get", "install", "-y"],
            Distro::Dnf => &["dnf", "install", "-y"],
            Distro::Pacman => &["pacman", "-S", "--needed", "--noconfirm"],
        };
        head.iter().chain(pkgs).map(|s| s.to_string()).collect()
    }
}

pub fn distro() -> Option<Distro> {
    let (id, like) = crate::dev::linux_id();
    Distro::of(&id, &like)
}

impl Tool {
    /// Its package(s) on `d`
    pub fn packages(&self, d: Distro) -> impl Iterator<Item = &'static str> {
        self.pkg[d as usize].split_whitespace()
    }

    pub fn present(&self) -> bool {
        if self.names[0] == "pw-cat" {
            return crate::services::simaudio::pick_player().is_some();
        }
        self.names.iter().any(|n| on_path(n).is_some())
    }

    /// Its feature in a sentence ("asset catalogs with SVG images")
    pub fn what(&self) -> String {
        self.feature[..1].to_lowercase() + &self.feature[1..]
    }

    /// "rsvg-convert (package librsvg2-bin)": its name(s) and, where known, this system's package
    pub fn label(&self, d: Option<Distro>) -> String {
        let pk: Vec<&str> = d.map(|d| self.packages(d).collect()).unwrap_or_default();
        let names = self.names.join(" or ");
        if pk.is_empty() {
            names
        } else {
            format!("{names} (package {})", pk.join(" "))
        }
    }
}

/// Where a missing program is installed from
pub const HOW: &str = "install it from the hub's Setup → This computer, or with `x86sim aot setup install-missing`";

/// The tool a program is in the table under, None for an unknown name
fn find(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|t| t.names.contains(&name))
}

/// Why a feature can't run `name`: None when it is there (or isn't in the table), else "missing ffmpeg (package
/// ffmpeg), needed for screen recordings, camera: install it from …"
pub fn missing(name: &str) -> Option<String> {
    find(name).filter(|t| !t.present()).map(|t| format!("missing {}, needed for {}: {HOW}", t.label(distro()), t.what()))
}

/// `missing` as an error
pub fn require(name: &str) -> Result<()> {
    missing(name).map_or(Ok(()), |m| bail!("{m}"))
}

/// The missing tools of the needs `want`
pub fn absent(want: &[Need]) -> Vec<&'static Tool> {
    TOOLS.iter().filter(|t| want.contains(&t.need) && !t.present()).collect()
}

/// The packages of `tools` on `d`, each once
pub fn packages(tools: &[&Tool], d: Distro) -> Vec<&'static str> {
    let mut v: Vec<&str> = vec![];
    for p in tools.iter().flat_map(|t| t.packages(d)) {
        if !v.contains(&p) {
            v.push(p);
        }
    }
    v
}

/// Packages of every tool of the needs `want` (the toolchain's package line)
pub fn all_packages(want: &[Need], d: Distro) -> Vec<&'static str> {
    packages(&TOOLS.iter().filter(|t| want.contains(&t.need)).collect::<Vec<_>>(), d)
}

/// The tools Setup's check covers (and install_missing installs)
const SETUP: [Need; 3] = [Required, Optional, Build];

/// Setup's check rows: "Programs" (the required ones: Fail when one is missing), then a Warn row for each feature
/// that misses one, naming it and its package; one Ok row when every optional one is there
pub fn checks() -> Vec<crate::setup::Check> {
    use crate::setup::{check, Level};
    let d = distro();
    let miss = absent(&SETUP);
    let fix = |what: &str| format!("{what}: {HOW}.");
    let mut v = vec![];
    let names = |need: &[Need]| TOOLS.iter().filter(|t| need.contains(&t.need)).map(|t| t.names[0]).collect::<Vec<_>>().join(", ");
    let req: Vec<String> = miss.iter().filter(|t| t.need == Required).map(|t| t.label(d)).collect();
    v.push(if req.is_empty() {
        check("Programs", Level::Ok, names(&[Required]), "")
    } else {
        check("Programs", Level::Fail, format!("missing: {}", req.join(", ")), fix("x86Sim needs them (ipsw and 7-Zip come with the AppImage)"))
    });
    // (the table keeps a feature's tools together)
    let mut features: Vec<&'static str> = miss.iter().filter(|t| t.need != Required).map(|t| t.feature).collect();
    features.dedup();
    for f in &features {
        let names: Vec<String> = miss.iter().filter(|t| t.feature == *f).map(|t| t.label(d)).collect();
        let what = miss.iter().find(|t| t.feature == *f).map(|t| t.what()).unwrap_or_default();
        v.push(check(f, Level::Warn, format!("missing: {}", names.join(", ")), fix(&format!("Optional, needed for {what}"))));
    }
    if features.is_empty() {
        v.push(check("Optional programs", Level::Ok, names(&[Optional, Build]), ""));
    }
    v
}

/// What installing Setup's missing programs takes
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct Plan {
    /// the packages (or, on a distribution x86Sim doesn't know, the programs)
    pub packages: Vec<String>,
    /// the command for a terminal (sudo …); empty on an unknown distribution
    pub command: String,
    /// why x86Sim can't run it itself (None: it can, through pkexec)
    pub manual: Option<String>,
}

pub fn plan() -> Plan {
    plan_for(distro(), &absent(&SETUP), immutable(), on_path("pkexec").is_some())
}

fn plan_for(d: Option<Distro>, miss: &[&Tool], immutable: Option<&str>, pkexec: bool) -> Plan {
    let Some(d) = d else {
        let packages: Vec<String> = miss.iter().filter(|t| t.pkg != ["", "", ""]).map(|t| t.names[0].to_string()).collect();
        let manual = (!packages.is_empty()).then(|| format!("unknown distribution: install {} with your package manager", packages.join(", ")));
        return Plan { packages, command: String::new(), manual };
    };
    let packages: Vec<String> = packages(miss, d).into_iter().map(String::from).collect();
    if packages.is_empty() {
        return Plan::default();
    }
    let command = format!("sudo {}", d.install(&packages.iter().map(String::as_str).collect::<Vec<_>>()).join(" "));
    let manual = match (immutable, pkexec) {
        (Some(why), _) => Some(format!("{why}: add the packages the way this system does")),
        (None, false) => Some("pkexec is not installed".to_string()),
        _ => None,
    };
    Plan { packages, command, manual }
}

/// Why packages can't be installed in place here: an image-based system (ostree: Fedora Atomic, Bazzite; SteamOS)
/// or a read-only /usr
fn immutable() -> Option<&'static str> {
    if std::path::Path::new("/run/ostree-booted").exists() {
        return Some("an ostree (atomic) system");
    }
    if crate::dev::linux_id().0 == "steamos" {
        return Some("SteamOS");
    }
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: statvfs fills `st` for a NUL-terminated path
    let ro = unsafe { libc::statvfs(c"/usr".as_ptr(), &mut st) } == 0 && st.f_flag & libc::ST_RDONLY != 0;
    ro.then_some("/usr is read-only")
}

/// Installs Setup's missing programs with pkexec (the system's password dialog). Ok(None): nothing to install;
/// Ok(Some(cmd)): installed (with `dry_run`: the command it would run). An error carries the command to run in a
/// terminal instead when x86Sim can't (an image-based system, no pkexec, no polkit agent, the dialog refused).
pub fn install_missing(dry_run: bool, say: &dyn Fn(&str)) -> Result<Option<String>> {
    let p = plan();
    if p.packages.is_empty() {
        return Ok(None);
    }
    let instead = |why: &str| if p.command.is_empty() { anyhow::anyhow!("{why}") } else { anyhow::anyhow!("{why}. In a terminal:\n  {}", p.command) };
    if let Some(why) = &p.manual {
        return Err(instead(why));
    }
    // the terminal's command, with pkexec for sudo
    let argv: Vec<&str> = std::iter::once("pkexec").chain(p.command.split_whitespace().skip(1)).collect();
    if dry_run {
        return Ok(Some(argv.join(" ")));
    }
    say("Waiting for your password (system dialog)…");
    let out = crate::cancel::output(Command::new(argv[0]).args(&argv[1..]).stdin(Stdio::null()))?;
    match out.status.code() {
        Some(0) => Ok(Some(argv.join(" "))),
        // pkexec: 126 the dialog was dismissed or refused, 127 not authorized or no authentication agent (a hub opened
        // from another computer, a session without polkit)
        Some(126) | Some(127) => Err(instead("not authorized (the password dialog was cancelled, refused or not shown)")),
        _ => Err(instead(&format!("{} failed: {}", argv[1], String::from_utf8_lossy(&out.stderr).lines().rfind(|l| !l.trim().is_empty()).unwrap_or("").trim()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distros_from_os_release() {
        assert_eq!(Distro::of("cachyos", "arch"), Some(Distro::Pacman));
        assert_eq!(Distro::of("ubuntu", "debian"), Some(Distro::Apt));
        assert_eq!(Distro::of("linuxmint", "ubuntu debian"), Some(Distro::Apt));
        assert_eq!(Distro::of("fedora", ""), Some(Distro::Dnf));
        assert_eq!(Distro::of("rocky", "rhel centos fedora"), Some(Distro::Dnf));
        assert_eq!(Distro::of("nixos", ""), None);
        // a word, not a substring
        assert_eq!(Distro::of("archcraft-ish", ""), None);
    }

    #[test]
    fn every_tool_has_a_package_where_one_exists() {
        for t in TOOLS {
            let none = t.pkg.iter().all(|p| p.is_empty());
            assert!(none == (t.names == ["ipsw"]), "{:?}: {:?}", t.names, t.pkg);
        }
    }

    #[test]
    fn the_plan_installs_with_pkexec_or_says_the_command() {
        let rsvg = find("rsvg-convert").unwrap();
        let ff = [find("ffmpeg").unwrap(), find("ffprobe").unwrap(), rsvg];
        let p = plan_for(Some(Distro::Pacman), &ff, None, true);
        assert_eq!(p.packages, ["ffmpeg", "librsvg"]);
        assert_eq!(p.command, "sudo pacman -S --needed --noconfirm ffmpeg librsvg");
        assert_eq!(p.manual, None);
        let p = plan_for(Some(Distro::Apt), &[rsvg], None, false);
        assert_eq!(p.command, "sudo apt-get install -y librsvg2-bin");
        assert!(p.manual.unwrap().contains("pkexec"));
        let p = plan_for(Some(Distro::Dnf), &[rsvg], Some("an ostree (atomic) system"), true);
        assert_eq!(p.command, "sudo dnf install -y librsvg2-tools");
        assert!(p.manual.unwrap().starts_with("an ostree"));
        // a distribution x86Sim doesn't know: the programs, no command
        let p = plan_for(None, &[rsvg], None, true);
        assert_eq!((p.packages, p.command.as_str()), (vec!["rsvg-convert".to_string()], ""));
        assert!(p.manual.unwrap().contains("rsvg-convert"));
        // nothing missing, nothing to do; ipsw has no package
        assert_eq!(plan_for(Some(Distro::Apt), &[], None, false), Plan::default());
        assert_eq!(plan_for(Some(Distro::Apt), &[find("ipsw").unwrap()], None, false), Plan::default());
    }

    /// x86Sim's actool names the package of the programs AssetKit runs (it can't read this table)
    #[test]
    fn actool_names_the_same_packages() {
        let swift = include_str!("../../../dev/actool/Sources/actool/main.swift");
        for t in TOOLS.iter().filter(|t| t.feature.starts_with("Asset catalogs")) {
            for (pm, p) in ["apt", "dnf", "pacman"].iter().zip(t.pkg) {
                assert!(swift.contains(&format!("{pm} {p}")), "main.swift lacks \"{pm} {p}\" for {:?}", t.names);
            }
        }
    }
}
