//! One persistent libmpv core. Rendering and all control calls stay off the UI thread.
use crate::host::{Event, Reply, RpcError};
use crate::playback::renderer::GpuBackend as _;
use anyhow::Result;
use rsmpv::{
    Mpv,
    render::{RenderContext, SwPixelFormat},
};
use serde_json::{Value, json};
#[cfg(feature = "producer-audio")]
use std::sync::Mutex;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

pub use crate::playback::render_target::Frame;
use crate::playback::render_target::{FrameSlot, Redraw, Shared};
use slint::SharedPixelBuffer;
#[cfg(feature = "producer-audio")]
/// The cleared canvas a stopped producer leaves behind.
const CLEAR: (u32, u32) = (960, 540);
pub struct Command {
    pub reply: Reply,
    pub method: String,
    pub params: Value,
}
/// How often the control worker looks while something it serves ends
/// without an mpv event or a command (`Sources::polling`,
/// `Geometry::polling`, `CoreActions::pending`): the poll it always ran
/// before 0.5.15, with `thread::sleep` (a condvar timeout is rounded up to
/// the system timer tick on Windows, about 15.6 ms).
const POLL: Duration = Duration::from_millis(2);
/// Commands the control worker takes per turn (continuous controls must not
/// starve the rest); after a full turn it looks again after `POLL`.
const COMMANDS_PER_TURN: usize = 32;

/// Wakes the control worker: a command, mpv's wake-up callback (new
/// events), the stop, the render thread leaving GPU rendering. A wake-up
/// before the wait is kept, so none is lost.
#[derive(Default)]
pub struct Wake {
    woken: std::sync::Mutex<bool>,
    ready: std::sync::Condvar,
}
impl Wake {
    pub fn notify(&self) {
        *self
            .woken
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
        self.ready.notify_one();
    }
    /// Block until woken or `timeout`; `true` when woken (the wake-up is
    /// taken).
    pub fn wait(&self, timeout: Duration) -> bool {
        let woken = self
            .woken
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (mut woken, _) = self
            .ready
            .wait_timeout_while(woken, timeout, |woken| !*woken)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::take(&mut *woken)
    }
}

/// The control worker's command queue: a command sent also wakes it.
pub struct Commands {
    sender: mpsc::Sender<Command>,
    wake: Arc<Wake>,
}
impl Commands {
    pub fn send(&self, command: Command) -> std::result::Result<(), mpsc::SendError<Command>> {
        self.sender.send(command)?;
        self.wake.notify();
        Ok(())
    }
}

