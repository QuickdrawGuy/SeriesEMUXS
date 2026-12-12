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
            self.status = Some(("Choose the game file first, on the Game page.".into(), Theme::FAULT));
            self.section = Section::Game;
            self.focus = 0;
            return;
        }
        self.status = None;
        save_config(&self.cfg);
        *self.launched.lock().unwrap() = Some(self.cfg.clone());
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// One settings row. Returns the new index for a cycling row when the
    /// player changed it, and hands the right-hand area to `custom` otherwise.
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
        let width = ui.available_width();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, Theme::ROW_H), egui::Sense::hover());
        if resp.hovered() && ctx.input(|i| i.pointer.delta() != Vec2::ZERO) {
            self.focus = here;
        }
        let focused = self.focus == here;
        let lit = ctx.animate_bool_with_time(ui.id().with(("RowLit", here)), focused, 0.12);
        let p = ui.painter().clone();
        if lit > 0.0 {
            p.rect_filled(rect, CornerRadius::same(4), Theme::FOCUS.gamma_multiply(lit));
            let bar = egui::Rect::from_min_size(rect.min + Vec2::new(0.0, 14.0), Vec2::new(3.0, rect.height() - 28.0));
            p.rect_filled(bar, CornerRadius::same(2), Theme::GREEN_LIT.gamma_multiply(lit));
        }
        let text_col = if enabled { Theme::WHITE } else { Theme::DIM };
        let note_col = if enabled { Theme::MUTED } else { Theme::DIM };
        let left = rect.min.x + 22.0;
        if note.is_empty() {
            p.text(egui::pos2(left, rect.center().y), egui::Align2::LEFT_CENTER, title, FontId::proportional(16.0), text_col);
        } else {
            p.text(egui::pos2(left, rect.center().y - 9.0), egui::Align2::LEFT_CENTER, title, FontId::proportional(16.0), text_col);
            p.text(egui::pos2(left, rect.center().y + 12.0), egui::Align2::LEFT_CENTER, note, FontId::proportional(12.5), note_col);
        }

        let value_rect = egui::Rect::from_min_max(
            egui::pos2(rect.max.x - Theme::VALUE_W - 14.0, rect.min.y),
            egui::pos2(rect.max.x - 14.0, rect.max.y),
        );
        match kind {
            RowKind::Cycle { options, index } => {
                let n = options.len();
                let index = index.min(n - 1);
                let mut next = None;
                let arrow_w = 30.0;
                let l = egui::Rect::from_min_size(value_rect.min, Vec2::new(arrow_w, value_rect.height()));
                let r = egui::Rect::from_min_size(
                    egui::pos2(value_rect.max.x - arrow_w, value_rect.min.y),
                    Vec2::new(arrow_w, value_rect.height()),
                );
                let lr = ui.interact(l, ui.id().with(("Prev", here)), egui::Sense::click());
                let rr = ui.interact(r, ui.id().with(("Next", here)), egui::Sense::click());
                let can_prev = enabled && index > 0;
                let can_next = enabled && index + 1 < n;
                let arrow_col = |ok: bool, hot: bool| match (ok, hot) {
                    (false, _) => Theme::DIM,
                    (true, true) => Theme::GREEN_LIT,
                    (true, false) => Theme::WHITE,
                };
                chevron(&p, l.center(), true, arrow_col(can_prev, lr.hovered()));
                chevron(&p, r.center(), false, arrow_col(can_next, rr.hovered()));
                if can_prev && lr.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    next = Some(index - 1);
                }
                if can_next && rr.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    next = Some(index + 1);
                }
                if focused && enabled && ctx.memory(|m| m.focused().is_none()) {
                    if ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft)) && index > 0 {
                        next = Some(index - 1);
                    }
                    if ctx.input(|i| i.key_pressed(egui::Key::ArrowRight)) && index + 1 < n {
                        next = Some(index + 1);
                    }
                }
                let shown = next.unwrap_or(index);
                p.text(
                    egui::pos2(value_rect.center().x, value_rect.center().y - 4.0),
                    egui::Align2::CENTER_CENTER,
                    options[shown],
                    FontId::proportional(16.0),
                    text_col,
                );
                // Position pips under the value, as a console menu shows them;
                // long ranges (mouse speed) go without.
                let n_pips = if n <= 8 { n } else { 0 };
                let pip_w = 14.0;
                let gap = 4.0;
                let total = n_pips as f32 * pip_w + (n_pips as f32 - 1.0).max(0.0) * gap;
                let mut x = value_rect.center().x - total * 0.5;
                let y = value_rect.center().y + 15.0;
                for k in 0..n_pips {
                    let on = k == shown;
                    let col = if !enabled { Theme::EDGE } else if on { Theme::GREEN_LIT } else { Theme::EDGE };
                    p.rect_filled(
                        egui::Rect::from_min_size(egui::pos2(x, y), Vec2::new(pip_w, 2.5)),
                        CornerRadius::same(1),
                        col,
                    );
                    x += pip_w + gap;
                }
                next
            }
            RowKind::Custom => {
                let area = egui::Rect::from_min_max(
                    egui::pos2(rect.min.x + width * 0.42, rect.min.y),
                    egui::pos2(rect.max.x - 14.0, rect.max.y),
                );
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(area)
                        .layout(egui::Layout::right_to_left(egui::Align::Center)),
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

    pub(in crate::Launcher) fn game_page(&mut self, ui: &mut egui::Ui, slot: &mut usize) {
        let note = if self.ready() { "Found and ready." } else { "Pick game_scarlett_master.exe." };
        self.row(ui, slot, "Game file", note, RowKind::Custom, true, |app, ui| {
            if ghost_button(ui, "Browse", true)
                && let Some(picked) = rfd::FileDialog::new().add_filter("Executable", &["exe"]).pick_file()
            {
                app.cfg.exe = picked.to_string_lossy().into_owned();
                app.status = None;
            }
            ui.add_space(10.0);
            let resp = ui.add_sized(
                Vec2::new(ui.available_width().max(120.0), 34.0),
                egui::TextEdit::singleline(&mut app.cfg.exe)
                    .font(FontId::proportional(13.0))
                    .margin(Margin::symmetric(10, 8))
                    .hint_text("Path to game_scarlett_master.exe"),
            );
            if resp.changed() {
                app.status = None;
            }
        });
        if let Some(v) = self.cycle(
            ui,
            slot,
            "Console",
            "The hardware the game believes it runs on.",
            true,
            self.cfg.console,
            &[(0, "Series S"), (1, "Series X")],
        ) {
            self.cfg.console = v;
        }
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
            "",
            true,
            self.cfg.borderless,
            &[(true, "Borderless"), (false, "Windowed")],
        ) {
            self.cfg.borderless = v;
        }
        let up = self.cfg.upscaler();
        let note = match up {
            UP_DLSS => "NVIDIA DLSS. Needs an RTX card.",
            UP_FSR if !fsr_files_present() => "AMD's FidelityFX files are missing from executable\\amd-sdk\\FidelityFX\\bin.",
            UP_FSR => "AMD FSR. Runs on any card.",
            _ => "The game's own upscaler. Shows a black picture on PC for now.",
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
            format!("Draws {} × {}, shown at {w} × {h}.", (w as f32 * s).round() as u32, (h as f32 * s).round() as u32)
        };
        let native = if up == UP_FSR { "Native" } else { "DLAA" };
        if let Some(v) = self.cycle(
            ui,
            slot,
            "Quality",
            &detail,
            up != UP_OFF,
            self.cfg.dlss_mode.max(1),
            &[(1, native), (2, "Quality"), (3, "Balanced"), (4, "Performance"), (5, "Ultra Performance")],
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
            "On while frame generation is on: it needs Reflex."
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
                let has_bak = crate::Icons::backup_file_path().exists();
                if ghost_button(ui, "Restore Xbox", has_bak) {
                    result = Some(match crate::Icons::data_rpf_from_exe(&app.cfg.exe) {
                        Some(rpf) => {
                            crate::Icons::restore_xbox_icons(&rpf).map_err(|e| format!("Restore failed: {e}"))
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
                if ghost_button(ui, "Use PC icons", true) {
                    result = Some(match crate::Icons::data_rpf_from_exe(&app.cfg.exe) {
                        Some(rpf) => {
                            crate::Icons::patch_pc_icons_auto(&rpf).map_err(|e| format!("Could not patch icons: {e}"))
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

    pub(in crate::Launcher) fn header(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        let vents = egui::Rect::from_min_max(
            egui::pos2(rect.max.x - 340.0, rect.min.y + 6.0),
            egui::pos2(rect.max.x - 8.0, rect.max.y - 8.0),
        );
        let glow = if self.ready() { 1.0 } else { 0.35 };
        let glow = ui.ctx().animate_value_with_time(egui::Id::new("VentGlow"), glow, 0.6);
        draw_vents(ui.painter(), vents, glow);

        let x = rect.min.x + Theme::SIDE as f32;
        let p = ui.painter();
        p.text(
            egui::pos2(x, rect.min.y + 34.0),
            egui::Align2::LEFT_CENTER,
            "SeriesEmu",
            FontId::proportional(30.0),
            Theme::WHITE,
        );
        let console = if self.cfg.console == 1 { "Xbox Series X" } else { "Xbox Series S" };
        let line = match Path::new(&self.cfg.exe).parent().and_then(|d| d.file_name()) {
            Some(g) if self.ready() => format!("{} as {console}", g.to_string_lossy()),
            _ => format!("{console}, no game chosen"),
        };
        p.text(egui::pos2(x, rect.min.y + 64.0), egui::Align2::LEFT_CENTER, line, FontId::proportional(14.0), Theme::MUTED);

        // Pivot: the page names in a row, the current one white with a
        // green bar that slides beneath it.
        let mut cx = x;
        let y = rect.max.y - 20.0;
        let mut spans = Vec::new();
        for (target, label) in PAGES {
            let active = self.section == target;
            let font = FontId::proportional(17.0);
            let galley = ui.painter().layout_no_wrap(label.to_owned(), font, Theme::WHITE);
            let r = egui::Rect::from_min_size(egui::pos2(cx, y - 14.0), Vec2::new(galley.size().x, 28.0));
            let resp = ui.interact(r, ui.id().with(("Page", label)), egui::Sense::click());
            let col = if active || resp.hovered() { Theme::WHITE } else { Theme::MUTED };
            ui.painter().galley(egui::pos2(cx, y - galley.size().y * 0.5), galley.clone(), col);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !active {
                self.section = target;
                self.focus = 0;
            }
            spans.push((target, r));
            cx += galley.size().x + 30.0;
        }
        if let Some(&(_, r)) = spans.iter().find(|(t, _)| *t == self.section) {
            let ctx = ui.ctx().clone();
            let x0 = ctx.animate_value_with_time(egui::Id::new("PivotX0"), r.min.x, 0.2);
            let x1 = ctx.animate_value_with_time(egui::Id::new("PivotX1"), r.max.x, 0.2);
            ui.painter().rect_filled(
                egui::Rect::from_min_max(egui::pos2(x0, y + 15.0), egui::pos2(x1, y + 18.0)),
                CornerRadius::same(1),
                Theme::GREEN_LIT,
            );
        }
    }

    pub(in crate::Launcher) fn footer(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, prewarm: &PrewarmState, prewarming: bool) {
        let rect = ui.max_rect();
        ui.painter().line_segment(
            [rect.left_top(), rect.right_top()],
            Stroke::new(1.0_f32, Theme::EDGE),
        );
        let (msg, col) = match (&self.status, prewarm) {
            (Some((m, c)), _) => (m.clone(), *c),
            (None, PrewarmState::Done(m)) => (m.clone(), Theme::GREEN_LIT),
            (None, PrewarmState::Failed(m)) => (m.clone(), Theme::FAULT),
            _ if self.ready() => ("Arrow keys move and change settings. Enter starts the game.".to_owned(), Theme::MUTED),
            _ => ("Choose the game file on the Game page to start.".to_owned(), Theme::MUTED),
        };
        ui.painter().text(
            egui::pos2(rect.min.x + Theme::SIDE as f32, rect.center().y),
            egui::Align2::LEFT_CENTER,
            msg,
            FontId::proportional(13.5),
            col,
        );

        let play = egui::Rect::from_min_max(
            egui::pos2(rect.max.x - Theme::SIDE as f32 - 190.0, rect.center().y - 22.0),
            egui::pos2(rect.max.x - Theme::SIDE as f32, rect.center().y + 22.0),
        );
        let resp = ui
            .interact(play, ui.id().with("Play"), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let live = !prewarming;
        let hot = ctx.animate_bool_with_time(ui.id().with("PlayHot"), resp.hovered() && live, 0.12);
        let fill = if live { lerp_color(Theme::GREEN, Theme::GREEN_LIT, hot) } else { Theme::EDGE };
        ui.painter().rect_filled(play, CornerRadius::same(4), fill);
        // A play triangle, drawn rather than typed.
        let c = egui::pos2(play.min.x + 30.0, play.center().y);
        ui.painter().add(egui::Shape::convex_polygon(
            vec![c + Vec2::new(-5.0, -7.0), c + Vec2::new(7.0, 0.0), c + Vec2::new(-5.0, 7.0)],
            Theme::WHITE,
            Stroke::NONE,
        ));
        ui.painter().text(
            egui::pos2(play.min.x + 50.0, play.center().y),
            egui::Align2::LEFT_CENTER,
            "Play",
            FontId::proportional(18.0),
            Theme::WHITE,
        );
        if resp.clicked() && live {
            self.trigger_play(ctx);
        }
    }
}

pub(in crate::Launcher) fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// A quiet outlined button for the actions inside rows.
pub(in crate::Launcher) fn ghost_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
    let col = if enabled { Theme::WHITE } else { Theme::DIM };
    let btn = egui::Button::new(RichText::new(label).color(col).size(13.5))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::new(1.0_f32, if enabled { Theme::DIM } else { Theme::EDGE }))
        .corner_radius(CornerRadius::same(4))
        .min_size(Vec2::new(0.0, 34.0));
    ui.add_enabled(enabled, btn).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
