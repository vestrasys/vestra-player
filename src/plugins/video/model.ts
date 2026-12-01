import type { RenderSettings, VideoNode } from "@vestra-player/sdk";

// ---------------------------------------------------------------- colour (色彩 page, E02)

/** Colour sliders in −100…100; presets and Q replace all of it. */
export interface Picture {
  brightness: number;
  contrast: number;
  saturation: number;
  hue: number;
  gamma: number;
}

export const defaults: Picture = {
  brightness: 0,
  contrast: 0,
  saturation: 0,
  hue: 0,
  gamma: 0,
};

/** Presets never change the hue (E02): it is 0 in every one. */
export const presets: Record<string, Picture> = {
  original: { ...defaults },
  vivid: { ...defaults, contrast: 15, saturation: 20 },
  cinema: { ...defaults, contrast: 8, saturation: -12, gamma: -5 },
  soft: { ...defaults, contrast: -8 },
};

export const clamp = (n: number, min: number, max: number) =>
  Math.min(max, Math.max(min, Number.isFinite(n) ? n : min));

// ---------------------------------------------------------------- effects (效果 page, E04–E06)

export interface Effects {
  /** E18 倍帧: the switch only; the node also needs the source frame rate (`blendFps`). */
  frameBlend: boolean;
  /** The GPU effects (#506): GPU rendering only, never in the filter chain. */
  gpu: GpuEffects;
}
export const defaultEffects = (): Effects => ({
  frameBlend: false,
  gpu: defaultGpuEffects(),
});

// ---------------------------------------------------------------- GPU effects (#506)

/** A switch with a remembered 0–100 strength; off keeps the strength. */
export type Toggle = { on: boolean; strength: number };
export const DENOISE_MODES = ["light", "strong"] as const;
export type DenoiseMode = (typeof DENOISE_MODES)[number];
/**
 * The Effects chips that run on the GPU: Sharpen and Deband are mpv options, Edges (AMD
 * FidelityFX CAS), Blur (a Gaussian of our own) and Denoise (AN3223's non-local means) are mpv
 * user shaders through the plugin's shader handle. Saved as `effects.gpu` (settings before 1.1.17
 * held CPU filters under other keys, which stay unread).
 */
export interface GpuEffects {
  sharpen: Toggle;
  edges: Toggle;
  blur: Toggle;
  deband: Toggle;
  denoise: { on: boolean; mode: DenoiseMode };
}
export const defaultGpuEffects = (): GpuEffects => ({
  sharpen: { on: false, strength: 50 },
  edges: { on: false, strength: 50 },
  blur: { on: false, strength: 30 },
  deband: { on: false, strength: 40 },
  denoise: { on: false, mode: "light" },
});
/** The GPU effects with a strength row (the panel's field names). */
export const GPU_STRENGTHS = ["sharpen", "edges", "blur", "deband"] as const;
export type GpuStrength = (typeof GPU_STRENGTHS)[number];
/** Any GPU effect is switched on. */
export const anyGpuEffect = (g: GpuEffects) => GPU_STRENGTHS.some((name) => g[name].on) || g.denoise.on;

const strengthOf = (t: Toggle) => Math.round(clamp(t.strength, 0, 100));
/**
 * The fixed levels of the shader effects and of Deband: each runtime change of a shader list or
 * an mpv option makes the renderer drop about 10–12 frames once, and mpv caches a shader by its
 * path, so a strength maps to a few levels (a level is a file of its own) and a drag inside one
 * level changes nothing. Edges: 5 levels (CAS `SHARPENING` 0, 0.25 … 1; upstream's file says 0).
 */
export const edgesLevel = (t: Toggle) => Math.round(strengthOf(t) / 25);
/** Blur: 10 levels, sigma 0.5–5 source pixels (30, the default, is 1.5). */
export const blurLevel = (t: Toggle) => clamp(Math.round(strengthOf(t) / 10), 1, 10);
export const blurSigma = (level: number) => level / 2;
/** Blur's kernel radius in pixels: 3 sigma, at least 1. */
export const blurRadius = (level: number) => Math.max(1, Math.ceil(3 * blurSigma(level)));
/**
 * Deband: 5 levels of mpv's `deband-iterations`, `deband-threshold` and `deband-range`; level 1
 * is mpv's own default (1, 48, 16), 0 milder, 4 strong (still 60 fps at 4K in the #506
 * measurements, which ran 4 iterations at threshold 64).
 */
