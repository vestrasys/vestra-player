import { readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type {
  ImageRef,
  TextValue,
  JsonStore,
  MarkdownRef,
  Plugin,
  PluginInfo,
  PluginWarning,
  Scope,
  Trigger,
  Window,
} from "@vestra-player/sdk";
import {
  buildItems,
  checkVersion,
  isBuiltinRow,
  isDevelopmentRow,
  isInstalledRow,
  isNotInstalledRow,
  isStrandedRow,
  updateCount,
  type Display,
  type Item,
} from "./catalog.ts";
import { clean } from "./index-format.ts";
import { Icons } from "./icons.ts";
import * as installer from "./installer.ts";
import { day, hostOf, reasonOf, sourceName } from "./labels.ts";
import { get, NetError } from "./net.ts";
import { Revocations, revocationKey } from "./revocations.ts";
import { Repos, type Deps } from "./repos.ts";
import { commandLine, GOAL_NAMES, goalsOf, type ListedCommand } from "./open-line.ts";
import { compareVersions, isVersion } from "./semver.ts";
import { SettingsPage } from "./settings-page.ts";
import { bytes, directorySize } from "./sizes.ts";
import { argOf, joined, list, msg, raw, textOf, type Arg, type Label, type Msg } from "./text.ts";

/** Persisted in `<data>/settings.json`. */
export type Settings = {
  /** Third-party repository addresses (normalized). */
  repos: string[];
  autoCheck: boolean;
  /** When the last automatic or manual full check finished. */
  lastCheck: number;
  /** No repository could be read then: the next automatic check comes `timing.retry` after it (absent: it did not fail). */
  lastFailed?: boolean;
  /** `revocationKey(...)` → handled: auto-disabled once, or the user accepted the risk. */
  revocations: Record<string, "disabled" | "accepted">;
  /** The window leaves built-in plugins out of its lists; on unless turned off (absent from files before store 0.2.8). */
  hideBuiltins?: boolean;
  /** The last tab picked (`TAB_NAMES`; absent before store 0.2.11). Read with `tabOf`, not validated: a bad value is All. */
  tab?: string;
};

const DEFAULTS: Settings = { repos: [], autoCheck: true, lastCheck: 0, revocations: {}, hideBuiltins: true };

const validSettings = (value: unknown): value is Settings => {
  const v = value as Settings;
  return (
    typeof v === "object" &&
    v !== null &&
    Array.isArray(v.repos) &&
    v.repos.every((r) => typeof r === "string") &&
    typeof v.autoCheck === "boolean" &&
    typeof v.lastCheck === "number" &&
    (v.lastFailed === undefined || typeof v.lastFailed === "boolean") &&
    typeof v.revocations === "object" &&
    v.revocations !== null &&
    (v.hideBuiltins === undefined || typeof v.hideBuiltins === "boolean")
  );
};

/** Delays of the automatic check (design §3.6, decision 2.2-6); tests shorten them. */
export const timing = {
  /** After the player's start-up settled (`app.started`): its first seconds are its own. */
  startDelay: 5_000,
  /** Every 24 hours, across player runs. */
  interval: 24 * 60 * 60 * 1000,
  /** After a check that reached no repository, instead. */
  retry: 60 * 60 * 1000,
  /** Opening the window waits this long for a repository's response headers (a blackholed network). */
  openHeaders: 5_000,
};

/**
 * The window's tabs (store 0.2.11, user ruling 2026-11-03): All lists every
 * plugin, installed ones included, with their state on the row, as GNOME
 * Software, KDE Discover, the JetBrains Marketplace and VS Code do. Not
 * installed (store 0.3.1) lists the repositories' plugins that nothing
 * installed, built in or loaded for development has the id of (Steam's and
 * Synaptic's "Not installed").
 */
export const ALL = 0;
export const NOT_INSTALLED = 1;
export const INSTALLED = 2;
export const UPDATES = 3;
/** The tabs as kept in settings.json, by index (by name: a tab added in between keeps the remembered one). */
export const TAB_NAMES = ["all", "notInstalled", "installed", "updates"] as const;

/** A remembered tab: none (the first open), "available" (the tab All replaced in 0.2.11) or anything unknown is All. */
export const tabOf = (name: unknown): number => {
  const index = TAB_NAMES.indexOf(name as (typeof TAB_NAMES)[number]);
  return index < 0 ? ALL : index;
};

/**
 * An installed row from the install library (not a development load): All
 * folds a repository's entries of its id into it. A development load
 * (`--plugin`) folds nothing, so its id stays installable from a repository.
 */
const fromLibrary = (item: Item) => isInstalledRow(item) && !isDevelopmentRow(item);

export const MENU_ORDER = 822;
/**
 * The bottom bar's button (player 0.5.10): position only, low further left and
 * hidden first. The workshop's AI is 100, so the right end reads
 * [AI][Store][sidebar toggle].
 */
export const BUTTON_ORDER = 200;
const README_LIMIT = 256 * 1024;
const REMOTE_IMAGE = /!\[[^\]]*\]\(\s*<?(https?:\/\/[^)\s>]+)/g;
/**
 * Decoded sizes, twice the drawn size: the cards' 40px icons and the detail
 * page's 56px icon. An 80px icon is 25 KB decoded, so even a thousand cards
 * stay under the player's 32 MB per view (`IMAGE_LIMITS.viewBytes`).
 */
const CARD_ICON = 80;
const DETAIL_ICON = 112;
/** The detail page's tabs (Store v3): About (the README), Details (facts, changelog and versions). */
export const ABOUT = 0;
export const DETAILS = 1;
/** A reload that never reports back (the player starts it within 20 s). */
const RELOAD_WAIT = 30_000;

/** A confirmation: `message` and `detail` share one list of arguments (`detail` numbers its placeholders after the message's). */
export interface Question {
  message: Msg;
  detail?: Msg;
  confirm: Label;
  cancel?: Label;
  destructive?: boolean;
  checkbox?: Label;
}

type Banner = { text: Msg | null; tone: number; action: string; actionText: Msg | null };

/** A button or a `⋯` menu entry; `id` is what `#act` does. */
type Action = { id: string; text: Msg; enabled: boolean };

type Fact = { label: Msg; text: Msg; url: string | null; action?: "openData" };

/** A reload the player accepted; `seen` once the plugin was stopped (the next state is the new run). */
type Reloading = { key: string; id: string; name: string; seen: boolean; timer: ReturnType<typeof setTimeout> };

type Doc = {
  key: string;
  ref: MarkdownRef | null;
  note: Msg | null;
  blocked: number;
  failed: boolean;
  scope: Scope | null;
  /** The document is on another host than a third-party index: not fetched until asked. */
  offHost?: string;
  /** Offline: the installed package's own copy is shown. */
  own?: boolean;
};

/**
 * The store: repositories and the install library combined into rows, the
 * tool window, the menu entry with the update count, the automatic check,
 * dropped packages and the settings page. Installing is in installer.ts,
 * revocations in revocations.ts.
 */
export class Store {
  readonly plugin: Plugin;
  readonly deps: Deps;
  readonly repos: Repos;
  readonly settings: JsonStore<Settings>;
  readonly storeWindow: Window;
  readonly icons: Icons;
  readonly revocations: Revocations;
  readonly version: string;
  page!: SettingsPage;
  packages: PluginInfo[] = [];
  items: Item[] = [];

  // Window state
  category = ALL;
  search = "";
  /** The Category drop-down: 0 all, else `GOAL_NAMES[goal - 1]`. */
  goal = 0;
  sort = 0;
  /** The plugin whose detail page is open (Store v3: a click on a card opens it); `null`: the grid. */
  selected: string | null = null;
  /** The detail page's tab (ABOUT, DETAILS) and, under Details, Changelog (0) or Versions (1). */
  tab = ABOUT;
  subTab = 0;
  linkOpen = false;
  linkText = "";
  #message: { text: Msg; warn: boolean } | null = null;
  #operation: { text: Msg; cancel: (() => void) | null } | null = null;
  #doc: Doc = { key: "", ref: null, note: null, blocked: 0, failed: false, scope: null };
  #docAbort: AbortController | null = null;
  readonly #texts = new Map<string, string>();
  readonly #remoteShown = new Set<string>();
  readonly #images = new Map<string, ImageRef>();
  readonly #displays = new Map<string, Display>();
  readonly #logo: string;
  /** Data directory → bytes ("pending" while measured, `null` unknown); measured again when the window opens. */
  readonly #sizes = new Map<string, number | null | "pending">();
  /** Repository icons for the rows (`ui.remoteImage`): address → reference, `null` failed. */
  readonly #logos = new Map<string, ImageRef | null | "pending">();
  /** The row whose enable, disable or reload is running. */
  #working: string | null = null;
  /** The plugin a repository install or update is downloading or installing (its card shows the progress). */
  installing: { key: string; id: string; percent: number | null } | null = null;
  /** A reload the player accepted: done once the plugin left `starting` (`packages.onChange`). */
  #reloading: Reloading | null = null;
  // Menu
  #menuScope: Scope | null = null;
  #menuCount = -1;
  #menuChain: Promise<void> = Promise.resolve();
  #announced = false;
  /** The next automatic check's due time, kept and watched by the player, also in standby. */
  readonly #clock: Trigger;
  /** The automatic check that waits or runs. */
  #checking: Promise<void> | null = null;
  /** Ends the wait before it at once (the plugin stops). */
  #endWait: () => void = () => {};
  /** The command opened the window on Updates: the tab the user picked last comes back when it closes. */
  #ledToUpdates = false;
  #disposed = false;
  /** Bumped when the search box is to be emptied (`clear-search`): the box's text is the window's own. */
  #clearSearch = 0;
  /** A plugin `select`ed before it was in the plugin list (just installed from a file or link). */
  #pending: string | null = null;
  /** The palette's table (`commands.list`) for the cards' fallback "how to open" line; its revision. */
  #commands: readonly ListedCommand[] = [];
  #commandsRevision = -1;
  /** `commands.list` refused (not a built-in plugin, as in tests): not asked again. */
  #noCommands = false;

