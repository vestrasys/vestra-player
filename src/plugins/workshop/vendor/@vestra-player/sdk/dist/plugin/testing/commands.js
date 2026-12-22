/**
 * Plugin commands and key bindings: `commands.*` and `bindings.*`, the
 * binding table, conflicts and the bar buttons.
 *
 * Part of `TestHost` (`./index.ts`): functions over the host and its private
 * state (`Internals`, `./internals.ts`) that the class delegates to.
 * Internal to the SDK; not exported from `@vestra-player/sdk/testing`.
 */
import { HostError } from "../../wire.js";
import { BAR_BUTTON_ICONS, BAR_BUTTON_LIMITS, BUILTIN_COMMANDS, COMMAND_LIMITS, MENU_IDS, thenProblem, } from "../../commands.js";
import { canonical, keyLabel } from "../bindings.js";
import { evaluate, readsPositionOrTime } from "../when.js";
import { conditionFacts } from "./triggers.js";
import { PALETTE_LEAD_LIMITS, PALETTE_LEAD_STATES } from "../../commands.js";
import { menuKeys, textKey } from "../../i18n.js";
import { commandInvalid, commandConflict, commandText, menuTextKey, checkDeclaration, } from "./declarations.js";
import { declaredText, commandDisplay } from "./i18n.js";
/** A command state's reason, refused as the player refuses it. */
export function checkReason(host, inner, state) {
    const reason = state?.reason;
    return reason !== null && reason !== undefined
        ? declaredText(host, inner, reason, "reason")
        : null;
}
/**
 * A state's `notice`, as the player reads it (api/commands.rs `parsed`):
 * whether there is one.
 */
function checkNotice(state) {
    const notice = state?.notice;
    if (notice === null || notice === undefined)
        return false;
    if (notice !== "content" && notice !== "button")
        throw new HostError("invalid", `unknown button notice ${JSON.stringify(notice)}: "content" or "button", or null for none`);
    return true;
}
const NOTICE_NEEDS_BUTTON = "notice needs a button: it marks the command's bottom-bar button";
export function bindingClaims(host, inner) {
    const claims = new Map();
    // The player's own commands win a conflict, as in the binding table.
    for (const [id, { declaration }] of [
        ...host.coreCommands,
        ...host.commands,
    ]) {
        const scope = declaration.focus ? "panel" : "global";
        // The user overlay (`bindings.set`) replaces a command's own bindings.
        const overridden = host.bindings.overlay.get(bindingKey(host, inner, id));
        for (const binding of overridden ?? declaration.bindings ?? []) {
            const key = `${scope} ${binding}`;
            claims.set(key, [...(claims.get(key) ?? []), id]);
        }
    }
    return claims;
}
/** `host/<id>` for core commands, `<manifest id>/<id>` for the plugin's. */
export function bindingKey(host, _inner, id) {
    return host.coreCommands.has(id) ? id : `${host.manifestId}/${id}`;
}
/**
 * `commands.keys` as the player answers it: each of the plugin's own commands,
 * and the player's core commands as `host/<id>`, with the labels of the keys it
 * holds now (the overlay, else its defaults; not a key an earlier command
 * holds), as menus write them on `systemInfo.os`.
 */
export function commandKeys(host, inner) {
    const claims = bindingClaims(host, inner);
    const mac = host.systemInfo.os === "macos";
    const keys = {};
    for (const [id, { declaration }] of [
        ...host.commands,
        ...host.coreCommands,
    ]) {
        const scope = declaration.focus ? "panel" : "global";
        const current = host.bindings.overlay.get(bindingKey(host, inner, id)) ??
            declaration.bindings ??
            [];
        const labels = [];
        for (const input of current) {
            if (claims.get(`${scope} ${input}`)?.[0] !== id)
                continue;
            const label = keyLabel(input, mac);
            if (label !== null && !labels.includes(label))
                labels.push(label);
        }
        keys[id] = labels;
    }
    return { keys, revision: inner.keysRevision };
}
/** Push `commands.keys` when the labels changed and the plugin listens. */
export function keysChanged(host, inner) {
    inner.keysRevision++;
    if (!host.subscriptions.has("commands.keys"))
        return;
    const now = commandKeys(host, inner);
    const text = JSON.stringify(now.keys);
    if (text === inner.keysSent)
        return;
    inner.keysSent = text;
    host.emit("commands.keys", now);
}
export function splitCommandKey(_host, _inner, key) {
    const at = key.indexOf("/");
    return { plugin: key.slice(0, at), command: key.slice(at + 1) };
}
/**
 * `bindings.list`, as the player's (binding_manager.rs `list`): every
 * declared command, a `focus: "panel"` one included (since 1.9.0 no
 * manifest says whether the plugin mounts a panel).
 */