pub struct Backend {
    pub commands: Commands,
    /// The newest frame for the video area (C-SIZE / render cadence).
    pub frame: Arc<FrameSlot>,
    /// What size the renderer draws at (UI: area; display layer: zoom).
    pub target: Arc<Shared>,
    #[cfg(feature = "producer-audio")]
    pub input: Arc<Mutex<Option<crate::playback::producer_input::Routing>>>,
    /// GPU or software rendering (SDK site, Concepts: render options).
    pub render: Arc<crate::playback::renderer::Render>,
    /// `{ mpv, ffmpeg }`: the linked libmpv's `mpv-version` / `ffmpeg-version`.
    pub versions: Value,
    stop: mpsc::Sender<()>,
    wake: Arc<Wake>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Backend {
    /// Tests: a backend with no playback worker (no mpv): its commands
    /// wait in the returned receiver (the core's unit tests, plan step
    /// S2f(3)).
    #[cfg(test)]
    pub fn detached() -> (Self, mpsc::Receiver<Command>) {
        let (sender, receiver) = mpsc::channel::<Command>();
        let wake = Arc::new(Wake::default());
        let (stop, _) = mpsc::channel();
        let decision = crate::playback::render_mode::decide(
            &Default::default(),
            crate::playback::render_mode::Preference::Software,
        );
        let backend = Self {
            commands: Commands {
                sender,
                wake: wake.clone(),
            },
            frame: FrameSlot::new(),
            target: Arc::new(Shared::default()),
            #[cfg(feature = "producer-audio")]
            input: Arc::new(Mutex::new(None)),
            render: crate::playback::renderer::Render::new(&decision),
            versions: json!({}),
            stop,
            wake,
            worker: None,
        };
        (backend, receiver)
    }
    /// `render`: the start-up decision (`render_mode::decide`); GPU mode tries
    /// GPU rendering first.
    pub fn start(
        events: mpsc::Sender<Event>,
        silent: bool,
        render: &crate::playback::render_mode::Decision,
    ) -> Result<Self> {
        let (commands, receiver) = mpsc::channel::<Command>();
        let wake = Arc::new(Wake::default());
        let commands = Commands {
            sender: commands,
            wake: wake.clone(),
        };
        let worker_wake = wake.clone();
        let (stop, stopping) = mpsc::channel();
        let frame = FrameSlot::new();
        let out_frame = frame.clone();
        let target = Arc::new(Shared::default());
        let render_target = target.clone();
        let view_target = target.clone();
        #[cfg(feature = "producer-audio")]
        let input = Arc::new(Mutex::new(None));
        #[cfg(feature = "producer-audio")]
        let out_input = input.clone();
        let render = crate::playback::renderer::Render::new(render);
        let out_render = render.clone();
        let (ready, initialized) = mpsc::sync_channel(1);
        let worker = thread::spawn(move || {
            let run = || -> Result<()> {
                let fonts = crate::font_carrier::FontDirectory::bundled()?;
                let default_subtitle = crate::playback::subtitle_style::default_for(
                    fonts.asset().metadata().font_id.into(),
                );
                let mut builder = Mpv::builder()?
                    .set_property("vo", "libmpv")?
                    // Software rendering's mode; the GPU renderer replaces it.
                    .set_property("hwdec", software_hwdec().as_str())?
                    .set_property(
                        "hwdec-software-fallback",
                        crate::playback::processing::HWDEC_SOFTWARE_FALLBACK,
                    )?
                    .set_property("keep-open", true)?
                    .set_property("sub-auto", "no")?
                    .set_property("vf", crate::playback::source_geometry::INITIAL_FILTERS)?
                    .set_property("sub-fonts-dir", fonts.path().to_string_lossy().as_ref())?
                    .set_property("sub-font-provider", "none")?
                    .set_property("embeddedfonts", false)?;
                for (property, value) in crate::playback::subtitle_style::mpv_properties(
                    &default_subtitle,
                    fonts.asset().metadata().family,
                )? {
                    builder = builder.set_property(property, value.as_str())?;
                }
                if silent {
                    builder = builder.set_property("ao", "null")?;
                }
                no_builtin_scripts(&builder)?;
                keep_audio_device_running(&builder)?;
                let mpv = Arc::new(builder.build()?);
                // Before any render context exists (mpv reads it when its
                // renderer starts); a failure costs only the cache.
                if let Some(directory) = shader_cache_dir()
                    && let Err(error) = mpv
                        .set_property("gpu-shader-cache-dir", directory.to_string_lossy().as_ref())
                {
                    diag!(
                        "playback: no shader cache in {}: {error}",
                        directory.display()
                    );
                }
                // New events wake the worker (it drains them with
                // `poll_event`); the callback only signals.
                let event_wake = worker_wake.clone();
                mpv.set_wakeup_callback(move || event_wake.notify());
                mpv.request_log_messages("v")?;
                crate::playback::processing::observe_hwdec(&mpv)?;
                // A pause from anywhere (a plugin's `source.submit`, a key,
                // keep-open at the end) wakes the worker and goes out at
                // once (`StatePush::paused`), not on the next 100 ms push.
                mpv.observe_property(PAUSE_OBSERVATION, "pause", rsmpv::Format::Flag)?;
                let version = |name: &str| mpv.get_property::<String>(name).ok();
                let versions =
                    json!({"mpv":version("mpv-version"),"ffmpeg":version("ffmpeg-version")});
                let sequence = Arc::new(AtomicU64::new(0));
                let render_stop = Arc::new(AtomicBool::new(false));
                let publish_gate = Arc::new(AtomicBool::new(true));
                let renderer_publish = publish_gate.clone();
                let render_core = mpv.clone();
                let render_sequence = sequence.clone();
                let renderer_stop = render_stop.clone();
                let render_events = events.clone();
                let (render_ready, render_initialized) = mpsc::sync_channel(1);
                let render_frame = out_frame.clone();
                let render_mode = out_render.clone();
                // Everything the software renderer waits for wakes it: mpv's
                // update callback, a new target (UI: area; display layer:
                // zoom), the stop. One slot: wake-ups coalesce, none is lost.
                let (render_wake, render_woke) = mpsc::sync_channel::<()>(1);
                let target_wake = render_wake.clone();
                render_target.set_waker(Box::new(move || {
                    let _ = target_wake.try_send(());
                }));
                let stop_wake = render_wake.clone();
                // Nothing loaded (closed or never opened): the software
                // renderer drops its frame buffers (`BufferRing::release`).
                let ring_idle = Arc::new(AtomicBool::new(true));
                let renderer_idle = ring_idle.clone();
                let idle_wake = render_wake.clone();
                let switched = worker_wake.clone();
                let renderer = thread::spawn(move || {
                    let run = || -> Result<()> {
                        let mut ready = Some(&render_ready);
                        if render_mode.wanted() {
                            let area = render_target.get().1.area;
                            let gpu = GpuRun {
                                mpv: &render_core,
                                render: &render_mode,
                                publish: &renderer_publish,
                                stop: &renderer_stop,
                            };
                            if gpu.run(area, &mut ready) {
                                return Ok(());
                            }
                            // The control worker sets software rendering's
                            // `hwdec` when it sees the switch: now, not at
                            // its next state push.
                            switched.notify();
                        }
                        let mut render = RenderContext::new_software(render_core.clone())?;
                        let wake = render_wake;
                        // Callback only signals. It never calls into libmpv.
                        render.set_update_callback(move || {
                            let _ = wake.try_send(());
                        });
                        if let Some(ready) = ready.take() {
                            let _ = ready.send(Ok(()));
                        }
                        let mut redraw = Redraw::default();
                        let mut buffers = crate::playback::render_target::BufferRing::default();
                        let mut source: Option<(u32, u32)> = None;
                        let mut source_read: Option<Instant> = None;
                        let mut last_size = None;
                        let mut owed = false;
                        let stages = &render_frame.stages;
                        while !renderer_stop.load(Ordering::Relaxed) {
                            let idle = renderer_idle.load(Ordering::Acquire);
                            if idle {
                                buffers.release();
                            }
                            let mut update = render.update();
                            if update {
                                stages.update();
                            }
                            let (revision, request) = render_target.get();
                            // Nothing loaded: nothing to draw (the video area
                            // shows the backdrop; `backdrop_source` cleared the
                            // picture), so a resize allocates no frame. An
                            // update mpv signalled meanwhile (a load's first
                            // frame racing the worker's next turn) is drawn as
                            // soon as something is loaded.
                            if idle {
                                owed |= update;
                                update = false;
                            } else if std::mem::take(&mut owed) {
                                update = true;
                            }
                            if !idle && redraw.due(update, revision) {
                                // The source display size changes only with a
                                // new load or filter; read it a few times a second.
                                if source_read
                                    .is_none_or(|at| at.elapsed() >= Duration::from_millis(200))
                                {
                                    source = source_size(&render_core);
                                    source_read = Some(Instant::now());
                                }
                                let (width, height) = crate::playback::render_target::forced()
                                    .unwrap_or_else(|| {
                                        crate::playback::render_target::target(
                                            request.area,
                                            source,
                                            request.zoom,
                                        )
                                    });
                                // Reused buffers: a new one per frame costs more
                                // than mpv's render at 4K (`BufferRing`).
                                let mut buffer = buffers.take(width, height);
                                // The frame's display time: mpv waits for it
                                // inside the render call (render.h,
                                // `MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME`,
                                // on by default), so the call takes about one
                                // frame interval; the work is what remains.
                                let target = render
                                    .next_frame_info()
                                    .ok()
                                    .map(|info| info.target_time)
                                    .filter(|time| *time > 0);
                                let began_us = render_core.get_time_us();
                                let began = Instant::now();
                                let held = buffer.as_bytes().as_ptr();
                                let pixels = buffer.make_mut_bytes();
                                let copied = pixels.as_ptr() != held;
                                render.render_software(
                                    width as i32,
                                    height as i32,
                                    SwPixelFormat::Rgb24,
                                    width as usize * 3,
                                    pixels,
                                )?;
                                let took = began.elapsed();
                                buffers.keep(&buffer);
                                let resized = last_size
                                    .replace((width, height))
                                    .is_some_and(|last| last != (width, height));
                                let waited = target
                                    .filter(|time| *time > began_us)
                                    .map_or(Duration::ZERO, |time| {
                                        Duration::from_micros((time - began_us) as u64)
                                    });
                                stages.call(
                                    update,
                                    resized,
                                    copied,
                                    took,
                                    took.saturating_sub(waited),
                                );
                                // Consume safe normalized frames offscreen while source
                                // orientation is prepared; never publish an unrotated preview.
                                if renderer_publish.load(Ordering::Acquire) {
                                    let sequence =
                                        render_sequence.fetch_add(1, Ordering::Relaxed) + 1;
                                    render_frame.put(Frame { buffer, sequence });
                                }
                            }
                            // No timeout: nothing here is due at a time of its
                            // own (mpv waits for a frame's display time inside
                            // the render call). Before 0.5.15 this polled
                            // every 5 ms (about 200 wake-ups a second).
                            if render_woke.recv().is_err() {
                                break;
                            }
                        }
                        Ok(())
                    };
                    if let Err(error) = run() {
                        let message = error.to_string();
                        let _ = render_ready.send(Err(message.clone()));
                        let _ = render_events.send(Event::Broadcast(
                            "host.error".into(),
                            json!({"message":message}),
                        ));
                    }
                });
                render_initialized.recv()?.map_err(anyhow::Error::msg)?;
                let _ = ready.send(Ok(versions));
                let mut sources = crate::playback::source_backend::Sources::default();
                sources.register_lease_streams(&mpv);
                // Pushed as `resolvers.fileTypes` when a file resolver comes or goes.
                let mut file_types = Vec::<String>::new();
                let mut geometry =
                    crate::playback::source_geometry::Geometry::new(publish_gate.clone());
                let mut geometry_error = false;
                #[cfg(feature = "producer-audio")]
                let mut producer_was_active = false;
                let mut processing = crate::playback::processing::Processing::default();
                // `VESTRA_FRAME_LOG`: mpv's dropped and late frames for the line.
                let frame_log = std::env::var("VESTRA_FRAME_LOG").as_deref() == Ok("1");
                let mut view = crate::playback::video_view::View::default();
                let mut render_options = crate::playback::video_render::Options::default();
                let mut shaders = crate::playback::video_shaders::Channel::default();
                let mut render_was_gpu = out_render.gpu().is_some();
                // Who runs the picture nodes (`Processing::set_renderer`):
                // the player under GPU rendering, drawing or still
                // starting. Told before the first turn and after a switch.
                let picture_gpu_now = |active: bool| {
                    active
                        || matches!(
                            out_render.now().1,
                            crate::playback::render_mode::Reason::Pending
                        )
                };
                let mut picture_gpu = picture_gpu_now(render_was_gpu);
                processing.set_renderer(&mpv, picture_gpu);
                let mut cover_art = CoverArt::default();
                let mut subtitles = crate::playback::subtitle_backend::Subtitles::new(fonts);
                let mut jobs = crate::playback::media_jobs::Jobs::default();
                jobs.sources = Arc::new(std::sync::Mutex::new(
                    crate::playback::media_sources::Store::open_default(),
                ));
                // What a crashed export of parts left behind; the folders
                // of exports other players of this cache still run stay.
                if let Some(root) = crate::playback::media_join::scratch_root() {
                    crate::playback::media_join::clean_scratch(&root);
                }
                let mut push = StatePush::new();
                let mut gpu_warm = crate::playback::gpu_warm::GpuWarm::for_player();
                let mut actions = CoreActions::default();
                let mut upscaling = crate::playback::upscaling::Upscaling::default();
                let upscaling_wake = worker_wake.clone();
                upscaling.wake_with(move || upscaling_wake.notify());
                // No upscaler in the chain while a new source's geometry is
                // prepared: its scaled output never matched (`upscaling.rs`).
                upscaling.follow_gate(publish_gate.clone());
                // Motion smoothing (`motion.rs`): AMD's frame-rate converter.
                let mut motion = crate::playback::motion::Motion::default();
                // Out of the chain while a new source opens (`motion.rs`).
                motion.follow_gate(publish_gate.clone());
                // The mpv pass-through (`mpv_passthrough.rs`): the filter
                // labels and observers of plugins. Empty, and not looked
                // at below, until a plugin with `mpv` uses it.
                let mut passthrough = crate::playback::mpv_passthrough::Passthrough::default();
                // The position model of trigger conditions
                // (`position_model.rs`): idle, and not looked at below,
                // until the UI thread hands it boundaries.
                let mut position = Position::default();
                // The primary subtitle track the UI thread last had.
                let mut subtitle_sent: Option<Option<String>> = None;
                // The second batch of events read here (`media_facts.rs`),
                // and the source the last `source.state` push was of.
                let mut media_facts = crate::playback::media_facts::MediaFacts::default();
                let mut pushed_generation: Option<u64> = None;
                loop {
                    if stopping.try_recv().is_ok() {
                        break;
                    }
                    for (owner, event, data) in sources.resolver_events() {
                        let _ = events.send(Event::PluginMessage(owner, event, data));
                    }
                    jobs.poll();
                    // The run's first AI upscaling request waits for the
                    // system's check: once it answered, a request it will
                    // accept has the converter leave (copy-back released)
                    // before the answer, as below for a later request.
                    upscaling.take_check();
                    motion.hand_over(
                        &upscaling,
                        &mpv,
                        &out_render,
                        &mut MotionEffects {
                            mpv: &mpv,
                            processing: &mut processing,
                            options: &mut render_options,
                            render: &out_render,
                        },
                    );
                    upscaling.poll(&mpv, &out_render, &events, || processing.copy_back_owners());
                    motion.note_upscaling(upscaling.asked());
                    motion.note_doubling(processing.doubles_frames());
                    motion.poll(
                        &mpv,
                        &out_render,
                        &events,
                        &mut MotionEffects {
                            mpv: &mpv,
                            processing: &mut processing,
                            options: &mut render_options,
                            render: &out_render,
                        },
                        sources.generation(),
                    );
                    // The plugin shader guard re-checks a list after the video's
                    // size changes (`//!WHEN` hooks compile at their first use).
                    if out_render.gpu().is_some() {
                        let side = |name: &str| mpv.get_property::<i64>(name).unwrap_or(0);
                        out_render.set_video_size((side("video-params/w"), side("video-params/h")));
                    }
                    processing.note_source(sources.generation(), sources.phase());
                    subtitles.note_source(sources.generation(), sources.phase());
                    // Bound work per iteration so continuous controls cannot starve video.
                    let mut taken = 0;
                    for command in receiver.try_iter().take(COMMANDS_PER_TURN) {
                        taken += 1;
                        #[cfg(feature = "producer-audio")]
                        if command.method == "host.physicalInput" {
                            if let Err(error) = sources.host_input(&command.params)
                                && !matches!(error.code.as_str(), "unavailable" | "stale" | "busy")
                            {
                                let _ = events.send(Event::Broadcast(
                                    "host.error".into(),
                                    json!({"code":error.code,"message":error.message}),
                                ));
                            }
                            continue;
                        }
                        // Video upscaling (`upscaling.rs`): its requests; a
                        // stopped plugin's filter goes, then on below. The
                        // chains that switched decoding to copy-back are
                        // named in a `decoding` reason, as they are now.
                        if command.method.starts_with("video.upscaling.") {
                            upscaling.note_copy_back(processing.copy_back_owners());
                        }
                        // Motion smoothing (`motion.rs`): its requests; a
                        // stopped plugin's filter goes, then on below.
                        // AI upscaling turned on: the converter leaves first
                        // (copy-back released), so upscaling's answer does
                        // not name it.
                        if command.method == "video.upscaling.set"
                            && command.params["enabled"] == true
                            && upscaling.would_accept(&mpv, &out_render)
                        {
                            motion.yield_to_upscaling(
                                &mpv,
                                &out_render,
                                &mut MotionEffects {
                                    mpv: &mpv,
                                    processing: &mut processing,
                                    options: &mut render_options,
                                    render: &out_render,
                                },
                            );
                        }
                        if command.method.starts_with("video.motion.")
                            || command.method == "owner.disabled"
                        {
                            motion.note_upscaling(upscaling.asked());
                            motion.note_doubling(processing.doubles_frames());
                            if motion.command(
                                &mpv,
                                &out_render,
                                &command,
                                &events,
                                &mut MotionEffects {
                                    mpv: &mpv,
                                    processing: &mut processing,
                                    options: &mut render_options,
                                    render: &out_render,
                                },
                            ) {
                                continue;
                            }
                        }
                        if upscaling.command(&mpv, &out_render, &command, &events) {
                            continue;
                        }
                        // Lazy activation (host/supervisor/): what a plugin
                        // holds here, its resolvers kept while it is parked,
                        // moved when it wakes, pruned at its ready.
                        match command.method.as_str() {
                            // The boundaries trigger conditions wait for
                            // (`host/triggers.rs`).
                            "position.watch" => {
                                position.watch(&mpv, &command.params);
                                continue;
                            }
                            "owner.resources" => {
                                let owner = command.reply.owner;
                                let mut live = sources.holds(owner);
                                if jobs.holds(owner) {
                                    live.push("a snapshot or a job");
                                }
                                if processing.holds(owner) {
                                    live.push("a processing chain");
                                }
                                if subtitles.holds(owner) {
                                    live.push("a subtitle track or style");
                                }
                                if view.owner() == Some(owner) {
                                    live.push("the video view");
                                }
                                if render_options.owner() == Some(owner) {
                                    live.push("the video render options");
                                }
                                if shaders.holds(owner) {
                                    live.push("video shaders");
                                }
                                if upscaling.holds(owner) {
                                    live.push("video upscaling");
                                }
                                if motion.holds(owner) {
                                    live.push("motion smoothing");
                                }
                                // A labelled mpv filter or an observer
                                // (`mpv_passthrough.rs`): last, the lists of
                                // the plugins without one are as before.
                                // A label whose filter left its chain is let go
                                // first (mpv is asked only while one is held).
                                if passthrough.labelled() {
                                    passthrough.refresh(&mpv);
                                }
                                let passes = passthrough.holds(owner);
                                if passes {
                                    live.push(crate::playback::mpv_passthrough::HELD);
                                }
                                // Of `live`, what the plugin's next activation
                                // takes up again from its settings (the rest
                                // is work in flight: a resolution, a job, a
                                // stream, a request waiting).
                                let mut held = Vec::new();
                                if processing.holds(owner) {
                                    held.push("a processing chain");
                                }
                                if subtitles.holds_style(owner) {
                                    held.push("a subtitle style");
                                }
                                if view.owner() == Some(owner) {
                                    held.push("the video view");
                                }
                                if render_options.owner() == Some(owner) {
                                    held.push("the video render options");
                                }
                                if shaders.holds(owner) {
                                    held.push("video shaders");
                                }
                                if upscaling.owns(owner) {
                                    held.push("video upscaling");
                                }
                                if motion.holds(owner) {
                                    held.push("motion smoothing");
                                }
                                if passes {
                                    held.push(crate::playback::mpv_passthrough::HELD);
                                }
                                let answer = json!({"live":live,"held":held,
                                    "resolvers":sources.resolvers_of(owner)});
                                let _ = events.send(Event::OwnerResources(owner, answer));
                                continue;
                            }
                            "owner.rekey" => {
                                if let Some(to) = command.params["to"].as_u64() {
                                    sources.rekey(command.reply.owner, to);
                                }
                                continue;
                            }
                            "owner.prune" => {
                                sources.prune(command.reply.owner);
                                continue;
                            }
                            // A resolution request the host could not
                            // deliver to its resolver.
                            "owner.refuseResolution" => {
                                if let Some(id) = command.params["requestId"].as_u64() {
                                    let message = command.params["message"]
                                        .as_str()
                                        .unwrap_or("resolver unavailable")
                                        .to_owned();
                                    sources.refuse_resolution(id, message);
                                }
                                continue;
                            }
                            "owner.replay" => {
                                if let Err(error) =
                                    sources.replay_resolver(command.reply.owner, &command.params)
                                {
                                    diag!(
                                        "lazy: replayed resolver of {}: {}",
                                        command.reply.owner,
                                        error.message
                                    );
                                }
                                continue;
                            }
                            _ => (),
                        }
                        if matches!(command.method.as_str(), "owner.disabled" | "owner.parked") {
                            // Its labelled mpv filters leave the chains and
                            // its observers go (`mpv_passthrough.rs`; its
                            // property writes stay). Nothing for a plugin
                            // that holds neither.
                            passthrough.stopped(&mpv, command.reply.owner);
                            jobs.disable(command.reply.owner);
                            if command.method == "owner.parked" {
                                sources.park(command.reply.owner);
                            } else {
                                sources.disable(command.reply.owner);
                            }
                            if let Err(error) = subtitles.disable(&mpv, command.reply.owner) {
                                let _ = events.send(Event::Broadcast(
                                    "host.error".into(),
                                    json!({"code":error.code,"message":error.message}),
                                ));
                            }
                            if let Err(error) = processing.disable(&mpv, command.reply.owner) {
                                let _ = events.send(Event::Broadcast(
                                    "host.error".into(),
                                    json!({"code":error.code,"message":error.message}),
                                ));
                            }
                            // Its chains are gone (decoding may be zero-copy
                            // again): the upscaling state without them.
                            upscaling.stopped(
                                &mpv,
                                &out_render,
                                &events,
                                processing.copy_back_owners(),
                            );
                            match view.release(
                                command.reply.owner,
                                crate::playback::video_view::mpv_writer(&mpv),
                            ) {
                                Ok(true) => view_target.set_zoom(1.),
                                Ok(false) => (),
                                Err(error) => {
                                    let _ = events.send(Event::Broadcast(
                                        "host.error".into(),
                                        json!({"code":error.code,"message":error.message}),
                                    ));
                                }
                            }
                            if let Err(error) = render_options.release(
                                command.reply.owner,
                                &mut crate::playback::video_render::Mpv(&mpv),
                            ) {
                                let _ = events.send(Event::Broadcast(
                                    "host.error".into(),
                                    json!({"code":error.code,"message":error.message}),
                                ));
                            }
                            if let Err(error) = shaders.disable(
                                command.reply.owner,
                                &mut render_options,
                                &mut crate::playback::video_render::Mpv(&mpv),
                            ) {
                                let _ = events.send(Event::Broadcast(
                                    "host.error".into(),
                                    json!({"code":error.code,"message":error.message}),
                                ));
                            }
                            pace(&out_render, &render_options);
                            let _ = events.send(Event::BackendCleaned(command.reply.owner));
                            continue;
                        }
                        if command.method == "owner.registered" {
                            if let Some(id) = command.params["manifestId"].as_str() {
                                let name = command.params["manifestName"].as_str();
                                processing.register(
                                    command.reply.owner,
                                    id.into(),
                                    name.map(Into::into),
                                );
                                subtitles.register(command.reply.owner, id.into());
                                jobs.register(command.reply.owner);
                            }
                            continue;
                        }
                        // The mpv pass-through (`mpv_passthrough.rs`): an
                        // observer's first value follows its answer.
                        if command.method.starts_with("mpv.") {
                            let owner = command.reply.owner;
                            let (result, first) = passthrough.request(
                                &mpv,
                                owner,
                                &command.method,
                                &command.params,
                                Instant::now(),
                            );
                            let _ = events.send(Event::Reply(command.reply, result));
                            if let Some(data) = first {
                                let _ = events.send(Event::PluginMessage(
                                    owner,
                                    crate::playback::mpv_passthrough::EVENT.into(),
                                    data,
                                ));
                            }
                            continue;
                        }
                        // A snapshot's check (`jobs.check { snapshotId }`)
                        // is served here; a parts check goes on below.
                        if command.method == "jobs.check"
                            && snapshot_check(&jobs, &events, &command.reply, &command.params)
                        {
                            continue;
                        }
                        // Source references and the parts check: answered
                        // from short threads (`media_sources.rs`).
                        if (command.method.starts_with("media.sources.")
                            && command.method != "media.sources.open")
                            || matches!(
                                command.method.as_str(),
                                "jobs.check" | "owner.sourceLocated" | "owner.sourcesRevoked"
                            )
                        {
                            crate::playback::media_sources::request(
                                &jobs.sources,
                                &events,
                                command.reply,
                                &command.method,
                                &command.params,
                                || crate::playback::media_sources::Current {
                                    stamp: sources.snapshot(&mpv)["stamp"].clone(),
                                    path: sources.local_file(),
                                },
                            );
                            continue;
                        }
                        if command.method.starts_with("snapshot.")
                            || command.method.starts_with("jobs.")
                        {
                            let result = jobs.dispatch(
                                crate::playback::media_jobs::CaptureContext {
                                    sources: &mut sources,
                                    mpv: &mpv,
                                    geometry: &geometry,
                                    processing: &processing,
                                    subtitles: &subtitles,
                                },
                                command.reply.owner,
                                &command.method,
                                &command.params,
                            );
                            let _ = events.send(Event::Reply(command.reply, result));
                            continue;
                        }
                        if command.method.starts_with("subtitles.") {
                            let _ = sources.snapshot(&mpv);
                            subtitles.note_source(sources.generation(), sources.phase());
                            let result = subtitles.dispatch(
                                &mpv,
                                command.reply.owner,
                                &command.method,
                                &command.params,
                            );
                            let _ = events.send(Event::Reply(command.reply, result));
                            continue;
                        }
                        if command.method == "processing.state" {
                            let _ = sources.snapshot(&mpv);
                            processing.note_source(sources.generation(), sources.phase());
                            subtitles.note_source(sources.generation(), sources.phase());
                            let _ =
                                events.send(Event::Reply(command.reply, Ok(processing.state())));
                            continue;
                        }
                        if command.method == "processing.operation" {
                            let result = processing.operation(command.reply.owner, &command.params);
                            let _ = events.send(Event::Reply(command.reply, result));
                            continue;
                        }
                        if command.method == "processing.replace" {
                            let snapshot = sources.snapshot(&mpv);
                            let source = match (
                                snapshot["phase"] == "ready",
                                snapshot["kind"] == "producer",
                            ) {
                                (false, _) => crate::playback::processing::Source::NotReady,
                                (true, true) => crate::playback::processing::Source::Generated,
                                (true, false) => crate::playback::processing::Source::Decoded,
                            };
                            processing.note_source(sources.generation(), sources.phase());
                            subtitles.note_source(sources.generation(), sources.phase());
                            let result = processing.replace(
                                &mpv,
                                command.reply.owner,
                                sources.generation(),
                                source,
                                &command.params,
                            );
                            let _ = events.send(Event::Reply(command.reply, result));
                            continue;
                        }
                        if command.method == "host.coverArt" {
                            let off = command.params["off"].as_bool().unwrap_or(false);
                            if let Err(error) = cover_art.set(off, &mut |name, value| {
                                mpv.set_property(name, value).map_err(|e| e.to_string())
                            }) {
                                let _ = events.send(Event::Broadcast(
                                    "host.error".into(),
                                    json!({"code":"cover-art","message":error}),
                                ));
                            }
                            continue;
                        }
                        if command.method.starts_with("video.view.") {
                            let owner = command.reply.owner;
                            let writer = crate::playback::video_view::mpv_writer(&mpv);
                            let result = if command.method == "video.view.set" {
                                let ready = sources.snapshot(&mpv)["phase"] == "ready";
                                view.set(owner, &command.params["values"], ready, writer)
                            } else {
                                view.release(owner, writer).map(|_| Value::Null)
                            };
                            // The view's zoom also widens the render target (C-SIZE).
                            view_target.set_zoom(view.settings().zoom);
                            let _ = events.send(Event::Reply(command.reply, result));
                            continue;
                        }
                        if command.method.starts_with("video.render.") {
                            let owner = command.reply.owner;
                            let mut player = crate::playback::video_render::Mpv(&mpv);
                            let result = if command.method != "video.render.set" {
                                render_options
                                    .release(owner, &mut player)
                                    .map(|_| Value::Null)
                            } else if out_render.gpu().is_none() {
                                Err(RpcError::new(
                                    "unsupported",
                                    "render options need GPU rendering; the player renders in software",
                                ))
                            } else {
                                let ready = sources.snapshot(&mpv)["phase"] == "ready";
                                let refresh = out_render.refresh();
                                let values = &command.params["values"];
                                render_options.set(owner, values, ready, refresh, &mut player)
                            };
                            pace(&out_render, &render_options);
                            guard_processed(&out_render, &command.params);
                            let _ = events.send(Event::Reply(command.reply, result));
                            continue;
                        }
                        // The shader channel (`video_shaders.rs`); the
                        // capability layer checked the files.
                        if command.method == "video.shaders.set" {
                            let ready = sources.snapshot(&mpv)["phase"] == "ready";
                            let result = shaders.set(
                                command.reply.owner,
                                &command.params,
                                ready,
                                out_render.gpu().is_some(),
                                &mut render_options,
                                &mut crate::playback::video_render::Mpv(&mpv),
                            );
                            guard_processed(&out_render, &command.params);
                            let _ = events.send(Event::Reply(command.reply, result));
                            continue;
                        }
                        // A restarted player continues its first file where
                        // the replaced one was (`host/rendering.rs`): the
                        // next open of that file loads with `start=` and its
                        // pause state (`source_backend::resume_claim`).
                        if command.method == "host.resume" {
                            sources.resume_next_open(
                                crate::playback::source_backend::ResumePoint {
                                    source: command.params["source"]
                                        .as_str()
                                        .unwrap_or_default()
                                        .into(),
                                    seconds: command.params["seconds"].as_f64().unwrap_or(0.),
                                    paused: command.params["paused"].as_bool() == Some(true),
                                },
                            );
                            continue;
                        }
                        if command.method == "playback.stats" {
                            let frames = sequence.load(Ordering::Relaxed)
                                + out_render.gpu().map_or(0, |gpu| gpu.frames());
                            let stats = stats(
                                &mpv,
                                sources.generation(),
                                frames,
                                &out_render,
                                motion.input_fps(),
                            );
                            let _ = events.send(Event::Reply(command.reply, Ok(stats)));
                            continue;
                        }
                        let mut context = SourceContext {
                            mpv: &mpv,
                            sources: &mut sources,
                            geometry: &mut geometry,
                            geometry_error: &mut geometry_error,
                            publish_gate: &publish_gate,
                        };
                        if command.method == "host.action" {
                            let action = command.params["action"].as_str().unwrap_or("").to_owned();
                            // A core frame step moves the position while
                            // paused: the position model anchors again.
                            if action.starts_with("frame-") {
                                position.model.jumped();
                            }
                            crate::input_trace::mark(&format!(
                                "playback worker: {action} received"
                            ));
                            let received = crate::host::stall::clock_us();
                            let done = Completion::Action(command.reply, action.clone());
                            let result = actions.run(&mut context, &command.params, done);
                            crate::host::stall::action_done(
                                &action,
                                command.params["queuedUs"].as_u64(),
                                received,
                            );
                            push.soon();
                            processing.note_source(sources.generation(), sources.phase());
                            subtitles.note_source(sources.generation(), sources.phase());
                            if let Some((done, result)) = result {
                                done.send(&events, result);
                            }
                            continue;
                        }
                        if command.method == "player.step" {
                            // A frame step moves the position while paused.
                            position.model.jumped();
                            let done = Completion::Step(command.reply);
                            let result = actions.step(&mut context, &command.params, done);
                            processing.note_source(sources.generation(), sources.phase());
                            subtitles.note_source(sources.generation(), sources.phase());
                            if let Some((done, result)) = result {
                                done.send(&events, result);
                            }
                            continue;
                        }
                        // A remembered file opened as any open, under the
                        // plugin's own operation id; `start` through the
                        // resume point of that exact path (`resume_claim`).
                        if command.method == "media.sources.open" {
                            let result = open_reference(
                                &mut context,
                                &mut actions,
                                &jobs.sources,
                                command.reply.owner,
                                &command.params,
                            );
                            processing.note_source(sources.generation(), sources.phase());
                            subtitles.note_source(sources.generation(), sources.phase());
                            let _ = events.send(Event::Reply(command.reply, result));
                            continue;
                        }
                        actions.source_request(&command.method, &command.params);
                        let result =
                            context.call(command.reply.owner, &command.method, &command.params);
                        // A pause control (also a provider source's, which
                        // mpv does not observe) goes out at once.
                        if pause_control(&command.method, &command.params) {
                            push.soon();
                            // "Play" during a paused preview step is applied
                            // when the step is over (`Processing::pause_request`).
                            if result.is_ok()
                                && let Some(paused) =
                                    command.params["intent"]["control"]["paused"].as_bool()
                            {
                                processing.pause_request(paused);
                            }
                        }
                        processing.note_source(sources.generation(), sources.phase());
                        subtitles.note_source(sources.generation(), sources.phase());
                        let _ = events.send(Event::Reply(command.reply, result));
                    }
                    sources.follow_device(&mpv);
                    if let Some(data) = sources.take_devices_changed() {
                        let _ = events.send(Event::Broadcast(
                            crate::fact_events::AUDIO_DEVICES_CHANGED.into(),
                            data,
                        ));
                    }
                    sources.late_cover_art(&mpv);
                    for (done, result) in actions.poll(&mpv, sources.generation()) {
                        done.send(&events, result);
                    }
                    while let Some(event) = mpv.poll_event() {
                        if let rsmpv::Event::LogMessage(message) = &event {
                            motion.log(&message.prefix, &message.level, &message.text);
                            if crate::playback::video_render::compile_line(
                                &message.prefix,
                                &message.level,
                                &message.text,
                            ) {
                                let pushes =
                                    shaders.compile_failure(&mut render_options, &message.text);
                                if !pushes.is_empty() {
                                    diag!("libmpv: {}", message.text.trim_end());
                                }
                                for (owner, event, status) in pushes {
                                    let _ = events.send(Event::PluginMessage(
                                        owner,
                                        event.into(),
                                        status,
                                    ));
                                }
                            }
                            if message.prefix == "sub/ass"
                                && (message.text.contains("fontselect")
                                    || message.text.contains("Loading font"))
                            {
                                diag!("libmpv {}: {}", message.prefix, message.text.trim_end());
                            }
                            continue;
                        }
                        processing.hwdec_event(&mpv, &event);
                        if matches!(event, rsmpv::Event::VideoReconfig) {
                            processing.video_reconfig(&mpv);
                        }
                        media_facts.event(&event);
                        if let rsmpv::Event::PropertyChange { userdata, .. } = &event
                            && *userdata == crate::playback::processing::HWDEC_OBSERVATION
                        {
                            continue;
                        }
                        // The position model's anchoring events: a seek
                        // begins (and an A-B loop's or a file loop's wrap),
                        // ends; the rate, buffering (`position_model.rs`).
                        if position.watching() {
                            match &event {
                                rsmpv::Event::Seek => position.model.jumped(),
                                rsmpv::Event::PlaybackRestart => position.due = true,
                                _ => {}
                            }
                        }
                        if let rsmpv::Event::PropertyChange { userdata, .. } = &event
                            && matches!(*userdata, SPEED_OBSERVATION | CACHE_OBSERVATION)
                        {
                            position.due = true;
                            continue;
                        }
                        if let rsmpv::Event::PropertyChange { userdata, data, .. } = &event
                            && *userdata == PAUSE_OBSERVATION
                        {
                            position.due = true;
                            // A paused preview step unpauses mpv for two
                            // frames (`Processing::stepping`): not the user's.
                            if let rsmpv::PropertyData::Flag(paused) = data
                                && !processing.stepping()
                            {
                                push.paused(*paused);
                                // The pause timer starts or ends at once (the
                                // resume's rearm came before the unpause).
                                let state =
                                    audio_state(sources.phase(), sources.end_reason(), *paused);
                                hold_audio(&mpv, sources.audio_hold(), state);
                                // Stop only: keep-open's pause at the end comes while
                                // the phase still reads Ready, so a pause starts the
                                // GPU warm from the state push (`push.paused` makes it
                                // due at once), which sees the end.
                                if state != crate::playback::audio_hold::Source::Paused {
                                    warm_gpu(&mpv, &out_render, &mut gpu_warm, state);
                                }
                            }
                            continue;
                        }
                        // A property a plugin observes (`mpv_passthrough.rs`):
                        // pushed below. Asked only while one is observed;
                        // the worker's own two observations ended above.
                        if passthrough.watching()
                            && let rsmpv::Event::PropertyChange { userdata, data, .. } = &event
                            && passthrough.changed(*userdata, data)
                        {
                            continue;
                        }
                        let accepted = sources.event(&event);
                        processing.note_source(sources.generation(), sources.phase());
                        subtitles.note_source(sources.generation(), sources.phase());
                        if accepted
                            && matches!(event, rsmpv::Event::FileLoaded)
                            && let Some((entry, ticket)) = sources.ready_load()
                            && let Err(error) = processing.replay_ready(&mpv, entry, ticket)
                        {
                            let _=events.send(Event::Broadcast("host.error".into(),json!({"code":error.code,"message":error.message,"generation":ticket.stamp.generation,"cycle":ticket.cycle})));
                        }
                        if accepted
                            && matches!(event, rsmpv::Event::FileLoaded)
                            && let Some((entry, ticket)) = sources.ready_load()
                            && let Err(error) =
                                subtitles.ready(&mpv, entry, ticket, sources.leased(entry))
                        {
                            subtitles.failed(error.message.clone());
                            let _ = events.send(Event::Broadcast(
                                "host.error".into(),
                                json!({"code":error.code,"message":error.message}),
                            ));
                        }
                        let _ = events.send(Event::Broadcast(
                            "playback.backend".into(),
                            json!({"currentSession":sources.generation(),"event":format!("{event:?}")}),
                        ));
                    }
                    let idle = sources.phase() == crate::playback::session::Phase::Empty;
                    // Woken either way: to drop the buffers, or to draw an owed update.
                    if ring_idle.swap(idle, Ordering::AcqRel) != idle {
                        let _ = idle_wake.try_send(());
                    }
                    if !geometry_error && let Err(error) = geometry.tick(&mpv, &sources) {
                        geometry_error = true;
                        let _ = events.send(Event::Broadcast("host.error".into(),json!({"code":"source-geometry","message":error.message,"generation":sources.generation()})));
                    }
                    // A fallback to software rendering (a window could not
                    // show GPU frames) ends the render options' effect.
                    let render_is_gpu = out_render.gpu().is_some();
                    if render_was_gpu && !render_is_gpu {
                        // Set here, on the worker that also owns the
                        // processing chain's copy-back switch, so the two
                        // never undo each other.
                        processing.renderer_changed();
                        let hwdec = software_hwdec();
                        if let Err(error) = mpv.set_property("hwdec", hwdec.as_str()) {
                            diag!("render: hwdec={hwdec} refused: {error}");
                        }
                    }
                    if render_was_gpu
                        && !render_is_gpu
                        && let Some(owner) = render_options.owner()
                    {
                        let status = crate::playback::video_render::status_failed(
                            "unsupported",
                            "the player switched to software rendering",
                        );
                        let _ = events.send(Event::PluginMessage(
                            owner,
                            "video.render.status".into(),
                            status,
                        ));
                    }
                    if render_was_gpu && !render_is_gpu {
                        let (pushes, written) = shaders.software_fallback(
                            &mut render_options,
                            &mut crate::playback::video_render::Mpv(&mpv),
                        );
                        for (owner, status) in pushes {
                            let _ = events.send(Event::PluginMessage(
                                owner,
                                "video.shaders.status".into(),
                                status,
                            ));
                        }
                        if let Err(error) = written {
                            diag!("video shaders: {}", error.message);
                        }
                    }
                    render_was_gpu = render_is_gpu;
                    // A switch: after the software `hwdec` above.
                    let gpu = picture_gpu_now(render_is_gpu);
                    if picture_gpu != gpu {
                        picture_gpu = gpu;
                        processing.set_renderer(&mpv, gpu);
                    }
                    #[cfg(feature = "producer-audio")]
                    {
                        // Before its frames: the GPU picture must not cover them.
                        out_render.set_producer(sources.provider_active());
                        if let Some(error) = sources.producer_failure() {
                            let _=events.send(Event::Broadcast("host.error".into(),json!({"code":"producer-failed","message":error,"generation":sources.generation()})));
                        }
                        *out_input
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner) =
                            sources.input_routing();
                        sources.producer_output(
                            mpv.get_property::<f64>("volume").unwrap_or(100.),
                            mpv.get_property::<bool>("mute").unwrap_or(false),
                        );
                        if let Some(frame) = sources.producer_frame() {
                            let sequence = sequence.fetch_add(1, Ordering::Relaxed) + 1;
                            // Generated streams keep their own size.
                            out_frame.put(Frame {
                                buffer: SharedPixelBuffer::clone_from_slice(
                                    &frame.pixels,
                                    frame.width,
                                    frame.height,
                                ),
                                sequence,
                            });
                        }
                        // A stopped producer must not leave its last frame on the canvas.
                        let producer_active = sources.provider_active();
                        if producer_was_active && !producer_active {
                            let sequence = sequence.fetch_add(1, Ordering::Relaxed) + 1;
                            out_frame.put(Frame {
                                buffer: SharedPixelBuffer::new(CLEAR.0, CLEAR.1),
                                sequence,
                            });
                        }
                        producer_was_active = producer_active;
                    }
                    // The processing chain's live changes: paused preview,
                    // settling, pass-through teardown, processing size.
                    {
                        let settings = view.settings();
                        let facts = crate::playback::processing_live::ViewFacts {
                            area: view_target.get().1.area,
                            zoom: settings.zoom,
                            fit: settings.fit,
                            aspect: settings.aspect,
                        };
                        let before = processing.step_started();
                        processing.tick(&mpv, Instant::now(), Some(facts));
                        // A paused preview step unpauses mpv for two frames:
                        // an end it reaches was reached while paused. Marked
                        // once, when it starts: Play pressed during the step
                        // clears the mark (any `source.submit`) for good.
                        if preview_step_started(before, processing.step_started()) {
                            sources.frame_stepped();
                        }
                    }
                    let now_types = sources.file_types();
                    if now_types != file_types {
                        file_types = now_types;
                        let _ = events.send(Event::Broadcast(
                            "resolvers.fileTypes".into(),
                            json!({"fileTypes":file_types}),
                        ));
                    }
                    // A phase change from the commands and events above goes
                    // out in this iteration; otherwise every 100 ms.
                    // Not while a paused preview step has mpv unpaused.
                    if !processing.stepping()
                        && push.due(sources.generation(), sources.phase(), Instant::now())
                    {
                        view_target.set_layout(picture_layout(&mpv));
                        if frame_log {
                            out_frame.stages.mpv_counts(
                                mpv.get_property::<i64>("frame-drop-count").ok(),
                                mpv.get_property::<i64>("vo-delayed-frame-count").ok(),
                            );
                        }
                        let source_snapshot = sources.snapshot(&mpv);
                        // A watched hwdec switch's window also ends without an event.
                        if processing.hwdec_watching() {
                            processing.hwdec_check(&mpv);
                        }
                        processing.note_source(sources.generation(), sources.phase());
                        subtitles.note_source(sources.generation(), sources.phase());
                        // Natural EOF is found by the snapshot itself and is in it.
                        push.seen(sources.generation(), sources.phase());
                        push.published_paused(source_snapshot["paused"].as_bool());
                        // The pause timer and the end (`audio_hold`, `gpu_warm`).
                        let paused = source_snapshot["paused"].as_bool() == Some(true);
                        let state = audio_state(sources.phase(), sources.end_reason(), paused);
                        hold_audio(&mpv, sources.audio_hold(), state);
                        warm_gpu(&mpv, &out_render, &mut gpu_warm, state);
                        // An audio engine that stopped (`audio_stall`): the
                        // fallback to no sound shows one OSD line.
                        if sources.watch_audio(&mpv, state) {
                            let _ = events.send(Event::AudioSilenced);
                        }
                        let _ =
                            events.send(Event::Broadcast("source.state".into(), source_snapshot));
                        pushed_generation = Some(sources.generation());
                        // `subtitles.changed` (second batch), after the
                        // state it belongs to.
                        if let Some(data) = media_facts
                            .subtitles(subtitles.change_key(&mpv), || subtitles.state(&mpv))
                        {
                            let _ = events.send(Event::Broadcast(
                                crate::fact_events::SUBTITLES_CHANGED.into(),
                                data,
                            ));
                        }
                        // The primary subtitle track, when it changed (the
                        // `subtitleTrack` condition; not in source.state).
                        let track = subtitles.primary_track();
                        if subtitle_sent.as_ref() != Some(&track) {
                            subtitle_sent = Some(track.clone());
                            let _ = events.send(Event::SubtitleTrack(track));
                        }
                        // The 100 ms read refreshes the position model's
                        // anchor while it watches.
                        if position.watching() {
                            position.due = true;
                        }
                    }
                    // A reconfiguration (second batch of events): read once
                    // the source it belongs to was pushed, so its
                    // `source.opening` goes first, and once mpv loaded it,
                    // so the parameters are its own (`media_facts.rs`).
                    let loaded = matches!(
                        sources.phase(),
                        crate::playback::session::Phase::Ready
                            | crate::playback::session::Phase::Ended
                    );
                    if media_facts.readable(pushed_generation, sources.generation(), loaded) {
                        for (name, data) in media_facts.reconfigured(&mpv, sources.generation()) {
                            let _ = events.send(Event::Broadcast(name.into(), data));
                        }
                    }
                    // The position model: a read after an anchoring
                    // event, a push or at its deadline; a report to the
                    // UI thread (`position_model.rs`).
                    if position.watching() {
                        position.tick(&mpv, &sources, &events);
                    }
                    // What plugins observe of mpv (`mpv_passthrough.rs`):
                    // each property's newest value, at most every 100 ms,
                    // to its observers only. The clock is read only while
                    // a value waits.
                    if passthrough.waiting() {
                        for (owner, data) in passthrough.due(Instant::now()) {
                            let _ = events.send(Event::PluginMessage(
                                owner,
                                crate::playback::mpv_passthrough::EVENT.into(),
                                data,
                            ));
                        }
                    }
                    // While something ends without an event (`polling`), look
                    // again after `POLL`, as before 0.5.15, with a sleep: on
                    // Windows a condvar's timeout (`Wake::wait`) is rounded up
                    // to the system timer tick (measured about 15.6 ms for
                    // 2 ms), while `thread::sleep` uses a high-resolution
                    // timer (about 2.4 ms), and a generated stream's frames
                    // are taken here. Otherwise (0.5.15) wait for a command,
                    // mpv's events, the stop or the render thread's switch,
                    // at most until the next state push or audio device check
                    // (before: a 2 ms sleep every turn, about 500 wake-ups a
                    // second). A wake-up left from a polling turn costs only
                    // one extra turn.
                    let polling = taken == COMMANDS_PER_TURN
                        || actions.pending()
                        || (!geometry_error && geometry.polling())
                        || sources.polling();
                    if polling {
                        thread::sleep(POLL);
                    } else {
                        let now = Instant::now();
                        // Upscaling follows the video area on a timer while it
                        // is on (a resize does not wake this thread).
                        let mut timeout = push.next(now).min(sources.device_check_in(now));
                        if let Some(due) = upscaling.due_in(now) {
                            timeout = timeout.min(due);
                        }
                        if let Some(due) = motion.due_in(now) {
                            timeout = timeout.min(due);
                        }
                        if let Some(due) = processing.due_in(&mpv, now) {
                            timeout = timeout.min(due);
                        }
                        // An observed value waiting for its interval.
                        if let Some(due) = passthrough.due_in(now) {
                            timeout = timeout.min(due);
                        }
                        // The nearest position boundary a trigger waits for.
                        if let Some(due) = position.due_in() {
                            timeout = timeout.min(due);
                        }
                        worker_wake.wait(timeout);
                    }
                }
                drop(jobs);
                render_stop.store(true, Ordering::Relaxed);
                let _ = stop_wake.try_send(());
                let _ = renderer.join();
                // Native fd:// streams must die before Sources releases their Files.
                drop(mpv);
                Ok(())
            };
            if let Err(error) = run() {
                let message = error.to_string();
                let _ = ready.send(Err(message.clone()));
                let _ = events.send(Event::Broadcast(
                    "host.error".into(),
                    json!({"message":message}),
                ));
            }
        });
        let versions = initialized
            .recv()
            .map_err(|_| anyhow::anyhow!("backend initialization channel closed"))?
            .map_err(anyhow::Error::msg)?;
        Ok(Self {
            commands,
            frame,
            target,
            versions,
            render,
            #[cfg(feature = "producer-audio")]
            input,
            stop,
            wake,
            worker: Some(worker),
        })
    }
}
/// The GPU part of the render thread: the renderer owns mpv's render
/// context until the backend stops (so a rebuilt window never interrupts
/// playback) or a window asks for software rendering.
struct GpuRun<'a> {
    mpv: &'a Arc<Mpv>,
    render: &'a crate::playback::renderer::Render,
    publish: &'a Arc<AtomicBool>,
    stop: &'a AtomicBool,
}
type Ready<'a> = Option<&'a mpsc::SyncSender<std::result::Result<(), String>>>;
impl GpuRun<'_> {
    /// `true` when the backend stopped; `false`: render in software now.
    fn run(&self, area: crate::playback::render_target::Size, ready: &mut Ready) -> bool {
        let renderer =
            match crate::platform::gpu_start(self.mpv.clone(), area, self.publish.clone()) {
                Ok(renderer) => renderer,
                Err(error) => {
                    self.render
                        .start_failed(crate::playback::render_mode::Reason::InitFailed(format!(
                            "GPU rendering unavailable: {error}"
                        )));
                    return false;
                }
            };
        // The renderer's own diagnostics (Windows: its device, failures).
        crate::platform::gpu_started(&renderer.handle());
        let hwdec = crate::playback::renderer::hwdec(std::env::var("VESTRA_HWDEC").ok(), false);
        if let Err(error) = self.mpv.set_property("hwdec", hwdec.as_str()) {
            diag!("render: hwdec={hwdec} refused: {error}");
        }
        self.render.install(renderer.handle());
        if let Some(ready) = ready.take() {
            let _ = ready.send(Ok(()));
        }
        while !self.stop.load(Ordering::Relaxed) && !self.render.fallback_requested() {
            // The renderer stopped on its own (Windows: its device was
            // removed): software rendering, as for a window's fallback.
            if let Some(reason) = crate::platform::gpu_failed(&renderer.handle()) {
                // mpv's device was removed (no restart: software from here
                // on): a plugin shader list not drawn yet takes the blame,
                // and the record stays for the next start, as before a
                // device-loss restart.
                if crate::playback::renderer::GpuBackend::device_removed(&renderer.handle()) {
                    crate::host::persist_shader_guard();
                }
                self.render
                    .fall_back(crate::playback::render_mode::Reason::WindowFallback(reason));
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        if self.stop.load(Ordering::Relaxed) {
            return true;
        }
        self.render.deactivate();
        // Stops the GPU renderer (macOS, Windows); a no-op type elsewhere.
        #[allow(clippy::drop_non_drop)]
        drop(renderer);
        // The control worker sets software rendering's `hwdec` when it sees
        // the switch (see `software_hwdec`).
        false
    }
}
/// Where mpv keeps compiled shaders (`gpu-shader-cache-dir`), as the mpv
/// player does in its cache directory: `shader-cache` in the application
/// cache directory (`platform::app_cache_dir`: `%LOCALAPPDATA%\Vestra` on
/// Windows, `~/Library/Caches/Vestra` on macOS, `$XDG_CACHE_HOME/vestra`
/// elsewhere), `VESTRA_SHADER_CACHE` to override (empty: none). libmpv
/// has no config directory, so without it every start compiles again: the
/// shader upscaling plugin's ArtCNN networks took Direct3D 11's compiler
/// 50 s (C4F16) to several minutes (C4F32) inside the first render call
/// every time; with the cache the next start renders its first frame at
/// once (gpu-probe, RTX 4070, 2026-11-01). Created here; `None` when it
/// cannot be.
fn shader_cache_dir() -> Option<std::path::PathBuf> {
    // Unit tests leave the user's application data alone.
    if cfg!(test) && std::env::var_os("VESTRA_SHADER_CACHE").is_none() {
        return None;
    }
    let directory = match std::env::var_os("VESTRA_SHADER_CACHE") {
        Some(value) if value.is_empty() => return None,
        Some(value) => std::path::PathBuf::from(value),
        None => crate::platform::app_cache_dir()?.join("shader-cache"),
    };
    if let Err(error) = std::fs::create_dir_all(&directory) {
        diag!(
            "playback: no shader cache in {}: {error}",
            directory.display()
        );
        return None;
    }
    Some(directory)
}
/// A plugin shader request was processed, its list written to mpv or not
/// (the same merged list, refused for the limit or software rendering):
/// the shader guard stops waiting for it (`guardSeq`, set by the capability
/// layer, `host/diagnostics.rs`).
fn guard_processed(render: &crate::playback::renderer::Render, params: &Value) {
    if let Some(seq) = params["guardSeq"].as_u64() {
        render.shaders_processed(seq);
    }
}
/// `hwdec` while the software renderer draws (`renderer::hwdec`).
fn software_hwdec() -> String {
    crate::playback::renderer::hwdec(std::env::var("VESTRA_HWDEC").ok(), true)
}
/// Interpolation (`video.render()`, motion smoothing's Match Display)
/// paces the GPU renderer to the display.
fn pace(
    render: &crate::playback::renderer::Render,
    options: &crate::playback::video_render::Options,
) {
    if let Some(gpu) = render.gpu() {
        gpu.set_display_fps(options.interpolating().then(|| render.refresh()));
    }
}
/// What motion smoothing changes besides mpv's chain (`motion::Effects`):
/// copy-back decoding through the processing chain's switch, Match
/// Display through the render options (the only writer of mpv's
/// interpolation options) and the GPU renderer's pacing.
struct MotionEffects<'a> {
    mpv: &'a rsmpv::Mpv,
    processing: &'a mut crate::playback::processing::Processing,
    options: &'a mut crate::playback::video_render::Options,
    render: &'a crate::playback::renderer::Render,
}
impl crate::playback::motion::Effects for MotionEffects<'_> {
    fn frames_in_memory(&mut self, held: bool) {
        self.processing.hold_frames_in_memory(self.mpv, held);
    }
    fn resample(&mut self, refresh: Option<f64>) {
        let mut player = crate::playback::video_render::Mpv(self.mpv);
        let on = refresh.is_some();
        let refresh = refresh.unwrap_or_else(|| self.render.refresh());
        if let Err(error) = self.options.set_resample(on, refresh, &mut player) {
            diag!("motion: Match Display: {}", error.message);
        }
        pace(self.render, self.options);
    }
}
impl Drop for Backend {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        self.wake.notify();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
/// R-U3: while a backdrop is mounted, mpv does not pick cover art (embedded
/// pictures or a cover.jpg next to the file) as a video track, so audio files
/// leave the video area to the backdrop. The defaults come back when it goes.
/// mpv picks tracks at load, so a change shows from the next file opened.
#[derive(Default)]
struct CoverArt {
    off: bool,
}
impl CoverArt {
    const DEFAULTS: [(&'static str, &'static str); 2] = [
        ("audio-display", "embedded-first"),
        ("cover-art-auto", "exact"),
    ];
    fn set(
        &mut self,
        off: bool,
        write: &mut dyn FnMut(&str, &str) -> Result<(), String>,
    ) -> Result<(), String> {
        if off == self.off {
            return Ok(());
        }
        for (name, default) in Self::DEFAULTS {
            write(name, if off { "no" } else { default })?;
        }
        self.off = off;
        Ok(())
    }
}
/// The last rendered frame and the picture in it: the frame less the
/// margins mpv left around the video (`osd-dimensions`; both renderers use
/// `vo=libmpv`, so it describes their last frame). Every display setting
/// (aspect override, rotation, zoom, panscan) is already in it.
fn picture_layout(mpv: &Mpv) -> Option<crate::playback::render_target::Layout> {
    let read = |name: &str| {
        mpv.get_property::<f64>(&format!("osd-dimensions/{name}"))
            .ok()
            .filter(|v| v.is_finite())
    };
    let margin = |name: &str| read(name).unwrap_or(0.);
    let layout = crate::playback::render_target::Layout {
        frame: (read("w")?, read("h")?),
        margins: [margin("ml"), margin("mt"), margin("mr"), margin("mb")],
    };
    let (width, height) = layout.picture();
    (width >= 1. && height >= 1.).then_some(layout)
}
/// The source's display size after the filter chain (`video-out-params/dw`, `dh`).
fn source_size(mpv: &Mpv) -> Option<(u32, u32)> {
    let read = |name: &str| {
        mpv.get_property::<i64>(name)
            .ok()
            .and_then(|v| u32::try_from(v).ok())
            .filter(|v| *v > 0)
    };
    Some((read("video-out-params/dw")?, read("video-out-params/dh")?))
}
/// `stats().video.decoding` from mpv `hwdec-current`: `"no"` is software
/// decoding, any other method hardware; `None` before a decoder runs.
fn decoding(hwdec: Option<&str>) -> Option<&'static str> {
    hwdec.map(|method| {
        if method == "no" {
            "software"
        } else {
            "hardware"
        }
    })
}
/// `playback.stats` (C10): what the playback information overlay shows.
fn stats(
    mpv: &Mpv,
    session: u64,
    frames: u64,
    render: &crate::playback::renderer::Render,
    motion_input: Option<f64>,
) -> Value {
    let text = |name: &str| {
        mpv.get_property::<String>(name)
            .ok()
            .filter(|s| !s.is_empty())
    };
    let int = |name: &str| mpv.get_property::<i64>(name).ok();
    let float = |name: &str| {
        mpv.get_property::<f64>(name)
            .ok()
            .filter(|v| v.is_finite() && *v > 0.)
    };
    // Signed or zero values (A/V sync, cache) are passed through as read.
    let signed = |name: &str| mpv.get_property::<f64>(name).ok().filter(|v| v.is_finite());
    let video = text("video-codec").map(|codec| {
        json!({"codec":codec,"width":int("video-params/w"),"height":int("video-params/h"),
            "fps":crate::playback::motion::stats_fps(mpv, motion_input),
            "decoder":text("current-tracks/video/decoder"),
            "pixelFormat":text("video-params/pixelformat"),
            "colorspace":text("video-params/colormatrix"),
            "displayWidth":int("video-out-params/dw"),"displayHeight":int("video-out-params/dh"),
            "displayFps":float("estimated-display-fps"),
            "bitrate":float("video-bitrate"),
            "hwdec":text("hwdec-current"),"decoding":decoding(text("hwdec-current").as_deref()),
            "transfer":text("video-params/gamma")})
    });
    let audio = text("audio-codec-name").map(|codec| {
        json!({"codec":codec,"sampleRate":int("audio-params/samplerate"),
            "channels":int("audio-params/channel-count"),
            "decoder":text("current-tracks/audio/decoder"),
            "format":text("audio-params/format"),
            "channelLayout":text("audio-params/hr-channels"),
            "bitrate":float("audio-bitrate")})
    });
    json!({"backend":render.backend_name(),"session":session,"framesShown":frames,
        "presentedFps":render.presentation.presented_fps(),
        "framesDropped":int("frame-drop-count"),"video":video,"audio":audio,
        "avSyncMs":signed("avsync").map(|seconds| seconds * 1000.),
        "cacheSeconds":signed("demuxer-cache-duration")})
}

