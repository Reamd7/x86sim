#pragma once
#include <CommonCrypto/CommonDigest.h>
typedef uint32_t CCDigestAlgorithm;
enum { kCCDigestNone = 0, kCCDigestMD5 = 3, kCCDigestSHA1 = 8, kCCDigestSHA256 = 10, kCCDigestSHA384 = 11, kCCDigestSHA512 = 12 };
static inline int CCDigest(CCDigestAlgorithm alg, const void *data, size_t len, uint8_t *out) {
    if (alg == kCCDigestSHA256) { CC_SHA256(data, (CC_LONG)len, out); return 0; }
    if (alg == kCCDigestSHA1)   { CC_SHA1(data, (CC_LONG)len, out); return 0; }
    if (alg == kCCDigestSHA384) { CC_SHA384(data, (CC_LONG)len, out); return 0; }
    return -1;
}
