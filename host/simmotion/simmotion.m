// x86Sim: CoreMotion's sensors for apps (x86sim motion set|play|stop: core motion.rs; docs/protocols/MOTION.md).
//
// Apple's simulator gives apps no accelerometer, gyro, magnetometer or device motion, and nothing in a phone can feed
// them: in the iOS 27.2 runtime's CoreMotion every public CMMotionManager method is "if +[CMMotionManager
// virtualAlmondDevice] is set, forward the same message to it, else NO / nil". That object can only be set where
// [[NSProcessInfo processInfo] isiOSAppOnMac] is true on a device class MobileGestalt's IsSimulator never gives (an iOS
// app on a Mac), so the device implementations behind it (locationd's com.apple.locationd.registration connection,
// the ...NoSim methods) are never reached: neither locationd, nor CMDeviceStateManager's notification, nor a HID service
// in backboardd changes what an app reads.
//
// libsimshim dlopens this into a third-party app that has CoreMotion (X86SIM_MOTION_DYLIB, set by mksimdevice). It
// replaces those public methods (push and pull, intervals, active and available flags) with a stand-in serving
// x86Sim's motion source: <X86SIM_MOTION_DIR>/state, written by the launcher (a constant sample, a recording played at
// its timestamps, or none: lying face up, still). The objects handed to the app are CoreMotion's own, made with the
// initializers CoreMotion's sensor paths use (CMAccelerometerData, CMGyroData, CMMagnetometerData; CMDeviceMotion from
// its device-motion sample, which builds the CMAttitude and derives gravity from the quaternion), so descriptions,
// copying, coding, Euler angles and rotation matrices are Apple's. Their layouts are checked against the runtime at
// load: an unknown one leaves CoreMotion as Apple's simulator has it.
#import <CoreMotion/CoreMotion.h>
#import <Foundation/Foundation.h>
#import <objc/runtime.h>
#include <mach/mach_time.h>
#include <math.h>
#include <os/lock.h>
#include <stdatomic.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <unistd.h>

typedef struct { float x, y, z; } X86F3;
typedef struct { double w, x, y, z; } X86Q;
// CoreMotion's device-motion sample as -[CMDeviceMotion initWithDeviceMotion:internal:timestamp:] takes it (iOS 27.2:
// -[CMDeviceMotionInternal setDeviceMotion:internal:] gives the quaternion to -[CMAttitude initWithQuaternion:], whose
// CMAttitudeInternal keeps it as w, x, y, z, and computes gravity from it; the magnetic field is kept only with a
// calibration level, 1..6 = low, low, medium, medium, high, high; 0 = uncalibrated and zero, as with an arbitrary frame)
typedef struct {
	X86Q quaternion; // the attitude: device frame -> reference frame
	X86F3 userAcceleration; // g
	X86F3 rotationRate; // rad/s
	X86F3 magneticField; // microtesla, calibrated
	int magneticFieldCalibrationLevel;
	bool doingYawCorrection, doingBiasEstimation, initialized;
	float heading; // degrees
	bool fusedWithVision, usingVisionCorrections;
	int sensorLocation;
} X86DM;
typedef struct { float headingAccuracy; X86F3 magnetometerBiasEstimateVariance; float unused[2]; } X86DMInternal;

@interface CMAccelerometerData (X86Sim)
- (instancetype)initWithAcceleration:(X86F3)acceleration andTimestamp:(NSTimeInterval)timestamp;
@end
@interface CMGyroData (X86Sim)
- (instancetype)initWithRotationRate:(X86F3)rate andTimestamp:(NSTimeInterval)timestamp;
@end
@interface CMMagnetometerData (X86Sim)
- (instancetype)initWithMagneticField:(X86F3)field andTimestamp:(NSTimeInterval)timestamp;
@end
@interface CMDeviceMotion (X86Sim)
- (instancetype)initWithDeviceMotion:(X86DM)motion internal:(X86DMInternal)internal timestamp:(NSTimeInterval)timestamp;
@end

// ---- the source: what the launcher wrote (core motion.rs)

