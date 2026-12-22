import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdtemp, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test, { afterEach, beforeEach } from "node:test";
import type { Locale } from "@vestra-player/sdk";
import { HostError, startPlugin, TestHost } from "@vestra-player/sdk/testing";
import activate from "../main.ts";
import { compareVersions, deps, downloadUrl, installerExtension, isInstallerFor, LATEST_URL, numberedName, parseLatest, platformKey, releasePage, timing, UpdateError } from "../updates.ts";

const directory = new URL("..", import.meta.url);
const tick = () => new Promise((done) => setTimeout(done, 5));
async function until(predicate: () => boolean, what = "condition") {
  for (let i = 0; i < 1000; i++) {
    if (predicate()) return;
    await tick();
  }
  assert.fail(`timed out waiting for ${what}`);
}

type Route = { status?: number; body?: string | Buffer; headers?: Record<string, string> } | "offline";
/** A fetch that answers from a route table; unknown addresses are 404. Nothing leaves the machine. */
class FakeNet {
  routes = new Map<string, Route>();
  requests: string[] = [];
  count = (url: string) => this.requests.filter((r) => r === url).length;
  fetch = async (url: string, init: RequestInit): Promise<Response> => {
    this.requests.push(url);
    assert.equal(init.redirect, "manual", "redirects are followed by hand (https only)");
    const route = this.routes.get(url) ?? { status: 404 };
    if (route === "offline") throw new TypeError("fetch failed", { cause: { code: "ENOTFOUND", message: "getaddrinfo ENOTFOUND github.com" } });
    const status = route.status ?? 200;
    const body = route.body === undefined || status >= 300 ? null : Buffer.from(route.body);
    return new Response(body, { status, headers: { ...(body ? { "content-length": String(body.length) } : {}), ...route.headers } });
  };
}

const INSTALLER = Buffer.from("MZ fake Vestra Player setup program ".repeat(64));
const SHA = createHash("sha256").update(INSTALLER).digest("hex");
const FILE = "VestraPlayer-windows-x64-setup.exe";
function latest(version: string, extra: Record<string, unknown> = {}) {
  return JSON.stringify({
    schema: 1,
    version,
    published: "2026-11-05T10:00:00Z",
    notes: `https://github.com/vestrasys/vestra-player/releases/tag/v${version}`,
    downloads: {
      "windows-x64": { file: FILE, size: INSTALLER.length, sha256: SHA },
      "macos-arm64": { file: "VestraPlayer-macos-arm64.dmg", size: 10, sha256: "0".repeat(64) },
    },
    somethingNew: { ignored: true },
    ...extra,
  });
}

let net: FakeNet;
let now: number;
let downloads: string;
const saved = { ...deps };
const savedTiming = { ...timing };
beforeEach(async () => {
  net = new FakeNet();
  now = Date.parse("2026-11-06T08:00:00Z");
  downloads = await mkdtemp(join(tmpdir(), "vestra-info-downloads-"));
  Object.assign(deps, { fetch: net.fetch, now: () => now, downloads: () => downloads });
  // The automatic check stays out of the way unless a test shortens it.
  Object.assign(timing, { startDelay: 1_000_000_000 });
});
afterEach(async () => {
  Object.assign(deps, saved);
  Object.assign(timing, savedTiming);
  await rm(downloads, { recursive: true, force: true });
});

async function start(options: { version?: string; dataDirectory?: string; locale?: Locale; os?: "windows" | "macos"; arch?: string; temporary?: boolean } = {}) {
  const host = new TestHost();
  host.app = {
    version: options.version ?? "0.6.2",
    build: "abc1234",
    components: { mpv: "mpv v0.41.0", libav: { ffmpeg: "9.0.2" }, slint: "1.16.1" },
    ...(options.temporary ? { temporary: true } : {}),
  };
  host.systemInfo = { ...host.systemInfo, os: options.os ?? "windows", arch: options.arch ?? "x86_64" };
  host.packages = [];
  const started = await startPlugin(activate, {
    directory,
    host,
    ...(options.locale ? { locale: options.locale } : {}),
    ...(options.dataDirectory ? { dataDirectory: options.dataDirectory } : {}),
  });
  // The player's start-up settled, as after every start; left out while a test keeps the automatic check away.
  if (timing.startDelay < 10_000) playerStarted(host);
  return { host, plugin: started.plugin, stop: () => started.stop() };
}
const playerStarted = (host: TestHost) => host.emit("app.started", { version: host.app.version, previous: host.app.version });
/** Check for Updates… and wait for the result in the About window. */
async function manualCheck(host: TestHost) {
  await host.command("info.update").run();
  const window = host.window("about");
  await until(() => window.props["update-state"] !== "checking", "the check");
  await host.settle();
  return window;
}

test("J10: Check for Updates… in the command palette only (881; menu sweep B5); Options ▸ General ▸ Updates, on by default", async () => {
  const { host, stop } = await start();
  try {
    assert.deepEqual(host.command("info.update").declaration, {
      title: "Check for Updates…", path: [], order: 881, group: "windows", radio: false, bindings: [], focus: null, repeat: false, category: { $vestraText: "Help" }, home: "info.about",
    });
    assert.deepEqual(host.conflicts, []);
    const page = host.settingsPage("info.updates");
    assert.deepEqual([page.category, page.title, page.order, page.file], ["general", "Updates", 20, "ui/updates.slint"]);
    assert.equal(page.props["auto-check"], true);
    // Nothing keeps the plugin running for the check (its timer does not count; lazy activation).
    assert.deepEqual(host.keepsRunning, []);
    assert.equal(net.requests.length, 0, "nothing goes online at activation");
  } finally {
    await stop();
  }
});

test("J10: Check for Updates… with a newer release: version, date, Download and Release Notes in About", async () => {
  net.routes.set(LATEST_URL, { body: latest("0.6.3") });
  const { host, stop } = await start();
  try {
    const window = await manualCheck(host);
    assert.equal(window.visible, true);
    assert.equal(window.props["update-state"], "available");
    assert.equal(window.props["latest-version"], "0.6.3");
    assert.equal(window.props["latest-date"], "2026-11-05");
    assert.equal(window.props["update-button"], "download");
    assert.equal(window.props["has-notes"], true);
    assert.deepEqual(host.osd, [], "a manual check shows it in the window, not on the video");
    window.emit("release-notes");
    await until(() => host.system.urls.length === 1);
    assert.deepEqual(host.system.urls, ["https://github.com/vestrasys/vestra-player/releases/tag/v0.6.3"]);
  } finally {
    await stop();
  }
});

