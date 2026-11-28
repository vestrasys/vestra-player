# CI (GitHub Actions)

This document only describes how it actually runs now. The check commands match [agentic-workflow.md](../../agentic-workflow/agentic-workflow.md) §6.1.

## Files

| File | Purpose |
| --- | --- |
| `.github/workflows/ci.yml` | Entry point: push to any branch other than main (tags excluded), manual trigger (`full`). Orchestration only. **No pull_request trigger**: a same-repository PR directly shows the checks of the push run (on the same head commit) |
| `.github/workflows/ci-macos.yml` | Entry point: the macOS build-test for PRs, run only on demand: a non-draft PR opened/reopened/ready_for_review, or the `ci:macos` label added (remove and add it again to rerun); not triggered when the PR does not change host paths |
| `.github/workflows/main.yml` | Entry point: push to main. The same plan as ci.yml; on host changes both Windows and macOS run (except for a system whose branch run already passed on the **same tree**, see below); docs-only changes run only plan and ci-ok; only this workflow (and nightly) writes the cargo cache |
| `.github/workflows/nightly.yml` | Daily at 01:17 UTC and manual: checks RustSec advisories every day; builds unsigned packages for both systems only if main had non-docs changes in the last 24 hours (using the cargo cache; packages are not published). Does not run build-test again when main.yml already passed on the tip (`main-green.sh`); otherwise runs it first |
| `.github/workflows/release.yml` | Tag `v*` and manual (`dry_run`, on by default): checks the tag against the release version in `src/release.json`, the release notes, release ≥ host version (`src/host/Cargo.toml`) and the dependency pins; always runs the strict SDK agreement (`sdk-agreement`: `test:sdk` and `sdk:sync-slint --strict` with `VESTRA_SDK_STRICT=1`, see "Local equivalent commands"), which packaging needs; skips static and build-test when main.yml already passed on this commit (or on an ancestor that differs from it only in docs), otherwise runs the same checks (without cache; `checks` forces them on a manual run); packaging never uses the cache; it reuses the host binary of a published release built from the same host inputs and otherwise builds it from scratch (`fresh_host` forces a build on a manual run; see "Reusing the host binary" below); unsigned installers for both systems, `host.json`, `SHA256SUMS`; on a tag, creates a draft release in this repository titled "Vestra Player <version>" (no unsigned suffix). `sign-macos` (`environment: release`) signs the macOS `.app` and DMG with Developer ID and notarizes and staples both, from the packaged `.app.zip`, and the release ships those (artifact `vestra-signed-macos`); a tag release fails without its secrets, a dry run signs only with `sign_macos` and otherwise stays unsigned ([doc/releases/macos-signing.md](../releases/macos-signing.md)). Windows signing is a TODO job. See "Packaging" below and [doc/releases/README.md](../releases/README.md) |
| `.github/workflows/deps.yml` | Manual only: builds and pins the native dependencies (libmpv, FFmpeg) and publishes them to the pre-release `deps-<date>` in this repository. See "Packaging" below |
| `_static.yml` | Reusable: all static checks on ubuntu; the gate for Windows/macOS. The plugin tests also record the property values the plugins send to their Slint views (artifact `ui-record`, output `ui_record`; see "Recorded plugin props" below) |
| `_build-test.yml` | Reusable (`os`): clippy and test for the whole `src/host` workspace; Windows also runs rustdoc. `ui-record` also checks the recorded plugin props; `ui-only` runs only that check |
| `_package.yml` | Reusable (`os`, `artifact`, `reuse-host`): release build, or with `reuse-host` the host binary of a published release with the same host input hash (no toolchain, cargo build or cargo about) → `src/packaging/bundle-*.mjs` (including the license check) → upload installers → this platform's `host.json` entry (artifact `host-<artifact>-<os>`) → headless smoke test |
| `_audit.yml` | Reusable: `cargo deny check advisories` (src/host/Cargo.lock) and `osv-scanner` on the npm lockfiles (`src/`, `src/plugins/workshop/`; exceptions in `osv-scanner.toml`) |
| `.github/workflows/codeql.yml` | CodeQL (advanced setup, `security-extended`, config `.github/codeql/codeql-config.yml`): actions and javascript-typescript on ubuntu, rust on windows-2022 (cfg(windows) code), all `build-mode: none`; push to main, every pull request, Mondays, manual. Results in the Security tab |
| `.github/workflows/scorecard.yml` | OpenSSF Scorecard: push to main, Mondays, manual; SARIF to code scanning, result published to the OpenSSF API |
| `.github/workflows/dependency-review.yml` | Pull requests: fails on a new or updated dependency with a known high/critical vulnerability (licenses are cargo deny's and `npm run licenses`'). Not part of `ci-ok` (ci.yml has no pull_request trigger) |
| `.github/dependabot.yml` | Weekly grouped version updates for the actions and `src/` npm (not the SDK, not cargo, not the workshop's vendored pins); security updates are on in the settings |
| `.github/actions/setup-rust` | Installs the toolchain from `rust-toolchain.toml`; `Swatinem/rust-cache`, saved only on main (and not by the `ui-only` job, which builds only part of the workspace) |
| `.github/actions/setup-node` | Node 26 + npm cache; `npm ci` in `src/` and in each plugin with a lockfile (workshop) |
| `.github/actions/setup-libmpv` | Uses the job token to download the dependency packages from this repository's `deps-*` release as listed in `src/packaging/deps.json`, verifies SHA-256, caches, extracts. Sets `MPV_LIBRARY_DIR` (read by rsmpv-sys's build.rs) and `VESTRA_DEPS_DIR` (read by the packaging scripts). On macOS also sets the rpath (test programs use it to find `@rpath/libmpv.2.dylib`); on Windows adds the DLL directory to PATH |
| `.github/scripts/plan.sh` | The plan of ci.yml and main.yml: decides what to run from the changed paths (see below) |
| `.github/scripts/ui-record-paths.mjs` | Makes the plugin paths in the recorded props relative to the checkout (ts job, before the upload) and absolute again in the checking job's checkout |
| `.github/scripts/main-green.sh` | release.yml, nightly.yml: whether main.yml has already passed on this commit. First waits for any unfinished main.yml run on this commit (release up to 30 minutes, nightly 20 minutes, both waiting on Linux), then looks at the most recent green main.yml: if it is this commit, or an ancestor with only `doc/`, `*.md` and `src/release.json` changes in between (a `*.md` under `src/plugins/` is not documentation: a built-in's README ships), the commit counts as checked |
| `rust-toolchain.toml`, `src/host/deny.toml`, `_typos.toml`, `.github/zizmor.yml` | Tool configuration |
| `.gitattributes` | LF for all checkouts (Windows converts to CRLF by default, which makes tests that compare source text fail) |
| `src/scripts/check-unsafe-policy.mjs` | The unsafe rule (see below) |

## Stages of ci.yml / main.yml

```
push(not main) / workflow_dispatch{full}     push(main)
│                                            │
plan [ubuntu]  changed paths → docs_only, host, lock, run_windows, run_macos
│
├─ static [ubuntu]  (skipped when docs_only)           ← gate
│    ├─ lint: typos · actionlint · zizmor · cargo fmt --check
│    │        cargo deny (licenses bans sources) · cargo shear · unsafe-policy
│    └─ ts:   npm run check · format:check · boundaries · portability --skip-host
│             licenses · test:sdk · plugins:build · plugin -- test <plugins> · sdk:sync-slint
│             (plugin tests with VESTRA_UI_RECORD → artifact ui-record)
│             git working tree unchanged
├─ audit [ubuntu]  (ci.yml only; lock: Cargo.lock / deny.toml / an npm lockfile / osv-scanner.toml changed)  non-blocking, failure only gives a warning
│
├─ windows [windows-2022, 2x]  needs static, if run_windows
│    clippy -D warnings · cargo test --workspace · recorded plugin props (if ui_record) · cargo doc -D warnings
├─ ui-props [windows-2022, 2x]  needs static, if ui_record and ui_props and not run_windows (only plugins changed)
│    recorded plugin props only (the host test program; no clippy, workspace tests, rustdoc or npm)
├─ macos   [macos-15, 10x]     needs static, if run_macos
│    clippy -D warnings · cargo test --workspace
│
└─ ci-ok  if: always(); fails if any needs is failure/cancelled (skipped counts as passed)

pull_request{opened, reopened, ready_for_review, labeled ci:macos}, non-draft, host paths changed
└─ ci-macos.yml: macos [macos-15]  clippy · cargo test (static and Windows are covered by the branch's push run)
```

**Where changes are counted from**: plan.sh uses the API (`actions: read`) to find the commit of this workflow's **most recent successful run** on this branch (it must be an ancestor of HEAD, not HEAD itself), and runs `git diff` from it to HEAD. When there is no such run: a branch counts from where it left main (`merge-base origin/main`), and main runs everything. So the changes of runs cancelled by cancel-in-progress, of queued main runs replaced by a newer push, and of failed runs are all checked again by the next run: a green ci-ok on the tip covers all changes since the previous green run.

- `host` = changes to `src/host/`, `src/runtime/`, `src/package*.json`, `rust-toolchain.toml`, `.gitattributes` or `.github/` (host tests start the Node plugin runner). The `paths` of ci-macos.yml match this. Changes only to `src/plugins/` do not count as host: plugin tests are in the static ts job.
- `run_windows` = `host` or `full`. `run_macos` = `full`, or `host` on main. Branch pushes do not run macOS: all branches are developed on a Mac, and `npm run ci:local` already runs macOS locally (including the GPU tests); Windows cannot run locally, so every host change on a branch runs it.
- Changes only to `doc/`, `*.md` or `src/release.json` (the release version: only packaging and the running host read it, and release.yml checks it): only plan and ci-ok run (main too). A built-in plugin change never counts as host either: it runs static (that plugin's tests) and at most `ui-props`, never the Windows or macOS build-test. A `*.md` under `src/plugins/` does not count as docs (a built-in's README and CHANGELOG ship in its package): static runs, with that plugin's tests.
- `plugins` (which plugins' tests the ts job runs): `all` on a full run, or when any path outside `doc/`, `*.md`, `src/release.json`, `src/host/` and `src/plugins/<name>/` changed (the SDK version, `src/scripts/`, `.github/`, ...); otherwise the changed plugin directories (those with a `manifest.json`; a README or CHANGELOG counts), and `none` when there are none; a change to the host's Slint or value conversion also gives `all` (see "Recorded plugin props"). A plugin can only import its own files and the SDK (`npm run boundaries`), so changes to other plugins cannot affect it. When release calls `_static` it does not pass this, and the default is `all`. The tests of the 18 plugins take about 220 seconds in total; workshop alone takes 78 seconds.
- `ui_props` = some plugin's tests run (`plugins` is not `none`); on main it becomes false when a branch run on the same tree passed `windows / windows` or `ui-props / windows` (see below).
- **main reuses branch results**: when Windows / macOS needs to run on main, plan.sh first looks in the last 50 runs of ci.yml and ci-macos.yml for one whose `head_commit.tree_id` equals HEAD's tree and whose `windows / windows` (or `macos / macos`) job succeeded; if one exists, that system does not run again on main, and the log links to that run. When a PR that already contains the latest main is squash-merged, the main commit and the PR head have the same tree, so the inputs are identical. ci-macos.yml tests the PR's merge commit: when the head contains the base, its tree is the head's tree, and only in that case does main get the same tree as the head. **Rebase the PR onto the latest main before merging**, and main will mostly not compile again. static is not reused (Linux, cheap; the plugin test scope is computed from main's own previous green run).
- Each push has only one run (previously a branch with a PR ran once for the push and once for pull_request, and the PR run also ran macOS). The concurrency group of ci.yml is `ci-<ref>`; a new push cancels the old run.
- main.yml does not cancel a running main run (it has to write the cache).

**Branch protection needs only one required check: `ci-ok`.** Private repositories on the Free plan currently cannot enable branch protection (the API returns 403), so `ci-ok` is only for people to look at; the PR page shows the `ci-ok` of the push run.

## Mapping to §6.1

Every item of §6.1 is in CI, plus typos, cargo-deny, cargo-shear, unsafe-policy, actionlint and zizmor. Differences:

- In CI, `npm run portability` runs only the OS command scan (`--skip-host`). Its host part (`cargo check` for the Windows target on macOS) is replaced by the real compile, clippy and tests of the windows job.
- `cargo clippy` / `cargo test` use `--workspace`, so the three unsafe crates are also checked and tested.
- `cargo test` adds `--no-fail-fast`, so the remaining test programs still run after one fails.
- Tests that need a GPU (the two OpenGL tests in `unsafe/render`) are marked `#[ignore]`: the macOS VMs in CI cannot create an OpenGL 4.1 context. `ci:local` runs them on the local machine with `--include-ignored`.
- `cargo doc` runs only on Windows.
- `ci:local` runs the plugin tests with `VESTRA_UI_RECORD` and the host's ignored test `recorded_plugin_props_match_their_slint` with `--include-ignored`; CI does the same across two runners (see the next section).

## Recorded plugin props

The SDK's test host does not know the Slint declarations, so a value Slint refuses (a struct field the struct does not declare, a number where a string is declared) passes every plugin test and fails only in the player ("wrong type"; 0.5.0: the AI window did not open). The check needs the host (the Slint interpreter and the player's own value conversion), which builds only on Windows and macOS, while the plugin tests run on Linux:

