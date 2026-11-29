import type { Host } from "./commands.ts";
import type { PluginInfo } from "./packages.ts";
import type { MediaCapture } from "./snapshots.ts";
import type { FileResolverOptions, Resolver } from "./sources.ts";
import type { View } from "./ui-content.ts";
import type { App, Scope } from "./base.ts";
import type { Subtitles } from "./subtitles.ts";
import type { Disposable, PluginError, WindowState } from "./base.ts";
import type { SubtitlesState } from "./subtitles.ts";
import type { LayoutPosition } from "./ui-layout.ts";
import type { Bindable } from "./commands.ts";
import type { Text } from "./ui-locale.ts";
import type { CommandKeys } from "../../commands.ts";
import type { SourceState } from "../../source.ts";
import type { PackageInfo, WindowFacts, WireMotionState, WireTimeline, WireUpscalingState } from "../../wire.ts";
/**
 * What a timeline mark stands for; readers choose colours by it.
 *
 * @since 1.0.0
 * @category Playback
 */
export type MarkKind = "chapter" | "bookmark" | "marker";
/**
 * One mark on the seek bar.
 *
 * @since 1.0.0
 * @category Playback
 */
export interface TimelineMark {
    /** Seconds from the start. */
    readonly time: number;
    /** The mark's kind. */
    readonly kind: MarkKind;
    /** Label, `null` without one. */
    readonly title: string | null;
    /** The manifest id of the plugin that published it. */
    readonly plugin: string;
}
/**
 * How a timeline range is drawn; readers choose colours by it.
 *
 * - `"selection"`: a span the user picked to act on, such as a clip to
 *   export. The player's seek bar draws it in the accent colour.
 * - `"region"`: a part of the media the plugin describes, such as an intro
 *   or a chapter's span. Drawn dimmer, under selections.
 *
 * @since 1.6.9
 * @category Playback
 */
export type RangeStyle = "selection" | "region";
/**
 * One range on the seek bar.
 *
 * @since 1.6.9
 * @category Playback
 */
export interface TimelineRange {
    /** Seconds from the start. */
    readonly start: number;
    /** Seconds from the start, after `start`. */
    readonly end: number;
    /** How it is drawn. */
    readonly style: RangeStyle;
    /** Label, `null` without one. */
    readonly title: string | null;
    /** The manifest id of the plugin that published it. */
    readonly plugin: string;
}
/**
 * This plugin's own marks; disposing it removes them.
 *
 * @remarks
 * This plugin's marks on the seek bar, from {@link Timeline.layer}. `set`
 * replaces the whole layer and never throws: the newest write wins, and a
 * refused one is reported to `onError`. Disposing the layer, its scope or
 * stopping the plugin removes the marks.
 *
 * @example Clear the plugin's marks
 * The plugin's marks disappear from the seek bar while it keeps its
 * layer for later. An empty list clears the layer; other plugins' marks
 * stay.
 * ```ts
 * plugin.timeline.layer().set([]);
 * ```
 *
 * @since 1.0.0
 * @category Playback
 */
export interface TimelineLayer extends Disposable {
    /**
     * Replace the layer (last write wins; `[]` clears it). At most 1000 marks,
     * titles ≤ 100 characters, times within the media. Failures go to `onError`;
     * with `ifCurrent`, a write for another source is dropped silently. A title
     * is data (a chapter's or bookmark's own name), or a {@link Text} the player
     * translates (`text("Chapter {}", [n])`); other plugins read the shown
     * string.
     *
     * @example Show the file's bookmarks on the timeline
     * Bookmark marks appear on the seek bar at their times, titled with the
     * user's notes. `set` replaces this plugin's whole layer; with `ifCurrent`
     * the player drops the write if another file opened since `seen` was
     * read, so bookmarks of the previous file never land on the new one.
     * ```ts
     * declare const bookmarks: { time: number; note: string }[];
     * // ---cut---
     * const layer = plugin.timeline.layer();
     * const seen = plugin.player.state; // the file the bookmarks belong to
     * layer.set(
     *   bookmarks.map((b) => ({ time: b.time, kind: "bookmark", title: b.note })),
     *   { ifCurrent: seen },
     * );
     * ```
     *
     * @since 1.0.0
     */
    set(marks: {
        time: number;
        kind: MarkKind;
        title?: string | Text;
    }[], options?: {
        ifCurrent?: PlayerState;
    }): void;
    /**
     * Replace the layer's ranges (last write wins; `[]` clears them), spans of
     * the media drawn on the seek bar. The marks and the ranges of a layer are
     * replaced on their own: `set` keeps the ranges and `setRanges` keeps the
     * marks. Disposing the layer, its scope or stopping the plugin removes both,
     * and a new source clears every layer.
     *
     * At most 1000 ranges (`TIMELINE_LIMITS.ranges`), `0 ≤ start < end`, `end`
     * within the media while its duration is known, titles ≤ 100 characters.
     * Ranges may overlap. Failures go to `onError`; with `ifCurrent`, a
     * write for another source is dropped silently. A title is data or a
     * {@link Text} the player translates, as in `set`.
     *
     * @example Show the clip range on the seek bar while a panel is open
     * The span the user picked shows on the seek bar in the accent colour
     * while the plugin's tab is showing, and goes when it is not. Two point
     * marks would show the ends but not the span between them.
     * ```ts
     * declare const panel: Panel;
     * declare const clip: { start: number; end: number };
     * // ---cut---
     * const layer = plugin.timeline.layer();
     * // Only while the tab is on screen; [] takes the range away.
     * const show = () =>
     *   layer.setRanges(
     *     panel.state?.effective
     *       ? [{ start: clip.start, end: clip.end, style: "selection", title: "Clip" }]
     *       : [],
     *     { ifCurrent: plugin.player.state },
     *   );
     * panel.onChange(show);
     * ```
     *
     * @since 1.6.9
     */
    setRanges(ranges: {
        start: number;
        end: number;
        style: RangeStyle;
        title?: string | Text;
    }[], options?: {
        ifCurrent?: PlayerState;
    }): void;
}
/**
 * `plugin.timeline`: marks on the seek bar. Every plugin publishes one
 * layer; the player merges them. A new source clears every layer.
 *
 * @remarks
 * Marks on the player's seek bar: chapters, bookmarks, loop points. Each
 * plugin publishes one layer with {@link Timeline.layer}; the player merges
 * the layers by time and shows them. A new source clears every layer, so a
 * plugin publishes again for each file. `marks` is the merged list, which
 * any plugin can read. To run code when they change, listen with
 * `plugin.player.on("timeline.changed", …)`: `marks` and `ranges` already
 * hold the event's lists when the listener runs, and follow the player
 * while it listens.
 *
 *
 * @example Count the chapter marks other plugins published
 * The plugin reads how many chapter marks the seek bar shows, whoever
 * published them. `marks` is the merged list of every layer, sorted by
 * time, with each mark's `plugin`.
 * ```ts
 * const chapters = plugin.timeline.marks.filter((mark) => mark.kind === "chapter");
 * await plugin.osd.show("{} chapters", [chapters.length]);
 * ```
 *
 * @since 1.0.0
 * @category Playback
 */
export interface Timeline {
    /** Every layer merged, by time. Empty on a new source. */
    readonly marks: readonly TimelineMark[];
    /**
     * Every layer's ranges merged, by start. Empty on a new
     * source. Kept current like `marks` (while a `timeline.changed` listener
     * exists): read it in a {@link View.bind} function and the view follows it.
     *
     * @example Draw the published ranges in a seek bar of your own
     * A bottom bar draws a band for every range on the seek bar, whoever
     * published it, as fractions of the duration.
     * ```ts
     * declare const bar: View;
     * // ---cut---
     * bar.bind(() => {
     *   // Reading `ranges` here runs the binding again when they change.
     *   const duration = plugin.player.state.duration ?? 0;
     *   return {
     *     ranges: duration
     *       ? plugin.timeline.ranges.map((range) => ({
     *           from: range.start / duration,
     *           to: range.end / duration,
     *           selection: range.style === "selection",
     *         }))
     *       : [],
     *   };
     * });
     * ```
     *
     * @since 1.6.9
     */
    readonly ranges: readonly TimelineRange[];
    /**
     * This plugin's layer (`timeline.marks`); a second call throws.
     *
     * @example Publish this plugin's marks
     * The plugin gets its one layer and puts two chapter marks on the seek
     * bar. Calling `layer()` again while the first layer is not disposed
     * throws; disposing the layer removes the
     * marks.
     * ```ts
     * const layer = plugin.timeline.layer();
     * layer.set([
     *   { time: 0, kind: "chapter", title: "Intro" },
     *   { time: 95, kind: "chapter", title: "Part 1" }, // seconds
     * ]);
     * ```
     *
     * @since 1.0.0
     */
    layer(): TimelineLayer;
}
/**
 * One audio track of the current media ({@link PlayerState.audioTracks}).
 *
 * @since 1.0.0
 * @category Playback
 */
export interface AudioTrack {
    /** The backend's track id; pass it to {@link Player.selectAudioTrack}. */
    id: number;
    /** The track is playing. */
    selected: boolean;
    /** True for an external track; such tracks cannot be exported. */
    external: boolean;
    /** False when the track is not inside the source container. */
    exportable: boolean;
    /** Codec name, `null` when unknown. */
    codec: string | null;
    /** Track title, `null` when unknown. */
    title: string | null;
    /** Language tag, `null` when unknown. */
    language: string | null;
    /**
     * The container stream number (`ffmpeg -map 0:<n>`) of an embedded track,
     * when the player can vouch for it; `null` for external tracks and when
     * the player cannot tell, as for a subtitle track. The SDK always sets
     * it; it is optional only so that an `AudioTrack` written out in full
     * before 1.10.0 (a test's fixture) still type-checks.
     *
     * @since 1.10.0
     */
    streamIndex?: number | null;
}
/**
 * An immutable view of the player. Keep one to make a later call conditional on it.
 *
 * Without an open {@link Player.stream}, {@link Player.state} only updates
 * at start, after this plugin's own operations and with the state an event
 * carries.
 *
 * @see {@link Player.state}, [Control playback](../../../docs/guides/control-playback.md)
 * @since 1.0.0
 * @category Playback
 */
export interface PlayerState {
    /** Changes every time a source is opened, even the same file again. */
    readonly sourceId: number;
    /** `stream` for a generated source ({@link Player.openStream}). */
    readonly kind: "media" | "stream";
    /** The source's life cycle. */
    readonly phase: "empty" | "loading" | "ready" | "ended" | "error";
    /**
     * Path or URL; `null` when empty. A generated stream started with
     * {@link Player.openStream} has the opaque `producer://<n>` (do not parse
     * it); one a file resolver generates ({@link FileResolverOptions}) keeps
     * the path that was opened. Tell streams apart by `kind`, not by `source`.
     */
    readonly source: string | null;
    /** Playback is paused. */
    readonly paused: boolean;
    /** Seconds, `null` without media. */
    readonly position: number | null;
    /** Seconds, `null` when unknown (live streams). */
    readonly duration: number | null;
    /** Playback speed (1 = normal). */
    readonly rate: number;
    /** Device volume 0–200. */
    readonly volume: number;
    /** Device output is muted. */
    readonly muted: boolean;
    /** Why the last playthrough stopped. */
    readonly endReason: "natural" | "stopped" | "replaced" | "unknown" | null;
    /** Load failure text when `phase` is `error`. */
    readonly error: string | null;
    /** Which controls the current source allows. */
    readonly can: {
        /** {@link Player.setPaused}. */
        pause: boolean;
        /** {@link Player.seek} and {@link Player.scrub}. */
        seek: boolean;
        /** {@link Player.setRate}. */
        rate: boolean;
        /** {@link Player.restart}. */
        restart: boolean;
        /** {@link Player.close}. */
        close: boolean;
        /** {@link MediaCapture.capture}. */
        snapshot: boolean;
        /** A sequence provider exists and can go forward / back (`player.next()`). */
        next: boolean;
        /** A sequence provider exists and can go back (`player.previous()`). */
        previous: boolean;
    };
    /** The media's audio tracks; `null` before they are known. */
    readonly audioTracks: AudioTrack[] | null;
    /**
     * The A-B loop (`setLoop`) as requested; `count` null = endless. Cleared by
     * a new source. The SDK always sets it (`null` = no loop); it is optional
     * only so hand-written test states without it still type-check.
     */
    readonly loop?: {
        /** Loop start, seconds. */
        a: number;
        /** Loop end, seconds. */
        b: number;
        /** Requested repetitions (not the remaining ones); `null` = endless. */
        count: number | null;
    } | null;
    /**
     * The output device `setAudioDevice` asked for and the one in use (`null`
     * = system default). Always set by the SDK; optional for the same reason
     * as `loop`.
     */
    readonly audioOutput?: {
        /** The device id asked for, `null` = system default. */
        requested: string | null;
        /** The device in use, `null` = system default. */
        active: string | null;
    };
}
/**
 * An audio output device (`player.audioDevices`).
 *
 * @since 1.0.0
 * @category Playback
 */