// one moment of motion; q is w, x, y, z (device -> reference frame, whose x points to magnetic north and z up)
typedef struct { double q[4], ua[3], rr[3], mf[3], acc[3]; } X86Sample;
// a play file's record: t (s from the start), then the sample's 16 values, little-endian doubles
enum { ROW = 17 };
// lying face up, still: the earth's field of a mid latitude (22 uT north, 42 uT down)
static const X86Sample kRest = { { 1, 0, 0, 0 }, { 0, 0, 0 }, { 0, 0, 0 }, { 22, 0, -42 }, { 0, 0, -1 } };

static char g_dir[900], g_state[1024];
static os_unfair_lock g_srclock = OS_UNFAIR_LOCK_INIT;
static double g_checked = -1;
static struct stat g_st;
static int g_mode; // 0 rest, 1 set, 2 play
static X86Sample g_set;
static NSData* g_play;
static size_t g_rows;
static double g_start, g_rate, g_dur;
static bool g_loop;
static dispatch_queue_t g_queue;

static double wall(void)
{
	struct timeval tv;
	gettimeofday(&tv, NULL);
	return tv.tv_sec + tv.tv_usec / 1e6;
}

// CMLogItem's timestamps: seconds of mach time, as CoreMotion's samples carry
static double uptime(void)
{
	static mach_timebase_info_data_t tb;
	if (!tb.denom)
		mach_timebase_info(&tb);
	return (double) mach_absolute_time() * tb.numer / tb.denom / 1e9;
}

static bool numbers(NSDictionary* d, NSString* k, double* out, NSUInteger n)
{
	NSArray* a = d[k];
	if (![a isKindOfClass:NSArray.class] || a.count != n)
		return false;
	for (NSUInteger i = 0; i < n; i++) {
		if (![a[i] isKindOfClass:NSNumber.class])
			return false;
		out[i] = [a[i] doubleValue];
	}
	return true;
}

// the state file again when it changed (the launcher replaces it by rename): checked at most every 100 ms
static void src_reload(void)
{
	struct stat st;
	if (stat(g_state, &st) != 0) {
		g_mode = 0;
		g_play = nil;
		memset(&g_st, 0, sizeof g_st);
		return;
	}
	if (st.st_ino == g_st.st_ino && st.st_size == g_st.st_size && st.st_mtimespec.tv_sec == g_st.st_mtimespec.tv_sec &&
	    st.st_mtimespec.tv_nsec == g_st.st_mtimespec.tv_nsec)
		return;
	g_st = st;
	g_mode = 0;
	g_play = nil;
	NSData* d = [NSData dataWithContentsOfFile:@(g_state)];
	NSDictionary* j = d ? [NSJSONSerialization JSONObjectWithData:d options:0 error:NULL] : nil;
	if (![j isKindOfClass:NSDictionary.class])
		return;
	NSString* mode = j[@"mode"];
	if ([mode isEqual:@"set"] && [j[@"sample"] isKindOfClass:NSDictionary.class]) {
		NSDictionary* s = j[@"sample"];
		X86Sample x = kRest;
		if (numbers(s, @"q", x.q, 4) && numbers(s, @"ua", x.ua, 3) && numbers(s, @"rr", x.rr, 3) && numbers(s, @"mf", x.mf, 3) &&
		    numbers(s, @"acc", x.acc, 3)) {
			g_set = x;
			g_mode = 1;
		}
	} else if ([mode isEqual:@"play"] && [j[@"file"] isKindOfClass:NSString.class] && ![j[@"file"] containsString:@"/"]) {
		NSString* f = [@(g_dir) stringByAppendingPathComponent:j[@"file"]];
		NSData* p = [NSData dataWithContentsOfFile:f options:NSDataReadingMappedIfSafe error:NULL];
		size_t n = p.length / (ROW * sizeof(double));
		if (n) {
			g_play = p;
			g_rows = n;
			g_start = [j[@"start"] doubleValue];
			g_rate = [j[@"rate"] doubleValue] > 0 ? [j[@"rate"] doubleValue] : 1;
			g_loop = [j[@"loop"] boolValue];
			g_dur = ((const double*) p.bytes)[(n - 1) * ROW];
			g_mode = 2;
		}
	}
}