export function bindingTable(host, inner) {
    const all = bindingRows(host, inner);
    const declared = new Set(all.map((c) => `${c.plugin}/${c.command}`));
    const commands = all;
    const orphans = [...host.bindings.overlay]
        .filter(([key]) => !declared.has(key))
        .map(([key, inputs]) => ({
        ref: splitCommandKey(host, inner, key),
        inputs,
    }));
    return { commands, orphans };
}
/** Every command's row of the binding table, bindable or not. */
function bindingRows(host, inner) {
    const claims = bindingClaims(host, inner);
    const commands = [...host.coreCommands, ...host.commands].map(([id, { declaration }]) => {
        const key = bindingKey(host, inner, id);
        const scope = declaration.focus ? "panel" : "global";
        const current = host.bindings.overlay.get(key) ?? declaration.bindings;
        const shown = host.commands.get(id) ?? host.coreCommands.get(id);
        return {
            ...splitCommandKey(host, inner, key),
            // What the user sees, like the player's binding table.
            title: shown?.display.title ?? String(declaration.title),
            path: declaration.path?.length
                ? (shown?.display.path ?? declaration.path.map(String))
                : null,
            key: declaration.path?.length
                ? menuKeys(declaration.path.map((segment) => typeof segment === "string" ? segment : textKey(segment)))
                : null,
            // Player 0.7.6: the category as shown, `null` without one.
            category: shown?.display.category ?? null,
            scope: scope,
            defaults: declaration.bindings,
            current,
            overridden: host.bindings.overlay.has(key),
            shadowed: current.flatMap((input) => {
                const winner = claims.get(`${scope} ${input}`)?.[0];
                return !winner || winner === id
                    ? []
                    : [
                        {
                            input,
                            by: splitCommandKey(host, inner, bindingKey(host, inner, winner)),
                        },
                    ];
            }),
            labels: [...current],
        };
    });
    return commands;
}
/**
 * A command's `when` as the player refuses it (`conditions.rs`
 * `Conditions::parse`): a position or time condition is a trigger's.
 */
