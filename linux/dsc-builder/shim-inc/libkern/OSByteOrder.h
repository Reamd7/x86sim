#pragma once
#include <stdint.h>
#include <string.h>
#include <endian.h>
static inline uint16_t OSSwapInt16(uint16_t x) { return __builtin_bswap16(x); }
static inline uint32_t OSSwapInt32(uint32_t x) { return __builtin_bswap32(x); }
static inline uint64_t OSSwapInt64(uint64_t x) { return __builtin_bswap64(x); }
#define OSSwapLittleToHostInt16(x) (x)
#define OSSwapLittleToHostInt32(x) (x)
#define OSSwapLittleToHostInt64(x) (x)
#define OSSwapHostToLittleInt16(x) (x)
#define OSSwapHostToLittleInt32(x) (x)
#define OSSwapHostToLittleInt64(x) (x)
#define OSSwapBigToHostInt16(x)    OSSwapInt16(x)
#define OSSwapBigToHostInt32(x)    OSSwapInt32(x)
#define OSSwapBigToHostInt64(x)    OSSwapInt64(x)
#define OSSwapHostToBigInt16(x)    OSSwapInt16(x)
#define OSSwapHostToBigInt32(x)    OSSwapInt32(x)
#define OSSwapHostToBigInt64(x)    OSSwapInt64(x)
#define htonll(x)                  OSSwapBigToHostInt64(x)
#define ntohll(x)                  OSSwapBigToHostInt64(x)

static inline uint16_t OSReadLittleInt16(const volatile void *base, uintptr_t off) {
    uint16_t v; memcpy(&v, (const uint8_t*)base + off, 2); return v;
}
static inline uint32_t OSReadLittleInt32(const volatile void *base, uintptr_t off) {
    uint32_t v; memcpy(&v, (const uint8_t*)base + off, 4); return v;
}
static inline uint64_t OSReadLittleInt64(const volatile void *base, uintptr_t off) {
    uint64_t v; memcpy(&v, (const uint8_t*)base + off, 8); return v;
}
static inline void OSWriteLittleInt16(volatile void *base, uintptr_t off, uint16_t v) {
    memcpy((uint8_t*)base + off, &v, 2);
}
static inline void OSWriteLittleInt32(volatile void *base, uintptr_t off, uint32_t v) {
    memcpy((uint8_t*)base + off, &v, 4);
}
static inline void OSWriteLittleInt64(volatile void *base, uintptr_t off, uint64_t v) {
    memcpy((uint8_t*)base + off, &v, 8);
}
static inline uint16_t OSReadBigInt16(const volatile void *base, uintptr_t off) {
    return OSSwapInt16(OSReadLittleInt16(base, off));
}
static inline uint32_t OSReadBigInt32(const volatile void *base, uintptr_t off) {
    return OSSwapInt32(OSReadLittleInt32(base, off));
}
static inline uint64_t OSReadBigInt64(const volatile void *base, uintptr_t off) {
    return OSSwapInt64(OSReadLittleInt64(base, off));
}
static inline void OSWriteBigInt16(volatile void *base, uintptr_t off, uint16_t v) {
    OSWriteLittleInt16(base, off, OSSwapInt16(v));
}
static inline void OSWriteBigInt32(volatile void *base, uintptr_t off, uint32_t v) {
    OSWriteLittleInt32(base, off, OSSwapInt32(v));
}
static inline void OSWriteBigInt64(volatile void *base, uintptr_t off, uint64_t v) {
    OSWriteLittleInt64(base, off, OSSwapInt64(v));
}
