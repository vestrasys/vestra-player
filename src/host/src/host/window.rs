//! The window tick, the tabs of the columns (the sidebar, the adjust
//! column) and the sidebar's floating window.
use super::messages::{UiReport, WindowFacts};
use super::mounts::policy_column;
use super::*;
use crate::playback::renderer::GpuBackend as _;
use crate::ui::sidebar_tabs::Column;

/// What a column remembers across launches (`ui_state`'s `sidebarSlot`,
/// `adjustSlot`).
pub(crate) struct ColumnMemory {
    pub(crate) visible: bool,
    pub(crate) detached: bool,
    pub(crate) active: Option<String>,
    pub(crate) order: Vec<String>,
}

impl Host {
    pub(crate) fn window_tick(&mut self) {
        // The title strip, the tab keys and the bar read the interface's
        // copies of the tables (rule R8).
        self.sync_tables();
        self.pip_tick();
        self.menu_tick();
        // GPU frames keep the display awake as software ones do.
        self.report_gpu_frames();
        let Some(shell) = self.shell.as_ref().map(ComponentHandle::clone_strong) else {
            return;
        };
        let now = self.now_ms();
        let fullscreen = shell.window().is_fullscreen();
        // `WindowState.maximized`: never while fullscreen (a window maximized
        // before fullscreen reads maximized again after it). A main window
        // restored maximized reads maximized from the start, before
        // `Placements` maximizes it, so automatic sizing leaves it alone.
        let placing = self.placements.placing(shell.window());
        let maximized = !fullscreen
            && (shell.window().is_maximized() || (placing && self.remembered.window_maximized));
        if self.native_window.is_none()
            && let Some(before) = &self.native_before
        {
            match platform::associate_new(before) {
                Ok(id) => {
                    self.native_window = Some(id);
                    self.native_before = None;
                    self.native_unavailable = None;
                }
                Err(error) => self.native_unavailable = Some(error.to_string()),
            }
        }
        let native = self
            .native_window
            .and_then(|id| platform::screen_for(id).ok());
        if native.is_some_and(|facts| !facts.active)
            && self.menu_open
            && self.menu_generation == self.shell_generation
            // The approval sheet stays while the user is elsewhere.
            && self.menu_mode != MenuMode::Review
        {
            self.close_menu();
            self.policy.activity(now);
        }
        self.policy.set_fullscreen(fullscreen, now);
        self.policy
            .set_obstructions(self.menu_open, self.view.dialog_busy);
        #[cfg(feature = "producer-audio")]
        let captured = self
            .playback
            .input
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .is_some_and(|routing| routing.captured);
        #[cfg(not(feature = "producer-audio"))]
        let captured = false;
        {
            let mut input = self.input.borrow_mut();
            input.blocked = self.menu_open || self.view.dialog_busy || captured;
            input.dialog = self.view.dialog_busy;
        }
        if let Err(error) = shell.set_property(
            "input-blocked",
            (self.menu_open || self.view.dialog_busy).into(),
        ) {
            diag!("host.error physical-input bridge: {error}");
        }
        if self.osd_until.is_some_and(|until| now >= until) {
            // A message with actions does not fade while the active pointer
            // is on it (at most `OSD_HOLD_MS`); it goes 2 s after the
            // pointer leaves or rests.
            let hover = matches!(
                shell.get_property("osd-hover"),
                Ok(slint_interpreter::Value::Bool(true))
            );
            let (actions, idle) = (self.osd_actions.is_some(), self.policy.idle(now));
            match osd_hold(now, self.osd_shown_at, actions, hover, idle) {
                Some(until) => self.osd_until = Some(until),
                None => {
                    let reason = osd_hide_reason(now, self.osd_shown_at, actions, hover, idle);
                    self.hide_osd(reason);
                }
            }
        }
        if self.osd_clear_at.is_some_and(|at| now >= at) {
            self.clear_osd_titles();
        }
        let hover = matches!(
            shell.get_property("lead-strip-hover"),
            Ok(slint_interpreter::Value::Bool(true))
        );
        self.lead_strip_tick(now, hover);
        self.review_tick(now);
        // The core's per-tick part (plan step S2f(1)): the fullscreen
        // commands' states, then the backdrop's cover art. The latter ran
        // a few lines further down before, after the layout settled and
        // the shell's sizes were read; neither reads or writes anything of
        // the core, and the cover-art command is still the tick's first
        // command to the playback worker.
        // Only when it changes something in the core (plan step S3a(2),
        // `TickFacts`): the fullscreen commands' state, or the cover art.
        let backdrop = self
            .mounts
            .values()
            .any(|mount| mount.spec.slot == composition::Slot::Backdrop);
        if self.tick_facts.fullscreen_checked != Some(fullscreen)
            || self.tick_facts.cover_art_off != backdrop
        {
            self.ui_report(UiReport::Input(super::messages::UiInput::WindowTick {
                fullscreen,
            }));
        }
        // The sidebar and plugin panels show and hide `if` elements.
        view::settle_layout(shell.window());
        let number = |name: &str| match shell.get_property(name) {
            Ok(slint_interpreter::Value::Number(n)) => n,
            _ => 0.,
        };
        let viewport = window_state::Viewport {
            width: number("logical-width"),
            height: number("logical-height"),
        };
        let video = (number("video-width"), number("video-height"));
        let scale = f64::from(shell.window().scale_factor());
        let presentation = &self.playback.render.presentation;
        presentation.sample(Instant::now());
        if let Some(log) = self.frame_log.as_mut() {
            let ((mut produced, mut shown), mut size) =
                (self.playback.frame.counts(), self.shown_size);
            if let Some(gpu) = self.playback.render.gpu() {
                (produced, shown) = (produced + gpu.frames(), shown + gpu.shown());
                size = gpu.size().or(size);
            }
            let (draws, presented) = presentation.counts();
            let counts = render_target::LogCounts {
                produced,
                shown,
                draws,
                presented,
            };
            let refresh = || platform::window_refresh(shell.window());
            if let Some(line) = log.line(counts, presentation, refresh, size, Instant::now()) {
                diag!(
                    "{line}{}{}{}{}",
                    self.playback.frame.stages.text(),
                    frame_pacing::log_text(),
                    self.playback
                        .render
                        .gpu()
                        .map_or_else(String::new, |gpu| gpu.log_text()),
                    self.video_texture
                        .borrow()
                        .as_ref()
                        .map_or_else(String::new, |feed| feed.take_upload_text())
                );
            }
        }
        self.apply_on_top();
        self.click_tick((number("pointer-x"), number("pointer-y")));
        if self.measured_shell != Some(self.shell_generation)
            && (viewport.width <= 0. || viewport.height <= 0.)
        {
            self.follow_video_area(&shell, fullscreen);
            return;
        }
        // IA-CORE-03: the normal frame and whether the window is maximized;
        // fullscreen keeps what was under it.
        if !self.headless && !placing {
            let minimized = shell.window().is_minimized();
            match record(fullscreen, maximized, minimized) {
                Record::Normal => {
                    self.remember_window(&shell);
                    self.remember_maximized(false, shell.window());
                }
                Record::Maximized => self.remember_maximized(true, shell.window()),
                Record::Nothing => {}
            }
        }
        // G-04 / G-01: where the pointer is. A hover counts only while its
        // panel is showing (Slint keeps `has-hover` until the pointer moves).
        let flag = |name: &str| matches!(shell.get_property(name), Ok(SValue::Bool(true)));
        let bottom_hover = flag("bottom-hover") && flag("bottom-visible");
        self.policy
            .set_hover(window_state::Slot::Bottom, bottom_hover);
        self.policy.set_hover(
            window_state::Slot::Sidebar,
            flag("sidebar-hover") && self.columns[Column::Sidebar.index()].popped,
        );
        self.policy.set_hover(
            window_state::Slot::Adjust,
            flag("adjust-hover") && self.columns[Column::Adjust.index()].popped,
        );
        // FS-BAR-1: the fullscreen bar shows only while the pointer is in
        // its band (the bar's laid-out height, also while it is hidden).
        let over_video = flag("video-hover").then(|| (number("pointer-x"), number("pointer-y")));
        self.policy.bottom_band(
            bottom_hover,
            over_video,
            viewport,
            number("bottom-band-height"),
            now,
        );
        // The title strip's reveal zone, from the window's own pointer (the
        // winit hook), wherever it is: over the video, the strip; in
        // fullscreen only left of the popped-out columns (G-19), as the
        // strip ends there.
        let at_edge = self
            .input
            .borrow()
            .pointer
            .is_some_and(|(generation, point)| {
                generation == self.shell_generation
                    && self
                        .policy
                        .at_title_edge(point.x, point.y, scale, viewport.width)
            });
        if let Some((x, _)) = over_video {
            // The top-right corner reveals the title strip, not the sidebar.
            if !at_edge {
                self.policy.pointer(x, viewport.width, now);
            }
        } else if bottom_hover {
            // The bar lies left of the popped-out sidebar.
            self.policy.pointer(0., viewport.width, now);
        }
        self.policy.tick(now);
        self.title_strip_tick(&shell, fullscreen, at_edge, now);
        self.sync_tabs(&shell);
        let mut columns_seen = (None, None);
        // The pointer's auto-hide below reads the interface's copy of the
        // window settings (plan step S2c(7)).
        self.sync_window_settings();
        let result = (|| -> Result<Value> {
            let snapshot = self.policy.evaluate(viewport, now)?;
            columns_seen = (snapshot.sidebar, snapshot.adjust);
            shell.set_property("host-fullscreen", fullscreen.into())?;
            shell.set_property(
                "menu-open",
                (self.menu_open && self.menu_generation == self.shell_generation).into(),
            )?;
            let bottom = snapshot.bottom.is_some_and(|s| s.effective);
            shell.set_property("bottom-visible", bottom.into())?;
            // Slint 1.18 drops the focus of an element that becomes invisible
            // (#11079), and then no key reaches the bindings: hiding the bar
            // gives the focus back to the video, as collapsing the sidebar does.
            if self.bottom_shown && !bottom && !flag("canvas-focused") {
                let _ = shell.invoke("focus-video", &[]);
            }
            self.bottom_shown = bottom;
            let sidebar = snapshot.sidebar.filter(|s| !s.detached);
            shell.set_property(
                "sidebar-visible",
                sidebar.is_some_and(|s| s.effective && !s.overlay).into(),
            )?;
            // G-01: the fullscreen overlay exists while attached in
            // fullscreen, and slides out while effective.
            shell.set_property("sidebar-overlay", sidebar.is_some_and(|s| s.overlay).into())?;
            let popped = sidebar.is_some_and(|s| s.overlay && s.effective);
            shell.set_property("sidebar-popped", popped.into())?;
            let state = &mut self.columns[Column::Sidebar.index()];
            if state.popped && !popped {
                let _ = shell.invoke("focus-video", &[]);
            }
            state.popped = popped;
            // The adjust column: docked, over the video of a narrow window,
            // or in fullscreen an overlay that exists collapsed too, so it
            // can slide out.
            let adjust = snapshot.adjust;
            let docked = adjust.is_some_and(|a| a.effective && !a.overlay);
            shell.set_property("adjust-visible", docked.into())?;
            shell.set_property(
                "adjust-overlay",
                adjust
                    .is_some_and(|a| a.overlay && (fullscreen || a.effective))
                    .into(),
            )?;
            let popped = adjust.is_some_and(|a| a.overlay && a.effective);
            shell.set_property("adjust-popped", popped.into())?;
            let state = &mut self.columns[Column::Adjust.index()];
            // Hidden, its panels' focus goes; the keys go back to the video
            // (Slint #11079, as for the bar and the sidebar).
            if state.shown && !(popped || docked) && !flag("canvas-focused") {
                let _ = shell.invoke("focus-video", &[]);
            }
            state.popped = popped;
            state.shown = popped || docked;
            let playing = self.source["phase"] == "ready" && self.source["paused"] == false;
            // UI-SHELL-09: in fullscreen the pointer hides while playing and
            // idle (3 s without motion or keys, not over the bar or in its
            // band, no menu, dialog or bar lock); FS-BAR-1 decoupled it from
            // the bar. `setCursorAutoHide("playing")`: in a window too, while
            // it has focus.
            // Never while the pointer is at the top edge or over the title strip.
            let idle = self.policy.idle(now) && !self.title_strip.holding();
            let windowed = self.cursor_playing && idle && native.is_some_and(|facts| facts.active);
            shell.set_property(
                "cursor-hidden",
                (playing && ((fullscreen && idle) || windowed)).into(),
            )?;
            Ok(
                json!({"shellGeneration":self.shell_generation,"fullscreen":fullscreen,"maximized":maximized,"logicalWidth":viewport.width,"logicalHeight":viewport.height,"videoArea":{"width":video.0,"height":video.1},"menuOpen":self.menu_open,"dialogOpen":self.view.dialog_busy,"nativeActive":native.map(|facts|facts.active),"nativeUnavailable":self.native_unavailable,"slots":snapshot,"backdrop":self.backdrop_state(),"pictureInPicture":self.pip_shown()}),
            )
        })();
        // The slots' containers show their panels (a column opened, a tab
        // switched): before the video area is measured.
        self.sync_panels();
        // The render size from the layout this tick leaves, after the bar,
        // the columns and fullscreen above changed it (read before them, a
        // toggled column reached the renderer a tick later).
        let video = self.follow_video_area(&shell, fullscreen);
        // The core answers the `window.setVideoArea` requests this layout
        // shows, or whose second is up (plan step S2d).
        // Only while a reply waits (plan step S3a(2), `TickFacts`): with
        // none the core's side does nothing. Plan step S3a(3): also in the
        // tick after the interface fitted an area itself, before the core's
        // copy says so.
        if std::mem::take(&mut self.area_fitted_sent) || self.tick_facts.area_waiting {
            self.ui_report(UiReport::VideoArea { size: video, now });
        }
        self.bar_tick(&shell, columns_seen);
        match result {
            Ok(facts) => {
                let detached = facts["slots"]["sidebar"]["effective"] == true
                    && facts["slots"]["sidebar"]["detached"] == true;
                self.sync_floating(detached);
                let changed = facts != self.window_facts;
                if self.facts_quiet {
                    // A batch's own layout pass (`apply_batch`, plan step
                    // S3b): the facts go with its handoff, not as a report of
                    // their own (R13: the state, the reply, the broadcast).
                    if changed {
                        self.measured_shell = Some(self.shell_generation);
                        self.window_facts = facts;
                    }
                } else if changed || self.policy_tabs() != self.tabs_sent {
                    if changed {
                        self.measured_shell = Some(self.shell_generation);
                        self.window_facts = facts.clone();
                    }
                    let report = self.window_facts_report(Some(&shell), facts);
                    // Rule R9: the facts go to the core as a snapshot. Until
                    // plan step S3a it runs on this thread, so the report is
                    // applied here, in place: at the point and in the order
                    // of today's `window.state` broadcast (which the core
                    // sends only when the facts changed, not for the tabs
                    // alone).
                    self.ui_report(UiReport::WindowFacts(Box::new(report)));
                }
            }
            // The core writes the line (plan step S2f(1)).
            Err(error) => self.report_line(super::messages::PluginLine::HostError(
                json!({"code":"window-policy","message":error.to_string()}),
            )),
        }
    }
    /// The UI's facts value `facts` as the core receives it (rule R9),
    /// with the next `seq` of the UI's one counter. Besides the facts
    /// themselves it carries what later steps read on the core (plan S2c
    /// (5), S2d): the shell's generation, whether the shell has the menu
    /// origin, picture-in-picture as `facts` shows it, and the columns' tab
    /// order and bottom panel (`PanelTabs`, read on the core since plan
    /// step S2c(5)). Also the R13 handoff of a mount batch and of
    /// `layout.set` (`Host::facts_handoff`), and the tabs alone
    /// (`report_tabs`). Without a shell: no generation, no menu origin.
    pub(super) fn window_facts_report(
        &mut self,
        shell: Option<&slint_interpreter::ComponentInstance>,
        facts: Value,
    ) -> WindowFacts {
        self.facts_unsettled = true;
        self.facts_seq += 1;
        let pip = &facts["pictureInPicture"];
        let tabs = self.policy_tabs();
        self.tabs_sent = tabs.clone();
        WindowFacts {
            seq: self.facts_seq,
            shell: shell.map(|_| self.shell_generation),
            menu_origin: shell.is_some_and(|shell| {
                shell.get_property("menu-origin-x").is_ok()
                    && shell.get_property("menu-origin-y").is_ok()
            }),
            pip_supported: pip["supported"] == true,
            pip_active: pip["active"] == true,
            sidebar_panels: tabs.sidebar,
            adjust_panels: tabs.adjust,
            bottom_panel: tabs.bottom,
            facts,
        }
    }
    /// The end of the interface's tick, after the window tick (S3a(4) review
    /// F2): when a facts value or a handoff went out since the last one,
    /// the core is told the facts are complete (`UiReport::FactsSettled`),
    /// so it broadcasts `window.state` once for them. On one thread the
    /// core's turn folded them; on two, a turn can fall between a wake's
    /// handoff and the next tick's facts.
    pub(crate) fn facts_settled(&mut self) {
        if std::mem::take(&mut self.facts_unsettled) {
            self.ui_report(UiReport::FactsSettled);
        }
    }
    /// The panel policy's tabs (`state::PanelTabs`).
    pub(crate) fn policy_tabs(&self) -> state::PanelTabs {
        state::PanelTabs {
            bottom: self.policy.bottom(),
            sidebar: self.policy.sidebar_panels(),
            adjust: self.policy.panels(window_state::Slot::Adjust),
        }
    }
    /// The panel policy's tabs changed outside the window tick (a panel
    /// attached, removed, reordered or rekeyed): the interface reports them
    /// to the core at once (rule R9, plan step S2c(5)), with the facts it
    /// last sent, so the core's copy is never behind the policy when it
    /// judges a request. The facts themselves did not change, so the core
    /// broadcasts nothing.
    pub(crate) fn report_tabs(&mut self) {
        if self.policy_tabs() == self.tabs_sent {
            return;
        }
        let shell = self.shell.as_ref().map(ComponentHandle::clone_strong);
        let facts = self.window_facts.clone();
        let report = self.window_facts_report(shell.as_ref(), facts);
        self.ui_report(UiReport::WindowFacts(Box::new(report)));
    }
    /// The interface's facts core code reads, now (design §5.3, group A).
    pub(crate) fn ui_facts_now(&self) -> super::messages::UiFacts {
        let column = |column: Column| {
            let slot = policy_column(column);
            super::messages::ColumnFacts {
                active: self.policy.active(slot),
                wanted: self
                    .policy
                    .column_state(slot)
                    .is_some_and(|(preferred, _)| preferred),
                remembered: self.column_memory(column).active,
            }
        };
        super::messages::UiFacts {
            sheet: self.sheet_fact(),
            options_open: self.settings.window().is_some(),
            columns: Column::ALL.map(column),
            shell: self.shell.as_ref().map(|_| self.shell_generation),
            shell_generation: self.shell_generation,
            no_video: self.no_video,
            osd_buttons: self.osd_actions.as_ref().map(|actions| actions.owner),
            // Plan step S2f(3): what `ui.menu`, `window.state` and the
            // standby records read.
            menu_open: self.menu_open,
            floating: self
                .floating
                .as_ref()
                .map(|floating| floating.owners.clone())
                .unwrap_or_default(),
            views: self.views.keys().map(|(owner, _)| *owner).collect(),
            pip: self.pip_fact(),
            // An `Arc`: the facts are copied at every hand-over.
            displays: Arc::clone(&self.displays),
        }
    }
    /// The displays as the platform reports them, read at start and once a
    /// second after (plan step S3a(2), brief item 6): the interface's fact
    /// `UiFacts::displays`, for where the core cannot read them itself.
    /// That is macOS only (`NSScreen` is main-thread only; on Windows and
    /// Linux the core reads them on any thread), and only from plan step
    /// S3a(3), when the core leaves the main thread; elsewhere nothing is
    /// read, so no platform call is added to the interface's tick.
    pub(crate) fn displays_tick(&mut self) {
        if !cfg!(target_os = "macos")
            || self
                .displays_read
                .is_some_and(|at| at.elapsed() < Duration::from_secs(1))
        {
            return;
        }
        self.displays_read = Some(Instant::now());
        if let Some(displays) = crate::system::displays_here() {
            let displays = crate::system::displays_json(&displays);
            // A new `Arc` only when the list changed, so the facts compare
            // equal by pointer otherwise.
            if *self.displays != displays {
                self.displays = Arc::new(displays);
            }
        }
    }
    /// The interface hands the turn to the core (an event of the core, a
    /// report, the end of a command, the core's steps): its facts go first
    /// when they changed (`UiReport::UiFacts`, last value wins; plan step
    /// S2f(1)), so core code never reads an older copy than the
    /// interface's state.
    pub(crate) fn report_ui_facts(&mut self) {
        let facts = self.ui_facts_now();
        if self.ui_facts_sent.as_ref() != Some(&facts) {
            self.ui_facts_sent = Some(facts.clone());
            // Numbered from the interface's one counter, the window facts'
            // (R13, plan step S3a(3)): the core applies only a newer value.
            self.facts_seq += 1;
            let seq = self.facts_seq;
            self.ui_report(UiReport::UiFacts(seq, Box::new(facts)));
        }
    }
    /// A report of the UI reaches the core (rule R3): the interface's facts
    /// first, then the report, into the core's one event queue (plan step
    /// S3a(3)). The core handles both in its next turn; what it issues for
    /// them reaches the interface through the core→UI queue.
    pub(crate) fn ui_report(&mut self, report: UiReport) {
        // Plan step S2f(1): the interface's facts reach the core before
        // anything the core does for this report reads them.
        // (Not for a shown frame: its handling reads none of them.)
        // (Nor for what the interface did in place of the core before plan
        // step S3a(1): `UiInput::reads_no_facts`.)
        let quiet = matches!(&report, UiReport::Input(input) if input.reads_no_facts());
        if !quiet
            && !matches!(
                report,
                UiReport::UiFacts(..) | UiReport::FrameShown(_) | UiReport::FactsSettled
            )
        {
            self.report_ui_facts();
        }
        self.send_report(report);
    }
}
impl Core {
    /// The core's side of a report of the interface (rule R3; plan step
    /// S2f(3)): handled in place where the interface sends it
    /// (`Host::ui_report`), which then drains what it issued. Plan step
    /// S2c(1): the window facts; S2c(3): the mount reports and the
    /// `ui.setMount` result (host/mounts.rs); S2c(4): the `settings.set` and
    /// `settings.show` results; S2c(5): the tabs with the facts,
    /// `layout.set`'s result, a sheet's confirmation and a confirmation that
    /// failed to show, and where the user acted (`Acted`); S2c(7): the
    /// interface's part of the state file (`Remembered`) and a complete
    /// file drop (`Drop`); S2d(1): the view requests' and
    /// picture-in-picture's results (`Answered`), and the video area
    /// (`AreaFitted`, `VideoArea`); S2f(1): the core's part of the UI's
    /// events (`Event`, `Input`) and the interface's facts (`UiFacts`).
    pub(crate) fn report(&mut self, report: UiReport) {
        // Main broadcast `window.state` at the facts report itself, so it
        // preceded every line of a later report (R13's `layout.set`
        // exception: its facts report, then its reply). Only a run of facts
        // reports is folded (S3a(3) re-review B1): the pending broadcast
        // goes before a report that writes a line.
        if self.report_writes_lines(&report) {
            self.window_state_out();
        }
        match report {
            // Only a newer value (plan step S3a(3); one queue keeps them in
            // order, so this guards the rule rather than a known overtaking).
            UiReport::UiFacts(seq, facts) => {
                if seq > self.ui_facts_seq {
                    self.ui_facts_seq = seq;
                    self.ui_facts = *facts;
                }
            }
            // Plan step S3a(3): the interface applied the queue up to here.
            UiReport::Applied(seq) => self.applied(seq),
            // Plan step S2f(2): a video frame was shown (`power_tick`).
            UiReport::FrameShown(at) => self.last_frame = Some(at),
            // S3a(4) review F2: the interface's facts of its tick are in.
            UiReport::FactsSettled => {
                self.window_state_out();
                self.facts_events();
            }
            UiReport::WindowFacts(facts) => {
                // A value older than the one applied is skipped (module
                // `messages`: a coalesced snapshot can overtake a handoff).
                // `window.state` goes from the facts as they stand after the
                // turn's reports (`window_state_out`).
                self.apply_facts(*facts);
            }
            UiReport::MountPreparing(changes) => self.mounts_preparing(changes),
            UiReport::MountApplied(applied) => self.mounts_applied(applied),
            // R13: the handoff first, then the reply.
            UiReport::Answered {
                reply,
                result,
                handoff,
                confirm_failed,
            } => {
                if let Some(facts) = handoff {
                    self.apply_facts(*facts);
                }
                (self.dialog_busy, self.confirm_open) =
                    dialog_flags_after((self.dialog_busy, self.confirm_open), confirm_failed);
                self.respond(reply, result);
            }
            UiReport::Acted { owner, origin } => self.act(owner, origin),
            // Plan step S2c(7): the interface's part of the state file, and
            // a complete file drop.
            UiReport::Remembered { state, at } => self.remember(*state, at),
            UiReport::Drop(drop) => self.deliver_drop(drop),
            // Plan step S2d(1): `window.setVideoArea` fitted, and the size
            // the layout shows.
            UiReport::AreaFitted {
                reply,
                video,
                result,
            } => self.area_fitted(reply, video, result),
            UiReport::VideoArea { size, now } => self.answer_video_area(size, now),
            // Plan step S2d(2): the change the batching window holds.
            UiReport::Batching(held) => self.batching(held),
            // Plan step S2f(1): the core's part of the UI's events.
            UiReport::Event(event) => self.core_ui_event(event),
            UiReport::Input(input) => self.core_input(input),
            _ => unreachable!("not reported until plan step S2f or S3a"),
        }
    }
}
impl Host {
    /// The fullscreen title strip (`title-strip.slint`): it applies to the
    /// fullscreen main window where the system shows no title bar there
    /// (`platform::FULLSCREEN_TITLE_STRIP`), not in picture-in-picture; it
    /// shows while the pointer is at the top edge (`at_edge`, the window's
    /// pointer; not while a menu is open) or over it
    /// (`window_state::TitleStrip`). Properties are written only when they
    /// change, and the tooltip keys only as it comes out: nothing per
    /// pointer move.
    fn title_strip_tick(
        &mut self,
        shell: &slint_interpreter::ComponentInstance,
        fullscreen: bool,
        at_edge: bool,
        now: u64,
    ) {
        let flag = |name: &str| matches!(shell.get_property(name), Ok(SValue::Bool(true)));
        let set = |name: &str, value: SValue| {
            if shell.get_property(name).ok().as_ref() != Some(&value)
                && let Err(error) = shell.set_property(name, value)
            {
                diag!("host.error title strip {name}: {error}");
            }
        };
        let eligible =
            platform::FULLSCREEN_TITLE_STRIP && fullscreen && !flag("picture-in-picture");
        let before = flag("title-strip-shown");
        let shown = self.title_strip.update(
            eligible,
            at_edge && !self.menu_open,
            flag("title-strip-hover"),
            now,
        );
        if shown && !before {
            // Exit Fullscreen's own key, else Toggle Fullscreen's (Esc).
            let (leave, close) = {
                let input = self.input.borrow();
                (
                    input
                        .table
                        .label(bindings::HOST, "exit-fullscreen")
                        .or_else(|| input.table.label(bindings::HOST, "fullscreen")),
                    input.table.label(bindings::HOST, "quit"),
                )
            };
            set(
                "title-strip-exit-key",
                SValue::String(leave.unwrap_or_default().into()),
            );
            set(
                "title-strip-close-key",
                SValue::String(close.unwrap_or_default().into()),
            );
        }
        set("title-strip-enabled", eligible.into());
        set("title-strip-shown", shown.into());
    }
    /// A title strip button: Minimize, Exit Fullscreen (the
    /// `exit-fullscreen` command) and Close (the window close button: Quit).
    pub(crate) fn title_strip_action(&mut self, action: &str) {
        self.policy.activity(self.now_ms());
        match action {
            "minimize" => {
                if let Some(shell) = &self.shell {
                    platform::minimize_window(shell.window());
                }
            }
            // The host's commands are the core's (plan step S2f(1)).
            "exit-fullscreen" => self.ui_report(UiReport::Input(
                super::messages::UiInput::HostCommand("exit-fullscreen"),
            )),
            "close" => self.ui_report(UiReport::Input(super::messages::UiInput::HostCommand(
                "quit",
            ))),
            _ => {}
        }
    }
    /// Record the main window frame (logical px) for the next launch.
    pub(crate) fn remember_window(&mut self, shell: &slint_interpreter::ComponentInstance) {
        let window = shell.window();
        let scale = window.scale_factor() as f64;
        let (size, position) = (window.size(), window.position());
        if size.width == 0 || size.height == 0 || scale <= 0. {
            return;
        }
        let frame = ui_state::Frame {
            x: position.x as f64 / scale,
            y: position.y as f64 / scale,
            width: size.width as f64 / scale,
            height: size.height as f64 / scale,
        };
        if self.remembered.window != Some(frame) {
            self.remembered.window = Some(frame);
            self.remember(self.now_ms());
        }
    }
    /// Record whether the main window is maximized and, where the system
    /// gives it (Windows), its normal frame in desktop pixels, also while
    /// maximized, for the next launch.
    fn remember_maximized(&mut self, maximized: bool, window: &slint::Window) {
        let physical = platform::normal_frame(window).or(self.remembered.window_physical);
        let state = &mut self.remembered;
        if state.window_maximized != maximized || state.window_physical != physical {
            state.window_maximized = maximized;
            state.window_physical = physical;
            self.remember(self.now_ms());
        }
    }
    /// The interface's part of the state file changed at `now`: the core,
    /// the file's one writer, takes it whole (plan step S2c(7)), in place
    /// at the point where the interface marked the file due before.
    pub(crate) fn remember(&mut self, now: u64) {
        let state = Box::new(self.remembered.clone());
        self.ui_report(UiReport::Remembered { state, at: now });
    }
    /// The slot's remembered state (defaults before anything was saved).
    pub(crate) fn sidebar_slot(&self) -> ui_state::SidebarSlot {
        self.remembered.sidebar_slot.clone().unwrap_or_default()
    }
    /// The adjust column's remembered state (defaults: closed, 317 wide).
    pub(crate) fn adjust_slot(&self) -> ui_state::AdjustSlot {
        self.remembered.adjust_slot.clone().unwrap_or_default()
    }
    /// What a column remembers across launches: shown, floating (the
    /// sidebar only), its current tab and its tab order.
    pub(crate) fn column_memory(&self, column: Column) -> ColumnMemory {
        match column {
            Column::Sidebar => {
                let slot = self.sidebar_slot();
                ColumnMemory {
                    visible: slot.visible,
                    detached: slot.detached,
                    active: slot.active,
                    order: slot.order,
                }
            }
            Column::Adjust => {
                let slot = self.adjust_slot();
                ColumnMemory {
                    visible: slot.visible,
                    detached: false,
                    active: slot.active,
                    order: slot.order,
                }
            }
        }
    }
    /// Keep the sidebar slot's persisted state current: shown, floating, the
    /// current tab and the tab order (`remember_column`).
    pub(crate) fn remember_sidebar(&mut self, chosen: bool) {
        self.remember_column(Column::Sidebar, chosen);
    }
    /// Keep a column's persisted state current: shown, floating (the
    /// sidebar), the current tab and the tab order. `chosen`: the current
    /// tab was just chosen (a click, `layout.set` `active`), so it is
    /// remembered even over one not mounted yet.
    pub(crate) fn remember_column(&mut self, column: Column, chosen: bool) {
        let slot_of = policy_column(column);
        let Some((visible, detached)) = self.policy.column_state(slot_of) else {
            return;
        };
        let mut memory = self.column_memory(column);
        memory.visible = visible;
        memory.detached = detached;
        // A remembered tab whose plugin has not mounted (yet: plugins start
        // one after another) stays remembered, so it is current again once
        // it does.
        let manifests = self
            .policy
            .panels(slot_of)
            .iter()
            .filter_map(|owner| self.mounts.get(owner).map(|m| m.manifest.clone()))
            .collect::<Vec<_>>();
        let waiting = memory
            .active
            .as_ref()
            .is_some_and(|active| !manifests.contains(active));
        if chosen || !waiting {
            memory.active = self
                .policy
                .active(slot_of)
                .and_then(|owner| self.mounts.get(&owner))
                .map(|m| m.manifest.clone());
        }
        let current = manifests.iter().map(String::as_str).collect::<Vec<_>>();
        let now = self.now_ms();
        match column {
            Column::Sidebar => {
                let mut slot = self.sidebar_slot();
                slot.visible = memory.visible;
                slot.detached = memory.detached;
                slot.active = memory.active;
                for manifest in &current {
                    slot.remember_among(manifest, &current);
                }
                if self.remembered.sidebar_slot.as_ref() != Some(&slot) {
                    self.remembered.sidebar_slot = Some(slot);
                    self.remember(now);
                }
            }
            Column::Adjust => {
                let mut slot = self.adjust_slot();
                slot.visible = memory.visible;
                slot.active = memory.active;
                for manifest in &current {
                    slot.remember_among(manifest, &current);
                }
                if self.remembered.adjust_slot.as_ref() != Some(&slot) {
                    self.remembered.adjust_slot = Some(slot);
                    self.remember(now);
                }
            }
        }
    }
    /// Hide the whole sidebar (the floating window closed).
    pub(crate) fn close_sidebar(&mut self) {
        if let Some(owner) = self.policy.sidebar_active() {
            let now = self.now_ms();
            let _ = self
                .policy
                .set_preferred(window_state::Slot::Sidebar, owner, false, now);
            self.remember_sidebar(false);
        }
    }
    /// A column's panels in tab order (`sidebar_tabs::order`): its first
    /// tabs (the playlist; Picture, Audio, Subtitles, Playback), the other
    /// built-in plugins', then as remembered, new ones last in mount order.
    pub(crate) fn tab_order(&self, column: Column, mounts: &BTreeMap<u64, Mount>) -> Vec<u64> {
        let tabs = mounts
            .values()
            .filter(|m| m.spec.slot == column.slot())
            .map(|m| sidebar_tabs::Tab {
                owner: m.spec.owner,
                manifest: &m.manifest,
                builtin: m.builtin,
            })
            .collect::<Vec<_>>();
        sidebar_tabs::order(column, &tabs, &self.column_memory(column).order)
    }
    /// What a column's current tab needs: a placeholder's
    /// plugin is woken once (its activation mounts the panel again). A
    /// running plugin's panel needs nothing here: it compiles on its own
    /// when it is first shown (`sync_panels`).
    fn tab_demand(&mut self, column: Column, active: Option<u64>) {
        let index = column.index();
        let Some(owner) = active else {
            self.columns[index].woken = None;
            return;
        };
        let Some(mount) = self.mounts.get(&owner) else {
            return;
        };
        if mount.spec.slot != column.slot() {
            return;
        }
        // Its running plugin is kept up while the tab is current (declared
        // work, `Busy::ShownTab`), also when it woke under a new owner after
        // the tab was shown: registered here, every tick, not only on a change.
        // Both are the core's (plan step S2f(1)): reported.
        let plugin = mount.plugin;
        if !mount.recorded {
            // Unless its work has the shown tab already, where the core's
            // side does nothing (plan step S3a(2), `TickFacts`).
            if !self.tick_facts.shown_tab.contains(&plugin) {
                self.ui_report(UiReport::Input(super::messages::UiInput::TabWork(plugin)));
            }
            self.columns[index].woken = None;
        } else if self.columns[index].woken != Some(owner) {
            self.columns[index].woken = Some(owner);
            diag!(
                "{}: tab of {} shown, waking it",
                column.prefix(),
                mount.manifest
            );
            self.ui_report(UiReport::Input(super::messages::UiInput::TabShown(plugin)));
        }
    }
    /// The current tabs everywhere they matter: the panel keys' owners, the
    /// shell's and the floating window's `<column>-active` (and the floating
    /// window's title), the keys under the adjust column's tabs (the panels
    /// themselves: `sync_panels`). A tab that
    /// changed without a click on the strip (a plugin, the current panel
    /// removed) hands the keys back to the video if they were in the column:
    /// the panel that had them is gone.
    pub(crate) fn sync_tabs(&mut self, shell: &slint_interpreter::ComponentInstance) {
        for column in Column::ALL {
            self.sync_column(shell, column);
        }
    }
    fn sync_column(&mut self, shell: &slint_interpreter::ComponentInstance, column: Column) {
        let index = column.index();
        let p = column.prefix();
        let tabs = self.policy.panels(policy_column(column));
        let active = self.policy.active(policy_column(column));
        // What the host acts on: none while the column waits for its
        // remembered tab at start-up (`current_tab`).
        let current = self.current_tab(column);
        match column {
            Column::Sidebar => self.input.borrow_mut().sidebar = current.map(panel_plugin),
            Column::Adjust => self.input.borrow_mut().adjust = current.map(panel_plugin),
        }
        // Each window indexes its own tab order; a tab it does not have yet
        // (or any more) leaves it as it is until it is rebuilt.
        let active_name = format!("{p}-active");
        let set_index = |window: &slint_interpreter::ComponentInstance, order: &[u64]| {
            let Some(index) = active.and_then(|owner| order.iter().position(|&o| o == owner))
            else {
                return;
            };
            let index = index as f64;
            if !matches!(window.get_property(&active_name), Ok(SValue::Number(n)) if n == index) {
                let _ = window.set_property(&active_name, SValue::Number(index));
            }
        };
        set_index(shell, &self.columns[index].tabs);
        if column == Column::Sidebar
            && let Some(floating) = &self.floating
        {
            set_index(&floating.instance, &floating.owners);
            if let Some(mount) = active.and_then(|owner| self.mounts.get(&owner)) {
                let title = SValue::String(mount.title.as_str().into());
                if floating.instance.get_property("panel-title").ok().as_ref() != Some(&title) {
                    let _ = floating.instance.set_property("panel-title", title);
                }
            }
        }
        if column == Column::Adjust {
            self.tab_keys(shell, column);
        }
        let state = &mut self.columns[index];
        if state.active != current {
            let canvas = matches!(shell.get_property("canvas-focused"), Ok(SValue::Bool(true)));
            let more = tabs.len() > 1 || column.always_tabbed();
            if state.active.is_some() && !state.tab_clicked && !canvas && more {
                let _ = shell.invoke("focus-video", &[]);
            }
            state.active = current;
        }
        state.tab_clicked = false;
        // The adjust column's current tab is shown, and needs its panel and
        // its plugin, only while the column is wanted shown.
        let wanted = self
            .policy
            .column_state(policy_column(column))
            .is_some_and(|(preferred, _)| preferred);
        if column == Column::Adjust && !wanted {
            self.columns[index].woken = None;
            return;
        }
        self.tab_demand(column, current);
    }
    /// The keys under a column's tabs (the adjust column, menu redesign
    /// §3.3): each tab's command that opens it (`sidebar_tabs::tab_command`)
    /// with its current key, "" for none. Written only when the binding
    /// table, the commands, the shell or the tabs changed.
    fn tab_keys(&mut self, shell: &slint_interpreter::ComponentInstance, column: Column) {
        self.sync_tables();
        let index = column.index();
        let from = (
            self.input.borrow().table.revision(),
            self.registry.revision(),
            self.shell_generation,
            self.columns[index].tabs.clone(),
        );
        if self.columns[index].keys_from.as_ref() == Some(&from) {
            return;
        }
        let keys = self.columns[index]
            .tabs
            .iter()
            .map(|&owner| {
                let plugin = panel_plugin(owner);
                let entries = self.registry.entries_of(plugin);
                sidebar_tabs::tab_command(
                    entries
                        .iter()
                        .map(|entry| entry.declaration.home.as_deref()),
                )
                .and_then(|id| self.input.borrow().table.label(plugin, id))
                .unwrap_or_default()
            })
            .collect::<Vec<_>>();
        if let Ok(value) = ui_values::from_json(&json!(keys)) {
            let _ = shell.set_property(&format!("{}-keys", column.prefix()), value);
        }
        self.columns[index].keys_from = Some(from);
    }
    /// The titles of a column's tabs, in tab order.
    pub(crate) fn tab_titles(&self, owners: &[u64]) -> Result<SValue> {
        let titles = owners
            .iter()
            .filter_map(|owner| self.mounts.get(owner).map(|m| m.title.clone()))
            .collect::<Vec<_>>();
        ui_values::from_json(&json!(titles))
    }
    /// The host's tab strip callbacks of a shell or floating window (the
    /// adjust column's where the window has it: the shell).
    pub(crate) fn bind_tabs(
        &self,
        window: &slint_interpreter::ComponentInstance,
        generation: u64,
    ) -> Result<()> {
        let has_adjust = window
            .definition()
            .callbacks()
            .any(|name| name == "adjust-tab");
        for column in Column::ALL {
            if column == Column::Adjust && !has_adjust {
                continue;
            }
            let p = column.prefix();
            let events = self.events.clone();
            window.set_callback(&format!("{p}-tab"), move |args| {
                if let Some(SValue::Number(index)) = args.first()
                    && *index >= 0.
                {
                    let _ = events.send(Event::Tab(generation, column, *index as usize));
                }
                SValue::Void
            })?;
            let events = self.events.clone();
            window.set_callback(&format!("{p}-overflow"), move |args| {
                if let [SValue::Number(x), SValue::Number(y)] = args {
                    let _ = events.send(Event::TabOverflow(generation, column, *x, *y));
                }
                SValue::Void
            })?;
        }
        let events = self.events.clone();
        window.set_callback("sidebar-detach", move |_| {
            let _ = events.send(Event::SidebarDetach(generation));
            SValue::Void
        })?;
        if has_adjust {
            let events = self.events.clone();
            window.set_callback("adjust-dismiss", move |_| {
                let _ = events.send(Event::AdjustDismiss(generation));
                SValue::Void
            })?;
        }
        Ok(())
    }
    /// Open or close the floating window so it matches the policy; a window
    /// with other panels than the sidebar's now opens again.
    pub(crate) fn sync_floating(&mut self, want: bool) {
        let owners = self.policy.sidebar_panels();
        match (&self.floating, want) {
            (Some(floating), true) if floating.owners == owners => {
                self.remember_floating();
            }
            (None, true) if !owners.is_empty() => {
                if let Err(error) = self.open_floating(&owners) {
                    diag!("floating panel: {error:#}");
                    if let Some(&owner) = owners.first() {
                        for owner in &owners {
                            self.report_line(super::messages::PluginLine::UiError {
                                owner: panel_plugin(*owner),
                                data: json!({"code":"ui-prepare","message":format!("ui-prepare: {error:#}")}),
                            });
                        }
                        let _ = self.policy.set_detached(owner, false);
                        self.remember_sidebar(false);
                    }
                }
            }
            (Some(_), _) => self.close_floating(),
            _ => {}
        }
    }
    /// The floating window with every tab in its strip and the shell's
    /// compiled panels; it opens again when they change.
    pub(crate) fn open_floating(&mut self, owners: &[u64]) -> Result<()> {
        let tabs = owners
            .iter()
            .map(|owner| {
                self.mounts
                    .get(owner)
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("no sidebar mount"))
            })
            .collect::<Result<Vec<_>>>()?;
        let active = self.policy.sidebar_active();
        let title = tabs
            .iter()
            .find(|m| Some(m.spec.owner) == active)
            .unwrap_or(&tabs[0])
            .title
            .clone();
        let tabbed = tabs.len() > 1;
        self.next_shell_generation += 1;
        let generation = self.next_shell_generation;
        // The window is compiled once a run; the current tab's panel is
        // shown in its container (`ui/panels.rs`) before it opens.
        let instance = composition::floating()?;
        instance.set_property("panel-title", SValue::String(title.as_str().into()))?;
        instance.set_property("sidebar-tabbed", tabbed.into())?;
        instance.set_property("sidebar-titles", self.tab_titles(owners)?)?;
        if let Some(index) = active.and_then(|a| owners.iter().position(|&o| o == a)) {
            instance.set_property("sidebar-active", SValue::Number(index as f64))?;
        }
        self.bind_menu(&instance, generation, false)?;
        self.observe_keys(&instance, generation);
        self.bind_keys(&instance, generation)?;
        view::bind_focus(&instance)?;
        self.bind_tabs(&instance, generation)?;
        let events = self.events.clone();
        instance.window().on_close_requested(move || {
            let _ = events.send(Event::FloatingClosed(generation));
            slint::CloseRequestResponse::KeepWindowShown
        });
        let frame = self.sidebar_slot().floating.unwrap_or(ui_state::Frame {
            x: 438.,
            y: 100.,
            width: 300.,
            height: 408.,
        });
        instance.window().set_size(slint::LogicalSize::new(
            frame.width.max(300.) as f32,
            frame.height.max(250.) as f32,
        ));
        self.theme_view(&instance);
        if self.show_panel(&instance, generation, composition::Slot::Sidebar, active) {
            view::settle_layout(instance.window());
        }
        let before = platform::capture_windows().ok();
        self.placements.show_at(
            &instance,
            slint::LogicalPosition::new(frame.x as f32, frame.y as f32),
        )?;
        platform::shown(&instance);
        let native = before.and_then(|before| platform::associate_new(&before).ok());
        self.floating = Some(Floating {
            instance,
            owners: owners.to_vec(),
            generation,
            native,
        });
        // A tab still waiting for its plugin's restart (`panel_restart.rs`).
        self.sync_restart_lines();
        Ok(())
    }
    pub(crate) fn remember_floating(&mut self) {
        let Some(floating) = &self.floating else {
            return;
        };
        let window = floating.instance.window();
        let scale = window.scale_factor() as f64;
        let (size, position) = (window.size(), window.position());
        if size.width == 0 || scale <= 0. {
            return;
        }
        let frame = ui_state::Frame {
            x: position.x as f64 / scale,
            y: position.y as f64 / scale,
            width: size.width as f64 / scale,
            height: size.height as f64 / scale,
        };
        let mut slot = self.sidebar_slot();
        if slot.floating != Some(frame) {
            slot.floating = Some(frame);
            self.remembered.sidebar_slot = Some(slot);
            self.remember(self.now_ms());
        }
    }
    pub(crate) fn close_floating(&mut self) {
        if let Some(floating) = self.floating.take() {
            if self.menu_open && self.menu_generation == floating.generation {
                self.menu_open = false;
                self.menu_path.clear();
                self.menu_scroll.clear();
                self.menu_aim.clear();
                self.menu_mode = MenuMode::Main;
            }
            let _ = floating.instance.hide();
        }
    }
    /// Quitting: every window but the main one goes away now, before the
    /// plugins and the backend are torn down (a shown Slint window keeps
    /// itself alive until hidden, so dropping it is not enough).
    pub(crate) fn close_secondary_windows(&mut self) {
        self.close_floating();
        for view in std::mem::take(&mut self.views).into_values() {
            let _ = view.instance.hide();
        }
        if let Some(window) = self.settings.window() {
            let _ = window.hide();
        }
    }
    /// Shell or floating window generation still alive.
    pub(crate) fn window_generation_live(&self, generation: u64) -> bool {
        generation == self.shell_generation
            || self
                .floating
                .as_ref()
                .is_some_and(|f| f.generation == generation)
    }
    pub(crate) fn window_for(
        &self,
        generation: u64,
    ) -> Option<&slint_interpreter::ComponentInstance> {
        if generation == self.shell_generation {
            self.shell.as_ref()
        } else {
            self.floating
                .as_ref()
                .filter(|f| f.generation == generation)
                .map(|f| &f.instance)
        }
    }
}
impl Core {
    /// A column's current tab (`Host::current_tab`), judged from the
    /// interface's facts and the core's mounts and start-up record: none
    /// while the column waits for its remembered tab at start-up.
    pub(crate) fn current_tab(&self, column: Column) -> Option<u64> {
        let facts = &self.ui_facts.columns[column.index()];
        let awaits = crate::ui::sidebar_tabs::awaits_remembered(
            self.startup_panels,
            facts.remembered.as_deref(),
            facts
                .active
                .and_then(|active| self.mounts.get(&active))
                .map(|mount| mount.manifest.as_str()),
            self.mounts
                .values()
                .filter(|mount| mount.spec.slot == column.slot())
                .map(|mount| mount.manifest.as_str()),
        );
        if awaits { None } else { facts.active }
    }
    /// The approval sheet waits for the user's answer (`Host::sheet_waiting`
    /// from the core's copy): a confirmation always, a plan while its run
    /// waits.
    pub(crate) fn sheet_waiting(&self) -> bool {
        // A confirmation or sheet issued and not yet shown counts (S3a(3)
        // review B3: the interface's facts say it a turn later).
        self.in_flight(super::outbox::Mark::Ask)
            || self.in_flight(super::outbox::Mark::Review)
            || self.ui_facts.sheet.is_some_and(|sheet| {
                sheet.confirm
                    || self.command_runs.waiting(&Reply {
                        owner: sheet.owner,
                        id: sheet.id,
                    })
            })
    }
    /// A confirmation waits on the sheet: as a native dialog open, its wait
    /// keeps the plugins running (`Busy::Dialog`). One issued and not yet
    /// shown counts (S3a(3) review B3).
    pub(crate) fn confirm_waiting(&self) -> bool {
        self.in_flight(super::outbox::Mark::Ask)
            || self.ui_facts.sheet.is_some_and(|sheet| sheet.confirm)
    }
    /// Window facts (`UiReport::WindowFacts`, or the handoff of
    /// `UiReport::Answered` and `UiReport::MountApplied`) reach the core's
    /// copy when newer than the last applied (module `messages`), with the
    /// panel tabs. `window.state` goes out once for the turn's reports
    /// (`window_state_out`; after the reply, for a handoff).
    pub(crate) fn apply_facts(&mut self, facts: WindowFacts) {
        if !facts.newer_than(self.window_facts_seq) {
            return;
        }
        let WindowFacts {
            seq,
            facts,
            sidebar_panels,
            adjust_panels,
            bottom_panel,
            ..
        } = facts;
        self.window_facts_seq = Some(seq);
        self.panel_tabs = state::PanelTabs {
            bottom: bottom_panel,
            sidebar: sidebar_panels,
            adjust: adjust_panels,
        };
        self.window_facts = facts;
    }
    /// Whether handling `report` may write a plugin line (a reply, an
    /// event, a broadcast): all but the facts, the frame and the state file,
    /// and an `Applied` that releases no waiting reply.
    fn report_writes_lines(&self, report: &UiReport) -> bool {
        match report {
            UiReport::UiFacts(..)
            | UiReport::WindowFacts(_)
            | UiReport::FrameShown(_)
            | UiReport::FactsSettled
            | UiReport::Remembered { .. } => false,
            UiReport::Applied(seq) => self
                .outbox
                .waiting
                .front()
                .is_some_and(|(after, _)| after <= seq),
            _ => true,
        }
    }
    /// `window.state` from the window facts as they stand after the reports
    /// the core handled (S3a(3) verification): once, when they differ from
    /// the facts it last broadcast. Before S3a(3) the interface's facts of
    /// one tick reached the core as one value, so a run of reports in one
    /// turn (a handoff, then the tick's facts) broadcasts the final state
    /// once, not each in-between state. The core's conditions and triggers
    /// are evaluated first (`broadcast`); a value with only the tabs changed
    /// broadcasts nothing. Called before a report that writes a line
    /// (`report_writes_lines`, re-review B1), at the interface's
    /// `UiReport::FactsSettled` (S3a(4) review F2), and at quit
    /// (`quit_reports`); not at the end of a drain or a turn, which on two
    /// threads can fall inside the interface's tick.
    pub(crate) fn window_state_out(&mut self) {
        if self.window_facts != self.window_state_sent {
            let facts = self.window_facts.clone();
            self.window_state_sent = facts.clone();
            self.broadcast("window.state", facts);
        }
    }
    /// The second batch's facts of the interface, at `UiReport::FactsSettled` only, after `window.state`: the
    /// facts are then those of a whole interface tick, never an in-between
    /// value (S3a(4) review F2). `window.changed` at once
    /// for a flip, after `fact_events::QUIET_MS` for a size change
    /// (`window_change_tick`); `layout.changed` when the positions changed.
    pub(crate) fn facts_events(&mut self) {
        let now = self.now_ms();
        let shape = crate::fact_events::window_shape(&self.window_facts);
        if let Some(state) = self.window_change.facts(shape, now) {
            self.broadcast(crate::fact_events::WINDOW_CHANGED, state);
        }
        // `pending` until the interface confirmed the shell's layout; the
        // first confirmed one goes out too (a reader that got `pending`
        // waits for it).
        if let Ok(layout) = self.layout_state()
            && let Some(layout) = self.layout_change.layout(layout)
        {
            self.broadcast(crate::fact_events::LAYOUT_CHANGED, layout);
        }
    }
    /// The core's periodic step (`Core::STEPS`): a size change of the
    /// window whose quiet period ended goes out as `window.changed`.
    pub(crate) fn window_change_tick(&mut self) {
        if !self.window_change.waiting() {
            return;
        }
        let now = self.now_ms();
        if let Some(state) = self.window_change.tick(now) {
            self.broadcast(crate::fact_events::WINDOW_CHANGED, state);
        }
    }
}

