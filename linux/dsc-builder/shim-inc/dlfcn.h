#pragma once
#include </usr/include/dlfcn.h>
#ifndef RTLD_SELF
#define RTLD_SELF ((void*)-3)
#endif
#ifndef RTLD_MAIN_ONLY
#define RTLD_MAIN_ONLY ((void*)-5)
#endif
