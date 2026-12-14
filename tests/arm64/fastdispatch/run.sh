#!/bin/bash
# x86Sim RAM 6: build + run the FastDispatch trim test (linux/arm64jit/fastdispatch_trim.h, header only) with ASan and
# UBSan, once as built (PROCMAP_QUERY when the kernel headers have it) and once on the /proc/self/maps scan. Exit 77:
# the kernel cannot name anonymous mappings (skipped).
set -e
O=${O:-${X86SIM_SCRATCH:-$HOME/scratch/x86sim}/trimtest}
for v in "" -DTEST_LEGACY_MAPS; do
	clang++ -std=c++20 -O1 -g -Wall -Wextra -fsanitize=address,undefined -fno-sanitize-recover=all $v \
	  "$(dirname "$0")/trimtest.cpp" -o "$O"
	"$O"
done