export interface AudioDevice {
    /** Stable id to pass to `setAudioDevice` (e.g. `coreaudio/<UID>`). */
    id: string;
    /** What the system calls it. */
    name: string;
}
/**
 * One chapter of the current media.
 *
 * @since 1.0.0
 * @category Playback
 */
export interface Chapter {
    /** Chapter title, `null` without one. */
    title: string | null;
    /** Seconds. */
    start: number;
}
/**
 * Controls act on the current state by default. While a
 * {@link Player.stream} (or anything else that follows the source) keeps
 * `player.state` current, that is the state they act on; otherwise the SDK
 * reads the state first (calls made together share one read). If another
 * plugin or the user changed the source in between, the call fails with
 * code `stale` and nothing happens. Pass `ifCurrent` to pin the call to an
 * older snapshot instead (for example the state when a dialog opened); it
 * is sent as given.
 *
 * The SDK refreshes `player.state` after its own operations, so a plugin's
 * consecutive calls do not make each other stale. {@link Player.open} is
 * unconditional unless `ifCurrent` is given.
 *
 * @example Play the next file only if nothing else was opened
 * When the plugin's file ends, the next one starts, unless the user or
 * another plugin opened something in the meantime. `onEnd` passes the
 * state at the end; `open` with `ifCurrent: ended` is refused with `stale`
 * when the source changed after that state, so nothing is replaced.
 * ```ts
 * declare const media: Media;
 * declare const next: string;
 * // ---cut---
 * media.onEnd(async (ended) => {
 *   try {
 *     await plugin.player.open(next, { ifCurrent: ended });
 *   } catch (error) {
 *     // Someone opened another file: leave it playing.
 *     if ((error as PluginError).code !== "stale") throw error;
 *   }
 * });
 * ```
 *
 * @see [Control playback](../../../docs/guides/control-playback.md)
 * @since 1.0.0
 * @category Playback
 */
export interface Conditional {
    /** The state the call is conditional on; default: the current state (read first when no stream keeps `player.state` current). */
    ifCurrent?: PlayerState;
}
/**
 * A source this plugin opened.
 *
 * @remarks
 * A source this plugin opened with {@link Player.open}. It does not own
 * the source: the user or another plugin can replace it at any time, and
 * `current` then turns false. `ready` and `onEnd` follow the player's
 * events while they wait (each keeps the plugin running meanwhile, as a
 * listener does). Disposing the
 * scope that opened it does not close the media; call `close` for that.
 *
 * @example Open a file and say when it ends
 * The file opens and plays, and the OSD says "Finished" when it reaches its
 * end on its own. The handle belongs to this source: `onEnd` fires only
 * for a natural end of this media, not when someone opens another file.
 * ```ts
 * const media = await plugin.player.open("/Movies/clip.mp4");
 * media.onEnd(() => void plugin.osd.show("Finished")); // natural ends only
 * ```
 *
 * @since 1.0.0
 * @category Playback
 */
export interface Media {
    /** Still the player's source (a restart keeps it current). */
    readonly current: boolean;
    /**
     * Resolves when it is playing. Rejects with code `failed` (load error),
     * `replaced` (another source took over) or `ended`; with `AbortError` when
     * the signal aborts, after closing the media.
     *
     * @throws `failed` (rejects) The media could not be loaded.
     * @throws `replaced` (rejects) Another source took over first.
     * @throws `ended` (rejects) The media already played to the end.
     * @throws `aborted` (rejects) `signal` aborted (an `AbortError`); the media
     *   is closed.
     *
     * @example Wait at most ten seconds for a stream to start
     * A network stream gets ten seconds to start playing; otherwise it is
     * closed and the user is told. Aborting the signal makes `ready` reject
     * with an `AbortError` after closing the media.
     * ```ts
     * const media = await plugin.player.open("https://example.com/live.m3u8");
     * // The timeout's abort closes the media and rejects with an AbortError.
     * try {
     *   await media.ready({ signal: AbortSignal.timeout(10_000) });
     * } catch (error) {
     *   await plugin.osd.show("Not playing: {}", [(error as Error).message]);
     * }
     * ```
     *
     * @since 1.0.0
     */
    ready(options?: {
        signal?: AbortSignal;
    }): Promise<void>;
    /**
     * Called once each time a playthrough of this media ends naturally.
     *
     * @example Play the next file when this one ends
     * When the plugin's file ends naturally, the next one opens. The listener
     * gets the state at the end; passing it as `ifCurrent` makes the next
     * `open` fail with `stale` (and do nothing) if the user opened something
     * else in the meantime.
     * ```ts
     * declare const media: Media;
     * declare const next: string;
     * // ---cut---
     * media.onEnd((ended) =>
     *   plugin.player.open(next, { ifCurrent: ended }).catch((error: PluginError) => {
     *     if (error.code !== "stale") throw error; // the user opened something else
     *   }),
     * );
     * ```
     *
     * @since 1.0.0
     */
    onEnd(listener: (state: PlayerState) => void): Disposable;
    /**
     * Close it if it is still the player's source; otherwise do nothing.
     *
     * @example Close the preview the plugin opened
     * The plugin closes the preview it opened, but leaves alone anything the
     * user opened since. `close` acts only while this media is still the
     * player's source and does nothing otherwise.
     * ```ts
     * declare const preview: Media;
     * // ---cut---
     * await preview.close(); // a no-op when something else is playing now
     * ```
     *
     * @throws `disabled` (rejects) The plugin is stopping.
     * @since 1.0.0
     */
    close(): Promise<void>;
}
/**
 * A drag gesture: each seek is conditional on the previous one, latest value wins.
 * Any outside change (another plugin opens a file, the user pauses) ends
 * the gesture.
 *
 * @example Seek while the user drags a slider
 * The video follows the slider while it is dragged. `scrub()` starts a
 * gesture from the current state; each `seek` is conditional on the
 * previous one and only the newest target is sent while one is running,
 * so a fast drag does not queue seeks. A change from outside (another file,
 * the user pausing) ends the gesture and later seeks resolve `false`.
 * ```ts
 * declare const bar: Panel;
 * // ---cut---
 * let scrub: Scrub | null = null;
 * bar.on("dragStart", () => (scrub = plugin.player.scrub()));
 * // Latest value wins: superseded targets resolve false, not an error.
 * bar.on("dragMove", (seconds: number) => void scrub?.seek(seconds));
 * bar.on("dragEnd", () => scrub?.end());
 * ```
 *
 * @remarks
 * A drag gesture on a seek slider. Each `seek` is conditional on the
 * previous one and only the newest target is sent while a seek is
 * running, so a fast drag never queues seeks. Any outside change (another
 * file, the user pausing) ends the gesture: `active` turns false and later
 * seeks resolve `false`.
 *
 * @see [Keep a slider responsive while dragging](../../../docs/guides/slider.md)
 * @since 1.0.0
 * @category Playback
 */
export interface Scrub {
    /**
     * Seek within the gesture. Resolves `true` when this target was applied,
     * `false` when a newer target superseded it or the gesture ended. Rejects
     * on a host failure.
     *
     * `keyframes: true`: land on the last keyframe at or before `seconds` instead
     * of decoding up to that exact frame. The picture appears at once on any file
     * (tens of milliseconds instead of seconds on 4K video with keyframes far
     * apart), up to one keyframe interval before the target; the position the
     * player reports is the keyframe's. Use it when the user chose keyframe seeks
     * (the same switch as {@link Player.setStepSeek}), and the exact seek
     * otherwise. The player sends a repeated target of the same gesture only once
     * while the seek is still running (a click is a press and a release), but an
     * exact seek to the target of a keyframe seek is always sent. Omitted or
     * `false`: exact, as before.
     *
     * @example Scrub on keyframes for a fast picture
     * While dragging, the picture jumps to the nearest earlier keyframe at
     * once instead of decoding up to the exact frame. With `keyframes: true`
     * the player lands each target on the last keyframe at or before it; the
     * plugin follows the user's keyframe-seek setting.
     * ```ts
     * declare const bar: Panel;
     * declare const scrub: Scrub | null;
     * // ---cut---
     * const keyframes = true; // the plugin's own setting
     * bar.on("dragMove", (seconds: number) => void scrub?.seek(seconds, { keyframes }));
     * ```
     *
     * @throws `stale` (rejects) The source changed from outside while this
     *   seek was being sent (a superseded target or an ended gesture resolves
     *   `false` instead).
     * @throws `unsupported` (rejects) The source is a generated stream.
     * @throws `backend` (rejects) The player failed the seek.
     * @since 1.0.0
     */
    seek(seconds: number, options?: {
        keyframes?: boolean;
    }): Promise<boolean>;
    /** False once anyone else changed the source; later seeks are ignored. */
    readonly active: boolean;
    /**
     * End the gesture; later seeks resolve `false`.
     *
     * @example End the gesture when the user lets go
     * Releasing the slider ends the gesture, so a late `dragMove` cannot move
     * playback any more. After `end`, `seek` resolves `false` without doing
     * anything.
     * ```ts
     * declare const bar: Panel;
     * declare const scrub: Scrub;
     * // ---cut---
     * bar.on("dragEnd", () => scrub.end()); // later seeks resolve false
     * ```
     *
     * @since 1.0.0
     */
    end(): void;
}
/**
 * Frames a stream supplies on demand: RGBA pixels and 48 kHz stereo f32 PCM.
 *
 * Limits: the picture is exactly `width × height × 4` bytes and at most
 * 4 MiB (1280×720 fits, 1920×1080 does not: lower the resolution, the
 * player scales it). Every sample is finite and within −1…1; clamp your
 * own mix. A frame that breaks a limit ends the stream with `invalid`
 * (`openStream` rejects, or {@link Stream.onStop} gets the error).
 *
 * The SDK copies the frame once before `frame()` is called again, so you
 * may reuse the same buffers for every frame.
 *
 * @since 1.0.0
 * @category Playback
 */
export interface StreamFrame {
    /** `width × height × 4` bytes of RGBA, at most 4 MiB. */
    video: Uint8Array;
    /**
     * Interleaved stereo samples at 48 kHz for this frame's duration (an even
     * length, any number of frames; the SDK sends them in packets of at most
     * 4800). Each sample finite, −1…1.
     */
    audio: Float32Array;
}
/**
 * Options of {@link Player.openStream}.
 *
 * @see {@link Player.openStream}
 * @since 1.0.0
 * @category Playback
 */