  /** In the synchronous part of `activate`: a trigger and a wake event's listener are declared there. */
  constructor(plugin: Plugin, deps: Omit<Deps, "userAgent">) {
    this.plugin = plugin;
    this.#clock = plugin.trigger("update-check").enter(() => this.startCheck());
    plugin.player.on("app.started", () => this.startCheck());
    this.version = ownVersion();
    this.deps = { ...deps, userAgent: `VestraPlayer/${plugin.app.version} vestra.store/${this.version}` };
    this.settings = plugin.storage.json("settings", { defaults: DEFAULTS, validate: validSettings });
    this.repos = new Repos(this.deps, plugin.dataDirectory);
    this.repos.sync(this.settings.value.repos);
    this.category = tabOf(this.settings.value.tab);
    this.icons = new Icons(plugin.dataDirectory, deps.fetch, () => this.changed());
    this.revocations = new Revocations(this);
    this.#logo = fileURLToPath(new URL("./assets/icon.png", import.meta.url));
    // Downloads left over from a crash.
    rmSync(join(plugin.dataDirectory, "downloads"), { recursive: true, force: true });

    const storeWindow = (this.storeWindow = plugin.windows.create("ui/store.slint"));
    // The grid (Store v3): the tab, the search, the category and the sort pick and order the cards.
    storeWindow.on("search", (text: string) => {
      this.search = text;
      this.changed();
    });
    storeWindow.on("setCategory", (index: number) => {
      this.#setCategory(Math.max(ALL, Math.min(TAB_NAMES.length - 1, Math.trunc(Number(index) || 0))));
      this.changed();
    });
    storeWindow.on("setGoal", (index: number) => {
      this.goal = Math.max(0, Math.min(GOAL_NAMES.length, Math.trunc(Number(index) || 0)));
      this.changed();
    });
    storeWindow.on("setSort", (index: number) => {
      this.sort = index === 1 ? 1 : 0;
      this.changed();
    });
    // The filter row's "Show built-in plugins (n)" (and the empty grid's Show Built-in Plugins): the new state of
    // "hide" (not a flip), kept in settings.json.
    storeWindow.on("setHideBuiltins", (on: boolean) => {
      this.#setHideBuiltins(on === true);
      this.changed();
    });
    // The empty grid's Clear Search: the search and the category.
    storeWindow.on("clearSearch", () => {
      this.search = "";
      this.goal = 0;
      this.#clearSearch++;
      this.changed();
    });
    // A click on a card opens its detail page; "← All Plugins", Esc or the mouse's back button closes it.
    storeWindow.on("openCard", (key: string) => this.#open(key));
    storeWindow.on("back", () => {
      this.selected = null;
      this.#pending = null;
      this.changed();
    });
    storeWindow.on("setTab", (index: number) => {
      this.tab = index === DETAILS ? DETAILS : ABOUT;
      void this.#loadDoc();
    });
    storeWindow.on("setSubTab", (index: number) => {
      this.subTab = index === 1 ? 1 : 0;
      void this.#loadDoc();
    });
    storeWindow.on("act", (action: string) => {
      const item = this.selectedItem();
      if (item) return this.#act(item, action);
    });
    // A card's button (Install, Update) acts in place: the grid stays.
    storeWindow.on("cardAct", (key: string, action: string) => {
      const item = this.items.find((each) => each.key === key);
      if (item) return this.#act(item, action);
    });
    storeWindow.on("bannerAct", (action: string) => this.#bannerAct(action));
    storeWindow.on("installVersion", (version: string) => {
      const item = this.selectedItem();
      const v = item?.entry?.versions.find((each) => each.version === version);
      if (item && v) return installer.installFromRepository(this, item, v);
    });
    storeWindow.on("openLink", (url: string) => this.#openLink(url));
    storeWindow.on("factLink", (index: number) => {
      const item = this.selectedItem();
      const fact = this.#facts(item)[index];
      if (fact?.action === "openData" && item) return this.#openData(item);
      if (fact?.url) return this.#openLink(fact.url);
    });
    storeWindow.on("fromFile", () => this.#fromFile());
    storeWindow.on("fromLink", () => {
      this.linkOpen = !this.linkOpen;
    });
    storeWindow.on("linkAccepted", async (url: string) => {
      const text = url.trim();
      if (!text) return;
      this.linkOpen = false;
      this.linkText = "";
      await installer.installFromLink(this, text);
    });
    storeWindow.on("linkCancelled", () => {
      this.linkOpen = false;
    });
    storeWindow.on("repos", () => plugin.settings.show(SettingsPage.ID));
    storeWindow.on("settings", () => plugin.settings.show(SettingsPage.ID));
    storeWindow.on("refresh", () => this.refreshAll(true));
    storeWindow.on("cancel", () => this.#operation?.cancel?.());
    storeWindow.onClose(() => {
      this.#docAbort?.abort();
      if (this.#ledToUpdates) {
        this.#ledToUpdates = false;
        this.category = tabOf(this.settings.value.tab);
      }
    });
    storeWindow.bind(() => this.props());

    plugin.packages.onChange((list) => this.#accept(list));
    plugin.drops.provide({
      extensions: ["vxp"],
      drop: async ({ paths }) => {
        await this.open(false);
        for (const path of paths) await installer.installFile(this, path);
      },
    });
    this.page = new SettingsPage(this);
    plugin.onDispose(() => {
      this.#disposed = true;
      this.#endWait();
      this.#docAbort?.abort();
      if (this.#reloading) clearTimeout(this.#reloading.timer);
    });
  }

  /** Activation: the menu from the cached indexes and the install library (no network), the next automatic check. */
  async start() {
    await this.reread();
    await this.updateMenu();
    this.arm();
  }

  /** When the next automatic check is due: a day after the last one, an hour after a failed one. */
  #due() {
    const { lastCheck, lastFailed } = this.settings.value;
    return lastCheck + (lastFailed ? timing.retry : timing.interval);
  }

  /**
   * Whether an automatic check may run and is due. Never in a temporary window ("Play in New Window", player 0.10.3,
   * SDK 1.10.1 `AppInfo.temporary`), which installs nothing; a check the user starts still runs there.
   */
  #isDue() {
    return !this.#disposed && this.settings.value.autoCheck && !this.plugin.app.temporary && this.deps.now() >= this.#due();
  }

  /**
   * The store is in standby most of the time and its own timers end with it,
   * so the player wakes it for the automatic check: at every start
   * (`app.started`; not due, it goes back to standby), and for a player left
   * running at the next due time, by this trigger (the same time again
   * changes nothing). A due time that has passed is left to the trigger that
   * is firing for it, or to the next start.
   */
  arm() {
    if (this.#disposed || this.plugin.app.temporary) return;
    if (!this.settings.value.autoCheck) return void this.#clock.off();
    if (this.#due() > this.deps.now()) this.#clock.firesOn(this.plugin.when.time({ min: this.#due() }));
  }

  /** The player started, or the due time came: check `startDelay` later, if it is due. */
  startCheck(): Promise<void> {
    if (!this.#isDue()) return Promise.resolve();
    return (this.#checking ??= this.#waitAndCheck().finally(() => (this.#checking = null)));
  }

  async #waitAndCheck() {
    // Timers and requests of its own do not keep a plugin running; a listener of an event the player does not wake
    // plugins for does, while it exists. This one's events are rare.
    const hold = this.plugin.player.on("playback.backend", () => {});
    try {
      await new Promise<void>((done) => {
        const timer = setTimeout(done, timing.startDelay);
        this.#endWait = () => {
          clearTimeout(timer);
          done();
        };
      });
      if (this.#isDue()) await this.autoCheck();
      await this.updateMenu(); // the number and the dot are registered: standby records them
    } finally {
      void hold.dispose();
    }
  }

  /**
   * An automatic check writes nothing on the settings page: its repository
   * notes stay as they are (`automatic`) and catch up at the next pass
   * something else causes (ruling 2026-11-22: a write nobody asked for could
   * meet the plugin's stop and be dropped). The store's own window, the data
   * and the menus follow the check as before.
   */
  automatic = false;

  async autoCheck() {
    if (!this.settings.value.autoCheck || this.#disposed) return;
    this.automatic = true;
    try {
      await this.refreshAll(true);
    } finally {
      this.automatic = false;
    }
  }

  /** Refresh every repository (or only stale ones), then recompute everything. */
  async refreshAll(force: boolean, headerTimeoutMs?: number) {
    this.#message = null;
    const done = this.repos.refreshAll(force, headerTimeoutMs);
    this.changed();
    await done;
    if (this.#disposed) return;
    if (force) {
      const lastFailed = this.repos.list.every((repo) => repo.failed);
      this.settings.save({ ...this.settings.value, lastCheck: this.deps.now(), lastFailed });
      this.arm();
    }
    this.rebuild(true);
  }

  /** The menu item and the bottom-bar button: on Updates while there are any (what the button's dot is about). */
  async openFromCommand() {
    if (updateCount(this.items) > 0) this.#showUpdates();
    await this.open();
  }

  /**
   * The grid's Updates tab with nothing filtered out: a page, a search or a
   * category would hide what the count promised. The remembered tab stays.
   */
  #showUpdates() {
    if (this.category !== UPDATES) this.#ledToUpdates = true;
    this.category = UPDATES;
    this.selected = null;
    this.#pending = null;
    this.goal = 0;
    if (this.search) {
      this.search = "";
      this.#clearSearch++;
    }
  }

  /** Show the window, refresh stale repositories. */
  async open(refresh = true) {
    this.#sizes.clear();
    await this.storeWindow.show();
    // A short wait for the headers: offline, the Installed tab never waits for the network anyway.
    if (refresh && this.repos.list.some((repo) => this.repos.stale(repo))) void this.refreshAll(false, timing.openHeaders);
    void this.#readCommands();
    this.changed();
  }

  /**
   * Open this plugin's detail page (after an install from a file or a link,
   * from the revocation notice). A repository entry an installed plugin
   * stands for shows that plugin; one not in the store's list yet (just
   * installed) opens once it is.
   */
  select(key: string) {
    const found = this.items.find((each) => each.key === key);
    const item = found ? this.#primary(found) : undefined;
    this.#pending = item ? null : key;
    this.selected = item ? item.key : key;
    void this.#loadDoc();
    this.changed();
  }

  /** A card was clicked: its detail page, on About. */
  #open(key: string) {
    const found = this.items.find((each) => each.key === key);
    if (!found) return;
    this.#pending = null;
    this.selected = this.#primary(found).key;
    this.tab = ABOUT;
    void this.#loadDoc();
    this.changed();
  }

  /** Switch tabs and remember the tab in settings.json: the next open, also after a restart, starts there. */
  #setCategory(index: number) {
    this.category = index;
    this.#ledToUpdates = false;
    const name = TAB_NAMES[index];
    if (name !== undefined && this.settings.value.tab !== name) this.settings.save({ ...this.settings.value, tab: name });
  }

  /** "Hide built-in plugins" is on (the filter row's "Show built-in plugins (n)" unticked): the default, also for settings saved before the option. */
  get hideBuiltins(): boolean {
    return this.settings.value.hideBuiltins !== false;
  }

  #setHideBuiltins(on: boolean) {
    if (on === this.hideBuiltins) return;
    this.settings.save({ ...this.settings.value, hideBuiltins: on });
  }

  /** Recompute rows after the repositories or the install library changed. */
  rebuild(afterRefresh = false) {
    const before = this.selectedItem();
    this.items = buildItems(
      this.repos.list,
      this.packages,
      this.plugin.app.version,
      (info) => this.#display(info),
      this.plugin.i18n.locale,
    );
    if (this.selected !== null) {
      const now = this.selectedItem();
      if (now) {
        // A row that became another source's entry (its plugin installed from elsewhere) gives way to the installed row;
        // a plugin opened before it reached the list (installed from a file or a link) is shown once it has.
        this.selected = this.#primary(now).key;
        this.#pending = null;
      } else if (this.#pending === null) {
        // The plugin left the list (a sideloaded one uninstalled, a repository that dropped it): another row of the
        // same id stands for it (its repository's entry), else the page closes and the grid shows.
        const same = before ? this.items.find((each) => each.id === before.id) : undefined;
        this.selected = same ? this.#primary(same).key : null;
      }
    }
    void this.updateMenu(afterRefresh);
    void this.revocations.check();
    void this.#loadDoc();
    this.changed();
  }

  changed() {
    if (!this.#disposed) this.plugin.update();
  }

  #accept(list: PluginInfo[]) {
    this.packages = list;
    this.#reloaded();
    this.rebuild();
    void this.#readCommands();
  }

  /**
   * The palette's table for the cards' fallback line (open-line.ts): read when
   * the window opens and when the plugins change; `commands.list` is for
   * built-in plugins only, and a refusal is not asked again.
   */
  async #readCommands() {
    if (this.#noCommands || this.#disposed) return;
    try {
      const { revision, commands } = await this.plugin.commands.list();
      if (revision === this.#commandsRevision) return;
      this.#commandsRevision = revision;
      this.#commands = commands.map(({ id, path, label }) => ({ id, path, label }));
      this.changed();
    } catch (error) {
      if ((error as { code?: string }).code === "builtin-only") this.#noCommands = true;
      else this.deps.log(`commands.list: ${(error as Error).message}`);
    }
  }

  /**
   * Read the plugin list again: after a refusal (`missing`, an uninstall the
   * player refused) nothing changed for `packages.onChange` to report, but
   * the list the store showed was out of date.
   */
  async reread() {
    try {
      this.#accept(await this.plugin.packages.list());
    } catch (error) {
      this.deps.log(`packages.list: ${(error as Error).message}`);
    }
  }

  /**
   * Tools ▸ "Plugin Store…", with the number of updates in the title (design
   * §1.2), which is the button's tooltip too, and a dot on the button while
   * there are any (#543). A title cannot change in place, so another number
   * is another registration, with its notice from the start.
   */
  updateMenu(afterRefresh = false): Promise<void> {
    this.#menuChain = this.#menuChain.then(async () => {
      if (this.#disposed) return;
      const count = updateCount(this.items);
      if (count === this.#menuCount) return;
      const before = this.#menuCount;
      this.#menuCount = count;
      await this.#menuScope?.dispose();
      const scope = (this.#menuScope = this.plugin.scope());
      const command = scope.commands.add({
        id: "open",
        // Command palette category (player 0.7.6): "Plugins: Plugin Store…", next to Vestra
        // Player AI…. A text value, so `i18n extract` finds it; the player's word for plugins.
        category: this.plugin.i18n.text("Plugins"),
        // Tools ▸ Plugin Store… (user ruling 2026-11-11), after Vestra Player AI… and before Command Palette….
        path: ["@tools", count > 0 ? this.plugin.i18n.text("Plugin Store ({} updates)…", [count]) : "Plugin Store…"],
        order: MENU_ORDER,
        group: "windows",
        button: { icon: "store", order: BUTTON_ORDER, notice: count > 0 ? "content" : null },
        run: () => this.openFromCommand(),
      });
      await command.ready.catch(() => {}); // a refusal is reported by the SDK
      if (afterRefresh && count > 0 && before <= 0 && !this.#announced) {
        this.#announced = true;
        this.osd(msg("Plugin Store: plugin updates available ({})", count));
      }
    });
    return this.#menuChain;
  }

  // ------------------------------------------------------------ operations

  /** One download or install at a time. */
  begin(text: Msg, cancel: (() => void) | null = null): boolean {
    if (this.#operation) {
      this.report(msg("Another install is in progress; wait for it to finish"), true);
      return false;
    }
    this.#operation = { text, cancel };
    this.#message = null;
    this.changed();
    return true;
  }

  progress(text: Msg, cancel?: (() => void) | null) {
    if (!this.#operation) return;
    this.#operation = { text, cancel: cancel === undefined ? this.#operation.cancel : cancel };
    this.changed();
  }

  end() {
    this.#operation = null;
    this.changed();
  }

  /** Why the last `ask` showed nothing (`busy`, `unavailable`, `unsupported`…). */
  lastDialogError: string | null = null;

  get busy(): boolean {
    return this.#operation !== null;
  }

  /** A result for the user: the status line and an on-screen message. */
  report(text: Msg, warn = false) {
    this.#message = { text, warn };
    this.osd(text);
    this.changed();
  }

  osd(text: Msg) {
    // Arguments cut so the shown text stays within the OSD's 200 characters.
    void this.plugin.osd.show(text.text, text.args.map((arg) => argOf(this.plugin.i18n, arg, 80))).catch(() => {});
  }

  /** A `Msg` as window text. */
  shown(text: Arg | null): TextValue {
    return textOf(this.plugin.i18n, text);
  }

  /** `dialogs.confirm` with the limits applied; `null` when no dialog could be shown. */
  async ask(question: Question): Promise<{ confirmed: boolean; checked: boolean } | null> {
    this.lastDialogError = null;
    const { message, detail, confirm, cancel, destructive, checkbox } = question;
    const args = [...message.args, ...(detail?.args ?? [])].map((arg) => argOf(this.plugin.i18n, arg, 1200));
    try {
      return await this.plugin.dialogs.confirm({
        message: message.text,
        ...(detail === undefined ? {} : { detail: detail.text }),
        confirm,
        ...(cancel === undefined ? {} : { cancel }),
        ...(destructive === undefined ? {} : { destructive }),
        ...(checkbox === undefined ? {} : { checkbox }),
        ...(args.length ? { args } : {}),
      });
    } catch (error) {
      const code = (error as { code?: string }).code;
      this.lastDialogError = code ?? "failed";
      if (code === "unsupported") this.report(msg("This system does not support confirmation dialogs; cannot continue"), true);
      else if (code === "busy") this.report(msg("Another dialog is open; close it first"), true);
      else this.deps.log(`confirm: ${(error as Error).message}`);
      return null;
    }
  }

  // ------------------------------------------------------------ the window

  selectedItem(): Item | null {
    return this.items.find((item) => item.key === this.selected) ?? null;
  }

  /** The current tab, searched, filtered by category and sorted (design store-v3 §3.1); built-ins (when shown) first under Installed. */
  visible(hide = this.hideBuiltins): Item[] {
    const query = this.search.trim().toLowerCase();
    let items = this.#inCategory(hide).filter((item) =>
      !query
        ? true
        : [item.name, item.id, item.author ?? "", item.punchline ?? "", ...item.tags, ...item.english].some((text) =>
            text.toLowerCase().includes(query),
          ),
    );
    const goal = GOAL_NAMES[this.goal - 1];
    if (goal) items = items.filter((item) => this.#goals(item).includes(goal));
    const group = (item: Item) => (this.category === INSTALLED && item.installed?.builtin ? 0 : 1);
    const byName = (a: Item, b: Item) => a.name.localeCompare(b.name, "zh") || a.key.localeCompare(b.key);
    const order =
      this.sort === 1 ? (a: Item, b: Item) => (b.published ?? "").localeCompare(a.published ?? "") || byName(a, b) : byName;
    return items.sort((a, b) => group(a) - group(b) || order(a, b));
  }

  /** While built-ins are hidden: how many of them the tab, search and category would list. */
  #hiddenMatches(): number {
    if (!this.hideBuiltins || (!this.search.trim() && !this.goal)) return 0;
    return this.visible(false).filter(isBuiltinRow).length;
  }

  /** The rows "Hide built-in plugins" leaves in: every tab's list and its count draw on these. */
  #listed(hide = this.hideBuiltins): Item[] {
    return hide ? this.items.filter((item) => !isBuiltinRow(item)) : this.items;
  }

  #inCategory(hide = this.hideBuiltins): Item[] {
    const items = this.#listed(hide);
    if (this.category === NOT_INSTALLED) return items.filter(isNotInstalledRow);
    if (this.category === INSTALLED) return items.filter(isInstalledRow);
    if (this.category === UPDATES) return items.filter((item) => item.state === "update");
    // All: every row, the repositories' and the installed ones (sideloaded, workshop, development loads),
    // one per id where a plugin is installed (store 0.2.11, user ruling 2026-11-03).
    return this.#collapsed(items);
  }

  /**
   * All shows one row per installed id: the installed row stands for the
   * repositories' entries of the same id (another source's, a built-in's, a
   * reserved one), which it names ("Also in …") and whose replace action its
   * page's ⋯ menu offers. A plugin not installed keeps one row per (repository, id).
   */
  #collapsed(items: Item[]): Item[] {
    const installed = new Set(items.filter(fromLibrary).map((each) => each.id));
    return items.filter((each) => fromLibrary(each) || !installed.has(each.id));
  }

  /** The row that stands for this one in All: the installed row of the same id, else itself. */
  #primary(item: Item): Item {
    if (fromLibrary(item)) return item;
    return this.items.find((each) => each.id === item.id && fromLibrary(each)) ?? item;
  }

  /** The repositories' entries an installed row stands for in All. */
  #alsoIn(item: Item): Item[] {
    if (this.category !== ALL || !fromLibrary(item)) return [];
    return this.items.filter((each) => each.id === item.id && each !== item && each.repo !== null && !isInstalledRow(each));
  }

  /** All: the page's ⋯ menu's "Replace with x from <repository>…", one per other source that offers a version. */
  #replacements(item: Item): Action[] {
    const idle = !this.busy && this.#working === null;
    return this.#alsoIn(item)
      .filter((each) => each.state === "otherSource" && each.best !== null)
      .map((each) => ({ id: `replace:${each.key}`, text: msg("Replace with {0} from {1}…", each.best!.version, each.repo!.origin), enabled: idle }));
  }

  /** The categories a plugin is in, from its tags as shown and its English ones (`english` is name, punchline, tags). */
  #goals(item: Item) {
    return goalsOf([...item.tags, ...item.english.slice(2)]);
  }

  /** Some repository has an index (fresh or cached): All's repository part and Updates mean something. */
  #known(): boolean {
    return this.repos.list.some((repo) => repo.index !== null);
  }