export const DEBAND_LEVELS = [
  { iterations: 1, threshold: 32, range: 16 },
  { iterations: 1, threshold: 48, range: 16 },
  { iterations: 2, threshold: 48, range: 16 },
  { iterations: 3, threshold: 64, range: 20 },
  { iterations: 4, threshold: 80, range: 24 },
] as const;
export const debandLevel = (t: Toggle) => Math.round(strengthOf(t) / 25);
/** mpv's `sharpen` (an unsharp mask on the scaled picture): strength 0–100 → 0–1. */
export const sharpenAmount = (t: Toggle) => strengthOf(t) / 100;

/** mpv's equalizer and the other options this plugin sets; `NEUTRAL_MPV` is mpv's default for each. */
export type MpvOptions = Record<string, number | boolean>;
export const NEUTRAL_MPV: Readonly<MpvOptions> = {
  brightness: 0,
  contrast: 0,
  saturation: 0,
  gamma: 0,
  hue: 0,
  sharpen: 0,
  deband: false,
  // Deband's tuning (video/out/gpu/video_shaders.c), back to mpv's defaults while Deband is off.
  "deband-iterations": 1,
  "deband-threshold": 48,
  "deband-range": 16,
};

/**
 * The colour sliders as mpv's equalizer (GPU rendering), close to what the lavfi `eq` / `hue`
 * nodes do under software rendering (`nodesFor`):
 * - brightness: lavfi adds slider/100 to the luma; mpv adds brightness/100 → the slider itself.
 * - contrast: lavfi scales the luma by k = 2^(slider/100) about mid-grey; mpv scales the whole
 *   picture (chroma too) by 1 + contrast/100 about black. So contrast = (k − 1)·100, the
 *   brightness gets +50·(1 − k) (the pivot back at mid-grey) and the saturation is divided by k
 *   (the chroma back to lavfi's), each clamped to mpv's −100…100.
 * - saturation: lavfi's factor s = 1 + slider/100; mpv's is 1 + saturation/100. With negative
 *   contrast (k < 1) the full compensation s/k would pass mpv's top (factor 2) and leave the upper
 *   saturation range without effect, so it stops before that: the neutral saturation gets
 *   min(1/k, 1.5) and the range above it goes on linearly to 2, so the slider always responds.
 * - gamma: lavfi raises the luma to 1/2^(slider/100); mpv raises RGB to 1/8^(gamma/100), so
 *   gamma = slider/3.
 * - hue: lavfi turns (U, V) by slider·1.8°; mpv's equalizer turns them by −hue·1.8° (its matrix
 *   rotates the columns: video/csputils.c), so hue = −slider.
 */
export function colourOptions(p: Picture): MpvOptions {
  const slider = (n: number) => clamp(n, -100, 100);
  const k = 2 ** (slider(p.contrast) / 100);
  const s = 1 + slider(p.saturation) / 100;
  // k ≥ 1: s/k stays within 0–2. k < 1: s/k up to the neutral saturation (capped), then linear to 2.
  const neutral = Math.min(1 / k, 1.5);
  const chroma = k >= 1 ? s / k : s <= 1 ? s * neutral : neutral + (s - 1) * (2 - neutral);
  const two = (n: number) => round(clamp(n, -100, 100), 2) + 0; // + 0: no -0
  return {
    brightness: two(slider(p.brightness) + 50 * (1 - k)),
    contrast: two((k - 1) * 100),
    saturation: two((chroma - 1) * 100),
    gamma: two(slider(p.gamma) / 3),
    hue: two(-Math.round(slider(p.hue))),
  };
}

/**
 * Every mpv option this plugin wants now. `on`: picture effects enabled and the effects run on
 * the GPU; otherwise every option at its neutral value (the values outlive the plugin, so they
 * are written back). Deband's three tuning options follow its level while it is on and go back to
 * mpv's defaults with it.
 */
