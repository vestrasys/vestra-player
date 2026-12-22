import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { TestHost } from "@vestra-player/sdk/testing";
import { timing } from "../store.ts";
import { actions, ALL, banners, BUILTIN, choose, FakeNet, info, INSTALLED, OFFICIAL, openStore, playerStarted, props, publish, rows, showBuiltins, start, tab, THIRD, until, UPDATES, yes } from "./helpers.ts";

const path = (host: Awaited<ReturnType<typeof start>>["host"]) => host.command("open").declaration.path;

test("menu Plugin Store… counts updates from the same source only, announces them once", async () => {
  const net = new FakeNet();
  publish(net, OFFICIAL, [
    { id: "zysilm.youtube", name: "YouTube", versions: [{ version: "0.3.0" }, { version: "0.2.0" }] },
    { id: "vestra.video", name: "Video", versions: [{ version: "9.0.0" }] },
  ]);
  publish(net, THIRD, [{ id: "someone.x", name: "X", versions: [{ version: "5.0.0" }] }]);
  const { host, store, stop } = await start({
    net,
    packages: [
      BUILTIN,
      info("zysilm.youtube", { version: "0.2.0", source: { kind: "repository", url: OFFICIAL } }),
      // Installed from the official repository, but only the third-party one has a newer version.
      info("someone.x", { version: "1.0.0", source: { kind: "repository", url: OFFICIAL } }),
    ],
  });
  try {
    const command = host.command("open");
    assert.deepEqual(command.declaration.path, ["@tools", "Plugin Store…"]);
    assert.deepEqual(command.display.path, ["工具", "插件商城…"]);
    assert.equal(command.display.category, "插件"); // the palette (player 0.7.6): "插件：插件商城…"
    assert.equal(command.declaration.home, undefined);
    assert.equal(command.declaration.order, 822);
    assert.equal(command.declaration.group, "windows");
    store.settings.save({ ...store.settings.value, repos: [THIRD] });
    store.repos.sync([THIRD]);
    await store.refreshAll(true);
    await until(host, () => path(host)?.[1] !== "Plugin Store…", "menu title");
    assert.deepEqual(host.command("open").display.path, ["工具", "插件商城（1 个可更新）…"]);
    assert.equal(host.command("open").display.category, "插件", "the category stays when the title counts updates");
    assert.deepEqual(host.osd, ["插件商城：1 个插件可以更新"]);
    await store.refreshAll(true);
    await host.settle(20);
    assert.equal(host.osd.length, 1, "announced once per run");

    await openStore(host);
    await tab(host, UPDATES);
    assert.deepEqual(rows(host).map((r) => r.name), ["YouTube"]);
    await choose(host, "YouTube");
    host.dialogAnswers.push(yes);
    host.window("store").emit("act", "update");
    await until(host, () => path(host)?.[1] === "Plugin Store…", "count gone after the update");
    await until(host, () => !store.busy);
    // The updated plugin left Updates; its page stays open, and the tab under it is empty.
    assert.equal(props(host)["category"], UPDATES);
    assert.equal(props(host)["empty-text"], "所有插件都是最新的");
    assert.equal(props(host)["detail-open"], true);
    assert.equal(props(host)["d-name"], "YouTube");
    host.window("store").emit("back");
    await host.settle();
    assert.equal(props(host)["detail-open"], false);
  } finally {
    await stop();
  }
});