test("J10: the same or an older release is up to date", async () => {
  for (const [version, running] of [["0.6.2", "0.6.2"], ["0.6.1", "0.6.2"], ["0.6.2", "0.6.2-rc.1"]] as const) {
    net.routes.set(LATEST_URL, { body: latest(version) });
    const { host, stop } = await start({ version: running });
    try {
      const window = await manualCheck(host);
      const expected = version === "0.6.2" && running === "0.6.2-rc.1" ? "available" : "current";
      assert.equal(window.props["update-state"], expected, `${version} vs ${running}`);
      if (expected === "current") assert.equal(window.props["update-button"], "check");
    } finally {
      await stop();
    }
  }
});

test("J10: a manual check says why it failed: offline, 404, rate limits, malformed JSON, unknown schema", async () => {
  const cases: [Route, string, string][] = [
    ["offline", "offline", ""],
    [{ status: 404 }, "not-found", "404"],
    [{ status: 403 }, "rate-limited", "403"],
    [{ status: 429 }, "rate-limited", "429"],
    [{ status: 500 }, "http", "500"],
    [{ body: "{ not json" }, "invalid", ""],
    [{ body: JSON.stringify({ schema: 1, downloads: {} }) }, "invalid", ""],
    [{ body: latest("0.7.0", { schema: 2 }) }, "schema", ""],
  ];
  for (const [route, code, detail] of cases) {
    net.routes.set(LATEST_URL, route);
    const { host, stop } = await start();
    try {
      const window = await manualCheck(host);
      assert.equal(window.props["update-state"], "failed", code);
      assert.equal(window.props["update-error"], code);
      assert.equal(window.props["update-detail"], detail);
      assert.equal(window.props["update-button"], "check", "Check Now tries again");
      assert.deepEqual(host.osd, []);
    } finally {
      await stop();
    }
  }
});

test("J10: redirects are followed over https only", async () => {
  const objects = "https://objects.githubusercontent.com/latest.json";
  net.routes.set(LATEST_URL, { status: 302, headers: { location: objects } });
  net.routes.set(objects, { body: latest("0.6.3") });
  const { host, stop } = await start();
  try {
    assert.equal((await manualCheck(host)).props["update-state"], "available");
    net.routes.set(LATEST_URL, { status: 302, headers: { location: "http://example.com/latest.json" } });
    const window = await manualCheck(host);
    assert.equal(window.props["update-state"], "failed");
    assert.equal(net.count("http://example.com/latest.json"), 0, "never fetched over http");
  } finally {
    await stop();
  }
});

test("J10: no installer for this platform: Open Release Page instead of Download", async () => {
  net.routes.set(LATEST_URL, { body: latest("0.6.3") });
  const { host, stop } = await start({ os: "macos", arch: "x86_64" });
  try {
    const window = await manualCheck(host);
    assert.equal(window.props["update-state"], "available");
    assert.equal(window.props["update-button"], "release-page");
    window.emit("update-action");
    await until(() => host.system.urls.length === 1);
    assert.equal(host.system.urls[0], "https://github.com/vestrasys/vestra-player/releases/tag/v0.6.3");
  } finally {
    await stop();
  }
});

test("J10 automatic check: after the player's start, one OSD notice per new version, quiet failures, at most once a day", async () => {
  const data = await mkdtemp(join(tmpdir(), "vestra-info-data-"));
  try {
    Object.assign(timing, { startDelay: 20 });
    net.routes.set(LATEST_URL, { body: latest("0.6.3") });
    let run = await start({ dataDirectory: data });
    await until(() => run.host.osd.length === 1, "the notice");
    assert.deepEqual(run.host.osd, ["Vestra Player 0.6.3 is available. Open About Vestra Player… to download it."]);
    assert.equal(net.count(LATEST_URL), 1);
    // The About window shows the marker without going online again.
    await run.host.command("info.about").run();
    await run.host.settle();
    assert.equal(run.host.window("about").props["update-state"], "available");
    await run.stop();

    // Next start within the day: no request.
    now += 60 * 60 * 1000;
    run = await start({ dataDirectory: data });
    await new Promise((done) => setTimeout(done, 100));
    assert.equal(net.count(LATEST_URL), 1, "throttled to once a day");
    await run.stop();

    // A day later the same version: checked again, no second notice.
    now += timing.interval;
    run = await start({ dataDirectory: data });
    await until(() => net.count(LATEST_URL) === 2, "the daily check");
    await new Promise((done) => setTimeout(done, 50));
    assert.deepEqual(run.host.osd, [], "one notice per version");
    await run.stop();

    // A day later, offline: quiet (logged only), the window keeps the last known release.
    now += timing.interval;
    net.routes.set(LATEST_URL, "offline");
    run = await start({ dataDirectory: data });
    await until(() => net.count(LATEST_URL) === 3, "the offline check");
    await new Promise((done) => setTimeout(done, 50));
    assert.deepEqual(run.host.osd, []);
    await run.host.command("info.about").run();
    await run.host.settle();
    assert.equal(run.host.window("about").props["update-state"], "available");
    assert.equal(run.host.window("about").props["update-error"], "");
    await run.stop();

    // A day later, a newer version again: one more notice.
    now += timing.interval;
    net.routes.set(LATEST_URL, { body: latest("0.6.4") });
    run = await start({ dataDirectory: data });
    await until(() => run.host.osd.length === 1, "the second notice");
    assert.deepEqual(run.host.osd, ["Vestra Player 0.6.4 is available. Open About Vestra Player… to download it."]);
    await run.stop();
  } finally {
    await rm(data, { recursive: true, force: true });
  }
});

test("J10: turning the automatic check off in Options stops it; Check for Updates… still works", async () => {
  const data = await mkdtemp(join(tmpdir(), "vestra-info-data-"));
  try {
    net.routes.set(LATEST_URL, { body: latest("0.6.3") });
    let run = await start({ dataDirectory: data });
    run.host.settingsPage("info.updates").emit("toggle-auto", false);
    await run.host.settle();
    assert.equal(run.host.settingsPage("info.updates").props["auto-check"], false);
    await run.stop();
    Object.assign(timing, { startDelay: 10 });
    run = await start({ dataDirectory: data });
    assert.equal(run.host.settingsPage("info.updates").props["auto-check"], false, "kept in updates.json");
    await new Promise((done) => setTimeout(done, 100));
    assert.equal(net.count(LATEST_URL), 0, "no automatic check");
    assert.equal((await manualCheck(run.host)).props["update-state"], "available");
    await run.stop();
  } finally {
    await rm(data, { recursive: true, force: true });
  }
});

