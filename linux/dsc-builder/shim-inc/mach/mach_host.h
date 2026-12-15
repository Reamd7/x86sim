#pragma once
#include <mach/host_info.h>
#include <mach/mach_types.h>
#include <unistd.h>
static inline host_t mach_host_self(void) { return 0; }
static inline kern_return_t host_info(host_t h, host_flavor_t flavor, host_info_t out, mach_msg_type_number_t *cnt) {
    (void)h; (void)cnt;
    if (flavor == HOST_BASIC_INFO) {
        struct host_basic_info *info = (struct host_basic_info*)out;
        long cpus = sysconf(_SC_NPROCESSORS_ONLN);
        if (cpus < 1) cpus = 4;
        info->max_cpus = info->avail_cpus = info->physical_cpu = info->physical_cpu_max = info->logical_cpu = info->logical_cpu_max = (integer_t)cpus;
        info->max_mem = 16ULL * 1024 * 1024 * 1024;
        info->memory_size = (natural_t)(2ULL * 1024 * 1024 * 1024);
        info->cpu_type = CPU_TYPE_X86_64;
        info->cpu_subtype = CPU_SUBTYPE_X86_64_ALL;
        return KERN_SUCCESS;
    }
    return KERN_FAILURE;
}
