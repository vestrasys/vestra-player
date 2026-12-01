//! Typed filter adapter (host-internal).
//! Rendering or planning commands is NOT backend acceptance, frame visibility,
//! atomic application, rollback, or evidence of runtime algorithm correctness.
//! The caller owns revisions, source CAS, applied confirmation and restoration.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum VideoNode {
    /// FFmpeg eq units: additive brightness, contrast/saturation multipliers,
    /// and gamma exponent control. These are not UI percentage values.
    Eq {
        brightness: f64,
        contrast: f64,
        saturation: f64,
        gamma: f64,
    },
    /// Isotropic sigma in pixels; the same sigma is written to sigmaV.
    Gblur {
        sigma: f64,
        steps: u8,
    },
    /// Hue rotation in degrees (FFmpeg `hue=h`), changeable while playing.
    Hue {
        degrees: f64,
    },
    /// `unsharp` luma amount with a 3x3 (`small`) or 7x7 (`large`) matrix.
    Sharpen {
        amount: f64,
        size: SharpenSize,
    },
    /// `hqdn3d` strengths.
    Denoise {
        luma_spatial: f64,
        chroma_spatial: f64,
        luma_temporal: f64,
        chroma_temporal: f64,
    },
    Deblock {
        strength: DeblockStrength,
    },
    /// `deband` threshold (all planes) and range in pixels.
    Deband {
        threshold: f64,
        range: f64,
    },
    /// Applied after the host's own source orientation.
    Transform {
        rotate: u16,
        flip_h: bool,
        flip_v: bool,
    },
    /// BWDIF for `interlaced` and `all`. `auto` is the player's own
    /// deinterlacer (mpv `deinterlace=auto`): decided per frame, the
    /// decoder's hardware deinterlacer where frames stay on the GPU, one
    /// frame per field, before every chain; it needs no frames in memory.
    /// Offline (exports, processed snapshots) it is `bwdif` placed first.
    Deinterlace {
        when: DeinterlaceWhen,
        output: DeinterlaceOutput,
    },
    /// Crop to, or pad out to, a display aspect; `x`/`y` place the window
    /// (-1 left/top, 0 centre, 1 right/bottom).
    Reframe {
        mode: ReframeMode,
        aspect: f64,
        x: f64,
        y: f64,
    },
    /// Blended frame-rate conversion (FFmpeg `framerate=fps=N`), 24–120.
    /// At most one across all plugins; always placed after every chain.
    FrameBlend {
        fps: f64,
    },
    /// FFmpeg `convolution`: one integer matrix per plane (0–3 of the
    /// decoded format: luma, Cb, Cr, alpha for YUV), `None` or a missing
    /// entry leaves the plane as it is (SDK 1.5.39, player 0.5.20).
    Convolution {
        planes: Vec<Option<ConvolutionPlane>>,
    },
    /// FFmpeg `lut3d` with a `.cube` file. `file` is the canonical path the
    /// capability layer resolved inside the plugin's package or data
    /// directory (`plugin_files::lut`); here only its form is checked.
    Lut3d {
        file: String,
        interpolation: Lut3dInterpolation,
    },
}