function commandWhenChecked(when) {
    if (!when || typeof when !== "object")
        return;
    for (const [name, condition] of Object.entries(when))
        if (condition && readsPositionOrTime(condition))
            throw new HostError("invalid", `${name}: a position or time condition is for a trigger (plugin.trigger), not a command's state`);
}
/** A command's state as the player shows it: its conditions evaluated. */
export function commandShown(host, _inner, sent, when) {
    if (!when)
        return sent;
    // As the player: the same facts as a trigger's (next and previous are
    // the flags merged into the source state).
    const facts = conditionFacts(host);
    const shown = { ...sent };
    if (when.enabled) {
        shown.enabled = evaluate(when.enabled, facts);
        if (shown.enabled && !shown.busy)
            shown.reason = null;
    }
    if (when.checked)
        shown.checked = evaluate(when.checked, facts);
    return shown;
}
/** Implements `TestHost.press`. */
export async function press(host, inner, binding, options = {}) {
    const claims = bindingClaims(host, inner);
    const ids = [
        ...(options.panel ? (claims.get(`panel ${binding}`) ?? []) : []),
        ...(claims.get(`global ${binding}`) ?? []),
    ];
    if (!ids.length)
        throw new Error(`test host: nothing is bound to ${binding}`);
    const command = (id) => host.coreCommands.get(id) ?? host.command(id);
    const enabled = ids.find((id) => command(id).state.enabled);
    if (enabled !== undefined) {
        await command(enabled).run();
        return "ran";
    }
    // Like the player: only the first disabled command counts; without a
    // reason the key goes on to the focused control.
    const first = ids[0];
    const reason = host.commands.has(first)
        ? command(first).display.reason
        : command(first).state.reason;
    if (typeof reason === "string" && reason !== "") {
        host.osd.push(reason);
        return "reason";
    }
    return "passed";
}
/** Implements `TestHost.barButtons`. */
export function barButtons(host, _inner) {
    return [...host.commands]
        .filter(([, command]) => command.declaration.button !== undefined)
        .slice(0, BAR_BUTTON_LIMITS.perPlugin)
        .map(([id, command]) => {
        const button = command.declaration.button;
        const image = typeof button.icon !== "string";
        const reason = command.display.reason;
        const title = command.display.title.replace(/(…|\.\.\.)\s*$/, "");
        const enabled = command.state.enabled && !command.state.busy;
        return Object.freeze({
            command: id,
            icon: image
                ? String(button.icon.$vestraImage)
                : button.icon,
            image,
            order: button.order,
            enabled,
            checked: command.state.checked === true,
            notice: command.state.notice ?? null,
            tooltip: !enabled && reason ? `${title}\n${reason}` : title,
            async click() {
                const current = host.commands.get(id);
                if (current !== command)
                    throw new HostError("missing", `command ${id} is gone`);
                await current.run();
            },
        });
    });
}
/** The default handlers of this area's wire methods, by method name. */
export function commandsHandlers(host, inner) {
    return {
        "commands.register": (p) => {
            const id = String(p.id);
            // The player's checks, in its order (capabilities/commands.rs
            // `register`, then commands.rs `Registry::register`), with its codes
            // and messages.
            if (!Number.isInteger(p.revision) || Number(p.revision) <= 0)
                throw new HostError("invalid", "positive revision required");
            // The reason is checked (and shown) when it arrives.
            const reason = checkReason(host, inner, p.state);
            const notice = checkNotice(p.state);
            const declaration = p.declaration;
            const button = declaration.button;
            const maxOrder = BAR_BUTTON_LIMITS.maxOrder;
            // Player 0.5.10: a bar button is { icon, order }, its order 0–999,
            // its icon a name or an image of the plugin.
            if (button !== undefined && button !== null) {
                if (typeof button !== "object" ||
                    Array.isArray(button) ||
                    !Object.keys(button).every((key) => key === "icon" || key === "order"))
                    throw new HostError("invalid", "button is { icon, order }");
                const { icon, order } = button;
                if (!Number.isInteger(order) || +order < 0 || +order > maxOrder)
                    throw new HostError("invalid", `button order must be an integer 0–${maxOrder}`);
                if (typeof icon !== "string" && host.imagePath(icon) === null)
                    throw new HostError("invalid", "button icon is an icon name or an image from plugin.ui.image");
            }
            // Text values in the title and path are keyed by their English
            // rendering; the built-in menu ids (MENU_IDS) and the player's old
            // Chinese menu titles by the menus' keys.
            const title = menuTextKey(declaration.title);
            const declared = (declaration.path ?? []);
            if (!Array.isArray(declared))
                throw new HostError("invalid", "path is a list of menu texts");
            const keys = declared.map(menuTextKey);
            const menu = keys[0]?.startsWith("@") ? keys[0].slice(1) : null;
            if (menu !== null && !MENU_IDS.includes(menu))
                throw commandInvalid(`unknown menu id @${menu}; the built-in menus are ${MENU_IDS.map((known) => `@${known}`).join(", ")}`);
            if (menu !== null && keys.length < 2)
                throw commandInvalid(`menu id @${menu} needs an item after it`);
            const path = menuKeys(keys);
            // Player 0.7.6: the category, keyed like a menu text.
            const category = declaration.category === undefined || declaration.category === null
                ? null
                : menuTextKey(declaration.category);
            checkDeclaration(id, title, path, declaration, category);
            if (button !== undefined && button !== null) {
                if (path.length === 0)
                    throw commandInvalid("button needs a menu path: a bar button is also a menu item");
                const { icon } = button;
                if (typeof icon === "string" &&
                    !BAR_BUTTON_ICONS.includes(icon))
                    throw commandInvalid(`unknown button icon ${JSON.stringify(icon)}: a name of @vestra/icons.slint (${BAR_BUTTON_ICONS.join(", ")}) or an image from plugin.ui.image`);
            }
            // The binding table's `Table::canonical` (player 0.6.1): each binding
            // parsed, and each input once, compared parsed, before the reason,
            // conflicts and limits.
            const bindings = (declaration.bindings ?? []);
            const seen = new Set();
            for (const binding of bindings.map(String)) {
                let input;
                try {
                    input = canonical(binding);
                }
                catch (error) {
                    throw commandInvalid(error.message);
                }
                if (seen.has(input))
                    throw commandInvalid(`binding ${binding} is listed twice`);
                seen.add(input);
            }
            if (notice && (button === undefined || button === null))
                throw commandInvalid(NOTICE_NEEDS_BUTTON);
            if (reason !== null)
                commandText(reason, "reason", COMMAND_LIMITS.reasonBytes);
            if (host.commands.has(id))
                throw commandConflict("owner/localId already registered");
            // The player's own commands beside the core actions (host/actions.rs
            // `host_declarations`: Command Palette… and Quit in the menu,
            // Adjustments and Effects, Sidebar, Toggle Fullscreen and two more
            // outside it), which take part in conflicts and the total like any
            // other.
            const hostOnly = BUILTIN_COMMANDS.filter((row) => row.owner === "host" && !host.coreCommands.has(`host/${row.id}`));
            // A path may not repeat another command's (the player's own
            // included) nor be a submenu of one, or one of its submenus.
            if (path.length > 0)
                for (const existing of [
                    ...hostOnly.map((row) => row.path),
                    ...[...host.coreCommands.values()].map((command) => command.declaration.path),
                    ...[...host.commands.values()].map((command) => menuKeys((command.declaration.path ?? []).map(menuTextKey))),
                ]) {
                    const shared = Math.min(existing.length, path.length);
                    if (existing.length > 0 &&
                        existing.slice(0, shared).every((s, i) => s === path[i]))
                        throw commandConflict("menu path duplicates a command or collides with a leaf/group");
                }
            // The player's caps (COMMAND_LIMITS): the total counts all of the
            // player's own commands too.
            if (host.commands.size >= COMMAND_LIMITS.perPlugin ||
                host.commands.size + host.coreCommands.size + hostOnly.length >=
                    COMMAND_LIMITS.total)
                throw new HostError("limit", "command registry limit reached");
            commandWhenChecked(p.when);
            let sent = p.state;
            host.commands.set(id, {
                declaration,
                get display() {
                    return commandDisplay(host, inner, declaration.path ?? [], declaration.title, this.state.reason, declaration.category ?? null);
                },
                ...(p.when ? { when: p.when } : {}),
                get state() {
                    return commandShown(host, inner, sent, this.when);
                },
                set state(state) {
                    sent = state;
                },
                revision: Number(p.revision),
                async run() {
                    if (this.state.busy || !this.state.enabled)
                        throw new HostError("command", `${id} is ${this.state.busy ? "busy" : "disabled"}`);
                    host.emit("commands.execute", { id, revision: this.revision });
                    await host.settle();
                },
            });
            // The player pushes the new command's keys after the answer.
            queueMicrotask(() => keysChanged(host, inner));
            return { revision: 1 };
        },
        "commands.unregister": (p) => {
            if (!host.commands.delete(String(p.id)))
                throw new HostError("missing", `command ${p.id} is not registered`);
            queueMicrotask(() => keysChanged(host, inner));
        },
        // Player 0.7.6: the labels of the plugin's own commands.
        "commands.keys": () => {
            const now = commandKeys(host, inner);
            inner.keysSent = JSON.stringify(now.keys);
            return now;
        },
        "commands.update": (p) => {
            // The request itself, as the player reads it (capabilities/commands.rs
            // `parsed`): `invalid`.
            if (!Number.isInteger(p.revision) || Number(p.revision) <= 0)
                throw new HostError("invalid", "positive revision required");
            const reason = checkReason(host, inner, p.state);
            const notice = checkNotice(p.state);
            // The registry's refusals of an update (commands.rs `Registry::update`)
            // all come back as `command`; the test host's one plugin is owner 1.
            const command = host.commands.get(String(p.id));
            if (!command)
                throw new HostError("command", `command missing: owner 1 / ${p.id}`);
            if (Number(p.revision) <= command.revision)
                throw new HostError("command", `stale command revision ${p.revision}; current is ${command.revision}`);
            if (notice && !command.declaration.button)
                throw new HostError("command", `invalid command: ${NOTICE_NEEDS_BUTTON}`);
            if (reason !== null)
                try {
                    commandText(reason, "reason", COMMAND_LIMITS.reasonBytes);
                }
                catch (error) {
                    throw new HostError("command", error.message);
                }
            commandWhenChecked(p.when);
            command.revision = Number(p.revision);
            command.state = p.state;
            if (p.when)
                command.when = p.when;
            else
                delete command.when;
            return { revision: command.revision };
        },
        "bindings.list": () => bindingTable(host, inner),
        "bindings.set": (p) => {
            const key = `${p.plugin}/${p.command}`;
            const known = bindingRows(host, inner).some((c) => `${c.plugin}/${c.command}` === key);
            if (!known && !host.bindings.overlay.has(key))
                throw new HostError("missing", `no command ${key}`);
            host.bindings.overlay.set(key, [...p.inputs]);
            host.emit("bindings.changed", null);
            keysChanged(host, inner);
        },
        "bindings.reset": (p) => {
            if (p.plugin === undefined)
                host.bindings.overlay.clear();
            else
                host.bindings.overlay.delete(`${p.plugin}/${p.command}`);
            host.emit("bindings.changed", null);
            keysChanged(host, inner);
        },
    };
}
/// ---------------------------------------------------------------- built-in only: commands.run, palette.lead
/**
 * The player's refusal of a built-in-only request to any other plugin
 * (also `app.openWindow`, ./services.ts).
 */