test("J10 download: into Downloads with progress, size and sha256 checked, then Run Installer opens it", async () => {
  net.routes.set(LATEST_URL, { body: latest("0.6.3") });
  net.routes.set(downloadUrl("0.6.3", FILE), { status: 302, headers: { location: "https://objects.githubusercontent.com/setup.exe" } });
  net.routes.set("https://objects.githubusercontent.com/setup.exe", { body: INSTALLER });
  const { host, stop } = await start();
  try {
    const window = await manualCheck(host);
    window.emit("update-action");
    await until(() => window.props["update-state"] === "downloaded", "the download");
    await host.settle();
    const path = join(downloads, FILE);
    assert.deepEqual(await readFile(path), INSTALLER);
    assert.deepEqual(await readdir(downloads), [FILE], "no part file left");
    assert.equal(window.props["installer-path"], path);
    assert.equal(window.props.received, INSTALLER.length);
    assert.equal(window.props.total, INSTALLER.length);
    assert.equal(window.props["update-button"], "run");
    assert.equal(host.command("info.update").state.busy, false);
    window.emit("update-action");
    await until(() => host.system.opened.length === 1, "the installer");
    assert.deepEqual(host.system.opened, [path], "started by the system, never run by the plugin itself");
    // A file that changed after the download is not started.
    await writeFile(path, "tampered");
    window.emit("update-action");
    await until(() => window.props["update-state"] === "download-failed");
    await host.settle(); // the SDK writes the changed properties one host call at a time
    assert.equal(window.props["update-error"], "sha256");
    assert.equal(host.system.opened.length, 1);
  } finally {
    await stop();
  }
});

test("J10 download: a size or checksum mismatch is rejected and nothing is kept", async () => {
  const wrong = Buffer.from(INSTALLER);
  wrong[0] = 0x4e;
  const cases: [Buffer, string][] = [
    [INSTALLER.subarray(0, INSTALLER.length - 1), "size"],
    [Buffer.concat([INSTALLER, Buffer.from("x")]), "size"],
    [wrong, "sha256"],
  ];
  for (const [body, code] of cases) {
    net.routes.set(LATEST_URL, { body: latest("0.6.3") });
    net.routes.set(downloadUrl("0.6.3", FILE), { body });
    const { host, stop } = await start();
    try {
      const window = await manualCheck(host);
      window.emit("update-action");
      await until(() => window.props["update-state"] === "download-failed", code);
      await host.settle();
      assert.equal(window.props["update-error"], code);
      assert.equal(window.props["update-button"], "download", "Download tries again");
      assert.deepEqual(await readdir(downloads), [], `${code}: no file left`);
      assert.deepEqual(host.system.opened, []);
    } finally {
      await stop();
    }
  }
});

test("J10 download: the command is busy while it runs (keeps the plugin running); Cancel stops it", async () => {
  net.routes.set(LATEST_URL, { body: latest("0.6.3") });
  let release!: () => void;
  const gate = new Promise<void>((done) => (release = done));
  const fetch = net.fetch;
  deps.fetch = async (url, init) => {
    if (url !== downloadUrl("0.6.3", FILE)) return fetch(url, init);
    const stream = new ReadableStream<Uint8Array>({
      async start(controller) {
        controller.enqueue(new Uint8Array(INSTALLER.subarray(0, 100)));
        await gate;
        controller.close();
      },
    });
    init.signal?.addEventListener("abort", () => release());
    return new Response(stream, { status: 200 });
  };
  const { host, stop } = await start();
  try {
    const window = await manualCheck(host);
    window.emit("update-action");
    await until(() => window.props["update-state"] === "downloading" && window.props.received === 100, "progress");
    await host.settle();
    assert.equal(host.command("info.update").state.busy, true);
    assert.equal(window.props["update-button"], "cancel");
    window.emit("update-action");
    await until(() => window.props["update-state"] === "available", "cancelled");
    await host.settle();
    assert.equal(host.command("info.update").state.busy, false);
    assert.deepEqual(await readdir(downloads), []);
  } finally {
    release();
    await stop();
  }
});

test("J10 pure rules: versions, platforms, latest.json", () => {
  assert.ok(compareVersions("0.6.3", "0.6.2")! > 0);
  assert.equal(compareVersions("0.6.2", "v0.6.2"), 0);
  assert.ok(compareVersions("0.10.0", "0.9.9")! > 0);
  assert.ok(compareVersions("1.0.0-rc.1", "1.0.0")! < 0);
  assert.ok(compareVersions("1.0.0-rc.2", "1.0.0-rc.10")! < 0);
  assert.ok(compareVersions("1.0.0-alpha", "1.0.0-alpha.1")! < 0);
  assert.equal(compareVersions("1.0.0+build.5", "1.0.0"), 0);
  assert.equal(compareVersions("latest", "1.0.0"), null);
  assert.equal(platformKey("windows", "x86_64"), "windows-x64");
  assert.equal(platformKey("macos", "aarch64"), "macos-arm64");
  assert.equal(platformKey("darwin", "arm64"), "macos-arm64");
  assert.equal(platformKey("other", "x86_64"), null);
  assert.equal(numberedName(FILE, 0), FILE);
  assert.equal(numberedName(FILE, 2), "VestraPlayer-windows-x64-setup (2).exe");
  assert.equal(numberedName("noext", 1), "noext (1)");
  assert.equal(
    downloadUrl("0.6.3", FILE),
    "https://github.com/vestrasys/vestra-player/releases/download/v0.6.3/VestraPlayer-windows-x64-setup.exe",
    "pinned to the release's tag, never releases/latest",
  );
  assert.equal(LATEST_URL, "https://github.com/vestrasys/vestra-player/releases/latest/download/latest.json");

  const ok = parseLatest(JSON.parse(latest("0.6.3")), "windows-x64");
  assert.deepEqual(ok, {
    version: "0.6.3", published: "2026-11-05", notesUrl: "https://github.com/vestrasys/vestra-player/releases/tag/v0.6.3",
    installer: { file: FILE, size: INSTALLER.length, sha256: SHA },
  });
  assert.equal(parseLatest(JSON.parse(latest("0.6.3")), "linux-x64").installer, null, "missing platform");
  assert.equal(parseLatest({ schema: "1.2", version: "0.6.3" }, "windows-x64").notesUrl, releasePage("0.6.3"), "a minor schema is read; notes default to the tag page");
  const code = (json: unknown) => {
    try {
      parseLatest(json, "windows-x64");
      return "ok";
    } catch (error) {
      return (error as UpdateError).code;
    }
  };
  assert.equal(code({ schema: 2, version: "0.7.0" }), "schema");
  assert.equal(code({ schema: 0, version: "0.7.0" }), "schema");
  assert.equal(code([]), "invalid");
  assert.equal(code({ version: "0.7.0" }), "invalid");
  assert.equal(code({ schema: 1, version: "seven" }), "invalid");
  const entry = (patch: Record<string, unknown>) => ({ schema: 1, version: "0.7.0", downloads: { "windows-x64": { file: FILE, size: 10, sha256: SHA, ...patch } } });
  assert.equal(code(entry({})), "ok");
  assert.equal(code(entry({ file: "../evil.exe" })), "invalid");
  assert.equal(code(entry({ file: "C:\\evil.exe" })), "invalid");
  assert.equal(code(entry({ file: "sub/evil.exe" })), "invalid");
  assert.equal(code(entry({ size: -1 })), "invalid");
  assert.equal(code(entry({ size: 2 * 1024 * 1024 * 1024 })), "invalid");
  assert.equal(code(entry({ sha256: "abc" })), "invalid");
  // Only what this system opens as an installer: .exe on Windows, .dmg on macOS.
  assert.equal(code(entry({ file: "VestraPlayer-windows-x64.zip" })), "invalid");
  assert.equal(code(entry({ file: "VestraPlayer-windows-x64.dmg" })), "invalid");
  assert.equal(code(entry({ file: "VestraPlayer-setup.EXE" })), "ok");
  assert.equal(parseLatest({ schema: 1, version: "0.7.0", downloads: { "macos-arm64": { file: "VestraPlayer.dmg", size: 10, sha256: SHA } } }, "macos-arm64").installer?.file, "VestraPlayer.dmg");
  assert.equal(installerExtension("windows-x64"), ".exe");
  assert.equal(installerExtension("macos-x64"), ".dmg");
  assert.equal(installerExtension("linux-x64"), null);
  assert.equal(isInstallerFor("a.exe", "macos-arm64"), false);
  assert.equal(isInstallerFor("a.exe", null), false);
  // Another platform's broken entry does not matter.
  assert.equal(code({ schema: 1, version: "0.7.0", downloads: { "windows-x64": { file: FILE, size: 10, sha256: SHA }, "macos-arm64": 5 } }), "ok");
});

