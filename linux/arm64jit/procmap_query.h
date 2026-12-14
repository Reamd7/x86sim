// Linux's PROCMAP_QUERY ioctl (Linux 6.11) on an open /proc/self/maps: one mapping from the kernel instead of reading
// the maps text up to it. Declared here, not taken from <linux/fs.h>, so every build has it: the release builds on
// Ubuntu 24.04, whose kernel headers (6.8) predate it (#526). Whether the running kernel has it is decided at run time:
// an older one fails with ENOTTY (or EINVAL), and every caller then falls back to scanning /proc/self/maps.
#pragma once

#include <cstdint>
#include <sys/ioctl.h>

namespace a64 {
// Linux's struct procmap_query (include/uapi/linux/fs.h)
struct ProcmapQuery {
    uint64_t size, query_flags, query_addr, vma_start, vma_end, vma_flags, vma_page_size, vma_offset, inode;
    uint32_t dev_major, dev_minor, vma_name_size, build_id_size;
    uint64_t vma_name_addr, build_id_addr;
};
static_assert(sizeof(ProcmapQuery) == 104, "procmap_query layout");
constexpr unsigned long kProcmapQuery = _IOWR('f', 17, ProcmapQuery);
static_assert(kProcmapQuery == 0xc0686611ul, "PROCMAP_QUERY");
// query_flags (in) and vma_flags (out)
constexpr uint64_t kProcmapVmaReadable = 0x01, kProcmapVmaWritable = 0x02, kProcmapCoveringOrNextVma = 0x10;

// 0, or -1 with errno: ENOENT (no such mapping), ENOTTY or EINVAL (a kernel without PROCMAP_QUERY).
inline int procmap_query(int maps_fd, ProcmapQuery &q) {
    q.size = sizeof q;
    return ioctl(maps_fd, kProcmapQuery, &q);
}
}  // namespace a64
