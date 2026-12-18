# x86Sim: sourced by build/mac-env.sh: the simulator-side binaries are built on Linux. Xcode's command names work:
# mac() runs them locally with
# build/linux-bin first in PATH, where xcrun/codesign/lipo/plutil/dsymutil map to Linux clang + ld64.lld, LLVM and the SDKs
# in sdks/ (all but lipo through this checkout's x86sim: `x86sim tool xcrun@build`, `codesign`, `plutil`,
# `dsymutil@build`, so tools/launcher is built first).
#   SDK_IOS / SDK_MAC   the Apple SDKs (make sdks: x86sim dev setup sdks, or from Xcode; never committed)
#   SIMCC / SIMCC_ARM64 arm64 iOS simulator (min 17.0); MACCC macOS x86_64 (min 10.15, simhost)
# Sourced by hand (`. build/linux-env.sh`) it finds its own checkout (bash, or the checkout of the current folder);
# an error then returns instead of closing the interactive shell. The compiler variables hold several words: in zsh
# use them as ${=SIMCC_ARM64} (or setopt sh_word_split).
if [ -z "${X:-}${X86SIM_ROOT:-}" ]; then
	case ${BASH_SOURCE:-$0} in
	*/build/linux-env.sh) X86SIM_ROOT=$(cd "$(dirname "${BASH_SOURCE:-$0}")/.." && pwd) ;;
	*) X86SIM_ROOT=$(git rev-parse --show-toplevel 2>/dev/null) ;;
	esac
fi
X=${X:-$X86SIM_ROOT}
_linux_env_fail() { echo "linux build: $*" >&2; case $- in *i*) return 1 ;; esac; exit 1; }
SDK_IOS=${SDK_IOS:-$X/sdks/iPhoneSimulator.sdk}
SDK_MAC=${SDK_MAC:-$X/sdks/MacOSX.sdk}
[ -d "$SDK_IOS" ] && [ -d "$SDK_MAC" ] || { _linux_env_fail "missing $SDK_IOS or $SDK_MAC: make sdks (docs/DEVELOPMENT.md)"; return 1; }
command -v ld64.lld >/dev/null || { _linux_env_fail "ld64.lld not found (lld package)"; return 1; }
export SDK_IOS SDK_MAC X86SIM_ROOT
PATH="$X/build/linux-bin:$PATH"; export PATH
# Apple clang 21 keeps incompatible-pointer-types a warning; upstream clang made it an error
LCC="clang -fuse-ld=lld -Wno-unused-command-line-argument -Wno-error=incompatible-pointer-types"
# arm64: no pointer authentication (A64_NOPAUTH, also in linux-bin/xcrun: core dev/xcrun.rs `xcrun@build`). Upstream clang lowers
# __builtin_return_address to XPACI when the CPU (apple-m1) has pauth; Apple clang emits nothing for non-arm64e, and
# dynarmic does not implement XPACI (runningboardd aborted in libsimshim). Without pauth it is XPACLRI, a HINT (no-op).
A64_NOPAUTH="-Xclang -target-feature -Xclang -pauth"
SIMCC_ARM64="$LCC -isysroot $SDK_IOS -target arm64-apple-ios17.0-simulator $A64_NOPAUTH"
SIMCC=$SIMCC_ARM64
MACCC="$LCC -isysroot $SDK_MAC -target x86_64-apple-macos10.15"
# the "remote" side, run here: a fresh sh in /tmp, sources/output on stdin/stdout as with ssh
mac() { (cd "${TMPDIR:-/tmp}" && sh -c "$*"); }
