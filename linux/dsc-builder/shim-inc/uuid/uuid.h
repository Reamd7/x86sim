#pragma once
// The uuid functions the cache builder calls (defined in linux_support.cpp), so no libuuid / uuid-dev is needed
#include <stdint.h>
typedef uint8_t uuid_t[16];
#ifdef __cplusplus
extern "C" {
#endif
int uuid_is_null(const uint8_t uu[16]);
int uuid_parse(const char *in, uint8_t uu[16]);
void uuid_unparse(const uint8_t uu[16], char out[37]);
void uuid_unparse_upper(const uint8_t uu[16], char out[37]);
void uuid_unparse_lower(const uint8_t uu[16], char out[37]);
void uuid_generate_random(uint8_t out[16]);
#ifdef __cplusplus
}
#endif