/// `jobs.check`: its params read (`media_sources::CheckParams`), parts or a
/// `snapshotId`, one of them (`end` only with a `snapshotId`). A snapshot's
/// check is answered here (its held file, probed on a short thread), as is
/// a refused request; `false`: a parts check, for `media_sources::request`.
fn snapshot_check(
    jobs: &crate::playback::media_jobs::Jobs,
    events: &mpsc::Sender<Event>,
    reply: &Reply,
    params: &Value,
) -> bool {
    use crate::playback::media_sources::{CheckParams, check_snapshot, read_params};
    let refuse = |error: RpcError| {
        let _ = events.send(Event::Reply(reply.clone(), Err(error)));
        true
    };
    let check = match read_params::<CheckParams>(params) {
        Ok(check) if check.snapshot_id.is_none() != check.parts.is_none() => check,
        Ok(_) => {
            return refuse(RpcError::invalid(
                "jobs.check takes parts or a snapshotId, one of them",
            ));
        }
        Err(error) => return refuse(error),
    };
    let Some(snapshot_id) = check.snapshot_id else {
        // Parts carry their own ends; `end` is the snapshot form's.
        if check.end.is_some() {
            return refuse(RpcError::invalid(
                "end belongs to a snapshotId check; parts carry their own end",
            ));
        }
        return false;
    };
    let input = match jobs
        .snapshot_check(reply.owner, snapshot_id, check.end)
        .and_then(|input| check.encoding().map(|encoding| (input, encoding)))
    {
        Ok(input) => input,
        Err(error) => return refuse(error),
    };
    // The plugin's share of the request threads, as its parts checks.
    let store = params["store"]
        .as_str()
        .map_or_else(|| format!("owner:{}", reply.owner), str::to_owned);
    check_snapshot(events, reply.clone(), store, input.0, input.1);
    true
}