test("J10 in Simplified Chinese: menu, settings page and notice", async () => {
  Object.assign(timing, { startDelay: 20 });
  net.routes.set(LATEST_URL, { body: latest("0.6.3") });
  const { host, stop } = await start({ locale: "zh-Hans" });
  try {
    assert.deepEqual([host.command("info.update").display.path, host.command("info.update").display.title], [[], "检查更新…"]);
    assert.equal(host.settingsPage("info.updates").title, "更新");
    await until(() => host.osd.length === 1);
    assert.deepEqual(host.osd, ["Vestra Player 0.6.3 已发布。打开“关于 Vestra Player…”即可下载。"]);
    assert.equal(host.translate("Version {} is available (released {}).", ["0.6.3", "2026-11-05"]), "新版本 0.6.3 可用（发布于 2026-11-05）。");
    assert.equal(host.translate("Run Installer"), "运行安装程序");
  } finally {
    await stop();
  }
});

test("J10: the new texts are machine translated in every language and marked for review", async () => {
  const pot = await readFile(new URL("../locales/messages.pot", import.meta.url), "utf8");
  const ids = [
    "Check for Updates…", "Updates", "Check Now", "Download", "Run Installer", "Release Notes", "Downloading version {0}: {1} of {2} MB",
    "the file's checksum does not match the release", "no data arrived for 30 seconds", "The latest version is {}.",
  ];
  for (const id of ids) assert.ok(pot.includes(`msgid "${id}"`), id);
  for (const lang of ["zh-Hans", "ja", "ko", "de", "fr", "es"]) {
    const po = await readFile(new URL(`../locales/${lang}.po`, import.meta.url), "utf8");
    for (const id of ids) {
      const escaped = id.replace(/[(){}.]/g, "\\$&");
      assert.match(po, new RegExp(`#, x-machine\nmsgid "${escaped}"\nmsgstr "[^"]+"`), `${lang}: ${id}`);
    }
  }
});

test("J10: an About window opened before any check offers Check Now; a refused release page is only logged", async () => {
  const { host, stop } = await start();
  try {
    await host.command("info.about").run();
    await host.settle();
    const window = host.window("about");
    assert.equal(window.props["update-state"], "");
    assert.equal(window.props["update-button"], "check");
    assert.equal(window.props["has-notes"], false);
    host.handle("system.openUrl", () => {
      throw new HostError("failed", "refused");
    });
    window.emit("release-notes");
    await host.settle();
    net.routes.set(LATEST_URL, { body: latest("0.6.3") });
    window.emit("update-action");
    await until(() => window.props["update-state"] === "available");
  } finally {
    await stop();
  }
});

/** A promise and the function that settles it. */
function gate() {
  let open!: () => void;
  const promise = new Promise<void>((done) => (open = done));
  return { promise, open };
}
/** A download answer that sends the installer's first `first` bytes, then the rest once `rest` settles; it errors when aborted. */
function slowInstaller(init: RequestInit, first: number, rest: Promise<void>) {
  const stream = new ReadableStream<Uint8Array>({
    async start(controller) {
      init.signal?.addEventListener("abort", () => {
        try {
          controller.error(new DOMException("aborted", "AbortError"));
        } catch {}
      });
      controller.enqueue(new Uint8Array(INSTALLER.subarray(0, first)));
      await rest;
      try {
        controller.enqueue(new Uint8Array(INSTALLER.subarray(first)));
        controller.close();
      } catch {}
    },
  });
  return new Response(stream, { status: 200, headers: { "content-length": String(INSTALLER.length) } });
}

test("J10 download: from the release's own tag (pinned version), never releases/latest", async () => {
  net.routes.set(LATEST_URL, { body: latest("0.6.3") });
  net.routes.set(downloadUrl("0.6.3", FILE), { body: INSTALLER });
  const { host, stop } = await start();
  try {
    const window = await manualCheck(host);
    window.emit("update-action");
    await until(() => window.props["update-state"] === "downloaded", "the download");
    assert.deepEqual(net.requests, [LATEST_URL, "https://github.com/vestrasys/vestra-player/releases/download/v0.6.3/VestraPlayer-windows-x64-setup.exe"]);
  } finally {
    await stop();
  }
});

