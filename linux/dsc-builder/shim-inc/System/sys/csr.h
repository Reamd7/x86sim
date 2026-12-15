#pragma once
#include <stdint.h>
typedef uint32_t csr_config_t;
static inline int csr_check(csr_config_t mask) { (void)mask; return -1; }
static inline int csr_get_active_config(csr_config_t *c) { if (c) *c = 0; return 0; }
