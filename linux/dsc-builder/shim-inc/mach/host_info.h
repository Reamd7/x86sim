#pragma once
#include <stdint.h>
#include <mach/kern_return.h>
#include <mach/machine.h>
typedef uint32_t mach_msg_type_number_t;
typedef int *host_info_t;
typedef int host_flavor_t;
#define HOST_BASIC_INFO 1
struct host_basic_info {
    integer_t max_cpus;
    integer_t avail_cpus;
    natural_t memory_size;
    cpu_type_t cpu_type;
    cpu_subtype_t cpu_subtype;
    integer_t cpu_threadtype;
    integer_t physical_cpu;
    integer_t physical_cpu_max;
    integer_t logical_cpu;
    integer_t logical_cpu_max;
    uint64_t max_mem;
};
typedef struct host_basic_info host_basic_info_data_t;
#define HOST_BASIC_INFO_COUNT ((mach_msg_type_number_t)(sizeof(host_basic_info_data_t)/sizeof(integer_t)))