/// `media.sources.open`: the remembered file opened as any open
/// (`source.submit` under the plugin's own operation id, so its
/// `source.operation` follows it), at `start` through the resume point of
/// that exact path (`source_backend::resume_claim`); a refused open drops
/// the point again.
fn open_reference(
    context: &mut SourceContext<'_>,
    actions: &mut CoreActions,
    store: &crate::playback::media_sources::Shared,
    owner: u64,
    params: &Value,
) -> Result<Value, RpcError> {
    let (path, start, submit) = crate::playback::media_sources::open_request(store, params)?;
    if let Some(seconds) = start {
        context
            .sources
            .resume_next_open(crate::playback::source_backend::ResumePoint {
                source: path,
                seconds,
                paused: false,
            });
    }
    actions.source_request("source.submit", &submit);
    let result = context.call(owner, "source.submit", &submit);
    if result.is_err() && start.is_some() {
        context.sources.clear_resume();
    }
    result
}

/// What a source request touches on the control worker.
struct SourceContext<'a> {
    mpv: &'a Mpv,
    sources: &'a mut crate::playback::source_backend::Sources,
    geometry: &'a mut crate::playback::source_geometry::Geometry,
    geometry_error: &'a mut bool,
    publish_gate: &'a AtomicBool,
}
impl SourceContext<'_> {
    /// One source/playback request; a new load closes the publish gate until
    /// its orientation is prepared.
    fn call(&mut self, owner: u64, method: &str, params: &Value) -> Result<Value, RpcError> {
        let starts_source = method == "source.submit"
            && matches!(
                params["intent"]["kind"].as_str(),
                Some("open" | "openProvider" | "restart")
            );
        let previous_publish =
            starts_source.then(|| self.publish_gate.swap(false, Ordering::AcqRel));
        let result = match self.sources.dispatch(self.mpv, owner, method, params) {
            Ok(Some(value)) => Ok(value),
            Ok(None) => execute(self.mpv, method, params),
            Err(error) => Err(error),
        };
        if let Some(previous) = previous_publish {
            #[cfg(feature = "producer-audio")]
            let is_provider = self.sources.provider_active();
            #[cfg(not(feature = "producer-audio"))]
            let is_provider = false;
            if result.is_ok() && is_provider {
                self.publish_gate.store(false, Ordering::Release);
            } else if result.is_ok()
                && self.sources.phase() == crate::playback::session::Phase::Loading
            {
                self.geometry.begin();
                *self.geometry_error = false;
            } else {
                self.publish_gate.store(previous, Ordering::Release);
            }
        }
        result
    }
}