static void from_row(const double* r, X86Sample* s)
{
	memcpy(s->q, r + 1, sizeof s->q);
	memcpy(s->ua, r + 5, sizeof s->ua);
	memcpy(s->rr, r + 8, sizeof s->rr);
	memcpy(s->mf, r + 11, sizeof s->mf);
	memcpy(s->acc, r + 14, sizeof s->acc);
}

// a recording at time t (s from its start): between two records, vectors linear and the attitude normalized-linear
static X86Sample play_at(double t)
{
	const double* rows = g_play.bytes;
	X86Sample a, b;
	if (g_loop && g_dur > 0)
		t = fmod(t, g_dur);
	size_t lo = 0, hi = g_rows - 1;
	if (t <= rows[0] || g_rows == 1) {
		from_row(rows, &a);
		return a;
	}
	if (t >= rows[hi * ROW]) {
		// over: the device rests in the last attitude (no rotation, no user acceleration)
		from_row(rows + hi * ROW, &a);
		double w = a.q[0], x = a.q[1], y = a.q[2], z = a.q[3];
		double g[3] = { -2 * (x * z - w * y), -2 * (y * z + w * x), -(1 - 2 * (x * x + y * y)) };
		memset(a.ua, 0, sizeof a.ua);
		memset(a.rr, 0, sizeof a.rr);
		memcpy(a.acc, g, sizeof g);
		return a;
	}
	while (hi - lo > 1) {
		size_t mid = (lo + hi) / 2;
		if (rows[mid * ROW] <= t)
			lo = mid;
		else
			hi = mid;
	}
	from_row(rows + lo * ROW, &a);
	from_row(rows + hi * ROW, &b);
	double t0 = rows[lo * ROW], t1 = rows[hi * ROW], f = t1 > t0 ? (t - t0) / (t1 - t0) : 0;
	double dot = 0, n = 0, sgn;
	for (int i = 0; i < 4; i++)
		dot += a.q[i] * b.q[i];
	sgn = dot < 0 ? -1 : 1;
	for (int i = 0; i < 4; i++) {
		a.q[i] += (sgn * b.q[i] - a.q[i]) * f;
		n += a.q[i] * a.q[i];
	}
	n = sqrt(n);
	for (int i = 0; i < 4 && n > 0; i++)
		a.q[i] /= n;
	for (int i = 0; i < 3; i++) {
		a.ua[i] += (b.ua[i] - a.ua[i]) * f;
		a.rr[i] += (b.rr[i] - a.rr[i]) * f;
		a.mf[i] += (b.mf[i] - a.mf[i]) * f;
		a.acc[i] += (b.acc[i] - a.acc[i]) * f;
	}
	return a;
}

static X86Sample src_now(void)
{
	X86Sample s = kRest;
	os_unfair_lock_lock(&g_srclock);
	double now = uptime();
	if (g_checked < 0 || now - g_checked >= 0.1) {
		g_checked = now;
		src_reload();
	}
	if (g_mode == 1)
		s = g_set;
	else if (g_mode == 2)
		s = play_at((wall() - g_start) * g_rate);
	os_unfair_lock_unlock(&g_srclock);
	return s;
}

// ---- the objects

static X86F3 f3(const double* v)
{
	return (X86F3) { (float) v[0], (float) v[1], (float) v[2] };
}

// Apple's yaw of an attitude (-[CMAttitude yaw]) and the turn about the vertical that takes it away
static double yaw_of(const double* q)
{
	return -atan2(2 * (q[1] * q[2] - q[0] * q[3]), 1 - 2 * (q[1] * q[1] + q[3] * q[3]));
}

static void unyaw(double* q, double yaw)
{
	double c = cos(-yaw / 2), s = sin(-yaw / 2), w = q[0], x = q[1], y = q[2], z = q[3];
	// (c, 0, 0, s) * (w, x, y, z)
	q[0] = c * w - s * z;
	q[1] = c * x - s * y;
	q[2] = c * y + s * x;
	q[3] = c * z + s * w;
}