test("bottom-bar button: store icon at 200, the menu title as tooltip, a click opens the store", async () => {
  const net = new FakeNet();
  publish(net, OFFICIAL, [{ id: "zysilm.youtube", name: "YouTube", versions: [{ version: "0.3.0" }] }]);
  const { host, store, stop } = await start({
    net,
    packages: [BUILTIN, info("zysilm.youtube", { version: "0.2.0", source: { kind: "repository", url: OFFICIAL } })],
  });
  try {
    assert.deepEqual(host.command("open").declaration.button, { icon: "store", order: 200 });
    assert.equal(host.barButtons.length, 1);
    const [button] = host.barButtons;
    assert.equal(button?.command, "open");
    assert.equal(button?.icon, "store");
    assert.equal(button?.image, false);
    assert.equal(button?.order, 200);
    assert.equal(button?.enabled, true, "the command has no disabled or busy state");
    assert.equal(button?.checked, false);
    assert.equal(button?.tooltip, "插件商城", "the menu title without its …");
    assert.equal(button?.notice, null, "no updates known: no dot");

    await button?.click();
    assert.equal(host.window("store").visible, true, "opens like the menu item");

    // The update count re-registers the command; the button follows its title.
    await store.refreshAll(true);
    await until(host, () => path(host)?.[1] !== "Plugin Store…", "menu title");
    assert.equal(host.barButtons.length, 1);
    assert.equal(host.barButtons[0]?.tooltip, "插件商城（1 个可更新）");
    assert.equal(host.barButtons[0]?.notice, "content", "the dot (#543)");
    assert.equal(host.barButtons[0]?.order, 200);
  } finally {
    await stop();
  }
});

/** Two installed plugins with an update each, the repository read. */
async function twoUpdates(options: { dataDirectory?: string } = {}) {
  const net = new FakeNet();
  publish(net, OFFICIAL, [
    { id: "a.alpha", name: "Alpha", versions: [{ version: "2.0.0" }, { version: "1.0.0" }] },
    { id: "b.beta", name: "Beta", versions: [{ version: "2.0.0" }, { version: "1.0.0" }] },
    { id: "c.gamma", name: "Gamma", versions: [{ version: "1.0.0" }] },
  ]);
  const source = { kind: "repository", url: OFFICIAL } as const;
  const run = await start({
    net,
    locale: "en",
    ...options,
    packages: [BUILTIN, info("a.alpha", { version: "1.0.0", source }), info("b.beta", { version: "1.0.0", source, state: "disabled" })],
  });
  return run;
}
const button = (host: TestHost) => host.barButtons.map((b) => [b.tooltip, b.notice]);

test("#543: the button's dot and number go down as updates are installed, and go with the last one", async () => {
  const { host, store, stop } = await twoUpdates();
  try {
    assert.deepEqual(button(host), [["Plugin Store", null]]);
    await store.refreshAll(true);
    await until(host, () => button(host)[0]?.[1] === "content", "the dot");
    assert.deepEqual(button(host), [["Plugin Store (2 updates)", "content"]]);
    assert.equal(host.osd.length, 1, "the one-time message as before");
    await host.barButtons[0]!.click();
    for (const [name, left] of [
      ["Alpha", ["Plugin Store (1 updates)", "content"]],
      ["Beta", ["Plugin Store", null]],
    ] as const) {
      const row = rows(host).find((r) => r.name === name)!;
      host.dialogAnswers.push(yes);
      host.window("store").emit("cardAct", row.key, "update");
      await until(host, () => button(host)[0]?.[0] === left[0], `${name} updated`);
      await until(host, () => !store.busy);
      assert.deepEqual(button(host), [left]);
    }
  } finally {
    await stop();
  }
});