export interface StreamOptions {
    /** Frame width in pixels. */
    width: number;
    /** Frame height in pixels. */
    height: number;
    /** Produce the next frame. Never called concurrently or while paused. */
    frame(): StreamFrame;
    /** Aborting stops the stream. */
    signal?: AbortSignal;
}
/**
 * `openStream` start-up timeouts: code `timeout` with the step that ran out
 * of time, the first buffers (`prefill`) or the host's activation.
 * Both limits are 10 seconds.
 *
 * @since 1.0.0
 * @category Playback
 */
export type StreamStartError = PluginError & {
    /** The start-up step that timed out. */
    stage: "prefill" | "activation";
};
/**
 * A generated source, from {@link Player.openStream}. Disposing it stops it.
 *
 * @remarks
 * A source whose frames this plugin generates, from
 * {@link Player.openStream}. The SDK pulls frames on the audio clock over
 * a local connection and handles prefill, activation and pausing; the plugin
 * only supplies `frame()`. A stream ends when the plugin stops it, when
 * another source replaces it or the user closes it (`onStop` with `null`),
 * or when it fails (`onStop` with the error).
 *
 * @example Stop the stream from a menu item
 * A menu item ends the plugin's generated stream and closes it as the
 * player's source. `stop` closes the source first and then the frame
 * connection, so the user never sees a playback error; `onStop` is not
 * called for the plugin's own stop.
 * ```ts
 * declare const stream: Stream;
 * // ---cut---
 * // Enabled while the stream produces frames.
 * plugin.commands.add({
 *   id: "stop-generator",
 *   path: ["@playback", "Stop generator"],
 *   enabled: () => stream.running,
 *   run: () => stream.stop(),
 * });
 * ```
 *
 * @see {@link Player.openStream}
 * @since 1.0.0
 * @category Playback
 */
export interface Stream extends Disposable {
    /** The stream is producing frames. */
    readonly running: boolean;
    /**
     * The stream stopped for a reason outside this plugin: `error` is null when
     * another source replaced it or the user closed it, otherwise the failure
     * (`stream` with the player's text, `invalid` for a bad frame, …). Not
     * called when the plugin itself stops it (`stop()`, `dispose()`,
     * deactivation): the promise of `stop()` is that notification.
     *
     * The player retires a stream's producer as soon as it is replaced or
     * closed; the SDK reads the player's state to tell that from a failure
     * (before 1.5.7 a replaced or closed stream could get `unavailable`
     * "producer absent"). Without `plugin.player.read()` a failure the SDK has not
     * seen yet is reported as null.
     *
     * @example Tell the user why the stream stopped
     * The OSD explains a failure, and nothing is said when the user simply
     * opened another file. The listener runs only for stops from outside the
     * plugin: `null` for a replacement or the user's close, an error (such as
     * `stream` with the player's text) for a failure.
     * ```ts
     * declare const stream: Stream;
     * // ---cut---
     * stream.onStop((error) => {
     *   if (error) void plugin.osd.show("Generator stopped: {}", [error.message]);
     * });
     * ```
     *
     * @since 1.0.0
     */
    onStop(listener: (error: PluginError | null) => void): Disposable;
    /**
     * Stop producing and close the stream if it is still the player's source.
     * The source closes first, then the frame connection, then the producer,
     * so stopping never shows as a playback failure. `dispose()` and
     * deactivation do the same.
     *
     * @throws Whatever code closing the player's source failed with (the
     *   frame connection and the producer are released either way). A
     *   stream that is no longer the source just resolves.
     *
     * @example Stop the stream when the plugin's window closes
     * Closing the generator window stops the stream it feeds. `stop` closes
     * the player's source if it is still this stream and then the frame
     * connection; it resolves once both are closed.
     * ```ts
     * declare const stream: Stream;
     * declare const generatorWindow: Window;
     * // ---cut---
     * generatorWindow.onClose(() => stream.stop());
     * ```
     *
     * @since 1.0.0
     */
    stop(): Promise<void>;
}
/**
 * The plugin that owns "next / previous" (a playlist).
 *
 * @see {@link Player.provideSequence}
 * @since 1.0.0
 * @category Playback
 */
export interface SequenceProvider {
    /** Go to the next item (called in the provider's scope). */
    next(): unknown;
    /** Go to the previous item. */
    previous(): unknown;
    /** Whether there is a next item; shown as `state.can.next`. */
    canNext: Bindable<boolean>;
    /** Whether there is a previous item; shown as `state.can.previous`. */
    canPrevious: Bindable<boolean>;
}
/**
 * What {@link Player.stats} reports. Every field is the backend's own value
 * (libmpv properties), `null` when it has none; nothing is converted.
 *
 * @see {@link Player.stats}
 * @since 1.0.0
 * @category Playback
 */
export interface PlaybackStats {
    /**
     * The rendering path: "libmpv · GPU 渲染（OpenGL）" (GPU on macOS, the
     * default there), "libmpv · GPU 渲染（Direct3D）" (GPU on Windows, when
     * turned on; version 0.5.14 and later) or "libmpv · 软件渲染" (software: Windows by
     * default, Linux, headless, fallback). The strings are the player's
     * display text in the interface language (shown here in Chinese).
     */
    backend: string;
    /** The playback session number. */
    session: number;
    /**
     * Frames the video renderer produced. Not all of them reach the screen: a
     * busy window shows only the newest one, so compare
     * {@link PlaybackStats.presentedFps | presentedFps}.
     */
    framesShown: number;
    /** Frames dropped by the backend (mpv), `null` when unknown. */
    framesDropped: number | null;
    /**
     * New video frames the player window showed per second over the last
     * second, measured by the player itself: draws of the main window that put
     * a new picture on screen. Lower than `video.fps` when frames are lost
     * after decoding and rendering (the window could not keep up with the
     * source, or the display refreshes slower); `0` while paused. `null` when
     * the player cannot measure it (no window, the first second).
     *
     * @player 0.5.1
     * @since 1.5.15
     */
    presentedFps: number | null;
    /** Every field is the backend's own value, `null` when it has none. */
    video: {
        /** Codec name. */
        codec: string | null;
        /** Coded width. */
        width: number | null;
        /** Coded height. */
        height: number | null;
        /** Frames per second (after a `frameBlend` node: the output rate; motion smoothing's doubling is not counted). */
        fps: number | null;
        /** Short decoder name, e.g. "h264". */
        decoder: string | null;
        /** e.g. "yuv420p". */
        pixelFormat: string | null;
        /** Colour matrix, e.g. "bt.709". */
        colorspace: string | null;
        /** Size after aspect correction and filters. */
        displayWidth: number | null;
        /** Size after aspect correction and filters. */
        displayHeight: number | null;
        /** Measured display refresh; only with display-synced output (usually null). */
        displayFps: number | null;
        /** Bits per second, updated per keyframe. */
        bitrate: number | null;
        /** Hardware decoder in use, e.g. "videotoolbox", "d3d11va-copy"; "no" = software decoding. */
        hwdec: string | null;
        /**
         * How the video is decoded, from `hwdec`: `"hardware"` (the method is in
         * `hwdec`) or `"software"`; `null` before a decoder runs.
         *
         * @since 1.5.15 (with older players the SDK derives it from `hwdec`)
         */
        decoding: "hardware" | "software" | null;
        /** Transfer characteristic as mpv names it, e.g. "bt.1886", "pq", "hlg". */
        transfer: string | null;
    } | null;
    /** `null` without audio. */
    audio: {
        /** Codec name. */
        codec: string | null;
        /** Hz. */
        sampleRate: number | null;
        /** Channel count. */
        channels: number | null;
        /** Short decoder name, e.g. "aac". */
        decoder: string | null;
        /** Sample format, e.g. "floatp". */
        format: string | null;
        /** Readable layout, e.g. "stereo", "5.1(side)". */
        channelLayout: string | null;
        /** Bits per second. */
        bitrate: number | null;
    } | null;
    /** Last audio/video difference in milliseconds (signed). */
    avSyncMs: number | null;
    /** Seconds of media buffered ahead by the demuxer. */
    cacheSeconds: number | null;
}
/**
 * An open stream of the player's state ({@link Player.stream}).
 *
 * @remarks
 * While it is open the player keeps the plugin running. It ends with
 * {@link StateStream.stop}, when the scope that opened it is disposed, and
 * when the plugin stops; it is not kept through standby.
 *
 * @example Follow the state while a panel is shown
 * The stream lives only as long as what shows the state: it is opened
 * with the scope of the panel's content and ends when that scope is
 * disposed, so the plugin may go to standby afterwards.
 * ```ts
 * declare function draw(state: PlayerState): void;
 * // ---cut---
 * const shown = plugin.scope();
 * shown.player.stream(draw); // stops when `shown` is disposed
 * // … later, when the panel goes away:
 * await shown.dispose();
 * ```
 *
 * @since 1.10.0
 * @category Playback
 */
export interface StateStream {
    /**
     * Stop the stream: its listener is not called again. A second call does
     * nothing. When no other stream is open, nothing of the streams keeps the
     * plugin running any more.
     *
     * @throws Never.
     *
     * @example See Player.stream
     * {@link Player.stream}
     *
     * @since 1.10.0
     */
    stop(): void;
}
/**
 * `plugin.player`: playback state and controls.
 *
 * Call `await plugin.player.read()` first in `activate` when the plugin
 * reads `state` at start: it fills `state` once and keeps it current after
 * this plugin's own calls. To learn that something happened, listen to an
 * event ({@link Player.on}) or declare a trigger; to show the state as it
 * changes, open a {@link Player.stream} while it shows.
 *
 * Controls are conditional (see {@link Conditional}): they fail with
 * `stale` and do nothing when the source changed since the state you saw.
 *
 * @example Open a file and wait until it plays
 * The file opens and the plugin learns whether it started playing within
 * ten seconds. `open` resolves once the player accepted the load and
 * returns a `Media` handle; `ready` waits for playback and rejects with
 * `failed` (load error), `replaced` (another source took over) or an
 * `AbortError` when the timeout fires, which closes the media.
 * ```ts
 * const media = await plugin.player.open("/Movies/clip.mp4"); // load accepted
 * try {
 *   await media.ready({ signal: AbortSignal.timeout(10_000) });
 * } catch (error) {
 *   void plugin.osd.show("Cannot play: {}", [(error as Error).message]);
 * }
 * ```
 *
 * @remarks
 * `plugin.player` is the player's one source: what is open, its phase and
 * position, and the controls. `state` is the newest snapshot the plugin
 * has: from `read()`, `refresh()`, an event's data and this plugin's own
 * calls, and while a {@link Player.stream} is open, every change. Every
 * control is
 * conditional: it acts on the current state (read first when no stream
 * keeps `state` current) or on the one given as `ifCurrent`, and fails
 * with `stale` when the source changed meanwhile: another file, a close, or any
 * pause, seek or speed change by the user or another plugin (see
 * {@link Conditional}). The player keeps the source when a plugin stops;
 * only the plugin's own handles (a stream, its sequence provider, its
 * output device) are withdrawn.
 *
 * {@link Player.openStream}.
 *
 * @see [Control playback](../../../docs/guides/control-playback.md)
 * @since 1.0.0
 * @category Playback
 */
