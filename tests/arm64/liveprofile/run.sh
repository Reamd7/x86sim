#!/bin/bash
# x86Sim: build + run the .live profile test (linux/arm64jit/live_profile.h, header only) with ASan and UBSan.
set -e
O=${O:-${X86SIM_SCRATCH:-$HOME/scratch/x86sim}/liveprofiletest}
clang++ -std=c++20 -O1 -g -Wall -Wextra -fsanitize=address,undefined -fno-sanitize-recover=all \
  "$(dirname "$0")/liveprofiletest.cpp" -o "$O"
"$O"
echo "liveprofile ok"