// degrees clockwise from north of where the device's top points (its back when it stands upright), in the reference
// frame whose x points north and z up
static float heading_of(const double* q)
{
	double w = q[0], x = q[1], y = q[2], z = q[3];
	double hx = 2 * (x * y - w * z), hy = 1 - 2 * (x * x + z * z);
	if (hx * hx + hy * hy < 1e-6) {
		hx = -2 * (x * z + w * y);
		hy = -2 * (y * z - w * x);
	}
	double h = atan2(-hy, hx) * 180 / M_PI;
	return (float) (h < 0 ? h + 360 : h);
}

@interface X86Sensor : NSObject {
@public
	os_unfair_lock lock;
	int kind; // 0 accelerometer, 1 gyro, 2 magnetometer, 3 device motion
	double interval;
	bool active;
	NSOperationQueue* queue;
	id handler;
	id last;
	dispatch_source_t timer;
	CMAttitudeReferenceFrame frame;
	double yaw0;
	bool yawSet;
	atomic_int pending;
}
@end
@implementation X86Sensor
- (void)dealloc
{
	if (timer)
		dispatch_source_cancel(timer);
}
@end

static id make(X86Sensor* s, X86Sample x)
{
	double ts = uptime();
	switch (s->kind) {
	case 0: return [[CMAccelerometerData alloc] initWithAcceleration:f3(x.acc) andTimestamp:ts];
	case 1: return [[CMGyroData alloc] initWithRotationRate:f3(x.rr) andTimestamp:ts];
	case 2: return [[CMMagnetometerData alloc] initWithMagneticField:f3(x.mf) andTimestamp:ts];
	}
	CMAttitudeReferenceFrame frame;
	os_unfair_lock_lock(&s->lock);
	frame = s->frame;
	bool north = frame == CMAttitudeReferenceFrameXMagneticNorthZVertical || frame == CMAttitudeReferenceFrameXTrueNorthZVertical;
	// an arbitrary frame's x is where the device's heading was at the start, as on a device: yaw starts at 0
	if (!north && !s->yawSet) {
		s->yaw0 = yaw_of(x.q);
		s->yawSet = true;
	}
	double yaw0 = north ? 0 : s->yaw0;
	os_unfair_lock_unlock(&s->lock);
	double q[4] = { x.q[0], x.q[1], x.q[2], x.q[3] };
	if (yaw0 != 0)
		unyaw(q, yaw0);
	X86DM m = { .quaternion = { q[0], q[1], q[2], q[3] }, .userAcceleration = f3(x.ua), .rotationRate = f3(x.rr),
		.magneticField = north ? f3(x.mf) : (X86F3) { 0, 0, 0 }, .magneticFieldCalibrationLevel = north ? 6 : 0,
		.doingYawCorrection = north, .doingBiasEstimation = true, .initialized = true,
		.heading = north ? heading_of(x.q) : -1, .sensorLocation = 0 };
	X86DMInternal in = { .headingAccuracy = north ? 5 : -1 };
	return [[CMDeviceMotion alloc] initWithDeviceMotion:m internal:in timestamp:ts];
}

// ---- CMMotionManager's methods

static os_unfair_lock g_mklock = OS_UNFAIR_LOCK_INIT;
static char g_key;

static X86Sensor* sensor(id mgr, int kind)
{
	os_unfair_lock_lock(&g_mklock);
	NSArray<X86Sensor*>* all = objc_getAssociatedObject(mgr, &g_key);
	if (!all) {
		NSMutableArray* a = [NSMutableArray array];
		for (int k = 0; k < 4; k++) {
			X86Sensor* s = [X86Sensor new];
			s->lock = OS_UNFAIR_LOCK_INIT;
			s->kind = k;
			s->interval = 0.01; // CMMotionManagerInternal's defaults
			s->frame = CMAttitudeReferenceFrameXArbitraryZVertical;
			[a addObject:s];
		}
		all = a;
		objc_setAssociatedObject(mgr, &g_key, all, OBJC_ASSOCIATION_RETAIN);
	}
	os_unfair_lock_unlock(&g_mklock);
	return all[kind];
}