/// The core's own playback actions (`core_actions.rs`) and `player.step`,
/// executed here in order with every other source request.
#[derive(Default)]
struct CoreActions {
    /// The host's own operation ids in the source operation book.
    operation: u64,
    /// The newest relative-seek target: (source generation, target, when).
    seek: Option<(u64, f64, Instant)>,
    /// The one step waiting for its new position.
    stepping: Option<Stepping>,
    /// The keyframe step seek in flight (`setStepSeek({ keyframes })`).
    key_seek: Option<KeyFlight>,
    /// Completions decided outside `poll` (a keyframe seek ended early),
    /// sent by the next `poll`.
    finished: Vec<(Completion, Result<Value, RpcError>)>,
}
/// A keyframe step seek waiting for mpv to land, and every press it carries.
struct KeyFlight {
    generation: u64,
    state: crate::core_actions::KeySeek,
    done: Vec<Completion>,
    /// Where the issued seek started, and when it was sent.
    before: f64,
    started: Instant,
}
impl CoreActions {
    /// A keyframe step seek: one mpv seek at a time from the landed
    /// position; presses meanwhile are owed (`KeySeek`). Answered by `poll`.
    fn key_seek(
        &mut self,
        context: &mut SourceContext,
        facts: &crate::core_actions::Facts,
        forward: bool,
        step: f64,
        done: &mut Option<Completion>,
    ) -> Result<Option<Value>, RpcError> {
        let generation = context.sources.generation();
        if let Some(flight) = self
            .key_seek
            .as_mut()
            .filter(|f| f.generation == generation)
        {
            flight.state.press(forward, step);
            flight.done.extend(done.take());
            return Ok(None);
        }
        self.end_key_seek();
        let position = context
            .mpv
            .get_property::<f64>("time-pos")
            .ok()
            .or(facts.position)
            .unwrap_or(0.0);
        let (state, amount) =
            crate::core_actions::KeySeek::start(position, facts.duration, forward, step);
        let Some(amount) = amount else {
            let text =
                crate::core_actions::key_seek_notice(forward, step, position, facts.duration);
            return Ok(Some(json!({ "osd": text })));
        };
        context.sources.seek_elsewhere();
        key_command(context.mpv, &crate::core_actions::key_seek_command(amount))?;
        self.key_seek = Some(KeyFlight {
            generation,
            state,
            done: done.take().into_iter().collect(),
            before: position,
            started: Instant::now(),
        });
        Ok(None)
    }
    /// A source change or another seek ends the keyframe seek in flight:
    /// its presses resolve with no text.
    fn end_key_seek(&mut self) {
        if let Some(flight) = self.key_seek.take() {
            self.finished.extend(
                flight
                    .done
                    .into_iter()
                    .map(|done| (done, Ok(json!({ "osd": null })))),
            );
        }
    }
    /// A plugin's source request: a seek or a new source ends a keyframe
    /// step seek in flight (pause, rate and the like do not).
    fn source_request(&mut self, method: &str, params: &Value) {
        let intent = &params["intent"];
        // A subtitle line seek (`player.seekSubtitle`) is a seek too.
        if method == "player.seekSubtitle"
            || method == "source.submit"
                && (intent["kind"] != "control" || intent["control"]["kind"] == "seek")
        {
            self.end_key_seek();
        }
    }
    /// Settle the keyframe seek in flight: the next owed seek, the one exact
    /// fallback, or the presses' completions (one text, on the last; an
    /// mpv error rejects only the last).
    fn poll_key_seek(&mut self, mpv: &Mpv, generation: u64) {
        use crate::core_actions::KeyNext;
        let Some(flight) = self.key_seek.as_mut() else {
            return;
        };
        if flight.generation != generation {
            self.end_key_seek();
            return;
        }
        let position = mpv.get_property::<f64>("time-pos").ok();
        let seeking = mpv.get_property::<bool>("seeking").unwrap_or(false);
        let moved = position.is_some_and(|now| (now - flight.before).abs() > 0.0001);
        let at_end = mpv.get_property::<bool>("eof-reached").unwrap_or(false);
        if !(moved && !seeking) && !at_end && flight.started.elapsed() < Duration::from_millis(1500)
        {
            return;
        }
        let landed = position.unwrap_or(flight.before);
        let duration = mpv.get_property::<f64>("duration").ok();
        let next = flight.state.settled(landed, duration, at_end);
        let sent = match next {
            KeyNext::Seek(amount) => {
                key_command(mpv, &crate::core_actions::key_seek_command(amount)).map(|_| true)
            }
            KeyNext::Exact(target) => key_command(
                mpv,
                &[
                    "seek".into(),
                    format!("{target:.6}"),
                    "absolute+exact".into(),
                ],
            )
            .map(|_| true),
            KeyNext::Done => Ok(false),
        };
        match sent {
            Ok(true) => {
                flight.before = landed;
                flight.started = Instant::now();
            }
            outcome => {
                let flight = self.key_seek.take().expect("a flight");
                let last = flight.done.len().saturating_sub(1);
                let text = crate::core_actions::key_seek_notice(
                    flight.state.forward,
                    flight.state.step,
                    landed,
                    duration,
                );
                let mut outcome = Some(outcome.map(|_| json!({ "osd": text })));
                for (index, done) in flight.done.into_iter().enumerate() {
                    let result = if index == last {
                        outcome.take().expect("one outcome")
                    } else {
                        Ok(json!({ "osd": null }))
                    };
                    self.finished.push((done, result));
                }
            }
        }
    }
    fn submit(&mut self, context: &mut SourceContext, intent: Value) -> Result<(), RpcError> {
        self.operation += 1;
        let owner = context.sources.host_requester(&intent);
        context
            .call(
                owner,
                "source.submit",
                &json!({"operationId":self.operation,"intent":intent}),
            )
            .map(|_| ())
    }
    /// `host.action { action, step }` → `{ osd }`; refused with `unavailable`.
    fn run(
        &mut self,
        context: &mut SourceContext,
        params: &Value,
        done: Completion,
    ) -> Option<(Completion, Result<Value, RpcError>)> {
        let mut done = Some(done);
        let result = self.run_now(context, params, &mut done);
        finished(done, result)
    }
    fn run_now(
        &mut self,
        context: &mut SourceContext,
        params: &Value,
        done: &mut Option<Completion>,
    ) -> Result<Option<Value>, RpcError> {
        use crate::core_actions::{Facts, Plan, plan};
        let action = params["action"].as_str().unwrap_or("");
        let step = params["step"]
            .as_f64()
            .unwrap_or(crate::core_actions::DEFAULT_STEP);
        let state = context.sources.snapshot(context.mpv);
        let mut facts = Facts::from_state(&state);
        facts.next = params["sequence"]["next"].as_bool().unwrap_or(false);
        facts.previous = params["sequence"]["previous"].as_bool().unwrap_or(false);
        let generation = context.sources.generation();
        // Presses while the previous relative seek is still going add up.
        let pending = self.seek.filter(|(seen, _, at)| {
            *seen == generation
                && (context.mpv.get_property::<bool>("seeking").unwrap_or(false)
                    || at.elapsed() < Duration::from_millis(300))
        });
        let (plan, osd) = plan(action, &facts, step, pending.map(|(_, target, _)| target))
            .map_err(|reason| RpcError::new("unavailable", reason))?;
        let keyframes = params["keyframes"].as_bool().unwrap_or(false);
        if crate::core_actions::keyframe_seek(action, &facts, keyframes) {
            return self.key_seek(context, &facts, action == "seek-forward", step, done);
        }
        match plan {
            Plan::Restart => self.submit(context, json!({"kind":"restart"}))?,
            Plan::Pause(paused) => self.submit(
                context,
                json!({"kind":"control","control":{"kind":"pause","paused":paused}}),
            )?,
            Plan::Seek(seconds) => {
                self.end_key_seek();
                self.submit(
                    context,
                    json!({"kind":"control","control":{"kind":"seek","seconds":seconds}}),
                )?;
                self.seek = Some((generation, seconds, Instant::now()));
            }
            Plan::Rate(rate) => self.submit(
                context,
                json!({"kind":"control","control":{"kind":"rate","rate":rate}}),
            )?,
            Plan::Close => self.submit(context, json!({"kind":"close"}))?,
            Plan::Output { volume, muted } => {
                if let Some(volume) = volume {
                    execute(
                        context.mpv,
                        "playback.set",
                        &json!({"property":"volume","value":volume}),
                    )?;
                }
                execute(
                    context.mpv,
                    "playback.set",
                    &json!({"property":"muted","value":muted}),
                )?;
            }
            Plan::Frame { forward } => {
                let params =
                    json!({"unit":"frame","direction":if forward {"forward"} else {"backward"}});
                return self.step_now(context, &params, done);
            }
            Plan::Sequence { .. } => {
                return Err(RpcError::new(
                    "unsupported",
                    "the host routes next/previous",
                ));
            }
        }
        Ok(Some(json!({ "osd": osd })))
    }
    /// `player.step { unit, direction, expected? }`: answered once the new
    /// position is in place (see `poll`), so the caller's next state read has it.
    fn step(
        &mut self,
        context: &mut SourceContext,
        params: &Value,
        done: Completion,
    ) -> Option<(Completion, Result<Value, RpcError>)> {
        let mut done = Some(done);
        let result = self.step_now(context, params, &mut done);
        finished(done, result)
    }
    /// Takes `done` only when the step waits for its position.
    fn step_now(
        &mut self,
        context: &mut SourceContext,
        params: &Value,
        done: &mut Option<Completion>,
    ) -> Result<Option<Value>, RpcError> {
        use crate::core_actions::{Facts, StepPlan, first_frame, step_plan};
        if self.stepping.is_some() {
            return Err(RpcError::new("busy", "the previous step is still running"));
        }
        let state = context.sources.snapshot(context.mpv);
        if !params["expected"].is_null() && params["expected"] != state["stamp"] {
            return Err(RpcError::new("stale", "source changed"));
        }
        let facts = Facts::from_state(&state);
        let unit = params["unit"].as_str().unwrap_or("");
        let forward = params["direction"] == "forward";
        let plan = step_plan(&facts, unit, params["direction"].as_str().unwrap_or(""))
            .map_err(|(code, reason)| RpcError::new(code, reason))?;
        let before = context.mpv.get_property::<f64>("time-pos").ok();
        match plan {
            StepPlan::AtStart => {
                return Ok(Some(json!({ "osd": first_frame() })));
            }
            StepPlan::Command(command) => {
                context.sources.seek_elsewhere();
                if unit == "frame" {
                    context.sources.frame_stepped();
                }
                context
                    .mpv
                    .command(&command)
                    .map_err(|e| RpcError::new("backend", e.to_string()))?
            }
            StepPlan::AtEnd => return Ok(Some(json!({ "osd": null }))),
            StepPlan::FromEnd { keyframes } => {
                // The position of the state just read: the same value the
                // source compares a seek from the end with (`at_end_already`).
                let at = facts.position.or(before).unwrap_or(0.);
                // One frame back exactly, or the last keyframe before the
                // position (`absolute+keyframes` rounds back).
                let target = if keyframes {
                    (at - 0.001).max(0.)
                } else {
                    // Motion smoothing's converter in the chain: one frame
                    // of what goes into it, not half of one.
                    let fps = crate::playback::motion::step_fps(context.mpv).unwrap_or(30.);
                    (at - 1. / fps).max(0.)
                };
                // A step back from the end stays paused (other seeks from
                // the end resume).
                context.sources.hold_pause_on_seek();
                self.submit(
                    context,
                    json!({"kind":"control","control":{"kind":"seek","seconds":target,"keyframes":keyframes}}),
                )?;
            }
        }
        self.stepping = Some(Stepping {
            done: done.take().expect("a completion for each step"),
            forward,
            notice: unit == "frame",
            before,
            started: Instant::now(),
        });
        Ok(None)
    }
    /// Whether `poll` waits for something mpv announces with no event (a
    /// step or keyframe seek landing, read from properties), or has an
    /// outcome to send.
    fn pending(&self) -> bool {
        self.stepping.is_some() || self.key_seek.is_some() || !self.finished.is_empty()
    }
    /// Finish a step once the position moved and no seek is running, mpv hit
    /// the end, or 1.5 s passed (nothing moved: a boundary).
    /// What finished since the last call: a step, keyframe step seeks.
    fn poll(&mut self, mpv: &Mpv, generation: u64) -> Vec<(Completion, Result<Value, RpcError>)> {
        self.poll_key_seek(mpv, generation);
        let mut done = std::mem::take(&mut self.finished);
        done.extend(self.poll_step(mpv));
        done
    }
    fn poll_step(&mut self, mpv: &Mpv) -> Option<(Completion, Result<Value, RpcError>)> {
        let stepping = self.stepping.as_ref()?;
        let position = mpv.get_property::<f64>("time-pos").ok();
        let seeking = mpv.get_property::<bool>("seeking").unwrap_or(false);
        let moved = match (stepping.before, position) {
            (Some(before), Some(now)) => (now - before).abs() > 0.0001,
            _ => false,
        };
        let at_end = stepping.forward && mpv.get_property::<bool>("eof-reached").unwrap_or(false);
        if !(moved && !seeking)
            && !at_end
            && stepping.started.elapsed() < Duration::from_millis(1500)
        {
            return None;
        }
        let stepping = self.stepping.take()?;
        let osd = stepping
            .notice
            .then(|| crate::core_actions::frame_notice(stepping.forward, moved, position));
        Some((stepping.done, Ok(json!({ "osd": osd }))))
    }
}