export interface Player {
    /**
     * Latest state; always newer than anything delivered before.
     *
     * The newest snapshot this plugin has: from {@link Player.read},
     * {@link Player.refresh}, the state a source event carries and this
     * plugin's own calls. While a {@link Player.stream} is open it follows
     * every change the player sends.
     */
    readonly state: PlayerState;
    /**
     * Follow the player's state while something needs it continuously: a
     * window or panel that shows the position, a meter.
     *
     * @remarks
     * `listener` runs with the current state as soon as the SDK has it (one
     * read of the player's state right after the call), then with every
     * change the player sends: about ten times a second while playing, at
     * once when the phase, pause, speed or volume changes. Before each call
     * the SDK updates {@link Player.state}; after each call an update pass
     * runs, so {@link View.bind} functions and command states that read
     * `plugin.player.state` follow the stream: the stream is what makes the
     * state follow the player, while it is open.
     *
     * **While a stream is open the player keeps the plugin running**: it is
     * a listener (its log names it `a stream opened at main.ts:12`). Open it
     * when the thing that shows the state appears and stop it when that goes
     * away; nothing of a stopped stream keeps the plugin running. A plugin
     * that only needs to know that something happened (a file opened, ready,
     * ended) uses {@link Player.on} with a source event instead, which lets
     * it go to standby.
     *
     * Several streams may be open; each listener is called. A stream ends
     * with {@link StateStream.stop}, when its scope is disposed, and when the
     * plugin stops; it is not kept through standby. After the last one ends
     * `plugin.player.state` keeps the last snapshot and no longer follows
     * changes made elsewhere.
     *
     * The player judges what keeps a plugin running when the plugin becomes
     * ready. A stream that is open then counts as it does today for a
     * listener held at the ready: the plugin keeps running for that run, also
     * after the stream stops. Open the stream after `activate`, when what
     * shows the state appears.
     *
     * Errors the listener throws or rejects with go to
     * {@link Scope.onError}, as for every handler.
     *
     * @param listener - Receives the state now and at every change.
     * @returns The open stream; it is stopped with the scope.
     *
     * @throws `invalid` (throws) `listener` is not a function.
     *
     * @example Show the time left while a window is open
     * A tool window shows how much of the file is left, updated as it plays.
     * The stream starts when the window is shown and stops when the user
     * closes it, so the plugin can go to standby afterwards.
     * ```ts
     * const view = plugin.windows.create("ui/left.slint");
     * let feed: StateStream | undefined;
     * view.onClose(() => feed?.stop()); // closed: nothing keeps the plugin running
     * plugin.commands.add({
     *   id: "left",
     *   path: ["Tools", "Time Left"],
     *   run: async () => {
     *     await view.show();
     *     feed?.stop(); // one stream per window, also when shown again
     *     feed = plugin.player.stream((s) =>
     *       view.set({ text: `${Math.round((s.duration ?? 0) - (s.position ?? 0))} s` }),
     *     );
     *   },
     * });
     * ```
     *
     * @since 1.10.0
     */
    stream(listener: (state: PlayerState) => void): StateStream;
    /**
     * Listen to one event of the player, with its data as the player sent
     * it: no state copy, no comparison.
     *
     * @remarks
     * `event` is one of the {@link HostEvent} names (`"source.state"`,
     * `"window.state"`, `"timeline.changed"`…), whatever part of the plugin
     * API it concerns; `listener` gets a copy of that event's data, typed
     * {@link EventPayload} (`source.state`: the player's source state, with
     * `rate`, `paused`, `position`, `stamp`…). Each subscription counts as a
     * listener of the plugin: the player keeps the plugin running while one
     * exists (unless the event is one the player wakes a stopped plugin for),
     * and its log names where the plugin added it
     * (`a listener added at main.ts:12`). Every name and its payload:
     * [Events](../../../docs/reference/events.md).
     *
     * Unlike {@link Player.stream} it does not keep the SDK's copy of the
     * state current: `plugin.player.state` does not follow it, and the
     * listener runs for every event, changed or not. Three events are the
     * exception: `commands.keys`, `timeline.changed` and `appearance.changed`
     * start the copy they keep current (`plugin.commands.keys`,
     * `plugin.timeline.marks` and `ranges`, `plugin.appearance.theme` and
     * `language`), which stays for the plugin's life as a copy (not a
     * listener: it keeps no plugin running), and the copy takes each event
     * before the listener runs, so the listener reads the new values there.
     * The listener hears only the player's events, never the copy's own first
     * read: take the starting value once after activation, or read the copy
     * in a {@link View.bind} function, which follows both. It suits pushing
     * values yourself (`view.set` from the listener) or reading a field the
     * SDK does not expose. Errors go to {@link Scope.onError}, as for every
     * handler; unlike the others, no full update pass follows it, so bound
     * values do not re-evaluate on every event: a write to a
     * {@link Scope.state} field re-runs only its readers, and
     * {@link Scope.update} re-runs everything.
     *
     * Every event arrives from its first listener.
     *
     * @param event - The event's name.
     * @param listener - Receives each event's data.
     * @returns A handle that stops listening; it is disposed with the scope.
     *
     * @throws `invalid` (throws) `event` is not a {@link HostEvent} name, or
     *   `listener` is not a function.
     *
     *
     * @example Push the speed to a panel as it changes
     * A tab in the adjust column shows the playback speed. The listener gets each
     * `source.state` event's data and writes the text with `set`; no update
     * pass runs and the SDK keeps no copy of the state for this.
     * ```ts
     * const panel = plugin.panels.mount("adjust", "ui/speed.slint", { title: "Speed" });
     * plugin.player.on("source.state", (s) => panel.set({ rate: `${s.rate.toFixed(2)}×` }));
     * ```
     *
     * @see [Tutorial](../../../docs/tutorial/index.md)
     * @since 1.7.0
     */
    on<E extends HostEvent>(event: E, listener: (data: EventPayload<E>) => void): Disposable;
    /**
     * Listen to one of the player's discrete source events: a source starts
     * to open, is ready, or ended.
     *
     * @remarks
     * `event` is a {@link SourceEvent} name; `listener` gets that event's
     * data, typed {@link SourceEventPayloads}, with `state` as a
     * {@link PlayerState}. The events arrive from the first listener, and a
     * listener of one does not keep the plugin running: the player starts a
     * plugin in standby to deliver
     * them, and an event that arrives while the plugin starts waits for its
     * activation. `source.ended` with `reason: "quit"` reaches only a
     * plugin that is running when the player quits. As for every
     * {@link Player.on} listener, no full update pass follows it.
     *
     * @param event - The event's name.
     * @param listener - Receives each event's data.
     * @returns A handle that stops listening; it is disposed with the scope.
     *
     * @throws `invalid` (throws) `event` is not an event name, or
     *   `listener` is not a function.
     *
     * @example Remember where each file was left
     * A plugin stores the position at which each file stopped playing. The
     * ended source's last state comes with the event, also when another
     * file replaced it.
     * ```ts
     * const saved = plugin.storage.json("positions", {
     *   defaults: {} as Record<string, number>,
     * });
     * plugin.player.on("source.ended", ({ state, reason }) => {
     *   if (reason === "natural" || state.source === null) return;
     *   saved.save({ ...saved.value, [state.source]: state.position ?? 0 });
     * });
     * ```
     *
     * @since 1.10.0
     */
    on<E extends SourceEvent>(event: E, listener: (data: SourceEventPayloads[E]) => void): Disposable;
    /**
     * Listen to one of the player's facts that changed: the video's or the
     * audio's parameters, the audio tracks, the subtitles, the main window,
     * the panel layout, the audio devices, or the start of the player.
     *
     * @remarks
     * `event` is a {@link FactEvent} name; `listener` gets that event's data,
     * typed {@link FactEventPayloads}. Each is sent once per change, never as
     * a stream: `window.changed` once when a resize ends, not at every step.
     * The events arrive from the first listener, and a listener of one does
     * not keep the plugin running: the player starts a plugin in standby to
     * deliver them, and an event that arrives while the plugin starts waits
     * for its activation. Where the data carries a state the SDK keeps
     * (`subtitles.changed`, `window.changed`, `layout.changed`, and
     * `audio.tracks.changed` and `audio.devices.changed` for
     * `plugin.player.state`), the SDK takes it first, so the copy holds it
     * when the listener runs. As for every {@link Player.on} listener, no full update
     * pass follows it.
     *
     * @param event - The event's name.
     * @param listener - Receives each event's data.
     * @returns A handle that stops listening; it is disposed with the scope.
     *
     * @throws `invalid` (throws) `event` is not an event name, or
     *   `listener` is not a function.
     *
     * @example Size the window to the video when its size is known
     * The plugin learns the size the video is shown at once per change (a
     * new file, a rotation, a crop), without following the player's state.
     * ```ts
     * plugin.player.on("video.reconfigured", ({ displayWidth, displayHeight }) => {
     *   if (displayWidth > 0 && displayHeight > 0)
     *     void plugin.window.setVideoArea({ width: displayWidth, height: displayHeight });
     * });
     * ```
     *
     * @since 1.11.0
     */
    on<E extends FactEvent>(event: E, listener: (data: FactEventPayloads[E]) => void): Disposable;
    /**
     * Read the state from the player now.
     *
     * @example Read the state before deciding
     * A command reads the newest state from the player before acting.
     * `refresh` asks the player and resolves with the new snapshot;
     * `player.state` holds it afterwards.
     * ```ts
     * const state = await plugin.player.refresh();
     * if (state.phase === "ready") await plugin.osd.show("{} s left", [((state.duration ?? 0) - (state.position ?? 0)).toFixed(0)]);
     * ```
     *
     * @throws `disabled` (rejects) The plugin is stopping.
     * @since 1.0.0
     */
    refresh(): Promise<PlayerState>;
    /**
     * Read the player's state and the timeline's marks and ranges once, and
     * keep the state current after this plugin's own actions.
     *
     * @remarks
     * Call it first in `activate` and wait for it: `plugin.player.state`,
     * `plugin.timeline.marks` and `plugin.timeline.ranges` then hold what the
     * player has. Before the call `state` is the empty state (`phase:
     * "empty"`) and the lists are empty. From the call on the SDK also reads
     * the state again after {@link Host.run}, when a {@link Media} handle is
     * closed and when a stream of the plugin ends, as the player's own
     * controls would show it.
     *
     * A second call reads nothing and resolves when the first read is in.
     * To read the state again later, use {@link Player.refresh}.
     *
     * @returns Resolves once the state and the timeline are read.
     *
     * @throws `disabled` (rejects) The plugin is stopping. The next call
     *   reads again.
     *
     * @example Read the state before using it
     * A command shows how much of the file is left. `read` fetches the state
     * once during activation, so `state` is current when the command first
     * runs; without a stream it moves only after this plugin's own calls,
     * so the command asks for it again with `refresh`.
     * ```ts
     * import type { Plugin } from "@vestra-player/sdk";
     *
     * export default async function activate(plugin: Plugin) {
     *   await plugin.player.read(); // state is current from here
     *   plugin.commands.add({
     *     id: "left",
     *     path: ["Tools", "Time Left"],
     *     enabled: plugin.when.ready, // evaluated by the player
     *     run: async () => {
     *       // No events: ask the player for the position now.
     *       const { duration, position } = await plugin.player.refresh();
     *       await plugin.osd.show("{} s left", [((duration ?? 0) - (position ?? 0)).toFixed(0)]);
     *     },
     *   });
     * }
     * ```
     *
     * @see {@link Player.refresh}
     * @since 1.9.0
     */
    read(): Promise<void>;
    /**
     * True if nothing changed the source since `state` was observed.
     *
     * @example Drop a result that arrives after the file changed
     * A slow lookup for the current file is shown only if that file is still
     * open. `isCurrent` compares the snapshot taken before the work with the
     * SDK's newest state; it is false once the source changed in any way:
     * another file, a close, or a pause, seek or speed change by anyone.
     * ```ts
     * declare function lookUpTitle(path: string): Promise<string>;
     * // ---cut---
     * const seen = plugin.player.state;
     * const title = await lookUpTitle(seen.source ?? "");
     * if (plugin.player.isCurrent(seen)) await plugin.osd.show("{}", [title]); // still the same file
     * ```
     *
     * @since 1.0.0
     */
    isCurrent(state: PlayerState): boolean;
    /**
     * Open a path or URL, replacing the current source (unless `ifCurrent` no
     * longer holds). Resolves when the host accepted the load.
     *
     * It does not wait for playback: use {@link Media.ready}. `paused` opens
     * it paused; aborting `signal` closes it. URLs matching a registered
     * {@link Resolver} are resolved first, and so are local files of an
     * extension a file resolver claims (the source is then a stream that
     * plugin generates; `paused` reaches it).
     *
     * @throws `stale` (rejects) `ifCurrent` no longer holds; nothing was opened.
     * @throws `replaced` (rejects) Accepted, then another source took over
     *   before it finished (for example while a URL was still being resolved).
     * @throws `invalid` (rejects) An empty `source`.
     * @throws `aborted` (rejects) `signal` aborted (an `AbortError`); the
     *   source is closed if it was opened.
     * @throws `busy` (rejects) The address needs a resolver plugin and the
     *   player is already resolving 32 addresses.
     * @throws `backend` (rejects) A resolver plugin handled the address or
     *   file and failed (its message), or the resolution was cancelled or
     *   expired.
     * @throws `unsupported` (rejects) The player refused what a resolver
     *   returned (for example split streams with different headers).
     * @throws `unavailable` (rejects) The stream a file resolver prepared was
     *   not ready to play.
     * @throws `invalid` (rejects) `start` is negative or not finite.
     *
     * @example Open a file paused
     * The file opens at its start without playing. `open` resolves once the
     * player accepted the load and returns a {@link Media} handle for that
     * source; `ready` then waits until it can play (here: until it is loaded
     * and paused).
     * ```ts
     * const media = await plugin.player.open("/Movies/clip.mp4", { paused: true });
     * await media.ready(); // rejects `failed` when the file cannot be loaded
     * ```
     *
     * @example Resume a file where the user left it
     * The file opens at 12:34 and plays from there, with no frame of its
     * start shown first. `start` is mpv's per-file `start` option: the player
     * loads the file at that time instead of seeking once it has loaded.
     * ```ts
     * const media = await plugin.player.open("/Movies/film.mkv", { start: 754 }); // seconds
     * await media.ready();
     * ```
     *
     * @since 1.0.0
     */
    open(source: string, options?: {
        paused?: boolean;
        signal?: AbortSignal;
        /**
         * Start here, in seconds from the media's start (0 or more; `0` or
         * omitted: the beginning). The player loads the file at this time, so
         * no frame of its start shows first (mpv's per-file `start`); a time
         * past the end opens it at its end. Also for an address a
         * {@link Resolver} resolves; a stream a file resolver generates
         * ({@link FileResolverOptions}) starts at its beginning. Players
         * before 0.11.13 ignore it.
         *
         * @player 0.11.13
         * @since 1.11.6
         */
        start?: number;
    } & Conditional): Promise<Media>;
    /**
     * Start a source whose frames this plugin generates (the stream becomes
     * the player's source, like
     * {@link Player.open}).
     *
     * The SDK calls `frame()` on the audio clock and handles prefill,
     * activation, pausing and acknowledgement. Frames travel over a local
     * connection the SDK sets up: a Unix socket on macOS and Linux, loopback
     * TCP with a token on Windows. Rejects with a {@link StreamStartError}
     * (`timeout`), `stream`, `device`, or `replaced` when another source
     * replaced it (or it was closed) before it ran.
     *
     * @example Play pictures the plugin draws itself
     * The player shows a 320×240 picture the plugin renders, with silence as
     * its sound, as the current source. The SDK pulls frames on the audio
     * clock: each `frame()` returns one picture (RGBA bytes) and the audio
     * that plays with it, here 1/60 s, so the picture runs at 60 frames a
     * second; `frame()` may run several times back to back to refill the
     * lead. `onStop` tells the plugin when and why the stream ended.
     * ```ts
     * declare function render(into: Uint8Array): Uint8Array;
     * // ---cut---
     * const frame = new Uint8Array(320 * 240 * 4); // RGBA, reused per frame
     * const silence = new Float32Array(2 * 800); // 1/60 s of stereo at 48 kHz
     * const stream = await plugin.player.openStream({
     *   width: 320,
     *   height: 240,
     *   frame: () => ({ video: render(frame), audio: silence }),
     * });
     * // `error` is null when the stream stopped normally.
     * stream.onStop((error) => error && plugin.osd.show(error.message));
     * ```
     *
     * @throws `timeout` (rejects) A {@link StreamStartError}: the stream did not
     *   start in time.
     * @throws `stream` (rejects) The player failed to start the stream.
     * @throws `device` (rejects) The audio device was not ready.
     * @throws `replaced` (rejects) Another source replaced it, or it was closed,
     *   before it ran.
     * @throws `invalid` (rejects) Bad options (a size or a frame function).
     * @throws `aborted` (rejects) `signal` aborted, or the scope was disposed,
     *   while the stream was starting (an `AbortError`).
     * @since 1.0.0
     */
    openStream(options: StreamOptions): Promise<Stream>;
    /**
     * Pause or resume.
     *
     * @throws `stale` (rejects) The source changed since the state the call is
     *   based on (another file, a close, or any pause, seek
     *   or speed change by the user or another plugin); nothing was done.
     * @throws `invalid` (rejects) Nothing is open.
     * @throws `busy` (rejects) A generated stream is still handling a previous
     *   control.
     *
     * @example Pause, but only the file the user was watching
     * A "pause on lock" helper pauses the current file and does nothing when
     * another file was opened in between. The call acts on the current state
     * by default; `stale` means the source changed and the
     * pause was not applied, which is the intended outcome here.
     * ```ts
     * try {
     *   await plugin.player.setPaused(true);
     * } catch (error) {
     *   if ((error as PluginError).code !== "stale") throw error; // another file now
     * }
     * ```
     *
     * @since 1.0.0
     */
    setPaused(paused: boolean, options?: Conditional): Promise<void>;
    /**
     * Jump to `seconds`. After the end (`phase: "ended"`) the player leaves
     * the end there and plays on, unless the end was reached while paused or
     * by a frame step; a seek at or past the end leaves it ended and paused.
     *
     * @throws `stale` (rejects) The source changed since the state the call is
     *   based on (another file, a close, or any pause, seek
     *   or speed change by the user or another plugin); nothing was done.
     * @throws `invalid` (rejects) Nothing is open, or `seconds` is negative or
     *   not finite.
     * @throws `unsupported` (rejects) The source is a generated stream, which
     *   cannot seek.
     * @throws `busy` (rejects) A generated stream is still handling a previous
     *   control.
     *
     * @example Jump back ten seconds
     * Playback jumps ten seconds back, never before the start. The target is
     * computed from the state read now, and the seek is pinned to it
     * (`ifCurrent`), so if the user opened another file meanwhile the seek
     * fails with `stale` instead of landing in the wrong file.
     * ```ts
     * const now = await plugin.player.refresh();
     * if (now.position !== null && now.can.seek)
     *   await plugin.player.seek(Math.max(0, now.position - 10), { ifCurrent: now }); // seconds
     * ```
     *
     * @since 1.0.0
     */
    seek(seconds: number, options?: Conditional): Promise<void>;
    /**
     * Set the playback speed.
     *
     * @throws `stale` (rejects) The source changed since the state the call is
     *   based on (another file, a close, or any pause, seek
     *   or speed change by the user or another plugin); nothing was done.
     * @throws `invalid` (rejects) Nothing is open, or `rate` is outside
     *   0.05–10.
     * @throws `unsupported` (rejects) The source is a generated stream, which
     *   cannot change speed.
     * @throws `busy` (rejects) A generated stream is still handling a previous
     *   control.
     *
     * @example Play at one and a half times the speed
     * Playback speeds up to 1.5×, with the speed on the OSD. `setRate` sets
     * the speed directly (the player's own keys step it by 0.1 within
     * 0.25–4); `state.can.rate` is false for sources that cannot change speed.
     * ```ts
     * if (plugin.player.state.can.rate) {
     *   await plugin.player.setRate(1.5);
     *   await plugin.osd.show("Speed {}×", [1.5]);
     * }
     * ```
     *
     * @since 1.0.0
     */
    setRate(rate: number, options?: Conditional): Promise<void>;
    /**
     * Play from the start (the "replay" after the end).
     *
     * @throws `stale` (rejects) The source changed since the state the call is
     *   based on (another file, a close, or any pause, seek
     *   or speed change by the user or another plugin); nothing was done.
     * @throws `invalid` (rejects) Nothing is open.
     * @throws `unsupported` (rejects) The source is a generated stream, which
     *   cannot restart.
     *
     * @example Replay a file after it ended
     * A Replay button starts the file again from its start once it has ended.
     * `restart` plays the current source from the beginning and keeps it the
     * same source, so a {@link Media} handle stays current.
     * ```ts
     * if (plugin.player.state.phase === "ended") await plugin.player.restart();
     * ```
     *
     * @since 1.0.0
     */
    restart(options?: Conditional): Promise<void>;
    /**
     * Close the current source.
     *
     * @throws `stale` (rejects) The source changed since the state the call is
     *   based on (another file, a close, or any pause, seek
     *   or speed change by the user or another plugin); nothing was done.
     *
     * @example Close the file when the sleep timer runs out
     * After 30 minutes the open file is closed, unless the user opened another
     * one meanwhile. The snapshot taken when the timer started is passed as
     * `ifCurrent`, so the close applies only to that source; `stale` means it
     * was replaced.
     * ```ts
     * const seen = plugin.player.state;
     * setTimeout(() => {
     *   // Only the source that was open when the timer started.
     *   plugin.player.close({ ifCurrent: seen }).catch((error: PluginError) => {
     *     if (error.code !== "stale") plugin.osd.show("Could not close: {}", [error.code]);
     *   });
     * }, 30 * 60 * 1000);
     * ```
     *
     * @since 1.0.0
     */
    close(options?: Conditional): Promise<void>;
    /**
     * Start a drag gesture from the current state.
     *
     * @example Start a gesture when the user grabs the slider
     * A drag on the plugin's seek slider becomes one gesture whose seeks never
     * pile up. `scrub()` captures the current state; the gesture's seeks are
     * conditional on it and on each other, and it ends on its own when
     * someone else changes the source.
     * ```ts
     * declare const bar: Panel;
     * // ---cut---
     * let scrub: Scrub | null = null;
     * bar.on("dragStart", () => (scrub = plugin.player.scrub()));
     * bar.on("dragEnd", () => scrub?.end());
     * ```
     *
     * @see [Keep a slider responsive while dragging](../../../docs/guides/slider.md)
     * @since 1.0.0
     */
    scrub(): Scrub;
    /**
     * Device output; last write wins and volume is applied before mute.
     * Resolves `true` when this request was applied, `false` if superseded.
     * `volume` is 0–200.
     *
     * @throws `invalid` (rejects) `volume` outside 0–200, or `muted` not a
     *   boolean.
     *
     * @example Duck the volume during an announcement
     * The volume drops to 30 while the plugin's announcement plays, then
     * returns. Writes are "latest wins": the promise resolves `true` when this
     * write was applied and `false` when a newer one replaced it first, which
     * is not an error.
     * ```ts
     * const before = plugin.player.state.volume; // 0–200
     * await plugin.player.setOutput({ volume: 30 });
     * // … the announcement …
     * await plugin.player.setOutput({ volume: before });
     * ```
     *
     * @since 1.0.0
     */
    setOutput(output: {
        volume?: number;
        muted?: boolean;
    }): Promise<boolean>;
    /**
     * Become the sequence provider, first come first served: while another
     * plugin holds it (the built-in playlist registers at activation), this
     * one is refused with `conflict` (`sequence-taken`). That does not fail
     * activation: the player shows a warning ({@link PluginInfo.warnings});
     * a refusal after activation goes to the scope's `onError`. Dispose to
     * stop.
     *
     * @example Drive the player's Next and Previous from a playlist
     * The player's Next and Previous items and keys play the plugin's list.
     * The player calls `next` and `previous` when the user asks; `canNext`
     * and `canPrevious` are evaluated again after every handler the SDK runs
     * (and after a player state change if they read a changed field), and while they return false the player disables its items ("No next
     * item").
     * ```ts
     * declare const items: string[];
     * let index = 0;
     * // ---cut---
     * const playAt = async (at: number) => {
     *   index = at;
     *   await plugin.player.open(items[at]!);
     * };
     * // Called by the player's Next / Previous items, keys and buttons.
     * plugin.player.provideSequence({
     *   next: () => playAt(index + 1),
     *   previous: () => playAt(index - 1),
     *   canNext: () => index + 1 < items.length,
     *   canPrevious: () => index > 0,
     * });
     * ```
     *
     * @since 1.0.0
     */
    provideSequence(provider: SequenceProvider): Disposable;
    /**
     * Ask the provider to go forward / back. Rejects `unavailable` when it cannot.
     *
     * @throws `unavailable` (rejects) There is no sequence provider, or it has
     *   no next item.
     *
     * @example Skip to the next item from a plugin button
     * The plugin's own Next button plays the next item of whichever plugin
     * provides the sequence (the playlist, usually). `next` asks the
     * provider, the same as the player's Next key; `unavailable` means there
     * is no next item, which the button treats as the end of the list.
     * ```ts
     * try {
     *   await plugin.player.next(); // as the player's Next key does
     * } catch (error) {
     *   if ((error as PluginError).code !== "unavailable") throw error;
     *   await plugin.osd.show("End of the list");
     * }
     * ```
     *
     * @since 1.0.0
     */
    next(): Promise<void>;
    /**
     * Ask the provider to go back. Rejects `unavailable` when it cannot.
     *
     * @throws `unavailable` (rejects) There is no sequence provider, or it has
     *   no previous item.
     *
     * @example Go back to the previous item
     * The plugin's Previous button asks the sequence provider for the item
     * before the current one, like the player's PageUp. It is disabled while
     * `state.can.previous` is false, which the provider's `canPrevious`
     * decides.
     * ```ts
     * plugin.commands.add({
     *   id: "previous",
     *   title: "Previous item",
     *   // The provider's `canPrevious`, as the player evaluates it.
     *   enabled: plugin.when.can("previous"),
     *   run: () => plugin.player.previous(),
     * });
     * ```
     *
     * @since 1.0.0
     */
    previous(): Promise<void>;
    /**
     * Codec, size, frame counts and backend of the current playback.
     * `playback.read`; `video` and `audio` are `null` without a source.
     *
     * @example Show the video codec and size
     * The OSD shows something like "h264 1920×1080". `stats` asks the player
     * for the backend's own values at that moment; `video` is `null` without
     * a video stream (nothing open, an audio file).
     * ```ts
     * const { video } = await plugin.player.stats();
     * if (video) await plugin.osd.show("{} {}×{}", [video.codec ?? "?", video.width ?? 0, video.height ?? 0]);
     * ```
     *
     * @throws `disabled` (rejects) The plugin is stopping.
     * @since 1.0.0
     */
    stats(): Promise<PlaybackStats>;
    /**
     * Add an external audio file (absolute local path) to the current media and,
     * unless `select: false`, select it. Resolves with the new track (`external`,
     * not exportable). It stays until the source changes. Rejects `invalid` for a
     * bad path, `unavailable` without ready media, `backend` when it cannot load.
     *
     * @throws `invalid` (rejects) Not an absolute path to a file.
     * @throws `unavailable` (rejects) No ready media.
     * @throws `backend` (rejects) The player could not load the file.
     * @throws `stale` (rejects) `ifCurrent` no longer holds.
     *
     * @example Add a dubbed audio file and switch to it
     * A separate audio file plays with the film instead of its own sound.
     * `addAudioTrack` attaches the file to the current media and selects it;
     * the track stays until another source opens.
     * ```ts
     * declare const dubPath: string;
     * // ---cut---
     * const track = await plugin.player.addAudioTrack(dubPath); // selected too
     * await plugin.osd.show("Audio: {}", [track.title ?? dubPath]);
     * ```
     *
     * @since 1.0.0
     */
    addAudioTrack(path: string, options?: {
        select?: boolean;
    } & Conditional): Promise<AudioTrack>;
    /**
     * Select one of `state.audioTracks` by id; `invalid` for an unknown id.
     *
     * @throws `invalid` (rejects) No track with this id.
     * @throws `unavailable` (rejects) No ready media.
     * @throws `stale` (rejects) The source changed since the state the call is
     *   based on (another file, a close, or any pause, seek
     *   or speed change by the user or another plugin).
     *
     * @example Switch to the next audio track
     * Each press of the plugin's key moves to the next audio track of the
     * file. The tracks and the selected one are in `state.audioTracks`;
     * `selectAudioTrack` resolves with the new state.
     * ```ts
     * const audioTracks = plugin.player.state.audioTracks ?? []; // null: not known yet
     * const at = audioTracks.findIndex((track) => track.selected);
     * const next = audioTracks[(at + 1) % audioTracks.length];
     * if (next) await plugin.player.selectAudioTrack(next.id);
     * ```
     *
     * @since 1.0.0
     */
    selectAudioTrack(id: number, options?: Conditional): Promise<PlayerState>;
    /**
     * Jump to the start of the next or previous subtitle line, or of the line
     * on screen (`"current"`), of the selected primary subtitle track; mpv's
     * `sub-seek`. Resolves once the player asked for the seek;
     * `state.position` follows when it has landed. Where there is no such line
     * (after the last one, or before the first) nothing moves.
     *
     * @remarks
     * The player knows the lines it has read: all of a subtitle file (loaded
     * with {@link Subtitles.load} or beside the video), but of a track inside
     * the video only the lines up to what was played or buffered, so a jump
     * forward in an embedded track can find nothing yet.
     *
     * @throws `invalid` (rejects) `direction` is not `"next"`, `"previous"` or
     *   `"current"`.
     * @throws `unavailable` (rejects) No ready media, or no subtitle track is
     *   selected.
     * @throws `unsupported` (rejects) The source cannot seek, or is a
     *   generated stream.
     * @throws `stale` (rejects) The source changed since the state the call is
     *   based on (another file, a close, or any pause, seek
     *   or speed change by the user or another plugin).
     *
     * @example Repeat the line on screen
     * A language-learning plugin's key plays the subtitle line on screen again
     * from its start, and another goes to the next line. `seekSubtitle` uses
     * the selected subtitle's own timing, so the plugin needs no cue list.
     * ```ts
     * plugin.commands.add({
     *   id: "repeat-line",
     *   title: "Repeat Subtitle Line",
     *   bindings: ["Ctrl+R"],
     *   run: () => plugin.player.seekSubtitle("current"), // the line on screen, from its start
     * });
     * plugin.commands.add({
     *   id: "next-line",
     *   title: "Next Subtitle Line",
     *   bindings: ["Ctrl+Right"],
     *   run: () => plugin.player.seekSubtitle("next"), // nothing moves after the last line
     * });
     * ```
     *
     * @player 0.11.13
     * @since 1.11.6
     */
    seekSubtitle(direction: "next" | "previous" | "current", options?: Conditional): Promise<void>;
    /**
     * One frame or to the next / previous keyframe (pauses for frames). Rejects
     * `unsupported` without moving video (audio only, cover art, a generated
     * stream) or when backwards needs a seekable source.
     *
     * Resolves once the new position is in effect, so `player.state.position`
     * is current afterwards. One step at a time: a second call while one is
     * in flight rejects `busy`.
     *
     * @throws `unsupported` (rejects) Nothing playable to step through (no
     *   moving video: audio only, cover art, a generated stream), a backward
     *   frame step on a source that cannot seek, or a keyframe step in either
     *   direction on a source that cannot seek.
     * @throws `busy` (rejects) A step is still in flight.
     * @throws `stale` (rejects) The source changed since the state the call is
     *   based on (another file, a close, or any pause, seek
     *   or speed change by the user or another plugin).
     *
     * @example Step one frame forward for a close look
     * The picture advances by one frame and playback pauses. `step` resolves
     * once the new position is in effect, so `state.position` is current
     * afterwards; a second step while one is running rejects with `busy`.
     * ```ts
     * await plugin.player.step("frame", "forward");
     * await plugin.osd.show("{} s", [plugin.player.state.position?.toFixed(3) ?? "?"]);
     * ```
     *
     * @since 1.0.0
     */
    step(unit: "frame" | "keyframe", direction: "backward" | "forward", options?: Conditional): Promise<void>;
    /**
     * The core's first-tier relative seek (`seek-backward` / `seek-forward`,
     * ← / →): 0.1–3600 seconds in tenths, default 5. The newest call of any
     * plugin wins; it reverts when that plugin stops.
     *
     * `keyframes: true`: the step seeks (`seek-backward` / `seek-forward`,
     * including {@link Host.run} with `seconds` and the picture-in-picture skips)
     * land on a keyframe instead of the exact time: forward on the first keyframe
     * at or after position + step, backward on the last at or before position −
     * step, and they always move. Presses during a seek add up and continue from
     * where it landed; the on-screen text shows the landed time. Sources without
     * moving video seek exactly, and so does a step seek after the end. {@link Player.seek}, chapters, loops and
     * {@link Player.step} are unaffected, and so is a scrub unless it asks for
     * keyframes itself ({@link Scrub.seek} with `keyframes: true`). Omitted or
     * `false`: exact seeks, as before. `seconds` and `keyframes` are written as a
     * pair: the newest call sets both.
     *
     * @throws `invalid` (rejects) `seconds` outside 0.1–3600 or not in tenths,
     *   or `keyframes` not a boolean.
     *
     * @example Make ← and → jump 10 seconds to keyframes
     * The arrow keys now jump 10 seconds and land on keyframes, which is fast
     * on large files. The newest call of any plugin wins and is withdrawn
     * when that plugin stops, so a plugin offering this as a setting applies
     * it on activation.
     * ```ts
     * await plugin.player.setStepSeek({ seconds: 10, keyframes: true });
     * ```
     *
     * @since 1.0.0
     */
    setStepSeek(options: {
        seconds: number;
        keyframes?: boolean;
    }): Promise<void>;
    /**
     * The chapters of the current media (empty without media or chapters),
     * read on demand; `sourceId` tells which source they belong to.
     *
     *
     * @example List the chapters of the open file
     * The plugin reads the chapter titles of the current file to show them in
     * its panel. `chapters` asks the player when called; `sourceId` says which
     * source they belong to, so a reply for a file that was replaced meanwhile
     * can be dropped.
     * ```ts
     * const { sourceId, chapters } = await plugin.player.chapters();
     * if (sourceId === plugin.player.state.sourceId) // still the same file
     *   console.log(chapters.map((chapter) => chapter.title));
     * ```
     *
     * @throws `disabled` (rejects) The plugin is stopping.
     * @since 1.0.0
     */
    chapters(): Promise<{
        /** The source the chapters belong to (compare with `state.sourceId`). */
        sourceId: number;
        /** In playback order. */
        chapters: Chapter[];
    }>;
    /**
     * A-B loop: on reaching `b`, jump back to `a` (seconds, `0 ≤ a < b ≤
     * duration`), `count` times (positive integer; omitted = endless); `null`
     * stops it. After the last jump back `state.loop` becomes null.
     * `invalid` out of range, `unsupported` for a source that cannot seek,
     * `unavailable` without ready media. A new source clears it.
     *
     * @throws `invalid` (rejects) `a`/`b` out of range or `count` not a positive
     *   integer.
     * @throws `unsupported` (rejects) The source cannot seek, or is a generated
     *   stream.
     * @throws `unavailable` (rejects) No ready media.
     * @throws `stale` (rejects) The source changed since the state the call is
     *   based on (another file, a close, or any pause, seek
     *   or speed change by the user or another plugin).
     *
     * @example Loop a passage three times
     * Playback repeats 1:00–1:30 three times, then goes on. The player jumps
     * back to `a` each time it reaches `b`; after the last repeat
     * `state.loop` becomes `null`, and a new source clears the loop.
     * ```ts
     * await plugin.player.setLoop({ a: 60, b: 90, count: 3 }); // seconds
     * ```
     *
     * @since 1.0.0
     */
    setLoop(loop: {
        a: number;
        b: number;
        count?: number;
    } | null, options?: Conditional): Promise<void>;
    /**
     * The output devices present now (not the system default entry).
     *
     * @example Offer the audio output devices in a menu
     * A submenu lists the output devices present now, with a radio mark on the
     * one in use. `audioDevices` asks the player when called (devices come and
     * go; `audio.devices.changed` says when), and `when.audioDevice` checks
     * the one in use, evaluated by the player.
     * ```ts
     * // The devices present now; build the menu again when they change.
     * for (const device of await plugin.player.audioDevices())
     *   plugin.commands.add({
     *     id: `device.${device.id}`,
     *     path: ["@audio", "Output", device.name],
     *     radio: true,
     *     checked: plugin.when.audioDevice(device.id),
     *     run: () => plugin.player.setAudioDevice(device.id),
     *   });
     * ```
     *
     * @throws `disabled` (rejects) The plugin is stopping.
     * @since 1.0.0
     */
    audioDevices(): Promise<AudioDevice[]>;
    /**
     * Play on this device while it is present, else on the system default
     * (`null` = always the default). Generated streams follow too. Kept for
     * this run only.
     *
     * Unknown ids are accepted (`state.audioOutput.active` stays `null`); a
     * malformed id is `invalid`. Reverts to the default when this plugin
     * stops; save the choice yourself to restore it on activation.
     *
     * @throws `invalid` (rejects) A malformed id.
     *
     * @example Restore the user's output device on start
     * The plugin plays on the device the user picked last time, or on the
     * system default when it is not connected. The choice lasts only for
     * this run and is withdrawn when the plugin stops, so the plugin saves
     * it itself and sets it again on activation.
     * ```ts
     * const store = plugin.storage.json("output", { defaults: { device: null as string | null } });
     * await plugin.player.setAudioDevice(store.value.device); // null: the system default
     * ```
     *
     * @since 1.0.0
     */
    setAudioDevice(id: string | null): Promise<void>;
}
/**
 * The events a plugin can listen to with {@link Player.on}, by the name
 * the player gives them.
 *
 * @remarks
 * The same names the SDK subscribes to for its own copies of the player's
 * state (`plugin.player.state`, `plugin.window.state`,
 * `plugin.timeline.marks`…). {@link EventPayloads} says what each one
 * carries. A name outside this list is refused with `invalid`.
 *
 * @example Name the event a listener follows
 * A plugin logs each change of its own key labels. The name completes in
 * the editor, and the listener's parameter takes the type of that event's
 * data.
 * ```ts
 * const event: HostEvent = "commands.keys";
 * plugin.player.on(event, (data) => console.log("keys changed", data));
 * ```
 *
 * @since 1.7.0
 * @category Playback
 */