export function mpvOptionsFor(look: Look, on: boolean): MpvOptions {
  if (!on) return { ...NEUTRAL_MPV };
  const g = look.effects.gpu;
  const options: MpvOptions = { ...NEUTRAL_MPV, ...colourOptions(look.picture), sharpen: g.sharpen.on ? sharpenAmount(g.sharpen) : 0, deband: g.deband.on };
  if (g.deband.on) {
    const level = DEBAND_LEVELS[debandLevel(g.deband)]!;
    options["deband-iterations"] = level.iterations;
    options["deband-threshold"] = level.threshold;
    options["deband-range"] = level.range;
  }
  return options;
}

/**
 * One shader file of the effects handle: `file` is its name, `derived` says it is written into the
 * data directory from a template (`template` in the package's shaders/ folder, with `defines`
 * replaced); otherwise it is the package's own file, used as it is.
 */
export type EffectShader =
  | { effect: "denoise"; file: string; derived: false }
  | { effect: "edges" | "blur"; file: string; derived: true; template: string; defines: Record<string, string>; dropWhen: boolean };

/** The package's shader files (paths relative to the plugin's directory). */
export const SHADER_FILES = {
  cas: "shaders/cas/CAS.glsl",
  blur: "shaders/blur/blur.glsl",
  light: "shaders/nlmeans/nlmeans_light.glsl",
  strong: "shaders/nlmeans/nlmeans.glsl",
} as const;

/**
 * The effects handle's list, in the order mpv should run them (#506): Denoise (LUMA and CHROMA,
 * before upscaling) → Edges (CAS, LUMA) → Blur (MAIN). Deband and Sharpen are mpv options and run
 * at their own fixed places (deband first, sharpen after the colour conversion).
 */
export function effectShaders(g: GpuEffects): EffectShader[] {
  const list: EffectShader[] = [];
  if (g.denoise.on) list.push({ effect: "denoise", file: SHADER_FILES[g.denoise.mode], derived: false });
  if (g.edges.on) {
    const level = edgesLevel(g.edges);
    list.push({
      effect: "edges",
      file: `edges-${level}.glsl`,
      derived: true,
      template: SHADER_FILES.cas,
      defines: { SHARPENING: (level / 4).toFixed(2) },
      // Upstream runs CAS only on video shown at its own size (`//!WHEN`); here it always runs.
      dropWhen: true,
    });
  }
  if (g.blur.on) {
    const level = blurLevel(g.blur);
    list.push({
      effect: "blur",
      file: `blur-${level}.glsl`,
      derived: true,
      template: SHADER_FILES.blur,
      defines: { SIGMA: blurSigma(level).toFixed(1), RADIUS: String(blurRadius(level)) },
      dropWhen: false,
    });
  }
  return list;
}

/**
 * A derived shader file: the template with each `#define NAME value` of `defines` set (every
 * occurrence; each name must occur) and, with `dropWhen`, its `//!WHEN` lines removed. Line ends
 * stay as the template has them.
 */
export function deriveShader(template: string, defines: Record<string, string>, dropWhen: boolean): string {
  let text = template;
  for (const [name, value] of Object.entries(defines)) {
    const pattern = new RegExp(`^(#define ${name}[ \\t]+)[^ \\t\\r\\n/]+`, "gm");
    if (!pattern.test(text)) throw new Error(`the shader template has no #define ${name}`);
    text = text.replace(pattern, `$1${value}`);
  }
  if (dropWhen) text = text.replace(/^\/\/!WHEN[^\n]*\n/gm, "");
  return text;
}

// ---------------------------------------------------------------- picture (画面 page, E08–E10, E12)

export const ROTATIONS = [0, 90, 180, 270] as const;
export type Rotation = (typeof ROTATIONS)[number];
/** Flip and rotation are per source: a new source starts upright and unflipped. */
export interface Geometry {
  flipH: boolean;
  flipV: boolean;
  rotate: Rotation;
}
export const upright = (): Geometry => ({ flipH: false, flipV: false, rotate: 0 });