test("J10 race: an automatic check that ends during a download leaves the download, its state and its release alone", async () => {
  const data = await mkdtemp(join(tmpdir(), "vestra-info-data-"));
  try {
    net.routes.set(LATEST_URL, { body: latest("0.6.3") });
    let run = await start({ dataDirectory: data });
    assert.equal((await manualCheck(run.host)).props["update-state"], "available");
    await run.stop();

    // A day later the automatic check is slow to answer, and the user starts the download meanwhile.
    now += timing.interval;
    Object.assign(timing, { startDelay: 20 });
    const check = gate();
    const transfer = gate();
    const fetch = net.fetch;
    deps.fetch = async (url, init) => {
      if (url === LATEST_URL) {
        net.requests.push(url);
        await check.promise;
        return new Response(latest("0.6.4"), { status: 200 });
      }
      if (url === downloadUrl("0.6.3", FILE)) return slowInstaller(init, 100, transfer.promise);
      return fetch(url, init);
    };
    run = await start({ dataDirectory: data });
    await run.host.command("info.about").run();
    await run.host.settle();
    const window = run.host.window("about");
    assert.equal(window.props["update-button"], "download");
    await until(() => net.count(LATEST_URL) === 2, "the automatic check");
    window.emit("update-action");
    await until(() => window.props["update-state"] === "downloading" && window.props.received === 100, "progress");
    check.open();
    await new Promise((done) => setTimeout(done, 50));
    await run.host.settle();
    assert.equal(window.props["update-state"], "downloading", "the check's answer does not change the state");
    assert.equal(window.props["latest-version"], "0.6.3", "nor the release being downloaded");
    assert.deepEqual(run.host.osd, []);
    transfer.open();
    await until(() => window.props["update-state"] === "downloaded", "the download");
    await run.host.settle();
    assert.equal(window.props["installer-path"], join(downloads, FILE));
    assert.equal(window.props["update-button"], "run");
    await run.stop();
  } finally {
    await rm(data, { recursive: true, force: true });
  }
});

test("J10 race: Check for Updates… during the automatic check shows checking and reports its failure", async () => {
  Object.assign(timing, { startDelay: 20 });
  const answer = gate();
  deps.fetch = async (url) => {
    net.requests.push(url);
    await answer.promise;
    throw new TypeError("fetch failed", { cause: { code: "ENOTFOUND", message: "getaddrinfo ENOTFOUND github.com" } });
  };
  const { host, stop } = await start();
  try {
    await until(() => net.count(LATEST_URL) === 1, "the automatic check");
    await host.command("info.update").run();
    await host.settle();
    const window = host.window("about");
    assert.equal(window.props["update-state"], "checking");
    assert.equal(window.props["update-button"], "");
    answer.open();
    await until(() => window.props["update-state"] !== "checking", "the result");
    await host.settle();
    assert.equal(window.props["update-state"], "failed");
    assert.equal(window.props["update-error"], "offline");
    assert.equal(net.count(LATEST_URL), 1, "the running check is reused, not started twice");
  } finally {
    answer.open();
    await stop();
  }
});

test("J10 download: another file of the same name in Downloads is kept, the installer gets a numbered name, a matching one is reused", async () => {
  const numbered = "VestraPlayer-windows-x64-setup (1).exe";
  net.routes.set(LATEST_URL, { body: latest("0.6.3") });
  net.routes.set(downloadUrl("0.6.3", FILE), { body: INSTALLER });
  await writeFile(join(downloads, FILE), "another file");
  const first = await start();
  try {
    const window = await manualCheck(first.host);
    window.emit("update-action");
    await until(() => window.props["update-state"] === "downloaded", "the download");
    await first.host.settle();
    assert.equal(window.props["installer-path"], join(downloads, numbered));
    assert.equal(await readFile(join(downloads, FILE), "utf8"), "another file", "never overwritten");
    assert.deepEqual(await readFile(join(downloads, numbered)), INSTALLER);
    window.emit("update-action");
    await until(() => first.host.system.opened.length === 1, "the installer");
    assert.deepEqual(first.host.system.opened, [join(downloads, numbered)]);
  } finally {
    await first.stop();
  }

  // The next download finds the numbered file already is this installer: no second copy, no request.
  const again = await start();
  try {
    const window = await manualCheck(again.host);
    const before = net.count(downloadUrl("0.6.3", FILE));
    window.emit("update-action");
    await until(() => window.props["update-state"] === "downloaded", "the reuse");
    await again.host.settle();
    assert.equal(window.props["installer-path"], join(downloads, numbered));
    assert.equal(net.count(downloadUrl("0.6.3", FILE)), before);
    assert.deepEqual((await readdir(downloads)).sort(), [FILE, numbered].sort());
  } finally {
    await again.stop();
  }
});

test("J10 download: no data for the stall timeout fails it, deletes the part file and says why", async () => {
  Object.assign(timing, { stallTimeout: 60 });
  net.routes.set(LATEST_URL, { body: latest("0.6.3") });
  const never = gate();
  const fetch = net.fetch;
  deps.fetch = async (url, init) => (url === downloadUrl("0.6.3", FILE) ? slowInstaller(init, 100, never.promise) : fetch(url, init));
  const { host, stop } = await start();
  try {
    const window = await manualCheck(host);
    window.emit("update-action");
    await until(() => window.props["update-state"] === "download-failed", "the stall");
    await host.settle();
    assert.equal(window.props["update-error"], "stalled");
    assert.equal(window.props.received, 0);
    assert.equal(window.props["update-button"], "download", "Download tries again");
    assert.equal(host.command("info.update").state.busy, false);
    assert.deepEqual(await readdir(downloads), [], "no part file left");
  } finally {
    never.open();
    await stop();
  }
});

test("J10 automatic check: after a failure it tries again an hour later, after a success a day later", async () => {
  const data = await mkdtemp(join(tmpdir(), "vestra-info-data-"));
  try {
    Object.assign(timing, { startDelay: 20 });
    net.routes.set(LATEST_URL, "offline");
    let run = await start({ dataDirectory: data });
    await until(() => net.count(LATEST_URL) === 1, "the failed check");
    await new Promise((done) => setTimeout(done, 20));
    await run.stop();

    now += 30 * 60 * 1000;
    run = await start({ dataDirectory: data });
    await new Promise((done) => setTimeout(done, 100));
    assert.equal(net.count(LATEST_URL), 1, "not before the hour");
    await run.stop();

    now += 31 * 60 * 1000;
    net.routes.set(LATEST_URL, { body: latest("0.6.3") });
    run = await start({ dataDirectory: data });
    await until(() => run.host.osd.length === 1, "the retry and its notice");
    assert.equal(net.count(LATEST_URL), 2);
    await run.stop();

    now += 2 * timing.retry;
    run = await start({ dataDirectory: data });
    await new Promise((done) => setTimeout(done, 100));
    assert.equal(net.count(LATEST_URL), 2, "a success keeps the daily cadence");
    await run.stop();
  } finally {
    await rm(data, { recursive: true, force: true });
  }
});