// one sample to the handler on its queue; at most two waiting there (an app's busy main queue, slower under the
// translator than on a device, would otherwise collect them without bound)
static void tick(X86Sensor* s)
{
	id d = make(s, src_now());
	os_unfair_lock_lock(&s->lock);
	s->last = d;
	NSOperationQueue* q = s->active ? s->queue : nil;
	id h = s->handler;
	os_unfair_lock_unlock(&s->lock);
	if (!q || !h || atomic_load(&s->pending) >= 2)
		return;
	atomic_fetch_add(&s->pending, 1);
	__weak X86Sensor* ws = s;
	[q addOperationWithBlock:^{
		X86Sensor* ss = ws;
		if (ss)
			atomic_fetch_sub(&ss->pending, 1);
		((void (^)(id, NSError*)) h)(d, nil);
	}];
}

static void retime(X86Sensor* s)
{
	uint64_t ns = (uint64_t) (s->interval * 1e9);
	dispatch_source_set_timer(s->timer, dispatch_time(DISPATCH_TIME_NOW, (int64_t) ns), ns, ns / 10);
}

static void start(id mgr, int kind, NSOperationQueue* q, id h, CMAttitudeReferenceFrame frame)
{
	X86Sensor* s = sensor(mgr, kind);
	os_unfair_lock_lock(&s->lock);
	s->queue = q;
	s->handler = [h copy]; // an Objective-C caller may pass a block still on its stack
	if (!s->active || (kind == 3 && frame != s->frame))
		s->yawSet = false;
	s->active = true;
	if (kind == 3)
		s->frame = frame;
	bool push = q && h;
	dispatch_source_t t = s->timer, old = nil;
	if (push && !t) {
		t = s->timer = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, g_queue);
		__weak X86Sensor* ws = s;
		dispatch_source_set_event_handler(t, ^{
			X86Sensor* ss = ws;
			if (ss)
				tick(ss);
		});
		retime(s);
		dispatch_resume(t);
	} else if (!push && t) {
		old = t;
		s->timer = nil;
	}
	os_unfair_lock_unlock(&s->lock);
	if (old)
		dispatch_source_cancel(old);
}

static void stop(id mgr, int kind)
{
	X86Sensor* s = sensor(mgr, kind);
	os_unfair_lock_lock(&s->lock);
	dispatch_source_t t = s->timer;
	s->timer = nil;
	s->active = false;
	s->queue = nil;
	s->handler = nil;
	os_unfair_lock_unlock(&s->lock);
	if (t)
		dispatch_source_cancel(t);
}

// pull: a sample of now while the sensor runs, its last one after a stop, nil before any start
static id pull(id mgr, int kind)
{
	X86Sensor* s = sensor(mgr, kind);
	os_unfair_lock_lock(&s->lock);
	bool on = s->active;
	id last = s->last;
	os_unfair_lock_unlock(&s->lock);
	if (!on)
		return last;
	id d = make(s, src_now());
	os_unfair_lock_lock(&s->lock);
	s->last = d;
	os_unfair_lock_unlock(&s->lock);
	return d;
}

static double interval(id mgr, int kind)
{
	return sensor(mgr, kind)->interval;
}

// CoreMotion takes no interval under 0.01 s (100 Hz)
static void set_interval(id mgr, int kind, double v)
{
	X86Sensor* s = sensor(mgr, kind);
	os_unfair_lock_lock(&s->lock);
	s->interval = v < 0.01 ? 0.01 : v;
	if (s->timer)
		retime(s);
	os_unfair_lock_unlock(&s->lock);
}

static bool active(id mgr, int kind)
{
	return sensor(mgr, kind)->active;
}

// each sensor's methods (device motion's starts, which take a reference frame, are below)
#define SENSOR(K, N)                                                                                                   \
	static double N##Interval(id self, SEL _cmd) { return interval(self, K); }                                     \
	static void N##SetInterval(id self, SEL _cmd, double v) { set_interval(self, K, v); }                         \
	static BOOL N##Active(id self, SEL _cmd) { return active(self, K); }                                           \
	static id N##Data(id self, SEL _cmd) { return pull(self, K); }                                                 \
	static void N##Stop(id self, SEL _cmd) { stop(self, K); }