/// One mpv command of a keyframe step seek; a failure is `backend`.
fn key_command(mpv: &Mpv, command: &[String]) -> Result<(), RpcError> {
    mpv.command(command)
        .map_err(|e| RpcError::new("backend", e.to_string()))
}

/// An immediate outcome goes back with its completion; `None` is deferred.
fn finished(
    done: Option<Completion>,
    result: Result<Option<Value>, RpcError>,
) -> Option<(Completion, Result<Value, RpcError>)> {
    match result {
        Ok(None) => None,
        Ok(Some(value)) => done.map(|done| (done, Ok(value))),
        Err(error) => done.map(|done| (done, Err(error))),
    }
}

/// A paused preview step started in this tick (`Processing::step_started`
/// changed to a new start), not one still running from an earlier tick.
fn preview_step_started(before: Option<Instant>, after: Option<Instant>) -> bool {
    after.is_some() && after != before
}

/// Who waits for a deferred step.
pub enum Completion {
    /// A core action (`ActionDone` shows its notice).
    Action(Reply, String),
    /// A plugin's `player.step`.
    Step(Reply),
}
impl Completion {
    pub fn send(self, events: &mpsc::Sender<Event>, result: Result<Value, RpcError>) {
        let _ = events.send(match self {
            Self::Action(reply, action) => Event::ActionDone(reply, action, result),
            Self::Step(reply) => Event::Reply(reply, result.map(|_| Value::Null)),
        });
    }
}
struct Stepping {
    done: Completion,
    forward: bool,
    /// Frame steps show where they landed; keyframe steps are plugin calls.
    notice: bool,
    before: Option<f64>,
    started: Instant,
}

/// `Event::PropertyChange` userdata of the observed `pause` property
/// (`StatePush::paused`); `processing::HWDEC_OBSERVATION` is 1.
pub const PAUSE_OBSERVATION: u64 = 2;
/// The position model's observations of `speed` and `paused-for-cache`
/// (`Position`), only while a trigger waits on the position.
pub const SPEED_OBSERVATION: u64 = 3;
pub const CACHE_OBSERVATION: u64 = 4;

/// The playback thread's side of the position model
/// (`position_model.rs`): the boundaries the
/// UI thread hands over (`position.watch`), one read of the playback state
/// after each anchoring event, at each 100 ms state push and at the
/// model's deadline, and the reports. Without a watch it does nothing.
#[derive(Default)]
struct Position {
    model: crate::playback::position_model::PositionModel,
    /// A read is owed: an anchoring event, a push, a new watch.
    due: bool,
    /// `speed` and `paused-for-cache` are observed (while watching).
    observing: bool,
    /// The model's clock.
    base: Option<Instant>,
}
impl Position {
    fn watching(&self) -> bool {
        self.model.watching()
    }
    fn now(&mut self) -> f64 {
        self.base
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_secs_f64()
            * 1000.
    }
    /// `position.watch { source, boundaries, after }`.
    fn watch(&mut self, mpv: &Mpv, params: &Value) {
        let boundaries = params["boundaries"]
            .as_array()
            .map(|all| all.iter().filter_map(Value::as_f64).collect())
            .unwrap_or_default();
        if self.model.set_watch(
            params["source"].as_u64().unwrap_or(0),
            boundaries,
            params["after"].as_u64().unwrap_or(0),
        ) {
            self.due = true;
        }
        let watching = self.model.watching();
        if watching == self.observing {
            return;
        }
        self.observing = watching;
        if watching {
            if let Err(error) = mpv
                .observe_property(SPEED_OBSERVATION, "speed", rsmpv::Format::Double)
                .and_then(|()| {
                    mpv.observe_property(CACHE_OBSERVATION, "paused-for-cache", rsmpv::Format::Flag)
                })
            {
                diag!("position model: observe: {error}");
            }
        } else {
            let _ = mpv.unobserve_property(SPEED_OBSERVATION);
            let _ = mpv.unobserve_property(CACHE_OBSERVATION);
        }
    }
    /// A read when one is owed or the deadline came; a report goes to the
    /// UI thread.
    fn tick(
        &mut self,
        mpv: &Mpv,
        sources: &crate::playback::source_backend::Sources,
        events: &mpsc::Sender<Event>,
    ) {
        let now = self.now();
        let deadline = self.model.deadline(now).is_some_and(|ms| ms < 1.);
        if !(self.due || deadline) {
            return;
        }
        self.due = false;
        let flag = |name: &str| mpv.get_property::<bool>(name).unwrap_or(false);
        let ready = sources.phase() == crate::playback::session::Phase::Ready;
        let sample = crate::playback::position_model::Sample {
            source: sources.generation(),
            position: mpv
                .get_property::<f64>("time-pos")
                .ok()
                .filter(|p| p.is_finite()),
            rate: mpv.get_property::<f64>("speed").unwrap_or(1.),
            running: ready && !flag("pause") && !flag("seeking") && !flag("paused-for-cache"),
        };
        if let Some(report) = self.model.sample(now, sample) {
            let _ = events.send(Event::Position(report));
        }
    }
    /// How long the thread may wait before the model's deadline.
    fn due_in(&mut self) -> Option<Duration> {
        if !self.watching() {
            return None;
        }
        let now = self.now();
        self.model
            .deadline(now)
            .map(|ms| Duration::from_secs_f64(ms.max(0.) / 1000.))
    }
}

/// A `source.submit` that pauses or resumes the source.
fn pause_control(method: &str, params: &Value) -> bool {
    let intent = &params["intent"];
    method == "source.submit" && intent["kind"] == "control" && intent["control"]["kind"] == "pause"
}

/// When to publish `source.state`: every 100 ms, and at once when the source
/// phase (or source) changes, so `ready → ended` does not wait for the timer,
/// or when its pause state changes, so a play/pause icon follows a click
/// without the period's delay.
pub struct StatePush {
    last: Option<(u64, crate::playback::session::Phase)>,
    sent: Option<Instant>,
    /// The `paused` of the last published state.
    published_paused: Option<bool>,
}
impl StatePush {
    pub const PERIOD: Duration = Duration::from_millis(100);
    pub fn new() -> Self {
        Self {
            last: None,
            sent: None,
            published_paused: None,
        }
    }
    /// mpv's `pause` is now `paused`: when the last published state says
    /// otherwise, the next check publishes at once.
    pub fn paused(&mut self, paused: bool) {
        if self.published_paused != Some(paused) {
            self.soon();
        }
    }
    /// The `paused` the state just published carries.
    pub fn published_paused(&mut self, paused: Option<bool>) {
        self.published_paused = paused;
    }
    /// True when a broadcast is due now; records it as sent.
    pub fn due(
        &mut self,
        generation: u64,
        phase: crate::playback::session::Phase,
        now: Instant,
    ) -> bool {
        let changed = self.last != Some((generation, phase));
        let periodic = self
            .sent
            .is_none_or(|sent| now.duration_since(sent) >= Self::PERIOD);
        if changed || periodic {
            self.last = Some((generation, phase));
            self.sent = Some(now);
        }
        changed || periodic
    }
    /// A core action changed the source (paused, rate, volume): the next
    /// check publishes at once, so the controls follow without the period.
    pub fn soon(&mut self) {
        self.sent = None;
    }
    /// How long until the periodic broadcast is due (zero after `soon`).
    pub fn next(&self, now: Instant) -> Duration {
        self.sent.map_or(Duration::ZERO, |sent| {
            (sent + Self::PERIOD).saturating_duration_since(now)
        })
    }
    /// The phase the published state carries.
    pub fn seen(&mut self, generation: u64, phase: crate::playback::session::Phase) {
        self.last = Some((generation, phase));
    }
}

fn number(params: &Value, key: &str) -> std::result::Result<f64, RpcError> {
    params[key]
        .as_f64()
        .filter(|n| n.is_finite())
        .ok_or_else(|| RpcError::invalid(format!("{key} must be a finite number")))
}
/// `playback.set` covers only the shared device output (volume, mute); source
/// intent (pause, seek, rate) goes through `source.submit`.
fn execute(mpv: &Mpv, method: &str, params: &Value) -> std::result::Result<Value, RpcError> {
    if method != "playback.set" {
        return Err(RpcError::new("unsupported", "unknown playback method"));
    }
    let result = match params["property"].as_str().unwrap_or("") {
        "muted" => mpv.set_property(
            "mute",
            params["value"]
                .as_bool()
                .ok_or_else(|| RpcError::invalid("muted requires boolean"))?,
        ),
        "volume" => {
            let value = number(params, "value")?;
            if !(0.0..=200.0).contains(&value) {
                return Err(RpcError::invalid("volume must be 0..200"));
            }
            mpv.set_property("volume", value)
        }
        _ => {
            return Err(RpcError::new(
                "unsupported",
                "only volume and muted are settable",
            ));
        }
    };
    result
        .map(|_| Value::Null)
        .map_err(|e| RpcError::new("backend", e.to_string()))
}

/// mpv's own Lua scripts (S7 decision 7): the on-screen controller, ytdl
/// (network sources are resolved by plugins), stats, console, auto profiles,
/// select, positioning, commands, the context menu, and scripts from mpv's
/// configuration directory. The host draws its own interface and binds its
/// own keys, so none of them is used; off, libmpv also starts no LuaJIT (no
/// JIT under the macOS Hardened Runtime). Options an older libmpv does not
/// have are skipped: that libmpv does not have the script either.
pub const BUILTIN_SCRIPTS_OFF: [&str; 10] = [
    "osc",
    "ytdl",
    "load-scripts",
    "load-stats-overlay",
    "load-console",
    "load-auto-profiles",
    "load-select",
    "load-positioning",
    "load-commands",
    "load-context-menu",
];

fn no_builtin_scripts(builder: &rsmpv::Builder) -> Result<()> {
    for option in BUILTIN_SCRIPTS_OFF {
        match rsmpv::Handle::set_property(builder, option, "no") {
            Ok(()) | Err(rsmpv::Error::OptionNotFound) => {}
            Err(error) => return Err(anyhow::anyhow!("mpv option {option}: {error}")),
        }
    }
    Ok(())
}

/// Windows: the audio device keeps running through short pauses
/// (`audio_hold`: mpv's `audio-stream-silence`, released after
/// `audio_hold::HOLD` of a pause or at the end, at once on a stop);
/// elsewhere mpv's default.
fn keep_audio_device_running(builder: &rsmpv::Builder) -> Result<()> {
    if !cfg!(windows) {
        return Ok(());
    }
    rsmpv::Handle::set_property(builder, "audio-stream-silence", true)
        .map_err(|error| anyhow::anyhow!("mpv option audio-stream-silence: {error}"))
}

/// What the audio hold and the GPU warm see of the source
/// (`audio_hold::Source`): `end` is why it ended (`Sources::end_reason`);
/// only the natural end (keep-open's pause) is `Source::Ended`, any other
/// is a stop.
pub(super) fn audio_state(
    phase: crate::playback::session::Phase,
    end: Option<&crate::playback::session::EndReason>,
    paused: bool,
) -> crate::playback::audio_hold::Source {
    use crate::playback::audio_hold::Source;
    use crate::playback::session::{EndReason, Phase};
    match phase {
        Phase::Ready if paused => Source::Paused,
        Phase::Ready => Source::Playing,
        Phase::Loading => Source::Loading,
        Phase::Ended if end == Some(&EndReason::Natural) => Source::Ended,
        Phase::Empty | Phase::Ended | Phase::Error => Source::Stopped,
    }
}

/// Apply what the audio hold decided (`audio_hold::apply`): only a release
/// here; the rearm comes before the command that starts audio
/// (`Sources::audio_starts`).
fn hold_audio(
    mpv: &Mpv,
    hold: &mut crate::playback::audio_hold::AudioHold,
    state: crate::playback::audio_hold::Source,
) {
    crate::playback::audio_hold::follow(mpv, hold.observe(state, Instant::now()));
}

/// Apply what the GPU warm decided (`gpu_warm`): GPU rendering only, and
/// not for a generated stream's pictures (mpv's frame is not shown then).
fn warm_gpu(
    mpv: &Mpv,
    render: &crate::playback::renderer::Render,
    warm: &mut crate::playback::gpu_warm::GpuWarm,
    state: crate::playback::audio_hold::Source,
) {
    use crate::playback::renderer::GpuBackend;
    let Some(change) = warm.observe(state, Instant::now()) else {
        return;
    };
    let Some(gpu) = render.gpu() else {
        return;
    };
    let period = match change {
        crate::playback::gpu_warm::Change::Start if !render.producer() => frame_period(mpv),
        _ => None,
    };
    gpu.keep_warm(period);
}

