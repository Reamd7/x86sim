#pragma once
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
struct _SIMPLE_STRING_S { char *buf; size_t len; size_t cap; };
typedef void* _SIMPLE_STRING;
static inline _SIMPLE_STRING _simple_salloc(void) {
    struct _SIMPLE_STRING_S *s = (struct _SIMPLE_STRING_S*)calloc(1, sizeof(*s));
    s->cap = 256; s->buf = (char*)calloc(1, s->cap);
    return (void*)s;
}
static inline void _simple_sfree(_SIMPLE_STRING ptr) {
    struct _SIMPLE_STRING_S *s = (struct _SIMPLE_STRING_S*)ptr;
    if (s) { free(s->buf); free(s); }
}
static inline const char* _simple_string(_SIMPLE_STRING ptr) {
    struct _SIMPLE_STRING_S *s = (struct _SIMPLE_STRING_S*)ptr;
    return s ? s->buf : "";
}
static inline int _simple_vsprintf(_SIMPLE_STRING ptr, const char *fmt, va_list ap) {
    struct _SIMPLE_STRING_S *s = (struct _SIMPLE_STRING_S*)ptr;
    va_list ap2; va_copy(ap2, ap);
    int n = vsnprintf(NULL, 0, fmt, ap2);
    va_end(ap2);
    if (n < 0) return n;
    if (s->len + (size_t)n + 1 > s->cap) {
        while (s->len + (size_t)n + 1 > s->cap) s->cap *= 2;
        s->buf = (char*)realloc(s->buf, s->cap);
    }
    vsnprintf(s->buf + s->len, (size_t)n + 1, fmt, ap);
    s->len += (size_t)n;
    return n;
}
static inline int _simple_sprintf(_SIMPLE_STRING ptr, const char *fmt, ...) {
    va_list ap; va_start(ap, fmt);
    int r = _simple_vsprintf(ptr, fmt, ap);
    va_end(ap);
    return r;
}
static inline int _simple_sappend(_SIMPLE_STRING ptr, const char *str) { return _simple_sprintf(ptr, "%s", str); }

static inline void _simple_sresize(_SIMPLE_STRING ptr) { struct _SIMPLE_STRING_S *s = (struct _SIMPLE_STRING_S*)ptr; if (s) { s->len = 0; s->buf[0] = 0; } }

static inline int _simple_vdprintf(int fd, const char *fmt, va_list ap) { return vdprintf(fd, fmt, ap); }
static inline int _simple_dprintf(int fd, const char *fmt, ...) { va_list ap; va_start(ap, fmt); int r = vdprintf(fd, fmt, ap); va_end(ap); return r; }
