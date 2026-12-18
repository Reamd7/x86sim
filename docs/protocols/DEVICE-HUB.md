# Device hub: Apple-simulator tooling on x86Sim's phones

Tools built for Apple's simulators on a Mac find them with `xcrun simctl list devices --json` and watch and drive
them through a helper on the Mac. T3 Code's Device panel is one: it reaches Expo's device hub through its own server,
lists the hub's iOS simulators, plays one as H.264 and sends touches, keys and buttons back. Such tools offer iOS only
on macOS. x86Sim answers both halves for its phones on Linux, so the same tools can show them:

- **`xcrun simctl list`** (x86Sim's `xcrun`, `core/src/dev/xcrun.rs`) lists the devices with Apple's keys: UDID,
  state, `deviceTypeIdentifier`, `dataPath`, `logPath`. Next to each device's `data/` it keeps a `device.plist` with
  Apple's keys, as CoreSimulator does in `Devices/<UDID>/` (`core/src/simdevice.rs` `sync_device_plist`).
  Expo's device hub reads `lastUsedAt` there and hides a simulator without one.
- **The hub** (`x86sim serve`) answers Expo's device hub's routes for the phones (`core/src/share/devicehub.rs`), with
  the hub's own tokens, phones, streams and input. Nothing is re-encoded: the hub's H.264 stream (`video.rs`, one
  encoder per stream for every viewer) is rewrapped.

This is a capability Apple's simulator doesn't have (docs/PARITY.md, For agents): it makes Mac-only tooling work
with x86Sim's phones. Checked against Expo's device hub 0.26.1 (the version T3 Code installs) and T3 Code's Device
panel.

## Routes

Every route needs one of the hub's tokens (`Authorization: Bearer`, as a device hub client sends it; `?t=` or the
page's cookie also work). A POST there takes a bearer token in place of the page's `X-X86sim` header. A browser can
send neither across sites without a preflight, which the hub refuses. Starting, stopping and input are for control
links; a view link can list and watch. A link limited to one device sees only that one. A phone is named by its
UDID (what simctl and the device hub use), its folder or its name.

| Route | Answer |
|---|---|
| `GET /readyz` | `ok` (no token: it says only that the server is up) |
| `GET /api/devices` | `{"simulators": [{id, name, version, platform: "ios", booted, physical: false, model, supported}], "emulators": [], "errors": []}`: the iPhones and iPads with an installed runtime, by UDID, booted as `simctl list` says |
| `POST /api/devices/boot`, `/api/devices/shutdown` `{"platform", "id"}` | `{ok, id, error?}`: the hub's own Start / Stop |
| `POST /vendor/serve-sim/grid/api/start` `{"udid"}` | `{ok, id}`: ok when the phone runs (its stream is ready) |
| `POST /vendor/serve-sim/grid/api/shutdown` `{"udid"}` | as `/api/devices/shutdown` |
| `GET /vendor/serve-sim/helper/<udid>/stream.avcc` | the video, below (`w`, `q`, `fps` as the hub's own socket takes them: 720 px wide, medium, 30 fps by default) |
| `GET /vendor/serve-sim/helper/<udid>/stream.mjpeg` | `multipart/x-mixed-replace; boundary=frame`, one JPEG a part |
| `GET /vendor/serve-sim/helper/<udid>/config` | the screen, as the input socket's `130` message |
| `GET /vendor/serve-sim/helper/<udid>/health` | `{"status": "ok"}` |
| WebSocket `/vendor/serve-sim/helper/ws?device=<udid>` (or `helper/<udid>/ws`) | input, below |

A device stream that is not running answers 409. The stream ends with the token, with the viewer, or when the phone
stops.

## Video: `stream.avcc`

A chunked HTTP body of messages, each a 4-byte big-endian length (the kind byte included), a kind byte and the payload:

| Kind | Payload |
|---|---|
| 4 seed | a JPEG of the screen now, sent first: shown until the first picture decodes |
| 1 description | an avcC record (ISO/IEC 14496-15 AVCDecoderConfigurationRecord: profile, compatibility and level from the SPS, 4-byte NAL lengths, one SPS, one PPS). The page's decoder takes it as WebCodecs' `description` and its codec string from bytes 1..3 (`avc1.42c020`) |
| 2 keyframe, 3 delta | one access unit: its NAL units, each after its 4-byte big-endian length; no start codes, parameter sets or delimiters |
| 7 end | the phone stopped |

`Rewrap` turns the encoder's Annex B access units into these. A description goes out first and again whenever the
parameter sets change (a new size after a rotation). Samples start at the first key frame after it. A viewer that
falls behind waits for the next key frame, as every viewer of the hub's streams does.

## Input: the WebSocket

Each message is a kind byte, then JSON for most kinds. From the server:

| Kind | When |
|---|---|
| `131` | at once, for a control link: input is taken (a view link gets none) |
| `130` + `{width, height, orientation, inputUnavailable, keyboardUnavailable}` | at once and when it changes: the picture's size upright in device pixels, `portrait` / `portrait_upside_down` / `landscape_left` / `landscape_right` |
| `145` + `1` / `0` (or `{requestId, ok}`) | the answer to a gesture's end (17) |
| `143`, `144`, `147` | a two-screen phone's hinge requests (15, 16, 19), refused: its hinge is driven from the hub's page, and the screen message does not offer one |

From the client, each mapped onto the hub's own input (`server.rs` `Input`, which also serves the browser view):

| Kind | Message | The hub's input |
|---|---|---|
| 3 | `{type: begin\|move\|end, x, y}`, 0..1 of the picture upright | `touch down\|move\|up`; edges marked as Apple's Simulator marks them (the hub's rule, not the message's `edge`) |
| 5 | `{type, x1, y1, x2, y2}` | `touch2` |
| 4 | `{button: home\|lock\|side}`, `{button: app_switcher}`, `{page: 12, usage}` | a press, the app switcher, a consumer-page usage |
| 6 | `{type: down\|up, usage}` (HID keyboard page) | `key` |
| 7 | `{orientation}` | `orientation` (Device > Orientation) |
| 9, 10, 12 | memory warning, `{delta}` crown, toggle software keyboard | `sys`, `crown`, `sys` |
| 11 | `{dx, dy, x, y}`: the scroll in parts of the screen, the pointer 0..1 | `wheel` (in pages of the picture) |
| 17 | `[17]` or `{requestId}` | answered with `145` once what came before is done; ok unless an input failed since the last one |

Other kinds are ignored. Input runs in order on the socket's thread. What a viewer holds down is let go when the
socket closes.

## Pointing a device hub client at the hub

A device hub client needs two things: the hub's address and a token.

- **The hub's address and a control token:** `x86sim serve --bg` (127.0.0.1:7380). Use the main control token
  (`x86sim serve status`) or a control link limited to one phone (`x86sim serve link --control --phone NAME`).
  Elsewhere than this machine, use a tunnel (`--tailscale`, `--cloudflared`) and its HTTPS address.
- **T3 Code** keeps a device hub's address and token per device host and proxies the panel's requests to
  `<address><path>` with `Authorization: Bearer <token>`. It starts Expo's device hub itself and offers iOS only on
  macOS, so it needs a way to take this hub as the device host's address and token, with iOS allowed. What T3 Code
  would change is kept outside this repository; no binary is patched.
- **Screenshots:** T3 Code takes them itself with `xcrun simctl io <udid> screenshot` on the device host, which
  x86Sim's `xcrun` does not answer. The hub's own `GET /api/phones/<folder>/screenshot.png` is the same picture.

Not here: Expo's device hub's WebRTC transport, recording, network capture, accessibility routes, app grid and
camera. The panel uses the H.264 stream and the input socket.
