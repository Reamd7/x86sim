// A process's platform and UUID as proc_pidinfo answers them (XNU's p_platform, p_uuid): the program's own
// LC_BUILD_VERSION platform (7, the iOS simulator) and LC_UUID, as on Apple's simulator, not those of the x86_64
// runner (arm64host) that carries an arm64 program here. containermanagerd asks for the platform of every client: with
// 1 (macOS) it named a new app's data container after its bundle id instead of a UUID and every install failed
// (INVALID_CONTAINER_OBJECT); logd keys a process's log records by the UUID.
#include <libproc.h>
#include <mach-o/dyld.h>
#include <mach-o/loader.h>
#include <stdio.h>
#include <string.h>
#include <sys/proc_info.h>
#include <unistd.h>

// private in the iOS SDK (XNU's bsd/sys/proc_info_private.h)
#define PROC_PIDPLATFORMINFO 30
#define PROC_PIDUNIQIDENTIFIERINFO 17
struct uniqidentifierinfo {
	uint8_t p_uuid[16];
	uint64_t p_uniqueid, p_puniqueid;
	int32_t p_idversion, p_orig_ppidversion;
	uint64_t p_reserve2, p_reserve3;
};

int main(void)
{
	int fail = 0;
	uint32_t platform = 0;
	int n = proc_pidinfo(getpid(), PROC_PIDPLATFORMINFO, 0, &platform, sizeof(platform));
	printf("platform rc=%d value=%u\n", n, platform);
	fail |= n != (int)sizeof(platform) || platform != PLATFORM_IOSSIMULATOR;

	const struct mach_header_64* mh = (const struct mach_header_64*)_dyld_get_image_header(0);
	const uint8_t* own = NULL;
	const struct load_command* lc = (const struct load_command*)(mh + 1);
	for (uint32_t i = 0; i < mh->ncmds; i++, lc = (const struct load_command*)((const char*)lc + lc->cmdsize))
		if (lc->cmd == LC_UUID)
			own = ((const struct uuid_command*)lc)->uuid;
	struct uniqidentifierinfo info = { 0 };
	n = proc_pidinfo(getpid(), PROC_PIDUNIQIDENTIFIERINFO, 0, &info, sizeof(info));
	int same = own != NULL && memcmp(own, info.p_uuid, 16) == 0;
	printf("uuid rc=%d own=%s\n", n, same ? "yes" : "no");
	fail |= n != (int)sizeof(info) || !same;
	printf("%s\n", fail ? "FAIL" : "PASS");
	return fail;
}