/// The video's frame period (as `estimated-vf-fps` or `container-fps` say);
/// `None` without one (no video), and for a still picture or cover art, which
/// report 1 fps but draw nothing new while playing either.
fn frame_period(mpv: &Mpv) -> Option<Duration> {
    let still = |name: &str| mpv.get_property::<bool>(name).unwrap_or(false);
    if still("current-tracks/video/image") || still("current-tracks/video/albumart") {
        return None;
    }
    ["estimated-vf-fps", "container-fps"]
        .iter()
        .find_map(|name| {
            mpv.get_property::<f64>(name)
                .ok()
                .filter(|fps| fps.is_finite() && *fps >= 1.)
        })
        .map(|fps| Duration::from_secs_f64(1. / fps.min(240.)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::session::Phase;

    /// The whole control worker (`Backend::start`, software rendering, the
    /// system's audio output; the audio hold as shipped): Play/Pause sent as
    /// the host loop sends it (`host.action`), timed to the action's
    /// completion, the first `source.state` with the new pause, and the last
    /// (pause) / first (resume) frame the renderer produced. Prints only.
    /// `VESTRA_PROBE_CLIP` names a clip with audio and video; without it
    /// the probe does nothing.
    #[test]
    #[ignore = "measurement: real audio device and a local clip"]
    fn probe_backend_pause_latency() {
        use crate::playback::render_mode::{Decision, Mode, Reason, WindowKind};
        use std::sync::Mutex;
        let Ok(clip) = std::env::var("VESTRA_PROBE_CLIP") else {
            diag!("probe_backend_pause_latency: VESTRA_PROBE_CLIP is not set; skipped");
            return;
        };
        let decision = Decision {
            mode: Mode::Cpu,
            windows: WindowKind::Default,
            cpu_windows: WindowKind::Default,
            fallback_windows: WindowKind::Default,
            reason: Reason::OffByDefault,
            notes: Vec::new(),
        };
        let (events, received) = mpsc::channel();
        let backend = Backend::start(events, false, &decision).unwrap();
        backend.target.set_area((1280, 720));
        type Log = Arc<Mutex<Vec<(Instant, String)>>>;
        let log: Log = Arc::default();
        {
            let log = log.clone();
            thread::spawn(move || {
                for event in received {
                    let line = match event {
                        Event::ActionDone(_, action, result) => {
                            format!("done {action} {:?}", result.map(|v| v["osd"].clone()))
                        }
                        Event::Broadcast(name, value) if name == "source.state" => {
                            format!("state phase={} paused={}", value["phase"], value["paused"])
                        }
                        _ => continue,
                    };
                    log.lock().unwrap().push((Instant::now(), line));
                }
            });
        }
        // The UI's side: take each frame as it comes (1 ms poll).
        let frames = Arc::new(Mutex::new(Vec::<Instant>::new()));
        {
            let (slot, frames) = (backend.frame.clone(), frames.clone());
            thread::spawn(move || {
                loop {
                    if slot.take().is_some() {
                        frames.lock().unwrap().push(Instant::now());
                    }
                    thread::sleep(Duration::from_millis(1));
                }
            });
        }
        let send = |id: u64, method: &str, params: Value| {
            backend
                .commands
                .send(Command {
                    reply: Reply {
                        owner: crate::bindings::HOST,
                        id,
                    },
                    method: method.into(),
                    params,
                })
                .unwrap();
        };
        send(
            1,
            "source.submit",
            json!({"operationId":1,"intent":{"kind":"open","source":clip,"startPaused":false}}),
        );
        thread::sleep(Duration::from_secs(4));
        // `CoreActions` numbers its `source.submit` operations from 1
        // (`CoreActions::submit`, `self.operation += 1`) and the session
        // refuses an operation id not newer than the last one it took
        // (`conflict` for the same, `unknown-expired` for an older one). The open above
        // took 1, so this first action is refused and changes nothing; the
        // measured ones then go out as 2, 3, … If the core actions ever
        // number differently, the first Play/Pause below may be refused
        // too: its `done` line then shows the error.
        send(
            2,
            "host.action",
            json!({"action":"rate-normal","step":5.0,"keyframes":false,
                "sequence":{"next":false,"previous":false}}),
        );
        thread::sleep(Duration::from_millis(200));
        let ms = |d: Duration| d.as_secs_f64() * 1000.;
        let first = |from: Instant, what: &str| {
            log.lock()
                .unwrap()
                .iter()
                .find(|(at, line)| *at >= from && line.contains(what))
                .map_or(-1., |(at, _)| ms(*at - from))
        };
        for cycle in 0..6u64 {
            thread::sleep(Duration::from_millis(1500 + cycle * 117));
            for paused in [true, false] {
                let t0 = Instant::now();
                send(
                    10 + cycle,
                    "host.action",
                    json!({"action":"play-pause","step":5.0,"keyframes":false,
                        "sequence":{"next":false,"previous":false}}),
                );
                thread::sleep(Duration::from_millis(if paused { 1500 } else { 800 }));
                let after: Vec<f64> = frames
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|at| **at >= t0)
                    .map(|at| ms(*at - t0))
                    .collect();
                if cycle == 0 || std::env::var_os("VESTRA_PROBE_EVENTS").is_some() {
                    let mut last = String::new();
                    for (at, line) in log.lock().unwrap().iter().filter(|(at, _)| *at >= t0) {
                        if *line != last {
                            diag!("  +{:7.1} ms {line}", ms(*at - t0));
                            last = line.clone();
                        }
                    }
                }
                let done = first(t0, "done play-pause");
                let state = first(t0, &format!("paused={paused}"));
                if paused {
                    diag!(
                        "pause  #{cycle}: done {done:6.1} ms | state paused {state:6.1} ms | frames after {} last {:6.1} ms",
                        after.len(),
                        after.last().copied().unwrap_or(-1.)
                    );
                } else {
                    let gap = after.windows(2).map(|w| w[1] - w[0]).fold(0., f64::max);
                    diag!(
                        "resume #{cycle}: done {done:6.1} ms | state playing {state:6.1} ms | first frame {:6.1} ms (frames {} in 800 ms, longest gap {gap:5.1})",
                        after.first().copied().unwrap_or(-1.),
                        after.len()
                    );
                }
            }
        }
        for (at, line) in log.lock().unwrap().iter().rev().take(3) {
            diag!("last events: {:?} {line}", at.elapsed());
        }
        drop(backend);
    }

    /// Resume after a short pause must not wait for the audio device to
    /// start again (`keep_audio_device_running`): Windows only.
    #[test]
    fn the_audio_device_keeps_running_while_paused() {
        let builder = rsmpv::Mpv::builder()
            .unwrap()
            .set_property("vo", "null")
            .unwrap()
            .set_property("ao", "null")
            .unwrap();
        keep_audio_device_running(&builder).unwrap();
        let mpv = builder.build().unwrap();
        assert_eq!(
            mpv.get_property::<bool>("audio-stream-silence").unwrap(),
            cfg!(windows)
        );
    }

    /// The natural end of the file (keep-open's pause) is the end, held
    /// like a pause; any other end, no source or a failure is a stop.
    #[test]
    fn the_audio_hold_sees_the_natural_end_as_ended_any_other_as_stopped() {
        use crate::playback::audio_hold::Source;
        use crate::playback::session::EndReason;
        let natural = Some(&EndReason::Natural);
        assert_eq!(audio_state(Phase::Ready, None, false), Source::Playing);
        assert_eq!(audio_state(Phase::Ready, None, true), Source::Paused);
        assert_eq!(audio_state(Phase::Ended, natural, true), Source::Ended);
        assert_eq!(audio_state(Phase::Ended, natural, false), Source::Ended);
        for end in [
            EndReason::Stopped,
            EndReason::Replaced,
            EndReason::Unknown,
            EndReason::Failed("x".into()),
        ] {
            assert_eq!(audio_state(Phase::Ended, Some(&end), true), Source::Stopped);
        }
        assert_eq!(audio_state(Phase::Ended, None, true), Source::Stopped);
        let stopped = Some(&EndReason::Stopped);
        assert_eq!(audio_state(Phase::Empty, stopped, false), Source::Stopped);
        assert_eq!(audio_state(Phase::Empty, None, false), Source::Stopped);
        let failed = EndReason::Failed("x".into());
        assert_eq!(
            audio_state(Phase::Error, Some(&failed), false),
            Source::Stopped
        );
        assert_eq!(audio_state(Phase::Loading, None, false), Source::Loading);
    }

    /// `jobs.check` takes parts or a snapshotId (missing and null alike
    /// absent); typed fields; parts go on to `media_sources::request`.
    #[test]
    fn a_check_takes_parts_or_a_snapshot_id_one_of_them() {
        let jobs = crate::playback::media_jobs::Jobs::default();
        let (events, replies) = mpsc::channel();
        let reply = Reply { owner: 1, id: 1 };
        let refused = |params: Value| {
            assert!(snapshot_check(&jobs, &events, &reply, &params), "{params}");
            match replies.try_recv().unwrap() {
                Event::Reply(_, Err(error)) => error.code,
                _ => panic!("not a refusal"),
            }
        };
        let part = json!({"source":"t","start":0,"end":1});
        for params in [
            json!({"store":"k","parts":[part],"snapshotId":1,"end":1}),
            json!({"store":"k"}),
            json!({"store":"k","parts":null,"snapshotId":null}),
            json!({"store":"k","snapshotId":1,"end":1,"snapshotID":1}),
            json!({"store":"k","snapshotId":"1","end":1}),
            json!({"store":"k","snapshotId":0,"end":1}),
            // `end` is the snapshot form's only.
            json!({"store":"k","parts":[part],"end":1}),
            json!({"store":"k","parts":[part],"end":0}),
        ] {
            assert_eq!(refused(params.clone()), "invalid", "{params}");
        }
        // A snapshot this plugin does not hold; `end` is read after it.
        assert_eq!(
            refused(json!({"store":"k","snapshotId":1,"end":null})),
            "unknown-expired"
        );
        // Parts (and a null snapshotId) are the parts check's.
        for params in [
            json!({"store":"k","parts":[part]}),
            json!({"store":"k","parts":[part],"snapshotId":null,"end":null}),
        ] {
            assert!(!snapshot_check(&jobs, &events, &reply, &params), "{params}");
        }
        assert!(replies.try_recv().is_err());
    }
    /// Review 1B: a shader request counts as processed whether or not its
    /// list was written (the same merged list, `limit`, `unsupported`), so
    /// the shader guard never waits for it all run.
    #[test]
    fn every_numbered_shader_request_is_reported_processed() {
        use crate::playback::render_mode::{Facts, Preference, decide};
        let render =
            crate::playback::renderer::Render::new(&decide(&Facts::default(), Preference::Auto));
        guard_processed(&render, &json!({"id":"x","paths":[]}));
        assert_eq!(render.shader_requests().processed, 0, "not numbered");
        guard_processed(&render, &json!({"id":"x","paths":[],"guardSeq":3}));
        assert_eq!(render.shader_requests().processed, 3);
    }
    #[test]
    fn decoding_is_software_for_no_and_hardware_for_a_method() {
        assert_eq!(decoding(Some("no")), Some("software"));
        assert_eq!(decoding(Some("d3d11va-copy")), Some("hardware"));
        assert_eq!(decoding(Some("videotoolbox")), Some("hardware"));
        assert_eq!(decoding(None), None);
    }
    #[test]
    fn mpv_starts_without_its_builtin_scripts() {
        let builder = Mpv::builder().unwrap();
        no_builtin_scripts(&builder).unwrap();
        let mpv = builder.build().unwrap();
        for option in BUILTIN_SCRIPTS_OFF {
            // Options this libmpv does not have were skipped.
            if let Ok(value) = mpv.get_property::<String>(option) {
                assert_eq!(value, "no", "{option}");
            }
        }
        for option in ["osc", "ytdl", "load-scripts", "load-stats-overlay"] {
            assert_eq!(
                mpv.get_property::<String>(option).unwrap(),
                "no",
                "{option}"
            );
        }
        // No script client answers: stats.lua would take this binding.
        std::thread::sleep(Duration::from_millis(200));
        assert!(
            mpv.command(&["script-binding", "stats/display-stats-toggle"])
                .is_err()
        );
    }
    #[test]
    fn a_backdrop_turns_cover_art_off_and_back_to_the_defaults() {
        let mut written = Vec::new();
        let mut write = |name: &str, value: &str| -> Result<(), String> {
            written.push(format!("{name}={value}"));
            Ok(())
        };
        let mut cover = CoverArt::default();
        cover.set(false, &mut write).unwrap();
        cover.set(true, &mut write).unwrap();
        cover.set(true, &mut write).unwrap();
        cover.set(false, &mut write).unwrap();
        assert_eq!(
            written,
            [
                "audio-display=no",
                "cover-art-auto=no",
                "audio-display=embedded-first",
                "cover-art-auto=exact"
            ]
        );
    }
    #[test]
    fn a_phase_change_is_pushed_without_waiting_for_the_period() {
        let start = Instant::now();
        let mut push = StatePush::new();
        assert!(push.due(1, Phase::Ready, start));
        let soon = start + Duration::from_millis(5);
        assert!(!push.due(1, Phase::Ready, soon));
        push.soon();
        assert!(
            push.due(1, Phase::Ready, soon),
            "after a core action at once"
        );
        assert!(!push.due(1, Phase::Ready, soon));
        assert!(
            push.due(1, Phase::Ended, soon),
            "ready → ended goes out at once"
        );
        assert!(!push.due(1, Phase::Ended, soon + Duration::from_millis(1)));
        assert!(
            push.due(2, Phase::Ended, soon + Duration::from_millis(2)),
            "new source"
        );
        assert!(
            push.due(2, Phase::Ended, soon + Duration::from_millis(102)),
            "periodic"
        );
    }
    /// 0.5.26: a pause or resume (mpv's observed `pause`, or a pause
    /// control) is published at once, not up to 100 ms later; mpv's
    /// repeats of the published value are not.
    #[test]
    fn a_pause_change_is_pushed_without_waiting_for_the_period() {
        let start = Instant::now();
        let mut push = StatePush::new();
        assert!(push.due(1, Phase::Ready, start));
        push.published_paused(Some(false));
        let soon = start + Duration::from_millis(5);
        push.paused(false);
        assert!(!push.due(1, Phase::Ready, soon), "unchanged: periodic only");
        push.paused(true);
        assert_eq!(push.next(soon), Duration::ZERO, "the worker wakes at once");
        assert!(push.due(1, Phase::Ready, soon), "paused goes out at once");
        push.published_paused(Some(true));
        push.paused(true);
        assert!(!push.due(1, Phase::Ready, soon + Duration::from_millis(1)));
        push.paused(false);
        assert!(
            push.due(1, Phase::Ready, soon + Duration::from_millis(2)),
            "resumed goes out at once"
        );
        let pause = json!({"intent":{"kind":"control","control":{"kind":"pause","paused":true}}});
        let seek = json!({"intent":{"kind":"control","control":{"kind":"seek","seconds":1}}});
        assert!(pause_control("source.submit", &pause));
        assert!(!pause_control("source.submit", &seek));
        assert!(!pause_control("source.query", &pause));
    }
    /// 0.5.15: the control worker sleeps until the next push instead of
    /// polling every 2 ms.
    #[test]
    fn the_worker_sleeps_until_the_next_push() {
        let start = Instant::now();
        let mut push = StatePush::new();
        assert_eq!(push.next(start), Duration::ZERO, "never sent: due now");
        assert!(push.due(1, Phase::Ready, start));
        assert_eq!(push.next(start), StatePush::PERIOD);
        let later = start + Duration::from_millis(30);
        assert_eq!(push.next(later), Duration::from_millis(70));
        assert_eq!(push.next(start + Duration::from_secs(1)), Duration::ZERO);
        push.soon();
        assert_eq!(push.next(later), Duration::ZERO, "after a core action");
    }
    #[test]
    fn a_wake_up_is_kept_until_the_wait_takes_it() {
        let wake = Arc::new(Wake::default());
        wake.notify();
        assert!(wake.wait(Duration::from_secs(5)), "woken before the wait");
        assert!(!wake.wait(Duration::from_millis(1)), "taken");
        let from = wake.clone();
        let notifier = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            from.notify();
        });
        let began = Instant::now();
        assert!(wake.wait(Duration::from_secs(5)));
        assert!(began.elapsed() < Duration::from_secs(5), "not the timeout");
        let _ = notifier.join();
    }
    #[test]
    fn commands_wake_the_worker() {
        let (sender, receiver) = mpsc::channel();
        let wake = Arc::new(Wake::default());
        let commands = Commands {
            sender,
            wake: wake.clone(),
        };
        assert!(!wake.wait(Duration::ZERO));
        let reply = Reply { owner: 1, id: 1 };
        assert!(
            commands
                .send(Command {
                    reply,
                    method: "playback.stats".into(),
                    params: Value::Null,
                })
                .is_ok()
        );
        assert!(wake.wait(Duration::ZERO));
        assert_eq!(receiver.try_iter().count(), 1);
    }
}