export type HostEvent = "source.state" | "playback.backend" | "window.state" | "packages.changed" | "bindings.changed" | "commands.keys" | "timeline.changed" | "appearance.changed" | "resolvers.fileTypes" | "video.upscaling.changed" | "video.motion.changed";
/**
 * The data each {@link HostEvent} carries, as the player sends it: the
 * listener of {@link Player.on} gets a copy.
 *
 * @remarks
 * These are the player's wire shapes, not the SDK's views of them: field
 * names and units are the player's (`source.state` names the source
 * generation `stamp.generation`, where {@link PlayerState} says
 * `sourceId`). They follow the player's protocol and can gain fields with
 * a player version.
 *
 * @since 1.7.0
 * @category Playback
 */
export interface EventPayloads {
    /** The player's source: phase, position, rate, volume, its stamp (what {@link PlayerState} is made from). */
    "source.state": SourceState;
    /** A playback backend event: the backend's name for it (`event`) and the source generation it belongs to. */
    "playback.backend": {
        /** The source generation it belongs to. */
        currentSession: number;
        /** The backend's name for the event. */
        event: string;
    };
    /** The main window: fullscreen, maximized, video area, picture-in-picture (what {@link WindowState} is made from). */
    "window.state": WindowFacts;
    /** Every installed plugin, after an install, an uninstall or a change of one. */
    "packages.changed": PackageInfo[];
    /** A key binding changed somewhere; read them again with `plugin.bindings.list()`. */
    "bindings.changed": null;
    /** The key labels of this plugin's own commands, with the binding table's revision. */
    "commands.keys": CommandKeys;
    /** Every timeline mark and range, after any plugin or the player changed one. */
    "timeline.changed": WireTimeline;
    /** The palette changed (`theme`), or the interface language the user saved (`language`; the oldest players send no language). */
    "appearance.changed": {
        /** The palette now (`ThemeId`; a newer player may name one this SDK does not list). */
        theme: string;
        /** The interface language the user saved, `"system"` or a locale (absent from the oldest players). */
        language?: string;
    };
    /** The file extensions the plugins' file resolvers claim now. */
    "resolvers.fileTypes": {
        /** The extensions, lower case without the dot. */
        fileTypes: string[];
    };
    /** The AI upscaling state, without this plugin's own `enabled`. */
    "video.upscaling.changed": Omit<WireUpscalingState, "enabled">;
    /** Motion smoothing's state, without this plugin's own `mode`. */
    "video.motion.changed": Omit<WireMotionState, "mode">;
}
/**
 * The data of event `E`, as the listener of {@link Player.on} gets it.
 *
 * @example Type a listener kept apart from the call
 * A function that handles the player's source state is written on its
 * own and passed to `on` later. `EventPayload` gives its parameter the
 * type of that event's data.
 * ```ts
 * const showRate = (s: EventPayload<"source.state">) => void plugin.osd.show("{}×", [s.rate]);
 * plugin.player.on("source.state", showRate);
 * ```
 *
 * @since 1.7.0
 * @category Playback
 */