  props() {
    const visible = this.visible();
    // The detail page (a plugin opened before it reached the list waits for it).
    const item = this.#pending === null ? this.selectedItem() : null;
    const op = this.#operation;
    // One message, or a text per repository.
    const status = this.#message
      ? [this.#message.text]
      : this.repos.list.flatMap((repo) => (repo.status.text ? [repo.status.text] : []));
    const shown = (text: Arg | null) => this.shown(text);
    const action = (a: Action | null) => (a ? { id: a.id, text: shown(a.text), enabled: a.enabled } : { id: "", text: "", enabled: false });
    // The tab titles count what the tabs list before a search or a category: built-ins only when shown.
    const listed = this.#listed();
    const base = {
      category: this.category,
      // All counts its rows (one per installed id): without any index, the installed plugins only.
      allCount: this.#collapsed(listed).length,
      notInstalledCount: listed.filter(isNotInstalledRow).length,
      installedCount: listed.filter(isInstalledRow).length,
      updates: updateCount(this.items),
      // The first entry stands for every category (the library drop-down shows the model as it is).
      goalModel: [shown(msg("Category: All")), ...GOAL_NAMES.map((name) => shown(msg(name)))],
      goalIndex: this.goal,
      sortIndex: this.sort,
      hideBuiltins: this.hideBuiltins,
      // "Show built-in plugins (n)": what the switch adds.
      builtinCount: this.items.filter((each) => isBuiltinRow(each) && isInstalledRow(each)).length,
      // One flat array in display order: the window lays it out in rows of as many cards as fit.
      cards: visible.map((each) => this.#card(each, action)),
      emptyText: shown(this.#emptyText(visible)),
      // The empty grid offers Clear Search while a search or a category hides plugins.
      canClear: visible.length === 0 && (this.search.trim() !== "" || this.goal !== 0),
      canShowBuiltins: visible.length === 0 && this.#hiddenMatches() > 0,
      listNote: shown(this.#listNote(visible)),
      linkOpen: this.linkOpen,
      status: this.shown(joined(status, "{} · {}")),
      statusWarn: this.#message?.warn ?? this.repos.list.some((repo) => repo.status.warn),
      busyText: shown(op?.text ?? null),
      canCancel: op?.cancel != null,
      detailOpen: item !== null,
      searchReset: this.#clearSearch,
    };
    if (!item) return base;
    const detail = this.#detailActions(item);
    return {
      ...base,
      dName: item.name,
      dMeta: shown(msg("{} · {}", item.author ?? msg("Unknown author"), this.#origin(item))),
      dPunchline: item.punchline ?? item.description ?? "",
      dOpen: shown(this.#openLine(item)),
      dIcon: this.#icon(item),
      actions: detail.buttons.map(action),
      more: detail.more.map(action),
      banners: this.#banners(item).map((b) => ({ ...b, text: shown(b.text), actionText: shown(b.actionText) })),
      tab: this.tab,
      subTab: this.subTab,
      doc: this.#doc.key === this.#docKey(item) && this.#doc.ref ? this.#doc.ref : [],
      docNote: shown(this.#doc.key === this.#docKey(item) ? this.#doc.note : msg("Loading…")),
      versions: this.#versions(item),
      facts: this.#facts(item).map(({ label, text, url, action: act }) => ({
        label: shown(label),
        text: shown(text),
        link: url !== null || act !== undefined,
      })),
    };
  }

  #emptyText(visible: Item[]): Msg | null {
    if (visible.length) return null;
    if (this.search.trim() || this.goal) {
      // Hidden built-ins would match (design store-v4 §2, question 2): say so; the window offers to show them.
      const hidden = this.#hiddenMatches();
      if (hidden === 1) return msg("{}\n\n{}", msg("No plugins match"), msg("1 built-in plugin matches, but built-in plugins are hidden"));
      if (hidden > 1)
        return msg("{}\n\n{}", msg("No plugins match"), msg("{} built-in plugins match, but built-in plugins are hidden", hidden));
      return msg("No plugins match");
    }
    if (this.category === INSTALLED)
      // Only built-ins are installed and they are hidden: say so rather than "nothing installed".
      return this.hideBuiltins && this.items.some((item) => isBuiltinRow(item) && isInstalledRow(item))
        ? msg("No plugins installed besides the built-in ones, which are hidden")
        : msg("No plugins installed yet");
    // Updates and All's repository part need an index (fresh or cached); "up to date" only after one was read.
    if (!this.#known()) {
      if (this.repos.list.some((repo) => repo.refreshing)) return msg("Reading repositories…");
      return msg("Can't reach the repositories. Showing nothing until you're online; click Refresh to retry.");
    }
    if (this.category === UPDATES) return msg("All plugins are up to date");
    // Not installed, with plugins in the repositories: each is installed, or cannot be (All says why).
    if (this.category === NOT_INSTALLED && this.repos.list.some((repo) => (repo.index?.plugins.length ?? 0) > 0))
      return msg("There are no more plugins to install");
    return msg("The repositories have no plugins yet");
  }

  /**
   * All without any repository index but with installed plugins to show: a
   * calm line under the list for the repository part (an empty list says it
   * itself; the status line names each repository's error).
   */
  #listNote(visible: Item[]): Msg | null {
    if (this.category !== ALL || !visible.length || this.#known() || !this.repos.list.length) return null;
    if (this.repos.list.some((repo) => repo.refreshing)) return msg("Reading repositories…");
    return msg("Can't reach the repositories; only installed plugins are shown. Click Refresh to retry.");
  }

  #origin(item: Item): Msg {
    if (item.repo) return item.repo.origin;
    if (isDevelopmentRow(item)) return msg("Development load");
    return sourceName(item.installed?.source ?? null);
  }

  /**
   * A card (design store-v3 §3.3, §3.4, store-v4 §3): name, "by <author>"
   * with a note for another repository or a sideload, the introduction, the
   * "how to open" line, the state in words, and the actions of
   * `#cardActions`: at most one text button (Install, Update or Enable) and,
   * for an installed plugin that is not built in, a ⋯ menu (Disable or
   * Enable, Uninstall…). Reload, Open Data Folder and Replace are on the
   * detail page. While the plugin installs, the progress replaces the
   * actions. Long texts are elided by the window, never cut here.
   */
  #card(item: Item, action: (a: Action | null) => { id: string; text: TextValue; enabled: boolean }) {
    const info = item.installed;
    const own = isInstalledRow(item) ? info : null;
    const dev = isDevelopmentRow(item);
    // The entry being installed, or, for a replacement from another repository (whose entry has no card of its
    // own under All), the installed card of the same id.
    const installing =
      this.installing && (this.installing.key === item.key || (this.installing.id === item.id && fromLibrary(item)))
        ? this.installing
        : null;
    const [state, stateTone] = ((): [Msg | null, number] => {
      // While this plugin installs: the progress in place of the Install button (store-v4 §3, question 6).
      if (installing) return [installing.percent === null ? msg("Installing…") : msg("Installing… {}%", installing.percent), 4];
      if (this.#working === item.key) return [msg("Working…"), 4];
      // Revoked first: why it was turned off matters more than that it is.
      if (item.state === "revoked" || item.state === "allRevoked") return [msg("Revoked"), 3];
      // An update waiting says so on a disabled card too (store-v4 §3); the card is still dimmed.
      if (item.state === "update" && !dev) return [msg("Update available"), 1];
      if (own?.state === "disabled") return [msg("Disabled"), 2];
      if (own?.state === "failed") return [msg("Failed"), 2];
      if (dev) return [msg("Development load"), 4];
      switch (item.state) {
        case "update":
          return [msg("Update available"), 1];
        case "otherSource":
          return [msg("Installed from {}", sourceName(info?.source ?? null)), 4];
        case "builtin":
          return [msg("Comes with the player"), 4];
        case "incompatible":
          return [msg("Incompatible"), 2];
        case "reserved":
          return [msg("Cannot be installed"), 3];
        case "available":
          return [null, 0];
        default:
          // Green (user request 2026-11-15): the one state that is plainly good.
          return [msg("✓ {}", msg("Installed")), 5];
      }
    })();
    const { button, menu } = installing ? { button: null, menu: [] } : this.#cardActions(item);
    const warnings = own?.state === "running" ? this.#warnings(own) : [];
    const note = item.repo && !item.repo.official ? msg("Unofficial") : item.repo || dev || !own || own.builtin ? null : sourceName(own.source);
    return {
      key: item.key,
      name: item.name,
      by: this.shown(msg("by {}", item.author ?? msg("Unknown author"))),
      byNote: this.shown(note ? msg("· {}", note) : null),
      intro: item.punchline ?? item.description ?? "",
      open: this.shown(this.#openLine(item)),
      icon: this.#cardIcon(item),
      state: this.shown(state),
      stateTone,
      button: action(button),
      menu: menu.map((each) => action(each)),
      dim: own?.state === "disabled",
      // On hover: a failed plugin's reason, a running one's warnings, else the whole introduction.
      tip:
        own?.state === "failed" && own.error
          ? own.error
          : warnings.length
            ? this.shown(joined(warnings, "{} · {}"))
            : (item.punchline ?? item.description ?? ""),
    };
  }

  /**
   * A card's actions (design store-v4 §3): at most one text button, the most
   * likely next step, Install, Update or Enable (Update wins); and for an
   * installed plugin that is not built in, a ⋯ menu with Disable or Enable
   * and Uninstall…, the detail page's own actions in their order. Revoked:
   * Uninstall… only (Enable Anyway… stays next to its warning on the page);
   * a development load: Disable or Enable only; a record without a package:
   * Uninstall… only. Reload, Open Data Folder and Replace are on the page.
   */
  #cardActions(item: Item): { button: Action | null; menu: Action[] } {
    const info = item.installed;
    const first = this.#button(item, false);
    if (!info || !isInstalledRow(item) || info.builtin || this.#working === item.key)
      return { button: first?.id === "install" ? first : null, menu: [] };
    const ordered = this.#ordered(item, false);
    const update = ordered.find((each) => each.id === "update") ?? null;
    const enable = ordered.find((each) => each.id === "enable") ?? null;
    const revoked = item.state === "revoked";
    const menu = ordered.filter(
      (each) => each.id === "uninstall" || (!revoked && (each.id === "disable" || each.id === "enable")),
    );
    return { button: update ?? (revoked ? null : enable), menu };
  }

  /**
   * "How to open" (open-line.ts): the description's own line, else for an
   * installed plugin its menu entry or palette row from the commands it
   * registered, else nothing.
   */
  #openLine(item: Item): Msg | string | null {
    if (item.open) return item.open;
    if (!item.installed || !isInstalledRow(item)) return null;
    return commandLine(this.#commands, item.installed.id);
  }

  /**
   * A card's icon: an installed plugin's own icon from its package (works
   * offline), else the repository index's icon through `ui.remoteImage`
   * (once each), else the store's own icon.
   */
  #cardIcon(item: Item): ImageRef {
    if (item.installed) {
      const icon = (item.local ?? this.#display(item.installed)).icon;
      const path = icon ? this.icons.local(join(item.installed.directory, icon)) : null;
      if (path) return this.#image(path, CARD_ICON);
    }
    const url = item.entry?.iconUrl;
    // Third-party icons only from the index's own host (it would tell another host who looks); https only.
    if (url && url.startsWith("https://") && this.#sameHost(item, url)) {
      const known = this.#logos.get(url);
      if (known === undefined) {
        this.#logos.set(url, "pending");
        this.plugin.ui.remoteImage(url, { maxSide: CARD_ICON }).then(
          (ref) => {
            this.#logos.set(url, ref);
            this.changed();
          },
          (error: Error) => {
            this.#logos.set(url, null);
            this.deps.log(`icon ${url}: ${error.message}`);
          },
        );
      } else if (known !== null && known !== "pending") return known;
    }
    return this.#image(this.#logo, CARD_ICON);
  }

  /** What a running plugin was refused because another plugin holds it (`PluginInfo.warnings`), in words. */
  #warnings(info: PluginInfo): Msg[] {
    const nameOf = (id: string | undefined) => {
      const holder = id === undefined ? undefined : this.packages.find((p) => p.id === id);
      return holder ? this.#display(holder).name : (id ?? "");
    };
    return (info.warnings ?? []).map((warning: PluginWarning) => {
      const owner = nameOf(warning.owner);
      switch (warning.code) {
        case "slot-occupied":
          if (warning.owner === undefined)
            return warning.slot === "sidebar"
              ? msg("Its sidebar tab is not shown: the sidebar is full")
              : msg("Its panel is not shown: that place is full");
          switch (warning.slot) {
            case "bottom":
              return msg("Its bottom bar is not shown: “{}” holds the bottom bar", owner);
            case "sidebar":
              return msg("Its sidebar tab is not shown: “{}” holds that place", owner);
            case "backdrop":
              return msg("Its backdrop is not shown: “{}” holds the backdrop", owner);
            default:
              return msg("Its panel is not shown: “{}” holds that place", owner);
          }
        case "sequence-taken":
          return msg("Its Previous/Next is not used: “{}” provides them", owner);
        case "resolver-taken":
          return msg("It does not open {}: “{}” does", warning.target ?? "", owner);
        default:
          return msg("Part of it was refused because another plugin holds it ({})", warning.code);
      }
    });
  }

  /** The installed plugin has a newer version from its repository (update, or a revoked one with a fix). */
  #newer(item: Item): boolean {
    const version = item.installed?.version;
    return (
      (item.state === "update" || item.state === "revoked") &&
      item.best !== null &&
      !!version &&
      isVersion(version) &&
      compareVersions(item.best.version, version) > 0
    );
  }

  /**
   * The one button by state: Install (with the version on the detail page)
   * for a plugin not installed; for an installed one the first of its actions
   * in their fixed order (`#ordered`), Update while a newer version exists;
   * none for a built-in. Working… while its enable, disable or reload runs.
   */
  #button(item: Item, detail: boolean): Action | null {
    const idle = !this.busy && this.#working === null;
    if (this.#working === item.key) return { id: "", text: msg("Working…"), enabled: false };
    const info = item.installed;
    if (!info || !isInstalledRow(item))
      return item.state === "available"
        ? { id: "install", text: detail ? msg("Install {}", item.best!.version) : msg("Install"), enabled: idle }
        : null;
    if (info.builtin) return null;
    return this.#ordered(item, detail)[0] ?? null;
  }

  /**
   * An installed third-party or development plugin's actions in their fixed
   * order: Update (only while a newer version exists, in either state, so a
   * revoked one's fix comes first), Disable or Enable (Enable Anyway… for a
   * revoked one), then Uninstall… (not for a development load). Reload and Open
   * Data Folder follow in the `…` menu.
   */
  #ordered(item: Item, detail: boolean): Action[] {
    const idle = !this.busy && this.#working === null;
    const a = (id: string, text: Msg): Action => ({ id, text, enabled: idle });
    const info = item.installed!;
    const list: Action[] = [];
    const development = isDevelopmentRow(item);
    if (!development && this.#newer(item))
      list.push(a("update", detail ? msg("Update to {}", item.best?.version ?? "") : msg("Update")));
    // Nothing to switch off: only Uninstall… (and Update).
    if (!isStrandedRow(item))
      list.push(
        info.state === "disabled"
          ? a("enable", item.state === "revoked" && !development ? msg("Enable Anyway…") : msg("Enable"))
          : a("disable", msg("Disable")),
      );
    if (!development) list.push(a("uninstall", msg("Uninstall…")));
    return list;
  }

  /** The detail page's icon: as the card's, but the repository's icon is checked against the index's size and sha256. */
  #icon(item: Item): ImageRef {
    let path: string | null = null;
    // An installed plugin's own icon from its package (offline too).
    if (item.installed) {
      const icon = (item.local ?? this.#display(item.installed)).icon;
      if (icon) path = this.icons.local(join(item.installed.directory, icon));
    }
    // A third-party icon on another host than its index is never fetched (it would tell that host who looks).
    if (!path && item.entry?.iconUrl && this.#sameHost(item, item.entry.iconUrl))
      path = this.icons.remote(item.entry.iconUrl, item.repo?.local ?? false, item.entry.iconCheck);
    return this.#image(path ?? this.#logo, DETAIL_ICON);
  }

  /** One reference per file and size: a card written again keeps its image. */
  #image(path: string, maxSide: number): ImageRef {
    const key = `${maxSide}\n${path}`;
    let ref = this.#images.get(key);
    if (!ref) {
      ref = this.plugin.ui.image(path, { maxSide });
      this.#images.set(key, ref);
    }
    return ref;
  }

  /**
   * The detail page's buttons in fixed places (design store-v3 §3.5): [Update
   * to x] [Disable | Enable] [Uninstall…] [Reload] for a third-party plugin,
   * Reload for a built-in, so disabling or enabling changes only the words
   * (Reload, last, leaves while disabled); Open Data Folder and All's "Replace
   * with x from y…" in the ⋯ menu next to them. Replace… for another source's
   * entry, Install x for an available one.
   */
  #detailActions(item: Item): { buttons: Action[]; more: Action[] } {
    const idle = !this.busy && this.#working === null;
    const info = item.installed;
    if (this.#working === item.key || !info || !isInstalledRow(item)) {
      const primary = this.#button(item, true);
      const buttons: Action[] = primary ? [primary] : [];
      if (this.#working !== item.key && item.state === "otherSource" && item.best)
        buttons.push({ id: "replace", text: msg("Replace…"), enabled: idle });
      return { buttons, more: [] };
    }
    const openData: Action = { id: "openData", text: msg("Open Data Folder"), enabled: idle && info.dataDirectory !== null };
    // `packages.reload` restarts any plugin but this one; a starting one is busy.
    const reload: Action = {
      id: "reload",
      text: msg("Reload"),
      enabled: idle && info.id !== this.plugin.id && info.state !== "starting",
    };
    if (info.builtin) return { buttons: [reload], more: [openData] };
    const buttons = this.#ordered(item, true);
    // A disabled plugin is not reloaded (the player refuses it: enable it instead), nor one without a package.
    if (info.state !== "disabled" && !isStrandedRow(item)) buttons.push(reload);
    return { buttons, more: [openData, ...this.#replacements(item)] };
  }

  #banners(item: Item): Banner[] {
    const banners: Banner[] = [];
    const add = (text: Msg | null, tone: number, action = "", actionText: Msg | null = null) =>
      banners.push({ text, tone, action, actionText });
    const info = item.installed;
    if (item.state === "revoked" && item.revocation && info) {
      const key = revocationKey(item.repo!.url, item.id, info.version ?? "", item.revocation.versions);
      const handled = this.settings.value.revocations[key];
      const reason = item.revocation.reason;
      add(
        handled === "accepted"
          ? msg(
              "This version has been revoked: {}. You confirmed the risk and enabled it again; the store will not disable it again.",
              reason,
            )
          : info.state === "disabled"
            ? msg("This version has been revoked: {}. The store has disabled it.", reason)
            : msg("This version has been revoked: {}.", reason),
        3,
      );
    }
    if (item.state === "allRevoked" || item.state === "incompatible" || item.state === "reserved")
      add(item.blocked, item.state === "incompatible" ? 2 : 3);
    // All: the repositories that list it too (a built-in's own notice says enough).
    const also = info?.builtin ? [] : this.#alsoIn(item);
    if (also.length) add(msg("Also in {}", list(also.map((each) => each.repo!.origin))), 0);
    if (item.repo && !item.repo.official) {
      add(msg("Unofficial repository: not reviewed by Vestra Player; plugins may read your files or use the network"), 2);
      if (item.repo.local) add(msg("This is a test repository on this machine, without encryption"), 2);
    }
    if (item.state === "otherSource" && info)
      add(
        msg(
          "Installed {1} from {0}. Replacing it continues with the data from an earlier install from this source, if there was one, otherwise with new, empty data; the current data is kept",
          sourceName(info.source),
          info.version ?? "",
        ),
        0,
      );
    if (item.state === "builtin")
      add(
        item.repo
          ? msg("Same id as a built-in plugin of the player; cannot be installed from here")
          : msg("Built-in plugins are updated with the player and cannot be uninstalled or disabled"),
        4,
      );
    // A development load has its own notice below.
    if (item.state === "local" && info && !isDevelopmentRow(item)) {
      if (item.delisted)
        add(
          msg(
            "The repository no longer offers this plugin; the store no longer checks it for updates (it still checks for revocations)",
          ),
          4,
        );
      else if (info.source?.kind === "repository")
        add(msg("Its repository was removed from the store; the store no longer checks it for updates or revocations"), 4);
      else add(msg("Sideloaded plugin: not reviewed; the store does not check it for updates"), 2);
    }
    if (isDevelopmentRow(item))
      add(msg("Loaded for development (--plugin) in this run: disabling it lasts until the player quits, and it cannot be uninstalled here"), 4);
    else if (item.development) add(msg("This run uses the development-loaded version"), 4);
    if (info?.state === "running" && isInstalledRow(item)) for (const warning of this.#warnings(info)) add(warning, 2);
    const doc = this.#doc;
    if (doc.key === this.#docKey(item)) {
      if (doc.offHost)
        add(msg("The description is on another website ({}); not loaded automatically", doc.offHost), 2, "showImages", msg("Load"));
      if (doc.blocked > 0)
        add(msg("Remote images blocked (unofficial source): {}", doc.blocked), 2, "showImages", msg("Show Images"));
      if (doc.failed) add(doc.note, 2, "reloadDoc", msg("Retry"));
      if (doc.own) add(msg("From the installed version"), 4);
    }
    return banners;
  }

  #versions(item: Item) {
    if (!item.entry) {
      const info = item.installed;
      return info?.version
        ? [{ version: info.version, date: "", minimum: "", status: this.shown(msg("Current")), tone: 0, canInstall: false }]
        : [];
    }
    const revoked = item.repo?.index?.revoked ?? [];
    const sameSource = item.state === "installed" || item.state === "update" || item.state === "revoked";
    const installed = sameSource && item.installed?.version && isVersion(item.installed.version) ? item.installed.version : null;
    return item.entry.versions.map((v) => {
      const check = checkVersion(item.id, v, revoked, this.plugin.app.version);
      const current = sameSource && item.installed?.version === v.version;
      // Nothing below the installed version from the same source: uninstall, then install a .vxp.
      const older = installed !== null && isVersion(v.version) && compareVersions(v.version, installed) < 0;
      const status = current
        ? check.ok
          ? msg("Current")
          : msg("Current, {}", check.text)
        : !check.ok
          ? check.why === "revoked"
            ? check.text
            : msg("Incompatible: {}", check.text)
          : v === item.best
            ? msg("Latest")
            : null;
      return {
        version: v.version,
        date: day(v.published),
        minimum: v.minPlayerVersion ?? "—",
        status: this.shown(status),
        tone: check.ok ? 0 : check.why === "revoked" ? 3 : 4,
        canInstall: check.ok && !current && !older && item.state !== "builtin" && item.state !== "reserved" && !this.busy,
      };
    });
  }

  #facts(item: Item | null): Fact[] {
    if (!item) return [];
    const facts: Fact[] = [];
    const latest = item.best ?? item.entry?.versions[0];
    if (latest) facts.push({ label: msg("Version"), text: raw(latest.version), url: null });
    if (item.installed) facts.push({ label: msg("Installed"), text: raw(item.installed.version ?? "—"), url: null });
    if (latest) facts.push({ label: msg("Updated"), text: raw(day(latest.published)), url: null });
    facts.push({ label: msg("Source"), text: item.repo ? item.repo.label : this.#origin(item), url: null });
    facts.push({ label: raw("id"), text: raw(item.id), url: null });
    const license = item.entry?.license ?? item.local?.license;
    if (license) facts.push({ label: msg("License"), text: raw(license), url: null });
    const source = item.entry?.sourceUrl ?? item.local?.sourceUrl;
    if (source) facts.push({ label: msg("Code"), text: msg("Open ↗"), url: source });
    // What the player knows about the installed plugin (formerly the Plugin Manager's details).
    const info = isInstalledRow(item) ? item.installed : null;
    if (info) {
      facts.push({ label: msg("Status"), text: this.#status(info), url: null });
      facts.push({ label: msg("Package"), text: raw(info.directory), url: null });
      const data = info.dataDirectory;
      facts.push(
        data
          ? { label: msg("Data folder"), text: raw(data), url: null, action: "openData" }
          : { label: msg("Data folder"), text: raw("—"), url: null },
      );
      facts.push({ label: msg("Data size"), text: raw(data ? this.#size(data) : "—"), url: null });
    }
    return facts;
  }

  #status(info: PluginInfo): Msg {
    switch (info.state) {
      case "running":
        return msg("Running");
      case "starting":
        return msg("Starting");
      case "disabled":
        return msg("Disabled");
      case "failed":
        return info.error ? msg("Failed: {}", raw(info.error)) : msg("Failed");
      default:
        return msg("Stopped");
    }
  }

  /** "…" until measured (in the background, one directory at a time per request). */
  #size(directory: string): string {
    const known = this.#sizes.get(directory);
    if (known === undefined) {
      this.#sizes.set(directory, "pending");
      void directorySize(directory).then((size) => {
        if (this.#sizes.get(directory) !== "pending") return;
        this.#sizes.set(directory, size);
        this.changed();
      });
      return "…";
    }
    return known === "pending" ? "…" : bytes(known);
  }

  /** A button or menu entry of the detail page, or a card's button, on that plugin. */
  async #act(item: Item, action: string) {
    if (action.startsWith("replace:")) {
      // All, the page's ⋯ menu: another source's version of the installed plugin (the replace question as before).
      const other = this.#alsoIn(item).find((each) => `replace:${each.key}` === action);
      if (other?.state === "otherSource" && other.best) await installer.installFromRepository(this, other, other.best);
      return;
    }
    switch (action) {
      case "install":
      case "update":
      case "replace":
        if (item.best) await installer.installFromRepository(this, item, item.best);
        return;
      case "uninstall":
        return installer.uninstall(this, item);
      case "enable":
        // A revoked version the store disabled: asks first.
        if (item.state === "revoked") return this.revocations.enable(item);
        return this.#switch(item, "enable");
      case "disable":
        // No question: it can be enabled again at once (user ruling).
        return this.#switch(item, action);
      case "reload":
        return this.#reload(item);
      case "openData":
        return this.#openData(item);
    }
  }

  /** Enable or disable a plugin through `packages.setEnabled`; a development load stays disabled only for this run. */
  async #switch(item: Item, action: "enable" | "disable") {
    const info = item.installed;
    if (!info || this.busy || this.#working !== null) return;
    this.#working = item.key;
    this.#message = null;
    this.changed();
    const { id } = info;
    try {
      await this.plugin.packages.setEnabled(id, action === "enable");
      this.report(
        action === "enable"
          ? msg("Enabled “{}”", item.name)
          : isDevelopmentRow(item)
            ? msg("Disabled “{}” until the player quits", item.name)
            : msg("Disabled “{}”", item.name),
      );
    } catch (error) {
      const code = (error as { code?: string }).code;
      const why = code === undefined ? raw((error as Error).message) : installer.failureText(this, error, id);
      this.report(
        code === "unsupported" && info.builtin
          ? msg("Built-in plugins cannot be disabled")
          : action === "enable"
            ? msg("Couldn't enable “{}”: {}", item.name, why)
            : msg("Couldn't disable “{}”: {}", item.name, why),
        true,
      );
      // `missing` and other refusals change nothing the player would report: read the list again.
      await this.reread();
    } finally {
      this.#working = null;
      this.changed();
    }
  }

  /**
   * Restart a plugin, built-ins included, through `packages.reload`. The
   * player answers once it stopped the plugin; the result comes with
   * `packages.onChange` (`starting`, then `running` or `failed`), so the
   * card says Working… until then.
   */
  async #reload(item: Item) {
    const info = item.installed;
    if (!info || this.busy || this.#working !== null) return;
    const { id } = info;
    this.#working = item.key;
    this.#message = null;
    const timer = setTimeout(() => this.#reloadDone(null), RELOAD_WAIT);
    const pending: Reloading = { key: item.key, id, name: item.name, seen: false, timer };
    this.#reloading = pending;
    this.changed();
    try {
      await this.plugin.packages.reload(id);
    } catch (error) {
      clearTimeout(timer);
      if (this.#reloading === pending) this.#reloading = null;
      const code = (error as { code?: string }).code;
      this.report(
        code === "busy"
          ? msg("“{}” is being installed or reloaded; try again later", item.name)
          : code === "invalid"
            ? msg("“{}” is disabled; enable it instead of reloading it", item.name)
            : msg(
                "Couldn't reload “{}”: {}",
                item.name,
                code === "missing" ? msg("This plugin no longer exists") : raw((error as Error).message),
              ),
        true,
      );
      this.#working = null;
      // The list was out of date (gone, disabled or busy elsewhere): read it again.
      await this.reread();
      return;
    }
    if (this.#reloading !== pending) return;
    // The player has stopped it: what the list says now (or next) is the new run.
    pending.seen = true;
    await this.reread();
  }

  /** Called with every new list: finishes a reload once its plugin left `starting`. */
  #reloaded() {
    const pending = this.#reloading;
    if (!pending) return;
    const info = this.packages.find((p) => p.id === pending.id);
    if (info?.state === "starting") pending.seen = true;
    else if (pending.seen || !info) this.#reloadDone(info ?? null);
  }

  #reloadDone(info: PluginInfo | null) {
    const pending = this.#reloading;
    if (!pending) return;
    clearTimeout(pending.timer);
    this.#reloading = null;
    if (this.#working === pending.key) this.#working = null;
    if (this.#disposed) return;
    if (!info) {
      // Gone, or still starting after the wait: the card shows its state.
      const now = this.packages.find((p) => p.id === pending.id);
      if (!now) this.report(msg("Couldn't reload “{}”: {}", pending.name, msg("This plugin no longer exists")), true);
      else this.changed();
    } else if (info.state === "failed")
      this.report(msg("Couldn't reload “{}”: {}", pending.name, info.error ? raw(info.error) : msg("Failed")), true);
    else this.report(msg("Reloaded “{}”", pending.name));
  }

  async #openData(item: Item) {
    const directory = item.installed?.dataDirectory;
    if (!directory) return;
    try {
      await this.plugin.system.openPath(directory);
    } catch (error) {
      if ((error as { code?: string }).code === "missing") this.report(msg("Its data folder does not exist yet"), true);
      else this.report(msg("Couldn't open the data folder: {}", raw((error as Error).message)), true);
    }
  }

  #bannerAct(action: string) {
    const item = this.selectedItem();
    if (!item) return;
    if (action === "showImages") {
      this.#remoteShown.add(item.key);
      void this.#loadDoc();
    } else if (action === "reloadDoc") {
      this.#doc = { ...this.#doc, key: "" };
      void this.#loadDoc();
    }
  }

  async #openLink(url: string) {
    if (/^https?:\/\//i.test(url)) {
      try {
        await this.plugin.system.openUrl(url);
      } catch (error) {
        this.report(msg("Couldn't open the link: {}", raw((error as Error).message)), true);
      }
    } else if (!url.startsWith("#")) this.report(msg("This kind of link cannot be opened"), true);
  }

  async #fromFile() {
    let path: string | null;
    try {
      path = await this.plugin.dialogs.openFile({ title: "Choose a plugin package (.vxp)" });
    } catch (error) {
      if ((error as { code?: string }).code === "busy") this.report(msg("Another dialog is open; close it first"), true);
      return;
    }
    if (path) await installer.installFile(this, path);
  }

  // ------------------------------------------------------------ README / CHANGELOG

  /** Official resources, or third-party ones on the index's own host (design §6.1). */
  #sameHost(item: Item, url: string): boolean {
    if (!item.repo || item.repo.official) return true;
    try {
      return new URL(url).origin === new URL(item.repo.url).origin;
    } catch {
      return false;
    }
  }

  #remoteImages(item: Item): boolean {
    return item.repo?.official === true || this.#remoteShown.has(item.key);
  }

  /** What the detail page's Markdown box shows: 0 the README (About), 1 the changelog (Details ▸ Changelog), 2 none (Details ▸ Versions). */
  #docKind(): number {
    return this.tab === ABOUT ? 0 : this.subTab === 0 ? 1 : 2;
  }

  #docKey(item: Item): string {
    const version = item.best?.version ?? item.installed?.version ?? "";
    return `${item.key}\n${version}\n${this.#docKind()}\n${this.#remoteImages(item)}`;
  }

  async #loadDoc() {
    const item = this.selectedItem();
    if (!item || this.#pending !== null || this.#docKind() === 2 || this.#disposed) return;
    const key = this.#docKey(item);
    if (this.#doc.key === key) return;
    this.#docAbort?.abort();
    const abort = (this.#docAbort = new AbortController());
    const changelog = this.#docKind() === 1;
    const previous = this.#doc;
    this.#doc = {
      key,
      ref: null,
      note: changelog ? msg("Loading the changelog…") : msg("Loading the description…"),
      blocked: 0,
      failed: false,
      scope: previous.scope,
    };
    this.changed();
    const empty = changelog ? msg("The author provided no changelog") : msg("The author provided no description");
    let text: string | null = null;
    let base: string | undefined;
    try {
      if (item.entry) {
        const url = changelog ? item.entry.changelogUrl : item.entry.readmeUrl;
        const check = changelog ? item.entry.changelogCheck : item.entry.readmeCheck;
        if (url && !this.#sameHost(item, url) && !this.#remoteShown.has(item.key)) {
          this.#doc = {
            ...this.#doc,
            note: changelog
              ? msg("The changelog is on another website; not loaded automatically")
              : msg("The description is on another website; not loaded automatically"),
            offHost: hostOf(url),
          };
          this.changed();
          return;
        }
        if (url) {
          base = url;
          text = this.#texts.get(url) ?? null;
          if (text === null) {
            if (check && check.size > README_LIMIT) throw new NetError("tooLarge", msg("File exceeds 256 KB"));
            try {
              // With the index's size and sha256 the text must match exactly (else nothing is shown or cached).
              const got = await get(this.deps.fetch, url, {
                maxBytes: check ? check.size : README_LIMIT,
                ...(check ? { exactSize: check.size, sha256: check.sha256 } : {}),
                timeoutMs: 10_000,
                signal: abort.signal,
                headers: { "User-Agent": this.deps.userAgent },
                allowLocalHttp: item.repo?.local ?? false,
              });
              text = got.bytes!.toString("utf8");
              this.#texts.set(url, text);
            } catch (error) {
              // Offline: an installed plugin shows the file its own package carries.
              const offline = error instanceof NetError && (error.code === "network" || error.code === "timeout");
              const own = offline && item.installed ? this.#ownText(item.installed, changelog) : null;
              if (own === null) throw error;
              text = own;
              base = undefined;
              if (this.#doc.key === key) this.#doc = { ...this.#doc, own: true };
            }
          }
        }
      } else if (item.installed && item.local) {
        const name = changelog ? item.local.changelog : item.local.readme;
        if (name) text = readLimited(join(item.installed.directory, name));
      }
    } catch (error) {
      if (abort.signal.aborted || this.#doc.key !== key) return;
      const why = reasonOf(error);
      this.#doc = {
        ...this.#doc,
        note: changelog ? msg("Couldn't load the changelog: {}", why) : msg("Couldn't load the description: {}", why),
        failed: true,
      };
      this.changed();
      return;
    }
    if (this.#doc.key !== key) return;
    if (text === null || !text.trim()) {
      this.#doc = { ...this.#doc, note: empty };
      this.changed();
      return;
    }
    const remoteImages = this.#remoteImages(item);
    const blocked = remoteImages ? 0 : new Set([...text.matchAll(REMOTE_IMAGE)].map((m) => m[1])).size;
    const scope = this.plugin.scope();
    try {
      const ref = await scope.ui.markdown(text, { ...(base ? { base } : {}), remoteImages });
      if (this.#doc.key !== key) {
        await scope.dispose();
        return;
      }
      this.#doc = { key, ref, note: null, blocked, failed: false, scope, ...(this.#doc.own ? { own: true } : {}) };
    } catch (error) {
      await scope.dispose();
      if (this.#doc.key !== key) return;
      const why = raw((error as Error).message);
      this.#doc = {
        ...this.#doc,
        note: changelog ? msg("Couldn't show the changelog: {}", why) : msg("Couldn't show the description: {}", why),
        failed: true,
      };
    }
    this.changed();
    // The old document's scope goes once the new one is in the window.
    if (previous.scope && previous.scope !== this.#doc.scope) setTimeout(() => void previous.scope?.dispose(), 1000);
  }

  /** The README or changelog in an installed plugin's own directory. */
  #ownText(info: PluginInfo, changelog: boolean): string | null {
    const display = this.#display(info);
    const name = changelog ? display.changelog : display.readme;
    return name && info.directory ? readLimited(join(info.directory, name)) : null;
  }

  /**
   * Display fields of an installed plugin from its manifest, cached per plugin, directory and version: rows the
   * player lists without a directory (records it set aside at start, player 0.9.0) share none of theirs.
   */
  #display(info: PluginInfo): Display {
    const key = `${info.id}\n${info.directory}\n${info.version}`;
    const cached = this.#displays.get(key);
    if (cached) return cached;
    let manifest: Record<string, unknown> = {};
    try {
      // No directory: nothing to read (a relative path would name the process's working directory).
      if (info.directory)
        manifest = JSON.parse(readFileSync(join(info.directory, "manifest.json"), "utf8")) as Record<string, unknown>;
    } catch {
      // Not readable: show the id.
    }
    const file = (value: unknown, fallback: string | null) =>
      typeof value === "string" && !value.includes("..") ? value : fallback;
    const tagsOf = (value: unknown) =>
      Array.isArray(value) ? value.map((t) => clean(t, 24)).filter((t): t is string => t !== null).slice(0, 8) : [];
    const english = {
      name: clean(manifest.name, 64),
      punchline: clean(manifest.punchline, 120),
      tags: tagsOf(manifest.tags),
    };
    // The player's translation of the manifest's texts (players 0.4.3 on), else the manifest's own.
    const shown = info.display;
    const tags = shown ? tagsOf(shown.tags) : [];
    const display: Display = {
      name: clean(shown?.name, 64) ?? english.name ?? info.id,
      author: clean(manifest.author, 64),
      punchline: clean(shown?.punchline, 120) ?? english.punchline,
      description: clean(shown?.description, 2000, true) ?? clean(manifest.description, 2000, true),
      tags: tags.length ? tags : english.tags,
      english: [english.name ?? "", english.punchline ?? "", ...english.tags],
      license: clean(manifest.license, 64),
      sourceUrl: typeof manifest.sourceUrl === "string" && /^https:\/\//.test(manifest.sourceUrl) ? manifest.sourceUrl : null,
      icon: file(manifest.icon, null),
      readme: file(manifest.readme, "README.md"),
      changelog: file(manifest.changelog, "CHANGELOG.md"),
    };
    this.#displays.set(key, display);
    return display;
  }
}

function readLimited(path: string): string | null {
  try {
    const bytes = readFileSync(path);
    return bytes.length > README_LIMIT ? null : bytes.toString("utf8");
  } catch {
    return null;
  }
}

function ownVersion(): string {
  try {
    const manifest = JSON.parse(readFileSync(new URL("./manifest.json", import.meta.url), "utf8")) as { version?: string };
    return manifest.version ?? "0.0.0";
  } catch {
    return "0.0.0";
  }
}