/// One plane of a `convolution` node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConvolutionPlane {
    pub mode: ConvolutionMode,
    /// Integers; `square`: 9, 25 or 49 (3×3, 5×5, 7×7), row by row;
    /// `row`/`column`: an odd count 1–49.
    pub matrix: Vec<f64>,
    /// The sum is multiplied by it; 0: 1 / (sum of the matrix), or 1 when
    /// that is 0 (FFmpeg's default).
    pub rdiv: f64,
    /// Added after the multiplication, in the plane's sample units.
    pub bias: f64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConvolutionMode {
    Square,
    Row,
    Column,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Lut3dInterpolation {
    Nearest,
    Trilinear,
    Tetrahedral,
    Pyramid,
    Prism,
}

/// Bounds of the `convolution` and `lut3d` nodes (the SDK's
/// `VIDEO_PROCESSING_LIMITS` repeats them; host-agreement test).
pub const MATRIX_VALUE: f64 = 1024.0;
pub const MAX_RDIV: f64 = 256.0;
pub const MAX_BIAS: f64 = 65535.0;
/// Longest `lut3d` path in bytes.
pub const MAX_LUT_PATH: usize = 4096;

/// A path as one value of an FFmpeg filter option inside a filter graph:
/// quoted for the option parser (`'` written as `'\''`), then escaped for
/// the graph parser (`\ ' , ;` with a backslash). The player wraps the graph
/// in mpv's `[...]`, which ends at an unbalanced bracket, so paths with `[`
/// or `]` are refused before (`Lut3d` validation).
fn lavfi_path(path: &str) -> String {
    let quoted = format!("'{}'", path.replace('\'', r"'\''"));
    let mut escaped = String::with_capacity(quoted.len() + 8);
    for c in quoted.chars() {
        if matches!(c, '\\' | '\'' | ',' | ';') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

impl ConvolutionPlane {
    fn validate(&self, index: usize) -> Result<()> {
        let count = self.matrix.len();
        let sized = match self.mode {
            ConvolutionMode::Square => matches!(count, 9 | 25 | 49),
            ConvolutionMode::Row | ConvolutionMode::Column => count % 2 == 1 && count <= 49,
        };
        if !sized {
            return Err(ValidationError(format!(
                "convolution plane {index}: a square matrix has 9, 25 or 49 entries, a row or column an odd number up to 49 (got {count})"
            )));
        }
        for value in &self.matrix {
            integer(
                &format!("convolution plane {index} matrix entry"),
                *value,
                -MATRIX_VALUE,
                MATRIX_VALUE,
            )?;
        }
        range(
            &format!("convolution plane {index} rdiv"),
            self.rdiv,
            0.0,
            MAX_RDIV,
        )?;
        range(
            &format!("convolution plane {index} bias"),
            self.bias,
            0.0,
            MAX_BIAS,
        )
    }
    fn mode(&self) -> &'static str {
        match self.mode {
            ConvolutionMode::Square => "square",
            ConvolutionMode::Row => "row",
            ConvolutionMode::Column => "column",
        }
    }
}

/// The form of a `lut3d` file path: absolute, `.cube`, bounded, and
/// without characters the player's graph cannot carry (`[`, `]`, control
/// characters). Where it is and what it holds is checked when the request
/// arrives (`plugin_files::lut`).
pub fn lut_path(file: &str) -> Result<()> {
    if file.len() > MAX_LUT_PATH || file.chars().any(char::is_control) {
        return Err(ValidationError(format!(
            "lut3d file must be a path of at most {MAX_LUT_PATH} bytes without control characters"
        )));
    }
    if file.contains(['[', ']']) {
        return Err(ValidationError(
            "lut3d file path must not contain [ or ]".into(),
        ));
    }
    let path = std::path::Path::new(file);
    if !path.is_absolute() {
        return Err(ValidationError(
            "lut3d file must be an absolute path".into(),
        ));
    }
    if !path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cube"))
    {
        return Err(ValidationError("lut3d file must be a .cube file".into()));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SharpenSize {
    Small,
    Large,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeblockStrength {
    Weak,
    Strong,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeinterlaceWhen {
    Interlaced,
    All,
    /// The player's deinterlacer (`VideoNode::Deinterlace`); only with
    /// `DeinterlaceOutput::Field`.
    Auto,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeinterlaceOutput {
    Frame,
    Field,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReframeMode {
    Crop,
    Pad,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChannelMode {
    Stereo,
    Left,
    Right,
    Mono,
    Swap,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum AudioNode {
    Volume {
        gain_db: f64,
    },
    /// Frequency in Hz, dimensionless Q, gain in dB.
    Equalizer {
        frequency: f64,
        q: f64,
        gain_db: f64,
    },
    /// Frequency in Hz, dimensionless shelf slope, gain in dB.
    Treble {
        frequency: f64,
        slope: f64,
        gain_db: f64,
    },
    /// max_gain is linear amplitude, peak is a full-scale amplitude fraction.
    /// Frame length is fixed at 100ms and Gaussian size at 5 frames.
    Dynaudnorm {
        enabled: bool,
        max_gain: f64,
        peak: f64,
    },
    /// Channel routing on a stereo downmix: one side only, mono, swapped.
    Channels {
        mode: ChannelMode,
    },
}

/// Stable public ordering key. Owner instance generations are lifecycle guards
/// held by the caller, not sorting keys. No plugin identity has special behavior.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Resource<N> {
    pub manifest_id: String,
    pub resource_id: String,
    pub nodes: Vec<N>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "stage", content = "resources", rename_all = "lowercase")]
pub enum Descriptors {
    Video(Vec<Resource<VideoNode>>),
    Audio(Vec<Resource<AudioNode>>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationError(pub String);

impl std::fmt::Display for ValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ValidationError {}

type Result<T> = std::result::Result<T, ValidationError>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeCommand {
    pub target: String,
    pub option: &'static str,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdatePlan {
    Commands(Vec<RuntimeCommand>),
    /// Includes owner/resource topology changes and options without local mpv
    /// runtime evidence. The caller must separately validate reconfiguration.
    NeedsReconfigure,
}

#[derive(Clone)]
struct Parameter {
    name: &'static str,
    value: String,
    runtime: bool,
    /// The value as a runtime command (`vf-command`) argument when it differs
    /// from the graph form: a command takes the bare value, the graph quoted.
    command: Option<String>,
}
impl Parameter {
    fn command_value(&self) -> String {
        self.command.clone().unwrap_or_else(|| self.value.clone())
    }
}

fn parameter(name: &'static str, value: impl ToString, runtime: bool) -> Parameter {
    Parameter {
        name,
        value: value.to_string(),
        runtime,
        command: None,
    }
}

/// A runtime parameter whose graph form is `'{bare}'` and whose command form is `bare`.
fn quoted_live(name: &'static str, bare: String) -> Parameter {
    Parameter {
        name,
        value: format!("'{bare}'"),
        runtime: true,
        command: Some(bare),
    }
}

fn range(name: &str, value: f64, min: f64, max: f64) -> Result<()> {
    if !value.is_finite() || !(min..=max).contains(&value) {
        return Err(ValidationError(format!(
            "{name} must be finite in {min}..={max}"
        )));
    }
    Ok(())
}

/// One FFmpeg filter of a node. Most nodes are one filter; transform, reframe
/// and channels compose several. An empty parameter name is positional.
struct Filter {
    name: &'static str,
    parameters: Vec<Parameter>,
}

fn filter(name: &'static str, parameters: Vec<Parameter>) -> Filter {
    Filter { name, parameters }
}

/// A finite internal adapter; public callers cannot add filter/option strings.
trait Node {
    fn validate(&self) -> Result<()>;
    fn name(&self) -> &'static str;
    fn parameters(&self) -> Vec<Parameter>;
    fn filters(&self) -> Vec<Filter> {
        vec![filter(self.name(), self.parameters())]
    }
    /// Placed after all chains (keeps its place among such nodes).
    fn last(&self) -> bool {
        false
    }
    /// Placed before all chains (keeps its place among such nodes).
    fn first(&self) -> bool {
        false
    }
    /// Done by the player itself during playback (an mpv option), so left
    /// out of the player's graph; offline graphs keep its filters.
    fn by_player(&self) -> bool {
        false
    }
    /// Rules on one resource's nodes together.
    fn validate_chain(_nodes: &[Self]) -> Result<()>
    where
        Self: Sized,
    {
        Ok(())
    }
}

fn integer(name: &str, value: f64, min: f64, max: f64) -> Result<()> {
    range(name, value, min, max)?;
    if value.fract() != 0.0 {
        return Err(ValidationError(format!("{name} must be an integer")));
    }
    Ok(())
}

/// hqdn3d replaces a 0 strength with a derived default, so an explicit 0 is
/// sent as a strength too small to change any pixel.
fn strength(value: f64) -> f64 {
    if value == 0.0 { 0.001 } else { value }
}

impl Node for VideoNode {
    fn validate(&self) -> Result<()> {
        match self {
            Self::Eq {
                brightness,
                contrast,
                saturation,
                gamma,
            } => {
                range("brightness", *brightness, -1.0, 1.0)?;
                range("contrast", *contrast, 0.0, 2.0)?;
                range("saturation", *saturation, 0.0, 2.0)?;
                range("gamma", *gamma, 0.5, 2.0)
            }
            Self::Gblur { sigma, steps } => {
                range("sigma", *sigma, 0.0, 10.0)?;
                if *steps != 3 {
                    return Err(ValidationError("steps must be 3 in this adapter".into()));
                }
                Ok(())
            }
            Self::Hue { degrees } => range("degrees", *degrees, -180.0, 180.0),
            Self::Sharpen { amount, .. } => range("amount", *amount, 0.0, 2.0),
            Self::Denoise {
                luma_spatial,
                chroma_spatial,
                luma_temporal,
                chroma_temporal,
            } => {
                range("lumaSpatial", *luma_spatial, 0.0, 20.0)?;
                range("chromaSpatial", *chroma_spatial, 0.0, 20.0)?;
                range("lumaTemporal", *luma_temporal, 0.0, 20.0)?;
                range("chromaTemporal", *chroma_temporal, 0.0, 20.0)
            }
            Self::Deinterlace {
                when: DeinterlaceWhen::Auto,
                output: DeinterlaceOutput::Frame,
            } => Err(ValidationError(
                "deinterlace when auto outputs one frame per field: output must be field".into(),
            )),
            Self::Deblock { .. } | Self::Deinterlace { .. } => Ok(()),
            Self::Deband {
                threshold,
                range: pixels,
            } => {
                range("threshold", *threshold, 0.003, 0.5)?;
                integer("range", *pixels, 1.0, 64.0)
            }
            Self::Transform { rotate, .. } => {
                if ![0, 90, 180, 270].contains(rotate) {
                    return Err(ValidationError("rotate must be 0, 90, 180 or 270".into()));
                }
                Ok(())
            }
            Self::Reframe { aspect, x, y, .. } => {
                range("aspect", *aspect, 0.25, 4.0)?;
                range("x", *x, -1.0, 1.0)?;
                range("y", *y, -1.0, 1.0)
            }
            Self::FrameBlend { fps } => integer("fps", *fps, 24.0, 120.0),
            Self::Convolution { planes } => {
                if planes.is_empty() || planes.len() > 4 {
                    return Err(ValidationError(
                        "convolution planes must have 1 to 4 entries".into(),
                    ));
                }
                if planes.iter().all(Option::is_none) {
                    return Err(ValidationError(
                        "convolution needs at least one plane with a matrix".into(),
                    ));
                }
                for (index, plane) in planes.iter().enumerate() {
                    if let Some(plane) = plane {
                        plane.validate(index)?;
                    }
                }
                Ok(())
            }
            Self::Lut3d { file, .. } => lut_path(file),
        }
    }
    fn last(&self) -> bool {
        matches!(self, Self::FrameBlend { .. })
    }
    fn first(&self) -> bool {
        self.by_player()
    }
    fn by_player(&self) -> bool {
        matches!(
            self,
            Self::Deinterlace {
                when: DeinterlaceWhen::Auto,
                ..
            }
        )
    }
    fn validate_chain(nodes: &[Self]) -> Result<()> {
        let deinterlace = nodes
            .iter()
            .filter(|n| matches!(n, Self::Deinterlace { .. }))
            .count();
        if deinterlace > 1 && nodes.iter().any(Node::by_player) {
            return Err(ValidationError(
                "a chain with a deinterlace node when auto has no other deinterlace node".into(),
            ));
        }
        Ok(())
    }
    fn name(&self) -> &'static str {
        match self {
            Self::Eq { .. } => "eq",
            Self::Gblur { .. } => "gblur",
            Self::Hue { .. } => "hue",
            Self::Sharpen { .. } => "unsharp",
            Self::Denoise { .. } => "hqdn3d",
            Self::Deblock { .. } => "deblock",
            Self::Deband { .. } => "deband",
            Self::Transform { .. } => "transform",
            Self::Deinterlace { .. } => "bwdif",
            Self::Reframe { .. } => "reframe",
            Self::FrameBlend { .. } => "framerate",
            Self::Convolution { .. } => "convolution",
            Self::Lut3d { .. } => "lut3d",
        }
    }
    fn filters(&self) -> Vec<Filter> {
        match self {
            Self::Transform {
                rotate,
                flip_h,
                flip_v,
            } => {
                // Rotate, then mirror the rotated picture. 180 degrees is both
                // flips, so flips cancel in pairs.
                let (turn, half) = match rotate {
                    90 => (Some("clock"), false),
                    270 => (Some("cclock"), false),
                    180 => (None, true),
                    _ => (None, false),
                };
                let mut filters = Vec::new();
                if let Some(dir) = turn {
                    filters.push(filter("transpose", vec![parameter("dir", dir, false)]));
                }
                if *flip_h != half {
                    filters.push(filter("hflip", vec![]));
                }
                if *flip_v != half {
                    filters.push(filter("vflip", vec![]));
                }
                if filters.is_empty() {
                    filters.push(filter("null", vec![]));
                }
                filters
            }
            Self::Reframe { mode, aspect, x, y } => {
                // Display aspect is pixel width times sar. Even sizes keep
                // 4:2:0 chroma planes whole.
                let (name, pick, round, dx, dy) = match mode {
                    ReframeMode::Crop => ("crop", "min", "trunc", "(iw-ow)", "(ih-oh)"),
                    ReframeMode::Pad => ("pad", "max", "ceil", "(ow-iw)", "(oh-ih)"),
                };
                let place = |name: &'static str, bare: String| match mode {
                    ReframeMode::Crop => quoted_live(name, bare),
                    ReframeMode::Pad => parameter(name, format!("'{bare}'"), false),
                };
                vec![filter(
                    name,
                    vec![
                        parameter(
                            "w",
                            format!("'2*{round}({pick}(iw,ih*{aspect}/sar)/2)'"),
                            false,
                        ),
                        parameter(
                            "h",
                            format!("'2*{round}({pick}(ih,iw*sar/{aspect})/2)'"),
                            false,
                        ),
                        // crop moves its window live (`x`, `y`); pad has no commands.
                        place("x", format!("{dx}*(1+({x}))/2")),
                        place("y", format!("{dy}*(1+({y}))/2")),
                    ],
                )]
            }
            _ => vec![filter(self.name(), self.parameters())],
        }
    }
    fn parameters(&self) -> Vec<Parameter> {
        match self {
            Self::Eq {
                brightness,
                contrast,
                saturation,
                gamma,
            } => vec![
                parameter("brightness", brightness, true),
                parameter("contrast", contrast, true),
                parameter("saturation", saturation, true),
                parameter("gamma", gamma, true),
            ],
            Self::Gblur { sigma, steps } => vec![
                parameter("sigma", sigma, true),
                parameter("sigmaV", sigma, true),
                parameter("steps", steps, false),
            ],
            Self::Hue { degrees } => vec![parameter("h", degrees, true)],
            Self::Sharpen { amount, size } => {
                let matrix = match size {
                    SharpenSize::Small => 3,
                    SharpenSize::Large => 7,
                };
                vec![
                    parameter("lx", matrix, false),
                    parameter("ly", matrix, false),
                    parameter("la", amount, false),
                ]
            }
            Self::Denoise {
                luma_spatial,
                chroma_spatial,
                luma_temporal,
                chroma_temporal,
            } => vec![
                parameter("luma_spatial", strength(*luma_spatial), true),
                parameter("chroma_spatial", strength(*chroma_spatial), true),
                parameter("luma_tmp", strength(*luma_temporal), true),
                parameter("chroma_tmp", strength(*chroma_temporal), true),
            ],
            Self::Deblock { strength } => vec![parameter(
                "filter",
                match strength {
                    DeblockStrength::Weak => "weak",
                    DeblockStrength::Strong => "strong",
                },
                true,
            )],
            Self::Deband { threshold, range } => vec![
                parameter("1thr", threshold, true),
                parameter("2thr", threshold, true),
                parameter("3thr", threshold, true),
                parameter("4thr", threshold, true),
                parameter("r", range, true),
            ],
            Self::Deinterlace { when, output } => vec![
                parameter(
                    "mode",
                    match output {
                        DeinterlaceOutput::Frame => "send_frame",
                        DeinterlaceOutput::Field => "send_field",
                    },
                    false,
                ),
                parameter(
                    "deint",
                    match when {
                        DeinterlaceWhen::Interlaced | DeinterlaceWhen::Auto => "interlaced",
                        DeinterlaceWhen::All => "all",
                    },
                    false,
                ),
            ],
            Self::FrameBlend { fps } => vec![parameter("fps", fps, false)],
            Self::Convolution { planes } => {
                const NAMES: [[&str; 4]; 4] = [
                    ["0m", "0rdiv", "0bias", "0mode"],
                    ["1m", "1rdiv", "1bias", "1mode"],
                    ["2m", "2rdiv", "2bias", "2mode"],
                    ["3m", "3rdiv", "3bias", "3mode"],
                ];
                planes
                    .iter()
                    .zip(NAMES)
                    .filter_map(|(plane, names)| plane.as_ref().map(|plane| (plane, names)))
                    .flat_map(|(plane, [m, rdiv, bias, mode])| {
                        // Integers (validated), written without a fraction:
                        // FFmpeg reads the entries as integers.
                        let matrix = plane
                            .matrix
                            .iter()
                            .map(|v| format!("{v:.0}"))
                            .collect::<Vec<_>>()
                            .join(" ");
                        [
                            quoted_live(m, matrix),
                            parameter(rdiv, plane.rdiv, true),
                            parameter(bias, plane.bias, true),
                            parameter(mode, plane.mode(), true),
                        ]
                    })
                    .collect()
            }
            Self::Lut3d {
                file,
                interpolation,
            } => vec![
                parameter("file", lavfi_path(file), false),
                parameter(
                    "interp",
                    match interpolation {
                        Lut3dInterpolation::Nearest => "nearest",
                        Lut3dInterpolation::Trilinear => "trilinear",
                        Lut3dInterpolation::Tetrahedral => "tetrahedral",
                        Lut3dInterpolation::Pyramid => "pyramid",
                        Lut3dInterpolation::Prism => "prism",
                    },
                    true,
                ),
            ],
            Self::Transform { .. } | Self::Reframe { .. } => Vec::new(),
        }
    }
}

impl Node for AudioNode {
    fn validate(&self) -> Result<()> {
        match self {
            Self::Volume { gain_db } => range("gain_db", *gain_db, -60.0, 0.0),
            Self::Equalizer {
                frequency,
                q,
                gain_db,
            } => {
                range("frequency", *frequency, 20.0, 20_000.0)?;
                range("q", *q, 1.0, 1.0)?;
                range("gain_db", *gain_db, -6.0, 6.0)
            }
            Self::Treble {
                frequency,
                slope,
                gain_db,
            } => {
                range("frequency", *frequency, 3000.0, 3000.0)?;
                range("slope", *slope, 0.5, 0.5)?;
                range("gain_db", *gain_db, 0.0, 6.0)
            }
            Self::Dynaudnorm { max_gain, peak, .. } => {
                range("max_gain", *max_gain, 1.0, 4.0)?;
                range("peak", *peak, 0.5, 0.95)
            }
            Self::Channels { .. } => Ok(()),
        }
    }
    fn name(&self) -> &'static str {
        match self {
            Self::Volume { .. } => "volume",
            Self::Equalizer { .. } => "equalizer",
            Self::Treble { .. } => "treble",
            Self::Dynaudnorm { .. } => "dynaudnorm",
            Self::Channels { .. } => "channels",
        }
    }
    fn filters(&self) -> Vec<Filter> {
        let Self::Channels { mode } = self else {
            return vec![filter(self.name(), self.parameters())];
        };
        let routing = match mode {
            ChannelMode::Stereo => return vec![filter("anull", vec![])],
            ChannelMode::Left => "stereo|c0=c0|c1=c0",
            ChannelMode::Right => "stereo|c0=c1|c1=c1",
            ChannelMode::Mono => "stereo|c0=0.5*c0+0.5*c1|c1=0.5*c0+0.5*c1",
            ChannelMode::Swap => "stereo|c0=c1|c1=c0",
        };
        // Mix to stereo first (the graph inserts the resampler), so the
        // routing always sees exactly two channels.
        vec![
            filter(
                "aformat",
                vec![parameter("channel_layouts", "stereo", false)],
            ),
            filter("pan", vec![parameter("", routing, false)]),
        ]
    }
    fn parameters(&self) -> Vec<Parameter> {
        match self {
            Self::Volume { gain_db } => vec![parameter("volume", db_amplitude(*gain_db), true)],
            Self::Equalizer {
                frequency,
                q,
                gain_db,
            } => vec![
                parameter("frequency", frequency, false),
                parameter("width_type", "q", false),
                parameter("width", q, false),
                parameter("gain", gain_db, true),
            ],
            Self::Treble {
                frequency,
                slope,
                gain_db,
            } => vec![
                parameter("frequency", frequency, false),
                parameter("width_type", "s", false),
                parameter("width", slope, false),
                parameter("gain", gain_db, true),
            ],
            Self::Dynaudnorm {
                enabled,
                max_gain,
                peak,
            } => vec![
                parameter("framelen", 100, false),
                parameter("gausssize", 5, false),
                parameter("maxgain", max_gain, true),
                parameter("peak", peak, true),
                parameter("enable", u8::from(*enabled), true),
            ],
            Self::Channels { .. } => Vec::new(),
        }
    }
}

// Applied identically to offline graph generation and live runtime updates.
fn db_amplitude(gain_db: f64) -> f64 {
    10.0_f64.powf(gain_db / 20.0)
}

fn ordered<N: Node>(resources: &[Resource<N>]) -> Result<Vec<&Resource<N>>> {
    if resources.len() > 32 || resources.iter().map(|r| r.nodes.len()).sum::<usize>() > 64 {
        return Err(ValidationError(
            "chain limit: 32 resources and 64 nodes".into(),
        ));
    }
    let mut ordered: Vec<_> = resources.iter().collect();
    ordered.sort_by(|a, b| (&a.manifest_id, &a.resource_id).cmp(&(&b.manifest_id, &b.resource_id)));
    let mut previous = None;
    for resource in &ordered {
        if resource.manifest_id.is_empty()
            || resource.resource_id.is_empty()
            || resource.manifest_id.len() > 128
            || resource.resource_id.len() > 128
        {
            return Err(ValidationError(
                "resource keys require 1..=128 bytes".into(),
            ));
        }
        let key = (&resource.manifest_id, &resource.resource_id);
        if previous == Some(key) {
            return Err(ValidationError("duplicate resource key".into()));
        }
        previous = Some(key);
        if resource.nodes.is_empty() {
            return Err(ValidationError(
                "resource must contain a node; remove the resource to clear it".into(),
            ));
        }
        for node in &resource.nodes {
            node.validate()?;
        }
        N::validate_chain(&resource.nodes)?;
    }
    let last = ordered
        .iter()
        .flat_map(|r| &r.nodes)
        .filter(|n| n.last())
        .count();
    if last > 1 {
        return Err(ValidationError(
            "only one frameBlend node across all plugins (the frame rate changes once)".into(),
        ));
    }
    Ok(ordered)
}

/// Where a graph runs: in the player (mpv's `vf`/`af`, where `by_player`
/// nodes are the player's own options) or in offline FFmpeg (exports).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Player,
    Offline,
}

/// The chain's nodes in graph order: the nodes that belong before every chain
/// (`deinterlace` `auto`, where mpv runs its deinterlacer), resources in
/// stable order, nodes in their own order, then the nodes that belong after
/// every chain (`frameBlend`), so time-domain filters (denoise, deinterlace)
/// work on the original frames. The player's graph leaves out `by_player`
/// nodes.
fn sequence<'a, N: Node>(resources: &[&'a Resource<N>], target: Target) -> Vec<&'a N> {
    let nodes = resources
        .iter()
        .flat_map(|r| &r.nodes)
        .filter(|n| target == Target::Offline || !n.by_player());
    let (mut first, mut chain, mut last) = (Vec::new(), Vec::new(), Vec::new());
    for node in nodes {
        if node.first() {
            first.push(node);
        } else if node.last() {
            last.push(node);
        } else {
            chain.push(node);
        }
    }
    first.append(&mut chain);
    first.append(&mut last);
    first
}

/// Whether the video chains ask for the player's own deinterlacer (mpv
/// `deinterlace=auto`): any `deinterlace` node with `when: "auto"`.
pub fn player_deinterlace<'a>(
    mut resources: impl Iterator<Item = &'a Resource<VideoNode>>,
) -> bool {
    resources.any(|r| r.nodes.iter().any(Node::by_player))
}

/// Whether the player's video graph has FFmpeg filters, which need decoded
/// frames in memory: any node the player does not do itself.
pub fn needs_frames_in_memory<'a>(
    mut resources: impl Iterator<Item = &'a Resource<VideoNode>>,
) -> bool {
    resources.any(|r| r.nodes.iter().any(|n| !n.by_player()))
}

/// A picture node kind the player runs itself under GPU rendering, as mpv
/// render options (`player_plan`), in the order mpv's renderer applies
/// them: deband first, then the colour matrix (eq and hue together), then
/// sharpen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PictureKind {
    Deband,
    Eq,
    Hue,
    Sharpen,
}

impl PictureKind {
    /// The kind the player can run `node` as; `None` for every other node
    /// (sharpen with the 7x7 matrix too: mpv's sharpen is a small kernel).
    pub fn of(node: &VideoNode) -> Option<Self> {
        match node {
            VideoNode::Deband { .. } => Some(Self::Deband),
            VideoNode::Eq { .. } => Some(Self::Eq),
            VideoNode::Hue { .. } => Some(Self::Hue),
            VideoNode::Sharpen {
                size: SharpenSize::Small,
                ..
            } => Some(Self::Sharpen),
            _ => None,
        }
    }
    /// Where mpv's renderer applies the kind: eq and hue are one colour
    /// matrix (they commute: hue turns the chroma plane, eq scales it).
    fn rank(self) -> u8 {
        match self {
            Self::Deband => 0,
            Self::Eq | Self::Hue => 1,
            Self::Sharpen => 2,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Deband => "deband",
            Self::Eq => "eq",
            Self::Hue => "hue",
            Self::Sharpen => "sharpen",
        }
    }
}

/// mpv's `sharpen` for a `sharpen` (`small`) node's `amount`: mpv's
/// unsharp kernel differs from FFmpeg's `unsharp` 3x3, so no factor matches
/// both everywhere. Calibrated in the GPU acceptance (issue #506, RTX 4070,
/// 4K HEVC): the Laplacian variance of the GPU picture over FFmpeg's
/// matches at 0.87 for the plugin's strengths 25 and 50; at 100 about
/// 0.92 would, so the strongest setting is a little softer on the GPU.
pub const SHARPEN_FACTOR: f64 = 0.87;

/// One mpv option value (`PictureOptions::changes`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OptionValue {
    Float(f64),
    Int(i64),
    Flag(bool),
}

impl std::fmt::Display for OptionValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Float(value) => write!(f, "{value}"),
            Self::Int(value) => write!(f, "{value}"),
            Self::Flag(value) => f.write_str(if *value { "yes" } else { "no" }),
        }
    }
}

/// The mpv render options the player-run picture nodes stand for
/// (`player_plan`), quantised so equal pictures compare equal: the colour
/// options in tenths, sharpen in thousandths, deband's threshold and
/// range in whole units. `NEUTRAL` (the default) is mpv's defaults: libmpv
/// loads no configuration and the player sets none of these otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PictureOptions {
    /// mpv's `brightness`, `contrast`, `saturation`, `gamma`, `hue`
    /// (-100..100), in tenths.
    pub brightness: i32,
    pub contrast: i32,
    pub saturation: i32,
    pub gamma: i32,
    pub hue: i32,
    /// mpv's `sharpen`, in thousandths.
    pub sharpen: i32,
    pub deband: bool,
    pub deband_iterations: i32,
    pub deband_threshold: i32,
    pub deband_range: i32,
}

impl Default for PictureOptions {
    fn default() -> Self {
        Self::NEUTRAL
    }
}

/// `value` in tenths (or thousandths: `scale`), rounded.
fn quantise(value: f64, scale: f64) -> i32 {
    (value * scale).round() as i32
}