export type EventPayload<E extends HostEvent> = EventPayloads[E];
/**
 * The player's discrete source events: one event per thing that happened
 * to a source, which {@link Player.on} listens to by name.
 *
 * @remarks
 * `source.opening`: a new source starts to open. `source.ready`: it is
 * loaded. `source.ended`: it left playback. For one source the order is
 * `opening`, `ready`, `ended` (no `ready` when it could not be
 * opened); when a source is replaced, the old one's `ended` comes before
 * the new one's `opening`. Unlike `source.state` a listener of one does
 * not keep the plugin running: the player starts a plugin in standby to
 * deliver them.
 * {@link SourceEventPayloads} says what each one carries.
 *
 * @example Scan each file once it is loaded
 * A plugin looks at every file the player loads. The listener gets the
 * state at that moment, so the plugin needs no stream of its own and the
 * player may stop it between files.
 * ```ts
 * declare function scan(path: string): Promise<void>;
 * // ---cut---
 * plugin.player.on("source.ready", async ({ state }) => {
 *   if (state.source !== null) await scan(state.source);
 * });
 * ```
 *
 * @since 1.10.0
 * @category Playback
 */
export type SourceEvent = "source.opening" | "source.ready" | "source.ended";
/**
 * The data each {@link SourceEvent} carries, as the listener of
 * {@link Player.on} gets it.
 *
 * @remarks
 * `state` is the SDK's {@link PlayerState}, not the player's wire shape,
 * so it can be passed as `ifCurrent` and to {@link Player.isCurrent}.
 * The state of an opening or a ready is also taken into
 * `plugin.player.state` when it is newer than what the plugin has.
 *
 * @since 1.10.0
 * @category Playback
 */