export function builtinOnly(host) {
    if (!host.builtin)
        throw new HostError("builtin-only", "this is for built-in plugins only");
}
/** The palette's rows: the player's core commands and the plugin's own. */
function rows(host) {
    return [
        ...[...host.coreCommands].map(([id, command]) => ({
            global: id,
            local: id,
            owner: "host",
            command,
        })),
        ...[...host.commands].map(([id, command]) => ({
            global: `${host.manifestId}/${id}`,
            local: id,
            owner: "plugin",
            command,
        })),
    ].filter(({ command }) => 
    // As the palette: no panel-only command, no disabled one without a reason.
    command.declaration.focus !== "panel" &&
        (command.state.enabled || !!command.display.reason));
}
/** A row as `commands.list` writes it (capabilities/commands_run.rs `listed`). */
function listed(host, inner, row) {
    const { declaration, display, state } = row.command;
    const builtin = row.owner === "host" || host.builtin;
    const plugin = row.owner === "host" ? "Vestra Player" : host.manifestId;
    const keys = declaration.path ?? [];
    const parent = display.path.slice(0, -1);
    const declared = declaration.category ?? null;
    const category = declared !== null
        ? (display.category ?? menuTextKey(declared))
        : parent.length
            ? parent.join(" ▸ ")
            : plugin;
    const categoryKey = declared !== null
        ? menuTextKey(declared)
        : parent.length
            ? keys.slice(0, -1).map(menuTextKey).join(" ▸ ")
            : row.owner === "host"
                ? plugin
                : host.manifestId;
    const home = declaration.home ? host.commands.get(declaration.home) : null;
    const place = home
        ? home.display.title.replace(/…$/, "")
        : !display.path.length
            ? ""
            : declared === null || !parent.length
                ? "Menu"
                : `${parent.join(" ▸ ")} ▸`;
    // The built-in menu's key, as the player's `path_keys`: the whole path
    // normalized (`@settings` and the old title `设置` are `Settings`).
    const root = menuKeys(keys.map(menuTextKey))[0];
    return {
        id: row.global,
        label: `${category}: ${display.title}`,
        labelSource: `${categoryKey}: ${menuTextKey(declaration.title)}`,
        title: display.title,
        category,
        path: display.path,
        place,
        keys: commandKeys(host, inner).keys[row.local] ?? [],
        plugin,
        builtin,
        enabled: state.enabled,
        checkable: state.checked !== null,
        radio: declaration.radio,
        group: declaration.group,
        busy: state.busy,
        // Asks first: not built in, destructive, the player's Close and Quit,
        // the built-in Settings and Reset menus (capabilities/commands_run.rs
        // `dangerous`).
        dangerous: !builtin ||
            declaration.destructive === true ||
            row.global === "host/stop" ||
            row.global === "host/quit" ||
            root === "Settings" ||
            root === "Reset",
        ...(state.checked === null ? {} : { checked: state.checked }),
        ...(!state.enabled && display.reason ? { reason: display.reason } : {}),
    };
}
/**
 * `palette.lead.set` texts: at most this many characters each
 * (`PALETTE_LEAD_LIMITS`). `status.text` is a working status's; an end
 * state's may be longer (`statusEndText`, since 1.8.0).
 */
