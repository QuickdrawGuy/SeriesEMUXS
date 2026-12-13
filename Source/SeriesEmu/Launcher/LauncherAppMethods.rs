use super::*;

impl LauncherApp {
    pub(in crate::Launcher) fn set_status(&mut self, res: Result<String, String>) {
        self.status = Some(match res {
            Ok(msg) => (msg, Theme::GREEN_LIT),
            Err(err) => (err, Theme::FAULT),
        });
    }

    pub(in crate::Launcher) fn ready(&self) -> bool {
        !self.cfg.exe.is_empty() && Path::new(&self.cfg.exe).is_file()
    }

    pub(in crate::Launcher) fn trigger_play(&mut self, ctx: &egui::Context) {
        if !self.ready() {
            self.status = Some(("Choose the game file first.".into(), Theme::FAULT));
            return;
        }
        self.status = None;
        save_config(&self.cfg);
        *self.launched.lock().unwrap() = Some(self.cfg.clone());
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    pub(in crate::Launcher) fn pick_game(&mut self) {
        if let Some(picked) = rfd::FileDialog::new().add_filter("Executable", &["exe"]).pick_file() {
            self.cfg.exe = picked.to_string_lossy().into_owned();
            self.status = None;
        }
    }

    /// The rectangle of the next tile, `span` columns wide.
    fn place_tile(&mut self, span: usize) -> egui::Rect {
        let g = &mut self.grid;
        let w = (g.width - Theme::GAP * 3.0) / 4.0;
        let span = span.clamp(1, 4);
        if g.col + span > 4 {
            g.col = 0;
            g.y += Theme::TILE_H + Theme::GAP;
        }
        let x = g.x + g.col as f32 * (w + Theme::GAP);
        let rect = egui::Rect::from_min_size(
            egui::pos2(x, g.y),
            Vec2::new(w * span as f32 + Theme::GAP * (span as f32 - 1.0), Theme::TILE_H),
        );
        g.col += span;
        g.bottom = g.y + Theme::TILE_H;
        rect
    }

    /// One setting as a dashboard tile: its name small, its value large and, under it,
    /// every choice (click one, or Left and Right while the tile has focus). Returns the
    /// new index when the player changed it; a `Custom` tile hands its lower part to
    /// `custom`.
    pub(in crate::Launcher) fn row(
        &mut self,
        ui: &mut egui::Ui,
        slot: &mut usize,
        title: &str,
        note: &str,
        kind: RowKind,
        enabled: bool,
        custom: impl FnOnce(&mut Self, &mut egui::Ui),
    ) -> Option<usize> {
        let here = *slot;
        *slot += 1;
        let ctx = ui.ctx().clone();
        let rect = self.place_tile(tile_span(title, &kind));
        let resp = ui.interact(rect, ui.id().with(("Tile", here)), egui::Sense::click());
        if resp.hovered() && ctx.input(|i| i.pointer.delta() != Vec2::ZERO) {
            self.focus = here;
        }
        let focused = self.focus == here;
        if focused {
            self.help = Some((title.to_owned(), note.to_owned()));
        }
        let lit = ctx.animate_bool_with_time(ui.id().with(("TileLit", here)), focused, 0.1);
        let p = ui.painter().clone();

        let on = enabled
            && matches!(kind, RowKind::Cycle { options, index } if options.len() == 2 && options[index.min(1)] == "On");
        let fill = if on {
            Theme::GREEN
        } else {
            lerp_color(Theme::TILE, Theme::FOCUS, lit.max(if resp.hovered() { 0.5 } else { 0.0 }))
        };
        p.rect_filled(rect, CornerRadius::same(2), fill);
        if lit > 0.0 {
            p.rect_stroke(
                rect.expand(2.0),
                CornerRadius::same(3),
                Stroke::new(3.0_f32, Theme::WHITE.gamma_multiply(lit)),
                egui::StrokeKind::Outside,
            );
        }
        let (name_col, value_col, choice_col) = match (enabled, on) {
            (false, _) => (Theme::DIM, Theme::DIM, Theme::FAINT),
            (true, true) => (
                Color32::from_white_alpha(190),
                Theme::WHITE,
                Color32::from_white_alpha(150),
            ),
            (true, false) => (Theme::MUTED, Theme::WHITE, Theme::MUTED),
        };
        let pad = 16.0;
        p.text(
            rect.min + Vec2::new(pad, 14.0),
            egui::Align2::LEFT_TOP,
            title,
            FontId::proportional(13.0),
            name_col,
        );

        match kind {
            RowKind::Cycle { options, index } => {
                let n = options.len();
                let index = index.min(n - 1);
                let mut next = None;
                let keys_free = ctx.memory(|m| m.focused().is_none());
                if focused && enabled && keys_free {
                    if ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft)) && index > 0 {
                        next = Some(index - 1);
                    }
                    if ctx.input(|i| i.key_pressed(egui::Key::ArrowRight)) && index + 1 < n {
                        next = Some(index + 1);
                    }
                }
                let choices_y = rect.max.y - 18.0;
                if n <= 8 {
                    // Every choice in a row under the value, the current one white.
                    let mut x = rect.min.x + pad;
                    for (k, label) in options.iter().enumerate() {
                        let shown_now = next.unwrap_or(index);
                        let col = if k == shown_now { value_col } else { choice_col };
                        let galley = p.layout_no_wrap(short_label(label), FontId::proportional(12.5), col);
                        let w = galley.size().x;
                        if x + w > rect.max.x - 8.0 {
                            break;
                        }
                        let hit = egui::Rect::from_min_size(egui::pos2(x - 4.0, choices_y - 11.0), Vec2::new(w + 8.0, 22.0));
                        let r = ui.interact(hit, ui.id().with(("Choice", here, k)), egui::Sense::click());
                        let col = if enabled && r.hovered() && k != shown_now { Theme::WHITE } else { col };
                        p.galley(egui::pos2(x, choices_y - galley.size().y * 0.5), galley, col);
                        if enabled && r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            next = Some(k);
                            self.focus = here;
                        }
                        x += w + 11.0;
                    }
                } else {
                    // A long range (mouse speed): arrows at the side.
                    let l = egui::Rect::from_center_size(egui::pos2(rect.max.x - 52.0, choices_y - 14.0), Vec2::splat(28.0));
                    let r = egui::Rect::from_center_size(egui::pos2(rect.max.x - 22.0, choices_y - 14.0), Vec2::splat(28.0));
                    let lr = ui.interact(l, ui.id().with(("Prev", here)), egui::Sense::click());
                    let rr = ui.interact(r, ui.id().with(("Next", here)), egui::Sense::click());
                    let can_prev = enabled && index > 0;
                    let can_next = enabled && index + 1 < n;
                    let arrow = |ok: bool, hot: bool| match (ok, hot) {
                        (false, _) => Theme::DIM,
                        (true, true) => Theme::GREEN_LIT,
                        (true, false) => Theme::WHITE,
                    };
                    chevron(&p, l.center(), true, arrow(can_prev, lr.hovered()));
                    chevron(&p, r.center(), false, arrow(can_next, rr.hovered()));
                    if can_prev && lr.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        next = Some(index - 1);
                    }
                    if can_next && rr.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        next = Some(index + 1);
                    }
                }
                // A click on the tile itself steps to the next choice.
                if next.is_none() && enabled && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.focus = here;
                    next = Some((index + 1) % n);
                }
                let shown = next.unwrap_or(index);
                let value_y = if n <= 8 { choices_y - 16.0 } else { choices_y };
                p.text(
                    egui::pos2(rect.min.x + pad, value_y),
                    egui::Align2::LEFT_BOTTOM,
                    options[shown],
                    FontId::proportional(28.0),
                    value_col,
                );
                next
            }
            RowKind::Custom => {
                if !note.is_empty() {
                    let galley = p.layout(
                        note.to_owned(),
                        FontId::proportional(12.5),
                        Theme::MUTED,
                        rect.width() - pad * 2.0,
                    );
                    p.galley(rect.min + Vec2::new(pad, 36.0), galley, Theme::MUTED);
                }
                if resp.clicked() {
                    self.focus = here;
                }
                let area = egui::Rect::from_min_max(
                    egui::pos2(rect.min.x + pad, rect.max.y - 48.0),
                    egui::pos2(rect.max.x - pad, rect.max.y - 12.0),
                );
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(area)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                custom(self, &mut child);
                None
            }
        }
    }

    pub(in crate::Launcher) fn cycle<T: Copy + PartialEq>(
        &mut self,
        ui: &mut egui::Ui,
        slot: &mut usize,
        title: &str,
        note: &str,
        enabled: bool,
        value: T,
        options: &[(T, &str)],
    ) -> Option<T> {
        let labels: Vec<&str> = options.iter().map(|o| o.1).collect();
        let index = options.iter().position(|o| o.0 == value).unwrap_or(0);
        self.row(ui, slot, title, note, RowKind::Cycle { options: &labels, index }, enabled, |_, _| {})
            .map(|k| options[k].0)
    }

    pub(in crate::Launcher) fn display_page(&mut self, ui: &mut egui::Ui, slot: &mut usize) {
        if let Some(v) = self.cycle(
            ui,
            slot,
            "Resolution",
            "The size of the picture on your screen.",
            true,
            self.cfg.resolution,
            &[(0, "1280 × 720"), (1, "1600 × 900"), (2, "1920 × 1080"), (3, "2560 × 1440")],
        ) {
            self.cfg.resolution = v;
        }
        if let Some(v) = self.cycle(
            ui,
            slot,
            "Window",
            "Borderless fills the screen; Windowed keeps a frame you can move.",
            true,
            self.cfg.borderless,
            &[(true, "Borderless"), (false, "Windowed")],
        ) {
            self.cfg.borderless = v;
        }
        let up = self.cfg.upscaler();
        let note = match up {
            UP_DLSS => "NVIDIA DLSS draws the game smaller and sharpens it up to your screen. Needs an RTX card.",
            UP_FSR if !fsr_files_present() => "AMD's FidelityFX files are missing from executable\\amd-sdk\\FidelityFX\\bin.",
            UP_FSR => "AMD FSR draws the game smaller and sharpens it up to your screen. Runs on any card.",
            _ => "No upscaling: full size with AMD FidelityFX anti-aliasing.",
        };
        if let Some(v) = self.cycle(ui, slot, "Upscaler", note, true, up, &[(UP_DLSS, "DLSS"), (UP_FSR, "FSR"), (UP_OFF, "Off")]) {
            self.cfg.upscaler = Some(v);
        }
        let up = self.cfg.upscaler();
        if up != UP_OFF && self.cfg.dlss_mode == 0 {
            self.cfg.dlss_mode = 2;
        }
        let (w, h) = self.cfg.output();
        let s = self.cfg.scale();
        let detail = if up == UP_OFF {
            "Turn on an upscaler to choose.".to_owned()
        } else {
            format!("Draws about {} × {}, shown at {w} × {h}.", (w as f32 * s).round() as u32, (h as f32 * s).round() as u32)
        };
        let native = if up == UP_FSR { "Native" } else { "DLAA" };
        if let Some(v) = self.cycle(
            ui,
            slot,
            "Quality",
            &detail,
            up != UP_OFF,
            self.cfg.dlss_mode.max(1),
            &[(1, native), (2, "Quality"), (3, "Balanced"), (4, "Performance"), (5, "Ultra Perf")],
        ) {
            self.cfg.dlss_mode = v;
        }
        let fg_ok = up == UP_DLSS;
        let fg_note = if fg_ok { "Shows generated frames between drawn ones." } else { "Needs DLSS." };
        if let Some(v) = self.cycle(
            ui,
            slot,
            "Frame generation",
            fg_note,
            fg_ok,
            self.cfg.fg_times,
            &[(0, "Off"), (2, "2×"), (3, "3×"), (4, "4×")],
        ) {
            self.cfg.fg_times = v;
        }
        let cap_note = if fg_ok && self.cfg.fg_times >= 2 {
            "Caps drawn frames; frame generation multiplies what you see."
        } else {
            "Holds the game to a steady frame rate."
        };
        if let Some(v) = self.cycle(
            ui,
            slot,
            "FPS cap",
            cap_note,
            true,
            self.cfg.fps_cap,
            &[(0, "Off"), (30, "30"), (60, "60")],
        ) {
            self.cfg.fps_cap = v;
        }
        let fg_needs = fg_ok && self.cfg.fg_times >= 2;
        let reflex_note = if fg_needs {
            "Kept on while frame generation is on: it needs Reflex."
        } else {
            "Lower input latency on NVIDIA cards."
        };
        if let Some(v) = self.cycle(
            ui,
            slot,
            "NVIDIA Reflex",
            reflex_note,
            !fg_needs,
            self.cfg.reflex || fg_needs,
            &[(false, "Off"), (true, "On")],
        ) {
            self.cfg.reflex = v;
        }
        let up = self.cfg.upscaler();
        let sharp_note = match up {
            UP_DLSS => "Sharpens the upscaled picture (NVIDIA Image Scaling). Higher values show edges.",
            UP_FSR => "Sharpens the upscaled picture (FSR's own). Higher values show edges.",
            _ => "Sharpens the picture. Higher values show edges.",
        };
        if let Some(v) = self.cycle(
            ui,
            slot,
            "Sharpening",
            sharp_note,
            true,
            self.cfg.sharpening,
            &[(0, "Off"), (2, "0.2"), (3, "0.3"), (5, "0.5"), (7, "0.7"), (10, "1.0")],
        ) {
            self.cfg.sharpening = v;
        }
    }

    pub(in crate::Launcher) fn graphics_page(&mut self, ui: &mut egui::Ui, slot: &mut usize) {
        if let Some(v) = self.cycle(
            ui,
            slot,
            "Graphics profile",
            "Detail, shadows and draw distance. Applies at the next start.",
            true,
            self.cfg.graphics_profile,
            &[(0, "Low end"), (1, "Mid end"), (2, "High end")],
        ) {
            self.cfg.graphics_profile = v;
        }
        if let Some(v) = self.cycle(
            ui,
            slot,
            "Ray tracing",
            "Traced lighting and reflections. Heavy on 8 GB cards.",
            true,
            self.cfg.ray_tracing,
            &[(false, "Off"), (true, "On")],
        ) {
            self.cfg.ray_tracing = v;
        }
        let compiling = matches!(*self.prewarm.lock().unwrap(), PrewarmState::Running(_));
        self.row(
            ui,
            slot,
            "Shader cache",
            "Compile ahead of time so the game stutters less.",
            RowKind::Custom,
            true,
            |app, ui| {
                if ghost_button(ui, if compiling { "Compiling" } else { "Compile now" }, !compiling) {
                    save_config(&app.cfg);
                    start_prewarm(&app.cfg, app.prewarm.clone(), ui.ctx().clone());
                }
            },
        );
    }

    pub(in crate::Launcher) fn controls_page(&mut self, ui: &mut egui::Ui, slot: &mut usize) {
        let steps: Vec<(u32, String)> = (4..=60).map(|k| (k * 5, format!("{:.2}×", k as f32 * 0.05))).collect();
        let labels: Vec<(u32, &str)> = steps.iter().map(|(k, s)| (*k, s.as_str())).collect();
        let current = ((self.cfg.mouse_sens * 100.0).round() as u32 / 5 * 5).clamp(20, 300);
        let labels_only: Vec<&str> = labels.iter().map(|l| l.1).collect();
        let index = labels.iter().position(|l| l.0 == current).unwrap_or(16);
        if let Some(k) = self.row(
            ui,
            slot,
            "Mouse sensitivity",
            "Camera speed with mouse and keyboard.",
            RowKind::Cycle { options: &labels_only[..], index },
            true,
            |_, _| {},
        ) {
            self.cfg.mouse_sens = labels[k].0 as f32 / 100.0;
        }
        let mut result = None;
        self.row(
            ui,
            slot,
            "Button prompts",
            "Show keyboard and mouse icons in place of Xbox buttons.",
            RowKind::Custom,
            true,
            |app, ui| {
                if ghost_button(ui, "Use PC icons", true) {
                    result = Some(match crate::Icons::data_rpf_from_exe(&app.cfg.exe) {
                        Some(rpf) => {
                            crate::Icons::patch_pc_icons_auto(&rpf).map_err(|e| format!("Could not patch icons: {e}"))
                        }
                        None => Err("No data.rpf next to the game file.".into()),
                    });
                }
                ui.add_space(8.0);
                if ghost_button(ui, "Back up Xbox", true) {
                    result = Some(match crate::Icons::data_rpf_from_exe(&app.cfg.exe) {
                        Some(rpf) => crate::Icons::ensure_backup(&rpf)
                            .map(|b| format!("Xbox icons backed up ({} B).", b.compressed.len()))
                            .map_err(|e| format!("Backup failed: {e}")),
                        None => Err("No data.rpf next to the game file.".into()),
                    });
                }
                ui.add_space(8.0);
                let has_bak = crate::Icons::backup_file_path().exists();
                if ghost_button(ui, "Restore Xbox", has_bak) {
                    result = Some(match crate::Icons::data_rpf_from_exe(&app.cfg.exe) {
                        Some(rpf) => {
                            crate::Icons::restore_xbox_icons(&rpf).map_err(|e| format!("Restore failed: {e}"))
                        }
                        None => Err("No data.rpf next to the game file.".into()),
                    });
                }
            },
        );
        if let Some(r) = result {
            self.set_status(r);
        }
    }

    /// The console side: the lit vents, the console as large type (click to switch), the
    /// game file, the status line and the Play bar.
    pub(in crate::Launcher) fn console_side(&mut self, ui: &mut egui::Ui, prewarming: bool) {
        let rect = ui.max_rect();
        let ctx = ui.ctx().clone();
        let play = egui::Rect::from_min_size(
            egui::pos2(rect.min.x, rect.max.y - 56.0 - 86.0),
            Vec2::new(rect.width() - 34.0, 86.0),
        );
        let glow = ctx.animate_value_with_time(egui::Id::new("VentGlow"), if self.ready() { 1.0 } else { 0.35 }, 0.6);
        draw_vent_field(ui.painter(), rect, egui::pos2(rect.min.x + 190.0, play.center().y), glow);

        let x = rect.min.x + 48.0;
        let p = ui.painter().clone();
        // The mark.
        let m = egui::pos2(x + 8.0, rect.min.y + 34.0);
        p.circle_stroke(m, 8.0, Stroke::new(1.6_f32, Theme::MUTED));
        p.circle_filled(m, 3.2, Theme::GREEN_LIT);
        p.text(m + Vec2::new(18.0, 0.0), egui::Align2::LEFT_CENTER, "SeriesEmu", FontId::proportional(14.0), Theme::MUTED);

        // The console, and the switch to the other one.
        let (name, other) = if self.cfg.console == 1 { ("Series X", "Series S") } else { ("Series S", "Series X") };
        p.text(
            egui::pos2(x - 4.0, rect.min.y + 92.0),
            egui::Align2::LEFT_TOP,
            name,
            FontId::proportional(80.0),
            Theme::WHITE,
        );
        let sy = rect.min.y + 200.0;
        let lead = p.layout_no_wrap("Switch to ".to_owned(), FontId::proportional(17.0), Theme::MUTED);
        let target = p.layout_no_wrap(other.to_owned(), FontId::proportional(17.0), Theme::WHITE);
        let (lw, tw, th) = (lead.size().x, target.size().x, target.size().y);
        let hit = egui::Rect::from_min_size(egui::pos2(x, sy - 4.0), Vec2::new(lw + tw, th + 10.0));
        let resp = ui.interact(hit, ui.id().with("SwitchConsole"), egui::Sense::click());
        p.galley(egui::pos2(x, sy), lead, Theme::MUTED);
        p.galley(egui::pos2(x + lw, sy), target, Theme::WHITE);
        let under = if resp.hovered() { Theme::WHITE } else { Theme::GREEN_LIT };
        p.rect_filled(
            egui::Rect::from_min_size(egui::pos2(x + lw, sy + th + 2.0), Vec2::new(tw, 2.0)),
            CornerRadius::ZERO,
            under,
        );
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.cfg.console = 1 - self.cfg.console.min(1);
        }

        // The game file.
        let gy = rect.min.y + 262.0;
        let ready = self.ready();
        p.text(
            egui::pos2(x, gy),
            egui::Align2::LEFT_TOP,
            if ready { "Game ready" } else { "No game chosen" },
            FontId::proportional(15.0),
            Theme::WHITE,
        );
        let path = if self.cfg.exe.is_empty() { "Pick game_scarlett_master.exe".to_owned() } else { tail(&self.cfg.exe, 46) };
        p.text(egui::pos2(x, gy + 24.0), egui::Align2::LEFT_TOP, path, FontId::proportional(13.0), Theme::MUTED);
        let label = if ready { "Change game file" } else { "Choose game file" };
        let galley = p.layout_no_wrap(label.to_owned(), FontId::proportional(13.5), Theme::WHITE);
        let (gw, gh) = (galley.size().x, galley.size().y);
        let link = egui::Rect::from_min_size(egui::pos2(x, gy + 52.0), Vec2::new(gw, gh + 6.0));
        let lresp = ui.interact(link, ui.id().with("PickGame"), egui::Sense::click());
        p.galley(link.min, galley, Theme::WHITE);
        p.rect_filled(
            egui::Rect::from_min_size(egui::pos2(x, link.min.y + gh + 2.0), Vec2::new(gw, 1.0)),
            CornerRadius::ZERO,
            if lresp.hovered() { Theme::WHITE } else { Theme::DIM },
        );
        if lresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.pick_game();
        }

        // What the player just did, or what went wrong.
        let prewarm_line = match &*self.prewarm.lock().unwrap() {
            PrewarmState::Done(m) => Some((m.clone(), Theme::GREEN_LIT)),
            PrewarmState::Failed(m) => Some((m.clone(), Theme::FAULT)),
            _ => None,
        };
        if let Some((msg, col)) = self.status.clone().or(prewarm_line) {
            let galley = p.layout(msg, FontId::proportional(13.0), col, rect.width() - 96.0);
            p.galley(egui::pos2(x, gy + 92.0), galley, col);
        }

        // Play.
        let presp = ui
            .interact(play, ui.id().with("Play"), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let live = !prewarming;
        let hot = ctx.animate_bool_with_time(ui.id().with("PlayHot"), presp.hovered() && live, 0.12);
        let fill = if live { lerp_color(Theme::GREEN, Theme::GREEN_HOT, hot) } else { Theme::EDGE };
        p.rect_filled(play, CornerRadius::ZERO, fill);
        p.rect_filled(
            egui::Rect::from_min_max(egui::pos2(play.max.x - 8.0, play.min.y), play.max),
            CornerRadius::ZERO,
            if live { Theme::GREEN_LIT } else { Theme::DIM },
        );
        let a = egui::pos2(x + 15.0, play.center().y);
        p.circle_stroke(a, 15.0, Stroke::new(2.0_f32, Theme::WHITE));
        p.text(a, egui::Align2::CENTER_CENTER, "A", FontId::proportional(15.0), Theme::WHITE);
        p.text(
            egui::pos2(x + 46.0, play.center().y),
            egui::Align2::LEFT_CENTER,
            "Play",
            FontId::proportional(36.0),
            Theme::WHITE,
        );
        p.text(
            egui::pos2(play.max.x - 30.0, play.center().y),
            egui::Align2::RIGHT_CENTER,
            "Enter",
            FontId::proportional(13.0),
            Color32::from_white_alpha(180),
        );
        if presp.clicked() && live {
            self.trigger_play(&ctx);
        }
    }

    /// The page names in large thin type, the current one white.
    pub(in crate::Launcher) fn pivot(&mut self, ui: &mut egui::Ui, at: egui::Pos2) -> f32 {
        let mut x = at.x;
        let mut height: f32 = 0.0;
        for (target, label) in PAGES {
            let active = self.section == target;
            let galley = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(30.0), Theme::WHITE);
            let r = egui::Rect::from_min_size(egui::pos2(x, at.y), galley.size());
            let resp = ui.interact(r, ui.id().with(("Page", label)), egui::Sense::click());
            let col = if active {
                Theme::WHITE
            } else if resp.hovered() {
                Theme::MUTED
            } else {
                Theme::FAINT
            };
            height = height.max(galley.size().y);
            x += galley.size().x + 30.0;
            ui.painter().galley(r.min, galley, col);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !active {
                self.section = target;
                self.focus = 0;
            }
        }
        height
    }

    /// The focused tile's name and note.
    pub(in crate::Launcher) fn help_panel(&self, ui: &egui::Ui, at: egui::Pos2, width: f32) {
        let Some((title, note)) = &self.help else { return };
        let p = ui.painter();
        let title_g = p.layout_no_wrap(title.clone(), FontId::proportional(15.0), Theme::WHITE);
        let note_g = p.layout(note.clone(), FontId::proportional(13.5), Theme::MUTED, width.min(560.0));
        let h = title_g.size().y + 4.0 + note_g.size().y;
        p.rect_filled(
            egui::Rect::from_min_size(at, Vec2::new(3.0, h)),
            CornerRadius::ZERO,
            Theme::GREEN_LIT,
        );
        let tx = at.x + 16.0;
        let th = title_g.size().y;
        p.galley(egui::pos2(tx, at.y), title_g, Theme::WHITE);
        p.galley(egui::pos2(tx, at.y + th + 4.0), note_g, Theme::MUTED);
    }

    /// Key hints along the bottom right.
    pub(in crate::Launcher) fn key_hints(&self, ui: &egui::Ui, right_bottom: egui::Pos2) {
        let p = ui.painter();
        let mut x = right_bottom.x;
        let y = right_bottom.y - 12.0;
        for (key, what) in [("Enter", "Play"), ("Tab", "Pages"), ("← →", "Change"), ("↑ ↓", "Move")] {
            let what_g = p.layout_no_wrap(what.to_owned(), FontId::proportional(12.5), Theme::MUTED);
            x -= what_g.size().x;
            p.galley(egui::pos2(x, y - what_g.size().y * 0.5), what_g, Theme::MUTED);
            let key_g = p.layout_no_wrap(key.to_owned(), FontId::proportional(11.5), Theme::WHITE);
            let kw = key_g.size().x + 12.0;
            x -= kw + 6.0;
            let cap = egui::Rect::from_min_size(egui::pos2(x, y - 10.0), Vec2::new(kw, 20.0));
            p.rect_filled(cap, CornerRadius::same(3), Theme::TILE);
            p.rect_stroke(cap, CornerRadius::same(3), Stroke::new(1.0_f32, Theme::EDGE), egui::StrokeKind::Inside);
            p.galley(egui::pos2(cap.min.x + 6.0, y - key_g.size().y * 0.5), key_g, Theme::WHITE);
            x -= 20.0;
        }
    }
}