1. ts job (`_static.yml`, Linux): `plugin -- test <plugins>` runs with `VESTRA_UI_RECORD`, so `src/scripts/ui-record.mjs` writes every property value sent to a window, panel or settings page as JSON lines. `ui-record-paths.mjs relative` makes the plugin paths relative to the checkout, and the directory is uploaded as the artifact `ui-record` (1 day; about 6 MB uncompressed for all 18 plugins, 3,900 values). Output `ui_record` is true when anything was recorded.
2. Windows (`_build-test.yml` with `ui-record`): after `cargo test --workspace` (the test program is already built), downloads the artifact, `ui-record-paths.mjs absolute`, then `cargo test --bin vestra-host -- --ignored --exact ui::ui_types::tests::recorded_plugin_props_match_their_slint`. It runs even when the tests failed.
3. When Windows does not run (only plugins changed), the separate `ui-props` job (`_build-test.yml` with `ui-only`) builds only the host's test program and runs that test. macOS is not used for this (10x, and it does not run on branch pushes).

**Scope**: the recording covers the plugins whose tests ran (`plugins`). A change to the host's Slint library (`src/host/ui/`, the `@vestra/*` imports), its value conversion (`src/host/src/ui/{view,ui_values,ui_types,ui_image,ui_markdown*,composition}.rs`, `src/host/src/i18n/`) or `src/host/Cargo.lock` (the Slint version) sets `plugins` to `all`, so every plugin is tested and recorded. Release passes `ui-record` to its Windows build-test (to macOS when only macOS runs); ci-macos.yml and nightly do not run the plugin tests and do not check.