impl PictureOptions {
    pub const NEUTRAL: Self = Self {
        brightness: 0,
        contrast: 0,
        saturation: 0,
        gamma: 0,
        hue: 0,
        sharpen: 0,
        deband: false,
        deband_iterations: 1,
        deband_threshold: 48,
        deband_range: 16,
    };
    /// Take `node`'s values (a node `PictureKind::of` names).
    ///
    /// FFmpeg's `eq` (k contrast, b brightness, s saturation, γ gamma)
    /// scales luma around mid-grey, `k·(Y − ½) + ½ + b`, chroma by `s`, and
    /// raises luma to `1/γ`; mpv scales luma from black by `1 + c/100`,
    /// adds `brightness/100`, scales chroma by contrast and saturation
    /// together and raises RGB to `1/8^(gamma/100)`. So: contrast
    /// `100·(k−1)`; brightness `100·b + 50·(1−k)`; saturation
    /// `100·(s/k − 1)`; gamma `100·ln γ / ln 8`, brightness and saturation
    /// clamped to mpv's ±100. FFmpeg's `hue` turns chroma counter-clockwise
    /// (`u' = u·cos h − v·sin h`), mpv's clockwise with 100 = 180° (its
    /// colour matrix, `mp_get_csp_matrix`): hue `−degrees/1.8`. Sharpen:
    /// `SHARPEN_FACTOR·amount`. Deband: mpv's (the same algorithm) with one
    /// iteration, the threshold in mpv's 16-bit units (at most 4096), the
    /// range as it is.
    fn take(&mut self, node: &VideoNode) {
        match node {
            VideoNode::Eq {
                brightness,
                contrast,
                saturation,
                gamma,
            } => {
                let k = *contrast;
                let ratio = if k > 0.0 {
                    saturation / k
                } else if *saturation > 0.0 {
                    f64::INFINITY
                } else {
                    0.0
                };
                self.contrast = quantise(100.0 * (k - 1.0), 10.0);
                self.brightness = quantise(
                    (100.0 * brightness + 50.0 * (1.0 - k)).clamp(-100.0, 100.0),
                    10.0,
                );
                self.saturation = quantise((100.0 * (ratio - 1.0)).clamp(-100.0, 100.0), 10.0);
                self.gamma = quantise(100.0 * gamma.ln() / 8f64.ln(), 10.0);
            }
            VideoNode::Hue { degrees } => self.hue = quantise(-degrees / 1.8, 10.0),
            VideoNode::Sharpen { amount, .. } => {
                self.sharpen = quantise(SHARPEN_FACTOR * amount, 1000.0)
            }
            VideoNode::Deband { threshold, range } => {
                self.deband = true;
                self.deband_iterations = 1;
                self.deband_threshold = quantise((threshold * 16384.0).min(4096.0), 1.0);
                self.deband_range = quantise(*range, 1.0);
            }
            _ => {}
        }
    }
    /// The options of `kind` back at their neutral values.
    pub fn without(mut self, kind: PictureKind) -> Self {
        let n = Self::NEUTRAL;
        match kind {
            PictureKind::Eq => {
                self.brightness = n.brightness;
                self.contrast = n.contrast;
                self.saturation = n.saturation;
                self.gamma = n.gamma;
            }
            PictureKind::Hue => self.hue = n.hue,
            PictureKind::Sharpen => self.sharpen = n.sharpen,
            PictureKind::Deband => {
                self.deband = n.deband;
                self.deband_iterations = n.deband_iterations;
                self.deband_threshold = n.deband_threshold;
                self.deband_range = n.deband_range;
            }
        }
        self
    }
    /// Every option with its mpv name and value.
    pub fn values(&self) -> [(&'static str, OptionValue); 10] {
        let tenths = |v: i32| OptionValue::Float(f64::from(v) / 10.0);
        [
            ("deband", OptionValue::Flag(self.deband)),
            (
                "deband-iterations",
                OptionValue::Int(i64::from(self.deband_iterations)),
            ),
            (
                "deband-threshold",
                OptionValue::Float(f64::from(self.deband_threshold)),
            ),
            (
                "deband-range",
                OptionValue::Float(f64::from(self.deband_range)),
            ),
            ("brightness", tenths(self.brightness)),
            ("contrast", tenths(self.contrast)),
            ("saturation", tenths(self.saturation)),
            ("gamma", tenths(self.gamma)),
            ("hue", tenths(self.hue)),
            (
                "sharpen",
                OptionValue::Float(f64::from(self.sharpen) / 1000.0),
            ),
        ]
    }
    /// The options whose value differs from `from`'s, in `values` order.
    pub fn changes(&self, from: &Self) -> Vec<(&'static str, OptionValue)> {
        self.values()
            .into_iter()
            .zip(from.values())
            .filter(|(new, old)| new.1 != old.1)
            .map(|(new, _)| new)
            .collect()
    }
}

/// How the video chains run under the current renderer (`player_plan`).
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerPlan {
    /// The mpv render options for the player-run nodes.
    pub options: PictureOptions,
    /// The chains for mpv's `vf` graph (`PlayerGraph`): every node but the
    /// player-run ones and the neutral picture nodes among them; resources
    /// left without a node are left out.
    pub graph: Vec<Resource<VideoNode>>,
    /// The player-run nodes' kinds and plugins (manifest id), in chain order.
    pub run: Vec<(PictureKind, String)>,
    /// Why the tail ends where it does, for the log (`None`: it takes the
    /// whole chain).
    pub stop: Option<String>,
    /// Nodes neither the player runs nor the graph has yet: eq and hue
    /// (and the tail before them) while the source's colour matrix is
    /// unknown (`ColourMatrix::Unknown`). Kinds and plugins, chain order.
    pub held: Vec<(PictureKind, String)>,
}

impl PlayerPlan {
    /// Nothing for the player: mpv's defaults, no chains.
    pub fn neutral() -> Self {
        Self {
            options: PictureOptions::NEUTRAL,
            graph: Vec::new(),
            run: Vec::new(),
            stop: None,
            held: Vec::new(),
        }
    }
    /// The picture kinds that act in the `vf` graph.
    pub fn graph_kinds(&self) -> Vec<PictureKind> {
        let mut kinds: Vec<_> = self
            .graph
            .iter()
            .flat_map(|r| &r.nodes)
            .filter(|node| !node.neutral())
            .filter_map(PictureKind::of)
            .collect();
        kinds.sort();
        kinds.dedup();
        kinds
    }
}

/// What the player knows of the source's colour matrix, for eq and hue
/// (`player_plan`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColourMatrix {
    /// No source has decoded yet in this run of the player: eq and hue
    /// (and the tail before them) wait for the first video reconfig.
    #[default]
    Unknown,
    /// mpv's colour matrix adjusts hue and saturation (`adjusts_colour`).
    Adjusted,
    /// It leaves them out: eq and hue stay in the graph.
    Fixed,
}

impl ColourMatrix {
    /// From mpv's `video-params/colormatrix`.
    pub fn of(matrix: &str) -> Self {
        if adjusts_colour(matrix) {
            Self::Adjusted
        } else {
            Self::Fixed
        }
    }
}

/// Whether mpv's colour matrix applies hue and saturation to a source with
/// this `video-params/colormatrix`: for YUV with the BT.601, BT.709,
/// SMPTE 240M or BT.2020 non-constant-luminance matrix, and for BT.2100
/// (PQ, HLG) and Dolby Vision, which `mp_get_csp_matrix` maps to BT.2020
/// non-constant-luminance first; RGB, XYZ, YCgCo and BT.2020-CL sources
/// keep their hue and saturation. Empty or `auto`: assumed to be adjusted,
/// as nearly every video is.
pub fn adjusts_colour(matrix: &str) -> bool {
    matches!(
        matrix,
        "" | "auto"
            | "bt.601"
            | "bt.709"
            | "smpte-240m"
            | "bt.2020-ncl"
            | "bt.2100-pq"
            | "bt.2100-hlg"
            | "dolbyvision"
    )
}

/// Which video nodes the player runs itself during playback. Under GPU
/// rendering (`gpu`, active or starting) the tail of the combined chain
/// (`sequence`, player order): walking it backwards, the player takes the
/// picture nodes (`PictureKind`) while they read forwards deband → eq/hue
/// → sharpen, at most one acting node per kind, and drops the neutral
/// nodes it passes (neutral nodes of other kinds and the player's own
/// deinterlacer are passed over too: they put nothing in the graph; so is
/// frameBlend, which stays in the graph, see below). The first node that
/// does not fit ends the tail; it and everything before it stay in the
/// `vf` graph as before. A picture node stays in the graph only when an
/// acting graph node follows it, which needs frames in memory anyway, so
/// no zero-copy decoding is lost. Software rendering (libmpv's
/// software renderer has no equalizer, deband or sharpen) and the offline
/// graphs (`render_lavfi`, from the frozen chains) take every node as
/// before. eq and hue need a source whose colour matrix mpv adjusts
/// (`colour`, `adjusts_colour`): for other sources mpv leaves hue and
/// saturation out, so there an eq or hue node ends the tail and stays in
/// the graph. While the matrix is unknown (`ColourMatrix::Unknown`) the
/// nodes the two answers disagree on are held: the player runs what it
/// would run either way and the graph has what it would have either way,
/// so the first reconfig only adds options (adjusted) or graph nodes
/// (fixed), never moves one from one to the other.
pub fn player_plan(
    resources: &[Resource<VideoNode>],
    gpu: bool,
    colour: ColourMatrix,
) -> Result<PlayerPlan> {
    match colour {
        ColourMatrix::Adjusted => tail_plan(resources, gpu, true),
        ColourMatrix::Fixed => tail_plan(resources, gpu, false),
        ColourMatrix::Unknown => {
            let adjusted = tail_plan(resources, gpu, true)?;
            let mut fixed = tail_plan(resources, gpu, false)?;
            // The fixed tail stops at the first colour node from the end:
            // its run is the end of the adjusted run.
            let held = adjusted.run.len() - fixed.run.len();
            fixed.held = adjusted.run[..held].to_vec();
            fixed.graph = adjusted.graph;
            if !fixed.held.is_empty() {
                fixed.stop = Some("the source's colour matrix is not known yet".into());
            }
            Ok(fixed)
        }
    }
}

/// `player_plan` with a known colour matrix (`colour`: mpv adjusts it).
fn tail_plan(resources: &[Resource<VideoNode>], gpu: bool, colour: bool) -> Result<PlayerPlan> {
    let mut plan = PlayerPlan {
        options: PictureOptions::NEUTRAL,
        graph: resources.to_vec(),
        run: Vec::new(),
        stop: None,
        held: Vec::new(),
    };
    if !gpu {
        plan.stop = Some("software rendering".into());
        return Ok(plan);
    }
    ordered(resources)?;
    // `sequence` over positions: resources in stable order, the player's
    // own nodes left out. The `last` nodes (frameBlend: Frame Doubling)
    // are passed over too and stay in the graph: mpv's render options act
    // after the whole `vf` chain anyway, and a linear blend commutes with
    // the picture nodes up to rounding (exports, which keep the chains'
    // order, differ slightly).
    let mut order: Vec<usize> = (0..resources.len()).collect();
    order.sort_by(|a, b| {
        let (a, b) = (&resources[*a], &resources[*b]);
        (&a.manifest_id, &a.resource_id).cmp(&(&b.manifest_id, &b.resource_id))
    });
    let mut chain = Vec::new();
    for r in order {
        for (n, node) in resources[r].nodes.iter().enumerate() {
            if !node.by_player() && !node.last() {
                chain.push((r, n));
            }
        }
    }
    let mut out = Vec::new();
    let mut taken: Vec<PictureKind> = Vec::new();
    let mut rank = u8::MAX;
    for &(r, n) in chain.iter().rev() {
        let node = &resources[r].nodes[n];
        let kind = PictureKind::of(node);
        if node.neutral() {
            if kind.is_some() {
                out.push((r, n));
            }
            continue;
        }
        let colour_kind = matches!(kind, Some(PictureKind::Eq | PictureKind::Hue));
        match kind {
            Some(kind)
                if kind.rank() <= rank && !taken.contains(&kind) && (colour || !colour_kind) =>
            {
                taken.push(kind);
                rank = kind.rank();
                plan.options.take(node);
                plan.run.push((kind, resources[r].manifest_id.clone()));
                out.push((r, n));
            }
            _ => {
                let what = match kind {
                    Some(kind) if !colour && colour_kind => format!(
                        "{} on a source whose colours mpv does not adjust",
                        kind.name()
                    ),
                    Some(kind) if taken.contains(&kind) => format!("a second {}", kind.name()),
                    Some(kind) => format!("{} before a later picture node", kind.name()),
                    None => format!("{} follows", node.name()),
                };
                plan.stop = Some(format!("{what} ({})", resources[r].manifest_id));
                break;
            }
        }
    }
    plan.run.reverse();
    plan.graph = resources
        .iter()
        .enumerate()
        .map(|(r, resource)| Resource {
            manifest_id: resource.manifest_id.clone(),
            resource_id: resource.resource_id.clone(),
            nodes: resource
                .nodes
                .iter()
                .enumerate()
                .filter(|(n, _)| !out.contains(&(r, *n)))
                .map(|(_, node)| node.clone())
                .collect(),
        })
        .filter(|resource| !resource.nodes.is_empty())
        .collect();
    Ok(plan)
}

pub fn validate(descriptors: &Descriptors) -> Result<()> {
    match descriptors {
        Descriptors::Video(resources) => {
            ordered(resources)?;
        }
        Descriptors::Audio(resources) => {
            ordered(resources)?;
        }
    }
    Ok(())
}

/// `name@n3` for a node's first filter, `name@n3x1` for the following ones.
fn label(name: &str, prefix: &str, index: usize, part: usize) -> String {
    if part == 0 {
        format!("{name}@{prefix}{index}")
    } else {
        format!("{name}@{prefix}{index}x{part}")
    }
}