export interface SourceEventPayloads {
    /**
     * A new source starts to open (also the same file again, and
     * {@link Player.restart}). `state` is the player's state at that moment,
     * as a {@link PlayerState} (pass it as `ifCurrent` or to
     * {@link Player.isCurrent}); `previous` names the source that was open
     * before it, `null` when nothing was.
     */
    "source.opening": {
        /** The player's state as the source starts to open. */
        state: PlayerState;
        /** The source open before this one (`null`: nothing was open). */
        previous: {
            /** The previous source's id (`PlayerState.sourceId`). */
            sourceId: number;
        } | null;
    };
    /**
     * The source is loaded: its duration, tracks and seekability are known.
     * Once per opening, after its `source.opening`.
     */
    "source.ready": {
        /** The player's state as the source became ready. */
        state: PlayerState;
    };
    /**
     * A source left playback: it played to its end (`natural`), was closed
     * (`stopped`), another source took its place (`replaced`), it could not
     * be played (`error`, with the failure text in `error`), or the player
     * quits (`quit`, sent only to a plugin that is running then). `state` is
     * **that** source's last state, with its last position, not the
     * player's current one.
     */
    "source.ended": {
        /** The ended source's last state, as a {@link PlayerState}. */
        state: PlayerState;
        /** Why it left playback. */
        reason: "natural" | "stopped" | "replaced" | "error" | "quit";
        /** The failure text, when `reason` is `error` and the player has one. */
        error?: string;
    };
}
/**
 * The player's facts that changed: one event per change, which
 * {@link Player.on} listens to by name.
 *
 * @remarks
 * Each is sent once when its fact changes, never as a stream, and a
 * listener of one does not keep the plugin running: the player starts a
 * plugin in standby to deliver them. A fact of one source
 * (`video.reconfigured`, `audio.reconfigured`, `audio.tracks.changed`,
 * `subtitles.changed`) comes after that source's `source.opening`, and
 * again for each new source. {@link FactEventPayloads} says when each one
 * is sent and what it carries.
 *
 * @example Rebuild a menu when the audio tracks change
 * A plugin lists the current file's audio tracks in a menu. The listener
 * gets the list each time it changes (a new file, a track added, another
 * track selected), so the plugin needs no stream of its own.
 * ```ts
 * declare function showTracks(names: string[]): void;
 * // ---cut---
 * plugin.player.on("audio.tracks.changed", ({ audioTracks }) =>
 *   showTracks(audioTracks.map((track) => track.title ?? `Track ${track.id}`)),
 * );
 * ```
 *
 * @since 1.11.0
 * @category Playback
 */
export type FactEvent = "video.reconfigured" | "audio.reconfigured" | "audio.tracks.changed" | "subtitles.changed" | "window.changed" | "layout.changed" | "audio.devices.changed" | "app.started";
/**
 * The data each {@link FactEvent} carries, as the listener of
 * {@link Player.on} gets it.
 *
 * @since 1.11.0
 * @category Playback
 */
