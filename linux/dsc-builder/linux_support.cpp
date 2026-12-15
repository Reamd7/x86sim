#include <stdint.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include <ctype.h>
#include <sys/stat.h>
#include <span>
#include <string>
#include "Diagnostics.h"
#include "JSONReader.h"
#include "ChainedFixups.h"

extern "C" {

int uuid_is_null(const uint8_t uu[16]) {
    for (int i = 0; i < 16; ++i) if (uu[i] != 0) return 0;
    return 1;
}

void uuid_unparse_upper(const uint8_t uu[16], char out[37]) {
    snprintf(out, 37,
        "%02X%02X%02X%02X-%02X%02X-%02X%02X-%02X%02X-%02X%02X%02X%02X%02X%02X",
        uu[0], uu[1], uu[2], uu[3], uu[4], uu[5], uu[6], uu[7],
        uu[8], uu[9], uu[10], uu[11], uu[12], uu[13], uu[14], uu[15]);
}

void uuid_unparse_lower(const uint8_t uu[16], char out[37]) {
    snprintf(out, 37,
        "%02x%02x%02x%02x-%02x%02x-%02x%02x-%02x%02x-%02x%02x%02x%02x%02x%02x",
        uu[0], uu[1], uu[2], uu[3], uu[4], uu[5], uu[6], uu[7],
        uu[8], uu[9], uu[10], uu[11], uu[12], uu[13], uu[14], uu[15]);
}

void uuid_unparse(const uint8_t uu[16], char out[37]) {
    uuid_unparse_upper(uu, out);
}

int uuid_parse(const char *in, uint8_t uu[16]) {
    if (!in || strlen(in) < 36) return -1;
    unsigned int b[16];
    if (sscanf(in,
        "%02x%02x%02x%02x-%02x%02x-%02x%02x-%02x%02x-%02x%02x%02x%02x%02x%02x",
        &b[0], &b[1], &b[2], &b[3], &b[4], &b[5], &b[6], &b[7],
        &b[8], &b[9], &b[10], &b[11], &b[12], &b[13], &b[14], &b[15]) != 16)
        return -1;
    for (int i = 0; i < 16; ++i) uu[i] = (uint8_t)b[i];
    return 0;
}

int _NSGetExecutablePath(char *buf, uint32_t *bufsize) {
    char tmp[4096];
    ssize_t n = readlink("/proc/self/exe", tmp, sizeof(tmp) - 1);
    if (n < 0) return -1;
    tmp[n] = '\0';
    if ((uint32_t)(n + 1) > *bufsize) {
        *bufsize = (uint32_t)(n + 1);
        return -1;
    }
    memcpy(buf, tmp, (size_t)n + 1);
    return 0;
}

} // extern "C"

namespace json {
Node readJSON(Diagnostics& diags, const char* filePath, bool useJSON5) {
    (void)filePath; (void)useJSON5;
    diags.error("JSON reading not supported");
    return Node();
}
Node readJSON(Diagnostics& diags, const void* contents, size_t length, bool useJSON5) {
    (void)contents; (void)length; (void)useJSON5;
    diags.error("JSON reading not supported");
    return Node();
}
const Node& getRequiredValue(Diagnostics& diags, const Node& node, const char* key) {
    static Node empty;
    auto it = node.map.find(key);
    if (it == node.map.end()) { diags.error("missing key %s", key); return empty; }
    return it->second;
}
const Node* getOptionalValue(Diagnostics& diags, const Node& node, const char* key) {
    (void)diags;
    auto it = node.map.find(key);
    return (it == node.map.end()) ? nullptr : &it->second;
}
uint64_t parseRequiredInt(Diagnostics& diags, const Node& node) {
    if (node.value.empty()) { diags.error("expected int"); return 0; }
    return strtoull(node.value.c_str(), nullptr, 0);
}
const std::string& parseRequiredString(Diagnostics& diags, const Node& node) {
    if (node.value.empty()) diags.error("expected string");
    return node.value;
}
} // namespace json

namespace mach_o {
Error ChainedFixups::PointerFormat::writeChainEntry(const Fixup&, const void*, uint64_t, std::span<const MappedSegment*>) const {
    return Error("writeChainEntry not implemented for pointer format");
}
} // namespace mach_o

#include <sys/socket.h>
#include <sys/random.h>
#include <pthread.h>
extern "C" {
// shim-inc/dispatch/dispatch.h: serial queues and dispatch_once
pthread_mutex_t x86sim_dispatch_serial_lock = PTHREAD_RECURSIVE_MUTEX_INITIALIZER_NP;
pthread_mutex_t x86sim_dispatch_once_lock = PTHREAD_RECURSIVE_MUTEX_INITIALIZER_NP;
ssize_t __sendto(int fd, const void *buf, size_t n, int flags, const struct sockaddr *addr, socklen_t alen) {
    return sendto(fd, buf, n, flags, addr, alen);
}
void uuid_generate_random(uint8_t out[16]) {
    if (getrandom(out, 16, 0) != 16) {
        FILE *f = fopen("/dev/urandom", "rb");
        if (f) { (void)fread(out, 1, 16, f); fclose(f); }
    }
    out[6] = (out[6] & 0x0F) | 0x40;
    out[8] = (out[8] & 0x3F) | 0x80;
}
const void *_dyld_get_shared_cache_range(size_t *length) {
    if (length) *length = 0;
    return nullptr;
}
}
