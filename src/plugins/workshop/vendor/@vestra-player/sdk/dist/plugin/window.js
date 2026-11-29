/** The main window (`plugin.window`) and the player's own facts (`plugin.app`). */
import { failure } from "./errors.js";
const view = (facts) => Object.freeze({
    fullscreen: facts.fullscreen === true,
    // Players before 0.6.3 do not send it; never maximized in fullscreen.
    maximized: facts.maximized === true && facts.fullscreen !== true,
    videoArea: Object.freeze({
        width: Number(facts.videoArea?.width ?? 0),
        height: Number(facts.videoArea?.height ?? 0),
    }),
    pictureInPicture: Object.freeze({
        supported: facts.pictureInPicture?.supported === true,
        active: facts.pictureInPicture?.active === true,
    }),
});
/**
 * One per plugin: read before activation, then kept current from
 * `window.state` events while something holds them (`onChange`, a
 * `window.state` listener), from `window.changed`, and after this
 * plugin's own changes.
 */
export class WindowService {
    #runtime;
    state = view({
        fullscreen: false,
        videoArea: { width: 0, height: 0 },
    });
    #listeners = new Set();
    #reading = false;
    #again = false;
    #started = false;
    constructor(runtime) {
        this.#runtime = runtime;
    }
    async init() {
        await this.read();
    }
    /**
     * Follow `window.state` events once the plugin uses `plugin.window` (the
     * shell sends one per layout change, so plugins that never look at the
     * window do not receive them).
     */
    start() {
        if (this.#started)
            return;
        this.#started = true;
        // A mirror: a plugin listens through `watch` and bindings.
        this.#runtime.on("window.state", (data) => {
            const facts = data;
            // The event carries the facts; anything else is read again.
            if (typeof facts?.fullscreen === "boolean" && facts.videoArea)
                this.accept(facts);
            else
                void this.read();
        }, "held", true);
        void this.read();
    }
    /** The palette, as the `window.state` reply carried it (`plugin.appearance`). */
    appearance;
    /** The saved interface language, as the reply carried it (`plugin.appearance.language`). */
    language;
    accept(facts) {
        if (facts.appearance)
            this.appearance = facts.appearance;
        if (facts.language)
            this.language = facts.language;
        const next = view(facts);
        if (JSON.stringify(next) === JSON.stringify(this.state))
            return;
        this.state = next;
        for (const listener of [...this.#listeners])
            listener(next);
        this.#runtime.invalidate();
    }
    async read() {
        if (this.#reading) {
            this.#again = true;
            return;
        }
        this.#reading = true;
        try {
            do {
                this.#again = false;
                const facts = await this.#runtime.host.window.state().catch(() => null);
                if (facts)
                    this.accept(facts);
            } while (this.#again);
        }
        finally {
            this.#reading = false;
        }
    }
    watch(listener) {
        this.#listeners.add(listener);
        const held = this.#runtime.hold("window.state");
        return {
            dispose: async () => {
                this.#listeners.delete(listener);
                await held.dispose();
            },
        };
    }
}
/**
 * `window.changed`'s data as the listener gets it (`ScopeImpl.fact`,
 * SDK 1.11.0): the copy takes the facts first, so `plugin.window.state`
 * holds them when the listener runs.
 */
export function windowChanged(runtime, data) {
    const facts = data;
    windowOf(runtime).accept(facts);
    return view(facts);
}
export const windowOf = (runtime) => runtime.service("window", () => new WindowService(runtime));
export function mainWindow(scope) {
    const service = () => windowOf(scope.runtime);
    const host = () => scope.runtime.host.window;
    return {
        get state() {
            service().start();
            scope.runtime.reading("window.state");
            return service().state;
        },
        onChange(listener) {
            service().start();
            const watch = service().watch((state) => scope.run(listener, state));
            return scope.add({
                dispose: async () => {
                    scope.forget(watch);
                    await watch.dispose();
                },
            });
        },
        async setVideoArea(size) {
            const { width, height } = size ?? {};
            if (![width, height].every((v) => Number.isFinite(v) && v >= 1 && v <= 16384))
                throw failure("invalid", "width and height must be 1–16384");
            const applied = await host().setVideoArea(width, height);
            await service().read();
            return {
                width: applied.width,
                height: applied.height,
                clamped: applied.clamped,
            };
        },
        async setAlwaysOnTop(onTop) {
            if (typeof onTop !== "boolean")
                throw failure("invalid", "onTop must be a boolean");
            await host().setAlwaysOnTop(onTop);
        },
        async setCursorAutoHide(mode) {
            if (mode !== "fullscreen" && mode !== "playing")
                throw failure("invalid", 'mode is "fullscreen" or "playing"');
            await host().setCursorAutoHide(mode);
        },
        async setPictureInPicture(on) {
            if (typeof on !== "boolean")
                throw failure("invalid", "on must be a boolean");
            await host().setPictureInPicture(on);
            await service().read();
        },
        async setMaximized(maximized) {
            if (typeof maximized !== "boolean")
                throw failure("invalid", "maximized must be a boolean");
            await host().setMaximized(maximized);
        },
        async setMinimized(minimized) {
            if (typeof minimized !== "boolean")
                throw failure("invalid", "minimized must be a boolean");
            await host().setMinimized(minimized);
        },
    };
}