export const DEINTERLACE_MODES = [
  { id: "auto", label: "Auto", osd: "Deinterlace: auto" },
  { id: "on", label: "Always", osd: "Deinterlace: always" },
  { id: "off", label: "Never", osd: "Deinterlace: never" },
] as const;
export type DeinterlaceMode = (typeof DEINTERLACE_MODES)[number]["id"];
export const DEINTERLACE_OUTPUTS = [
  { id: "frame", label: "By Frame", osd: "Deinterlace output: by frame" },
  { id: "field", label: "By Field (Double Rate)", osd: "Deinterlace output: by field (double rate)" },
] as const;
export type DeinterlaceOutput = (typeof DEINTERLACE_OUTPUTS)[number]["id"];
export type Deinterlace = { mode: DeinterlaceMode; output: DeinterlaceOutput };

/** `label` is the ratio itself (not translated); `pad` and `crop` are the 裁剪/拉伸 menu titles. */
export const RATIOS = [
  { label: "4:3", aspect: 4 / 3, pad: "Stretch to 4:3", crop: "Crop to 4:3" },
  { label: "16:9", aspect: 16 / 9, pad: "Stretch to 16:9", crop: "Crop to 16:9" },
  { label: "16:10", aspect: 16 / 10, pad: "Stretch to 16:10", crop: "Crop to 16:10" },
  { label: "1.85:1", aspect: 1.85, pad: "Stretch to 1.85:1", crop: "Crop to 1.85:1" },
  { label: "2.35:1", aspect: 2.35, pad: "Stretch to 2.35:1", crop: "Crop to 2.35:1" },
] as const;
export const REFRAME_MODES = ["none", "pad", "crop"] as const;
export type ReframeMode = (typeof REFRAME_MODES)[number];
/** E12: pad or crop to one of `RATIOS`; x, y place the picture, 0–100 % (50 = centred). */
export type Reframe = { mode: ReframeMode; ratio: number; x: number; y: number };
export const POSITION_STEP = 5;

/** The OSD after a 裁剪/拉伸 change (裁剪/拉伸: 按 16:9 拉伸): a template and its argument, the ratio. */
export function reframeMessage(reframe: Reframe) {
  const args = [RATIOS[reframe.ratio]!.label];
  if (reframe.mode === "none") return { text: "Crop/stretch: none", args } as const;
  return reframe.mode === "pad" ? ({ text: "Crop/stretch: stretch to {}", args } as const) : ({ text: "Crop/stretch: crop to {}", args } as const);
}

// ---------------------------------------------------------------- 倍帧 (E18)

/** At or above this source rate 倍帧 adds no node (当前帧率已足够). */
export const BLEND_ENOUGH = 50;
/**
 * The frameBlend rate for a source rate: min(2 × rate, 60), at least the host's
 * 24; an unknown rate counts as 30. `null` when the source is smooth enough.
 */
export function blendFps(sourceFps: number | null) {
  const rate = sourceFps !== null && Number.isFinite(sourceFps) && sourceFps > 0 ? sourceFps : 30;
  if (rate >= BLEND_ENOUGH) return null;
  return Math.max(24, Math.min(Math.round(rate * 2), 60));
}

// ---------------------------------------------------------------- display layer (E11, E13)

/** `label` is the OSD text and the window's choice; the 比例 menu titles `fill` 填满窗口（裁去多余）. */
export const FITS = [
  { id: "keep", label: "Keep Aspect Ratio", menu: "Keep Aspect Ratio" },
  { id: "stretch", label: "Ignore Aspect Ratio", menu: "Ignore Aspect Ratio" },
  { id: "fill", label: "Fill Window", menu: "Fill Window (Crop Excess)" },
] as const;
export type Fit = (typeof FITS)[number]["id"];
/** E11, global: `aspect` null = 按来源; `customAspect` is the last 自定义 text ("" = none). */
export interface Display {
  aspect: number | null;
  customAspect: string;
  fit: Fit;
}
export const defaultDisplay = (): Display => ({ aspect: null, customAspect: "", fit: "keep" });
/** E13, per source: zoom 0.25–4, pan −1–1 (fractions of the shown video). */
export interface Frame {
  zoom: number;
  panX: number;
  panY: number;
}
export const centred = (): Frame => ({ zoom: 1, panX: 0, panY: 0 });
export const ZOOM_STEP = 1.05;
export const PAN_STEP = 0.01;
export const ZOOM_MIN = 0.25;
export const ZOOM_MAX = 4;
/**
 * A framing the Picture panel's geometry editor asks for (a drag, a corner, the wheel): zoom
 * kept to 0.25–4 (4 decimals), pan to −1–1 (3 decimals, finer than the keys' 1 % steps so a
 * drag moves smoothly). Anything not a number keeps the current value.
 */