/// Seeking after the end (user ruling 2026-11-09, interaction spec
/// IA-PB-09) through the real paths: the core actions (`run`), `player.step`
/// (`step`) and the source requests on a real libmpv with keep-open, its
/// state read every 100 ms as the worker publishes it. The clip is a
/// generated Y4M (raw video, every frame a keyframe): no FFmpeg needed.
#[cfg(test)]
mod end_tests {
    use super::*;
    use crate::host::Reply;
    use crate::playback::source_backend::Sources;
    use crate::playback::source_geometry::Geometry;
    use std::path::Path;

    /// 32×32 at 25 fps, `frames` frames.
    fn clip(path: &Path, frames: usize) {
        let (w, h) = (32usize, 32usize);
        let mut bytes = format!("YUV4MPEG2 W{w} H{h} F25:1 Ip A1:1 C420jpeg\n").into_bytes();
        for n in 0..frames {
            bytes.extend_from_slice(b"FRAME\n");
            bytes.extend(std::iter::repeat_n((n * 4) as u8, w * h));
            bytes.extend(std::iter::repeat_n(128u8, w * h / 2));
        }
        std::fs::write(path, bytes).unwrap();
    }

    struct Rig {
        mpv: Mpv,
        sources: Sources,
        geometry: Geometry,
        geometry_error: bool,
        gate: Arc<AtomicBool>,
        actions: CoreActions,
        operation: u64,
        reply: u64,
        /// The last state read (the worker reads it every 100 ms).
        state: Value,
        read: Option<Instant>,
        _dir: tempfile::TempDir,
    }

    impl Rig {
        /// A 2 s clip, opened playing.
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("clip.y4m");
            clip(&path, 50);
            let mpv = Mpv::builder()
                .unwrap()
                .set_property("vo", "null")
                .unwrap()
                .set_property("ao", "null")
                .unwrap()
                .set_property("keep-open", true)
                .unwrap()
                .build()
                .unwrap();
            let gate = Arc::new(AtomicBool::new(true));
            let mut rig = Rig {
                mpv,
                sources: Sources::default(),
                geometry: Geometry::new(gate.clone()),
                geometry_error: false,
                gate,
                actions: CoreActions::default(),
                operation: 0,
                reply: 0,
                state: Value::Null,
                read: None,
                _dir: dir,
            };
            let source = path.to_str().unwrap().to_owned();
            rig.submit(json!({"kind":"open","source":source,"startPaused":false}));
            rig.until(|state| state["phase"] == "ready");
            rig
        }
        fn submit(&mut self, intent: Value) {
            self.operation += 1;
            self.sources
                .dispatch(
                    &self.mpv,
                    1,
                    "source.submit",
                    &json!({"operationId":self.operation,"intent":intent}),
                )
                .unwrap();
        }
        fn seek(&mut self, seconds: f64) {
            self.submit(json!({"kind":"control","control":{"kind":"seek","seconds":seconds}}));
        }
        fn pause(&mut self, paused: bool) {
            self.submit(json!({"kind":"control","control":{"kind":"pause","paused":paused}}));
        }
        fn context(&mut self) -> (&mut CoreActions, SourceContext<'_>) {
            (
                &mut self.actions,
                SourceContext {
                    mpv: &self.mpv,
                    sources: &mut self.sources,
                    geometry: &mut self.geometry,
                    geometry_error: &mut self.geometry_error,
                    publish_gate: &self.gate,
                },
            )
        }
        fn reply(&mut self) -> Reply {
            self.reply += 1;
            Reply {
                owner: 0,
                id: self.reply,
            }
        }
        /// A core action (`host.action`), answered.
        fn action(&mut self, action: &str, step: f64) -> Result<Value, RpcError> {
            let done = Completion::Action(self.reply(), action.into());
            let params = json!({"action":action,"step":step});
            let (actions, mut context) = self.context();
            match actions.run(&mut context, &params, done) {
                Some((_, result)) => result,
                None => self.answer(),
            }
        }
        /// `player.step { unit, direction }`, answered.
        fn step(&mut self, unit: &str, direction: &str) -> Result<Value, RpcError> {
            let done = Completion::Step(self.reply());
            let params = json!({"unit":unit,"direction":direction});
            let (actions, mut context) = self.context();
            match actions.step(&mut context, &params, done) {
                Some((_, result)) => result,
                None => self.answer(),
            }
        }
        fn answer(&mut self) -> Result<Value, RpcError> {
            let end = Instant::now() + Duration::from_secs(10);
            loop {
                assert!(Instant::now() < end, "no answer in time");
                self.turn();
                let generation = self.sources.generation();
                if let Some((_, result)) = self.actions.poll(&self.mpv, generation).pop() {
                    return result;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        /// One worker turn: mpv's events, and the state every 100 ms.
        fn turn(&mut self) {
            while let Some(event) = self.mpv.poll_event() {
                self.sources.event(&event);
            }
            if self
                .read
                .is_none_or(|at| at.elapsed() >= Duration::from_millis(100))
            {
                self.read = Some(Instant::now());
                self.state = self.sources.snapshot(&self.mpv);
            }
        }
        /// Turns until the state read satisfies `done` (10 s at most).
        fn until(&mut self, done: impl Fn(&Value) -> bool) {
            let end = Instant::now() + Duration::from_secs(10);
            loop {
                self.turn();
                if done(&self.state) {
                    return;
                }
                assert!(Instant::now() < end, "not in time: {}", self.state);
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        /// Turns for `time`, then reads the state now.
        fn settle(&mut self, time: Duration) -> Value {
            let end = Instant::now() + time;
            while Instant::now() < end {
                self.turn();
                std::thread::sleep(Duration::from_millis(2));
            }
            self.read = None;
            self.turn();
            self.state.clone()
        }
        /// Ended, and paused by keep-open.
        fn until_ended(&mut self) {
            self.until(|state| state["phase"] == "ended");
            let end = Instant::now() + Duration::from_secs(10);
            while !self.paused() {
                assert!(Instant::now() < end, "keep-open did not pause");
                self.turn();
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        fn paused(&self) -> bool {
            self.mpv.get_property::<bool>("pause").unwrap()
        }
        fn position(&self) -> f64 {
            self.mpv.get_property::<f64>("time-pos").unwrap()
        }
    }

    /// Review of the first cut: → at the end (a seek to the duration) went
    /// Ready, unpaused, hit the end again at once, and stayed Ready and
    /// paused when no state read saw `eof-reached` false: Space then sent
    /// "play" instead of replaying. A seek to the end now stays ended; a
    /// seek into the last frames plays them and ends again.
    #[test]
    fn a_seek_to_the_end_after_the_end_stays_ended_and_play_replays() {
        let mut rig = Rig::new();
        rig.until_ended();
        // → (clamped to the duration).
        rig.action("seek-forward", 5.0).unwrap();
        let state = rig.settle(Duration::from_millis(600));
        assert_eq!(state["phase"], "ended", "{state}");
        assert!(rig.paused());
        // A plugin's seek to the duration (the seek bar's right end).
        let duration = state["duration"].as_f64().unwrap_or(2.0);
        rig.seek(duration);
        let state = rig.settle(Duration::from_millis(600));
        assert_eq!(state["phase"], "ended", "{state}");
        assert!(rig.paused());
        // Two frames before the end: they play, and the end comes again.
        let at = rig.position();
        rig.seek(at - 0.08);
        rig.until_ended();
        // Space at the end replays from 0, playing.
        rig.action("play-pause", 5.0).unwrap();
        rig.until(|state| state["phase"] == "ready");
        // The new load reads paused until it starts (no position yet).
        let end = Instant::now() + Duration::from_secs(10);
        while rig.paused() || rig.mpv.get_property::<f64>("time-pos").is_err() {
            assert!(Instant::now() < end, "Play at the end plays");
            rig.turn();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(rig.position() < 1.0, "from the start: {}", rig.position());
    }

    /// `media.sources.open` opens the remembered file in place of the
    /// current one, playing from `start`; a missing file is refused and
    /// the current source stays.
    #[test]
    fn a_remembered_file_opens_at_its_start_and_a_missing_one_is_refused() {
        let mut rig = Rig::new();
        let other = rig._dir.path().join("other it's.y4m");
        clip(&other, 50);
        let meta = std::fs::metadata(&other).unwrap();
        let store: crate::playback::media_sources::Shared = Default::default();
        let token = store
            .lock()
            .unwrap()
            .insert(
                "k",
                crate::playback::media_sources::Entry {
                    path: other.clone(),
                    len: meta.len(),
                    modified: crate::playback::media_sources::nanos(meta.modified().unwrap()),
                    name: "other it's.y4m".into(),
                    facts: crate::playback::media_sources::Facts {
                        duration: 2.0,
                        origin: 0.,
                        format: "yuv4mpegpipe".into(),
                        video: None,
                        audio: None,
                    },
                },
            )
            .unwrap();
        let first = rig.state["source"].clone();
        let params = json!({"store":"k","token":token,"operationId":100,"start":1.0});
        let (actions, mut context) = rig.context();
        open_reference(&mut context, actions, &store, 1, &params).unwrap();
        rig.until(|state| {
            state["phase"] == "ready" && state["source"] == json!(other.to_str().unwrap())
        });
        let end = Instant::now() + Duration::from_secs(10);
        while rig.mpv.get_property::<f64>("time-pos").is_err() {
            assert!(Instant::now() < end, "no position");
            rig.turn();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(rig.position() >= 0.95, "from 1 s: {}", rig.position());
        assert!(!rig.paused());
        assert_ne!(first, rig.state["source"]);
        // Gone: refused before anything opens.
        std::fs::remove_file(&other).unwrap();
        let params = json!({"store":"k","token":token,"operationId":101});
        let (actions, mut context) = rig.context();
        let error = open_reference(&mut context, actions, &store, 1, &params).unwrap_err();
        assert_eq!(error.code, "source-missing");
    }

    /// ← and a plugin's seek after the end play on; Previous Frame (D) and
    /// Previous Keyframe after the end stay paused; Next Keyframe after the
    /// end stays at the end.
    #[test]
    fn a_seek_from_the_end_plays_on_and_a_step_back_stays_paused() {
        let mut rig = Rig::new();
        rig.until_ended();
        rig.action("seek-backward", 0.5).unwrap();
        let state = rig.settle(Duration::from_millis(150));
        assert_eq!(state["phase"], "ready", "{state}");
        assert!(!rig.paused(), "← after the end plays on");
        rig.until_ended();
        let end = rig.position();
        rig.step("frame", "backward").unwrap();
        let state = rig.settle(Duration::from_millis(300));
        assert_eq!(state["phase"], "ready", "{state}");
        assert!(rig.paused(), "D after the end stays paused");
        assert!(rig.position() < end, "{} < {end}", rig.position());
        rig.pause(false);
        rig.until_ended();
        rig.step("keyframe", "forward").unwrap();
        let state = rig.settle(Duration::from_millis(300));
        assert_eq!(state["phase"], "ended", "{state}");
        rig.step("keyframe", "backward").unwrap();
        let state = rig.settle(Duration::from_millis(300));
        assert_eq!(state["phase"], "ready", "{state}");
        assert!(rig.paused(), "Previous Keyframe after the end stays paused");
        assert!(rig.position() < end, "{} < {end}", rig.position());
        // A plugin's seek after the end plays on too.
        rig.pause(false);
        rig.until_ended();
        rig.seek(0.5);
        let state = rig.settle(Duration::from_millis(150));
        assert_eq!(state["phase"], "ready", "{state}");
        assert!(!rig.paused(), "a plugin's seek after the end plays on");
    }

    /// An end reached while paused keeps the pause on the next seek: here
    /// by stepping frames forward (mpv unpauses for each step). A seek to
    /// the end while paused does not end playback: mpv reaches the end only
    /// when it plays.
    #[test]
    fn an_end_reached_while_paused_keeps_the_pause() {
        let mut rig = Rig::new();
        rig.pause(true);
        rig.seek(1.8);
        rig.settle(Duration::from_millis(200));
        for _ in 0..20 {
            rig.step("frame", "forward").unwrap();
            if rig.settle(Duration::from_millis(50))["phase"] == "ended" {
                break;
            }
        }
        assert_eq!(rig.state["phase"], "ended", "{}", rig.state);
        rig.action("seek-backward", 0.5).unwrap();
        let state = rig.settle(Duration::from_millis(300));
        assert_eq!(state["phase"], "ready", "{state}");
        assert!(rig.paused(), "stepped into the end: the seek stays paused");
        // Play pressed in the last frames (before any state read sees it):
        // an end reached playing, so a seek from it plays on.
        rig.seek(1.9);
        rig.settle(Duration::from_millis(150));
        rig.pause(false);
        rig.until_ended();
        rig.action("seek-backward", 0.5).unwrap();
        let state = rig.settle(Duration::from_millis(150));
        assert_eq!(state["phase"], "ready", "{state}");
        assert!(!rig.paused(), "played into the end: the seek plays on");
    }

    /// A paused preview step (picture effects) is marked as a frame step
    /// once, when it starts; ticks while it runs do not mark it again.
    #[test]
    fn a_preview_step_is_marked_when_it_starts_only() {
        let t = Instant::now();
        let later = t + Duration::from_millis(30);
        assert!(preview_step_started(None, Some(t)));
        assert!(!preview_step_started(Some(t), Some(t)), "still running");
        assert!(
            preview_step_started(Some(t), Some(later)),
            "ended, next began"
        );
        assert!(!preview_step_started(Some(t), None));
        assert!(!preview_step_started(None, None));
    }

    /// Re-review: Play pressed during a paused preview step used to be
    /// undone by the next tick (still stepping: marked again), so an end
    /// reached later kept the pause and the seek from it stayed paused.
    #[test]
    fn play_during_a_preview_step_leaves_a_later_end_playing() {
        let mut rig = Rig::new();
        rig.pause(true);
        rig.seek(1.0);
        rig.settle(Duration::from_millis(150));
        // The worker's tick starts a preview step; Play is pressed during it.
        let step = Some(Instant::now());
        if preview_step_started(None, step) {
            rig.sources.frame_stepped();
        }
        rig.pause(false);
        // Ticks while that step still runs, until the end.
        let end = Instant::now() + Duration::from_secs(10);
        while rig.state["phase"] != "ended" {
            assert!(Instant::now() < end, "not ended: {}", rig.state);
            if preview_step_started(step, step) {
                rig.sources.frame_stepped();
            }
            rig.turn();
            std::thread::sleep(Duration::from_millis(2));
        }
        rig.until_ended();
        rig.action("seek-backward", 0.5).unwrap();
        let state = rig.settle(Duration::from_millis(150));
        assert_eq!(state["phase"], "ready", "{state}");
        assert!(!rig.paused(), "played into the end: the seek plays on");
    }
}
