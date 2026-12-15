#pragma once
#include <stdint.h>
#define x86_THREAD_STATE64 4
#define ARM_THREAD_STATE64 6
#define ARM_THREAD_STATE   1
typedef struct {
    uint64_t rax, rbx, rcx, rdx, rdi, rsi, rbp, rsp;
    uint64_t r8, r9, r10, r11, r12, r13, r14, r15;
    uint64_t rip, rflags, cs, fs, gs;
} x86_thread_state64_t;
typedef struct {
    uint64_t x[29];
    uint64_t fp, lr, sp, pc;
    uint32_t cpsr, pad;
} arm_thread_state64_t;
typedef struct {
    uint32_t r[13], sp, lr, pc, cpsr;
} arm_thread_state_t;
#define x86_THREAD_STATE64_COUNT ((uint32_t)(sizeof(x86_thread_state64_t)/sizeof(uint32_t)))
#define ARM_THREAD_STATE64_COUNT ((uint32_t)(sizeof(arm_thread_state64_t)/sizeof(uint32_t)))
#define ARM_THREAD_STATE_COUNT   ((uint32_t)(sizeof(arm_thread_state_t)/sizeof(uint32_t)))
