#!/bin/sh
# Cross-compile the optional Windows mtlvk.exe (--stdio WSL 2 helper) entirely on Linux, with no
# Windows machine or MSVC toolchain required ("Everything builds on Linux").
#
#   build/mtlvk-win.sh [dest]   optional output path (default: linux/mtlvk/target/x86_64-pc-windows-gnu/release/mtlvk.exe)
#   MINGW_ROOT                  optional extracted MinGW root (for rootless builds without system mingw-w64;
#                               uses rustup's bundled rust-lld + llvm-ar as llvm-dlltool)
#   MTLVK_WIN_KEEP_DEBUG=1      keep DWARF debug info instead of stripping the PE binary
#
# Needs:
#   - Rust target x86_64-pc-windows-gnu (`rustup target add x86_64-pc-windows-gnu`)
#   - Standard Linux MinGW-w64 cross toolchain:
#       Ubuntu / Debian: sudo apt install gcc-mingw-w64-x86-64-posix binutils-mingw-w64-x86-64
#       Arch:            sudo pacman -S mingw-w64-gcc
#       Fedora:          sudo dnf install mingw64-gcc
set -e

X=$(cd "$(dirname "$0")/.." && pwd)
TARGET=x86_64-pc-windows-gnu
DEST=${1:-}

command -v cargo >/dev/null || { echo "mtlvk-win: cargo not found" >&2; exit 1; }
command -v rustc >/dev/null || { echo "mtlvk-win: rustc not found" >&2; exit 1; }

SYSROOT=$(rustc --print sysroot)
if [ ! -d "$SYSROOT/lib/rustlib/$TARGET" ]; then
	if command -v rustup >/dev/null; then
		echo "mtlvk-win: installing Rust target $TARGET..." >&2
		rustup target add "$TARGET"
	else
		echo "mtlvk-win: Rust target $TARGET is not installed (run: rustup target add $TARGET)" >&2
		exit 1
	fi
fi

EXTRA_RUSTFLAGS="${RUSTFLAGS:-}"
if [ -n "${MINGW_ROOT:-}" ]; then
	LLD="$SYSROOT/lib/rustlib/x86_64-unknown-linux-gnu/bin/gcc-ld/ld.lld"
	LLVM_AR="$SYSROOT/lib/rustlib/x86_64-unknown-linux-gnu/bin/llvm-ar"
	[ -x "$LLD" ] || { echo "mtlvk-win: rust-lld not found at $LLD" >&2; exit 1; }
	[ -x "$LLVM_AR" ] || { echo "mtlvk-win: llvm-ar not found (run: rustup component add llvm-tools)" >&2; exit 1; }
	GCC_LIB=$(dirname "$(find "$MINGW_ROOT/usr/lib/gcc" -name "libgcc.a" 2>/dev/null | head -n 1)")
	MINGW_LIB="$MINGW_ROOT/usr/x86_64-w64-mingw32/lib"
	[ -n "$GCC_LIB" ] && [ -d "$MINGW_LIB" ] || {
		echo "mtlvk-win: MINGW_ROOT=$MINGW_ROOT missing MinGW import libraries" >&2
		exit 1
	}
	SHIM_DIR="${CARGO_TARGET_DIR:-$X/linux/mtlvk/target}/.mingw-shims"
	mkdir -p "$SHIM_DIR"
	ln -sf "$LLVM_AR" "$SHIM_DIR/x86_64-w64-mingw32-dlltool"
	PATH="$SHIM_DIR:$PATH"
	export PATH
	EXTRA_RUSTFLAGS="$EXTRA_RUSTFLAGS -C linker=$LLD -C link-self-contained=yes -L native=$MINGW_LIB -L native=$GCC_LIB"
elif ! command -v x86_64-w64-mingw32-gcc >/dev/null; then
	echo "mtlvk-win: x86_64-w64-mingw32-gcc not found." >&2
	echo "  Ubuntu/Debian: sudo apt install gcc-mingw-w64-x86-64-posix binutils-mingw-w64-x86-64" >&2
	echo "  Arch:          sudo pacman -S mingw-w64-gcc" >&2
	echo "  Fedora:        sudo dnf install mingw64-gcc" >&2
	exit 1
fi

RUSTFLAGS="$EXTRA_RUSTFLAGS" cargo build \
	--manifest-path "$X/linux/mtlvk/Cargo.toml" \
	--target "$TARGET" \
	--release \
	--bin mtlvk

OUT="${CARGO_TARGET_DIR:-$X/linux/mtlvk/target}/$TARGET/release/mtlvk.exe"
if [ "${MTLVK_WIN_KEEP_DEBUG:-0}" != "1" ]; then
	STRIP=""
	if command -v x86_64-w64-mingw32-strip >/dev/null; then
		STRIP=x86_64-w64-mingw32-strip
	elif [ -x "$SYSROOT/lib/rustlib/x86_64-unknown-linux-gnu/bin/llvm-strip" ]; then
		STRIP="$SYSROOT/lib/rustlib/x86_64-unknown-linux-gnu/bin/llvm-strip"
	fi
	if [ -n "$STRIP" ]; then
		"$STRIP" --strip-debug "$OUT"
	fi
fi

if [ -n "$DEST" ]; then
	mkdir -p "$(dirname "$DEST")"
	cp -f "$OUT" "$DEST"
	OUT="$DEST"
fi

echo "mtlvk-win: built $OUT"
