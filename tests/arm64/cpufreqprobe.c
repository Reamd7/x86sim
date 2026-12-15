// hw.cpufrequency answers as on Apple's simulator. The key exists only on Intel Macs: on Apple silicon (an arm64
// process) it is ENOENT, by name and by MIB, and a failed length query leaves *oldlenp as it was. A length query (a
// NULL buffer, as an app sizes it first) used to write through NULL and crash the process.
#include <errno.h>
#include <stdio.h>
#include <sys/sysctl.h>

#ifndef HW_CPU_FREQ
#define HW_CPU_FREQ 15
#endif

static void show(const char* what, int r, int e, size_t len, int value, int rv, int ve)
{
	printf("%-20s rc=%d errno=%d len=%#zx value rc=%d errno=%d value=%d\n", what, r, e, len, rv, ve, value);
}

int main(void)
{
	int mib[2] = { CTL_HW, HW_CPU_FREQ };
	for (int bymib = 0; bymib < 2; bymib++)
	{
		size_t len = 0x7ffff3865fddUL;
		errno = 0;
		int r = bymib ? sysctl(mib, 2, NULL, &len, NULL, 0) : sysctlbyname("hw.cpufrequency", NULL, &len, NULL, 0);
		int e = errno;
		int value = -1;
		size_t vlen = sizeof(value);
		errno = 0;
		int rv = bymib ? sysctl(mib, 2, &value, &vlen, NULL, 0) : sysctlbyname("hw.cpufrequency", &value, &vlen, NULL, 0);
		show(bymib ? "{CTL_HW,HW_CPU_FREQ}" : "hw.cpufrequency", r, e, len, value, rv, errno);
	}
	return 0;
}
