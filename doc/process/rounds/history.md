# Project history and current round

This file is the project's round record: how the project got here, the decisions in force, the lessons that changed how we work, the open topics, and the current round. Process rules live in [agentic-workflow](../../../agentic-workflow/README.md); architecture lives in [doc/architecture.md](../../architecture.md).

**How this file is used.** It is the blackboard of the current round. A new piece of work adds its state and log under [Current round](#current-round). When the work ends, its lasting decisions, lessons and open topics are folded into the numbered sections, and its log is deleted. Git keeps the old text, including the full logs this file was condensed from.

"User" marks a ruling by the project owner; the rest are coordinator or maintainer rulings that still shape the product. Dates are 2026, month-day.

## 1. Timeline

| Dates         | Release                           | What shipped                                                                                                                                                                                                                                         |
| ------------- | --------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 10-20/21      | —                                 | Rebuild: core UI, menu model, plugin UI, API negotiation (67 core requests settled); basic playback in the core; OS code only in `platform/`; first `unsafe` crates (PiP, GPU)                                                                       |
| 10-21/22      | —                                 | macOS GPU rendering (OpenGL into IOSurface, software fallback) and system PiP                                                                                                                                                                        |
| 10-22/25      | 0.4–0.5.0                         | Slint 1.18.1, Plugin Store (signed index, revocation, sideload), installers (DMG, Inno Setup, portable zip), own visual identity, English + 6 UI languages, Vestra Player AI 2.x                                                                     |
| 10-25/28      | 0.5.1–0.5.13                      | Windows 4K60 (30 → 60 fps), keyframe seeks, hover thumbnails, plugin management, built-ins in one shared Node process (≈1.1 GB → ≈60 MB), session storage, render modes                                                                              |
| 10-27 – 11-01 | 0.5.14–0.6.3                      | Lazy activation (behind a flag), Windows GPU path via wgpu/D3D12 (off by default), AI upscaling experiment, video primitives, large lists on ListView                                                                                                |
| 11-02/03      | 0.6.4–0.7.1, SDK 1.6.0            | Plugin process supervisor (B0–B7): one supervisor for every plugin process, on-demand start, restart policy, memory limits                                                                                                                           |
| 11-03/04      | 0.7.1–0.7.5, SDK 1.6.1–1.6.3      | Release version split from the host version (host reused by input hash); sidebar tabs on demand with » overflow                                                                                                                                      |
| 11-07/11      | 0.7.6, SDK 1.6.4–1.7.x            | Menu redesign: command palette, shortcut hints, host-owned button strip, `adjust` slot with Picture/Audio/Subtitles/Playback panels, slim right-click menu; no AccessKit; SDK 1.7.0 layering and docs refactor                                       |
| 11-09/12      | 0.8.0–0.8.2, SDK 1.7.x            | Clip Export store plugin (capture split: built-in keeps snapshots); Ask Vestra runs commands with approval sheets; AMD Motion Smoothing plugin; VestraBili retired                                                                                   |
| 11-13         | 0.8.3–0.8.4, SDK 1.7.20–1.8.0     | SDK 1.8.0 "plan A": additions only, existing behaviour frozen; `plugin.mpv` pass-through; Clip Export Highlights (local audio model)                                                                                                                 |
| 11-14         | 0.9.0, SDK 1.9.0                  | Capability declarations abolished as behaviour switches; per-panel compilation; explicit state reads; Silence Skipper and Loudness plugins                                                                                                           |
| 11-15         | 0.10.0–0.10.1, SDK 1.10.0         | Release A of events and triggers: `plugin.trigger()`, `plugin.player.stream(fn)`                                                                                                                                                                     |
| 11-15/21      | 0.10.2                            | Core thread: plugin requests, supervisor, triggers and playback control on their own thread; the UI thread is a client                                                                                                                               |
| 11-21/22      | 0.10.3                            | Guest windows ("play in a new window", Chrome's guest model); README refresh                                                                                                                                                                         |
| 11-23         | 0.11.0–0.11.3, SDK 1.11.0–1.11.3  | Release B: `subscribe()`/`onChange()` removed, every plugin migrated; capability permission lists removed; NVIDIA motion smoothing on our libmpv with FFmpeg 9.1 (0.11.1)                                                                            |
| 11-26         | 0.11.4–0.11.5                     | Fullscreen pointer freeze on AMD-driven built-in panels fixed (a tiny click-through window keeps DWM composing)                                                                                                                                      |
| 11-26/27      | 0.11.6                            | First public release: macOS signed and notarized again, branded DMG; docs cleaned for open-sourcing                                                                                                                                                  |
| 11-27/28      | 0.11.7–0.11.12, SDK 1.11.4–1.11.5 | Picture-in-Picture under Tools; Apple Motion Smoothing on macOS: our own macOS libmpv with the VideoToolbox filter `vtfrc` (0.11.12), SDK engine `"apple"`, store plugin `zysilm.applemotion`; VestraTube reads YouTube's LockupView results (0.5.7) |

## 2. Decisions in force

### Principles and process

- **Plugins are independent; the core does not know plugins.** Shared needs become general core capabilities; nothing for one plugin's special need; no compatibility layers; nothing built ahead of a user (user, 10-20).
- **One public API** `vestra/1` for built-in and third-party plugins (user, 10-26). SDK removals need no shims or messages while the owner is the only plugin author (user, 11-21); SDK version bumps are asked, not assumed (user, 11-23).
- **First-party Rust forbids `unsafe`** except isolated crates under `src/host/unsafe/` with SAFETY comments, checked by the unsafe-policy script (user, 10-21).
- **Follow established practice** (mpv and mainstream players; Chrome, VS Code for plugin models) without asking; ask only real trade-offs (user, 10-27). An explicit earlier ruling beats precedent (user, 11-10).
- **Refactors change names only**: any behaviour difference fails, tests and TestHost are never edited to pass, and differential checks prove it (user, 11-13).
- **One change, one merge**: each reviewed change merges to main on its own; no batch branches (user, 11-11).
- **Architecture issues go to the user before merge** (coupling, new host duties, bloat); bloating features are usually dropped (user).
- **When the user is away**, the coordinator takes the recommended option, records it and continues (user, 11-16); implementing agents decide open design points with reasons (user, 11-13).
- **Remote CI**: SDK, plugins and page repos rely on remote CI; the player runs local `ci:local` and its remote CI is paused until the repository is public (user, 11-21). SDK releases never wait on macOS runner capacity (user, 11-02).
- **Every media test runs silent** (user, 11-23).
- **Round records are condensed here** at the end of each round (user, 11-03).

### Plugin platform

- **Plugin management is install, uninstall, disable and enable**; no rollback. Built-ins can be neither uninstalled nor disabled; they run in place and update with the player. The Plugin Store is the only management UI and works offline (user, 10-26). A disabled plugin stays disabled across updates (11-02).
- **Built-ins share one Node process**; trust comes from provenance, never a manifest field; a hang or unattributed crash restarts all members (user, 10-27).
- **One supervisor decides when every plugin process exists**; on-demand start for everyone, no lazy modes (user, 11-02). Limits: idle 30 s, start 60 s, stop grace 5 s, 512 MB JS heap per own process, process budget `clamp(physMiB/2 × 0.30 / 85, 3, 16)` (user, 11-02).
- **Session storage** survives reload, upgrade, crash and standby; cleared on disable, uninstall and quit; 1 MiB per plugin (user, 10-27).
- **Events and triggers** replace high-frequency streams: `plugin.trigger(name?)` → `.firesOn(condition)` → `.enter`/`.leave` → `.off()`; state through `plugin.player.stream(fn)` with `.stop()`; a stream opened in `activate()` keeps the plugin for that run (user, 11-14).
- **`when` vocabulary** may cover SDK-exposed state, never per-plugin words (user, 11-23).
- **No capability permissions or disclosure**: no permission lists, no SDK scanner, no CI capability scan; a manifest `capabilities` field is an ordinary unknown-field error. Protection is official review, the signed index and revocation; host API boundary checks stay (user, 11-16, 11-21).
- **No OS sandbox for plugins** (user, 11-03/04): plugins run in Node; no ecosystem sandboxes full Node meaningfully.
- **Large lists** live in the host and show with ListView (user, 10-31). **Sidebar tabs on demand**: no cap, » overflow; only the current tab keeps its plugin running (11-04).
- **Guest windows** are separate host processes with a temporary profile: empty plugin data, read-only keychain and packages, no store changes, never the main window (user, 11-21).
- **Plugin-supplied temporal processing** (frame interpolation) is a long-term goal, not scheduled (user, 11-23).

### Interface

- **Slint mechanisms over hand-rolled code** (ListView, std-widgets, menus); one compact Vestra widget set; Slint pinned exactly (user, 10-31).
- **No screen-reader accessibility**; built without Slint's `accessibility` feature (user, 11-07).
- **Menus → task panels**: built-in menus replaced by graphical panels in the `adjust` slot, shortcut hints and a command palette; a slim right-click menu; a host-owned button strip with » overflow (user, 11-07 – 11-11).
- **Window state** (size, position, maximized) is remembered; fullscreen is not (user, 11-07). Escape toggles fullscreen (user, 11-01, reaffirmed 11-10). On-top default is "Never" (user, 11-15).
- **No new visible UI without the user's yes** (user).
- **Languages**: English source plus zh-Hans, ja, ko, de, fr, es; plugins write no translation code (user, 10-24). **Fonts**: system UI fonts with a CJK fallback ending in bundled Noto Sans CJK SC.
- **Mouse**: a click on the video plays or pauses; double click unbound (user, 10-26).
- **No compile cache and no hide-instead-of-destroy for windows** until an experiment bounds the memory (user, 11-03).

### Playback and media

- **Basic playback actions belong to the core**, usable without any plugin (10-20).
- **Keyframe seeks** on by default, one switch, never a second exact seek (user, 10-26/27). **Seek thumbnails** on for local files, after playback starts, software decode only (user, 10-26).
- **Recording and capture are general host features** for any playing source (user, 11-07); the built-in capture plugin keeps snapshots, clip export is the Clip Export store plugin (user, 11-09).
- **Ask Vestra runs commands only**, with approval sheets; no picture effects or shaders yet (user, 11-11/12).
- **Audio hold rearms before audio starts, never while it starts** (12-07, #525): the `ao-reload` runs before loadfile, before resume from a pause, and before a seek-from-end that resumes; play at the end stays at the end. Fixes "Playing but stuck at the first frames" (0.11.15: 16 of 18 starts in a realistic harness).
- **Audio hold 30 min, like PotPlayer** (owner, 12-07, #526): the Windows audio hold keeps the device running for 30 min in a pause and at the natural end, then releases; Stop/failed/no source release at once; GPU warm keeps its own 180 s. Verified: Vestra-specific output opens per session 3.14 → 0.75 in 10 000 simulated sessions (PotPlayer model 0); measures exposure, not the driver fault.
- **Audio stall detector** (owner, 12-07, #528): while playback should advance, 4 s without forward progress reopens our output once, then falls back to ao=null (picture plays on); restored before each load and on a device change; logged to host.log, no UI. A notice is the owner's decision (open).
- **A stalled Windows shared audio engine is a driver/APO fault, not ours to repair**: no exclusive-mode reset as a product feature (it kicks other apps' shared clients; effect seen once). Restarting the audio service is not a user remedy (owner, 12-07).

### Rendering

- **Windows GPU rendering ships off by default**; only Video ▸ GPU Rendering or `VESTRA_RENDER=gpu` turns it on (user, 10-31). mpv D3D11 frames in D3D12 shared textures, shown in wgpu windows.
- **One render-mode decision** with a denylist, a local override file and a crash guard (user, 10-28). Hybrid laptops use the high-performance GPU (user, 10-31).
- **The UI reaches the display rate even in CPU mode** (user).
- **macOS stays on OpenGL with a software fallback**; PiP is the system PiP on macOS only (user, 10-21).
- **Video playback keeps the display awake under every renderer, on battery too, and releases it on pause and for audio only** (as mpv, QuickTime, IINA, VLC; 12-08, #532: the hold had followed software frames only, so a MacBook on battery went dark under GPU rendering).
- **AI upscaling and motion smoothing are offered by plugins** (RTX VSR in Picture ▸ Rendering; AMD, NVIDIA and Apple Motion Smoothing as store plugins) (user, 10-27, 11-12, 11-22, 11-27).
- **macOS motion smoothing is Apple's VideoToolbox frame interpolation** in our own macOS libmpv (`vtfrc`: low-latency interpolator where the size fits, else the regular one); a size is refused only after two far-behind playbacks, cleared when the mode is set again; virtual Macs are refused (user, 11-27/28: released as is, 1080p Double holds on an M2 Air, Match Display at 1080p does not).

### Packaging and releases

- Bundled Node 26; installers on GitHub Releases; macOS arm64 from 15.0, signed and notarized ([macos-signing.md](../../releases/macos-signing.md)); Windows per-user installer plus portable zip; release notes at `doc/releases/v<version>.md` (user, 10-22).
- **Decided releases go ahead without a final go**; the update check is on by default (user, 11-01, 11-12).
- **Release the player less often; extend features mainly through plugin updates** (store or built-in plugin updates); player-only fixes are batched unless a user-facing bug cannot wait (user, 11-28).
- **The macOS libmpv is built by us** (`build-macos.sh`, the Windows build's mpv commit and patches plus `vtfrc`, Homebrew's FFmpeg) in `deps.yml` on macos-15 with Xcode 26; minimum macOS stays 15.0 (11-28).
- **The release version is separate from the host version**; a release reuses a published host whose inputs hash the same (`host.json`) (11-03).
- **Tags are never moved and nothing is force-pushed**; a tag whose run fails ships as the next patch (user).
- **GPL source is published with the public release**; no written offer before it (user, 11-23).

## 3. Lessons that changed how we work

Most lessons are rules in agentic-workflow.md, with their evidence. These are not, or explain a rule:

- **Measure before believing.** Three Windows frame-rate hypotheses were refuted by data; count frames the window actually presents.
- **Predictions about plugin behaviour were wrong by a wide margin**; measure, then fix with API work, not tuning.
- **Record every half of a ruling** and what it supersedes.
- **Real-machine GUI tests catch what unit tests cannot** (lost modifier keys, flashing recomposition, driver-specific white windows, a pointer freeze below DWM that no measurement saw).
- **Framework and driver facts are checked, not assumed** (Slint popups and layout timing; AMD adapter mismatches; a display-sized window triggering a mode switch).
- **A "behaviour frozen" refactor needs a differential check**: the first SDK 1.8 plan changed behaviour through declarations that also steered start-up; a 448-state old-vs-new check later caught eight changed command states.
- **`[skip ci]` in a tagged commit also suppresses the tag-push release run**; dispatch the release workflow on the tag instead.
- **Node 26 can deadlock in `process.exit` with a GC worker**; scripts set `process.exitCode` and return.
- **A headless measurement is not the player.** vtfrc doubled 1080p with 0 drops in an offscreen harness, but in the real player (window drawing on the same GPU) 1080p Match Display and 1080p30 fell back on an M2 Air; GUI numbers (`VESTRA_FRAME_LOG`) decide.
- **CI's macOS runners are virtual Macs.** A filter calling VideoToolbox on mpv's thread hung a test for 57 minutes there; real-hardware paths need deadlines in tests and must never block mpv's thread.
- **Count a stalled player's progress through its own API, not screenshots.** PotPlayer "played fine" by window hashes but advanced 1.3 % of real time on the stalled endpoint (WM_USER time query). A stalled engine is tested with a bare client from an independent process, before blaming the player.
- **Stress statistics need their conditions stated.** Compressed timing, a freshly rebuilt engine graph and a loopback client (OBS) attached bound what a null result says; small counts give "unknown", not a percentage.

## 4. Open topics

| Area                                                                                                  | Topic                                                                                                                                                                                        | Next step                                                                                |
| ----------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------- |
| Release                                                                                               | Windows code signing                                                                                                                                                                         | After the public release (SignPath Foundation needs a public repo and CI-built releases) |
| Interface                                                                                             | Whether a hidden sidebar should stand by the current tab's plugin                                                                                                                            | User decision                                                                            |
| Supervisor                                                                                            | Store shows "Running" for a plugin in standby; hang attribution inside the shared runner                                                                                                     | `store.ts`, `shared-runner.ts`                                                           |
| Platform                                                                                              | Uninstall with data removal deletes the directory inline                                                                                                                                     | `package_manager.rs`                                                                     |
| Rendering                                                                                             | Windows Auto still resolves to CPU (GPU default not decided)                                                                                                                                 | `host/rendering.rs`                                                                      |
| Rendering                                                                                             | Slint upgrade for present mode, latency and surface access (upstream slint-ui/slint#14969)                                                                                                   | Slint pinned                                                                             |
| Rendering                                                                                             | `unsafe/gpu-probe` still in the tree; wgpu Vulkan/GLES backends compiled in                                                                                                                  | Remove or reduce to a test                                                               |
| Rendering                                                                                             | PiP on Windows and Linux                                                                                                                                                                     | `pip_unsupported.rs`                                                                     |
| Hardware                                                                                              | Never-run cases: Intel GPUs, WARP/RDP, device loss in cooldown                                                                                                                               | When hardware is at hand                                                                 |
| Online                                                                                                | Preview thumbnails for network sources; re-resolve an expired stream URL mid-playback                                                                                                        | Host API needed                                                                          |
| AI                                                                                                    | Web search for Vestra Player AI                                                                                                                                                              | Needs rulings (paid, default off, security)                                              |
| Fullscreen                                                                                            | Report the AMD cursor stall to AMD; recheck the unmerged fullscreen-entry branch                                                                                                             | Coordinator                                                                              |
| Plugins                                                                                               | Browser video bridge ("play in Vestra" from websites)                                                                                                                                        | Discuss with the user                                                                    |
| Motion                                                                                                | `vtfrc-no-block`: no VideoToolbox call on mpv's threads (support query off-thread with a timeout); then reconsider refusing virtual Macs                                                     | Reviewed branch waits for the next batched player release                                |
| Motion                                                                                                | Size learning: no strike while the converter was never ready; strikes never expire                                                                                                           | Maintainer                                                                               |
| Rendering                                                                                             | macOS presenter shows ~45 of 48 frames/s in Double on a 60 Hz display                                                                                                                        | Maintainer, measure with `VESTRA_FRAME_LOG`                                              |
| Interface                                                                                             | Right-click menu shows a checkmark before Play/Pause while paused; Apple status line reads "30 → 30" until output is measured                                                                | Interaction lead / applemotion author                                                    |
| SDK                                                                                                   | `no-gpu` docs should mention virtual Macs                                                                                                                                                    | Next SDK patch                                                                           |
| Plugins                                                                                               | VestraTube: Retry after a failed continuation reuses it; unread nodes in mixed pages are not logged; live test does not tell layouts apart                                                   | Its author                                                                               |
| Plugins                                                                                               | clipexport highlights drag test flaky on the macOS runner (PR #83)                                                                                                                           | Its author                                                                               |
| Audio                                                                                                 | Windows shared-engine stall (Realtek ALC298 + THX APO, 12-06, 27 h, 0 events): trigger unknown; short (≤6 s) endpoint-wide stalls reproduced ~1/570 stream starts. Report C:estra            |
| esearchaudio-engine-stall.md (§6 mitigation, §7 owner experiments, forensics for the next occurrence) | Owner: armed stall detector (silent video fallback, re-probe per file), its notice (new UI), release with #525; owner experiments (OBS closed, enhancements off, ETW)                        |
| Audio                                                                                                 | Hold edge case: the release after a 30 min pause moves the position ~0.4 s; within ~0.3 s of the end it flips to Ended and auto-advances (does not hang; same before #526, then after 180 s) | Maintainer, low priority                                                                 |
| Audio                                                                                                 | Real-device check of resume after a long pause and seek-from-end since #525 (reload runs while paused), Realtek and Bluetooth                                                                | Coordinator, when the screen is free                                                     |
| Power                                                                                                 | Windows real-device check of #532 under GPU rendering (`powercfg /requests`: playing → DISPLAY, paused → none); low: a paused PiP open/reshow/resize holds ≤ 1 s extra                       | Windows coordinator, when the screen is free                                             |

## 5. Superseded

Kept so that old commits and comments make sense:

- **Lazy activation** (`VESTRA_LAZY`, `lazy.rs`) → the supervisor (0.6.7–0.7.0).
- **Plugin Manager plugin and rollback** → the Plugin Store, no rollback. **Seeding built-ins** → built-ins run in place.
- **"No GPU rendering on Windows main"** → on main, off by default. **D3D11 → OpenGL bridge and a Vulkan path** → wgpu/D3D12.
- **Fullscreen keys Enter, Alt+Enter, F11** → Escape only.
- **Gapless playback (preload)** → "fast advance". **The "classic" theme** → removed.
- **Bottom-bar buttons contributed per plugin (eight)** → host-owned strip with » overflow. **A sidebar tab cap** → no cap.
- **SDK patch bumps by default** → bumps asked per release (minor bumps 1.7–1.11).
- **Capabilities as declarations, then as a code scan with disclosure (SDK 1.8.0)** → removed entirely (11-16, Release B).
- **`subscribe()`/`onChange()`** → `plugin.player.stream(fn)` and triggers (SDK 1.11.0).
- **Core loop on Slint's event loop** → the core thread (0.10.2).
- **Player repository private until release** → public with 0.11.6.

## Current round

### State

No project is running. The last one, Live TV with VestraTube 0.5.8 and the update marks, ended 12-22.

### User rulings (this project)

- 12-22: browse many channels in one list and play the one clicked, like VestraTube's sidebar, plus search, country, category and favourites. Not several channels at once.
- 12-22: YouTube sources are not needed; what matters is that a channel plays.
- 12-22: avoid SDK changes; when one is unavoidable, tell the owner, who decides.
- 12-22: VestraTube 0.5.8 (fresh session when YouTube refuses one) approved; ships alongside.
- 12-22: Live TV remembers the channel watched last across a restart but never plays it by itself (coordinator: first row of the unfiltered list, selected).
- 12-22 (after trying Live TV): favourites get an entry in the category filter; the country filter must be searchable; the window title need not show the channel name.
- 12-22 (side lane, update marks): store button gets a blue dot, the player update its own blue circle-arrow button; the owner approved the player change and a small SDK release for it. Player part ships with the next player release.
- 12-01 (GPU Picture effects, done): colour, hue, sharpen and deband stay processing-chain nodes; under GPU rendering the host runs them as mpv render options during playback and as lavfi offline (snapshots, exports).

### Open items

- Live TV 0.1.1: three small fixes on the local branch `livetv-0.1.1` (C:\\vestra\\wt-livetv, 7c1bcf8), not reviewed, version not bumped. Its test "a source that fails again and again" failed once on Ubuntu (the last "stopped" text never came); 28 stressed runs passed; cause open. A line in the tab that names iptv-org was offered to the owner, not decided.
- Player: some live DASH manifests stop after their first segments (BBC News: three segments, 11.56 s) while ffmpeg plays them; not looked at.
- VestraTube: a session answered with the bot check stays cached 30 min; a refusal by the fallback clients alone drops a working session; the probe timeout shows the library's text.
- Info plugin: the test "lazy activation: the window reads the player's state…" fails about 2 in 100 runs under load, on main too.
- Update marks: both plugins start at each player start even with the automatic check off; a failing check is retried every hour without a limit.
- Effect-off lag that survives until restart (11-29): not reproduced; host.log does not record hwdec switches, filter-graph installs/teardowns or the uncertain video stage. Proposed logging waits for the owner.
- Memory stays about 1 GB higher after a CPU effect was used, until restart (mpv buffers); not looked at.
- Clip Export merged export of 4K parts grew to 15 GB (ffmpeg xfade graph); not looked at.
- Slint #14969: third-party fix PR #15210 needs our DX12 test with the issue's repro when the screen is free; posting results needs the owner's OK.
- Promo: short versions 2B/2C delivered; owner picks one for Reddit. Show HN blocked for the owner's new HN account (/showlim); r/macapps needs the owner's LinkedIn in the post.

### Log (newest first)

- 12-22: done. Live TV 0.1.0 (plugins #92, a3105b1), VestraTube 0.5.8 (plugins #91), SDK 1.11.8 (SDK #152) and player 0.11.19 (#544, 42026b6) are published. The released Windows build showed both update marks in a test profile; macOS was only smoke-tested by CI. macOS runners were missing all day: every publish needed reruns.
- 12-22: owner: release player 0.11.19 right after its merge. SDK 1.11.8 is on npm (SDK #152, tag v1.11.8). Player PR #544 (733ba64f) carries the update marks, the SDK upgrade and the bump; full local checks running. Live TV PR #92: one test ("fails again and again") failed once on Ubuntu, 28 stressed local runs passed, rerun; cause open, for 0.1.1.
- 12-22: owner: publish Live TV first, then the SDK and the update marks; save tokens. Live TV 0.1.0 is 63446eb (plugins #92). Three small fixes wait on the local branch `livetv-0.1.1` (C:\vestra\wt-livetv), not reviewed, version not bumped yet. Update marks bbe22b0a: review says merge.
- 12-22: Live TV 63446eb: BBC News 38 s without a gap, country search, Favourites and last channel seen in the real player; final review: merge. Update marks: the real player showed that the automatic checks of the store and info plugins never ran after their first run (timers live only while the process does); now woken by `app.started` (bbe22b0a), both marks seen in the real player with a real store check; in review. SDK CI: semver 7.8.6 and a minimatch exception (SDK #153, merged); SDK 1.11.8 is PR #152. The player part (branch `button-notice`, up to bbe22b0a) merges with the SDK upgrade, the workshop vendor refresh and the bump to 0.11.19.
- 12-22: Live TV: first review fix first (portal logins, global source cap), fixed, re-review merge (31cdc41); plugins PR #92 is a draft. Real window: BBC News froze at 11.56 s every time: its DASH source stops after three segments in the player (ffmpeg plays it; 6 of 8 other DASH hosts fine; 225 of 19 053 streams are DASH). Fix in the plugin only (HLS first, faster switch, no credit for a source that froze). Player follow-up, not started: why some live DASH manifests stop. Update marks: player f9439f91 and SDK 987e437 in review; store and info plugins being written (branch `button-notice-plugins`).
- 12-22: Live TV in the installed 0.11.18 (offscreen, muted): 11 of 15 random channels played, 2 said that no source works, 1 failed to load, 1 had no picture after 17 s. Player defect found by reading the code: `Media::playback()` (source_resolvers.rs) drops the resolver's `title`, so the window title shows the address (Live TV, VestraTube); owner's ruling 12-22: not needed, the player stays as it is and the title shows the address. Offscreen screenshots work: `VESTRA_TEST_OFFSCREEN=1 --snapshot x.png --seconds n`, tab chosen in the profile's ui-state.json.
- 12-22: side lane "update marks" started (https://github.com/vestrasys/vestra-player/issues/543): branch `button-notice` in the player (C:\vestra\wt-notice) and the SDK (C:\vestra\wt-sdk-notice); API maintainer first, then the store and info plugins. Mockup: C:\vestra\design\update-badges.
- 12-22: VestraTube 0.5.8 in the installed 0.11.18, offscreen and muted: 6 of 6 opens after activation played, 2 of them after a refused session. Follow-ups, not started: a session answered with the bot check stays cached 30 min; a refusal by fallback clients alone drops a working session; the probe timeout shows the library's text.
- 12-22: loop started: Live TV plugin and VestraTube 0.5.8. Measured: YouTube refused 6 of 30 fresh sessions (403 for some videos while the session lives), a fresh session fixed all 10 cases; VestraTube's new code resolved 24 of 24 videos, 3 after a retry. iptv-org: 18 974 usable streams, 52 of 80 sampled decoded; Famelack's TV URLs are 99 % the same, so iptv-org is the source. Coordinator: no recently-watched list in version 1 (not in the owner's list). Corrected: the GPU Picture effects PRs #512/#513 were merged 12-01 and shipped in 0.11.15.
- 12-21: side lane "Loop Chain" done: `zysilm.loopchain` 0.1.0 merged (plugins #88, 2374bd5) and published (four attempts: GitHub had no macOS runners). The tab was redone on the Playback panel's A-B Loop model after the owner saw the first version; owner rulings: no per-segment repeat count, no hint line, Add segment / Done directly under the B row, no transition effects between segments (live playback can only do a fade through black, and not under GPU rendering). Fable: eight review rounds; real GUI checks on 0.11.18, the last on ddb016a (the commits after it were not checked on screen). Not checked: macOS, narrowest sidebar, es/fr/ja/ko layouts, Esc after Done in fullscreen. Two defects only a real player showed: a `ToolTipArea` outside a layout has zero size (rows dead), and a `TouchArea` sends `pointer-event(up)` after `double-clicked`. SDK/host limits met, no change planned (owner): no host-side jump at a position; no way to hold the playlist at the end of a file; seek-bar range titles not shown; no OSD duration; no picture layer above the video; TestHost keeps memory per request and `settle()` never returns while a plugin keeps requesting. Seen, not looked at: the player window changes size and position on the playlist's next item.
- 12-20: side lane "Loop Chain" started: new store plugin `zysilm.loopchain` (several A-B segments per video, played in order). Owner approved the design: sidebar tab "Loops"; Mark start / Mark end; rows with drag reorder, editable times, repeat count, eye (deactivate) and delete with Undo; switches Play segments and Repeat all; segments saved per video; Play segments is off at every player start and keeps its state across file changes; no bottom-bar button; no default shortcuts; the host A-B loop is not used (plugin seeks only); icons designed by the implementer. Opus implements on branch `loopchain` (plugins repo, worktree C:\vestra\wt-loopchain); Fable reviews; GUI check and jump-precision measurement by the coordinator. Framework gap noted, not scheduled: host-side jump at a position (frame-exact segment chaining). Also 12-14..12-19: demand-scan process discussed (manual start, at most five issue suggestions, ask before opening), trial run blocked on reading Reddit; research report C:\vestra\demand-scan\reports; owner paused the Arctic Shift route.
- 12-08 (Mac session): side lane "display sleeps on battery" done: host held only system sleep under GPU rendering (FrameShown came from the software path only); fixed in #532 (26ce035e), not released; Fable review: merge; measured on an M2 Air on battery (playing 1, paused 0, resumed 1, audio-only 0). Installed app on the Mac updated to 0.11.17. Reviews now run on Fable (user, 12-08).
- 12-07: audio stall detector merged (#528, cd36c135), not released. Fable two rounds: no false trigger in any normal-playback scenario; simulated stall 12/12 reopen → silent → restored. Page hero v3 live (front window: playlist + seek preview; page PR #8).
- 12-07: side lane "audio hold 30 min" done: #526 merged (063366fd), not released. Fable verify: merge; 1787 tests; 52 real-mpv scenarios per build; Vestra-specific output opens −76 %.
- 12-07 09:xx: side lane "playback stuck at start" done (loop, 12-06 night–12-07). Bug B fixed and merged (#525, not released). Bug A: the Realtek/THX shared audio engine stalled for every client; four research rounds with a critic, ~1 280 owner-free checks in round 4, never reproduced the 27 h state; report C:estra
  esearchaudio-engine-stall.md. Lasting points folded into §2–§4; mitigation and release wait on the owner.
- 12-01 midday: GPU acceptance (combined local build, RTX 4070): every effect 60 fps at 4K, no copy-back for the tail, colour parity close (MAD ≤ 7 vs 4.2 floor), sharpen factor calibrated to 0.87. Follow-ups done and re-reviewed (merge): host 058b7fb9 (sharpen 0.87; first file holds eq/hue/deband until its colour matrix is known), plugin a0b943c0 (unavailable chips drawn off; status says why). PRs #512/#513 stay drafts; merge only together with the 0.11.15 bump.
- 12-01 10:3x: final reviews merge (host 058db3d5, plugin 7d51b9a5). Draft PRs open, not merged: #513 (host) and #512 (video 1.1.18). Loop stopped: everything left waits on the owner — GPU acceptance in the real host (screen), sharpen factor calibration, real RGB/HDR sources for the matrix gate, new UI elements' approval, palette commands (SDK data patch), merge with the 0.11.15 bump.
- 12-01 10:0x: host a50b7001 approved by Fable; plugin bf927fe4 + minPlayerVersion 0.11.15 (fix commit). Host follow-ups running: tail walk passes over `last` nodes (Frame Doubling; coordinator decision, option A, no new UI), bt.2100/dolbyvision count as adjusted, keep previous matrix until reconfig. Merge note for later: video 1.1.18 (minPlayerVersion 0.11.15) and host-player-picture must merge together with the 0.11.15 version bump, or dev builds of main would refuse the built-in video plugin.
- 12-01 08:3x: Fable host design posted on #506. Coordinator defaults while the owner reviews (reversible): saturation exact clamp, gamma difference accepted and documented, brightness factor after measurement, sharpen factor 0.7 calibrated at acceptance. SDK doc-only patch and Managed entries NOT started (need the owner's go). Step 6: Opus implements the host part on branch host-player-picture (worktree C:estrawt-host-picture).
- 12-01: owner approved the host change (player-run picture nodes under GPU rendering). Step 5: Fable design of the host change.
- 12-01 01:3x: review fixes a382fed3 (plugin tests 110/110, ci:local --static 18/18); re-review: merge. PR opened as draft, not merged (owner ruling). Follow-ups: resend a failed shader list only on Retry or a list change; check deband default writes in a real log; zh-Hans review. Needs the user: GUI/GPU acceptance in the real host (screen), Light/Strong segment and "Picture effects unavailable" line (no-unrequested-UI rule), palette commands (SDK data patch), snapshots/exports colour (host), neutral values on plugin stop (SDK/host), colour drags drop ~12 frames per change at 4K (renderer/mpv).
- 12-01 00:5x: step 2 done (bef25efe, video 1.1.18, plugin tests 103/103, ci:local --static 18/18). Step 3: independent review running. Needs the user: GUI/GPU acceptance in the real host (screen), decisions on palette commands (SDK data patch), snapshots/exports colour (host), neutral values on plugin stop (SDK/host).
- 11-30: release 0.11.14 published (SDK 1.11.7; CPU picture effects removed; first confirmed layout announced). README updated for Show HN (#511). GLSL effects loop started (#506).
- 11-29/30: Clip Export 0.8.5 (fullscreen collapsed sidebar), host announces the first confirmed layout (#505), CPU picture effects removed (#507, #508; owner: "the ~10 fps ones go", then Sharpen too, GPU later in GLSL #506), SDK 1.11.7 (built-in command table), CodeQL/Scorecard/Dependabot alerts dismissed with reasons (#501 merged, #500 closed), page v3 live, promo v25–v38. Owner rulings recorded in the coordinator's memory: music fits the picture (edit whole bars at phrase boundaries, check on phone speakers), viewer copy written by the coordinator in a human voice.
- 11-28: Apple Motion Smoothing project (loop) done: player 0.11.12 with our macOS libmpv (`vtfrc`), SDK 1.11.5, store plugin `zysilm.applemotion` 0.1.0; VestraTube 0.5.7 side lane; promo takes recorded on the Mac for the Windows coordinator. Lasting decisions, lessons and open topics folded into §1–§4.
- 11-27: macOS signed 0.11.6 tested OK; history condensed before open-sourcing.