export function framed(current: Frame, zoom: number, panX: number, panY: number): Frame {
  const keep = (value: number, fallback: number) => (Number.isFinite(value) ? value : fallback);
  return {
    zoom: Math.round(clamp(keep(zoom, current.zoom), ZOOM_MIN, ZOOM_MAX) * 10000) / 10000,
    panX: Math.round(clamp(keep(panX, current.panX), -1, 1) * 1000) / 1000,
    panY: Math.round(clamp(keep(panY, current.panY), -1, 1) * 1000) / 1000,
  };
}
/** The editor's frames choice: 0 off, 1 frame doubling, 2 motion interpolation (they exclude each other, E18). */
export const framesIndex = (effects: Effects, render: Render) => (effects.frameBlend ? 1 : render.interpolation ? 2 : 0);
export const ASPECT_MIN = 0.25;
export const ASPECT_MAX = 4;

/** "21:9", "2.39" (also "21/9", full-width colon) → the ratio, or null when it is not one in 0.25–4. */
export function parseAspect(text: string): number | null {
  const t = text.trim().replace("：", ":").replace("/", ":");
  const number = /^\d+(?:\.\d+)?$|^\.\d+$/;
  let value: number;
  if (t.includes(":")) {
    const [w, h, ...rest] = t.split(":").map((part) => part.trim());
    if (rest.length > 0 || !number.test(w ?? "") || !number.test(h ?? "")) return null;
    value = Number(w) / Number(h);
  } else {
    if (!number.test(t)) return null;
    value = Number(t);
  }
  if (!Number.isFinite(value) || value < ASPECT_MIN || value > ASPECT_MAX) return null;
  return round(value);
}

/** The 宽高比 choice: 0 按来源, 1–5 `RATIOS`, 6 自定义. */
export function aspectIndex(display: Display) {
  if (display.aspect === null) return 0;
  const preset = RATIOS.findIndex((r) => Math.abs(r.aspect - display.aspect!) < 1e-3);
  return preset >= 0 ? preset + 1 : RATIOS.length + 1;
}
/** The OSD after a 宽高比 change (宽高比：默认, 宽高比：4:3 …, 宽高比：自定义 - 21:9): a template and its argument. */
export function aspectMessage(display: Display) {
  const index = aspectIndex(display);
  if (index === 0) return { text: "Aspect ratio: Default", args: [] } as const;
  return index <= RATIOS.length
    ? ({ text: "Aspect ratio: {}", args: [RATIOS[index - 1]!.label] } as const)
    : ({ text: "Aspect ratio: Custom - {}", args: [display.customAspect] } as const);
}
/** Shift+F6: 默认 → 4:3 → … → 2.35:1 → (自定义, once set) → 默认. */
export function nextAspect(display: Display): number | null {
  const custom = parseAspect(display.customAspect);
  const cycle: (number | null)[] = [null, ...RATIOS.map((r) => r.aspect), ...(custom === null ? [] : [custom])];
  const index = aspectIndex(display);
  const at = index <= RATIOS.length ? index : cycle.length - 1;
  return cycle[(at + 1) % cycle.length]!;
}

// ---------------------------------------------------------------- GPU render options (E16, E17, E18 运动补偿)

