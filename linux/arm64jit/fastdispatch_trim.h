// The shared emitter owns one FastDispatch table for its lifetime. The address
// is only a hint: never discard pages using an unverified earlier mapping.
#pragma once

#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <sys/mman.h>
#include "procmap_query.h"

namespace a64 {
struct FastDispatchTrim {
    static constexpr char name[] = "[anon:a64:fastdispatch]";
    unsigned long lo = 0, hi = 0;
    bool queried = false;  // the last trim was served by PROCMAP_QUERY (no maps text read)

    // Called under the shared emitter lock. On a kernel without PROCMAP_QUERY, or if
    // the table moved or split, keep finding the named mappings via the maps file.
    void trim(FILE *maps) {
        queried = false;
        if (lo) {
            ProcmapQuery q{};
            char label[sizeof name]{};
            q.query_addr = lo;
            q.vma_name_addr = (unsigned long)label;
            q.vma_name_size = sizeof label;
            if (procmap_query(fileno(maps), q) == 0 &&
                q.vma_start == lo && q.vma_end == hi && !q.inode &&
                q.vma_flags == (kProcmapVmaReadable | kProcmapVmaWritable) &&
                q.vma_name_size == sizeof name && !memcmp(label, name, sizeof name)) {
                madvise((void *)lo, hi - lo, MADV_DONTNEED);
                queried = true;
                return;
            }
        }
        lo = hi = 0;
        int found = 0;
        char *line = nullptr;
        size_t capacity = 0;
        while (getline(&line, &capacity, maps) >= 0) {
            if (!strstr(line, name)) continue;
            unsigned long a, b;
            int path = 0;
            if (sscanf(line, "%lx-%lx rw-p %*s %*s 0 %n", &a, &b, &path) != 2 || !path || a >= b) continue;
            line[strcspn(line, "\n")] = 0;
            if (strcmp(line + path, name)) continue;
            madvise((void *)a, b - a, MADV_DONTNEED);
            lo = a;
            hi = b;
            found++;
        }
        free(line);
        if (found != 1 || ferror(maps)) lo = hi = 0;
    }
};
}  // namespace a64