/** The `updates.json` the plugin keeps under `data`. */
async function settingsFile(data: string): Promise<string> {
  for (const entry of await readdir(data, { recursive: true, withFileTypes: true })) {
    if (entry.isFile() && entry.name === "updates.json") return join(entry.parentPath, entry.name);
  }
  return assert.fail("no updates.json");
}

test("J10: an installer that is not this system's type (.exe on Windows) is neither downloaded nor opened", async () => {
  const data = await mkdtemp(join(tmpdir(), "vestra-info-data-"));
  try {
    net.routes.set(LATEST_URL, { body: latest("0.6.3") });
    let run = await start({ dataDirectory: data });
    await manualCheck(run.host);
    await run.stop();
    // A stored release whose file is something else (edited by hand, say).
    const path = await settingsFile(data);
    const stored = JSON.parse(await readFile(path, "utf8"));
    stored.latest.installer.file = "VestraPlayer-windows-x64.zip";
    await writeFile(path, JSON.stringify(stored));
    run = await start({ dataDirectory: data });
    await run.host.command("info.about").run();
    await run.host.settle();
    const window = run.host.window("about");
    assert.equal(window.props["update-button"], "download");
    window.emit("update-action");
    await until(() => window.props["update-state"] === "download-failed", "the refusal");
    assert.equal(window.props["update-error"], "invalid");
    assert.equal(net.requests.filter((url) => url.includes("/releases/download/")).length, 0, "nothing downloaded");
    assert.deepEqual(await readdir(downloads), []);
    assert.deepEqual(run.host.system.opened, []);
    await run.stop();
  } finally {
    await rm(data, { recursive: true, force: true });
  }
});

test("J10: a player version that is not a version is logged and never called up to date", async () => {
  net.routes.set(LATEST_URL, { body: latest("0.6.3") });
  const warnings: string[] = [];
  const warn = console.warn;
  console.warn = (...args: unknown[]) => void warnings.push(args.map(String).join(" "));
  const { host, stop } = await start({ version: "dev-build" });
  try {
    const window = await manualCheck(host);
    assert.equal(window.props["update-state"], "unknown");
    assert.equal(window.props["latest-version"], "0.6.3");
    assert.equal(window.props["update-button"], "check");
    assert.deepEqual(host.osd, []);
    assert.ok(warnings.some((line) => line.includes('"dev-build"')), warnings.join("\n"));
  } finally {
    console.warn = warn;
    await stop();
  }
});

test("Guest windows (player 0.10.3): no automatic check in a temporary window; Check for Updates… still works", async () => {
  Object.assign(timing, { startDelay: 20 });
  net.routes.set(LATEST_URL, { body: latest("0.6.3") });
  const run = await start({ temporary: true });
  try {
    await new Promise((done) => setTimeout(done, 100));
    assert.equal(net.count(LATEST_URL), 0, "no automatic check");
    const window = await manualCheck(run.host);
    assert.equal(window.props["update-state"], "available");
    assert.equal(net.count(LATEST_URL), 1);
  } finally {
    await run.stop();
  }
});

// ------------------------------------------------------------ #543: the bottom bar's update button

const AVAILABLE = "Vestra Player 0.6.3 is available";
const DOWNLOADED = "Vestra Player 0.6.3 is downloaded: click to install";
const button = (host: TestHost) => host.barButtons.map((b) => b.tooltip);
/** Runs `body` with a data directory of its own. */
async function withData(body: (data: string) => Promise<void>) {
  const data = await mkdtemp(join(tmpdir(), "vestra-info-data-"));
  try {
    await body(data);
  } finally {
    await rm(data, { recursive: true, force: true });
  }
}

test("#543: no button until a newer version is known; then a blue one at the left end, and the Tools item next to About", async () => {
  Object.assign(timing, { startDelay: 20 });
  const answer = gate();
  deps.fetch = async (url) => {
    net.requests.push(url);
    await answer.promise;
    return new Response(latest("0.6.3"), { status: 200 });
  };
  const { host, stop } = await start();
  try {
    assert.deepEqual(button(host), []);
    assert.equal(host.commands.has("info.newer"), false);
    answer.open();
    await until(() => host.barButtons.length === 1, "the button");
    await host.settle();
    const [shown] = host.barButtons;
    assert.deepEqual([shown?.command, shown?.icon, shown?.order, shown?.notice, shown?.tooltip, shown?.enabled], ["info.newer", "update", 0, "button", AVAILABLE, true]);
    const { declaration, display } = host.command("info.newer");
    assert.deepEqual(display.path, ["工具", `${AVAILABLE}…`]);
    assert.deepEqual([declaration.order, declaration.group, declaration.home, declaration.bindings], [879, "settings-main", "info.about", []]);
    assert.deepEqual(host.conflicts, []);
    assert.deepEqual(host.osd, ["Vestra Player 0.6.3 is available. Open About Vestra Player… to download it."], "the one-time message as before");
    assert.deepEqual(host.keepsRunning, []);
    // A click opens About at its update row; nothing downloads or installs by itself.
    await shown!.click();
    const window = host.window("about");
    assert.equal(window.visible, true);
    assert.deepEqual([window.props["update-state"], window.props["update-button"]], ["available", "download"]);
    assert.deepEqual(net.requests, [LATEST_URL]);
    assert.deepEqual(host.system.opened, []);
  } finally {
    answer.open();
    await stop();
  }
});

test("#543: the same or an older release, or a player version that cannot be read: no button; a newer one that is withdrawn goes", async () => {
  for (const [version, running] of [["0.6.2", "0.6.2"], ["0.6.1", "0.6.2"], ["0.6.3", "dev-build"]] as const) {
    net.routes.set(LATEST_URL, { body: latest(version) });
    const { host, stop } = await start({ version: running });
    try {
      await manualCheck(host);
      assert.deepEqual(button(host), [], `${version} vs ${running}`);
    } finally {
      await stop();
    }
  }
  net.routes.set(LATEST_URL, { body: latest("0.6.3") });
  const { host, stop } = await start();
  try {
    await manualCheck(host);
    assert.deepEqual(button(host), [AVAILABLE]);
    net.routes.set(LATEST_URL, { body: latest("0.6.4") });
    await manualCheck(host);
    assert.deepEqual(button(host), ["Vestra Player 0.6.4 is available"], "one button, the newest version");
    net.routes.set(LATEST_URL, { body: latest("0.6.2") });
    await manualCheck(host);
    assert.deepEqual(button(host), []);
    assert.equal(host.commands.has("info.newer"), false, "the menu item goes with it");
  } finally {
    await stop();
  }
});

