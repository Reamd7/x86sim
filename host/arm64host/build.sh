#!/bin/sh
# Builds arm64host (x86_64 macOS Mach-O) on Linux with Darling's in-tree toolchain (clang + ld64 from cctools-port).
# Usage: host/arm64host/build.sh [darling build dir]   (ARM64HOST_OUT: output path, default host/arm64host/arm64host)
set -e
H=$(cd "$(dirname "$0")" && pwd)
D=$H/../../external/darling
B=${1:-$D/build}
# Darling's source tree is the one the build dir was configured from: a worktree whose external/darling is not checked
# out builds against the main checkout's tree (#504)
S=$(sed -n 's/^CMAKE_HOME_DIRECTORY:INTERNAL=//p' "$B/CMakeCache.txt" 2>/dev/null)
[ -n "$S" ] && [ -d "$S/Developer" ] && D=$S
SDK=$D/Developer/Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk
clang -target x86_64-apple-darwin20 -mmacosx-version-min=11.0 -isysroot "$SDK" -O2 -Wall \
	-fuse-ld="$B/src/external/cctools-port/cctools/ld64/src/x86_64-apple-darwin20-ld" \
	-B "$B/src/external/cctools-port/cctools/ld64/src/" \
	-Wl,-dylib_file,/usr/lib/libSystem.B.dylib:"$B/src/external/libsystem/libSystem.B.dylib" -L"$B/src/external/libsystem" \
	-I"$D/src/startup/mldr/elfcalls" -o "${ARM64HOST_OUT:-$H/arm64host}" "$H/arm64host.c"
