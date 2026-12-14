//! setup's own tests: which swift.org build a system gets (os-release texts as their systems ship them)
use super::swift_flavor;

/// ubuntu:22.04
const UBUNTU_2204: &str = r#"
PRETTY_NAME="Ubuntu 22.04.5 LTS"
NAME="Ubuntu"
VERSION_ID="22.04"
VERSION="22.04.5 LTS (Jammy Jellyfish)"
VERSION_CODENAME=jammy
ID=ubuntu
ID_LIKE=debian
HOME_URL="https://www.ubuntu.com/"
SUPPORT_URL="https://help.ubuntu.com/"
BUG_REPORT_URL="https://bugs.launchpad.net/ubuntu/"
PRIVACY_POLICY_URL="https://www.ubuntu.com/legal/terms-and-policies/privacy-policy"
UBUNTU_CODENAME=jammy
"#;

/// ubuntu:24.04
const UBUNTU_2404: &str = r#"
PRETTY_NAME="Ubuntu 24.04.5 LTS"
NAME="Ubuntu"
VERSION_ID="24.04"
VERSION="24.04.5 LTS (Noble Numbat)"
VERSION_CODENAME=noble
ID=ubuntu
ID_LIKE=debian
HOME_URL="https://www.ubuntu.com/"
SUPPORT_URL="https://help.ubuntu.com/"
BUG_REPORT_URL="https://bugs.launchpad.net/ubuntu/"
PRIVACY_POLICY_URL="https://www.ubuntu.com/legal/terms-and-policies/privacy-policy"
UBUNTU_CODENAME=noble
LOGO=ubuntu-logo
"#;

/// ubuntu:26.04
const UBUNTU_2604: &str = r#"
PRETTY_NAME="Ubuntu 26.04.1 LTS"
NAME="Ubuntu"
VERSION_ID="26.04"
VERSION="26.04.1 LTS (Resolute Raccoon)"
VERSION_CODENAME=resolute
ID=ubuntu
ID_LIKE=debian
HOME_URL="https://www.ubuntu.com/"
SUPPORT_URL="https://help.ubuntu.com/"
BUG_REPORT_URL="https://bugs.launchpad.net/ubuntu/"
PRIVACY_POLICY_URL="https://www.ubuntu.com/legal/terms-and-policies/privacy-policy"
UBUNTU_CODENAME=resolute
LOGO=ubuntu-logo
"#;

/// linuxmintd/mint21.3-amd64: Linux Mint 21.3, on Ubuntu 22.04
const MINT_21: &str = r#"
NAME="Linux Mint"
VERSION="21.3 (Virginia)"
ID=linuxmint
ID_LIKE="ubuntu debian"
PRETTY_NAME="Linux Mint 21.3"
VERSION_ID="21.3"
HOME_URL="https://www.linuxmint.com/"
SUPPORT_URL="https://forums.linuxmint.com/"
BUG_REPORT_URL="http://linuxmint-troubleshooting-guide.readthedocs.io/en/latest/"
PRIVACY_POLICY_URL="https://www.linuxmint.com/"
VERSION_CODENAME=virginia
UBUNTU_CODENAME=jammy
"#;

/// elementary/docker:stable: elementary OS 7, on Ubuntu 22.04
const ELEMENTARY_7: &str = r#"
PRETTY_NAME="elementary OS 7 Horus"
NAME="elementary OS"
CPE_NAME="cpe:/o:elementary:elementary_os:7"
VERSION_ID="7"
VERSION="7 Horus"
VERSION_CODENAME=horus
ID=elementary
ID_LIKE="ubuntu debian"
HOME_URL="https://elementary.io/"
DOCUMENTATION_URL="https://elementary.io/docs/learning-the-basics"
SUPPORT_URL="https://elementary.io/support"
BUG_REPORT_URL="https://docs.elementary.io/contributor-guide/feedback/reporting-issues"
PRIVACY_POLICY_URL="https://elementary.io/privacy-policy"
UBUNTU_CODENAME=jammy
UBUNTU_PRETTY_NAME="Ubuntu 22.04.2 LTS"
UBUNTU_NAME="Ubuntu"
UBUNTU_VERSION_ID="22.04"
UBUNTU_VERSION="22.04.2 LTS (Jammy Jellyfish)"
UBUNTU_VERSION_CODENAME=jammy
"#;

/// linuxmintd/lmde6-amd64: LMDE 6, on Debian 12
const LMDE_6: &str = r#"
PRETTY_NAME="LMDE 6 (faye)"
NAME="LMDE"
VERSION_ID="6"
VERSION="6 (faye)"
VERSION_CODENAME=faye
ID=linuxmint
HOME_URL="https://www.linuxmint.com/"
SUPPORT_URL="https://forums.linuxmint.com/"
BUG_REPORT_URL="http://linuxmint-troubleshooting-guide.readthedocs.io/en/latest/"
PRIVACY_POLICY_URL="https://www.linuxmint.com/"
ID_LIKE=debian
DEBIAN_CODENAME=bookworm
"#;

/// debian:12
const DEBIAN_12: &str = r#"
PRETTY_NAME="Debian GNU/Linux 12 (bookworm)"
NAME="Debian GNU/Linux"
VERSION_ID="12"
VERSION="12 (bookworm)"
VERSION_CODENAME=bookworm
ID=debian
HOME_URL="https://www.debian.org/"
SUPPORT_URL="https://www.debian.org/support"
BUG_REPORT_URL="https://bugs.debian.org/"
"#;

