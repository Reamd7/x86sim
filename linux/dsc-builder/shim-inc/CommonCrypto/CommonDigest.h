#pragma once
#include <stdint.h>
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef struct { uint32_t h[5]; uint64_t len; uint8_t buf[64]; size_t idx; } x86sim_sha1_ctx;
typedef struct { uint32_t h[8]; uint64_t len; uint8_t buf[64]; size_t idx; } x86sim_sha256_ctx;
typedef struct { uint64_t h[8]; uint64_t len_lo, len_hi; uint8_t buf[128]; size_t idx; } x86sim_sha384_ctx;
void x86sim_sha1_init(x86sim_sha1_ctx *c);
void x86sim_sha1_update(x86sim_sha1_ctx *c, const void *data, size_t n);
void x86sim_sha1_final(uint8_t out[20], x86sim_sha1_ctx *c);
void x86sim_sha256_init(x86sim_sha256_ctx *c);
void x86sim_sha256_update(x86sim_sha256_ctx *c, const void *data, size_t n);
void x86sim_sha256_final(uint8_t out[32], x86sim_sha256_ctx *c);
void x86sim_sha384_init(x86sim_sha384_ctx *c);
void x86sim_sha384_update(x86sim_sha384_ctx *c, const void *data, size_t n);
void x86sim_sha384_final(uint8_t out[48], x86sim_sha384_ctx *c);
#ifdef __cplusplus
}
#endif

#define CC_MD5_DIGEST_LENGTH    16
#define CC_SHA1_DIGEST_LENGTH   20
#define CC_SHA256_DIGEST_LENGTH 32
#define CC_SHA384_DIGEST_LENGTH 48
#define CC_SHA512_DIGEST_LENGTH 64
typedef uint32_t CC_LONG;
typedef x86sim_sha1_ctx CC_SHA1_CTX;
typedef x86sim_sha256_ctx CC_SHA256_CTX;
typedef x86sim_sha384_ctx CC_SHA384_CTX;

static inline int CC_SHA1_Init(CC_SHA1_CTX *c) { x86sim_sha1_init(c); return 1; }
static inline int CC_SHA1_Update(CC_SHA1_CTX *c, const void *d, CC_LONG n) { x86sim_sha1_update(c, d, n); return 1; }
static inline int CC_SHA1_Final(unsigned char *md, CC_SHA1_CTX *c) { x86sim_sha1_final(md, c); return 1; }
static inline unsigned char *CC_SHA1(const void *d, CC_LONG n, unsigned char *md) {
    CC_SHA1_CTX c; x86sim_sha1_init(&c); x86sim_sha1_update(&c, d, n); x86sim_sha1_final(md, &c); return md;
}

static inline int CC_SHA256_Init(CC_SHA256_CTX *c) { x86sim_sha256_init(c); return 1; }
static inline int CC_SHA256_Update(CC_SHA256_CTX *c, const void *d, CC_LONG n) { x86sim_sha256_update(c, d, n); return 1; }
static inline int CC_SHA256_Final(unsigned char *md, CC_SHA256_CTX *c) { x86sim_sha256_final(md, c); return 1; }
static inline unsigned char *CC_SHA256(const void *d, CC_LONG n, unsigned char *md) {
    CC_SHA256_CTX c; x86sim_sha256_init(&c); x86sim_sha256_update(&c, d, n); x86sim_sha256_final(md, &c); return md;
}

static inline int CC_SHA384_Init(CC_SHA384_CTX *c) { x86sim_sha384_init(c); return 1; }
static inline int CC_SHA384_Update(CC_SHA384_CTX *c, const void *d, CC_LONG n) { x86sim_sha384_update(c, d, n); return 1; }
static inline int CC_SHA384_Final(unsigned char *md, CC_SHA384_CTX *c) { x86sim_sha384_final(md, c); return 1; }
static inline unsigned char *CC_SHA384(const void *d, CC_LONG n, unsigned char *md) {
    CC_SHA384_CTX c; x86sim_sha384_init(&c); x86sim_sha384_update(&c, d, n); x86sim_sha384_final(md, &c); return md;
}
