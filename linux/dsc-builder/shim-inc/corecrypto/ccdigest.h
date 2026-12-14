#pragma once
#include <stdint.h>
#include <stddef.h>
#include <string.h>
#include <CommonCrypto/CommonDigest.h>

enum {
    X86SIM_ALG_SHA1   = 1,
    X86SIM_ALG_SHA256 = 2,
    X86SIM_ALG_SHA384 = 3,
};

struct ccdigest_info {
    size_t output_size;
    size_t state_size;
    size_t block_size;
    int alg;
};

typedef struct {
    int alg;
    union {
        x86sim_sha1_ctx sha1;
        x86sim_sha256_ctx sha256;
        x86sim_sha384_ctx sha384;
    } u;
} ccdigest_ctx_t_impl;

#define ccdigest_di_decl(di, name) ccdigest_ctx_t_impl name##_storage; ccdigest_ctx_t_impl *name = &name##_storage

static inline void ccdigest_init(const struct ccdigest_info *di, ccdigest_ctx_t_impl *ctx) {
    ctx->alg = di->alg;
    if (di->alg == X86SIM_ALG_SHA256)      x86sim_sha256_init(&ctx->u.sha256);
    else if (di->alg == X86SIM_ALG_SHA384) x86sim_sha384_init(&ctx->u.sha384);
    else                                   x86sim_sha1_init(&ctx->u.sha1);
}

static inline void ccdigest_update(const struct ccdigest_info *di, ccdigest_ctx_t_impl *ctx, size_t len, const void *data) {
    (void)di;
    if (ctx->alg == X86SIM_ALG_SHA256)      x86sim_sha256_update(&ctx->u.sha256, data, len);
    else if (ctx->alg == X86SIM_ALG_SHA384) x86sim_sha384_update(&ctx->u.sha384, data, len);
    else                                    x86sim_sha1_update(&ctx->u.sha1, data, len);
}

static inline void ccdigest_final(const struct ccdigest_info *di, ccdigest_ctx_t_impl *ctx, unsigned char *digest) {
    (void)di;
    if (ctx->alg == X86SIM_ALG_SHA256)      x86sim_sha256_final(digest, &ctx->u.sha256);
    else if (ctx->alg == X86SIM_ALG_SHA384) x86sim_sha384_final(digest, &ctx->u.sha384);
    else                                    x86sim_sha1_final(digest, &ctx->u.sha1);
}

static inline void ccdigest_di_clear(const struct ccdigest_info *di, ccdigest_ctx_t_impl *ctx) {
    (void)di;
    memset(ctx, 0, sizeof(*ctx));
}

static inline void ccdigest(const struct ccdigest_info *di, size_t len, const void *data, unsigned char *digest) {
    ccdigest_di_decl(di, c);
    ccdigest_init(di, c);
    ccdigest_update(di, c, len, data);
    ccdigest_final(di, c, digest);
    ccdigest_di_clear(di, c);
}