#define STARTS(K, N)                                                                                                   \
	static void N##Start(id self, SEL _cmd) { start(self, K, nil, nil, 0); }                                       \
	static void N##StartQ(id self, SEL _cmd, NSOperationQueue* q, id h) { start(self, K, q, h, 0); }
SENSOR(0, accel)
SENSOR(1, gyro)
SENSOR(2, mag)
SENSOR(3, dm)
STARTS(0, accel)
STARTS(1, gyro)
STARTS(2, mag)

static BOOL available(id self, SEL _cmd)
{
	return YES;
}

static void dmStartFrame(id self, SEL _cmd, CMAttitudeReferenceFrame f)
{
	start(self, 3, nil, nil, f);
}

static void dmStartFrameQ(id self, SEL _cmd, CMAttitudeReferenceFrame f, NSOperationQueue* q, id h)
{
	start(self, 3, q, h, f);
}

static void dmStartQ(id self, SEL _cmd, NSOperationQueue* q, id h)
{
	start(self, 3, q, h, CMAttitudeReferenceFrameXArbitraryZVertical);
}

static void dmStart(id self, SEL _cmd)
{
	start(self, 3, nil, nil, CMAttitudeReferenceFrameXArbitraryZVertical);
}

static CMAttitudeReferenceFrame dmFrame(id self, SEL _cmd)
{
	X86Sensor* s = sensor(self, 3);
	return s->frame;
}

static CMAttitudeReferenceFrame frames(id self, SEL _cmd)
{
	return CMAttitudeReferenceFrameXArbitraryZVertical | CMAttitudeReferenceFrameXArbitraryCorrectedZVertical |
		CMAttitudeReferenceFrameXMagneticNorthZVertical | CMAttitudeReferenceFrameXTrueNorthZVertical;
}

// objc_getClass without ARC: a Class ARC holds is retained, and retaining a class that has not run its +initialize
// sends it a message, which runs it (see own_method)
extern void* raw_class(const char* name) __asm__("_objc_getClass");

// A class's own method, found without running its +initialize (class_getInstanceMethod would): this runs inside dyld's
// initializers with its loader lock held, and a +initialize that waits for another thread which needs that lock (the
// BackgroundTasks one asks RunningBoard's queue, which logs and so looks an image up) hangs the app before its first frame
static Method own_method(void* c, SEL sel)
{
	unsigned n = 0;
	Method* ms = c ? class_copyMethodList((__bridge Class) c, &n) : NULL, found = NULL;
	for (unsigned i = 0; i < n && !found; i++)
		if (method_getName(ms[i]) == sel)
			found = ms[i];
	free(ms);
	return found;
}

// a method's type encoding without its offsets, as this file declares it
static bool layout_ok(const char* cls, const char* sel, const char* want)
{
	Method m = own_method(raw_class(cls), sel_registerName(sel));
	const char* e = m ? method_getTypeEncoding(m) : NULL;
	char b[256];
	size_t n = 0;
	for (const char* p = e ? e : ""; *p && n + 1 < sizeof b; p++)
		if (*p < '0' || *p > '9')
			b[n++] = *p;
	b[n] = 0;
	if (e && !strcmp(b, want))
		return true;
	fprintf(stderr, "simmotion: -[%s %s] is %s, not what this build knows (%s): CoreMotion stays without sensors\n", cls, sel,
		e ? e : "missing", want);
	return false;
}