test("#543: with updates the command opens the store on Updates, an open window too; the remembered tab stays", async () => {
  const { host, store, stop } = await twoUpdates();
  try {
    // Without known updates: the tab used last.
    await host.barButtons[0]!.click();
    await until(host, () => button(host)[0]?.[1] === "content", "the dot (the open window refreshed)");
    assert.equal(props(host)["category"], ALL, "a check that finds updates does not move an open window");
    // An open window, on another tab, on a plugin's page, with a search and a category that match no update.
    await tab(host, INSTALLED);
    await choose(host, "Alpha");
    host.window("store").emit("search", "gamma");
    host.window("store").emit("setGoal", 1);
    await host.settle();
    const shows = host.calls.filter((call) => call.method === "ui.show").length;
    await host.barButtons[0]!.click();
    assert.equal(host.window("store").visible, true);
    assert.ok(host.calls.filter((call) => call.method === "ui.show").length > shows, "shown again: to the front");
    assert.equal(props(host)["category"], UPDATES);
    assert.equal(props(host)["detail-open"], false);
    assert.deepEqual(rows(host).map((r) => r.name), ["Alpha", "Beta"]);
    assert.equal(store.settings.value.tab, "installed", "the remembered tab is the user's");
    // Closed: the next plain open (a dropped .vxp, say) is on the user's tab; the command goes to Updates again.
    host.window("store").userClose();
    await host.settle();
    await store.open(false);
    await host.settle();
    assert.equal(props(host)["category"], INSTALLED);
    await host.command("open").run();
    await host.settle();
    assert.equal(props(host)["category"], UPDATES, "the menu item is the same command");
    // A tab picked there is remembered as ever.
    await tab(host, ALL);
    host.window("store").userClose();
    await host.settle();
    assert.equal(store.settings.value.tab, "all");
  } finally {
    await stop();
  }
});

test("#543: after a restart the dot is there from the cached index, before any check", async () => {
  const data = mkdtempSync(join(tmpdir(), "vestra-store-notice-"));
  try {
    const first = await twoUpdates({ dataDirectory: data });
    await first.store.refreshAll(true);
    await until(first.host, () => button(first.host)[0]?.[1] === "content", "the dot");
    await first.stop();
    const second = await twoUpdates({ dataDirectory: data });
    try {
      assert.equal(second.net.count(OFFICIAL), 0);
      assert.deepEqual(button(second.host), [["Plugin Store (2 updates)", "content"]]);
      assert.deepEqual(second.host.osd, [], "no message at a start");
      await second.host.barButtons[0]!.click();
      assert.equal(props(second.host)["category"], UPDATES, "the first click after a wake too");
    } finally {
      await second.stop();
    }
  } finally {
    rmSync(data, { recursive: true, force: true });
  }
});

const HOUR = 3_600_000;
const DAY = 24 * HOUR;
/** A store with one update to find; `pass` moves its clock and the player's, `idle` waits until nothing holds it. */
async function automatic(options: { dataDirectory?: string; temporary?: boolean; packages?: TestHost["packages"] } = {}) {
  const net = new FakeNet();
  publish(net, OFFICIAL, [{ id: "a.alpha", name: "Alpha", versions: [{ version: "2.0.0" }] }]);
  const clock = { now: Date.now() };
  const host = new TestHost();
  host.now = clock.now;
  if (options.temporary) host.app = { ...host.app, temporary: true };
  const run = await start({
    net,
    host,
    locale: "en",
    now: () => clock.now,
    packages: options.packages ?? [BUILTIN, info("a.alpha", { version: "1.0.0", source: { kind: "repository", url: OFFICIAL } })],
    ...(options.dataDirectory ? { dataDirectory: options.dataDirectory } : {}),
  });
  return {
    ...run,
    clock,
    pass: async (ms: number) => {
      clock.now += ms;
      await host.advance(ms);
    },
    checked: (count: number) => until(host, () => net.count(OFFICIAL) === count && host.keepsRunning.length === 0, `check ${count}`),
  };
}
/** Real delays short for one test. */
async function withDelay(startDelay: number, body: () => Promise<void>) {
  const defaults = { ...timing };
  Object.assign(timing, { startDelay });
  try {
    await body();
  } finally {
    Object.assign(timing, defaults);
  }
}