/// debian:13
const DEBIAN_13: &str = r#"
PRETTY_NAME="Debian GNU/Linux 13 (trixie)"
NAME="Debian GNU/Linux"
VERSION_ID="13"
VERSION="13 (trixie)"
VERSION_CODENAME=trixie
DEBIAN_VERSION_FULL=13.8
ID=debian
HOME_URL="https://www.debian.org/"
SUPPORT_URL="https://www.debian.org/support"
BUG_REPORT_URL="https://bugs.debian.org/"
"#;

/// Linux Mint 22, on Ubuntu 24.04 (written by hand: the linuxmintd/mint22-amd64 image ships Ubuntu's os-release)
const MINT_22: &str = r#"
NAME="Linux Mint"
VERSION="22 (Wilma)"
ID=linuxmint
ID_LIKE="ubuntu debian"
PRETTY_NAME="Linux Mint 22"
VERSION_ID="22"
HOME_URL="https://www.linuxmint.com/"
SUPPORT_URL="https://forums.linuxmint.com/"
BUG_REPORT_URL="http://linuxmint-troubleshooting-guide.readthedocs.io/en/latest/"
PRIVACY_POLICY_URL="https://www.linuxmint.com/"
VERSION_CODENAME=wilma
UBUNTU_CODENAME=noble
"#;

/// Pop!_OS 22.04 (written by hand: System76 publishes no image)
const POP_2204: &str = r#"
NAME="Pop!_OS"
VERSION="22.04 LTS"
ID=pop
ID_LIKE="ubuntu debian"
PRETTY_NAME="Pop!_OS 22.04 LTS"
VERSION_ID="22.04"
HOME_URL="https://pop.system76.com"
SUPPORT_URL="https://support.system76.com"
BUG_REPORT_URL="https://github.com/pop-os/pop/issues"
PRIVACY_POLICY_URL="https://system76.com/privacy"
VERSION_CODENAME=jammy
UBUNTU_CODENAME=jammy
LOGO=distributor-logo-pop-os
"#;

/// Pop!_OS 24.04 (by hand)
const POP_2404: &str = r#"
NAME="Pop!_OS"
VERSION="24.04 LTS"
ID=pop
ID_LIKE="ubuntu debian"
PRETTY_NAME="Pop!_OS 24.04 LTS"
VERSION_ID="24.04"
VERSION_CODENAME=noble
UBUNTU_CODENAME=noble
LOGO=distributor-logo-pop-os
"#;

/// An interim Ubuntu this list does not name (by hand, Ubuntu 25.10's)
const UBUNTU_2510: &str = r#"
PRETTY_NAME="Ubuntu 25.10"
NAME="Ubuntu"
VERSION_ID="25.10"
VERSION="25.10 (Questing Quokka)"
VERSION_CODENAME=questing
ID=ubuntu
ID_LIKE=debian
UBUNTU_CODENAME=questing
"#;

/// An Arch derivative (CachyOS)
const CACHYOS: &str = r#"
NAME="CachyOS Linux"
PRETTY_NAME="CachyOS"
ID=cachyos
ID_LIKE=arch
BUILD_ID=rolling
"#;

/// Fedora (by hand)
const FEDORA: &str = r#"
NAME="Fedora Linux"
VERSION="43 (Workstation Edition)"
ID=fedora
VERSION_ID=43
VERSION_CODENAME=""
"#;

/// Ubuntu and its derivatives get the build for the Ubuntu release they are built on, whatever their own numbers
#[test]
fn ubuntu_by_codename() {
    for (name, os, dir) in [
        ("Ubuntu 22.04", UBUNTU_2204, "ubuntu2204"),
        ("Ubuntu 24.04", UBUNTU_2404, "ubuntu2404"),
        ("Ubuntu 26.04", UBUNTU_2604, "ubuntu2604"),
        ("Ubuntu 25.10", UBUNTU_2510, "ubuntu2404"),
        ("Linux Mint 21.3", MINT_21, "ubuntu2204"),
        ("Linux Mint 22", MINT_22, "ubuntu2404"),
        ("Pop!_OS 22.04", POP_2204, "ubuntu2204"),
        ("Pop!_OS 24.04", POP_2404, "ubuntu2404"),
        ("elementary OS 7", ELEMENTARY_7, "ubuntu2204"),
    ] {
        assert_eq!(swift_flavor(os).0, dir, "{name}");
    }
    assert_eq!(swift_flavor(UBUNTU_2604), ("ubuntu2604", "ubuntu26.04"));
}

/// Debian and its derivatives by Debian's codename; everything else the RHEL build
#[test]
fn debian_and_the_rest() {
    assert_eq!(swift_flavor(DEBIAN_12), ("debian12", "debian12"));
    assert_eq!(swift_flavor(DEBIAN_13), ("debian13", "debian13"));
    assert_eq!(swift_flavor(LMDE_6), ("debian12", "debian12"));
    assert_eq!(swift_flavor(CACHYOS), ("ubi9", "ubi9"));
    assert_eq!(swift_flavor(FEDORA), ("ubi9", "ubi9"));
    assert_eq!(swift_flavor(""), ("ubi9", "ubi9"));
}

/// A key's value, quoted or not, and not a longer key that starts with it
#[test]
fn os_release_values() {
    use crate::dev::os_release_value as v;
    assert_eq!(v(MINT_21, "ID"), "linuxmint");
    assert_eq!(v(MINT_21, "ID_LIKE"), "ubuntu debian");
    assert_eq!(v(MINT_21, "VERSION"), "21.3 (Virginia)");
    assert_eq!(v(MINT_21, "VERSION_ID"), "21.3");
    assert_eq!(v("A='b c'", "A"), "b c");
    assert_eq!(v(DEBIAN_12, "UBUNTU_CODENAME"), "");
}
