// x86Sim (GitHub issue #439, a Vision Pro that never reaches home): libchannel's ring buffer, as wakeboardd builds it.
// A region of header + data + mirror pages, the data page remapped onto the mirror (copy = FALSE, overwrite), then one
// memory entry over the whole region, mapped elsewhere (the peer's view). The region is made of several mappings, and
// darlingserver's entry held a copy of the data page (another memfd's): the peer read zeros, closed the channel and
// wakeboardd aborted ("Unable to reserve channel command message"). A store to the data page must show in the peer's
// view, in the mirror, and in a copy of the entry made after it.
// Prints "ringshare: ok" and exits 0, else "ringshare: FAIL" and exits 1.
// Built on Linux like the other probes (build/mac-build-arm64-tests.sh); run: tests/arm64/run.sh ringshare.sim
#include <mach/mach.h>
#include <mach/mach_vm.h>
#include <stdio.h>
#include <string.h>

int main(void) {
    const mach_vm_size_t pg = vm_page_size, len = 3 * pg;
    mach_vm_address_t base = 0, view = 0, copy = 0, mirror;
    kern_return_t kr = mach_vm_allocate(mach_task_self(), &base, len, VM_FLAGS_ANYWHERE);
    mirror = base + 2 * pg;
    vm_prot_t cur, max;
    kr |= mach_vm_remap(mach_task_self(), &mirror, pg, 0, VM_FLAGS_FIXED | VM_FLAGS_OVERWRITE, mach_task_self(), base + pg,
                        FALSE, &cur, &max, VM_INHERIT_NONE);
    memory_object_size_t sz = len;
    mach_port_t entry = MACH_PORT_NULL;
    kr |= mach_make_memory_entry_64(mach_task_self(), &sz, base, VM_PROT_READ | VM_PROT_WRITE, &entry, MACH_PORT_NULL);
    kr |= mach_vm_map(mach_task_self(), &view, len, 0, VM_FLAGS_ANYWHERE, entry, 0, FALSE, VM_PROT_READ, VM_PROT_READ,
                      VM_INHERIT_NONE);
    strcpy((char *)base + 8, "header");
    strcpy((char *)base + pg, "data");
    kr |= mach_vm_map(mach_task_self(), &copy, len, 0, VM_FLAGS_ANYWHERE, entry, 0, TRUE, VM_PROT_READ, VM_PROT_READ,
                      VM_INHERIT_NONE);
    if (kr != KERN_SUCCESS) {
        printf("ringshare: FAIL (kr %d)\n", kr);
        return 1;
    }
    const char *h = (const char *)view + 8, *d = (const char *)view + pg, *m = (const char *)mirror;
    const char *cd = (const char *)copy + pg;
    printf("view header '%s' data '%s', mirror '%s', copy data '%s'\n", h, d, m, cd);
    const int ok = !strcmp(h, "header") && !strcmp(d, "data") && !strcmp(m, "data") && !strcmp(cd, "data");
    printf("ringshare: %s\n", ok ? "ok" : "FAIL");
    return !ok;
}
