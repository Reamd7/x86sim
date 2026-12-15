#pragma once
#include <stdint.h>
namespace dyld3 {
struct VersionSetEntry {
    uint32_t set;
    uint32_t macos;
    uint32_t ios;
    uint32_t watchos;
    uint32_t tvos;
    uint32_t bridgeos;
    uint32_t visionos;
};
static constexpr VersionSetEntry sVersionMap[] = {
    { 20240900, 0x0f0000, 0x120000, 0x0b0000, 0x120000, 0x090000, 0x020000 },
    { 20250900, 0x1a0000, 0x1a0000, 0x1a0000, 0x1a0000, 0x0a0000, 0x1a0000 },
};
}