## Unsafe rule

- `src/host/Cargo.toml` has `[workspace.lints.rust] unsafe_code = "forbid"`, and host uses `[lints] workspace = true`.
- The three crates in `src/host/unsafe/*` do not inherit it; each sets `unsafe_op_in_unsafe_fn = "deny"`, `clippy::undocumented_unsafe_blocks = "deny"` and `clippy::missing_safety_doc = "deny"`.
- `npm run unsafe-policy` (runs on any system, no compilation): checks the lint configuration of the workspace members; in all tracked `.rs` files (with comments and strings removed), `unsafe` or `allow(unsafe_code)` must not appear outside `src/host/unsafe/`, including platform code that is cfg'd out; every `unsafe {}` / `unsafe impl` in an unsafe crate must have a `// SAFETY:` above it. Adding an unsafe crate requires changing `UNSAFE_CRATES` in the script.

## Packaging

The scripts are all in `src/packaging/` (Node built-in modules, no npm dependencies). `_package.yml` calls them, and they also run locally. For the decisions see the [project history](rounds/history.md#packaging-and-releases).

| File | Purpose |
| --- | --- |
| `node.json` | The bundled Node version and the SHA-256 of the archives for the two platforms, plus the URL and SHA-256 of the Node release keyring (`nodejs/release-keys` at a pinned commit) |
| `fetch-node.mjs` | Downloads Node, verifies the signature of `SHASUMS256.txt` with `gpgv`, checks that it matches `node.json`, then checks the archive; extracts only `node`/`node.exe` and `LICENSE`. `--pin <version>` upgrades Node: rewrites `node.json` after verifying the signature. The major version must equal the one in CI's `setup-node` (`npm run licenses` checks this) |
| `deps.json` | Pins for the dependency packages: `release` (for example `deps-20261022`), `assets` (file names and SHA-256), `upstream` (URLs and SHA-256 of the Windows upstream builds, read by `deps.yml`) |
| `collect-macos-deps.mjs`, `collect-windows-deps.mjs` | Used by `deps.yml`: collect the dependencies, change install names, write `components.json` (each library's version, license, source, files and license files; `min_macos` as well on macOS) |
| `bundle-macos.mjs` | Assembles `Vestra Player.app` (layout in the proposal §3.1): the main program, the dylib closure in `Frameworks/`, `MacOS/{node,ffmpeg,ffprobe}`, the icon, `Resources/{ui,runtime,plugins,licenses}`; changes the main program's reference to libmpv to `@rpath` and checks the closure; ad-hoc signs from the inside out (with `--identity`, uses the certificate, Hardened Runtime and `macos/*.entitlements`); license check; the DMG (ULMO, HFS+) opens on an install window made with `dmgbuild` (`macos/dmg/settings.py`: `background.png` and its `@2x` for Retina, the app and an Applications link placed on it, no toolbar, sidebar or status bar; `dmgbuild` pinned by hash in `macos/dmg/requirements.txt`, installed into a venv by `_package.yml` and `sign-macos`); `VESTRA_DMG_PLAIN=1` (also the repository variable of that name, which skips the install) makes the plain `hdiutil` DMG instead; `--zip` also produces an `.app.zip` |
| `bundle-windows.mjs`, `windows/vestra.iss` | Stages the install directory (layout in the proposal §4.2), license check, portable zip, Inno Setup installer (per-user install, no administrator, AppId `com.vestraplayer.player`, keeps `%APPDATA%\Vestra` on uninstall by default) |
| `host.mjs` | The host binary's identity and reuse ("Reusing the host binary" below): `hash` (the host input hash; `--rev` for a commit, `--list` for the manifest), `versions` (release and host version, release ≥ host), `fetch` (CI: the host of a published release with the same hash, verified), `record` (CI: this build's `host.json` entry); `resolveHost()` behind the bundle scripts' `--reuse-host` |
| `stage.mjs` | Shared by both systems: `release.json` (a copy of `src/release.json`, read by the host), `ui`, `runtime` (`scripts/stage-runtime.mjs`), built-in plugins (`scripts/stage-plugins.mjs`), `licenses/` (`index.html` overall index, `LICENSE`, `rust-crates.html`, `third-party/…`) |
| `icon.mjs` | Generates icons from `src/assets/brand/logo.png`: on macOS an `.icns` with the logo on an 824 px dark rounded backplate, on Windows an `.ico` of the logo itself. Pure Node implementation, same output on every system |
| `about.toml`, `about.hbs` | cargo-about configuration and HTML template. `accepted` must equal `allow` in `src/host/deny.toml` |
| `third-party.toml` | Inventory of non-Cargo components: our own files (`[own]`), each component's files, licenses and sources; the libmpv/FFmpeg closure is expanded from the `components.json` in the package |
| `check-licenses.mjs` | `--static` (`npm run licenses`, the ts job of `_static`): about.toml matches deny.toml, repository files referenced in the inventory exist, every `vxp_license_files` entry exists and is copied by `vestra-plugin build` (a Markdown notice under `licenses/` needs `licenses` in the plugin's package.json `"vestra".assets`, otherwise the build skips `.md` files), plugins with npm dependencies have `licenses/`, plugins with `dependency-inventory.json` or `vendor/` have a matching `inventory`/`vendor` component in the inventory and every package in it has an allowed license expression (a component's own `license` may also be satisfied by its `allowed_licenses`, used for the one CC-BY-3.0 image; packages are always held to `[policy].allowed`), all license files exist, there are no unowned license files or vendor files, and the Node major version matches CI. For plugins that bundle dozens of npm packages, such as the workshop (Vestra Player AI), the inventory only says `inventory = "dependency-inventory.json"` and `vendor = "vendor"`; the plugin generates the package list itself (`vendor-pi.mjs`, `vendor-sdk.mjs`), so refreshing vendor does not require changing `third-party.toml`. `--bundle <root> --platform macos\|windows` (the last step of the packaging scripts): every file in the package belongs to us or to some component, every license file exists, every license expression is in `[policy].allowed`, plugin packages carry the licenses of the dependencies bundled into them (`inventory`/`vendor` components are checked again package by package inside the `.vxp`), and `node --version` equals the pinned version |
| `smoke.mjs` | Starts headless with `--headless --seconds 8` with an empty data directory and no node in PATH, and requires every built-in plugin in `builtin.json` (16 since 2026-10-27) to reach `runtime.ready` (panel plugins that report `mounts require a native shell` in headless mode also count), and the start-up line (`start: Vestra Player <version> (host …`) to show the version of the packaged `release.json` |
| `macos/node.entitlements`, `macos/host.entitlements` | Hardened Runtime entitlements: `bundle-macos.mjs --identity` and release.yml's `sign-macos` (Node needs JIT) |

**Dependency packages (deps.yml)**

- macOS: on `macos-15`, install mpv's dependencies, `ffmpeg` and `pkgconf` from Homebrew (bottles; Homebrew's mpv itself is not used), select the runner's Xcode 26 (the macOS 26 SDK has the low-latency interpolator; the job fails without it), and build our libmpv with `src/packaging/libmpv/build-macos.sh` (the mpv commit and patches of the Windows build plus the VideoToolbox frame interpolation filter `vtfrc`, deployment target 15.0, meson and ninja from pinned wheels; see that directory's README). Then `collect-macos-deps.mjs --libmpv` collects the whole dylib closure starting from that `libmpv.2.dylib`, `ffmpeg` and `ffprobe`, changes install names to `@rpath/<name>`, ad-hoc signs, copies each formula's license files into `licenses/<formula>/` (mpv's, with both patches, into `licenses/mpv/`), and packs the source archives into a separate `-sources.tar`: each formula's (`brew fetch -s`) and mpv's own (the pinned archive, the patches, `build-macos.sh` and its README). A last step checks that libmpv has the filter, targets macOS 15 and imports VideoToolbox's frame processor classes weakly (they only exist from macOS 15.4 and 26; the filter checks the system at run time and reports "not available on this system" before 15.4).
- **The minimum OS version is 15.0, not the 14.0 of decision 3**: Homebrew no longer builds bottles for macOS 14 (45 formulae including mpv and ffmpeg only have bottles for sequoia and later), so on `macos-14` the whole dependency tree (including deno, python, shaderc) would have to be compiled from source, which is not feasible. `bundle-macos.mjs` uses the larger of `min_macos` from `components.json` and 14.0 as `LSMinimumSystemVersion`. 14.0 is only possible by compiling mpv/FFmpeg ourselves (option B in the proposal §6).
- Windows: our libmpv build (`src/packaging/libmpv`, a release asset; shinchiro's mpv-dev before T8) pinned in `upstream` of `deps.json`; verifies SHA-256 (of the zip and of `libmpv-2.dll` in it), takes `libmpv-2.dll` and the headers. The FFmpeg tools (`ffmpeg/{ffmpeg,ffprobe}.exe` and the DLLs, BtbN `win64-gpl-shared` n9.0, recorded in `upstream.windows-ffmpeg`) come unchanged from the Windows zip of the deps release `deps.json` pins, because BtbN deletes its autobuilds after a few weeks; a new FFmpeg CLI needs a new BtbN pin and a change in `collect-windows-deps.mjs`. Takes the license files from the matching mpv commit, and generates `mpv.lib` with MSVC's `dumpbin`/`lib`. Also ships the Vulkan loader `vulkan-1.dll` (Apache-2.0) from MSYS2 UCRT64: `libmpv-2.dll` imports it at load time, and Windows only has this file when a graphics driver with Vulkan is installed (the CI runners do not have it); without it the player does not start at all. It sits in the install directory root together with `libmpv-2.dll`.
- The result is published to this repository's pre-release `deps-<UTC date>` (`GITHUB_TOKEN`, `contents: write`), with `SHA256SUMS`, the two `components-*.json` files and the new `deps.json`. Only **after committing this `deps.json` as `src/packaging/deps.json`** do CI and packaging use the new dependencies.
- Rebuilding only one system: `-f platforms=windows` (or `macos`); the other system's assets are copied from the release pinned in the current `deps.json` (with SHA-256 verification), which saves the macOS runner.
- Upgrading: change `upstream` in `deps.json` (Windows), or simply rerun (macOS takes the Homebrew of that moment; the mpv commit and patches are pinned in `build-macos.sh`), and commit the new `deps.json`. Do not delete old `deps-*` releases: builds of old versions depend on them to be reproducible.

```
gh workflow run deps.yml --repo vestrasys/vestra-player --ref main
```

**Local packaging (macOS)**

```
cd src/host && MPV_LIBRARY_DIR=<deps>/lib cargo build --release   # or build with Homebrew's libmpv
cd .. && VESTRA_DEPS_DIR=<deps> npm run package:macos -- --out <output directory> --zip
node packaging/smoke.mjs --exe "<output directory>/Vestra Player.app/Contents/MacOS/vestra-host" \
  --plugins "<output directory>/Vestra Player.app/Contents/Resources/plugins"
```

`<deps>` can be downloaded with `gh release download <deps tag> -p vestra-deps-macos-arm64.tar.xz` and extracted, or produced locally with `node packaging/collect-macos-deps.mjs --out <deps>` (uses the local Homebrew; the minimum OS version follows the local machine, so it is only suitable for self-testing). Requires `brew install cargo-about` (or skip it with `--rust-licenses <html>`). On macOS the Windows package can be staged and zipped with `--no-installer`; the installer can only be built on Windows.

**Artifact names**: `VestraPlayer-<version>-macos-arm64.dmg`, `…-macos-arm64.app.zip` (what `sign-macos` signs), `…-windows-x64-setup.exe`, `…-windows-x64-portable.zip`, `host.json`, `SHA256SUMS`; `<version>` is the release version (`src/release.json`). Releases also carry the installers under fixed names for `https://github.com/vestrasys/vestra-player/releases/latest/download/<name>`: `VestraPlayer-windows-x64-setup.exe`, `VestraPlayer-macos-arm64.dmg` (`VestraPlayer-linux-x86_64.AppImage` reserved), made by `.github/scripts/stable-names.sh` in release.yml's `SHA256SUMS` and `draft-release` jobs and listed in `SHA256SUMS` ([doc/releases/README.md](../releases/README.md#stable-download-links)). Releases also carry `latest.json` (schema 1: version, time, notes link, and per platform the fixed name, size, SHA-256 and minimum OS) for `…/releases/latest/download/latest.json`, read by the player's update check and the download page; `.github/scripts/latest-json.sh` writes and checks it in the `SHA256SUMS` job (dry runs; not uploaded) and in `draft-release` before the upload; it is not listed in `SHA256SUMS` ([doc/releases/README.md](../releases/README.md#latestjson)). The portable zip uses `7z -mx=5`: for the same 445 MB of libraries, `-mx=9` takes 8 times as long (89 seconds vs 11 seconds locally; `-mx=9` takes 215 seconds on the Windows runner), and the zip is only 1.5% smaller. The artifacts of release and dry runs are named `vestra-unsigned-<os>` (as packaged), `vestra-signed-macos` (signed and notarized) and `vestra-checksums`, nightly ones `vestra-nightly-<date>-<short hash>-<os>`; all are kept for only 1 day (the artifact storage quota is only 500 MB; things to keep long-term go into release assets), and nightly does not publish a release.

**Release version and host version**: `src/release.json` (`{ "version": "x.y.z" }`) is the player's release version: the tag, the release notes, the file names above, `latest.json`, the installer's `AppVersion` (the Windows "Apps" list), macOS `CFBundleShortVersionString` **and** `CFBundleVersion` (Info.plist is not part of the binary, so a release that reuses a host still gets a higher bundle version, which LaunchServices uses to choose between copies), the heading of `licenses/index.html`, and what the host shows (it reads `<resources>/release.json`). `version` in `src/host/Cargo.toml` is the host binary's own version: it goes up when the host input hash changes (see below): host code, `Cargo.lock`, the toolchain, the linked deps archive and the other inputs listed there. It is not tied to `src/runtime/`, which is neither in the binary nor in the hash (the runtime ships as files next to it, under the release version). It is always ≤ the release version, one host version names one binary (`host.mjs check-bump`, below), and is what the binary embeds (`vestra-host.exe`'s FileVersion/ProductVersion through `build.rs`), so a reused binary keeps the version it was built with. When to bump which: [doc/releases/README.md](../releases/README.md#release-steps).

**Reusing the host binary**: a release that changes only built-in plugins, the runtime's staged files, docs or the release version ships the host binary of an earlier release instead of compiling it (Windows packaging 21 → about 9 minutes, macOS 4.4 → about 2.5; estimates until the first measured run). What identifies a host is the **host input hash** (`node src/packaging/host.mjs hash [--target <triple>] [--rev <commit>] [--list]`), a SHA-256 over a manifest of:

- a recipe line (`cargo build --release --locked` in `src/host`, default features, no `RUSTFLAGS`, and the cargo-about version that writes `rust-crates.html`; `RECIPE` in host.mjs changes with either: **when `tool: cargo-about@…` in `_package.yml` is bumped, update `RECIPE` too**, a packaging test checks they agree) and the target triple;
- the deps archive the host links (`deps.json` → that platform's file and SHA-256: `mpv.lib` / `libmpv.dylib`);
- every file under `src/host/` except what cannot reach the binary: `tests/` (integration tests), `unsafe/gpu-probe/` (its own crate, not a dependency, not shipped), `examples/`, `*.md`, `clippy.toml`, `rustfmt.toml`, `deny.toml`. So `Cargo.toml` (the host version), `Cargo.lock`, `.cargo/config.toml`, `build.rs` and what it reads (`locales/`, `windows/`), `ui/` and the `#[cfg(test)]` modules (kept: when in doubt, a file is an input);
- every file a host source names in `include_str!` / `include_bytes!` / `#[path]`, wherever it is (today `src/assets/fonts/noto-cjk/NotoSansCJKsc-Regular.otf`), found by scanning, so a new embed outside `src/host/` is not missed;
- `rust-toolchain.toml`, and `src/packaging/about.toml` / `about.hbs` (the crate license page `licenses/rust-crates.html` is reused with the binary).

Files are hashed as checked out (LF everywhere through `.gitattributes`), so a commit has the same hash on every system and in CI; the working tree counts tracked and untracked (not ignored) files. Not an input: the git commit `build.rs` embeds for `plugin.app`'s `build`; a reused binary reports the commit it was built from, which `host.json` records.

On CI (`_package.yml` with `reuse-host`, which release.yml sets unless `fresh_host`): `host.mjs fetch` looks through the 30 newest **published** releases (drafts never count) for a `host.json` whose entry for this platform has the same target and hash. It checks `host.json` and the archive (Windows: the portable zip; macOS: the `.app.zip`) against that release's `SHA256SUMS` and the extracted binary against the SHA-256 in `host.json`, and takes `rust-crates.html` from the same archive; a mismatch fails the job instead of quietly building. Before that it checks the host version against every published `host.json` (`check-bump`, below). Found: no toolchain, `cargo about` or `cargo build`; the bundle script gets `--binary` and `--rust-licenses`. Not found: the build as before. Either way the package goes through the same bundle, license check and smoke test. On macOS only the binary is reused: `Frameworks/` always comes from the pinned deps archive (an input of the hash), and `bundle-macos.mjs` runs `install_name_tool` and signs every Mach-O again, so a future Developer ID signature covers a reused binary as it covers a new one (Windows signing likewise signs `vestra-host.exe` again). The record is durable, the `host.json` release asset (listed in `SHA256SUMS`), not the Actions cache (7 days):

```json
{
  "schema": 1, "release": "0.7.2", "hostVersion": "0.7.1", "commit": "<the release's commit>",
  "hosts": {
    "windows-x64": {
      "target": "x86_64-pc-windows-msvc", "inputHash": "<64 hex>", "hostVersion": "0.7.1",
      "commit": "<the commit the binary was built from>", "binarySha256": "<64 hex>",
      "archive": "VestraPlayer-0.7.2-windows-x64-portable.zip",
      "binary": "VestraPlayer-0.7.2-windows-x64/vestra-host.exe",
      "licenses": "VestraPlayer-0.7.2-windows-x64/licenses/rust-crates.html",
      "reusedFrom": "v0.7.1"
    },
    "macos-arm64": { "…": "the same for aarch64-apple-darwin and the .app.zip" }
  }
}
```

`reusedFrom` is the release that first shipped that binary (`null` when this release built it). Every release carries the binary it ships in its own archive, so the next one takes it from the newest.

**One host version, one host** (`node src/packaging/host.mjs check-bump [--target <triple>]`): fails when a published release's `host.json` lists this platform's host under the current host version with another input hash, or a higher host version than the current one. Two different binaries under one host version would share everything keyed by it; the GPU crash guard, for example, is keyed by host version and driver, so a guard the old binary set would stick to the fixed one. It runs in release.yml's `verify` job (both platforms, also on dry runs), inside `host.mjs fetch` and `--reuse-host`, and locally before tagging (doc/releases/README.md, release steps).

**Local release staging** (Windows; `bundle-macos.mjs` takes the same flags): one persistent release target directory, `C:\vestra\target-release`, keeps `cargo build --release` incremental (dependencies stay built; only changed crates compile). Agents may keep throw-away target directories for checks.

```
. C:\vestra\env.ps1 -Target target-release
cd src; node packaging/bundle-windows.mjs --out C:\vestra\stage-release --no-installer --reuse-host
```

`--reuse-host` takes, in order: the host cache (`$VESTRA_HOST_CACHE`, default `<CARGO_TARGET_DIR>/vestra-host-cache/<target>/<hash>/`: every host it resolves lands there with its `rust-crates.html`, about 60 MB each); `--binary <exe>` when `--host-commit <rev>` names the commit it was built from and that commit has the current hash (an older staged build, for example `C:\vestra\stage-main`); the newest published release with that hash (gh, logged in; the host version is checked against the published ones first); otherwise `cargo build --release --locked` in `$CARGO_TARGET_DIR` (take `C:\vestra\build.lock` first, §8 of the workflow). `--no-build` fails instead of building. Only "no published release has this hash" leads to the build; a release that does not check out against its `SHA256SUMS` / `host.json`, or a host version that has to go up, stops with an error, and an unavailable lookup (no gh login, offline) builds, locally only, with a warning that the host version was not checked. On CI an unreachable lookup fails the job (`host.mjs fetch` and `check-bump` exit non-zero), so a release never skips the check. Every gh call is tried 3 times (2 s, then 4 s apart) first. A release with a `host.json` but no `SHA256SUMS` counts as a verification failure, not as unreachable. Host versions compare by semver precedence, so `0.7.3+fix` is the same host version as `0.7.3` and needs the same inputs. Measured 2026-11-03 on the laptop for a plugin-only change: the hash 0.2 s and no cargo; the whole stage 130 s, of which packing the 16 built-in plugins 81 s and the zip (`tar.exe`, no 7-Zip) 20 s.

**Local Windows release (no Actions)**: when GitHub Actions cannot run (0.8.0, 2026-11-12: minutes exhausted), the release is built on the Windows machine with the same scripts release.yml runs. On the commit to be tagged: `node src/packaging/host.mjs versions` and `check-bump`; in `src/`, `VESTRA_SDK_STRICT=1 npm run test:sdk` and `npm run sdk:sync-slint -- --strict`; `npm run ci:local`. Tag the release commit on main (working tree clean): `git tag -a v<version> -m "Vestra Player <version>"`, `git push origin v<version>`; a pushed tag is never moved or re-pushed (a fix ships as the next patch). Then, with `C:\vestra\build.lock` held: `cargo build --release --locked` in `src/host`; `bundle-windows.mjs --out <stage> --binary <target>\release\vestra-host.exe` (no `--rust-licenses`: it runs cargo-about 0.9.2 as `_package.yml` does when it builds; Inno Setup from `%LOCALAPPDATA%\Programs\Inno Setup 6`); `smoke.mjs` on the staged directory (not a silent install: the same AppId would take over the installed player's registration); copy only `VestraPlayer-<version>-windows-x64-setup.exe` and `…-portable.zip` from `<stage>` into an empty `<dist>`; host.json, the fixed-name copy, SHA256SUMS and latest.json are written there; then, in Git Bash with `jq` (1.7.1, `C:\vestra\tools\bin`), `host.mjs record`, the `host.json` merge (its `commit` is the full `git rev-parse HEAD` of the tagged commit), `stable-names.sh`, `sha256sum` (Git Bash marks binary mode with `*`; rewrite to `<hash>  <name>`), `sha256sum -c`, `latest-json.sh write` and `check`. HEAD must be the release commit when cargo builds: `build.rs` embeds its short hash (About's "build") and `host.mjs record` writes it into `host.json`. Differences from the workflow: no 7-Zip locally, so the portable zip is written by `tar.exe` (bsdtar); a Windows-only release lists only `windows-x64` in `latest.json` and `host.json` (draft-release requires `macos-arm64` too), so the macOS update check offers the release page instead of a download and the download page's build fails its dead-button check until macOS ships or `downloads.macos` is removed from its `site.config.json`. `gh release create v<version> --verify-tag --title "Vestra Player <version>" --notes-file doc/releases/v<version>.md <dist>/*` uploads; without a CI step after it, publish directly instead of `--draft`. Unsigned as before; release.yml makes no attestations.

**exe icon and version info**: on the MSVC target, `src/host/build.rs` uses `src/host/windows/resources.rs` to write the `.res` directly (the icon `src/host/windows/vestra.ico` plus VERSIONINFO) and hands it to link.exe for embedding, so rc.exe is not needed; the output is byte-for-byte identical to what `llvm-rc` produces for the same `.rc`. `vestra.ico` is generated with `node packaging/icon.mjs --ico host/windows/vestra.ico` and committed, and `_static` uses `--check` to confirm it matches the logo: it compares each entry's directory fields and decoded pixels, not bytes (the zlib output of PNG entries differs between x64 Linux and arm64 macOS); the tests are in `src/packaging/tests/` (`npm run test:packaging`).

## Running everything manually (including macOS)

```
gh workflow run ci.yml --repo vestrasys/vestra-player --ref <branch> -f full=true
```

Or on the Actions page choose CI → Run workflow → check full. A manual run with `full=false` counts as "all changes" and runs static + windows.

## Local equivalent commands

In `src/`:

```
npm run ci:local                  # static + clippy/test/doc for the local system
npm run ci:local -- --static      # static checks only
npm run ci:local -- --advisories  # also check RustSec advisories
npm run ci:local -- --strict-sdk  # SDK product data must match too (SDK upgrade, before a release)
```

**SDK agreement: contract data fails, product data warns** ([agentic-workflow.md §1.6](../../agentic-workflow/agentic-workflow.md)). `test:sdk` (`src/tests/sdk/host-agreement.test.ts`) and `sdk:sync-slint` compare the installed `@vestra-player/sdk` with the player. Contract data, anything that decides whether the player accepts a request or how a plugin or TestHost behaves, always fails: `apiVersion`, the manifest fields and the words that refuse a removed `capabilities` field, the built-in-only requests, limits, error codes, wire shapes, menu ids and keys, bar button icons, theme ids and palette token names (directional, below), wake events, TestHost behaviour cases (among them its refusal of a plugin command on the player's own menu paths), the ids and menu paths of `BUILTIN_COMMANDS`' rows owned by `host` (TestHost takes its menu conflicts and its share of `COMMAND_LIMITS.total` from them), the list of synced Slint files, and the Slint library's type surface: in each synced file, the exported structs with their fields and types, exported enums, and the exported components' and globals' non-private property declarations (name, direction, type), compared between `host/ui` and the SDK's copy, because TestHost resolves `@vestra/…` imports from that copy and checks the values a plugin sets against it. These checks are directional: whatever would let TestHost accept what the player refuses fails, which is an SDK entry the player lacks or declares differently (a struct field, property, enum value or palette token), a menu path of the player's own commands that `BUILTIN_COMMANDS` lacks, or fewer host rows than the player has own commands. Because TestHost takes a type it cannot resolve as any value, every exported declaration of the player's library (struct, enum, component, global) must also be in the SDK copy, and a copy file that parses empty fails: a new exported declaration therefore needs the SDK sync before it merges. What only makes TestHost stricter than the player (a new property, struct field, enum value or token in a declaration both have; a host row or menu path only the SDK has) warns, since plugins need the next SDK to use a player addition anyway. Product data only warns between SDK releases: the rest of `BUILTIN_COMMANDS` (titles outside the menu, keys, the built-in plugins' rows) and `BUILTIN_SUBMENUS`, the byte-for-byte Slint library copy, the test host's Chinese texts and palette colour values. A failing product test is reported as a TODO (`⚠ … # product data: warns until the next SDK sync`) and does not fail the run, and `sdk:sync-slint` prints a warning and exits 0. Only a failed comparison (node:assert's `AssertionError`) is downgraded: any other error in a product test (a reader that no longer finds its Rust or Slint, a `TypeError`, a plugin that throws on start, `sync-sdk-slint.mjs` crashing) fails in both modes.

- `VESTRA_SDK_STRICT=1` makes product data fail as well (`sdk:sync-slint -- --strict` does the same for the Slint copy). It is required when the player upgrades its SDK dependency and before every release; `release.yml`'s `sdk-agreement` job runs both strictly and the package jobs need it. `_static.yml` takes an `sdk_strict` input (default `false`) and passes it to the ts job as `VESTRA_SDK_STRICT`.
- `ci:local -- --strict-sdk` sets `VESTRA_SDK_STRICT=1` for all its steps.
- `VESTRA_SDK_ADVISORY_FILE`: when set, each product-data warning is appended to that file as one line. `ci:local` sets it to a temporary file and, when it is not empty, prints `advisories: <count>` and the lines after its summary (they do not change the exit code).

Before the checks, `ci:local` compares each `package-lock.json` it installs from in CI (`src/` and every plugin with its own, as `setup-node` does) with `node_modules/.package-lock.json` and runs `npm ci` where they differ (CI always installs fresh; a worktree's stale `node_modules` otherwise shows up as unrelated type errors). Requires `brew install typos-cli actionlint zizmor cargo-deny cargo-shear`. cargo output goes to `$CARGO_TARGET_DIR`, or to `vestra-target/ci` in the system temp directory when it is not set. Locally, `portability` runs in full. Homebrew's Rust does not read `rust-toolchain.toml`, so the local version applies.

**Windows (first set up 2026-10-25)**: rustup (MSVC) reads `rust-toolchain.toml`; VS 2022 Build Tools with the C++ workload; Node 26; Git for Windows. The tools at the versions `_static.yml` / `_package.yml` install (typos 1.51.1, actionlint 1.7.12, zizmor 1.31.1, cargo-deny 0.20.2, cargo-shear 1.14.0, cargo-about 0.9.2) are the `x86_64-pc-windows-msvc` / `windows_amd64` assets of each project's GitHub release, checked against the release's asset digest. The deps archive is what `setup-libmpv` downloads (`gh release download <release> -p vestra-deps-windows-x64.zip`, SHA-256 from `deps.json`); set `MPV_LIBRARY_DIR` and `VESTRA_DEPS_DIR` to the extracted directory and put it on `PATH`, as CI does. CI never runs the static ts job on Windows, so `ci:local` on Windows is the only place the plugin tests run there; the ignored real-machine host test `software_rendering_decodes_in_hardware` needs `ffmpeg` on `PATH` (the deps' `ffmpeg\` directory). Packaging without Inno Setup: `bundle-windows.mjs --no-installer`; without 7-Zip the portable zip is written with Windows' own `tar.exe` (bsdtar). `fetch-node.mjs` needs `gpgv` from `C:\Program Files\Git\usr\bin`: append that directory to the end of `PATH`, never the front (its `link.exe` would shadow MSVC's).

## Cost

Billing multipliers: Linux 1, Windows 2, macOS 10; each job is rounded up to whole minutes and then multiplied (plan, ci-ok and lint count as 1 minute each; the macOS build-test takes 1.1–1.7 minutes of wall time, rounded up to 2 minutes, which is 20). The quota of a private repository is counted in these billed minutes; public repositories using standard runners are not billed.

**Cache**: only main (and nightly) writes; branches and PRs read main's cache (restore hits normally). On the evening of 2026-10-24 the repository cache was 7.2 GB / 10 GB in total, 67 entries: cargo `build-test` Windows 0.5–0.8 GB, macOS 0.77 GB; a few entries for an old Cargo.lock (about 3 GB) are unused and are deleted automatically after 7 days; when 10 GB is reached, eviction is by least recent use, so these old ones go first and the ones in use are not pushed out. Nightly packaging has a separate `package` cache (about 1 GB per system).

**Cold / warm cache measurements (job wall time, minutes)**

| job | Warm cache | Cold cache (release, no cache) | Billed |
| --- | --- | --- | --- |
| windows build-test | 3.8–4.8 (restore 45 s, npm 25 s, clippy 30–45 s, test 40–85 s) | 8.7 (clippy 3.8, test 3.8) | 8–10 / 18 |
| macos build-test | 1.1–1.2 (restore 19 s, clippy 10 s, test 23 s) | 1.7 (clippy 35 s, test 41 s) | 20 / 20 (occasionally 2.2 → 30) |
| ts (static) | 4.5–5.5, of which plugin tests 215–220 s; recording and upload add a few seconds | — | 5–6 |
| ui-props (Windows, only plugins changed) | not measured yet; estimated 3: restore 45 s, libmpv, compile `vestra-host` tests (locally 46 s on arm64), the check (locally 13 s) | — | about 6 |
| package windows | — | 21.0: `cargo build --release` 11.0, `cargo about` 1.3, 7z `-mx=9` 3.6, Inno Setup 1.9, smoke 1.1. Host reused from a release: no toolchain, `cargo about` or build, plus the download of the previous portable zip (estimated 8–10, not measured yet) | 42 (reused: about 20) |
| package macos | — | 4.4: release build 1.8, packaging 1.7, smoke 0.4. Host reused: about 2.5 (estimated) | 50 (reused: about 30) |

The macOS cache has almost no effect on billing (2 minutes cold or warm); the Windows cache saves about 8 each time.

**2026-10-24 13:00–20:30 (after ci/trim, 75 runs): 957 billed minutes in total**: Linux 417, Windows 190, macOS 350. Runs after 20:20 could not get a runner (quota used up).

| workflow / event | Billed minutes | Mainly |
| --- | --- | --- |
| main / push (30 runs) | 330 | macOS 120 (6 runs), ts 93, Windows 52, plan + ci-ok 47. From 17:27 to 18:39 main stayed red (ts failing), and each of the 9 pushes reran all plugin tests counted from the previous green run |
| CI / push (33 runs) | 325 | ts 148, Windows 78 (9 runs), plan + ci-ok 66, lint 31 |
| CI macOS / pull_request (8 runs) | 160 | 20 each time a PR that changes host is opened |
| release / push v0.4.2 | 142 | Packaging 92 (Windows 42, macOS 50), duplicate static + build-test 44 (main had already passed the same commit) |

Before that (2026-10-22 08:40 to 10-24 12:50, 136 runs) it was about 2470, of which docs-only pushes to main were about 690 and duplicate pull_request runs 310; both were removed in ci/trim.

**Changes in this round (estimated by replaying the runs of the 7.5 hours above)**

| Change | Savings |
| --- | --- |
| Plugin tests run only for changed plugins (`plugins`) | 26 of 47 ts jobs did not need a full run, about -77 in total (ts drops from 5–6 to 1–3) |
| main reuses Windows / macOS results that passed on the same tree on a branch | 2 times in this period (-36); when every PR is rebased before merging, -20 to -28 per PR that changes host |
| release skips static + build-test that main already passed | -44 each time (v0.4.2: 142 → about 98); waiting for main to finish costs at most a few Linux minutes |
| Portable zip `-mx=5` | about -6 per Windows packaging |
| Total | about 957 → 800 for these 7.5 hours (-16%) |
| nightly: no build-test when main already passed the tip; no packaging on docs-only days; packaging uses the cache | about 136 → about 60 per day with changes (Windows packaging with a warm cache estimated at 21 → 12 minutes, not measured) |

**Estimate per push (warm cache)**

| Scenario | Billed minutes |
| --- | --- |
| Branch push, docs only | 2 |
| Branch push, one plugin only | 10–12 (workshop 12): 4–6 plus `ui-props` about 6 (none when the plugin's tests record nothing) |
| Branch push, host changed (no plugin changes) | 13–15 (plan 1, lint 1, ts 2, Windows 8–10, ci-ok 1); a change to the host's Slint or value conversion tests all plugins: ts 5–6, Windows +about 1 for the check, 17–20 |
| Branch push, SDK version or `.github/` changed (all plugins + Windows, with the recorded props check) | 19–20 |
| PR opened (host changed) | + macOS 20 |
| main push, docs only / plugins only | 2 / 4–6 when the branch already checked the same tree, otherwise 10–12 |
| main push, host changed, PR rebased before merging, Windows and macOS both passed on the branch | 5 |
| main push, host changed, no reusable results | 33–35 |
| tag release (main already passed) | about 98; a release that reuses the host (plugins only) about 55 (estimated) |
| nightly (with changes, main already passed) | about 60 |

**What we now learn a bit later**: macOS compile / test errors on a branch (outside a local `ci:local`) only show up in CI after the PR is opened / the `ci:macos` label is added, or after merging into main; docs-only main pushes do not run typos (branch pushes do); release checks use the result of main's cached run (the cargo cache holds only dependencies, not the workspace's own crates; the package itself still does not use the cache, is built from scratch and smoke-tested); to rerun without the cache, run it manually with `checks=true`.

**Options that need a decision (not done)**

At the intensity above (a dozen or so PRs and dozens of pushes a day), even with the 16% saved, a busy working day costs 700–800 billed minutes, and the monthly quota of a private repository (Free 2000, Team 3000) is used up in a few days. Only the last three options solve this at the root.

| Option | Savings | Cost |
| --- | --- | --- |
| PR macOS runs only when the `ci:macos` label is added (no longer on opened) | -20 per PR that changes host (-160 in this period) | macOS problems show up in CI only after merging into main (branches already run `ci:local` on a Mac) |
| macOS on main only in nightly | another -20 per host push to main | macOS problems at most 24 hours late |
| nightly packaging once a week (RustSec still daily) | about -60/day → about -1500 per month | packaging / install / smoke problems found at most a week late; a manual dry run is possible before a release |
| Remove release | -98 each time | Not recommended: releases are infrequent, and this is the only packaging built from scratch without a cache |
| Self-hosted macOS runner (the user's Mac) | all macOS (350 in this period, 37%) becomes 0 billed | The Mac must be online, otherwise jobs queue forever; code from anyone who can push a branch to the private repository (including agents) runs on this Mac: needs a separate macOS user / VM (tart) that does not touch the keychain or personal files; must be removed before the repository goes public (fork PRs in a public repository can run code on a self-hosted runner); GitHub once announced a per-minute platform fee for self-hosted runners in private repositories; check the billing page for the current state |
| Self-hosted Windows | all Windows (190, 20%) | Needs an x64 Windows machine (a mini PC or a cloud VM, about 15–30 USD per month): VS 2022 Build Tools (MSVC, Windows SDK), Git for Windows (bash), rustup, Node 26, 7-Zip, Inno Setup 6, the runner service, a Defender exclusion for the work directory; same security issues as above. A Windows ARM VM on Apple silicon has to emulate x64, not recommended |
| Make the repository public | all standard runners free (branch protection also becomes available, and `ci-ok` becomes a real required check) | Before going public: a full-history secret scan (gitleaks); confirm that the internal discussions and round docs in `doc/` can be public; the GPL FFmpeg in the `deps-*` releases needs the corresponding source (macOS already has `-sources.tar`, Windows is a link to the upstream build); add a `pull_request` trigger for fork PRs (read-only token, no cache writes; plan.sh's `actions: read` works); protection rules for the `release` environment; remove self-hosted runners |
| Pay as you go (set a spending limit) | — | About 5–6 USD for these 7.5 hours at the actual minutes (Linux 417, Windows 95, macOS 35 minutes, estimated at GitHub's current unit prices; check the billing page), about 100–170 USD per month |

Also worth trying (to be measured when CI has quota): on Windows, put `target` and cargo home on a Dev Drive (ReFS) with a Defender exclusion, which usually makes Windows compiles 20–30% faster; getting the warm-cache macOS job under 60 seconds (now 66–72 seconds) would drop billing from 20 to 10, but that is too close to the boundary to be reliable. sccache does not help much: rust-cache is already a full match, and the remaining time is mostly the tests themselves and the cache download.