test("#543: the button is there right after a start, with the automatic check off too, and gone once the player was updated", () =>
  withData(async (data) => {
    net.routes.set(LATEST_URL, { body: latest("0.6.3") });
    let run = await start({ dataDirectory: data });
    await manualCheck(run.host);
    run.host.settingsPage("info.updates").emit("toggle-auto", false);
    await run.host.settle();
    assert.deepEqual(button(run.host), [AVAILABLE], "switching the check off changes nothing known");
    await run.stop();

    run = await start({ dataDirectory: data });
    assert.deepEqual(button(run.host), [AVAILABLE], "registered during activation, from updates.json");
    assert.equal(net.requests.length, 1);
    await run.stop();

    run = await start({ dataDirectory: data, version: "0.6.3" });
    assert.deepEqual(button(run.host), [], "updated: gone before any check");
    assert.equal(net.requests.length, 1);
    await run.stop();
  }));

test("#543: a failed check keeps the button; its click shows the version again, not the failure", async () => {
  net.routes.set(LATEST_URL, { body: latest("0.6.3") });
  const { host, stop } = await start();
  try {
    const window = await manualCheck(host);
    net.routes.set(LATEST_URL, "offline");
    await manualCheck(host);
    assert.equal(window.props["update-state"], "failed");
    assert.deepEqual(button(host), [AVAILABLE]);
    await host.barButtons[0]!.click();
    assert.deepEqual([window.props["update-state"], window.props["update-error"], window.props["update-button"]], ["available", "", "download"]);
  } finally {
    await stop();
  }
});

test("#543: a downloaded installer: the button says so, also after a restart, while the file is there", () =>
  withData(async (data) => {
    net.routes.set(LATEST_URL, { body: latest("0.6.3") });
    net.routes.set(downloadUrl("0.6.3", FILE), { body: INSTALLER });
    const path = join(downloads, FILE);
    let run = await start({ dataDirectory: data });
    let window = await manualCheck(run.host);
    window.emit("update-action");
    await until(() => button(run.host)[0] === DOWNLOADED, "the button's text");
    await run.host.settle();
    assert.equal(run.host.barButtons[0]?.notice, "button");
    await run.stop();

    // After standby or a restart: the same text, and what a click opens agrees with it.
    run = await start({ dataDirectory: data });
    assert.deepEqual(button(run.host), [DOWNLOADED]);
    await run.host.barButtons[0]!.click();
    window = run.host.window("about");
    assert.deepEqual([window.props["update-state"], window.props["update-button"], window.props["installer-path"]], ["downloaded", "run", path]);
    assert.deepEqual(run.host.system.opened, [], "a click on the button starts nothing");
    // A failed check changes nothing about it.
    net.routes.set(LATEST_URL, "offline");
    await manualCheck(run.host);
    assert.deepEqual(button(run.host), [DOWNLOADED]);
    await run.host.barButtons[0]!.click();
    assert.equal(window.props["update-button"], "run");
    // Changed on disk since: refused when run, and the button offers the version again.
    await writeFile(path, Buffer.alloc(INSTALLER.length));
    window.emit("update-action");
    await until(() => window.props["update-state"] === "download-failed", "the refusal");
    await run.host.settle();
    assert.deepEqual(run.host.system.opened, []);
    assert.deepEqual(button(run.host), [AVAILABLE]);
    await run.stop();

    // Downloaded again, then deleted between two runs.
    await rm(path);
    run = await start({ dataDirectory: data });
    assert.deepEqual(button(run.host), [AVAILABLE]);
    await run.host.barButtons[0]!.click();
    run.host.window("about").emit("update-action");
    await until(() => button(run.host)[0] === DOWNLOADED, "the second download");
    await run.stop();
    await rm(path);
    run = await start({ dataDirectory: data });
    assert.deepEqual(button(run.host), [AVAILABLE], "the file is gone");
    await run.stop();

    // A newer release than the downloaded one: that installer no longer counts.
    await writeFile(path, INSTALLER);
    run = await start({ dataDirectory: data });
    assert.deepEqual(button(run.host), [AVAILABLE], "forgotten once it was gone");
    await run.host.barButtons[0]!.click();
    run.host.window("about").emit("update-action");
    await until(() => button(run.host)[0] === DOWNLOADED, "the file found again by Download");
    net.routes.set(LATEST_URL, { body: latest("0.6.4") });
    await manualCheck(run.host);
    assert.deepEqual(button(run.host), ["Vestra Player 0.6.4 is available"]);
    await run.stop();
  }));

test("#543: a cancelled or failed download leaves the button as it was", async () => {
  net.routes.set(LATEST_URL, { body: latest("0.6.3") });
  net.routes.set(downloadUrl("0.6.3", FILE), "offline");
  const { host, stop } = await start();
  try {
    const window = await manualCheck(host);
    window.emit("update-action");
    await until(() => window.props["update-state"] === "download-failed", "the failure");
    await host.settle();
    assert.deepEqual(button(host), [AVAILABLE]);
    await host.barButtons[0]!.click();
    assert.equal(window.props["update-state"], "download-failed", "the reason and Download stay in the row");
  } finally {
    await stop();
  }
});

test("#543: the button's text in every language", () =>
  withData(async (data) => {
    net.routes.set(LATEST_URL, { body: latest("0.6.3") });
    const first = await start({ dataDirectory: data });
    await manualCheck(first.host);
    await first.stop();
    for (const [locale, text] of [
      ["zh-Hans", "Vestra Player 0.6.3 可用"],
      ["ja", "Vestra Player 0.6.3 が利用可能です"],
      ["ko", "Vestra Player 0.6.3 사용 가능"],
      // "i" + "st": the spell checker reads the German word as a typo.
      ["de", `Vestra Player 0.6.3 i${"st"} verfügbar`],
      ["fr", "Vestra Player 0.6.3 est disponible"],
      ["es", "Vestra Player 0.6.3 está disponible"],
    ] as const) {
      const run = await start({ dataDirectory: data, locale });
      assert.deepEqual(button(run.host), [text]);
      await run.stop();
    }
  }));

// ------------------------------------------------------------ the automatic check in a plugin that is in standby

const DAY = 24 * 60 * 60 * 1000;
/** Move the plugin's clock and the player's. */
async function pass(host: TestHost, ms: number) {
  now += ms;
  await host.advance(ms);
}
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));

