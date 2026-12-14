# AGENTS.md

Rules for any AI agent working in this repository. Follow them unless the user overrides one for the current task.
Each rule has its reason; when a case isn't covered, act on the reason.

## 1. Build everything on Linux

- **Build every binary, library, test app and resource on Linux** with the Linux toolchain (`build/linux-env.sh`:
  clang, ld64.lld, swiftc, the SDKs in `sdks/`).
  Why: x86Sim is a Linux product; nothing in the product, the release or the setup may depend on a Mac.
- **Never copy files or build output from a Mac into the repo, the release or a user's setup.**
- **Use the Mac (`$X86SIM_MAC`) only for comparison:** run the same app, check or input on Apple's simulator to see
  what Apple does (`tests/apps/sdkcov/ref-mac.sh`) and validate x86Sim's result against it. It is not a build machine.
- **If something truly cannot be built on Linux:** say so in the change, explain why, and look for the Linux path
  before adding any Mac dependency.

### What is not built here, and why (full audit: `docs/LINUX-BUILD.md`)

Do not "fix" these by building or committing them; each is deliberate.

| Piece | Where it comes from | Notes |
|---|---|---|
| Runtimes, Metal toolchain | Downloaded on Linux from Apple, no Apple ID: `x86sim runtime fetch`, `x86sim dev setup metal` | Never copied from a Mac |
| XCTest frameworks, device SDK | The user's Xcode.xip (free Apple ID), unpacked on Linux: `x86sim dev setup sdk --xip` | Apple publishes no XCTest without it |
| Simulator device types (`cli/lib/devicetype*.json`) | Xcode.xip's XcodeSystemResources.pkg, read by core `devicetypes.rs` (`x86sim ctl xip devicetypes`) | Which ones a runtime takes comes from the runtime's profile |
| iPhone Duo 3D model (`V68.usdz`) | The user's Xcode.xip, by core `devicemodel.rs` (`account download-xcode` / `dev setup sdk --xip`) into `~/.local/share/x86sim/devicemodels` | Apple's; never committed or shipped. Without it the Duo shows flat |
| CoreSimulator's in-device parts (SimulatorHID, CoreSimulatorBridge, …) | The user's Xcode.xip, by core `applesim.rs` (`account download-xcode` / `dev setup sdk --xip`) into `~/.local/share/x86sim/applesim` | Apple's; never committed. x86Sim only talks to them (`host/indigohid`). Without them a phone falls back to x86Sim's own `host/simhid` (`X86SIM_HID=auto\|apple\|own\|0`, core `applesim::hid`) and `host/openurl/own.m` (`X86SIM_BRIDGE=auto\|apple\|own\|0`, `applesim::bridge`), chosen at each boot |
| FoundationModels relay (`X86SIM_FM_RELAY`, off by default) | A runtime service, not a build | Apple's on-device model runs only on a Mac with Apple Intelligence; the relay forwards guest requests there |
| `tests/apps/XCTestDemo/build.sh` | Runs `xcodebuild` on the Mac on purpose | Checks that Xcode-made bundles run in `x86sim test` (comparison). Linux-built tests are covered by `x86sim test --spm` |
| Fixtures only an Apple framework can write (sdkcov's `res/*.mov`, `res/sdkcovGK.sks`) | Guest programs built here and run on a phone: `tests/apps/sdkcov/res/sdkcovRes.sh` | |

## 2. Stop processes by PID only

- **Kill by PID, never by pattern.** Keep the PID of everything you start (`$!`, a pidfile, the `pid` a tool returns)
  and `kill <pid>`.
- **Never use `pkill -f` or `killall`.**
  Why: a pattern also matches your own shell's command line (which contains the pattern) and kills it, and it can
  hit the user's processes (another phone, a running build).
- **Stop a phone with its own stop** (`x86sim stop`, `x86sim aot --device <name> sim stop`, or the MCP tool
  `sim_stop phone=<name>`), never with a signal to Darling processes.

## 3. Keep work files out of /tmp

- **Put your work files in `~/scratch/<task>`** (one directory per task): downloads, logs, rigs, browser profiles,
  build output.
  Why: /tmp is RAM (tmpfs); what you leave there stays in memory or swap until reboot.
- **Point tools that use the temp dir at it too:** `export TMPDIR=~/scratch/<task>/tmp` before headless Chrome,
  cargo/skia builds, AppImage runs, test harnesses and the like.
  Why: each of these leaves 100+ MB per run in /tmp otherwise.
- **Use /tmp only with a real reason** (a socket path that must be short, something small that must be in RAM), and
  remove it as soon as you're done.
- **Clean up when the task ends,** including after a failed or abandoned run: delete your `~/scratch/<task>` and
  anything you made in /tmp. Delete only what you created; never clear other people's files in /tmp.

## 4. Hub web UI

- **Before any change to `tools/launcher/web` (the hub page), load and follow `.claude/skills/hub-ui/SKILL.md`.**
  It requires: accessible to people and AI agents (WCAG 2.2 AA, checked by `tests/hub-web/a11y.mjs`), Tailwind
  defaults, strict CSP, conventional Dioxus.

## 5. Credit AI agents

- **End every commit an AI agent helped make with a `Co-Authored-By:` trailer** naming the agent and model actually
  used, e.g. `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
  - One trailer per model that wrote code or made design decisions in the commit; git takes any number.
  - Helpers that only searched, read files or collected output need none.
  - An orchestrating agent adds the trailers of the models it ran. Work carried over by hand from another tool gets
    its trailer from whoever carried it.
  - A commit no agent touched has none.
- **End every pull request an AI agent helped make with a line saying so,** naming the agent or models (e.g.
  "🤖 Generated with [Claude Code](https://claude.com/claude-code)").
- **Hold contributors' pull requests to the same rule.** One whose commits or description lack the credit gets the
  `waiting: author` label and is not merged until the commits are amended (`git commit --amend` / `git rebase -i`,
  adding the trailer), force-pushed, and the description updated. Reviewing it can go ahead meanwhile.