fn render<N: Node>(
    resources: &[Resource<N>],
    prefix: &str,
    empty: &str,
    target: Target,
) -> Result<String> {
    let resources = ordered(resources)?;
    let filters: Vec<_> = sequence(&resources, target)
        .into_iter()
        .enumerate()
        .flat_map(|(index, node)| {
            node.filters()
                .into_iter()
                .enumerate()
                .map(move |(part, filter)| {
                    let parameters = filter
                        .parameters
                        .iter()
                        .map(|p| {
                            if p.name.is_empty() {
                                p.value.clone()
                            } else {
                                format!("{}={}", p.name, p.value)
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(":");
                    let label = label(filter.name, prefix, index, part);
                    if parameters.is_empty() {
                        label
                    } else {
                        format!("{label}={parameters}")
                    }
                })
        })
        .collect();
    Ok(if filters.is_empty() {
        empty.into()
    } else {
        filters.join(",")
    })
}

/// Returns a numeric-only single-chain FFmpeg graph for offline FFmpeg
/// (exports, processed snapshots): every node, the ones the player does
/// itself during playback (`deinterlace` `auto`) as their FFmpeg equivalent.
/// Resource IDs never enter the graph expression. Empty pipelines render
/// null/anull. Sample-rate/Nyquist support must also be checked against the
/// actual selected source before backend application.
pub fn render_lavfi(descriptors: &Descriptors) -> Result<String> {
    match descriptors {
        Descriptors::Video(resources) => render(resources, "n", "null", Target::Offline),
        Descriptors::Audio(resources) => render(resources, "n", "anull", Target::Offline),
    }
}

/// The graph for mpv's lavfi wrapper during playback: without the nodes the
/// player does itself (`player_deinterlace`).
pub fn render_player(descriptors: &Descriptors) -> Result<String> {
    match descriptors {
        Descriptors::Video(resources) => render(resources, "n", "null", Target::Player),
        Descriptors::Audio(resources) => render(resources, "n", "anull", Target::Player),
    }
}

fn updates<N: Node>(old: &[Resource<N>], new: &[Resource<N>], prefix: &str) -> Result<UpdatePlan> {
    let old = ordered(old)?;
    let new = ordered(new)?;
    if old.len() != new.len() {
        return Ok(UpdatePlan::NeedsReconfigure);
    }
    for (old, new) in old.iter().zip(&new) {
        if old.manifest_id != new.manifest_id
            || old.resource_id != new.resource_id
            || old.nodes.len() != new.nodes.len()
        {
            return Ok(UpdatePlan::NeedsReconfigure);
        }
    }
    let mut commands = Vec::new();
    let (old, new) = (
        sequence(&old, Target::Player),
        sequence(&new, Target::Player),
    );
    if old.len() != new.len() {
        return Ok(UpdatePlan::NeedsReconfigure);
    }
    for (index, (old, new)) in old.into_iter().zip(new).enumerate() {
        let (old, new) = (old.filters(), new.filters());
        if old.len() != new.len() || old.iter().zip(&new).any(|(a, b)| a.name != b.name) {
            return Ok(UpdatePlan::NeedsReconfigure);
        }
        for (part, (old, new)) in old.into_iter().zip(new).enumerate() {
            if !same_options(&old, &new) {
                return Ok(UpdatePlan::NeedsReconfigure);
            }
            for (old, parameter) in old.parameters.into_iter().zip(new.parameters) {
                if old.value != parameter.value {
                    if !parameter.runtime {
                        return Ok(UpdatePlan::NeedsReconfigure);
                    }
                    commands.push(RuntimeCommand {
                        target: label(new.name, prefix, index, part),
                        option: parameter.name,
                        value: parameter.command_value(),
                    });
                }
            }
        }
    }
    Ok(UpdatePlan::Commands(commands))
}

/// Only the locally exercised command families are planned: eq controls,
/// gblur sigma/sigmaV, hue h, volume, EQ/treble gain, and norm
/// maxgain/peak/enable.
/// Other option changes conservatively require reconfiguration even when a
/// particular FFmpeg build advertises additional runtime commands.
pub fn runtime_commands(old: &Descriptors, new: &Descriptors) -> Result<UpdatePlan> {
    match (old, new) {
        (Descriptors::Video(old), Descriptors::Video(new)) => updates(old, new, "n"),
        (Descriptors::Audio(old), Descriptors::Audio(new)) => updates(old, new, "n"),
        _ => {
            validate(old)?;
            validate(new)?;
            Ok(UpdatePlan::NeedsReconfigure)
        }
    }
}

/// The same filter with the same option names in the same order: only its
/// values can differ, so a runtime update can apply.
fn same_options(old: &Filter, new: &Filter) -> bool {
    old.name == new.name
        && old.parameters.len() == new.parameters.len()
        && old
            .parameters
            .iter()
            .zip(&new.parameters)
            .all(|(a, b)| a.name == b.name)
}

// ---------------------------------------------------------------------------
// The player's graph: neutral nodes, pass-through slots, processing size.
//
// Plugins describe chains (`Resource`s); the host decides what stands in
// mpv's `@vestra-owned` graph (`PlayerGraph`). A change that keeps the
// graph's structure is sent live (`vf-command`), including switching a node
// to pass-through (FFmpeg's timeline option, `enable=0`) when a plugin sets
// it neutral or leaves it out, so a slider moving through 0 or a plugin
// writing `[]` does not rebuild the graph during a drag. The graph runs at
// the size it is shown at (`PlayerGraph::factor`), with the spatial
// parameters scaled along so it looks as at full size. Offline graphs
// (snapshots, exports) use none of this: they render the plugins' chains at
// full size (`render_lavfi`).
// ---------------------------------------------------------------------------

impl ConvolutionPlane {
    /// The matrix keeps every sample: one non-zero centre entry that the
    /// divisor turns into 1, no bias.
    fn identity(&self) -> bool {
        let centre = self.matrix.len() / 2;
        let Some(&weight) = self.matrix.get(centre) else {
            return false;
        };
        // rdiv 0 is 1 / (sum of the matrix) in FFmpeg: here the centre.
        let rdiv = if self.rdiv == 0.0 {
            1.0 / weight
        } else {
            self.rdiv
        };
        weight != 0.0
            && self.bias == 0.0
            && self
                .matrix
                .iter()
                .enumerate()
                .all(|(index, value)| index == centre || *value == 0.0)
            && (rdiv * weight - 1.0).abs() < 1e-9
    }
}

/// How much of the source before an export's start a node must see so the
/// exported frames and samples are those of decoding from 0 s (`media_worker`
/// seeks the held file to the start minus this). Every built-in node is
/// classified by an exhaustive match, so a new kind cannot become stateless
/// by accident.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum History {
    /// Each frame or sample depends only on itself.
    None,
    /// Memory that fades within seconds (temporal filters, IIR filters,
    /// gain smoothing): a bounded window before the start reproduces it.
    Bounded,
    /// Output tied to the source's first frame (frameBlend's frame grid is
    /// anchored there): only decoding from 0 s gives the same frames.
    FromZero,
}

impl VideoNode {
    pub fn history(&self) -> History {
        match self {
            Self::Eq { .. }
            | Self::Gblur { .. }
            | Self::Hue { .. }
            | Self::Sharpen { .. }
            | Self::Deblock { .. }
            | Self::Deband { .. }
            | Self::Transform { .. }
            | Self::Reframe { .. }
            | Self::Convolution { .. }
            | Self::Lut3d { .. } => History::None,
            // hqdn3d's temporal part averages with the previous output.
            Self::Denoise {
                luma_temporal,
                chroma_temporal,
                ..
            } if *luma_temporal == 0. && *chroma_temporal == 0. => History::None,
            Self::Denoise { .. } => History::Bounded,
            // bwdif reads the neighbouring frames.
            Self::Deinterlace { .. } => History::Bounded,
            Self::FrameBlend { .. } => History::FromZero,
        }
    }
}

impl AudioNode {
    pub fn history(&self) -> History {
        match self {
            Self::Volume { .. } | Self::Channels { .. } => History::None,
            // Biquad state, and dynaudnorm's frame window and gain smoothing.
            Self::Equalizer { .. } | Self::Treble { .. } | Self::Dynaudnorm { .. } => {
                History::Bounded
            }
        }
    }
}

impl VideoNode {
    /// The node leaves every frame as it is: eq at its defaults, hue 0,
    /// gblur sigma 0, sharpen amount 0, denoise all 0, transform without a
    /// turn or flip, convolution with identity matrices. The kinds without
    /// such a value (deblock, deband, deinterlace, reframe, frameBlend,
    /// lut3d) are never neutral.
    pub fn neutral(&self) -> bool {
        match self {
            Self::Eq {
                brightness,
                contrast,
                saturation,
                gamma,
            } => *brightness == 0.0 && *contrast == 1.0 && *saturation == 1.0 && *gamma == 1.0,
            Self::Gblur { sigma, .. } => *sigma == 0.0,
            Self::Hue { degrees } => *degrees == 0.0,
            Self::Sharpen { amount, .. } => *amount == 0.0,
            Self::Denoise {
                luma_spatial,
                chroma_spatial,
                luma_temporal,
                chroma_temporal,
            } => [luma_spatial, chroma_spatial, luma_temporal, chroma_temporal]
                .iter()
                .all(|value| **value == 0.0),
            Self::Transform {
                rotate,
                flip_h,
                flip_v,
            } => *rotate == 0 && !flip_h && !flip_v,
            Self::Convolution { planes } => planes.iter().flatten().all(ConvolutionPlane::identity),
            Self::Deblock { .. }
            | Self::Deband { .. }
            | Self::Deinterlace { .. }
            | Self::Reframe { .. }
            | Self::FrameBlend { .. }
            | Self::Lut3d { .. } => false,
        }
    }
    /// The node is a filter in the player's graph (not one the player does
    /// itself, `deinterlace` `auto`).
    pub fn in_player_graph(&self) -> bool {
        !self.by_player()
    }
    /// One FFmpeg filter with timeline support that keeps the frame size and
    /// rate: the player can switch it to pass-through live (`enable=0`).
    fn switchable(&self) -> bool {
        matches!(
            self,
            Self::Eq { .. }
                | Self::Gblur { .. }
                | Self::Hue { .. }
                | Self::Sharpen { .. }
                | Self::Denoise { .. }
                | Self::Deblock { .. }
                | Self::Deband { .. }
                | Self::Convolution { .. }
                | Self::Lut3d { .. }
        )
    }
    /// The node's filters for frames scaled by `factor` (at most 1): the
    /// distances in pixels shrink with the picture, so the result looks as
    /// at full size. gblur's sigma, unsharp's matrix size (odd, at least
    /// 3), deband's range (at least 1) and deblock's block size (8 at full
    /// size, at least 4). Strengths, colours and convolution matrices stay.
    fn filters_at(&self, factor: f64) -> Vec<Filter> {
        let mut filters = self.filters();
        if factor >= 1.0 {
            return filters;
        }
        let Some(filter) = filters.first_mut() else {
            return filters;
        };
        let set = |filter: &mut Filter, name: &str, value: String| {
            if let Some(parameter) = filter.parameters.iter_mut().find(|p| p.name == name) {
                parameter.value = value;
            }
        };
        match self {
            Self::Gblur { sigma, .. } => {
                let scaled = fraction(sigma * factor);
                set(filter, "sigma", scaled.to_string());
                set(filter, "sigmaV", scaled.to_string());
            }
            Self::Sharpen { size, .. } => {
                let matrix = match size {
                    SharpenSize::Small => 3.0,
                    SharpenSize::Large => 7.0,
                };
                let scaled = odd_matrix(matrix * factor);
                set(filter, "lx", scaled.to_string());
                set(filter, "ly", scaled.to_string());
            }
            Self::Deband { range, .. } => {
                set(filter, "r", (range * factor).round().max(1.0).to_string());
            }
            Self::Deblock { .. } => {
                filter
                    .parameters
                    .push(parameter("block", (8.0 * factor).round().max(4.0), true))
            }
            _ => {}
        }
        filters
    }
}

/// Four decimals, as the plugins' own values (a scaled sigma stays short).
fn fraction(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0
}

/// The nearest odd matrix size, at least 3 (unsharp's minimum).
fn odd_matrix(size: f64) -> u32 {
    let odd = ((size - 1.0) / 2.0).round() * 2.0 + 1.0;
    odd.max(3.0) as u32
}

/// The player's video nodes in graph order (`sequence`), without the ones
/// the player does itself.
fn player_nodes(resources: &[Resource<VideoNode>]) -> Result<Vec<VideoNode>> {
    let ordered = ordered(resources)?;
    Ok(sequence(&ordered, Target::Player)
        .into_iter()
        .cloned()
        .collect())
}

/// One node of the player's graph: the values its filter has now and
/// whether it acts (`enable`) or passes frames through unchanged.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub node: VideoNode,
    pub enabled: bool,
}

/// What stands in mpv's `@vestra-owned` video graph: the slots in graph
/// order (slot `i`'s filters are labelled `name@n{i}`) and the processing
/// size, `factor` of the frames that come in (1: full size, no scaler).
/// Empty: the `null` graph.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerGraph {
    pub slots: Vec<Slot>,
    pub factor: f64,
}

impl Default for PlayerGraph {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            factor: 1.0,
        }
    }
}

/// The processing-size scaler's label: outside the slots' labels, so it
/// never renumbers them.
pub const SCALER: &str = "scale@vs";

/// swscale's method for the processing-size scaler (`PlayerGraph::render`).
pub const SCALE_FLAGS: &str = "bilinear";