/// The native-dialog flags (`dialog_busy`, `confirm_open`) after a
/// `UiReport::Answered`: only a system confirmation's failure to show
/// (`confirm_failed`) clears them, as `platform::confirm`'s own error did
/// before plan step S2c(5); any other answer leaves them, also an error of
/// another request of the same plugin with the same id.
fn dialog_flags_after(flags: (bool, bool), confirm_failed: bool) -> (bool, bool) {
    if confirm_failed {
        (false, false)
    } else {
        flags
    }
}

/// What a tick records of the main window for the next launch (IA-CORE-03).
#[derive(Debug, PartialEq, Eq)]
enum Record {
    /// Its frame, and that it is not maximized.
    Normal,
    /// That it is maximized; the frame stays the normal one from before.
    Maximized,
    /// Nothing: fullscreen keeps what was under it (the player never starts
    /// in fullscreen, as Chrome, VLC and mpv), and a minimized window has no
    /// frame of its own (Windows reports it at -32000, -32000).
    Nothing,
}

/// `maximized` as the window reports it (Slint keeps it through a
/// minimize; the tick passes false in fullscreen).
fn record(fullscreen: bool, maximized: bool, minimized: bool) -> Record {
    if fullscreen || minimized {
        Record::Nothing
    } else if maximized {
        Record::Maximized
    } else {
        Record::Normal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Closed in fullscreen or minimized, the player opens as the window was
    /// before; maximized, it opens maximized over the normal frame.
    #[test]
    fn the_window_records_its_normal_frame_and_maximized_never_fullscreen() {
        assert_eq!(record(false, false, false), Record::Normal);
        assert_eq!(record(false, true, false), Record::Maximized);
        for maximized in [false, true] {
            assert_eq!(record(true, maximized, false), Record::Nothing);
            assert_eq!(record(false, maximized, true), Record::Nothing);
            assert_eq!(record(true, maximized, true), Record::Nothing);
        }
    }

    /// Review of S2c(5): `dialogs.confirm` id 7 shows a system dialog,
    /// then the same plugin's `settings.set` id 7 is answered with an
    /// error (the host tolerates a repeated id). That answer is not the
    /// confirmation's: the dialog is still open, so `dialog_busy` and
    /// `confirm_open` stay set (`window.state.dialogOpen`, the `busy`
    /// refusal of a second dialog, `Busy::Dialog`). Only the report marked
    /// `confirm_failed` clears them.
    #[test]
    fn only_the_confirmations_own_failure_clears_the_dialog_flags() {
        let reply = Reply { owner: 3, id: 7 };
        let settings_error = UiReport::Answered {
            reply: reply.clone(),
            result: Err(RpcError::invalid("value does not convert")),
            handoff: None,
            confirm_failed: false,
        };
        let confirm_error = UiReport::Answered {
            reply,
            result: Err(RpcError::new("unavailable", "no dialog")),
            handoff: None,
            confirm_failed: true,
        };
        let open = (true, true);
        for (report, expected) in [(settings_error, open), (confirm_error, (false, false))] {
            let UiReport::Answered { confirm_failed, .. } = report else {
                unreachable!()
            };
            assert_eq!(dialog_flags_after(open, confirm_failed), expected);
        }
        // A file picker open (busy, no confirmation): only the marker clears.
        assert_eq!(dialog_flags_after((true, false), false), (true, false));
    }
}