/** `osd` after a change, `sdr` the same on a source known not to be HDR. */
export const TONE_MAPPINGS = [
  { id: "auto", label: "Auto", osd: "HDR tone mapping: auto", sdr: "HDR tone mapping: auto (not an HDR source)" },
  { id: "off", label: "Off", osd: "HDR tone mapping: off", sdr: "HDR tone mapping: off (not an HDR source)" },
  { id: "bt.2390", label: "BT.2390", osd: "HDR tone mapping: BT.2390", sdr: "HDR tone mapping: BT.2390 (not an HDR source)" },
  { id: "hable", label: "Hable", osd: "HDR tone mapping: Hable", sdr: "HDR tone mapping: Hable (not an HDR source)" },
  { id: "mobius", label: "Mobius", osd: "HDR tone mapping: Mobius", sdr: "HDR tone mapping: Mobius (not an HDR source)" },
  { id: "reinhard", label: "Reinhard", osd: "HDR tone mapping: Reinhard", sdr: "HDR tone mapping: Reinhard (not an HDR source)" },
  { id: "clip", label: "Clip", osd: "HDR tone mapping: clip", sdr: "HDR tone mapping: clip (not an HDR source)" },
] as const satisfies readonly { id: RenderSettings["toneMapping"]; label: string; osd: string; sdr: string }[];
export type ToneMapping = (typeof TONE_MAPPINGS)[number]["id"];
export const PEAK_MIN = 100;
export const PEAK_MAX = 400;
export const PEAK_DEFAULT = 203;
export const MAX_SHADERS = 16;
/** Global; `shaders` are file names in `<dataDirectory>/shaders/`, kept while the switch is off. */
export interface Render {
  toneMapping: ToneMapping;
  targetPeak: number;
  peakDetect: boolean;
  shadersEnabled: boolean;
  shaders: string[];
  interpolation: boolean;
  /** AI Upscaling (RTX Video Super Resolution) is chosen; asked for again at each start. */
  upscaling: boolean;
}
export const defaultRender = (): Render => ({
  toneMapping: "auto",
  targetPeak: PEAK_DEFAULT,
  peakDetect: true,
  shadersEnabled: false,
  shaders: [],
  interpolation: false,
  upscaling: false,
});
/** 100–400 nits in steps of 10; 203 (BT.2408 reference white) stays as it is. */
export const peakOf = (n: number) => (n === PEAK_DEFAULT ? n : clamp(Math.round(n / 10) * 10, PEAK_MIN, PEAK_MAX));
/** `stats().video.transfer` of an HDR source (HDR10 / HLG). */
export const isHdr = (transfer: string | null | undefined) => transfer === "pq" || transfer === "hlg";
/** A user shader's file name: a plain name (no folder part, not hidden) ending in .glsl or .hook. */
export const isShaderName = (name: string) =>
  /^[^/\\.][^/\\]*\.(glsl|hook)$/i.test(name);
/** The 着色器 list after `names`: unique, at most `MAX_SHADERS`. */
export function shaderList(names: unknown): string[] {
  if (!Array.isArray(names)) return [];
  const out: string[] = [];
  for (const name of names) if (typeof name === "string" && isShaderName(name) && !out.includes(name)) out.push(name);
  return out.slice(0, MAX_SHADERS);
}

// ---------------------------------------------------------------- the chain

/** Everything the chain is computed from. */
export interface Look {
  picture: Picture;
  effects: Effects;
  deinterlace: Deinterlace;
  reframe: Reframe;
  geometry: Geometry;
  display: Display;
  render: Render;
}
export const defaultLook = (): Look => ({
  picture: { ...defaults },
  effects: defaultEffects(),
  deinterlace: { mode: "auto", output: "frame" },
  reframe: { mode: "none", ratio: 1, x: 50, y: 50 },
  geometry: upright(),
  display: defaultDisplay(),
  render: defaultRender(),
});

const round = (n: number, digits = 4) => Math.round(n * 10 ** digits) / 10 ** digits;
/** The eq fields (brightness, contrast, saturation, gamma; hue has its own node). */
const EQ_FIELDS = ["brightness", "contrast", "saturation", "gamma"] as const;
/** Every eq field at its default: the node would change nothing. */
export const eqNeutral = (p: Picture) => EQ_FIELDS.every((field) => clamp(p[field], -100, 100) === 0);

/**
 * One fixed order, never user-reorderable: deinterlace → reframe → transform → eq → hue.
 * Neutral or switched-off effects make no node: with every colour at its default there is
 * no eq node either (any filter in the chain makes the player decode with copy-back, which
 * costs zero-copy hardware decoding and slows exact seeks). Deinterlace Auto is the player's
 * own deinterlacer (`when: "auto"`), not a filter: it acts only on frames flagged interlaced,
 * always at field rate (so Output does not apply), and on its own keeps zero-copy decoding;
 * Always is `bwdif` on every frame with the Output setting. `keepEq` keeps an eq node at its
 * neutral values anyway: a slider dragged through 0 then updates in place instead of
 * removing and re-adding the node (each a chain rebuild) in the middle of the drag.
 * `blend` (E18, from `blendFps`) adds frameBlend last; the host keeps it last anyway.
 * `colour` false: the colours are mpv's equalizer (GPU rendering, `colourOptions`), so there is
 * no eq or hue node and the frames stay on the GPU.
 */
