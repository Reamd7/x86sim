#pragma once
#include <mach/vm_types.h>
#include <mach/vm_prot.h>
#include <mach/kern_return.h>
#include <mach/vm_statistics.h>
#include <sys/mman.h>
typedef unsigned int mach_port_t;
typedef mach_port_t vm_map_t;
static inline mach_port_t mach_task_self(void) { return 0; }
static inline kern_return_t vm_allocate(vm_map_t t, vm_address_t *addr, vm_size_t size, int flags) {
    (void)t; (void)flags;
    void *p = mmap(NULL, size, PROT_READ|PROT_WRITE, MAP_PRIVATE|MAP_ANONYMOUS, -1, 0);
    if (p == MAP_FAILED) return KERN_NO_SPACE;
    *addr = (vm_address_t)p;
    return KERN_SUCCESS;
}
static inline kern_return_t vm_deallocate(vm_map_t t, vm_address_t addr, vm_size_t size) {
    (void)t;
    munmap((void*)addr, size);
    return KERN_SUCCESS;
}
static inline kern_return_t mach_vm_allocate(vm_map_t t, mach_vm_address_t *addr, mach_vm_size_t size, int flags) {
    vm_address_t a = 0;
    kern_return_t kr = vm_allocate(t, &a, (vm_size_t)size, flags);
    if (kr == KERN_SUCCESS) *addr = a;
    return kr;
}
static inline kern_return_t mach_vm_deallocate(vm_map_t t, mach_vm_address_t addr, mach_vm_size_t size) {
    return vm_deallocate(t, (vm_address_t)addr, (vm_size_t)size);
}
static inline kern_return_t mach_vm_protect(vm_map_t t, mach_vm_address_t addr, mach_vm_size_t size, int set_max, vm_prot_t prot) {
    (void)t; (void)set_max;
    int p = 0;
    if (prot & VM_PROT_READ) p |= PROT_READ;
    if (prot & VM_PROT_WRITE) p |= PROT_WRITE;
    if (prot & VM_PROT_EXECUTE) p |= PROT_EXEC;
    return mprotect((void*)addr, (size_t)size, p) == 0 ? KERN_SUCCESS : KERN_FAILURE;
}
static inline kern_return_t vm_protect(vm_map_t t, vm_address_t addr, vm_size_t size, int set_max, vm_prot_t prot) {
    return mach_vm_protect(t, addr, size, set_max, prot);
}