const LEAD_TEXTS = {
    title: PALETTE_LEAD_LIMITS.title,
    placeholder: PALETTE_LEAD_LIMITS.placeholder,
    empty: PALETTE_LEAD_LIMITS.empty,
    note: PALETTE_LEAD_LIMITS.note,
    "status.text": PALETTE_LEAD_LIMITS.statusText,
    "status.note": PALETTE_LEAD_LIMITS.statusNote,
};
/** `palette.lead.set`'s `status.state` (absent or null: `working`). */
const LEAD_STATES = PALETTE_LEAD_STATES;
/** The default handlers of `commands.run` and `palette.lead`. */
export function builtinHandlers(host, inner) {
    return {
        "commands.list": () => {
            builtinOnly(host);
            const commands = rows(host).map((row) => listed(host, inner, row));
            // The revision changes with the table.
            const text = JSON.stringify(commands);
            if (text !== inner.listed.text)
                inner.listed = { text, revision: inner.listed.revision + 1 };
            return { revision: inner.listed.revision, commands };
        },
        "commands.run": async (p) => {
            builtinOnly(host);
            // The player's order: the ticket given, step and of, the command,
            // then the ticket's count and rates, then the alert.
            if (p.ticket === undefined || p.ticket === null)
                throw new HostError("ticket", "commands.run needs the ticket of a palette.lead event");
            const whole = (value) => Number.isInteger(value) && Number(value) >= 1 && Number(value) <= 99;
            if ((p.step === undefined) !== (p.of === undefined) ||
                (p.step !== undefined &&
                    (!whole(p.step) || !whole(p.of) || Number(p.step) > Number(p.of))))
                throw new HostError("invalid", "step and of go together, step ≤ of");
            // The rest of the plan: its shape, then (after the command) each id.
            const then = p.then === undefined || p.then === null ? null : p.then;
            if (then !== null) {
                const problem = thenProblem(then);
                if (problem)
                    throw new HostError("invalid", problem);
            }
            const table = rows(host);
            const find = (id) => {
                // The player lists its palette command (a test host does not).
                if (id === "host/palette")
                    throw new HostError("invalid", "the command palette is not run this way");
                const row = table.find((each) => each.global === id);
                if (!row)
                    throw new HostError("missing", `no command ${id}`);
                return row;
            };
            const id = String(p.id);
            const row = find(id);
            const item = listed(host, inner, row);
            if (!item.enabled)
                throw new HostError("disabled", item.reason ?? `${item.label} is disabled`);
            if (item.busy)
                throw new HostError("busy", `${item.label} is busy`);
            // Listed now; enabled and busy are checked when each runs.
            const planned = (then ?? []).map((each) => listed(host, inner, find(each)));
            const now = Date.now();
            const ticket = inner.tickets.get(String(p.ticket));
            if (!ticket || now - ticket.last > 120_000) {
                inner.tickets.delete(String(p.ticket));
                throw new HostError("ticket", "no live ticket");
            }
            inner.runs = inner.runs.filter((at) => now - at < 60_000);
            ticket.runs = ticket.runs.filter((at) => now - at < 1000);
            if (ticket.count >= 30)
                throw new HostError("limit", "a ticket runs at most 30 commands");
            if (ticket.runs.length >= 4)
                throw new HostError("limit", "at most 4 commands a second");
            if (inner.runs.length >= 120)
                throw new HostError("limit", "at most 120 commands a minute");
            ticket.count++;
            ticket.runs.push(now);
            ticket.last = now;
            inner.runs.push(now);
            // Whether to ask: a new plan (`then`) is judged whole and replaces the
            // rest of an earlier one; a run left in the approved plan uses up one
            // entry and does not ask; anything else is judged on its own.
            let asks;
            if (then !== null) {
                ticket.plan = null;
                asks = [item, ...planned].some((each) => each.dangerous);
            }
            else {
                const at = ticket.plan?.indexOf(id) ?? -1;
                if (at >= 0)
                    ticket.plan.splice(at, 1);
                asks = at < 0 && item.dangerous;
            }
            // The player's own question, answered like the plugin's alerts: Run
            // (`confirmed`), Run with "Don't ask again" (`confirmed` and
            // `checked`: every command a test host lists is built in, so there
            // is nothing to remember), or Don't Run.
            if (asks) {
                const answer = host.dialogAnswers.shift();
                if (answer === undefined || answer === null || Array.isArray(answer))
                    throw new Error("test host: no confirm answer queued for commands.run");
                if (!answer.confirmed)
                    return { ran: false, declined: true };
                if (then !== null)
                    ticket.plan = [...then];
            }
            // The OSD line naming the caller and the command.
            const step = p.step === undefined ? "" : ` · ${p.step}/${p.of}`;
            host.osd.push(`${host.manifestId}${step} · ${item.label}`);
            if (row.owner === "host")
                await host.request("host.run", { action: id.slice("host/".length) });
            else
                host.emit("commands.execute", {
                    id: row.local,
                    revision: row.command.revision,
                });
            return { ran: true };
        },
        "palette.lead.set": (p) => {
            builtinOnly(host);
            const status = p.status;
            // An end state's text may fill the strip's two lines (1.8.0). Any
            // other state, a wrong one included, has the working limit: the
            // checks keep their order (texts, icon, state).
            const end = typeof status?.state === "string" &&
                status.state !== "working" &&
                LEAD_STATES.includes(status.state);
            for (const [name, limit] of Object.entries(LEAD_TEXTS)) {
                const max = end && name === "status.text"
                    ? PALETTE_LEAD_LIMITS.statusEndText
                    : limit;
                const [first, second] = name.split(".");
                const value = second
                    ? p[first]?.[second]
                    : p[first];
                if (value === undefined || value === null) {
                    if (name === "title" || (name === "status.text" && p.status))
                        throw new HostError("invalid", `${name} is required`);
                    continue;
                }
                // Counted as shown, as the player counts it: translated with the
                // plugin's catalog, a text value rendered with its arguments.
                const shown = declaredText(host, inner, value, name);
                const length = [...shown].length;
                if (length < 1 || length > max || /[\0\n\r]/.test(shown))
                    throw new HostError("invalid", `${name} must be 1–${max} characters on one line`);
            }
            if (typeof p.icon !== "string" && host.imagePath(p.icon) === null)
                throw new HostError("invalid", "icon is an icon name or an image");
            const state = p.status
                ?.state;
            if (state !== undefined &&
                state !== null &&
                !LEAD_STATES.includes(state))
                throw new HostError("invalid", `status.state is one of ${LEAD_STATES.join(", ")}`);
            // The strip's own text (1.8.0), checked last: for a working status
            // only, then as a text of the strip's one line.
            const strip = status?.strip;
            if (strip !== undefined && strip !== null) {
                if (end)
                    throw new HostError("invalid", "status.strip is for a working status");
                const shown = declaredText(host, inner, strip, "status.strip");
                const length = [...shown].length;
                if (length < 1 ||
                    length > PALETTE_LEAD_LIMITS.statusStrip ||
                    /[\0\n\r]/.test(shown))
                    throw new HostError("invalid", `status.strip must be 1–${PALETTE_LEAD_LIMITS.statusStrip} characters on one line`);
            }
            host.paletteLead = { ...p };
        },
        "palette.lead.clear": () => {
            builtinOnly(host);
            host.paletteLead = null;
        },
        "palette.lead.done": (p) => {
            builtinOnly(host);
            inner.tickets.delete(String(p.ticket));
        },
    };
}
/** Implements `TestHost.runPaletteLead`. */
export async function runPaletteLead(host, inner, query, options) {
    if (!host.paletteLead)
        throw new Error("test host: no palette lead is set");
    // One request at a time: the plugin's earlier tickets end.
    inner.tickets.clear();
    const ticket = `ticket-${++inner.next.ticket}`;
    inner.tickets.set(ticket, {
        count: 0,
        runs: [],
        last: Date.now(),
        plan: null,
    });
    host.emit("palette.lead", {
        query,
        keep: options.keep ?? false,
        ticket,
        status: options.status ?? false,
    });
    await host.settle();
    return ticket;
}