export function nodesFor(look: Look, blend: number | null = null, keepEq = false, colour = true): VideoNode[] {
  const { picture: p, effects: e, deinterlace, reframe, geometry: g } = look;
  const nodes: VideoNode[] = [];
  if (deinterlace.mode === "auto") nodes.push({ kind: "deinterlace", when: "auto", output: "field" });
  else if (deinterlace.mode === "on") nodes.push({ kind: "deinterlace", when: "all", output: deinterlace.output });
  if (reframe.mode !== "none")
    nodes.push({
      kind: "reframe",
      mode: reframe.mode,
      aspect: round(RATIOS[reframe.ratio]!.aspect),
      x: clamp(reframe.x, 0, 100) / 50 - 1,
      y: clamp(reframe.y, 0, 100) / 50 - 1,
    });
  if (g.rotate !== 0 || g.flipH || g.flipV) {
    // The host rotates first and flips after; the user flips first, so a
    // quarter turn swaps which axis the flip is on.
    const quarter = g.rotate === 90 || g.rotate === 270;
    nodes.push({ kind: "transform", rotate: g.rotate, flipH: quarter ? g.flipV : g.flipH, flipV: quarter ? g.flipH : g.flipV });
  }
  if (colour && (keepEq || !eqNeutral(p)))
    nodes.push({
      kind: "eq",
      brightness: clamp(p.brightness, -100, 100) / 100,
      contrast: 2 ** (clamp(p.contrast, -100, 100) / 100),
      saturation: 1 + clamp(p.saturation, -100, 100) / 100,
      gamma: 2 ** (clamp(p.gamma, -100, 100) / 100),
    });
  const hue = Math.round(clamp(p.hue, -100, 100));
  if (colour && hue !== 0) nodes.push({ kind: "hue", degrees: round(hue * 1.8, 2) });
  if (e.frameBlend && blend !== null) nodes.push({ kind: "frameBlend", fps: blend });
  return nodes;
}

// ---------------------------------------------------------------- settings.json

/** Global settings (`settings.json`, version 1). Flip, rotation and zoom/pan are per source and not saved. */
export interface Stored {
  picture: Picture;
  effects: Effects;
  deinterlace: Deinterlace;
  reframe: Reframe;
  display: Display;
  render: Render;
  /** The Picture panel's Advanced section is open (closed by default). */
  advanced: boolean;
}

type Raw = Record<string, unknown>;
const record = (value: unknown): Raw =>
  value && typeof value === "object" && !Array.isArray(value) ? (value as Raw) : {};
const num = (value: unknown, fallback: number, min: number, max: number) =>
  typeof value === "number" && Number.isFinite(value) ? clamp(value, min, max) : fallback;
const oneOf = <T extends string>(value: unknown, allowed: readonly T[], fallback: T): T =>
  allowed.includes(value as T) ? (value as T) : fallback;
/** A switch and its 0–100 strength (a whole number); a broken part keeps the default. */
const toggle = (value: unknown, fallback: Toggle): Toggle => {
  const t = record(value);
  return { on: t.on === true, strength: Math.round(num(t.strength, fallback.strength, 0, 100)) };
};

/**
 * Lenient: a broken field falls back to its default. An unknown `version` starts
 * from the defaults (the file is only rewritten once the user changes something).
 */