test("automatic check: a start that wakes the store only by app.started checks when due, held until the dot is registered", () =>
  withDelay(100, async () => {
    const { host, net, checked, stop } = await automatic();
    try {
      await host.settle(150);
      assert.equal(net.count(OFFICIAL), 0, "activation checks nothing by itself");
      assert.deepEqual(host.keepsRunning, [], "asking to be woken keeps nothing running");
      await host.park();
      net.routes.set(OFFICIAL, { ...(net.routes.get(OFFICIAL) as object), delay: 150 });
      playerStarted(host);
      await until(host, () => host.keepsRunning.length === 1, "the hold");
      assert.equal(net.count(OFFICIAL), 0, "a moment after the start, not at once");
      playerStarted(host); // twice: joined
      await until(host, () => net.count(OFFICIAL) === 1, "the request");
      assert.equal(host.keepsRunning.length, 1, "held while the request runs");
      await checked(1);
      assert.deepEqual(button(host), [["Plugin Store (1 updates)", "content"]], "registered when the hold ends");
      // Not due: the next start checks nothing and holds nothing; the dot is there from the saved index.
      await host.park();
      playerStarted(host);
      await until(host, () => !host.parked, "the wake");
      assert.deepEqual(host.keepsRunning, []);
      await host.settle(200);
      assert.equal(net.count(OFFICIAL), 1);
      assert.deepEqual(button(host), [["Plugin Store (1 updates)", "content"]]);
    } finally {
      await stop();
    }
  }));

test("automatic check: in a player left running the clock wakes the store: a day later, an hour after it reached nothing", () =>
  withDelay(10, async () => {
    const { host, net, store, pass, checked, stop } = await automatic();
    try {
      net.offline = true;
      playerStarted(host);
      await checked(1);
      assert.equal(store.settings.value.lastFailed, true);
      await host.park();
      await pass(HOUR - 1000);
      assert.equal(host.parked, true, "not before the hour");
      net.offline = false;
      await pass(1000);
      await checked(2);
      assert.equal(button(host)[0]![1], "content");
      for (const count of [3, 4]) {
        await host.park();
        await pass(DAY - 1000);
        assert.equal(host.parked, true, "not before the day");
        await pass(1000);
        await checked(count);
      }
    } finally {
      await stop();
    }
  }));

test("automatic check: off means no network and no wake; on again checks when due; never in a temporary window (player 0.10.3)", () =>
  withDelay(10, async () => {
    const { host, net, pass, checked, stop } = await automatic();
    try {
      playerStarted(host);
      await checked(1);
      host.settingsPage("store.repos").emit("toggleAuto", false);
      await host.settle();
      assert.deepEqual(host.triggers, []);
      await host.park();
      await pass(3 * DAY);
      assert.equal(host.parked, true);
      playerStarted(host);
      await host.settle(80);
      assert.equal(host.parked, false);
      assert.equal(net.count(OFFICIAL), 1);
      assert.deepEqual([host.keepsRunning, host.triggers], [[], []]);
      host.settingsPage("store.repos").emit("toggleAuto", true);
      await checked(2);
      assert.equal(host.triggers.length, 1);
    } finally {
      await stop();
    }
    const guest = await automatic({ temporary: true });
    try {
      playerStarted(guest.host);
      await guest.host.settle(80);
      assert.equal(guest.net.count(OFFICIAL), 0, "no automatic check");
      assert.deepEqual([guest.host.keepsRunning, guest.host.triggers], [[], []]);
    } finally {
      await guest.stop();
    }
  }));