test("standby: a start that wakes the plugin only by app.started checks when due, holds it for the wait and the request, then lets go", async () => {
  Object.assign(timing, { startDelay: 1_000_000_000 });
  const { host, stop } = await start();
  host.now = now;
  try {
    assert.ok(host.listening.has("app.started"));
    assert.deepEqual(host.keepsRunning, [], "asking to be woken keeps nothing running");
    await host.park();
    assert.equal(host.parked, true);
    Object.assign(timing, { startDelay: 60 });
    const answer = gate();
    deps.fetch = async (url) => {
      net.requests.push(url);
      await answer.promise;
      return new Response(latest("0.6.3"), { status: 200 });
    };
    playerStarted(host);
    await until(() => host.keepsRunning.length === 1, "the hold while it waits");
    assert.equal(host.parked, false);
    assert.equal(net.requests.length, 0, "not at once: the start is the player's");
    await until(() => net.requests.length === 1, "the request");
    assert.equal(host.keepsRunning.length, 1, "held while the request runs");
    playerStarted(host); // twice: joined
    answer.open();
    await until(() => host.keepsRunning.length === 0, "the hold's end");
    assert.deepEqual(button(host), [AVAILABLE], "registered before the hold ends: standby records it");
    assert.equal(net.requests.length, 1);
    // Not due any more: the next start does nothing and holds nothing.
    await host.park();
    playerStarted(host);
    await until(() => !host.parked, "the wake");
    await host.settle();
    assert.deepEqual(host.keepsRunning, []);
    await wait(120);
    assert.equal(net.requests.length, 1);
    assert.deepEqual(button(host), [AVAILABLE], "the mark stays, from updates.json");
  } finally {
    await stop();
  }
});

test("standby: in a player left running the clock wakes the plugin when a check is due: a day later, an hour after a failure", async () => {
  Object.assign(timing, { startDelay: 10 });
  net.routes.set(LATEST_URL, "offline");
  const host = (await start()).host;
  try {
    host.now = now;
    await until(() => net.requests.length === 1 && host.keepsRunning.length === 0, "the first check");
    await host.park();
    await pass(host, timing.retry - 1000);
    assert.equal(host.parked, true, "not before the hour");
    net.routes.set(LATEST_URL, { body: latest("0.6.2") });
    await pass(host, 1000);
    await until(() => net.requests.length === 2 && host.keepsRunning.length === 0, "the retry");
    assert.deepEqual(button(host), []);
    net.routes.set(LATEST_URL, { body: latest("0.6.3") });
    for (let day = 0; day < 2; day++) {
      await host.park();
      await pass(host, DAY - 1000);
      assert.equal(host.parked, true, "not before the day");
      await pass(host, 1000);
      await until(() => net.requests.length === 3 + day && host.keepsRunning.length === 0, "the daily check");
      assert.deepEqual(button(host), [AVAILABLE]);
    }
  } finally {
    await host.park();
  }
});

test("standby: with the check off nothing wakes for it and nothing is checked; on again checks when due; a temporary window never", async () => {
  Object.assign(timing, { startDelay: 10 });
  net.routes.set(LATEST_URL, { body: latest("0.6.2") });
  const { host, stop } = await start();
  try {
    host.now = now;
    await until(() => net.requests.length === 1 && host.keepsRunning.length === 0, "the first check");
    assert.equal(host.triggers.length, 1);
    host.settingsPage("info.updates").emit("toggle-auto", false);
    await host.settle();
    assert.deepEqual(host.triggers, []);
    await host.park();
    await pass(host, 3 * DAY);
    assert.equal(host.parked, true);
    playerStarted(host);
    await until(() => !host.parked, "the wake");
    await wait(60);
    assert.equal(net.requests.length, 1);
    assert.deepEqual([host.keepsRunning, host.triggers], [[], []]);
    host.settingsPage("info.updates").emit("toggle-auto", true);
    await until(() => net.requests.length === 2 && host.keepsRunning.length === 0, "the due check");
    assert.equal(host.triggers.length, 1);
  } finally {
    await stop();
  }
  const guest = await start({ temporary: true });
  try {
    await wait(60);
    assert.equal(net.requests.length, 2);
    assert.deepEqual([guest.host.keepsRunning, guest.host.triggers], [[], []]);
  } finally {
    await guest.stop();
  }
});

test("standby: a stop during the wait or the request loses nothing: checked at the next start, or an hour after the cut request", () =>
  withData(async (data) => {
    Object.assign(timing, { startDelay: 1_000 });
    let run = await start({ dataDirectory: data });
    await until(() => run.host.keepsRunning.length === 1, "the wait");
    await run.stop();
    assert.equal(net.requests.length, 0);
    Object.assign(timing, { startDelay: 10 });
    const never = gate();
    deps.fetch = async (url) => {
      net.requests.push(url);
      await never.promise;
      throw new TypeError("fetch failed");
    };
    run = await start({ dataDirectory: data });
    await until(() => net.requests.length === 1, "the request");
    await run.stop();
    never.open();
    deps.fetch = net.fetch;
    net.routes.set(LATEST_URL, { body: latest("0.6.3") });
    now += timing.retry;
    run = await start({ dataDirectory: data });
    await until(() => button(run.host).length === 1, "the retry's result");
    await run.stop();
  }));

test("#543: a saved installer path outside Downloads, or not named as the known release's file, is forgotten at start", () =>
  withData(async (data) => {
    net.routes.set(LATEST_URL, { body: latest("0.6.3") });
    let run = await start({ dataDirectory: data });
    await manualCheck(run.host);
    await run.stop();
    const file = await settingsFile(data);
    const elsewhere = await mkdtemp(join(tmpdir(), "vestra-info-elsewhere-"));
    try {
      const numbered = join(downloads, "VestraPlayer-windows-x64-setup (2).exe");
      const cases: [string, boolean][] = [
        [join(elsewhere, FILE), false],
        [join(downloads, "other.exe"), false],
        [join(downloads, "..", "x", FILE), false],
        [`${downloads}/../${FILE}`, false],
        [numbered, true],
        [join(downloads, FILE), true],
      ];
      for (const [path, accepted] of cases) {
        await writeFile(path, INSTALLER).catch(() => {});
        await writeFile(file, JSON.stringify({ ...JSON.parse(await readFile(file, "utf8")), installer: path }));
        run = await start({ dataDirectory: data });
        assert.deepEqual(button(run.host), [accepted ? DOWNLOADED : AVAILABLE], path);
        await run.stop();
        assert.equal(JSON.parse(await readFile(file, "utf8")).installer, accepted ? path : "", path);
      }
    } finally {
      await rm(elsewhere, { recursive: true, force: true });
      await rm(join(downloads, "..", FILE), { force: true });
    }
  }));