export function parse(raw: unknown): Stored {
  const value = record(raw);
  const base = defaultLook();
  if (value.version !== undefined && value.version !== 1) return { ...stored(base), advanced: false };
  const p = record(value.picture);
  const picture: Picture = {
    brightness: num(p.brightness, 0, -100, 100),
    contrast: num(p.contrast, 0, -100, 100),
    saturation: num(p.saturation, 0, -100, 100),
    hue: Math.round(num(p.hue, 0, -100, 100)),
    gamma: num(p.gamma, 0, -100, 100),
  };
  // Settings written before 1.1.17 may hold the removed CPU effects (`picture.blurEnabled`,
  // `picture.blurStrength`, `effects.sharpen`, `edge`, `denoise`, `deblock`, `deband`): they
  // are not read, so they add nothing, and the next save leaves them out. The GPU effects
  // (1.1.18) are `effects.gpu`.
  const e = record(value.effects);
  const g = record(e.gpu);
  const gpuBase = base.effects.gpu;
  const denoise = record(g.denoise);
  const effects: Effects = {
    frameBlend: e.frameBlend === true,
    gpu: {
      sharpen: toggle(g.sharpen, gpuBase.sharpen),
      edges: toggle(g.edges, gpuBase.edges),
      blur: toggle(g.blur, gpuBase.blur),
      deband: toggle(g.deband, gpuBase.deband),
      denoise: { on: denoise.on === true, mode: oneOf(denoise.mode, DENOISE_MODES, gpuBase.denoise.mode) },
    },
  };
  const di = record(value.deinterlace);
  const deinterlace: Deinterlace = {
    mode: oneOf(di.mode, DEINTERLACE_MODES.map((m) => m.id), "auto"),
    output: oneOf(di.output, DEINTERLACE_OUTPUTS.map((m) => m.id), "frame"),
  };
  const r = record(value.reframe);
  const reframe: Reframe = {
    mode: oneOf(r.mode, REFRAME_MODES, "none"),
    ratio: Math.round(num(r.ratio, 1, 0, RATIOS.length - 1)),
    x: Math.round(num(r.x, 50, 0, 100)),
    y: Math.round(num(r.y, 50, 0, 100)),
  };
  const v = record(value.view);
  const customAspect = typeof v.customAspect === "string" && parseAspect(v.customAspect) !== null ? v.customAspect.trim() : "";
  const aspect =
    typeof v.aspect === "number" && Number.isFinite(v.aspect) && v.aspect >= ASPECT_MIN && v.aspect <= ASPECT_MAX ? round(v.aspect) : null;
  const display: Display = {
    aspect,
    // A ratio that is neither a preset nor the custom text becomes the custom text.
    customAspect:
      aspect !== null && aspectIndex({ aspect, customAspect, fit: "keep" }) > RATIOS.length && parseAspect(customAspect) !== aspect
        ? String(aspect)
        : customAspect,
    fit: oneOf(v.fit, FITS.map((f) => f.id), "keep"),
  };
  const rr = record(value.render);
  const render: Render = {
    toneMapping: oneOf(rr.toneMapping, TONE_MAPPINGS.map((t) => t.id), "auto"),
    targetPeak: peakOf(num(rr.targetPeak, PEAK_DEFAULT, PEAK_MIN, PEAK_MAX)),
    peakDetect: rr.peakDetect !== false,
    shadersEnabled: rr.shadersEnabled === true,
    shaders: shaderList(rr.shaders),
    interpolation: rr.interpolation === true,
    upscaling: rr.upscaling === true,
  };
  // 倍帧 and 运动补偿 exclude each other; a file with both keeps 倍帧.
  if (effects.frameBlend) render.interpolation = false;
  // Settings from before 1.1.13 have no `advanced` but the old window's page (`tab`): one left on
  // its Advanced page (3) opens the panel's Advanced section; the other pages are not read.
  const advanced = typeof value.advanced === "boolean" ? value.advanced : value.tab === 3;
  return { picture, effects, deinterlace, reframe, display, render, advanced };
}

const stored = (look: Look): Omit<Stored, "advanced"> => ({
  picture: look.picture,
  effects: look.effects,
  deinterlace: look.deinterlace,
  reframe: look.reframe,
  display: look.display,
  render: look.render,
});

/** The display settings are written as `view` (`view.aspect`, `view.customAspect`, `view.fit`). */
export const serialize = (look: Look, advanced: boolean) => {
  const { display, ...rest } = structuredClone(stored(look));
  return { version: 1, ...rest, view: display, advanced };
};

// ---------------------------------------------------------------- frame drops (E10 field output)

export type FrameCount = { shown: number; dropped: number };
/** More than 5 % of the frames since the last count were dropped. */
export function droppedTooMany(before: FrameCount, after: FrameCount) {
  const dropped = after.dropped - before.dropped;
  const total = dropped + (after.shown - before.shown);
  return total > 0 && dropped > 0 && dropped / total > 0.05;
}