test("#543: plugins updated by other means: the dot goes, in standby and at the next start, without a check", () =>
  withDelay(10, async () => {
    const data = mkdtempSync(join(tmpdir(), "vestra-store-standby-"));
    const updated = [BUILTIN, info("a.alpha", { version: "2.0.0", source: { kind: "repository", url: OFFICIAL } })];
    try {
      const run = await automatic({ dataDirectory: data });
      try {
        playerStarted(run.host);
        await run.checked(1);
        assert.equal(button(run.host)[0]![1], "content");
        await run.host.park();
        // The player reports the change (a wake event): the store starts and counts again.
        run.host.packages = updated;
        run.host.emit("packages.changed", updated);
        await until(run.host, () => !run.host.parked && button(run.host)[0]?.[1] === null, "the dot's end");
        assert.deepEqual(button(run.host), [["Plugin Store", null]]);
      } finally {
        await run.stop();
      }
      // Changed while the player was off: right as soon as the store is woken by the start.
      const next = await automatic({ dataDirectory: data, packages: updated });
      try {
        assert.deepEqual(button(next.host), [["Plugin Store", null]]);
        playerStarted(next.host);
        await next.host.settle(60);
        assert.equal(next.net.count(OFFICIAL), 0, "not due");
      } finally {
        await next.stop();
      }
    } finally {
      rmSync(data, { recursive: true, force: true });
    }
  }));

test("list: filters, search, tags, sort; incompatible and fully revoked plugins", async () => {
  const net = new FakeNet();
  publish(
    net,
    OFFICIAL,
    [
      { id: "a.alpha", name: "Alpha", author: "Ann", tags: ["网络视频"], versions: [{ version: "1.0.0", published: "2026-01-01T00:00:00Z" }] },
      { id: "b.beta", name: "Beta", tags: ["字幕"], versions: [{ version: "1.0.0", published: "2026-09-01T00:00:00Z" }] },
      { id: "c.gamma", name: "Gamma", versions: [{ version: "2.0.0", minPlayerVersion: "9.0.0" }] },
      { id: "d.delta", name: "Delta", versions: [{ version: "1.0.0" }] },
    ],
    { revoked: [{ id: "d.delta", versions: "*", reason: "停止维护" }] },
  );
  const { host, store, stop } = await start({
    net,
    packages: [BUILTIN, info("b.beta", { version: "1.0.0", source: { kind: "repository", url: OFFICIAL } })],
  });
  try {
    await openStore(host);
    await showBuiltins(host);
    await until(host, () => store.items.length === 5);
    const window = host.window("store");
    // All (the first tab): every plugin, each with its state.
    assert.equal(props(host)["category"], ALL);
    assert.deepEqual(rows(host).map((r) => [r.name, r.state]), [
      ["Alpha", ""],
      ["Beta", "✓ 已安装"],
      ["Delta", "已撤回"],
      ["Gamma", "不兼容"],
      ["vestra.video", "随播放器提供"],
    ]);
    // The first entry is "Category: All", translated by the plugin.
    assert.equal((props(host)["goal-model"] as string[])[0], "分类：全部");
    assert.equal(props(host)["all-count"], 5);
    assert.equal(props(host)["installed-count"], 2);
    // Installed: built-ins first, then third-party.
    await tab(host, INSTALLED);
    assert.deepEqual(rows(host).map((r) => [r.name, r.state]), [
      ["vestra.video", "随播放器提供"],
      ["Beta", "✓ 已安装"],
    ]);
    await tab(host, ALL);
    // Tags no category knows: Other; a search still finds them by tag.
    window.emit("setGoal", 8);
    await host.settle();
    assert.deepEqual(rows(host).map((r) => r.name), ["Alpha", "Beta", "Delta", "Gamma", "vestra.video"]);
    window.emit("setGoal", 1);
    await host.settle();
    assert.deepEqual(rows(host).map((r) => r.name), []);
    assert.equal(props(host)["can-clear"], true);
    window.emit("clearSearch");
    await host.settle();
    assert.equal(props(host)["goal-index"], 0);
    window.emit("search", "网络视频");
    await host.settle();
    assert.deepEqual(rows(host).map((r) => r.name), ["Alpha"]);
    window.emit("search", "ANN");
    await host.settle();
    assert.deepEqual(rows(host).map((r) => r.name), ["Alpha"]);
    window.emit("search", "zzz");
    await host.settle();
    assert.equal(props(host)["empty-text"], "没有符合条件的插件");
    window.emit("search", "");
    window.emit("setSort", 1);
    await host.settle();
    assert.deepEqual(rows(host).map((r) => r.name), ["Delta", "Gamma", "Beta", "Alpha", "vestra.video"]);

    const gamma = await choose(host, "Gamma");
    assert.equal(gamma.state, "不兼容");
    assert.deepEqual(actions(host), []);
    assert.ok(banners(host).includes("需要 Vestra Player ≥ 9.0.0（当前 0.2.0）"));
    const delta = await choose(host, "Delta");
    assert.equal(delta.state, "已撤回");
    assert.ok(banners(host).includes("此插件已被撤回：停止维护"));
    await choose(host, "vestra.video");
    assert.ok(banners(host).some((b) => b.startsWith("内置插件随播放器更新")));
    assert.deepEqual(actions(host).map((a) => a.id), ["reload"]);
  } finally {
    await stop();
  }
});