impl PlayerGraph {
    /// The graph for these chains, built from scratch: every node in graph
    /// order, a neutral switchable node as a pass-through slot (it costs no
    /// processing, and a later move updates it live). Only neutral nodes:
    /// no graph at all, so a neutral chain costs nothing (no copy-back
    /// decoding either).
    pub fn build(resources: &[Resource<VideoNode>], factor: f64) -> Result<Self> {
        let nodes = player_nodes(resources)?;
        if nodes.iter().all(VideoNode::neutral) {
            return Ok(Self::default());
        }
        Ok(Self {
            slots: nodes
                .into_iter()
                .map(|node| Slot {
                    enabled: !(node.neutral() && node.switchable()),
                    node,
                })
                .collect(),
            factor: clamp_factor(factor),
        })
    }
    /// The same slots at another processing size.
    pub fn at(&self, factor: f64) -> Self {
        Self {
            slots: self.slots.clone(),
            factor: if self.slots.is_empty() {
                1.0
            } else {
                clamp_factor(factor)
            },
        }
    }
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
    /// Some slot changes frames: the graph is more than pass-through.
    pub fn acts(&self) -> bool {
        self.slots
            .iter()
            .any(|slot| slot.enabled && !slot.node.neutral())
    }
    /// Where the scaler goes: after the last deinterlacer (its fields must
    /// be whole), otherwise first.
    fn scaler_at(&self) -> usize {
        self.slots
            .iter()
            .rposition(|slot| matches!(slot.node, VideoNode::Deinterlace { .. }))
            .map_or(0, |index| index + 1)
    }
    /// The factor slot `index` runs at: the graph's after the scaler.
    fn factor_at(&self, index: usize) -> f64 {
        if index >= self.scaler_at() {
            self.factor
        } else {
            1.0
        }
    }
    /// The graph text for mpv's lavfi wrapper; `null` when empty.
    pub fn render(&self) -> String {
        let f = self.factor;
        let scaler = (f < 1.0 && !self.slots.is_empty()).then(|| {
            format!("{SCALER}=w='2*trunc(iw*{f}/2)':h='2*trunc(ih*{f}/2)':flags={SCALE_FLAGS}")
        });
        let at = self.scaler_at();
        let mut filters = Vec::new();
        for (index, slot) in self.slots.iter().enumerate() {
            if index == at
                && let Some(scaler) = &scaler
            {
                filters.push(scaler.clone());
            }
            let parts = slot.node.filters_at(self.factor_at(index));
            for (part, mut filter) in parts.into_iter().enumerate() {
                if part == 0 && !slot.enabled {
                    filter.parameters.push(parameter("enable", 0, true));
                }
                let parameters = filter
                    .parameters
                    .iter()
                    .map(|p| {
                        if p.name.is_empty() {
                            p.value.clone()
                        } else {
                            format!("{}={}", p.name, p.value)
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(":");
                let label = label(filter.name, "n", index, part);
                filters.push(if parameters.is_empty() {
                    label
                } else {
                    format!("{label}={parameters}")
                });
            }
        }
        if at >= self.slots.len()
            && let Some(scaler) = scaler
        {
            filters.push(scaler);
        }
        if filters.is_empty() {
            "null".into()
        } else {
            filters.join(",")
        }
    }
    /// How to reach `resources` from this graph without rebuilding it: the
    /// graph afterwards and the runtime commands, or `None` when it has to
    /// be rebuilt (`build`). Each wanted node takes the next slot with the
    /// same filters and options whose differing values are all live; the
    /// slots it passes over, and those left at the end, switch to
    /// pass-through, which only switchable or neutral ones can. A neutral
    /// wanted node without a slot is left out (it would change nothing). A
    /// neutral switchable node switches its slot to pass-through (values
    /// that are not live then keep their old value in the filter).
    pub fn plan(
        &self,
        resources: &[Resource<VideoNode>],
    ) -> Result<Option<(Self, Vec<RuntimeCommand>)>> {
        let wanted = player_nodes(resources)?;
        let mut next = self.clone();
        let mut commands = Vec::new();
        let mut from = 0;
        for node in &wanted {
            let mut found = None;
            for index in from..next.slots.len() {
                if let Some(update) = next.update(index, node) {
                    found = Some((index, update));
                    break;
                }
                if !next.can_pass(index) {
                    break;
                }
            }
            match found {
                Some((index, (update, store))) => {
                    for skipped in from..index {
                        commands.extend(next.pass(skipped));
                    }
                    commands.extend(update);
                    next.slots[index].enabled = !(node.neutral() && node.switchable());
                    if store {
                        next.slots[index].node = node.clone();
                    }
                    from = index + 1;
                }
                None if node.neutral() => {}
                None => return Ok(None),
            }
        }
        for rest in from..next.slots.len() {
            if !next.can_pass(rest) {
                return Ok(None);
            }
            commands.extend(next.pass(rest));
        }
        Ok(Some((next, commands)))
    }
    /// Slot `index` can stop acting: it already passes frames through, it
    /// is neutral (an identity transform's `null`), or it is switchable.
    fn can_pass(&self, index: usize) -> bool {
        let slot = &self.slots[index];
        !slot.enabled || slot.node.neutral() || slot.node.switchable()
    }
    /// Switch slot `index` to pass-through (`can_pass` holds).
    fn pass(&mut self, index: usize) -> Option<RuntimeCommand> {
        let slot = &self.slots[index];
        if !slot.enabled || !slot.node.switchable() {
            return None;
        }
        self.slots[index].enabled = false;
        Some(self.enable(index, false))
    }
    /// `enable` on slot `index`'s (single) filter.
    fn enable(&self, index: usize, on: bool) -> RuntimeCommand {
        RuntimeCommand {
            target: label(self.slots[index].node.name(), "n", index, 0),
            option: "enable",
            value: if on { "1" } else { "0" }.into(),
        }
    }
    /// The commands that make slot `index` hold `node`, and whether the
    /// slot then holds its values; `None` when it cannot: other filters or
    /// options, or a value that is not live on a node that has to act. A
    /// neutral switchable node only switches the slot to pass-through when
    /// some value is not live (the filter keeps its old values).
    fn update(&self, index: usize, node: &VideoNode) -> Option<(Vec<RuntimeCommand>, bool)> {
        let slot = &self.slots[index];
        let factor = self.factor_at(index);
        let (old, new) = (slot.node.filters_at(factor), node.filters_at(factor));
        if old.len() != new.len() || old.iter().zip(&new).any(|(a, b)| !same_options(a, b)) {
            return None;
        }
        let acts = !(node.neutral() && node.switchable());
        let mut values = Vec::new();
        let mut live = true;
        for (part, (old, new)) in old.iter().zip(&new).enumerate() {
            for (before, after) in old.parameters.iter().zip(&new.parameters) {
                if before.value != after.value {
                    live &= after.runtime;
                    values.push(RuntimeCommand {
                        target: label(new.name, "n", index, part),
                        option: after.name,
                        value: after.command_value(),
                    });
                }
            }
        }
        if !live && acts {
            return None;
        }
        let mut commands = Vec::new();
        if !acts && slot.enabled {
            commands.push(self.enable(index, false));
        }
        if live {
            commands.extend(values);
        }
        if acts && !slot.enabled {
            commands.push(self.enable(index, true));
        }
        Some((commands, live))
    }
    /// The display size of the graph's output for frames of display size
    /// `input` at full size (`display_size`).
    pub fn display_size(&self, input: (f64, f64)) -> (f64, f64) {
        display_size(self.slots.iter().map(|slot| &slot.node), input)
    }
}

/// The display size after `nodes` for frames of display size `input`:
/// quarter turns swap the sides, crop and pad change the aspect; the other
/// nodes keep it.
pub fn display_size<'a>(
    nodes: impl Iterator<Item = &'a VideoNode>,
    input: (f64, f64),
) -> (f64, f64) {
    nodes.fold(input, |(w, h), node| match node {
        VideoNode::Transform {
            rotate: 90 | 270, ..
        } => (h, w),
        VideoNode::Reframe {
            mode: ReframeMode::Crop,
            aspect,
            ..
        } => (w.min(h * aspect), h.min(w / aspect)),
        VideoNode::Reframe {
            mode: ReframeMode::Pad,
            aspect,
            ..
        } => (w.max(h * aspect), h.max(w / aspect)),
        _ => (w, h),
    })
}

/// The chains' output display size (`display_size`) in player order.
pub fn chain_display_size(
    resources: &[Resource<VideoNode>],
    input: (f64, f64),
) -> Result<(f64, f64)> {
    Ok(display_size(player_nodes(resources)?.iter(), input))
}

/// A processing factor in (0, 1]; anything else is 1.
fn clamp_factor(factor: f64) -> f64 {
    if factor.is_finite() && factor > 0.0 {
        factor.min(1.0)
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resource<N>(manifest: &str, id: &str, nodes: Vec<N>) -> Resource<N> {
        Resource {
            manifest_id: manifest.into(),
            resource_id: id.into(),
            nodes,
        }
    }
    fn tone(brightness: f64) -> VideoNode {
        VideoNode::Eq {
            brightness,
            contrast: 1.0,
            saturation: 1.0,
            gamma: 1.0,
        }
    }
    fn blur(sigma: f64) -> VideoNode {
        VideoNode::Gblur { sigma, steps: 3 }
    }

    #[test]
    fn invalid_numbers_nodes_and_duplicate_keys_are_rejected() {
        for node in [
            tone(f64::NAN),
            tone(f64::INFINITY),
            blur(-1.0),
            VideoNode::Gblur {
                sigma: 1.0,
                steps: 2,
            },
        ] {
            let graph = Descriptors::Video(vec![resource("owner", "r", vec![node])]);
            assert!(render_lavfi(&graph).is_err());
            assert!(runtime_commands(&graph, &graph).is_err());
        }
        let duplicate = resource("owner", "same", vec![tone(0.0)]);
        assert!(validate(&Descriptors::Video(vec![duplicate.clone(), duplicate])).is_err());
        assert!(
            serde_json::from_str::<VideoNode>(
                r#"{"kind":"arbitraryFilter","expression":"movie=file"}"#
            )
            .is_err()
        );
        assert!(
            validate(&Descriptors::Audio(vec![resource(
                "a",
                "r",
                vec![AudioNode::Volume { gain_db: 1.0 }]
            )]))
            .is_err()
        );
    }

    #[test]
    fn stable_owner_then_resource_order_preserves_internal_node_order() {
        let a = resource("a", "z", vec![tone(0.0), blur(1.0)]);
        let b = resource("b", "a", vec![tone(0.2)]);
        let first = Descriptors::Video(vec![b.clone(), a.clone()]);
        let reordered = Descriptors::Video(vec![a, b]);
        let graph = render_lavfi(&first).unwrap();
        assert_eq!(graph, render_lavfi(&reordered).unwrap());
        assert!(graph.find("eq@n0").unwrap() < graph.find("gblur@n1").unwrap());
        assert!(graph.find("gblur@n1").unwrap() < graph.find("eq@n2").unwrap());
        assert_eq!(
            runtime_commands(&first, &reordered).unwrap(),
            UpdatePlan::Commands(vec![])
        );
    }

    #[test]
    fn updates_target_sorted_node_indices_without_rebuilding_the_chain() {
        let old = Descriptors::Video(vec![
            resource("z", "r", vec![blur(0.0)]),
            resource("a", "r", vec![tone(0.0)]),
        ]);
        let new = Descriptors::Video(vec![
            resource("a", "r", vec![tone(-0.2)]),
            resource("z", "r", vec![blur(2.0)]),
        ]);
        let UpdatePlan::Commands(commands) = runtime_commands(&old, &new).unwrap() else {
            panic!("compatible parameters should update in place")
        };
        assert_eq!(commands.len(), 3);
        assert_eq!(commands[0].target, "eq@n0");
        assert_eq!(commands[0].option, "brightness");
        assert_eq!(commands[0].value.parse::<f64>().unwrap(), -0.2);
        assert!(
            commands[1..]
                .iter()
                .all(|command| command.target == "gblur@n1")
        );
        assert_eq!(commands[1].option, "sigma");
        assert_eq!(commands[2].option, "sigmaV");
    }

    #[test]
    fn topology_or_unmeasured_options_require_separate_reconfiguration() {
        let old = Descriptors::Video(vec![resource("a", "r", vec![tone(0.0)])]);
        let changed = Descriptors::Video(vec![resource("a", "r", vec![blur(1.0)])]);
        let removed = Descriptors::Video(vec![]);
        assert_eq!(
            runtime_commands(&old, &changed).unwrap(),
            UpdatePlan::NeedsReconfigure
        );
        assert_eq!(
            runtime_commands(&old, &removed).unwrap(),
            UpdatePlan::NeedsReconfigure
        );
        let eq = |frequency| {
            Descriptors::Audio(vec![resource(
                "a",
                "r",
                vec![AudioNode::Equalizer {
                    frequency,
                    q: 1.0,
                    gain_db: 2.0,
                }],
            )])
        };
        assert_eq!(
            runtime_commands(&eq(1000.0), &eq(2000.0)).unwrap(),
            UpdatePlan::NeedsReconfigure
        );
    }

    fn video(nodes: Vec<VideoNode>) -> String {
        render_lavfi(&Descriptors::Video(vec![resource("a", "r", nodes)])).unwrap()
    }

    #[test]
    fn round_two_video_nodes_render_fixed_ffmpeg_filters() {
        let graph = video(vec![
            VideoNode::Hue { degrees: -30.0 },
            VideoNode::Sharpen {
                amount: 1.5,
                size: SharpenSize::Large,
            },
            VideoNode::Denoise {
                luma_spatial: 4.0,
                chroma_spatial: 3.0,
                luma_temporal: 6.0,
                chroma_temporal: 0.0,
            },
            VideoNode::Deblock {
                strength: DeblockStrength::Strong,
            },
            VideoNode::Deband {
                threshold: 0.02,
                range: 16.0,
            },
            VideoNode::Deinterlace {
                when: DeinterlaceWhen::Interlaced,
                output: DeinterlaceOutput::Field,
            },
        ]);
        assert_eq!(
            graph,
            "hue@n0=h=-30,unsharp@n1=lx=7:ly=7:la=1.5,\
             hqdn3d@n2=luma_spatial=4:chroma_spatial=3:luma_tmp=6:chroma_tmp=0.001,\
             deblock@n3=filter=strong,deband@n4=1thr=0.02:2thr=0.02:3thr=0.02:4thr=0.02:r=16,\
             bwdif@n5=mode=send_field:deint=interlaced"
        );
        let crop = video(vec![VideoNode::Reframe {
            mode: ReframeMode::Crop,
            aspect: 2.35,
            x: 0.0,
            y: -1.0,
        }]);
        assert_eq!(
            crop,
            "crop@n0=w='2*trunc(min(iw,ih*2.35/sar)/2)':h='2*trunc(min(ih,iw*sar/2.35)/2)':\
             x='(iw-ow)*(1+(0))/2':y='(ih-oh)*(1+(-1))/2'"
        );
        let pad = video(vec![VideoNode::Reframe {
            mode: ReframeMode::Pad,
            aspect: 1.0,
            x: 0.5,
            y: 0.0,
        }]);
        assert!(pad.starts_with("pad@n0=w='2*ceil(max(iw,ih*1/sar)/2)'"));
        assert!(pad.contains("x='(ow-iw)*(1+(0.5))/2'"));
    }

    #[test]
    fn transform_composes_rotation_then_mirroring_and_cancels_flip_pairs() {
        let transform = |rotate, flip_h, flip_v| {
            video(vec![VideoNode::Transform {
                rotate,
                flip_h,
                flip_v,
            }])
        };
        assert_eq!(transform(0, false, false), "null@n0");
        assert_eq!(transform(90, false, false), "transpose@n0=dir=clock");
        assert_eq!(
            transform(270, true, false),
            "transpose@n0=dir=cclock,hflip@n0x1"
        );
        assert_eq!(transform(180, false, false), "hflip@n0,vflip@n0x1");
        assert_eq!(transform(180, true, false), "vflip@n0");
        assert_eq!(transform(180, true, true), "null@n0");
        assert_eq!(transform(0, false, true), "vflip@n0");
        let rejected = Descriptors::Video(vec![resource(
            "a",
            "r",
            vec![VideoNode::Transform {
                rotate: 45,
                flip_h: false,
                flip_v: false,
            }],
        )]);
        assert!(validate(&rejected).is_err());
        // Later nodes keep their own index after a multi-filter node.
        let chain = video(vec![
            VideoNode::Transform {
                rotate: 180,
                flip_h: false,
                flip_v: false,
            },
            VideoNode::Hue { degrees: 10.0 },
        ]);
        assert_eq!(chain, "hflip@n0,vflip@n0x1,hue@n1=h=10");
    }

    /// The owned chain runs after the host's orientation filter, so a 90°
    /// transform on a container-rotated (90°) 1920x1080 source shows 1920x1080.
    #[test]
    fn transform_applies_after_source_orientation() {
        let size = |rotate: u16, (w, h): (u32, u32)| {
            if rotate % 180 == 90 { (h, w) } else { (w, h) }
        };
        let oriented = size(90, (1920, 1080));
        assert_eq!(oriented, (1080, 1920));
        assert_eq!(size(90, oriented), (1920, 1080));
        assert_eq!(size(180, oriented), (1080, 1920));
        assert!(
            crate::playback::source_geometry::INITIAL_FILTERS.starts_with("@vestra-orientation:"),
            "the orientation stage is installed before any owned `vf add`"
        );
    }

    #[test]
    fn hue_changes_in_place_and_other_new_options_reconfigure() {
        let hue = |degrees| {
            Descriptors::Video(vec![resource("a", "r", vec![VideoNode::Hue { degrees }])])
        };
        let UpdatePlan::Commands(commands) = runtime_commands(&hue(0.0), &hue(45.0)).unwrap()
        else {
            panic!("hue is a runtime option")
        };
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].target, "hue@n0");
        assert_eq!(commands[0].option, "h");
        assert_eq!(commands[0].value, "45");
        for range in [-180.5, 180.5, f64::NAN] {
            assert!(validate(&hue(range)).is_err());
        }
        let sharpen = |amount| {
            Descriptors::Video(vec![resource(
                "a",
                "r",
                vec![VideoNode::Sharpen {
                    amount,
                    size: SharpenSize::Small,
                }],
            )])
        };
        assert_eq!(
            runtime_commands(&sharpen(0.5), &sharpen(1.0)).unwrap(),
            UpdatePlan::NeedsReconfigure
        );
        assert!(validate(&sharpen(2.1)).is_err());
        let deband = |threshold, range| {
            Descriptors::Video(vec![resource(
                "a",
                "r",
                vec![VideoNode::Deband { threshold, range }],
            )])
        };
        assert!(validate(&deband(0.003, 1.0)).is_ok());
        assert!(validate(&deband(0.5, 64.0)).is_ok());
        assert!(validate(&deband(0.002, 16.0)).is_err());
        assert!(validate(&deband(0.02, 16.5)).is_err());
        assert!(validate(&deband(0.02, 65.0)).is_err());
        let reframe = |aspect, x| {
            Descriptors::Video(vec![resource(
                "a",
                "r",
                vec![VideoNode::Reframe {
                    mode: ReframeMode::Crop,
                    aspect,
                    x,
                    y: 0.0,
                }],
            )])
        };
        assert!(validate(&reframe(0.25, -1.0)).is_ok());
        assert!(validate(&reframe(0.2, 0.0)).is_err());
        assert!(validate(&reframe(4.0, 1.1)).is_err());
        let wire: VideoNode = serde_json::from_str(
            r#"{"kind":"denoise","lumaSpatial":1,"chromaSpatial":2,"lumaTemporal":3,"chromaTemporal":4}"#,
        )
        .unwrap();
        assert!(
            matches!(wire, VideoNode::Denoise { chroma_temporal, .. } if chroma_temporal == 4.0)
        );
        assert!(
            serde_json::from_str::<VideoNode>(
                r#"{"kind":"transform","rotate":90,"flipH":false,"flipV":true}"#
            )
            .is_ok()
        );
        assert!(
            serde_json::from_str::<VideoNode>(
                r#"{"kind":"deinterlace","when":"bob","output":"frame"}"#
            )
            .is_err()
        );
    }

    #[test]
    fn frame_blend_goes_after_every_chain_and_only_once() {
        let blend = |fps| VideoNode::FrameBlend { fps };
        let denoise = VideoNode::Denoise {
            luma_spatial: 1.0,
            chroma_spatial: 1.0,
            luma_temporal: 1.0,
            chroma_temporal: 1.0,
        };
        // "a" sorts first, but its frameBlend still runs after "b"'s denoise.
        let graph = Descriptors::Video(vec![
            resource("a", "r", vec![blend(48.0), tone(0.1)]),
            resource("b", "r", vec![denoise]),
        ]);
        let text = render_lavfi(&graph).unwrap();
        assert!(text.starts_with("eq@n0="), "{text}");
        assert!(text.find("hqdn3d@n1").unwrap() < text.find("framerate@n2").unwrap());
        assert!(text.ends_with("framerate@n2=fps=48"), "{text}");
        // A second one anywhere is invalid.
        for second in [
            vec![resource("a", "r", vec![blend(48.0), blend(60.0)])],
            vec![
                resource("a", "r", vec![blend(48.0)]),
                resource("b", "r", vec![blend(60.0)]),
            ],
        ] {
            assert!(validate(&Descriptors::Video(second)).is_err());
        }
        for fps in [23.0, 121.0, 47.5, f64::NAN] {
            let one = Descriptors::Video(vec![resource("a", "r", vec![blend(fps)])]);
            assert!(validate(&one).is_err(), "{fps}");
        }
        // Changing fps rebuilds; runtime updates elsewhere keep their indices.
        let base = Descriptors::Video(vec![
            resource("a", "r", vec![blend(48.0), tone(0.1)]),
            resource("b", "r", vec![tone(0.0)]),
        ]);
        let faster = Descriptors::Video(vec![
            resource("a", "r", vec![blend(60.0), tone(0.1)]),
            resource("b", "r", vec![tone(0.0)]),
        ]);
        assert_eq!(
            runtime_commands(&base, &faster).unwrap(),
            UpdatePlan::NeedsReconfigure
        );
        let brighter = Descriptors::Video(vec![
            resource("a", "r", vec![blend(48.0), tone(0.1)]),
            resource("b", "r", vec![tone(0.3)]),
        ]);
        let UpdatePlan::Commands(commands) = runtime_commands(&base, &brighter).unwrap() else {
            panic!("eq changes in place");
        };
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].target, "eq@n1");
        assert!(serde_json::from_str::<VideoNode>(r#"{"kind":"frameBlend","fps":48}"#).is_ok());
    }

    fn deinterlace(when: DeinterlaceWhen, output: DeinterlaceOutput) -> VideoNode {
        VideoNode::Deinterlace { when, output }
    }

    /// `when: "auto"` is the player's own deinterlacer: not in the player's
    /// graph, first in the offline one (exports), only at field rate, and
    /// alone among the deinterlace nodes of its chain.
    #[test]
    fn auto_deinterlace_is_the_players_and_bwdif_first_offline() {
        let auto = || deinterlace(DeinterlaceWhen::Auto, DeinterlaceOutput::Field);
        let graph = Descriptors::Video(vec![
            resource("a", "r", vec![tone(0.1)]),
            resource("b", "r", vec![blur(2.0), auto()]),
        ]);
        assert_eq!(
            render_player(&graph).unwrap(),
            "eq@n0=brightness=0.1:contrast=1:saturation=1:gamma=1,\
             gblur@n1=sigma=2:sigmaV=2:steps=3"
        );
        let offline = render_lavfi(&graph).unwrap();
        assert!(
            offline.starts_with("bwdif@n0=mode=send_field:deint=interlaced,eq@n1="),
            "{offline}"
        );
        // A chain of only the player's deinterlacer leaves mpv's graph empty
        // and needs no frames in memory.
        let alone = Descriptors::Video(vec![resource("a", "r", vec![auto()])]);
        assert_eq!(render_player(&alone).unwrap(), "null");
        let Descriptors::Video(resources) = &alone else {
            unreachable!()
        };
        assert!(player_deinterlace(resources.iter()));
        assert!(!needs_frames_in_memory(resources.iter()));
        let Descriptors::Video(resources) = &graph else {
            unreachable!()
        };
        assert!(player_deinterlace(resources.iter()));
        assert!(needs_frames_in_memory(resources.iter()));
        // The explicit modes are FFmpeg filters as before.
        for when in [DeinterlaceWhen::Interlaced, DeinterlaceWhen::All] {
            let explicit = vec![resource(
                "a",
                "r",
                vec![deinterlace(when, DeinterlaceOutput::Frame)],
            )];
            assert!(!player_deinterlace(explicit.iter()));
            assert!(needs_frames_in_memory(explicit.iter()));
            assert!(
                render_player(&Descriptors::Video(explicit))
                    .unwrap()
                    .starts_with("bwdif@n0=mode=send_frame")
            );
        }
        // Live updates elsewhere keep the player graph's indices.
        let brighter = Descriptors::Video(vec![
            resource("a", "r", vec![tone(0.3)]),
            resource("b", "r", vec![blur(2.0), auto()]),
        ]);
        let UpdatePlan::Commands(commands) = runtime_commands(&graph, &brighter).unwrap() else {
            panic!("eq changes in place");
        };
        assert_eq!(commands[0].target, "eq@n0");
        // Switching between auto and an explicit mode rebuilds.
        let explicit = Descriptors::Video(vec![
            resource("a", "r", vec![tone(0.1)]),
            resource(
                "b",
                "r",
                vec![
                    blur(2.0),
                    deinterlace(DeinterlaceWhen::Interlaced, DeinterlaceOutput::Field),
                ],
            ),
        ]);
        assert_eq!(
            runtime_commands(&graph, &explicit).unwrap(),
            UpdatePlan::NeedsReconfigure
        );
        // Refused: frame rate, and another deinterlace node in the same chain.
        let refused = [
            vec![resource(
                "a",
                "r",
                vec![deinterlace(DeinterlaceWhen::Auto, DeinterlaceOutput::Frame)],
            )],
            vec![resource(
                "a",
                "r",
                vec![
                    auto(),
                    deinterlace(DeinterlaceWhen::All, DeinterlaceOutput::Field),
                ],
            )],
            vec![resource("a", "r", vec![auto(), auto()])],
        ];
        for chain in refused {
            assert!(validate(&Descriptors::Video(chain)).is_err());
        }
        // Several owners may each ask for it.
        let shared = Descriptors::Video(vec![
            resource("a", "r", vec![auto()]),
            resource("b", "r", vec![auto()]),
            resource(
                "c",
                "r",
                vec![deinterlace(DeinterlaceWhen::All, DeinterlaceOutput::Frame)],
            ),
        ]);
        assert!(validate(&shared).is_ok());
        assert_eq!(
            serde_json::from_str::<VideoNode>(
                r#"{"kind":"deinterlace","when":"auto","output":"field"}"#
            )
            .unwrap(),
            auto()
        );
    }

    #[test]
    fn channel_modes_route_a_stereo_mix() {
        let channels = |mode| {
            render_lavfi(&Descriptors::Audio(vec![resource(
                "a",
                "r",
                vec![
                    AudioNode::Volume { gain_db: 0.0 },
                    AudioNode::Channels { mode },
                ],
            )]))
            .unwrap()
        };
        assert_eq!(channels(ChannelMode::Stereo), "volume@n0=volume=1,anull@n1");
        assert_eq!(
            channels(ChannelMode::Left),
            "volume@n0=volume=1,aformat@n1=channel_layouts=stereo,pan@n1x1=stereo|c0=c0|c1=c0"
        );
        assert!(channels(ChannelMode::Swap).ends_with("pan@n1x1=stereo|c0=c1|c1=c0"));
        assert!(channels(ChannelMode::Mono).contains("c0=0.5*c0+0.5*c1"));
        assert!(channels(ChannelMode::Right).ends_with("stereo|c0=c1|c1=c1"));
        let audio =
            |mode| Descriptors::Audio(vec![resource("a", "r", vec![AudioNode::Channels { mode }])]);
        assert_eq!(
            runtime_commands(&audio(ChannelMode::Left), &audio(ChannelMode::Right)).unwrap(),
            UpdatePlan::NeedsReconfigure
        );
        assert_eq!(
            runtime_commands(&audio(ChannelMode::Stereo), &audio(ChannelMode::Left)).unwrap(),
            UpdatePlan::NeedsReconfigure
        );
        assert!(serde_json::from_str::<AudioNode>(r#"{"kind":"channels","mode":"swap"}"#).is_ok());
    }

    #[test]
    fn live_and_offline_volume_share_db_conversion_and_norm_stays_present() {
        let chain = |gain_db, enabled| {
            Descriptors::Audio(vec![resource(
                "a",
                "r",
                vec![
                    AudioNode::Volume { gain_db },
                    AudioNode::Dynaudnorm {
                        enabled,
                        max_gain: 2.0,
                        peak: 0.9,
                    },
                ],
            )])
        };
        let old = chain(0.0, true);
        let new = chain(-6.0, false);
        let graph = render_lavfi(&new).unwrap();
        let UpdatePlan::Commands(commands) = runtime_commands(&old, &new).unwrap() else {
            panic!("gain/bypass changes keep topology")
        };
        let volume = commands
            .iter()
            .find(|command| command.target == "volume@n0")
            .unwrap();
        let linear = volume.value.parse::<f64>().unwrap();
        assert!((linear - 0.5011872336272722).abs() < 1e-12);
        assert!(graph.contains(&format!("volume@n0=volume={}", volume.value)));
        assert!(graph.contains("dynaudnorm@n1=framelen=100:gausssize=5"));
        let bypass = commands
            .iter()
            .find(|command| command.option == "enable")
            .unwrap();
        assert_eq!(bypass.target, "dynaudnorm@n1");
        assert_eq!(bypass.value, "0");
    }

    fn plane(mode: ConvolutionMode, matrix: &[f64], rdiv: f64, bias: f64) -> ConvolutionPlane {
        ConvolutionPlane {
            mode,
            matrix: matrix.to_vec(),
            rdiv,
            bias,
        }
    }
    const SHARPEN: [f64; 9] = [0.0, -1.0, 0.0, -1.0, 5.0, -1.0, 0.0, -1.0, 0.0];

    #[test]
    fn convolution_writes_each_given_plane_and_leaves_the_others() {
        let graph = video(vec![VideoNode::Convolution {
            planes: vec![
                Some(plane(ConvolutionMode::Square, &SHARPEN, 1.0, 0.0)),
                None,
                Some(plane(ConvolutionMode::Row, &[1.0, 2.0, 1.0], 0.25, 16.0)),
            ],
        }]);
        assert_eq!(
            graph,
            "convolution@n0=0m='0 -1 0 -1 5 -1 0 -1 0':0rdiv=1:0bias=0:0mode=square:2m='1 2 1':2rdiv=0.25:2bias=16:2mode=row"
        );
        // 5×5 and 7×7 squares, a column of 49, a row of 1.
        for (mode, count) in [
            (ConvolutionMode::Square, 25),
            (ConvolutionMode::Square, 49),
            (ConvolutionMode::Column, 49),
            (ConvolutionMode::Row, 1),
        ] {
            let node = VideoNode::Convolution {
                planes: vec![Some(plane(mode, &vec![1.0; count], 0.0, 0.0))],
            };
            assert!(node.validate().is_ok(), "{mode:?} {count}");
        }
    }

    #[test]
    fn convolution_values_are_checked_strictly() {
        let bad = [
            vec![Some(plane(ConvolutionMode::Square, &[1.0; 8], 0.0, 0.0))],
            vec![Some(plane(ConvolutionMode::Square, &[1.0; 16], 0.0, 0.0))],
            vec![Some(plane(ConvolutionMode::Row, &[1.0; 2], 0.0, 0.0))],
            vec![Some(plane(ConvolutionMode::Column, &[1.0; 51], 0.0, 0.0))],
            vec![Some(plane(ConvolutionMode::Row, &[], 0.0, 0.0))],
            vec![Some(plane(ConvolutionMode::Row, &[0.5], 0.0, 0.0))],
            vec![Some(plane(ConvolutionMode::Row, &[1025.0], 0.0, 0.0))],
            vec![Some(plane(ConvolutionMode::Row, &[-1025.0], 0.0, 0.0))],
            vec![Some(plane(ConvolutionMode::Row, &[f64::NAN], 0.0, 0.0))],
            vec![Some(plane(ConvolutionMode::Row, &[1.0], -0.5, 0.0))],
            vec![Some(plane(ConvolutionMode::Row, &[1.0], 257.0, 0.0))],
            vec![Some(plane(
                ConvolutionMode::Row,
                &[1.0],
                f64::INFINITY,
                0.0,
            ))],
            vec![Some(plane(ConvolutionMode::Row, &[1.0], 1.0, -1.0))],
            vec![Some(plane(ConvolutionMode::Row, &[1.0], 1.0, 65536.0))],
            vec![],
            vec![None],
            vec![None; 5],
        ];
        for planes in bad {
            let node = VideoNode::Convolution {
                planes: planes.clone(),
            };
            assert!(node.validate().is_err(), "{planes:?}");
        }
        // No raw strings: unknown fields and string matrices are refused.
        for text in [
            r#"{"kind":"convolution","planes":[{"mode":"square","matrix":"1 1 1","rdiv":0,"bias":0}]}"#,
            r#"{"kind":"convolution","planes":[{"mode":"square","matrix":[1],"rdiv":0,"bias":0,"m":"x"}]}"#,
            r#"{"kind":"convolution","planes":[{"mode":"diagonal","matrix":[1],"rdiv":0,"bias":0}]}"#,
            r#"{"kind":"convolution","planes":[{"mode":"row","matrix":[1]}]}"#,
            r#"{"kind":"lut3d","file":"/a.cube","interpolation":"tetrahedral","clut":"first"}"#,
        ] {
            assert!(serde_json::from_str::<VideoNode>(text).is_err(), "{text}");
        }
    }

    #[test]
    fn lut3d_paths_are_quoted_for_both_graph_parsers() {
        let file = if cfg!(windows) {
            r"C:\Users\O'Brien\looks, warm; v2\film.cube"
        } else {
            "/Users/O'Brien/looks, warm; v2/film.cube"
        };
        let node = VideoNode::Lut3d {
            file: file.into(),
            interpolation: Lut3dInterpolation::Tetrahedral,
        };
        let graph = video(vec![node.clone()]);
        let expected = if cfg!(windows) {
            r"lut3d@n0=file=\'C:\\Users\\O\'\\\'\'Brien\\looks\, warm\; v2\\film.cube\':interp=tetrahedral"
        } else {
            r"lut3d@n0=file=\'/Users/O\'\\\'\'Brien/looks\, warm\; v2/film.cube\':interp=tetrahedral"
        };
        assert_eq!(graph, expected);
        assert!(needs_frames_in_memory(
            [resource("a", "r", vec![node])].iter()
        ));
        for bad in [
            "relative/film.cube",
            if cfg!(windows) {
                r"C:\looks\film.3dl"
            } else {
                "/looks/film.3dl"
            },
            if cfg!(windows) {
                r"C:\looks[1]\film.cube"
            } else {
                "/looks[1]/film.cube"
            },
            if cfg!(windows) {
                "C:\\looks\n\\film.cube"
            } else {
                "/looks\n/film.cube"
            },
        ] {
            let node = VideoNode::Lut3d {
                file: bad.into(),
                interpolation: Lut3dInterpolation::Trilinear,
            };
            assert!(node.validate().is_err(), "{bad}");
        }
    }

    /// The graphs above, run by FFmpeg (the offline path of snapshots and
    /// exports): a box blur smooths an edge, a sharpening matrix changes
    /// one, and a LUT in a directory named with a quote, a comma and a
    /// semicolon inverts grey. Needs `ffmpeg` (`VESTRA_FFMPEG` or PATH):
    /// `cargo test --locked -- --ignored ffmpeg_runs`.
    #[test]
    #[ignore = "needs ffmpeg"]
    fn ffmpeg_runs_convolution_and_lut3d_graphs() {
        let ffmpeg = std::env::var("VESTRA_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
        let run = |source: &str, graph: &str| -> Vec<u8> {
            let output = std::process::Command::new(&ffmpeg)
                .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i"])
                .arg(source)
                .arg("-vf")
                .arg(format!("{graph},format=gray"))
                .args(["-frames:v", "1", "-f", "rawvideo", "-"])
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{graph}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            output.stdout
        };
        // A vertical edge: left half black, right half white.
        let edge = "color=black:s=16x16,format=gray,drawbox=x=8:y=0:w=8:h=16:color=white:t=fill";
        let blur = video(vec![VideoNode::Convolution {
            planes: vec![Some(plane(ConvolutionMode::Square, &[1.0; 9], 0.0, 0.0))],
        }]);
        let blurred = run(edge, &blur);
        let row = &blurred[16 * 8..16 * 9];
        assert!(row[7] > 40 && row[7] < 215, "blurred edge {row:?}");
        let identity = video(vec![VideoNode::Convolution {
            planes: vec![Some(plane(
                ConvolutionMode::Square,
                &[0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0],
                1.0,
                0.0,
            ))],
        }]);
        let unchanged = run(edge, &identity);
        assert!(unchanged[16 * 8 + 7] < 20, "identity keeps the edge");
        let sharpen = video(vec![VideoNode::Convolution {
            planes: vec![Some(plane(ConvolutionMode::Square, &SHARPEN, 1.0, 0.0))],
        }]);
        let gray = "color=gray:s=16x16,format=gray,drawbox=x=8:y=0:w=8:h=16:color=0xa0a0a0:t=fill";
        assert_ne!(run(gray, &sharpen), run(gray, "null"), "sharpening");
        // An inverting 2-point LUT, in a directory the graph must escape.
        let dir = tempfile::tempdir().unwrap();
        let looks = dir.path().join("O'Brien, looks; v2");
        std::fs::create_dir(&looks).unwrap();
        let cube = looks.join("invert.cube");
        let mut text = String::from("LUT_3D_SIZE 2\n");
        for b in [1, 0] {
            for g in [1, 0] {
                for r in [1, 0] {
                    text.push_str(&format!("{r} {g} {b}\n"));
                }
            }
        }
        std::fs::write(&cube, text).unwrap();
        let lut = video(vec![VideoNode::Lut3d {
            file: cube.to_str().unwrap().into(),
            interpolation: Lut3dInterpolation::Trilinear,
        }]);
        let inverted = run("color=0x202020:s=16x16", &lut);
        assert!(inverted.iter().all(|v| *v > 200), "{:?}", &inverted[..4]);
    }

    // ---- The player's graph (neutral nodes, pass-through, live, size) ----

    fn chain(nodes: Vec<VideoNode>) -> Vec<Resource<VideoNode>> {
        if nodes.is_empty() {
            Vec::new()
        } else {
            vec![resource("a", "r", nodes)]
        }
    }
    fn hue(degrees: f64) -> VideoNode {
        VideoNode::Hue { degrees }
    }
    fn sharpen(amount: f64) -> VideoNode {
        VideoNode::Sharpen {
            amount,
            size: SharpenSize::Large,
        }
    }
    fn denoise(strength: f64) -> VideoNode {
        VideoNode::Denoise {
            luma_spatial: strength,
            chroma_spatial: strength,
            luma_temporal: strength,
            chroma_temporal: strength,
        }
    }
    fn deband(threshold: f64, range: f64) -> VideoNode {
        VideoNode::Deband { threshold, range }
    }
    /// The commands as `target option value` lines.
    fn lines(commands: &[RuntimeCommand]) -> Vec<String> {
        commands
            .iter()
            .map(|c| format!("{} {} {}", c.target, c.option, c.value))
            .collect()
    }
    fn plan(graph: &PlayerGraph, nodes: Vec<VideoNode>) -> Option<(PlayerGraph, Vec<String>)> {
        graph
            .plan(&chain(nodes))
            .unwrap()
            .map(|(graph, commands)| (graph, lines(&commands)))
    }

    #[test]
    fn neutral_nodes_are_the_ones_that_change_nothing() {
        let identity = |rdiv| ConvolutionPlane {
            mode: ConvolutionMode::Square,
            matrix: vec![0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0],
            rdiv,
            bias: 0.0,
        };
        let neutral = [
            tone(0.0),
            blur(0.0),
            hue(0.0),
            hue(-0.0),
            sharpen(0.0),
            denoise(0.0),
            VideoNode::Transform {
                rotate: 0,
                flip_h: false,
                flip_v: false,
            },
            VideoNode::Convolution {
                planes: vec![Some(identity(0.5)), None, Some(identity(0.0))],
            },
        ];
        for node in &neutral {
            assert!(node.neutral(), "{node:?}");
        }
        let acting = [
            tone(0.01),
            VideoNode::Eq {
                brightness: 0.0,
                contrast: 1.0,
                saturation: 1.0,
                gamma: 1.1,
            },
            blur(0.5),
            hue(1.8),
            sharpen(0.1),
            VideoNode::Denoise {
                luma_spatial: 0.0,
                chroma_spatial: 0.0,
                luma_temporal: 1.0,
                chroma_temporal: 0.0,
            },
            VideoNode::Transform {
                rotate: 0,
                flip_h: true,
                flip_v: false,
            },
            VideoNode::Convolution {
                planes: vec![Some(identity(1.0))],
            },
            // No neutral value: never neutral.
            deband(0.003, 1.0),
            VideoNode::Deblock {
                strength: DeblockStrength::Weak,
            },
            VideoNode::FrameBlend { fps: 60.0 },
        ];
        for node in &acting {
            assert!(!node.neutral(), "{node:?}");
        }
    }

    #[test]
    fn more_options_change_live_with_bare_command_values() {
        let commands = |old: VideoNode, new: VideoNode| {
            let (old, new) = (
                Descriptors::Video(chain(vec![old])),
                Descriptors::Video(chain(vec![new])),
            );
            match runtime_commands(&old, &new).unwrap() {
                UpdatePlan::Commands(commands) => lines(&commands),
                UpdatePlan::NeedsReconfigure => vec!["rebuild".into()],
            }
        };
        assert_eq!(
            commands(denoise(1.0), denoise(2.0)),
            [
                "hqdn3d@n0 luma_spatial 2",
                "hqdn3d@n0 chroma_spatial 2",
                "hqdn3d@n0 luma_tmp 2",
                "hqdn3d@n0 chroma_tmp 2"
            ]
        );
        assert_eq!(
            commands(deband(0.02, 16.0), deband(0.03, 8.0)),
            [
                "deband@n0 1thr 0.03",
                "deband@n0 2thr 0.03",
                "deband@n0 3thr 0.03",
                "deband@n0 4thr 0.03",
                "deband@n0 r 8"
            ]
        );
        assert_eq!(
            commands(
                VideoNode::Deblock {
                    strength: DeblockStrength::Weak
                },
                VideoNode::Deblock {
                    strength: DeblockStrength::Strong
                }
            ),
            ["deblock@n0 filter strong"]
        );
        let convolution = |centre: f64| VideoNode::Convolution {
            planes: vec![Some(plane(
                ConvolutionMode::Square,
                &[0.0, -1.0, 0.0, -1.0, centre, -1.0, 0.0, -1.0, 0.0],
                1.0,
                0.0,
            ))],
        };
        // The graph quotes the matrix; the command takes it bare.
        assert_eq!(
            commands(convolution(5.0), convolution(6.0)),
            ["convolution@n0 0m 0 -1 0 -1 6 -1 0 -1 0"]
        );
        // Another set of planes is another set of options: rebuilt.
        let other = VideoNode::Convolution {
            planes: vec![None, Some(plane(ConvolutionMode::Row, &[1.0; 3], 0.0, 0.0))],
        };
        assert_eq!(commands(convolution(5.0), other), ["rebuild"]);
        let crop = |x: f64, aspect: f64| VideoNode::Reframe {
            mode: ReframeMode::Crop,
            aspect,
            x,
            y: 0.0,
        };
        assert_eq!(
            commands(crop(0.0, 1.0), crop(0.5, 1.0)),
            ["crop@n0 x (iw-ow)*(1+(0.5))/2"]
        );
        assert_eq!(commands(crop(0.0, 1.0), crop(0.0, 2.0)), ["rebuild"]);
        let pad = |x: f64| VideoNode::Reframe {
            mode: ReframeMode::Pad,
            aspect: 2.0,
            x,
            y: 0.0,
        };
        assert_eq!(commands(pad(0.0), pad(0.5)), ["rebuild"]);
        let lut = |interpolation| VideoNode::Lut3d {
            file: std::env::temp_dir()
                .join("a.cube")
                .to_string_lossy()
                .into_owned(),
            interpolation,
        };
        assert_eq!(
            commands(
                lut(Lut3dInterpolation::Trilinear),
                lut(Lut3dInterpolation::Nearest)
            ),
            ["lut3d@n0 interp nearest"]
        );
        // unsharp has no commands.
        assert_eq!(commands(sharpen(0.5), sharpen(1.0)), ["rebuild"]);
    }

    #[test]
    fn a_neutral_or_missing_node_passes_through_live_instead_of_rebuilding() {
        let start = PlayerGraph::build(&chain(vec![tone(0.2), hue(1.8)]), 1.0).unwrap();
        assert_eq!(
            start.render(),
            "eq@n0=brightness=0.2:contrast=1:saturation=1:gamma=1,hue@n1=h=1.8"
        );
        // Hue dragged through 0: the plugin leaves the node out.
        let (gone, commands) = plan(&start, vec![tone(0.2)]).unwrap();
        assert_eq!(commands, ["hue@n1 enable 0"]);
        assert!(!gone.slots[1].enabled);
        // ... and on the other side: the same slot, live.
        let (back, commands) = plan(&gone, vec![tone(0.2), hue(-1.8)]).unwrap();
        assert_eq!(commands, ["hue@n1 h -1.8", "hue@n1 enable 1"]);
        assert!(back.slots[1].enabled);
        // A neutral node instead of none (`keepEq`): the same.
        let (neutral, commands) = plan(&back, vec![tone(0.0), hue(-1.8)]).unwrap();
        assert_eq!(commands, ["eq@n0 enable 0", "eq@n0 brightness 0"]);
        assert!(!neutral.slots[0].enabled && neutral.slots[1].enabled);
        // `[]`: everything passes through; nothing acts any more.
        let (empty, commands) = plan(&neutral, vec![]).unwrap();
        assert_eq!(commands, ["hue@n1 enable 0"]);
        assert!(!empty.acts());
        assert_eq!(empty.slots.len(), 2);
        // A new neutral node without a slot is left out, not added.
        let (same, commands) = plan(&start, vec![tone(0.2), blur(0.0), hue(1.8)]).unwrap();
        assert!(commands.is_empty());
        assert_eq!(same, start);
    }

    #[test]
    fn values_that_are_not_live_and_new_nodes_rebuild() {
        let start = PlayerGraph::build(&chain(vec![sharpen(0.5), hue(10.0)]), 1.0).unwrap();
        // unsharp's amount is not live ...
        assert!(plan(&start, vec![sharpen(1.0), hue(10.0)]).is_none());
        // ... but switching it off is (its old amount stays in the filter).
        let (off, commands) = plan(&start, vec![sharpen(0.0), hue(10.0)]).unwrap();
        assert_eq!(commands, ["unsharp@n0 enable 0"]);
        assert_eq!(off.slots[0].node, sharpen(0.5));
        // Back to the same amount: switched on; another amount: rebuilt.
        let (on, commands) = plan(&off, vec![sharpen(0.5), hue(10.0)]).unwrap();
        assert_eq!(commands, ["unsharp@n0 enable 1"]);
        assert_eq!(on, start);
        assert!(plan(&off, vec![sharpen(0.7), hue(10.0)]).is_none());
        // A node that acts and has no slot: rebuilt.
        assert!(plan(&start, vec![sharpen(0.5), hue(10.0), blur(2.0)]).is_none());
        // Another order: rebuilt.
        assert!(plan(&start, vec![hue(10.0), sharpen(0.5)]).is_none());
        // A slot that cannot pass frames through cannot be skipped.
        let quarter = || VideoNode::Transform {
            rotate: 90,
            flip_h: false,
            flip_v: false,
        };
        let turned = PlayerGraph::build(&chain(vec![quarter(), hue(10.0)]), 1.0).unwrap();
        assert!(plan(&turned, vec![hue(20.0)]).is_none());
        let (kept, commands) = plan(&turned, vec![quarter(), hue(20.0)]).unwrap();
        assert_eq!(commands, ["hue@n1 h 20"]);
        assert_eq!(kept.slots.len(), 2);
    }

    #[test]
    fn a_neutral_chain_builds_no_graph_and_neutral_anchors_cost_nothing() {
        assert!(
            PlayerGraph::build(&chain(vec![tone(0.0), hue(0.0)]), 0.5)
                .unwrap()
                .is_empty()
        );
        assert_eq!(PlayerGraph::default().render(), "null");
        // With an acting node, neutral ones are pass-through slots.
        let graph = PlayerGraph::build(&chain(vec![tone(0.0), hue(0.0), blur(3.0)]), 1.0).unwrap();
        assert_eq!(
            graph.render(),
            "eq@n0=brightness=0:contrast=1:saturation=1:gamma=1:enable=0,hue@n1=h=0:enable=0,\
             gblur@n2=sigma=3:sigmaV=3:steps=3"
        );
        assert!(graph.acts());
        // The first move of a slider then updates the anchor live.
        let (_, commands) = plan(&graph, vec![tone(0.1), hue(0.0), blur(3.0)]).unwrap();
        assert_eq!(commands, ["eq@n0 brightness 0.1", "eq@n0 enable 1"]);
    }

    #[test]
    fn the_processing_size_scales_spatial_options() {
        let nodes = vec![
            tone(0.1),
            blur(3.0),
            sharpen(1.0),
            VideoNode::Sharpen {
                amount: 1.0,
                size: SharpenSize::Small,
            },
            deband(0.02, 16.0),
            VideoNode::Deblock {
                strength: DeblockStrength::Weak,
            },
            denoise(4.0),
        ];
        let graph = PlayerGraph::build(&chain(nodes.clone()), 0.75).unwrap();
        assert_eq!(
            graph.render(),
            "scale@vs=w='2*trunc(iw*0.75/2)':h='2*trunc(ih*0.75/2)':flags=bilinear,\
             eq@n0=brightness=0.1:contrast=1:saturation=1:gamma=1,\
             gblur@n1=sigma=2.25:sigmaV=2.25:steps=3,\
             unsharp@n2=lx=5:ly=5:la=1,unsharp@n3=lx=3:ly=3:la=1,\
             deband@n4=1thr=0.02:2thr=0.02:3thr=0.02:4thr=0.02:r=12,\
             deblock@n5=filter=weak:block=6,\
             hqdn3d@n6=luma_spatial=4:chroma_spatial=4:luma_tmp=4:chroma_tmp=4"
        );
        let text = graph.at(0.5).render();
        assert!(text.contains("gblur@n1=sigma=1.5:sigmaV=1.5"), "{text}");
        assert!(text.contains("unsharp@n2=lx=3:ly=3"), "{text}");
        assert!(text.contains("r=8"), "{text}");
        assert!(text.contains("block=4"), "{text}");
        // Full size: no scaler, the plugins' own values.
        let full = graph.at(1.0).render();
        assert!(!full.contains("scale@vs"));
        assert_eq!(
            full,
            render_player(&Descriptors::Video(chain(nodes))).unwrap()
        );
        // A live sigma at a scaled size is scaled too.
        let half = PlayerGraph::build(&chain(vec![blur(2.0)]), 0.5).unwrap();
        let (_, commands) = plan(&half, vec![blur(4.0)]).unwrap();
        assert_eq!(commands, ["gblur@n0 sigma 2", "gblur@n0 sigmaV 2"]);
        assert_eq!(odd_matrix(7.0 * 2.0 / 3.0), 5);
        assert_eq!(odd_matrix(1.0), 3);
    }

    #[test]
    fn the_scaler_follows_the_deinterlacer_and_the_shape_follows_the_nodes() {
        let bwdif = VideoNode::Deinterlace {
            when: DeinterlaceWhen::All,
            output: DeinterlaceOutput::Frame,
        };
        let graph = PlayerGraph::build(&chain(vec![bwdif, blur(4.0)]), 0.5).unwrap();
        let text = graph.render();
        assert!(
            text.starts_with("bwdif@n0=mode=send_frame:deint=all,scale@vs="),
            "{text}"
        );
        assert!(
            text.ends_with("gblur@n1=sigma=2:sigmaV=2:steps=3"),
            "{text}"
        );
        let crop = VideoNode::Reframe {
            mode: ReframeMode::Crop,
            aspect: 1.0,
            x: 0.0,
            y: 0.0,
        };
        let turn = VideoNode::Transform {
            rotate: 90,
            flip_h: false,
            flip_v: false,
        };
        let pad = VideoNode::Reframe {
            mode: ReframeMode::Pad,
            aspect: 2.0,
            x: 0.0,
            y: 0.0,
        };
        assert_eq!(
            display_size([crop].iter(), (3840.0, 2160.0)),
            (2160.0, 2160.0)
        );
        assert_eq!(
            display_size([turn].iter(), (3840.0, 2160.0)),
            (2160.0, 3840.0)
        );
        assert_eq!(
            display_size([pad].iter(), (1920.0, 1080.0)),
            (2160.0, 1080.0)
        );
    }

    /// The player graphs FFmpeg must accept: pass-through slots, the
    /// scaler, scaled options; pass-through gives the input back.
    /// `cargo test --locked -- --ignored ffmpeg_runs_player`.
    #[test]
    #[ignore = "needs ffmpeg"]
    fn ffmpeg_runs_player_graphs() {
        let ffmpeg = std::env::var("VESTRA_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
        let run = |graph: &str| -> Vec<u8> {
            let output = std::process::Command::new(&ffmpeg)
                .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i"])
                .arg("testsrc2=s=96x64")
                .arg("-vf")
                .arg(format!("{graph},format=rgb24"))
                .args(["-frames:v", "1", "-f", "rawvideo", "-"])
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{graph}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            output.stdout
        };
        let all = chain(vec![
            tone(0.2),
            hue(30.0),
            blur(3.0),
            sharpen(1.0),
            denoise(4.0),
            VideoNode::Deblock {
                strength: DeblockStrength::Strong,
            },
            deband(0.02, 16.0),
        ]);
        let source = run("null");
        let full = PlayerGraph::build(&all, 1.0).unwrap();
        assert_ne!(run(&full.render()), source);
        // Every slot switched to pass-through: the input, byte for byte.
        let (passing, _) = full.plan(&[]).unwrap().unwrap();
        assert!(!passing.acts());
        assert_eq!(run(&passing.render()), source);
        // Half size: a 48x32 picture.
        let half = run(&full.at(0.5).render());
        assert_eq!(half.len(), 48 * 32 * 3);
    }

    fn small(amount: f64) -> VideoNode {
        VideoNode::Sharpen {
            amount,
            size: SharpenSize::Small,
        }
    }
    fn eq(brightness: f64, contrast: f64, saturation: f64, gamma: f64) -> VideoNode {
        VideoNode::Eq {
            brightness,
            contrast,
            saturation,
            gamma,
        }
    }
    /// The kinds the player runs and the nodes left for the graph, by name.
    fn split(resources: &[Resource<VideoNode>], gpu: bool) -> (Vec<&'static str>, Vec<String>) {
        let plan = player_plan(resources, gpu, ColourMatrix::Adjusted).unwrap();
        let run = plan.run.iter().map(|(kind, _)| kind.name()).collect();
        let graph = plan
            .graph
            .iter()
            .flat_map(|r| {
                r.nodes
                    .iter()
                    .map(move |n| format!("{}:{}", r.manifest_id, n.name()))
            })
            .collect();
        (run, graph)
    }

    #[test]
    fn node_values_map_to_mpv_render_options() {
        let options = |node: VideoNode| {
            let mut options = PictureOptions::NEUTRAL;
            options.take(&node);
            options
        };
        // Contrast 1.2 around mid-grey: mpv's contrast 20 from black, and
        // brightness -10 to keep mid-grey; saturation divided by contrast.
        let o = options(eq(0.1, 1.2, 1.5, 2.0));
        assert_eq!(o.contrast, 200);
        assert_eq!(o.brightness, 0);
        assert_eq!(o.saturation, 250);
        assert_eq!(o.gamma, 333);
        // The clamps: mpv's range is -100..100.
        let o = options(eq(1.0, 0.5, 2.0, 0.5));
        assert_eq!((o.brightness, o.contrast, o.saturation), (1000, -500, 1000));
        assert_eq!(o.gamma, -333);
        let o = options(eq(-1.0, 2.0, 0.0, 1.0));
        assert_eq!((o.brightness, o.saturation), (-1000, -1000));
        // Contrast 0: no chroma to scale back.
        assert_eq!(options(eq(0.0, 0.0, 1.0, 1.0)).saturation, 1000);
        assert_eq!(options(eq(0.0, 0.0, 0.0, 1.0)).saturation, -1000);
        // Hue: FFmpeg turns counter-clockwise, mpv clockwise, 100 = 180°.
        assert_eq!(options(hue(90.0)).hue, -500);
        assert_eq!(options(hue(-180.0)).hue, 1000);
        assert_eq!(options(small(1.0)).sharpen, 870);
        let o = options(deband(0.02, 16.0));
        assert!(o.deband);
        assert_eq!(
            (o.deband_iterations, o.deband_threshold, o.deband_range),
            (1, 328, 16)
        );
        assert_eq!(options(deband(0.5, 64.0)).deband_threshold, 4096);
        // Neutral nodes give mpv's defaults.
        assert_eq!(options(eq(0.0, 1.0, 1.0, 1.0)), PictureOptions::NEUTRAL);
        assert_eq!(options(hue(0.0)), PictureOptions::NEUTRAL);
        assert_eq!(options(small(0.0)), PictureOptions::NEUTRAL);
        // Quantised: values closer than the step are equal.
        assert_eq!(options(hue(10.0)), options(hue(10.0001)));
        // Changes, in write order; none against itself.
        let o = options(hue(9.0));
        assert_eq!(
            o.changes(&PictureOptions::NEUTRAL),
            [("hue", OptionValue::Float(-5.0))]
        );
        assert!(o.changes(&o).is_empty());
        assert_eq!(o.without(PictureKind::Hue), PictureOptions::NEUTRAL);
        let names: Vec<_> = options(deband(0.02, 8.0))
            .changes(&PictureOptions::NEUTRAL)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(names, ["deband", "deband-threshold", "deband-range"]);
    }

    #[test]
    fn the_player_runs_the_tail_of_picture_nodes_under_gpu_rendering() {
        // The video plugin's order: the picture nodes are the tail.
        let builtin = chain(vec![
            VideoNode::Reframe {
                mode: ReframeMode::Crop,
                aspect: 2.0,
                x: 0.0,
                y: 0.0,
            },
            deband(0.02, 16.0),
            tone(0.1),
            hue(30.0),
            small(1.0),
        ]);
        let (run, graph) = split(&builtin, true);
        assert_eq!(run, ["deband", "eq", "hue", "sharpen"]);
        assert_eq!(graph, ["a:reframe"]);
        // Software rendering: every node in the graph, byte for byte.
        let plan = player_plan(&builtin, false, ColourMatrix::Adjusted).unwrap();
        assert_eq!(plan.graph, builtin);
        assert_eq!(plan.options, PictureOptions::NEUTRAL);
        assert!(plan.run.is_empty());
        // Only the tail: an acting graph node after a picture node keeps it.
        let (run, graph) = split(&chain(vec![tone(0.1), blur(2.0), small(1.0)]), true);
        assert_eq!(run, ["sharpen"]);
        assert_eq!(graph, ["a:eq", "a:gblur"]);
        // Out of mpv's order: sharpen before eq stays in the graph.
        let (run, graph) = split(&chain(vec![small(1.0), tone(0.1)]), true);
        assert_eq!(run, ["eq"]);
        assert_eq!(graph, ["a:unsharp"]);
        // eq and hue either way round.
        let (run, _) = split(&chain(vec![hue(10.0), tone(0.1)]), true);
        assert_eq!(run, ["hue", "eq"]);
        // A second acting node of a kind ends the tail.
        let (run, graph) = split(&chain(vec![tone(0.1), tone(0.2)]), true);
        assert_eq!(run, ["eq"]);
        assert_eq!(graph, ["a:eq"]);
        // Large sharpen is not mpv's kernel.
        let (run, graph) = split(&chain(vec![tone(0.1), sharpen(1.0)]), true);
        assert!(run.is_empty());
        assert_eq!(graph, ["a:eq", "a:unsharp"]);
        // Neutral nodes are passed over; neutral picture nodes leave the
        // graph, others stay (they build nothing).
        let (run, graph) = split(&chain(vec![tone(0.1), blur(0.0), hue(0.0)]), true);
        assert_eq!(run, ["eq"]);
        assert_eq!(graph, ["a:gblur"]);
        let only_neutral = chain(vec![tone(0.0), small(0.0)]);
        let plan = player_plan(&only_neutral, true, ColourMatrix::Adjusted).unwrap();
        assert!(plan.graph.is_empty() && plan.run.is_empty());
        assert_eq!(plan.options, PictureOptions::NEUTRAL);
        // frameBlend goes after every chain and is passed over: it stays in
        // the graph, the tail before it is the player's.
        let (run, graph) = split(
            &chain(vec![tone(0.1), VideoNode::FrameBlend { fps: 60.0 }]),
            true,
        );
        assert_eq!(run, ["eq"]);
        assert_eq!(graph, ["a:framerate"]);
        // In another plugin's chain, before the picture nodes, alike.
        let resources = vec![
            resource("a", "r", vec![VideoNode::FrameBlend { fps: 60.0 }]),
            resource("b", "r", vec![blur(2.0), small(1.0)]),
        ];
        let (run, graph) = split(&resources, true);
        assert_eq!(run, ["sharpen"]);
        assert_eq!(graph, ["a:framerate", "b:gblur"]);
        // The player's deinterlacer is passed over (it is not in the graph).
        let auto = VideoNode::Deinterlace {
            when: DeinterlaceWhen::Auto,
            output: DeinterlaceOutput::Field,
        };
        let (run, graph) = split(&chain(vec![auto, tone(0.1)]), true);
        assert_eq!(run, ["eq"]);
        assert_eq!(graph, ["a:bwdif"]);
    }

    #[test]
    fn several_plugins_share_one_tail_in_chain_order() {
        // Chains in manifest order: b's blur follows a's eq.
        let resources = vec![
            resource("b", "r", vec![blur(2.0), small(1.0)]),
            resource("a", "r", vec![tone(0.1)]),
        ];
        let plan = player_plan(&resources, true, ColourMatrix::Adjusted).unwrap();
        assert_eq!(plan.run, [(PictureKind::Sharpen, "b".into())]);
        assert_eq!(plan.graph.len(), 2);
        assert_eq!(plan.stop.as_deref(), Some("gblur follows (b)"));
        // a's eq and hue, then b's sharpen: all the player's; a resource
        // left without nodes leaves the graph.
        let resources = vec![
            resource("b", "r", vec![small(1.0)]),
            resource("a", "r", vec![tone(0.1), hue(5.0)]),
        ];
        let plan = player_plan(&resources, true, ColourMatrix::Adjusted).unwrap();
        assert_eq!(
            plan.run,
            [
                (PictureKind::Eq, "a".into()),
                (PictureKind::Hue, "a".into()),
                (PictureKind::Sharpen, "b".into())
            ]
        );
        assert!(plan.graph.is_empty());
        assert_eq!(plan.stop, None);
        assert!(plan.graph_kinds().is_empty());
        // Two plugins' eq: the later one is the player's, the earlier
        // stays in the graph (it runs first, as before).
        let resources = vec![
            resource("a", "r", vec![tone(0.1)]),
            resource("b", "r", vec![tone(-0.1)]),
        ];
        let plan = player_plan(&resources, true, ColourMatrix::Adjusted).unwrap();
        assert_eq!(plan.run, [(PictureKind::Eq, "b".into())]);
        assert_eq!(plan.graph, vec![resource("a", "r", vec![tone(0.1)])]);
        assert_eq!(plan.graph_kinds(), [PictureKind::Eq]);
        // Invalid chains are refused as by the graph.
        assert!(player_plan(&[resource("a", "r", vec![])], true, ColourMatrix::Adjusted).is_err());
    }

    #[test]
    fn eq_and_hue_stay_in_the_graph_for_sources_mpv_does_not_colour_adjust() {
        // mpv maps BT.2100 and Dolby Vision to BT.2020-NCL first.
        for matrix in [
            "",
            "auto",
            "bt.601",
            "bt.709",
            "smpte-240m",
            "bt.2020-ncl",
            "bt.2100-pq",
            "bt.2100-hlg",
            "dolbyvision",
        ] {
            assert!(adjusts_colour(matrix), "{matrix}");
        }
        for matrix in ["rgb", "xyz", "ycgco", "bt.2020-cl"] {
            assert!(!adjusts_colour(matrix), "{matrix}");
        }
        let builtin = chain(vec![deband(0.02, 16.0), tone(0.1), hue(30.0), small(1.0)]);
        let plan = player_plan(&builtin, true, ColourMatrix::Fixed).unwrap();
        assert_eq!(plan.run, [(PictureKind::Sharpen, "a".into())]);
        assert_eq!(plan.options.brightness, 0);
        assert_eq!(plan.options.hue, 0);
        assert!(!plan.options.deband, "deband is before the hue node");
        assert_eq!(
            plan.stop.as_deref(),
            Some("hue on a source whose colours mpv does not adjust (a)")
        );
        let graph: Vec<_> = plan.graph[0].nodes.iter().map(|n| n.name()).collect();
        assert_eq!(graph, ["deband", "eq", "hue"]);
        // Deband and sharpen alone do not need the colour matrix.
        let plan = player_plan(
            &chain(vec![deband(0.02, 16.0), small(1.0)]),
            true,
            ColourMatrix::Fixed,
        )
        .unwrap();
        assert!(plan.graph.is_empty());
        // A neutral eq is passed over either way.
        let plan = player_plan(
            &chain(vec![tone(0.0), small(1.0)]),
            true,
            ColourMatrix::Fixed,
        )
        .unwrap();
        assert!(plan.graph.is_empty());
    }

    #[test]
    fn an_unknown_colour_matrix_holds_what_the_two_answers_disagree_on() {
        let builtin = chain(vec![
            VideoNode::Reframe {
                mode: ReframeMode::Crop,
                aspect: 2.0,
                x: 0.0,
                y: 0.0,
            },
            deband(0.02, 16.0),
            tone(0.1),
            hue(30.0),
            small(1.0),
        ]);
        let plan = player_plan(&builtin, true, ColourMatrix::Unknown).unwrap();
        // The player runs what it runs either way: sharpen.
        assert_eq!(plan.run, [(PictureKind::Sharpen, "a".into())]);
        assert_eq!(
            plan.options,
            PictureOptions {
                sharpen: 870,
                ..PictureOptions::NEUTRAL
            }
        );
        // The graph has what it has either way: reframe.
        let graph: Vec<_> = plan.graph[0].nodes.iter().map(|n| n.name()).collect();
        assert_eq!(graph, ["reframe"]);
        // deband, eq and hue wait.
        assert_eq!(
            plan.held,
            [
                (PictureKind::Deband, "a".into()),
                (PictureKind::Eq, "a".into()),
                (PictureKind::Hue, "a".into())
            ]
        );
        assert!(plan.graph_kinds().is_empty());
        // Either answer only adds: the adjusted run is the held nodes plus
        // this run; the fixed graph is this graph plus the held nodes.
        let adjusted = player_plan(&builtin, true, ColourMatrix::Adjusted).unwrap();
        assert_eq!(adjusted.graph, plan.graph);
        assert_eq!(adjusted.run[..3], plan.held[..]);
        let fixed = player_plan(&builtin, true, ColourMatrix::Fixed).unwrap();
        assert_eq!(fixed.run, plan.run);
        assert_eq!(fixed.options, plan.options);
        // Without colour nodes in the tail nothing is held.
        let plan = player_plan(
            &chain(vec![deband(0.02, 16.0), small(1.0)]),
            true,
            ColourMatrix::Unknown,
        )
        .unwrap();
        assert!(plan.held.is_empty() && plan.graph.is_empty());
        assert_eq!(plan.run.len(), 2);
        // Software rendering: nothing held, everything in the graph.
        let plan = player_plan(&builtin, false, ColourMatrix::Unknown).unwrap();
        assert!(plan.held.is_empty());
        assert_eq!(plan.graph, builtin);
        assert_eq!(ColourMatrix::of("rgb"), ColourMatrix::Fixed);
        assert_eq!(ColourMatrix::of("bt.709"), ColourMatrix::Adjusted);
    }
}