/// Columns a tile takes: wide for long values or choices and for buttons.
fn tile_span(title: &str, kind: &RowKind) -> usize {
    match (title, kind) {
        ("Button prompts", _) => 4,
        (_, RowKind::Custom) => 2,
        ("Resolution" | "Quality" | "Frame generation" | "Graphics profile" | "Mouse sensitivity" | "NVIDIA Reflex", _) => 2,
        _ => 1,
    }
}

/// A choice as it fits under a tile's value: "1920 × 1080" as "1080p".
fn short_label(label: &str) -> String {
    match label.split_once(" × ") {
        Some((_, h)) => format!("{h}p"),
        None => label.to_owned(),
    }
}

/// The last `most` characters of a path, with a leading ellipsis when cut.
fn tail(path: &str, most: usize) -> String {
    let n = path.chars().count();
    if n <= most {
        path.to_owned()
    } else {
        format!("…{}", path.chars().skip(n - most + 1).collect::<String>())
    }
}

pub(in crate::Launcher) fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// A quiet outlined button for the actions inside tiles.
pub(in crate::Launcher) fn ghost_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
    let col = if enabled { Theme::WHITE } else { Theme::DIM };
    let btn = egui::Button::new(RichText::new(label).color(col).size(13.5))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::new(1.0_f32, if enabled { Theme::DIM } else { Theme::EDGE }))
        .corner_radius(CornerRadius::same(2))
        .min_size(Vec2::new(0.0, 34.0));
    ui.add_enabled(enabled, btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