export interface FactEventPayloads {
    /**
     * The decoded video's parameters changed: a new source's video is known,
     * or a rotation, a crop or another filter changed the size it is shown
     * at. Once to a few times per file; not for a source without video.
     */
    "video.reconfigured": {
        /** The source it belongs to ({@link PlayerState.sourceId}). */
        sourceId: number;
        /** The decoded width in pixels. */
        width: number;
        /** The decoded height in pixels. */
        height: number;
        /** The width it is shown at, after aspect, rotation and the video filters (`0` while unknown). */
        displayWidth: number;
        /** The height it is shown at, after aspect, rotation and the video filters (`0` while unknown). */
        displayHeight: number;
        /** The frame rate the file declares, `null` when it declares none. */
        fps: number | null;
        /** The rotation the file asks for, in degrees (0, 90, 180 or 270). */
        rotation: number;
        /** The video is HDR (PQ or HLG transfer). */
        hdr: boolean;
    };
    /**
     * The decoded audio's parameters changed: a new source's audio is known,
     * another track plays, or the output was opened again. Not for a source
     * without audio.
     */
    "audio.reconfigured": {
        /** The source it belongs to ({@link PlayerState.sourceId}). */
        sourceId: number;
        /** The sample rate in Hz. */
        sampleRate: number;
        /** The number of channels, `null` while unknown. */
        channels: number | null;
        /** The sample format (`"floatp"`, `"s16"`…), `null` while unknown. */
        format: string | null;
    };
    /**
     * The current source's audio track list or its selected track changed:
     * the list of a new source is known, a track was added, another was
     * selected. Not when the list goes away (a source closes or a new one
     * loads; `source.ended` and `source.opening` say so).
     */
    "audio.tracks.changed": {
        /**
         * The source it belongs to ({@link PlayerState.sourceId}). When it is
         * the source of `plugin.player.state`, the SDK takes the tracks into
         * {@link PlayerState.audioTracks} first.
         */
        sourceId: number;
        /** Its audio tracks, as {@link PlayerState.audioTracks} lists them. */
        audioTracks: AudioTrack[];
    };
    /**
     * The subtitle track list or the primary or secondary selection changed
     * for a loaded source: its tracks are known, a track was loaded or
     * removed, another was selected. `state` is the subtitle state then; the
     * SDK takes it into `plugin.subtitles.state` first, so it can be passed
     * as `ifCurrent`.
     */
    "subtitles.changed": {
        /** The subtitle state as the change left it. */
        state: SubtitlesState;
    };
    /**
     * The main window's state changed: fullscreen, maximized or
     * picture-in-picture flipped (at once), or its video area changed size
     * (once, when the size has not changed for 300 ms, so a resize gesture
     * sends one event at its end). The SDK takes it into
     * `plugin.window.state` first.
     */
    "window.changed": WindowState;
    /**
     * A panel position was shown or hidden, docked or detached, another tab
     * became active, or a panel came or went. `backdrop` is the backdrop
     * panel's state, `null` without one.
     */
    "layout.changed": {
        /** Each position, `null` where it has no panel. */
        slots: {
            /** The bottom bar, `null` without a panel there. */
            readonly bottom: LayoutPosition | null;
            /** The sidebar, `null` without a panel there. */
            readonly sidebar: LayoutPosition | null;
            /** The adjust column, `null` without a panel there. */
            readonly adjust: LayoutPosition | null;
            /** The backdrop panel, `null` without one. */
            readonly backdrop: {
                /** Whether it shows now (nothing open, loading, or audio without a picture). */
                readonly effective: boolean;
            } | null;
        };
    };
    /**
     * The audio output devices changed: one was plugged in or removed, or
     * the device in use changed (`setAudioDevice`, or the chosen one went
     * away and the system default plays). Checked once a second. The SDK
     * takes `requested` and `active` into {@link PlayerState.audioOutput}
     * first.
     */
    "audio.devices.changed": {
        /** The devices, as {@link Player.audioDevices} lists them. */
        devices: AudioDevice[];
        /** The device {@link Player.setAudioDevice} asked for this run, `null` for the system default. */
        requested: string | null;
        /** The device in use, `null` for the system default. */
        active: string | null;
    };
    /**
     * The player started: once per run, after its start-up settled, behind
     * everything start-up does.
     */
    "app.started": {
        /** This run's player version ({@link App.version}). */
        version: string;
        /** The player version of the last run with this profile, `null` on its first run. */
        previous: string | null;
    };
}
/**
 * A value of mpv, as JSON: what a property holds, a command returns or an
 * argument of `set` is (mpv's "node": nothing, a flag, a number, a string,
 * a list or a map of them).
 *
 * @since 1.8.0
 * @category Playback
 */
export type MpvValue = null | boolean | number | string | MpvValue[] | {
    [key: string]: MpvValue;
};
/**
 * `plugin.mpv`: mpv's own commands and properties, sent to the player's
 * mpv as they are.
 *
 * @example Turn mpv's debanding on and show whether it took effect
 * A plugin offers mpv's `deband` option, which the plugin API has no member
 * for. `set` writes the property and `get` reads it back; the names and
 * the values are mpv's.
 * ```ts
 * await plugin.mpv.set("deband", true);
 * const on = await plugin.mpv.get("deband");
 * await plugin.osd.show(on ? "Debanding on" : "Debanding off");
 * ```
 *
 * @remarks
 * The channel is the SDK's contract: four members, their errors, what is
 * refused and who owns what. The names, the arguments and what they do are
 * mpv's, as its manual describes them for the mpv the player ships
 * ([commands](https://mpv.io/manual/stable/#list-of-input-commands),
 * [properties](https://mpv.io/manual/stable/#properties),
 * [options](https://mpv.io/manual/stable/#options)); they can change with
 * a player version, which the SDK does not track. Prefer a typed member
 * where one exists ({@link Player}, {@link Scope.video}, {@link Scope.subtitles}):
 * it is checked, tested by {@link "@vestra-player/sdk/testing"!TestHost | TestHost} and reaches snapshots and
 * exports, which a filter added here does not.
 *
 * Refused with code `refused` (the message names the command or property
 * and why): what starts a program, loads scripts or configuration, opens a
 * control channel, makes the player write or delete files, ends the player,
 * drives its keyboard and mouse, reaches the clipboard, or changes what the
 * player manages itself (the source and the playlist, the position, the
 * tracks, the output, the window, the subtitle style, the renderer options
 * of {@link Scope.video}, its own filters). A plugin does the first four with
 * Node; the last has a typed member. Reading is not refused, except the
 * clipboard. The full table is in [mpv](../../../docs/reference/mpv.md).
 *
 * Filters: `["vf", "add", "@label:…"]` (and `af`; `add`, `pre`, `toggle`,
 * `remove`) with a label of the plugin's own, not starting with `vestra-`
 * and not `all`.
 * A labelled filter belongs to the plugin that added it: another plugin
 * cannot change it (`conflict`), and the player removes it when the plugin
 * stops. The player's own filters (the typed chains of {@link Scope.video},
 * the upscaler, motion smoothing) stay in the chain beside it.
 *
 * A property a plugin set keeps its value after the plugin stops, until
 * the player quits; a plugin that wants it back sets it back. Observers end with the plugin.
 * A filter or an observer keeps the plugin running from the moment it is
 * added for the rest of that run, also after it is removed: the player
 * judges again at the plugin's next start.
 *
 * @see [mpv](../../../docs/reference/mpv.md)
 * @since 1.8.0
 * @category Playback
 */
export interface Mpv {
    /**
     * Run an mpv command: its name, then its arguments, as mpv's manual lists
     * them. Resolves with the command's result (`null` for most).
     *
     * @param args - The command's name and its arguments: strings, numbers
     *   or booleans. The first is the command itself: mpv would take a
     *   prefix word (`no-osd`, `async`, `raw`…) off the front and run what
     *   follows, so the channel refuses one there (`invalid`). Arguments are
     *   not expanded (`${property}` stays text).
     * @returns What the command returns.
     *
     * @example Add a filter of the plugin's own and remove it again
     * A plugin sharpens the picture with an FFmpeg filter the typed chain
     * does not offer, and takes it out when the user switches it off. The
     * label makes the filter the plugin's: the player removes it by itself
     * when the plugin stops.
     * ```ts
     * await plugin.mpv.command(["vf", "add", "@crisp:lavfi=[cas=strength=0.6]"]);
     * // later
     * await plugin.mpv.command(["vf", "remove", "@crisp"]);
     * ```
     *
     * @throws `invalid` (rejects) Not an array of a name and up to 31
     *   arguments, or an argument that is not a string, number or boolean.
     * @throws `refused` (rejects) A command the channel does not carry; the
     *   message names it and why.
     * @throws `conflict` (rejects) A filter label another plugin owns.
     * @throws `backend` (rejects) mpv failed the command; `message` is
     *   mpv's error ("mpv: invalid parameter").
     * @since 1.8.0
     */
    command(args: readonly (string | number | boolean)[]): Promise<MpvValue>;
    /**
     * Read an mpv property now.
     *
     * @param name - The property, as mpv names it (`"estimated-vf-fps"`,
     *   `"video-params/w"`).
     * @returns Its value.
     *
     * @example Show the decoder in use
     * A statistics panel reads which hardware decoder mpv uses now.
     * `get` resolves with mpv's value: here a string, `"no"` without one.
     * ```ts
     * const decoder = await plugin.mpv.get("hwdec-current");
     * await plugin.osd.show("Decoder: {}", [String(decoder)]);
     * ```
     *
     * @throws `invalid` (rejects) Not a property name.
     * @throws `refused` (rejects) The clipboard's properties.
     * @throws `backend` (rejects) mpv has no such property, or it has no
     *   value now ("mpv: property not found", "mpv: property unavailable").
     * @since 1.8.0
     */
    get(name: string): Promise<MpvValue>;
    /**
     * Set an mpv property (or option). It keeps the value after the plugin
     * stops, until the player quits.
     *
     * @param name - The property, as mpv names it.
     * @param value - Its new value, in the type mpv has for it.
     *
     * @example Use a sharper scaler while a panel is open
     * A plugin switches mpv's scaler and puts the old one back when its
     * panel closes. The value is read first, since `set` does not undo
     * itself.
     * ```ts
     * const before = await plugin.mpv.get("scale");
     * await plugin.mpv.set("scale", "ewa_lanczossharp");
     * // when the panel closes
     * await plugin.mpv.set("scale", before);
     * ```
     *
     * @throws `invalid` (rejects) Not a property name, or no value.
     * @throws `refused` (rejects) A property the channel does not carry; the
     *   message names it and why.
     * @throws `backend` (rejects) mpv refused the value or has no such
     *   property; `message` is mpv's error.
     * @since 1.8.0
     */
    set(name: string, value: MpvValue): Promise<void>;
    /**
     * Hear an mpv property's value now and after each change. The player
     * sends the newest value at most every 100 ms. From the first listener
     * on the player keeps the plugin running for the rest of the run, also
     * after the handle is disposed. As after every handler, an update pass
     * follows each call of the listener.
     *
     * @param name - The property, as mpv names it.
     * @param listener - Receives the value: first the current one, then
     *   each change. A listener added while the plugin already observes the
     *   property gets its current value too, just after `observe` returns.
     * @returns A handle that stops listening; it is disposed with the scope.
     *
     * @example Follow the frame rate after filters
     * A panel shows the frame rate mpv measures behind its filter chain.
     * The listener runs with the current value and again whenever it
     * changes; a failure to observe goes to `plugin.onError`.
     * ```ts
     * declare const panel: Panel;
     * // ---cut---
     * plugin.mpv.observe("estimated-vf-fps", (fps) => {
     *   panel.set({ fps: typeof fps === "number" ? fps.toFixed(1) : "—" });
     * });
     * ```
     *
     * @throws `invalid` (throws) Not a property name, or no listener.
     * @throws `refused` (throws) The clipboard's properties.
     * @throws `limit` (through `onError`) More than 64 properties observed
     *   by this plugin.
     * @since 1.8.0
     */
    observe(name: string, listener: (value: MpvValue) => void): Disposable;
}
