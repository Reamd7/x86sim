# Motion sensors for apps

What `CMMotionManager` reads in a device's third-party apps: accelerometer, gyro, magnetometer and device motion
(attitude, gravity, user acceleration, rotation rate, calibrated field, heading), through its push APIs
(`start...UpdatesToQueue:withHandler:`) and pull APIs (`accelerometerData`, `deviceMotion`, ...), with every
`...Available` flag true and `availableAttitudeReferenceFrames` all four frames. Apple's simulator has none of this.
Guest side `host/simmotion/simmotion.m` (`libsimmotion.dylib`) and its loader in `host/simshim/compat/simshim.c`;
host side `tools/launcher/core/src/motion.rs`, used by `x86sim motion` (`bin/ax_parts/motion.rs`).

## Why a stand-in

In the iOS 27.2 runtime's CoreMotion every public `CMMotionManager` method is "if `+[CMMotionManager
virtualAlmondDevice]` is set, send it the same message, else NO / nil". That object can only be set when
`[[NSProcessInfo processInfo] isiOSAppOnMac]` is true on a device class that MobileGestalt's `IsSimulator` never
gives (an iOS app on a Mac). The device implementations behind it (locationd's `com.apple.locationd.registration`
connection, the `...NoSim` methods) are never reached, so nothing a phone runs (locationd, the
`CMDeviceStateManager` notification the hinge uses, a HID service in backboardd) changes what an app reads. The
stand-in replaces those public methods in the app's own process.

## Loading

libsimshim is in every process. It does nothing unless `X86SIM_MOTION_DYLIB` is set (mksimdevice sets it with
`X86SIM_MOTION_DIR`, `<device>/data/x86sim-motion` as the guest sees it, when the device feature `motion` is on: off by
default, `x86sim motion set` / `play` turn it on from the next start) and the executable is a third-party app or
extension (under `.../Containers/Bundle/Application/`). Then it dlopens the library when CoreMotion is loaded: at
launch (UIKitCore links CoreMotion, so every UIKit app has it), or right after the `dlopen` that brought it (a Unity
app's UnityFramework). System processes (SpringBoard's and UIKit's motion effects) keep Apple's simulator behaviour. iOS only.

libsimmotion checks the types of the CoreMotion initializers it uses (`-[CMAccelerometerData
initWithAcceleration:andTimestamp:]`, `CMGyroData`'s and `CMMagnetometerData`'s, `-[CMDeviceMotion
initWithDeviceMotion:internal:timestamp:]`) against the runtime and leaves CoreMotion alone when one differs. The
objects an app gets are CoreMotion's own: `CMDeviceMotion` builds its `CMAttitude` from the sample's quaternion and
derives gravity from it, so roll, pitch, yaw, the rotation matrix, descriptions and coding are Apple's.

## Behaviour

- Intervals default to 0.01 s and are clamped to at least 0.01 s, as CoreMotion's. A handler gets a sample at each
  interval on its queue, at most two waiting there. Pull reads take the source at the moment of the call while the
  sensor runs, the last sample after a stop, nil before any start.
- Device motion: with `xArbitraryZVertical` / `xArbitraryCorrectedZVertical` the yaw starts at 0 (the frame's x is
  where the device pointed at the start), the calibrated field reads 0 with accuracy uncalibrated and `heading` -1, as
  on a device; with the north frames the attitude is the source's, the field has accuracy high and `heading` is where
  the device's top points (its back when upright), clockwise from north.
- The source's reference frame: x magnetic north, z up. Lying face up with no yaw the device's right edge points north.

## The state file

`<device>/data/x86sim-motion/state`, replaced by rename; libsimmotion looks at it (a `stat`) at most every 100 ms.
Missing: lying face up, still, in the earth's field of a mid latitude (22 uT north, 42 uT down).

```
{"mode": "set", "since": <unix time>, "sample": {"q": [w, x, y, z], "ua": [x, y, z], "rr": [...], "mf": [...], "acc": [...]}}
{"mode": "play", "file": "play-<pid>-<ns>.bin", "start": <unix time>, "rate": 1.0, "loop": false, "samples": N, "duration": S}
```

`q` turns the device frame into the reference frame (CMAttitude's roll, pitch, yaw are its Z-X-Y Euler angles); `ua`
user acceleration and `acc` the raw accelerometer in g (face up: 0, 0, -1), `rr` rotation rate in rad/s, `mf` field in
microtesla, all in the device frame. A play file holds 17 little-endian doubles a sample: seconds from the start, then
the sample's 16 values in that order. An app reads the sample at `(now - start) * rate` (wall clock, modulo the
duration when looped), interpolated between neighbours (vectors linearly, the attitude normalized-linearly); after the
end it rests in the last attitude (no rotation, no user acceleration).

## Recordings (`x86sim motion play`)

CSV with a header row, or JSON (`[{...}, ...]` or `{"samples": [...]}`). Column and field names are compared in lower
case without punctuation (`gravity_x`, `gravityX` and `{"gravity": {"x": ...}}` are one); vectors in JSON may be
`[x, y, z]`, a quaternion array is `[x, y, z, w]` (CMQuaternion's order).

| what | names | missing |
|---|---|---|
| time (s) | `t`, `time`, `timestamp`, `seconds_elapsed` | required; made relative to the first sample |
| attitude | `qx qy qz qw` / `quaternion`; else `roll pitch yaw` (radians) / `attitude` | from gravity, else from the accelerometer's direction (yaw kept) |
| gravity (g) | `gravity` | from the attitude |
| user acceleration (g) | `user_acceleration`, `user_accel` | accelerometer minus gravity, else 0 |
| rotation rate (rad/s) | `rotation_rate`, `gyro` | from the attitudes around the sample |
| magnetic field (uT) | `magnetic_field`, `magnetometer`, `mag` | the earth's field turned into the device frame |
| accelerometer (g) | `acceleration`, `accelerometer`, `accel` | gravity plus user acceleration |