test("README (About) and changelog (Details) tabs; missing ones say so; 显示图片 for a third-party README", async () => {
  const net = new FakeNet();
  publish(net, OFFICIAL, [
    { id: "a.alpha", name: "Alpha", readme: "# Alpha\n\n![x](https://img.test/a.png)", changelog: "## 1.0.0\n\n- first" },
    { id: "b.beta", name: "Beta", readme: null, versions: [{ version: "1.0.0" }] },
  ].map((p) => ({ versions: [{ version: "1.0.0" }], ...p })));
  publish(net, THIRD, [{ id: "c.gamma", name: "Gamma", readme: "![a](https://img.test/a.png) ![b](https://img.test/b.png)", versions: [{ version: "1.0.0" }] }]);
  const { host, store, stop } = await start({ net });
  try {
    host.remoteImages.set("https://img.test/a.png", null);
    host.remoteImages.set("https://img.test/b.png", null);
    store.settings.save({ ...store.settings.value, repos: [THIRD] });
    store.repos.sync([THIRD]);
    await openStore(host);
    await until(host, () => store.items.length === 4);
    await choose(host, "Alpha");
    await until(host, () => host.markdown(props(host)["doc"]) !== null, "readme");
    assert.match(host.markdown(props(host)["doc"])!.text, /^# Alpha/);
    assert.ok(!banners(host).some((b) => b.startsWith("已阻止")), "official READMEs load remote images");
    // Details ▸ Changelog (the first of its two tabs).
    host.window("store").emit("setTab", 1);
    await until(host, () => host.markdown(props(host)["doc"])?.text.startsWith("## 1.0.0") === true, "changelog");
    // A card opens on About.
    await choose(host, "Beta");
    assert.equal(props(host)["tab"], 0);
    await until(host, () => props(host)["doc-note"] === "作者没有提供说明");
    host.window("store").emit("setTab", 1);
    await until(host, () => props(host)["doc-note"] === "作者没有提供更新日志");
    host.window("store").emit("setSubTab", 1);
    await host.settle();
    assert.equal(props(host)["sub-tab"], 1);
    host.window("store").emit("setTab", 0);
    await until(host, () => props(host)["doc-note"] === "作者没有提供说明");

    await choose(host, "Gamma");
    await until(host, () => banners(host).includes("已阻止 2 张远程图片（非官方来源）"));
    host.window("store").emit("bannerAct", "showImages");
    // The banner goes as soon as the reload starts, before the README is back: wait for both.
    const images = "![a](https://img.test/a.png) ![b](https://img.test/b.png)";
    await until(
      host,
      () => !banners(host).some((b) => b.startsWith("已阻止")) && host.markdown(props(host)["doc"])?.text === images,
      "images allowed",
    );

    // A README that fails to load offers 重试.
    const readme = "https://plugins.test/assets/b.beta/README.md";
    net.route(readme, { status: 500 });
    store.repos.official.index!.plugins[1]!.readmeUrl = readme;
    await choose(host, "Beta");
    await until(host, () => banners(host).includes("无法加载说明：HTTP 500"), "failure banner");
    net.route(readme, { body: "# Beta" });
    host.window("store").emit("bannerAct", "reloadDoc");
    await until(host, () => host.markdown(props(host)["doc"])?.text === "# Beta", "reloaded");
  } finally {
    await stop();
  }
});

test("仓库… opens the settings page; the window keeps the selection when closed and reopened", async () => {
  const net = new FakeNet();
  publish(net, OFFICIAL, [{ id: "a.alpha", name: "Alpha", versions: [{ version: "1.0.0" }] }]);
  const { host, store, stop } = await start({ net });
  try {
    await openStore(host);
    await until(host, () => store.items.length === 2);
    await choose(host, "Alpha");
    // ⚙ ▸ Repositories… and ⚙ ▸ Store Settings… both open the store's page in Options.
    host.window("store").emit("repos");
    host.window("store").emit("settings");
    await host.settle();
    assert.deepEqual(host.settings.shows, ["store.repos", "store.repos"]);
    host.window("store").userClose();
    await host.settle();
    await host.command("open").run();
    assert.equal(store.selected, `${OFFICIAL}\na.alpha`);
    assert.equal(props(host)["d-name"], "Alpha");
  } finally {
    await stop();
  }
});

test("review 4: third-party README and icon on another host are not fetched until asked", async () => {
  const net = new FakeNet();
  publish(net, OFFICIAL, []);
  publish(net, THIRD, [
    { id: "c.same", name: "Same", iconUrl: "https://third.example/icons/same.png", versions: [{ version: "1.0.0" }] },
    { id: "c.far", name: "Far", iconUrl: "https://tracker.test/i.png", versions: [{ version: "1.0.0" }] },
  ]);
  // Point Far's README at another host.
  const index = JSON.parse(String((net.routes.get(THIRD) as { body: Buffer }).body));
  index.plugins[1].readmeUrl = "https://tracker.test/readme.md";
  net.route(THIRD, { body: JSON.stringify(index) });
  net.route("https://tracker.test/readme.md", { body: "# Far" });
  const { host, store, stop } = await start({ net });
  try {
    store.settings.save({ ...store.settings.value, repos: [THIRD] });
    store.repos.sync([THIRD]);
    await openStore(host);
    await until(host, () => store.items.length === 3);
    await choose(host, "Same");
    await until(host, () => net.count("https://third.example/icons/same.png") === 1, "same-host icon fetched");
    await choose(host, "Far");
    await until(host, () => banners(host).includes("说明位于其它网站（tracker.test），没有自动加载"));
    assert.equal(net.count("https://tracker.test/readme.md"), 0);
    assert.equal(net.count("https://tracker.test/i.png"), 0);
    host.window("store").emit("bannerAct", "showImages");
    await until(host, () => host.markdown(props(host)["doc"])?.text === "# Far", "loaded after asking");
    assert.equal(net.count("https://tracker.test/i.png"), 0, "the icon never");
  } finally {
    await stop();
  }
});

test("palette: every command has a category in every language, the player's word for plugins (player 0.7.6)", async () => {
  const expected = { en: "Plugins", "zh-Hans": "插件", ja: "プラグイン", ko: "플러그인", de: "Plugins", fr: "Plugins", es: "Complementos" } as const;
  for (const [locale, category] of Object.entries(expected) as [keyof typeof expected, string][]) {
    const { host, stop } = await start({ locale });
    try {
      assert.deepEqual([...host.commands.keys()], ["open"]);
      for (const [id, { display }] of host.commands) {
        assert.ok(typeof display.category === "string" && display.category.trim() !== "", `${locale}: ${id} has no category`);
        assert.equal(display.category, category, `${locale}: ${id}`);
      }
    } finally {
      await stop();
    }
  }
});
