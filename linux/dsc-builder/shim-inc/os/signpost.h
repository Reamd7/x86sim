#pragma once
#include <stdint.h>
typedef void* os_log_t;
typedef uint64_t os_signpost_id_t;
#define OS_SIGNPOST_ID_INVALID 0
#define OS_SIGNPOST_ID_EXCLUSIVE 0
#define OS_LOG_DEFAULT NULL
#define os_log_create(a, b) ((os_log_t)NULL)
#define os_signpost_id_generate(log) ((os_signpost_id_t)0)
#define os_signpost_interval_begin(...) ((void)0)
#define os_signpost_interval_end(...) ((void)0)
#define os_signpost_event_emit(...) ((void)0)

#define OS_SIGNPOST_INTERVAL_BEGIN 1
#define OS_SIGNPOST_INTERVAL_END 2
#define OS_SIGNPOST_EVENT 0
static inline void _os_signpost_emit_with_name_impl(void*, os_log_t, int, os_signpost_id_t, const char*, const char*, ...) {}

#define os_signpost_emit_with_type(...) ((void)0)