__attribute__((constructor)) static void simmotion_init(void)
{
	const char* dir = getenv("X86SIM_MOTION_DIR");
	void* mm = raw_class("CMMotionManager");
	if (!dir || !*dir || !mm || strlen(dir) >= sizeof g_dir)
		return;
	if (!layout_ok("CMAccelerometerData", "initWithAcceleration:andTimestamp:", "@@:{?=fff}d") ||
	    !layout_ok("CMGyroData", "initWithRotationRate:andTimestamp:", "@@:{?=fff}d") ||
	    !layout_ok("CMMagnetometerData", "initWithMagneticField:andTimestamp:", "@@:{?=fff}d") ||
	    !layout_ok("CMDeviceMotion", "initWithDeviceMotion:internal:timestamp:", "@@:{?={?=dddd}{?=fff}{?=fff}{?=fff}iBBBfBBi}{?=f{?=fff}ff}d"))
		return;
	strlcpy(g_dir, dir, sizeof g_dir);
	snprintf(g_state, sizeof g_state, "%s/state", dir);
	g_queue = dispatch_queue_create("com.x86sim.motion", DISPATCH_QUEUE_SERIAL);
	static const struct { const char* sel; IMP imp; } hooks[] = {
		{ "isAccelerometerAvailable", (IMP) available },
		{ "isAccelerometerActive", (IMP) accelActive },
		{ "accelerometerUpdateInterval", (IMP) accelInterval },
		{ "setAccelerometerUpdateInterval:", (IMP) accelSetInterval },
		{ "accelerometerData", (IMP) accelData },
		{ "startAccelerometerUpdates", (IMP) accelStart },
		{ "startAccelerometerUpdatesToQueue:withHandler:", (IMP) accelStartQ },
		{ "stopAccelerometerUpdates", (IMP) accelStop },
		{ "isGyroAvailable", (IMP) available },
		{ "isGyroActive", (IMP) gyroActive },
		{ "gyroUpdateInterval", (IMP) gyroInterval },
		{ "setGyroUpdateInterval:", (IMP) gyroSetInterval },
		{ "gyroData", (IMP) gyroData },
		{ "startGyroUpdates", (IMP) gyroStart },
		{ "startGyroUpdatesToQueue:withHandler:", (IMP) gyroStartQ },
		{ "stopGyroUpdates", (IMP) gyroStop },
		{ "isMagnetometerAvailable", (IMP) available },
		{ "isMagnetometerActive", (IMP) magActive },
		{ "magnetometerUpdateInterval", (IMP) magInterval },
		{ "setMagnetometerUpdateInterval:", (IMP) magSetInterval },
		{ "magnetometerData", (IMP) magData },
		{ "startMagnetometerUpdates", (IMP) magStart },
		{ "startMagnetometerUpdatesToQueue:withHandler:", (IMP) magStartQ },
		{ "stopMagnetometerUpdates", (IMP) magStop },
		{ "isDeviceMotionAvailable", (IMP) available },
		{ "isDeviceMotionActive", (IMP) dmActive },
		{ "deviceMotionUpdateInterval", (IMP) dmInterval },
		{ "setDeviceMotionUpdateInterval:", (IMP) dmSetInterval },
		{ "deviceMotion", (IMP) dmData },
		{ "startDeviceMotionUpdates", (IMP) dmStart },
		{ "startDeviceMotionUpdatesToQueue:withHandler:", (IMP) dmStartQ },
		{ "startDeviceMotionUpdatesUsingReferenceFrame:", (IMP) dmStartFrame },
		{ "startDeviceMotionUpdatesUsingReferenceFrame:toQueue:withHandler:", (IMP) dmStartFrameQ },
		{ "stopDeviceMotionUpdates", (IMP) dmStop },
		{ "attitudeReferenceFrame", (IMP) dmFrame },
	};
	int n = 0;
	for (size_t i = 0; i < sizeof hooks / sizeof *hooks; i++) {
		Method m = own_method(mm, sel_registerName(hooks[i].sel));
		if (!m) {
			fprintf(stderr, "simmotion: CMMotionManager has no %s\n", hooks[i].sel);
			continue;
		}
		method_setImplementation(m, hooks[i].imp);
		n++;
	}
	Method fm = own_method((__bridge void*) object_getClass((__bridge id) mm), @selector(availableAttitudeReferenceFrames));
	if (fm)
		method_setImplementation(fm, (IMP) frames);
	fprintf(stderr, "simmotion: CMMotionManager's sensors come from x86Sim (%d methods; x86sim motion)\n", n);
}
