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

### Rendering

- **Windows GPU rendering ships off by default**; only Video ▸ GPU Rendering or `VESTRA_RENDER=gpu` turns it on (user, 10-31). mpv D3D11 frames in D3D12 shared textures, shown in wgpu windows.
- **One render-mode decision** with a denylist, a local override file and a crash guard (user, 10-28). Hybrid laptops use the high-performance GPU (user, 10-31).
- **The UI reaches the display rate even in CPU mode** (user).
- **macOS stays on OpenGL with a software fallback**; PiP is the system PiP on macOS only (user, 10-21).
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

## 4. Open topics

| Area       | Topic                                                                                                                                      | Next step                                                                                |
| ---------- | ------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------- |
| Release    | Windows code signing                                                                                                                       | After the public release (SignPath Foundation needs a public repo and CI-built releases) |
| Interface  | Whether a hidden sidebar should stand by the current tab's plugin                                                                          | User decision                                                                            |
| Supervisor | Store shows "Running" for a plugin in standby; hang attribution inside the shared runner                                                   | `store.ts`, `shared-runner.ts`                                                           |
| Platform   | Uninstall with data removal deletes the directory inline                                                                                   | `package_manager.rs`                                                                     |
| Rendering  | Windows Auto still resolves to CPU (GPU default not decided)                                                                               | `host/rendering.rs`                                                                      |
| Rendering  | Slint upgrade for present mode, latency and surface access (upstream slint-ui/slint#14969)                                                 | Slint pinned                                                                             |
| Rendering  | `unsafe/gpu-probe` still in the tree; wgpu Vulkan/GLES backends compiled in                                                                | Remove or reduce to a test                                                               |
| Rendering  | PiP on Windows and Linux                                                                                                                   | `pip_unsupported.rs`                                                                     |
| Hardware   | Never-run cases: Intel GPUs, WARP/RDP, device loss in cooldown                                                                             | When hardware is at hand                                                                 |
| Online     | Preview thumbnails for network sources; re-resolve an expired stream URL mid-playback                                                      | Host API needed                                                                          |
| AI         | Web search for Vestra Player AI                                                                                                            | Needs rulings (paid, default off, security)                                              |
| Fullscreen | Report the AMD cursor stall to AMD; recheck the unmerged fullscreen-entry branch                                                           | Coordinator                                                                              |
| Plugins    | Browser video bridge ("play in Vestra" from websites)                                                                                      | Discuss with the user                                                                    |
| Motion     | `vtfrc-no-block`: no VideoToolbox call on mpv's threads (support query off-thread with a timeout); then reconsider refusing virtual Macs   | Reviewed branch waits for the next batched player release                                |
| Motion     | Size learning: no strike while the converter was never ready; strikes never expire                                                         | Maintainer                                                                               |
| Rendering  | macOS presenter shows ~45 of 48 frames/s in Double on a 60 Hz display                                                                      | Maintainer, measure with `VESTRA_FRAME_LOG`                                              |
| Interface  | Right-click menu shows a checkmark before Play/Pause while paused; Apple status line reads "30 → 30" until output is measured              | Interaction lead / applemotion author                                                    |
| SDK        | `no-gpu` docs should mention virtual Macs                                                                                                  | Next SDK patch                                                                           |
| Plugins    | VestraTube: Retry after a failed continuation reuses it; unread nodes in mixed pages are not logged; live test does not tell layouts apart | Its author                                                                               |
| Plugins    | clipexport highlights drag test flaky on the macOS runner (PR #83)                                                                         | Its author                                                                               |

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

Project: GPU (GLSL) Picture effects, issue #506 (loop, started 11-30 evening).

| Item      | State                                                                                                                                      |
| --------- | ------------------------------------------------------------------------------------------------------------------------------------------ |
| Goal      | Picture effects back as GPU work (GLSL shaders / mpv render options) in the built-in video plugin; decoding stays zero-copy                |
| Done when | PR open with effects implemented, reviewed, measured on the 4K60 HEVC clip (each effect 60 fps, hwdec d3d11va), NOT merged (owner reviews) |
| Step 1    | Design and API survey (read-only): what the SDK/host already offer, shader choices and licences, order with Shader Upscale, CPU mode       |
| Step 2    | Implement in `src/plugins/video` (plugin author)                                                                                           |
| Step 3    | Independent review; GPU measurement by the coordinator (isolated profile, quiet.flag)                                                      |
| Step 4    | PR opened, left unmerged; report                                                                                                           |

### User rulings (this project)

- 11-30: effects are done with GLSL ("就是用glsl来做这个").
- 11-30: the owner expects no SDK or host (core) change; if one is needed, tell the owner BEFORE making it.
- 11-30: the PR is not merged when done.
- 12-01: approved the host change: colour, hue, sharpen and deband stay processing-chain nodes; under GPU rendering the host runs them as mpv render options during playback (like deinterlace=auto) and as lavfi offline (snapshots, exports). This also returns the values when the plugin stops. Fable designs (careful host review) and reviews; Opus implements. Palette commands (SDK data patch) not decided.

### Side lane: playback stuck at start (12-06, loop)

Bug: rarely, a local file shows Playing but the picture stays at the first frames. Live evidence from the owner's stuck 0.11.15 process (dump C:estradumpsestra-host-20508-paused.dmp, probes through the shared runner's inspector): mpv pause=false, core-idle=false, time-pos stuck at 0.05, video-sync=audio, audio-pts ~0, AO open (wasapi 48k), audio-stream-silence=yes, af = treble + dynaudnorm (vestra-owned). Audio decoder stays ~0.68 s ahead of audio-pts. ao-reload or a device switch moves playback ~0.7 s, then it stops again; Space pause/play does not help; adding/removing an own af does not help. Video follows audio (frame 3 → 129). All mpv threads idle; no deadlock.

Owner rulings (12-06 night):
- A fix at the device/driver/hardware-support level may be made and merged without the owner, if it touches neither core algorithms nor the SDK.
- A fix that changes the core's multi-process mechanisms or the mpv state-sync algorithms, or the SDK, waits for the owner's decision.
- Host fixes are merged, not released, unless the owner says so (11-28 cadence).

Log (newest first):

- 12-07 08:40 Round 4 done (owner-free, muted, no exclusive, no settings touched). ~1 750 engine checks over two nights, 0 persistent stalls. New: the stack shows short (≤6 s) endpoint-wide silent stalls on a plain stream start (T2 stop+hold-release+ao-reload: 1 in 550, confirmed by independent-process + new-session + default-session probes; ~64 events/s timer cadence, unlike the owner's 0 events); seek-to-end pattern 0 in 551; bare clients with a long-lived stream 0 in 142; 18 realistic sessions 04:56–08:27 0 persistent, 1 short. Released 0.11.15 hit bug B in 16/18 starts in the harness (fix on main since #525, unreleased). Forensic lead: Realtek endpoint FxProperties {c4f6b0fa-…},3 is rewritten on every stream start/stop. Confidence: short stall exists — medium-high; same defect as the owner's 27 h stall — low-medium; Vestra the trigger — unknown (15–40 %). Critic re-review running; loop then stops and §7 owner experiments go to the owner.
- 12-07 ~02:45: stress results on the live Realtek endpoint (tools C:\vestra\freeze-repro-stress\), 20 min each: P (our 0.11.15 pattern) 136 cycles, 0 confirmed stalls, 1 transient; C (plain mpv) 138 cycles, 1 stall that ended when mpv closed; N (no player) 0/156; E (exit, idle, reopen) 0/24. The owner's never-recovering state was not reproduced; brief stalls happen with plain mpv too and clear when the stream closes. P creates/destroys IAudioClients ~22x as often as C (compressed timing); permanent death ≤ ~0.5% per client open/close (95%). Confounder: OBS (running since 12-05 11:45, through the stall) captures the Realtek endpoint by loopback; the stuck file was an OBS recording. Research round 3 (OBS angle, integrate stats) running.
- 12-07: bug B fix merged (#525, 780d30ed; Fable review: merge; macOS CI failure was the new test reading time-pos before an asynchronous seek landed, fixed in the test). Not released. Follow-up: real-device check of resume after a long pause and of seek-from-end on Realtek/Bluetooth (the reload now runs while paused).
- 12-07 ~03:xx: research round 2 (doc C:\vestra\research\audio-engine-stall.md). On the stuck Realtek endpoint every shared-mode variant stayed at 0 (default, RAW, Communications/Media/Movie, 44.1 kHz), loopback capture kept delivering packets, a silent EXCLUSIVE-mode stream ran normally, and afterwards shared mode recovered (the endpoint works again). So codec/DMA were fine; the stuck part was audiodg's long-lived shared engine state for that endpoint, rebuilt by the exclusive takeover. Onset window 22:33:22–22:40:57 contains only a Vestra exit and start; THX extension 3.2.10.0 first installed 12-01 04:59 (52 Vestra sessions since, one stall); Realtek idles to D3 after 5 s. Confidence: Vestra alone breaking a bug-free stack low (≤10%); Vestra's exit/start triggering a latent THX/Realtek/audiodg bug medium (30–40%). Next: A/B stress on Realtek now that it is alive (our pattern, control, exit-idle-restart cycles), then a critic round. Candidate mitigation (owner's decision): detect a stalled clock, briefly open the endpoint exclusive to reset it.
- 12-07: owner: whether our player can break the Windows audio engine is serious; investigate with local evidence and deep web research in a loop (researcher writes C:\vestra\research\audio-engine-stall.md, a critic reviews, next rounds fill gaps) until the document reaches high confidence. Stress harness (our pattern vs a typical player on the Realtek endpoint) prepared; runs only after the endpoint is restored (reboot or Windows Audio restart, needs the owner). Closing the stuck player did not revive the engine. PotPlayer also stalls (1.3% speed, measured via its WM_USER time API; the earlier "plays fine" from screenshots was wrong); the owner reports the Windows Media Player plays fine. Bug B fix 112b6ac9 in Fable review. Owner recalls nothing special around 22:40.
- 12-07 01:xx: A, more evidence (owner gave the machine for the night). PotPlayer plays the same file on the same stuck endpoint (picture advances; endpoint muted for the test, restored). Unmuting the endpoint does not revive its engine (still 0.000 s). No admin rights in this session, so restarting Windows Audio or the device needs the owner. Audio log: the ViewSonic projector's NVIDIA HDMI endpoint was active 16:58–23:51 (the stall began 22:40, local time); no audio event near 22:40; audiodg running since 12-05 10:15. Precedent: mpv stalls like us, PotPlayer keeps the picture going. A watchdog proposal goes to the owner.
- 12-07 00:3x: root cause of the owner's stall (A): the Realtek speakers' shared-mode audio engine stopped consuming for every client (a bare WASAPI test writing silence: clock 0.000 s, 0 events; the Steam endpoint advances normally); mpv reproduces it 13/13 on that endpoint with or without af, silence or OpenAL. Not a player bug; recovery is the owner's (restart the Windows Audio service or the device). A host stall watchdog (reload, then fall back to video without sound) would be a new host duty and possibly new UI: waits for the owner. Second bug found (B): audio_hold's Rearm `ao-reload` from the state push can land between the new file's AO open and its audio start; mpv's reload_audio_output does not wake ao_filter, so the file stays at 0 (harness 6-7/10 when forced into the window). B is a fix inside the hardware workaround (audio_hold): Opus implements (rearm before loadfile / at resume), Fable reviews, merge without release.
- 12-06 night: maintainer agent investigating the root cause (host start-up sequence vs mpv audio start, headless repro, no fix yet).

### Open items

- Effect-off lag that survives until restart (11-29): not reproduced; host.log does not record hwdec switches, filter-graph installs/teardowns or the uncertain video stage. Proposed logging waits for the owner.
- Memory stays about 1 GB higher after a CPU effect was used, until restart (mpv buffers); not looked at.
- Clip Export merged export of 4K parts grew to 15 GB (ffmpeg xfade graph); not looked at.
- Slint #14969: third-party fix PR #15210 needs our DX12 test with the issue's repro when the screen is free; posting results needs the owner's OK.
- Promo: short versions 2B/2C delivered; owner picks one for Reddit. Show HN blocked for the owner's new HN account (/showlim); r/macapps needs the owner's LinkedIn in the post.

### Log (newest first)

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
