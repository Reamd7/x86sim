#pragma once
#define ptrauth_key_asia 0
#define ptrauth_key_asib 1
#define ptrauth_key_asda 2
#define ptrauth_key_asdb 3
#define ptrauth_key_process_independent_code 0
#define ptrauth_key_process_dependent_code 1
#define ptrauth_key_process_independent_data 2
#define ptrauth_key_process_dependent_data 3
#define ptrauth_key_function_pointer 0
#define ptrauth_key_cxx_vtable_pointer 2
#define ptrauth_strip(v, k) (v)
#define ptrauth_sign_unauthenticated(v, k, d) (v)
#define ptrauth_auth_data(v, k, d) (v)
#define ptrauth_sign_constant(v, k, d) (v)
#define ptrauth_blend_discriminator(p, d) ((uintptr_t)(d))
#define ptrauth_string_discriminator(s) (0)
#define __ptrauth(...)
#define __ptrauth_restricted_intptr(...)
