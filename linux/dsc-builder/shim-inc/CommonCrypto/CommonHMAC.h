#pragma once
#include <CommonCrypto/CommonDigest.h>
#include <corecrypto/ccsha1.h>
#include <corecrypto/ccsha2.h>
typedef uint32_t CCHmacAlgorithm;
enum { kCCHmacAlgSHA1 = 0, kCCHmacAlgMD5 = 1, kCCHmacAlgSHA256 = 2, kCCHmacAlgSHA384 = 3, kCCHmacAlgSHA512 = 4 };
static inline void CCHmac(CCHmacAlgorithm alg, const void *key, size_t keyLen, const void *data, size_t dataLen, void *macOut) {
    const struct ccdigest_info *di = (alg == kCCHmacAlgSHA256) ? ccsha256_di()
                                   : (alg == kCCHmacAlgSHA384) ? ccsha384_di()
                                   : ccsha1_di();
    uint8_t kpad[128], ipad[128], opad[128], inner[64];
    memset(kpad, 0, sizeof(kpad));
    if (keyLen > di->block_size) ccdigest(di, keyLen, key, kpad);
    else if (keyLen > 0) memcpy(kpad, key, keyLen);
    for (size_t i = 0; i < di->block_size; ++i) {
        ipad[i] = kpad[i] ^ 0x36;
        opad[i] = kpad[i] ^ 0x5c;
    }
    ccdigest_di_decl(di, c);
    ccdigest_init(di, c);
    ccdigest_update(di, c, di->block_size, ipad);
    ccdigest_update(di, c, dataLen, data);
    ccdigest_final(di, c, inner);
    ccdigest_init(di, c);
    ccdigest_update(di, c, di->block_size, opad);
    ccdigest_update(di, c, di->output_size, inner);
    ccdigest_final(di, c, (unsigned char *)macOut);
    ccdigest_di_clear(di, c);
}
