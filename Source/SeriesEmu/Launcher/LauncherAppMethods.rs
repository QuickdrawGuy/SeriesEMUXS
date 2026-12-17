use super::*;

impl LauncherApp
{
    pub(in crate::Launcher) fn set_status(&mut self, res: Result<String, String>)
    {
        self.status = Some(match res
        {
            Ok(msg) => (msg, Theme::GREEN_LIT, Instant::now()),
            Err(err) => (err, Theme::FAULT, Instant::now()),
        });
    }

    pub(in crate::Launcher) fn ready(&self) -> bool
    {
        !self.cfg.exe.is_empty() && Path::new(&self.cfg.exe).is_file()
    }

    pub(in crate::Launcher) fn trigger_play(&mut self, ctx: &egui::Context)
    {
        if !self.ready()
        {
            self.set_status(Err("Add a game first.".into()));
            return;
        }
        self.status = None;
        save_config(&self.cfg);
        *self.launched.lock().unwrap() = Some(self.cfg.clone());
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    pub(in crate::Launcher) fn pick_game(&mut self)
    {
        if let Some(picked) = rfd::FileDialog::new()
            .add_filter("Executable", &["exe"])
            .pick_file()
        {
            let exe = picked.to_string_lossy().into_owned();
            self.add_or_select_game(exe);
        }
    }

    pub(in crate::Launcher) fn add_or_select_game(&mut self, exe: String)
    {
        if let Some(idx) = self.cfg.library.iter().position(|e| e.exe.eq_ignore_ascii_case(&exe))
        {
            self.select_game(idx);
        }
        else
        {
            let entry = LibraryEntry {
                title: title_from_exe(&exe),
                exe,
                console: if self.gpu.supports_series_x() { self.cfg.console } else { 0 },
                graphics_profile: self.cfg.graphics_profile,
                cover: None,
            };
            self.cfg.library.push(entry);
            self.select_game(self.cfg.library.len() - 1);
        }
        self.status = None;
        save_config(&self.cfg);
    }

    pub(in crate::Launcher) fn select_game(&mut self, idx: usize)
    {
        if let Some(entry) = self.cfg.library.get(idx).cloned()
        {
            self.cfg.selected_game = idx;
            self.cfg.exe = entry.exe;
            self.cfg.console = if self.gpu.supports_series_x() { entry.console } else { 0 };
            self.cfg.graphics_profile = entry.graphics_profile;
        }
    }

    pub(in crate::Launcher) fn sync_active_library_entry(&mut self)
    {
        if let Some(entry) = self.cfg.library.get_mut(self.cfg.selected_game)
        {
            entry.console = self.cfg.console;
            entry.graphics_profile = self.cfg.graphics_profile;
        }
    }

    pub(in crate::Launcher) fn remove_game(&mut self, idx: usize)
    {
        if idx >= self.cfg.library.len()
        {
            return;
        }
        self.cfg.library.remove(idx);
        if self.cfg.library.is_empty()
        {
            self.cfg.selected_game = 0;
            self.cfg.exe.clear();
        }
        else
        {
            let next = self.cfg.selected_game.min(self.cfg.library.len() - 1);
            self.select_game(next);
        }
        save_config(&self.cfg);
    }

    pub(in crate::Launcher) fn load_cached_texture(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        max_dim: u32,
    ) -> Option<egui::TextureHandle>
    {
        let key = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if let Some(cached) = self.textures.get(&key)
        {
            return cached.clone();
        }
        match load_image_texture(ctx, &key, max_dim)
        {
            Ok(tex) => {
                self.textures.insert(key, Some(tex.clone()));
                Some(tex)
            }
            Err(err) => {
                tracing::warn!(path = %key.display(), error = %err, "launcher: cover/gallery image decode failed");
                self.textures.insert(key, None);
                None
            }
        }
    }

    pub(in crate::Launcher) fn resolve_cover_path(&mut self, idx: usize) -> Option<PathBuf>
    {
        let entry = self.cfg.library.get(idx)?;
        if let Some(ref custom) = entry.cover
        {
            let p = PathBuf::from(custom);
            if p.is_file()
            {
                return Some(p);
            }
        }
        let exe = entry.exe.clone();
        if let Some(cached) = self.auto_covers.get(&exe)
        {
            return cached.clone();
        }
        let found = discover_cover_for_exe(&exe);
        self.auto_covers.insert(exe, found.clone());
        found
    }

    pub(in crate::Launcher) fn resolve_cover_texture(
        &mut self,
        ctx: &egui::Context,
        idx: usize,
    ) -> Option<egui::TextureHandle>
    {
        let path = self.resolve_cover_path(idx)?;
        self.load_cached_texture(ctx, &path, 1280)
    }

    pub(in crate::Launcher) fn pick_cover_for(&mut self, ctx: &egui::Context, idx: usize)
    {
        if let Some(picked) = rfd::FileDialog::new()
            .add_filter("Image", &["png", "jpg", "jpeg", "webp", "bmp"])
            .pick_file()
        {
            let abs = std::fs::canonicalize(&picked).unwrap_or(picked);
            /*Invalidate any previously cached texture for both old and new paths.*/
            if let Some(old) = self.cfg.library.get(idx).and_then(|e| e.cover.clone())
            {
                let old_p = PathBuf::from(&old);
                let old_canon = std::fs::canonicalize(&old_p).unwrap_or(old_p);
                self.textures.remove(&old_canon);
            }
            self.textures.remove(&abs);

            match load_image_texture(ctx, &abs, 1280)
            {
                Ok(tex) => {
                    self.textures.insert(abs.clone(), Some(tex));
                    if let Some(entry) = self.cfg.library.get_mut(idx)
                    {
                        entry.cover = Some(abs.to_string_lossy().into_owned());
                    }
                    save_config(&self.cfg);
                    self.set_status(Ok("Cover image updated.".into()));
                    ctx.request_repaint();
                }
                Err(err) => {
                    tracing::warn!(path = %abs.display(), error = %err, "launcher: manual cover decode failed");
                    self.set_status(Err(err));
                }
            }
        }
    }

    pub(in crate::Launcher) fn replace_exe_for(&mut self, idx: usize)
    {
        if let Some(picked) = rfd::FileDialog::new()
            .add_filter("Executable", &["exe"])
            .pick_file()
        {
            let exe = picked.to_string_lossy().into_owned();
            if let Some(entry) = self.cfg.library.get_mut(idx)
            {
                entry.title = title_from_exe(&exe);
                entry.exe = exe;
            }
            if idx == self.cfg.selected_game
            {
                self.select_game(idx);
            }
            save_config(&self.cfg);
            self.set_status(Ok("Game file updated.".into()));
        }
    }

    /*1. Floating Top Bar: Left emblem + profile pill, Center 5 glass icon buttons, Right GPU + input + clock.*/
    pub(in crate::Launcher) fn draw_top_bar(&mut self, ui: &mut egui::Ui, bar: egui::Rect)
    {
        let p = ui.painter().clone();
        let cy = bar.center().y;

        /*Left: Circular emblem + SeriesEmu + clickable Series X / Series S pill.*/
        let emblem_c = egui::pos2(bar.min.x + 13.0, cy);
        p.circle_filled(emblem_c, 12.0, Theme::GLASS_CIRCLE);
        p.circle_stroke(emblem_c, 12.0, Stroke::new(1.0_f32, Theme::GLASS_BORDER));
        p.circle_filled(emblem_c, 4.5, Theme::GREEN_LIT);

        let brand_g = p.layout_no_wrap("SeriesEmu".into(), FontId::proportional(15.5), Theme::WHITE);
        let brand_w = brand_g.size().x;
        p.galley(egui::pos2(bar.min.x + 34.0, cy - brand_g.size().y * 0.5), brand_g, Theme::WHITE);

        let sx_allowed = self.gpu.supports_series_x();
        let console_label = if self.cfg.console == 1 && sx_allowed { "Series X" } else { "Series S" };
        let pill_rect = egui::Rect::from_min_size(
            egui::pos2(bar.min.x + 34.0 + brand_w + 14.0, cy - 13.0),
            Vec2::new(78.0, 26.0),
        );
        let pill_resp = ui
            .interact(pill_rect, ui.id().with("ProfilePill"), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let pill_fill = if pill_resp.hovered() { Theme::GLASS_CIRCLE_HOT } else { Theme::GLASS_CIRCLE };
        p.rect_filled(pill_rect, CornerRadius::same(13), pill_fill);
        p.rect_stroke(
            pill_rect,
            CornerRadius::same(13),
            Stroke::new(1.0_f32, if pill_resp.hovered() { Theme::GREEN_LIT } else { Theme::GLASS_BORDER }),
            egui::StrokeKind::Inside,
        );
        p.text(
            pill_rect.center(),
            egui::Align2::CENTER_CENTER,
            console_label,
            FontId::proportional(12.5),
            Theme::WHITE,
        );
        if !sx_allowed
        {
            pill_resp.clone().on_hover_text("Requires 8 GB+ VRAM");
        }
        if pill_resp.clicked()
        {
            let next = 1 - self.cfg.console.min(1);
            if next == 1 && !sx_allowed
            {
                self.set_status(Err("Requires 8 GB+ VRAM.".into()));
            }
            else
            {
                self.cfg.console = next;
                self.sync_active_library_entry();
                save_config(&self.cfg);
            }
        }

        /*Center: 6 circular frosted-glass icon buttons (Library, Screenshots, Display, Graphics, Controls, Settings).*/
        let items: [(GuideBlade, &str, usize); 6] = [
            (GuideBlade::Library, "Library", 0),
            (GuideBlade::Gallery, "Screenshots", 5),
            (GuideBlade::Display, "Display", 1),
            (GuideBlade::Graphics, "Graphics", 2),
            (GuideBlade::Controls, "Controls", 3),
            (GuideBlade::Settings, "Settings", 4),
        ];
        let btn_d = 38.0;
        let btn_gap = 12.0;
        let total_w = items.len() as f32 * btn_d + (items.len() - 1) as f32 * btn_gap;
        let mut cx = bar.center().x - total_w * 0.5 + btn_d * 0.5;

        for (target, tip, icon_kind) in items
        {
            let center = egui::pos2(cx, cy);
            let rect = egui::Rect::from_center_size(center, Vec2::splat(btn_d));
            let resp = ui
                .interact(rect, ui.id().with(("TopIcon", icon_kind)), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(tip);
            let active = self.blade == target;
            let hot = resp.hovered() || active;
            p.circle_filled(
                center,
                btn_d * 0.5,
                if active
                {
                    Theme::GREEN
                }
                else if resp.hovered()
                {
                    Theme::GLASS_CIRCLE_HOT
                }
                else
                {
                    Theme::GLASS_CIRCLE
                },
            );
            p.circle_stroke(
                center,
                btn_d * 0.5,
                Stroke::new(if hot { 1.8_f32 } else { 1.0_f32 }, if hot { Theme::GREEN_LIT } else { Theme::GLASS_BORDER }),
            );
            draw_nav_icon(&p, center, icon_kind, if hot { Theme::WHITE } else { Theme::MUTED });
            if resp.clicked()
            {
                if target == GuideBlade::Gallery && self.blade != GuideBlade::Gallery
                {
                    self.screenshots = scan_screenshots();
                }
                self.blade = if self.blade == target { GuideBlade::None } else { target };
                self.context_tile = None;
            }
            cx += btn_d + btn_gap;
        }

        /*Right: Understated status cluster (GPU • VRAM, controller icon, live clock, optional warning).*/
        let mut rx = bar.max.x;
        let clock_str = local_clock_hhmm();
        let clock_g = p.layout_no_wrap(clock_str, FontId::proportional(13.5), Theme::WHITE);
        rx -= clock_g.size().x;
        p.galley(egui::pos2(rx, cy - clock_g.size().y * 0.5), clock_g, Theme::WHITE);
        rx -= 16.0;

        let pad_center = egui::pos2(rx - 8.0, cy);
        draw_nav_icon(
            &p,
            pad_center,
            3,
            if self.pad_connected { Theme::GREEN_LIT } else { Theme::MUTED },
        );
        let pad_hit = egui::Rect::from_center_size(pad_center, Vec2::splat(24.0));
        ui.interact(pad_hit, ui.id().with("PadStatus"), egui::Sense::hover())
            .on_hover_text(if self.pad_connected { "Xbox Controller" } else { "Keyboard & Mouse" });
        rx -= 28.0;

        if let Some(ref hint) = self.missing_runtime.clone()
        {
            let warn_c = egui::pos2(rx - 9.0, cy);
            let warn_r = egui::Rect::from_center_size(warn_c, Vec2::splat(24.0));
            let wresp = ui
                .interact(warn_r, ui.id().with("RuntimeWarn"), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(hint.as_str());
            p.circle_filled(warn_c, 11.0, Theme::GLASS_CIRCLE);
            p.text(warn_c, egui::Align2::CENTER_CENTER, "!", FontId::proportional(13.0), Theme::WARN);
            if wresp.clicked()
            {
                self.blade = GuideBlade::Settings;
            }
            rx -= 28.0;
        }

        let gpu_text = self.gpu.short_label();
        let gpu_g = p.layout_no_wrap(gpu_text, FontId::proportional(12.5), Theme::MUTED);
        rx -= gpu_g.size().x;
        p.galley(egui::pos2(rx, cy - gpu_g.size().y * 0.5), gpu_g, Theme::MUTED);
    }

    /*2. Open Hero Space: Clean 24px separation above game tiles, solid #107C10 Play button with A badge + Enter hint.*/
    pub(in crate::Launcher) fn draw_hero(&mut self, ui: &mut egui::Ui, area: egui::Rect, prewarming: bool)
    {
        let p = ui.painter().clone();
        let ctx = ui.ctx().clone();

        let (title, subtitle) = if let Some(entry) = self.cfg.library.get(self.cfg.selected_game)
        {
            let console = if self.cfg.console == 1 && self.gpu.supports_series_x()
            {
                "Series X"
            }
            else
            {
                "Series S"
            };
            let preset = match self.cfg.graphics_profile
            {
                0 => "Low",
                1 => "Mid",
                _ => "High",
            };
            (entry.title.clone(), format!("{console}  •  {preset}"))
        }
        else
        {
            ("No game selected".into(), "Add an executable below to get started".into())
        };

        let play_h = 42.0;
        let play_w = 204.0;
        let play_rect = egui::Rect::from_min_size(
            egui::pos2(area.min.x, area.max.y - play_h),
            Vec2::new(play_w, play_h),
        );

        p.text(
            egui::pos2(area.min.x, play_rect.min.y - 34.0),
            egui::Align2::LEFT_BOTTOM,
            title,
            FontId::proportional(30.0),
            Theme::WHITE,
        );
        p.text(
            egui::pos2(area.min.x, play_rect.min.y - 12.0),
            egui::Align2::LEFT_BOTTOM,
            subtitle,
            FontId::proportional(13.5),
            Theme::MUTED,
        );

        let live = !prewarming && self.ready();
        let resp = ui
            .interact(play_rect, ui.id().with("HeroPlay"), egui::Sense::click())
            .on_hover_cursor(if live { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
        let hot = ctx.animate_bool_with_time(ui.id().with("HeroPlayHot"), resp.hovered() && live, 0.12);
        let fill = if live
        {
            lerp_color(Theme::GREEN, Theme::GREEN_HOT, hot)
        }
        else
        {
            Theme::TONAL
        };
        p.rect_filled(play_rect, CornerRadius::same(10), fill);
        if live && hot > 0.01
        {
            p.rect_stroke(
                play_rect.expand(1.0),
                CornerRadius::same(11),
                Stroke::new(1.5_f32, Theme::GREEN_LIT.gamma_multiply(hot)),
                egui::StrokeKind::Outside,
            );
        }

        /*Circular A button badge + Play label + subtle Enter hint.*/
        let a_c = egui::pos2(play_rect.min.x + 24.0, play_rect.center().y);
        p.circle_stroke(
            a_c,
            10.5,
            Stroke::new(1.6_f32, if live { Theme::WHITE } else { Theme::DIM }),
        );
        p.text(
            a_c,
            egui::Align2::CENTER_CENTER,
            "A",
            FontId::proportional(11.5),
            if live { Theme::WHITE } else { Theme::DIM },
        );
        p.text(
            egui::pos2(play_rect.min.x + 44.0, play_rect.center().y),
            egui::Align2::LEFT_CENTER,
            "Play",
            FontId::proportional(16.5),
            if live { Theme::WHITE } else { Theme::DIM },
        );
        p.text(
            egui::pos2(play_rect.max.x - 16.0, play_rect.center().y),
            egui::Align2::RIGHT_CENTER,
            "Enter",
            FontId::proportional(12.0),
            if live { Color32::from_white_alpha(190) } else { Theme::DIM },
        );
        if resp.clicked() && live
        {
            self.trigger_play(&ctx);
        }
    }

    /*3. Horizontal Game Tile Row: Bottom-aligned tiles, smooth diagonal gradient posters (zero hard circles), crisp 2px #2ECC40 border.*/
    pub(in crate::Launcher) fn draw_game_row(&mut self, ui: &mut egui::Ui, area: egui::Rect, prewarming: bool)
    {
        let p = ui.painter().clone();
        let ctx = ui.ctx().clone();

        let focused_size = 172.0_f32.min(area.height());
        let normal_size = 138.0_f32.min(area.height() - 16.0);
        let gap = 14.0;
        let bottom_y = area.max.y;

        let total_tiles = self.cfg.library.len() + 1;
        let mut x = area.min.x;

        for idx in 0..total_tiles
        {
            let is_add = idx == self.cfg.library.len();
            let is_selected = !is_add && idx == self.cfg.selected_game;
            let size = if is_selected { focused_size } else { normal_size };
            if x + size > area.max.x + 2.0
            {
                break;
            }
            let rect = egui::Rect::from_min_size(
                egui::pos2(x, bottom_y - size),
                Vec2::splat(size),
            );
            let resp = ui
                .interact(rect, ui.id().with(("GameTile", idx)), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let focus_t = ctx.animate_bool_with_time(
                ui.id().with(("GameTileLit", idx)),
                is_selected || resp.hovered(),
                0.12,
            );

            if is_selected || resp.hovered()
            {
                let shadow = rect.translate(Vec2::new(0.0, 6.0)).expand(2.0);
                p.rect_filled(
                    shadow,
                    CornerRadius::same(13),
                    Color32::from_rgba_unmultiplied(0, 0, 0, (115.0 * focus_t) as u8),
                );
            }

            if is_add
            {
                p.rect_filled(rect, CornerRadius::same(12), if resp.hovered() { Theme::CARD_HOT } else { Theme::CARD_BG });
                p.rect_stroke(
                    rect,
                    CornerRadius::same(12),
                    Stroke::new(
                        if resp.hovered() { 1.8_f32 } else { 1.0_f32 },
                        if resp.hovered() { Theme::GREEN_LIT } else { Theme::GLASS_BORDER },
                    ),
                    egui::StrokeKind::Inside,
                );
                let c = rect.center() - Vec2::new(0.0, 12.0);
                let plus = Stroke::new(2.2_f32, Theme::GREEN_LIT);
                p.line_segment([c - Vec2::new(12.0, 0.0), c + Vec2::new(12.0, 0.0)], plus);
                p.line_segment([c - Vec2::new(0.0, 12.0), c + Vec2::new(0.0, 12.0)], plus);
                p.text(
                    rect.center() + Vec2::new(0.0, 22.0),
                    egui::Align2::CENTER_CENTER,
                    "Add Game",
                    FontId::proportional(13.5),
                    Theme::WHITE,
                );
                if resp.clicked()
                {
                    self.pick_game();
                }
            }
            else if let Some(entry) = self.cfg.library.get(idx).cloned()
            {
                let inner = rect.shrink(1.0);
                if let Some(tex) = self.resolve_cover_texture(&ctx, idx)
                {
                    /*Render loaded cover art aspect-fill / center-cropped to the tile.*/
                    let uv = aspect_fill_uv(tex.size_vec2(), inner.size());
                    p.rect_filled(rect, CornerRadius::same(12), Theme::TILE);
                    p.image(tex.id(), inner, uv, Color32::WHITE);
                }
                else
                {
                    let (top_c, bot_c) = accent_for_title(&entry.title);
                    p.rect_filled(rect, CornerRadius::same(12), top_c);
                    paint_quad_gradient(
                        &p,
                        inner,
                        lerp_color(top_c, Theme::GREEN, 0.22),
                        top_c,
                        bot_c,
                        Color32::from_rgb(0x0A, 0x0E, 0x13),
                    );
                    let mono: String = entry
                        .title
                        .split_whitespace()
                        .filter_map(|w| w.chars().next())
                        .take(2)
                        .collect::<String>()
                        .to_uppercase();
                    let emblem_pos = egui::pos2(rect.center().x, rect.min.y + size * 0.39);
                    p.text(
                        emblem_pos,
                        egui::Align2::CENTER_CENTER,
                        if mono.is_empty() { "SE".to_owned() } else { mono },
                        FontId::proportional(if is_selected { 38.0 } else { 30.0 }),
                        Color32::from_rgba_unmultiplied(245, 250, 252, 220),
                    );
                }

                /*Smooth dark bottom gradient fade behind the game title.*/
                let fade_rect = egui::Rect::from_min_max(
                    egui::pos2(inner.min.x, inner.max.y - 62.0),
                    inner.max,
                );
                paint_quad_gradient(
                    &p,
                    fade_rect,
                    Color32::from_rgba_unmultiplied(8, 11, 16, 0),
                    Color32::from_rgba_unmultiplied(8, 11, 16, 0),
                    Color32::from_rgba_unmultiplied(8, 11, 16, 225),
                    Color32::from_rgba_unmultiplied(8, 11, 16, 225),
                );
                p.text(
                    egui::pos2(rect.min.x + 12.0, rect.max.y - 26.0),
                    egui::Align2::LEFT_BOTTOM,
                    tail(&entry.title, if is_selected { 18 } else { 14 }),
                    FontId::proportional(if is_selected { 14.5 } else { 13.0 }),
                    Theme::WHITE,
                );
                let tag = if entry.console == 1 && self.gpu.supports_series_x() { "Series X" } else { "Series S" };
                p.text(
                    egui::pos2(rect.min.x + 12.0, rect.max.y - 10.0),
                    egui::Align2::LEFT_BOTTOM,
                    tag,
                    FontId::proportional(11.0),
                    Theme::MUTED,
                );

                /*Crisp 2px #2ECC40 outline with 12px rounded corners on focused/hovered tile.*/
                if focus_t > 0.01
                {
                    p.rect_stroke(
                        rect.expand(1.5),
                        CornerRadius::same(12),
                        Stroke::new(if is_selected { 2.0_f32 } else { 1.5_f32 }, Theme::GREEN_LIT.gamma_multiply(focus_t)),
                        egui::StrokeKind::Outside,
                    );
                }
                else
                {
                    p.rect_stroke(
                        rect,
                        CornerRadius::same(12),
                        Stroke::new(1.0_f32, Theme::GLASS_BORDER),
                        egui::StrokeKind::Inside,
                    );
                }

                if resp.clicked()
                {
                    self.context_tile = None;
                    if is_selected && !prewarming
                    {
                        self.trigger_play(&ctx);
                    }
                    else
                    {
                        self.select_game(idx);
                        save_config(&self.cfg);
                    }
                }
                if resp.secondary_clicked()
                {
                    self.select_game(idx);
                    self.context_tile = Some(idx);
                }
            }

            x += size + gap;
        }

        if let Some(tile_idx) = self.context_tile
        {
            if tile_idx < self.cfg.library.len()
            {
                let mut close_menu = false;
                egui::Area::new(egui::Id::new("TileContextMenu"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(egui::pos2(area.min.x + 4.0, area.min.y - 46.0))
                    .show(&ctx, |ui| {
                        egui::Frame::new()
                            .fill(Theme::BLADE_BG)
                            .stroke(Stroke::new(1.0_f32, Theme::BLADE_BORDER))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    if tonal_button(ui, "Set Cover Image", true)
                                    {
                                        self.pick_cover_for(&ctx, tile_idx);
                                        close_menu = true;
                                    }
                                    if tonal_button(ui, "Change File", true)
                                    {
                                        self.replace_exe_for(tile_idx);
                                        close_menu = true;
                                    }
                                    if tonal_button(ui, "Remove", true)
                                    {
                                        self.remove_game(tile_idx);
                                        close_menu = true;
                                    }
                                    if tonal_button(ui, "Close", true)
                                    {
                                        close_menu = true;
                                    }
                                });
                            });
                    });
                if close_menu
                {
                    self.context_tile = None;
                }
            }
            else
            {
                self.context_tile = None;
            }
        }
    }

    /*4. Bottom 4-Card Strip: Equal height, 16px padding, 12px radius, #141922@88%, segmented Preset track + borderless tonal buttons.*/
    pub(in crate::Launcher) fn draw_bottom_cards(
        &mut self,
        ui: &mut egui::Ui,
        area: egui::Rect,
        prewarm: &PrewarmState,
    )
    {
        let p = ui.painter().clone();
        let ctx = ui.ctx().clone();
        let gap = Theme::GAP;
        let card_w = (area.width() - gap * 3.0) * 0.25;
        let card_h = area.height();
        let pad = 16.0;

        let make_card = |col: usize| -> egui::Rect {
            let r = egui::Rect::from_min_size(
                egui::pos2(area.min.x + col as f32 * (card_w + gap), area.min.y),
                Vec2::new(card_w, card_h),
            );
            p.rect_filled(r, CornerRadius::same(12), Theme::CARD_BG);
            p.rect_stroke(r, CornerRadius::same(12), Stroke::new(1.0_f32, Theme::GLASS_BORDER), egui::StrokeKind::Inside);
            r
        };

        /*Card 1: Preset (unified recessed segmented track Low / Mid / High).*/
        {
            let r = make_card(0);
            p.text(r.min + Vec2::new(pad, 14.0), egui::Align2::LEFT_TOP, "Preset", FontId::proportional(12.5), Theme::MUTED);
            let active_name = match self.cfg.graphics_profile
            {
                0 => "Low",
                1 => "Mid",
                _ => "High",
            };
            p.text(r.min + Vec2::new(pad, 34.0), egui::Align2::LEFT_TOP, active_name, FontId::proportional(19.0), Theme::WHITE);
            let track_rect = egui::Rect::from_min_max(
                egui::pos2(r.min.x + pad, r.max.y - 46.0),
                egui::pos2(r.max.x - pad, r.max.y - 12.0),
            );
            if let Some(v) = draw_segmented_track(
                ui,
                ui.id().with("CardPresetTrack"),
                track_rect,
                true,
                self.cfg.graphics_profile,
                &[(0u8, "Low"), (1u8, "Mid"), (2u8, "High")],
            )
            {
                self.cfg.graphics_profile = v;
                self.sync_active_library_entry();
                save_config(&self.cfg);
            }
        }

        /*Card 2: Shader Cache (inline green progress bar while compiling, borderless tonal buttons otherwise).*/
        {
            let r = make_card(1);
            p.text(r.min + Vec2::new(pad, 14.0), egui::Align2::LEFT_TOP, "Shader Cache", FontId::proportional(12.5), Theme::MUTED);
            match prewarm
            {
                PrewarmState::Running(prog) => {
                    let pct = prog.fraction.map_or(0.0, |f| (f * 100.0).clamp(0.0, 100.0));
                    let remaining = prog.total.saturating_sub(prog.done);
                    let line = if prog.total > 0
                    {
                        format!("{pct:.0}%  •  {remaining} left")
                    }
                    else
                    {
                        "Preparing...".into()
                    };
                    p.text(r.min + Vec2::new(pad, 36.0), egui::Align2::LEFT_TOP, line, FontId::proportional(15.0), Theme::GREEN_LIT);
                    let bar = egui::Rect::from_min_size(
                        egui::pos2(r.min.x + pad, r.max.y - 26.0),
                        Vec2::new(r.width() - pad * 2.0, 8.0),
                    );
                    p.rect_filled(bar, CornerRadius::same(4), Theme::TRACK_BG);
                    let frac = prog.fraction.unwrap_or_else(|| (prog.started.elapsed().as_secs_f32() * 0.45) % 1.0);
                    let fill = egui::Rect::from_min_size(bar.min, Vec2::new(bar.width() * frac.clamp(0.04, 1.0), 8.0));
                    p.rect_filled(fill, CornerRadius::same(4), Theme::GREEN_LIT);
                }
                _ => {
                    p.text(
                        r.min + Vec2::new(pad, 34.0),
                        egui::Align2::LEFT_TOP,
                        format_size_label(self.cache_bytes),
                        FontId::proportional(17.5),
                        Theme::WHITE,
                    );
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(egui::Rect::from_min_max(r.min + Vec2::new(pad, card_h - 46.0), r.max - Vec2::new(pad, 12.0)))
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    if tonal_button(&mut child, "Compile", true)
                    {
                        save_config(&self.cfg);
                        start_prewarm(&self.cfg, self.prewarm.clone(), ctx.clone());
                    }
                    child.add_space(6.0);
                    if tonal_button(&mut child, "Clear", true)
                    {
                        start_clear_cache(self.prewarm.clone(), ctx.clone());
                    }
                }
            }
        }

        /*Card 3: Saves (borderless tonal Open, Backup, Import).*/
        {
            let r = make_card(2);
            p.text(r.min + Vec2::new(pad, 14.0), egui::Align2::LEFT_TOP, "Saves", FontId::proportional(12.5), Theme::MUTED);
            p.text(r.min + Vec2::new(pad, 36.0), egui::Align2::LEFT_TOP, "Local save files", FontId::proportional(15.5), Theme::WHITE);
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(egui::Rect::from_min_max(r.min + Vec2::new(pad, card_h - 46.0), r.max - Vec2::new(pad, 12.0)))
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            if tonal_button(&mut child, "Open", true)
            {
                let res = match saves_dir()
                {
                    Some(dir) => {
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                        Ok("Opened saves folder.".into())
                    }
                    None => Err("Could not find saves folder.".into()),
                };
                self.set_status(res);
            }
            child.add_space(6.0);
            if tonal_button(&mut child, "Backup", true)
            {
                let res = backup_saves_now();
                self.set_status(res);
            }
            child.add_space(6.0);
            if tonal_button(&mut child, "Import", true)
            {
                if let Some(zip) = rfd::FileDialog::new().add_filter("Save Archive", &["zip"]).pick_file()
                {
                    let res = import_saves_zip(&zip);
                    self.set_status(res);
                }
                else if let Some(folder) = rfd::FileDialog::new().pick_folder()
                {
                    let res = import_saves_from(&folder);
                    self.set_status(res);
                }
            }
        }

        /*Card 4: Debug Log (real pill toggle switch in top-right + tonal Open Logs & Zip).*/
        {
            let r = make_card(3);
            p.text(r.min + Vec2::new(pad, 14.0), egui::Align2::LEFT_TOP, "Debug Log", FontId::proportional(12.5), Theme::MUTED);
            p.text(
                r.min + Vec2::new(pad, 34.0),
                egui::Align2::LEFT_TOP,
                if self.cfg.debug_mode { "Enabled" } else { "Off" },
                FontId::proportional(17.5),
                if self.cfg.debug_mode { Theme::GREEN_LIT } else { Theme::WHITE },
            );
            let toggle_rect = egui::Rect::from_min_size(
                egui::pos2(r.max.x - pad - 42.0, r.min.y + 18.0),
                Vec2::new(42.0, 24.0),
            );
            if draw_pill_toggle(ui, ui.id().with("CardDebugToggle"), toggle_rect, true, self.cfg.debug_mode)
            {
                self.cfg.debug_mode = !self.cfg.debug_mode;
                save_config(&self.cfg);
            }
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(egui::Rect::from_min_max(r.min + Vec2::new(pad, card_h - 46.0), r.max - Vec2::new(pad, 12.0)))
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            if tonal_button(&mut child, "Open Logs", true)
            {
                let target = SeriesEmuCore::System::DebugMode::latest_debug_dir()
                    .or_else(SeriesEmuCore::System::AppPaths::LogsDir);
                let res = match target
                {
                    Some(path) if path.exists() => {
                        let _ = std::process::Command::new("explorer").arg(&path).spawn();
                        Ok("Opened logs folder.".into())
                    }
                    _ => Err("No debug logs yet.".into()),
                };
                self.set_status(res);
            }
            child.add_space(6.0);
            if tonal_button(&mut child, "Zip", true)
            {
                let res = export_debug_zip();
                self.set_status(res);
            }
        }
    }

    /*5. Opaque 96% Console Guide Overlay Blades (440px wide, zero text bleed-through, sticky header, smooth scroll).*/
    pub(in crate::Launcher) fn draw_guide_blade(&mut self, ctx: &egui::Context, prewarming: bool)
    {
        if self.blade == GuideBlade::None
        {
            return;
        }
        let screen = ctx.screen_rect();
        let blade_w = 440.0_f32.min(screen.width() * 0.48);
        let backdrop_rect = egui::Rect::from_min_max(
            screen.min,
            egui::pos2(screen.max.x - blade_w, screen.max.y),
        );

        /*Dark scrim (rgba(6, 8, 12, 0.72)) over the dashboard; clicking outside closes the blade.*/
        egui::Area::new(egui::Id::new("GuideBackdrop"))
            .order(egui::Order::Middle)
            .fixed_pos(backdrop_rect.min)
            .show(ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(backdrop_rect.size(), egui::Sense::click());
                ui.painter().rect_filled(r, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(6, 8, 12, 184));
                /*Soft left shadow gradient along the blade edge.*/
                let shadow_r = egui::Rect::from_min_max(
                    egui::pos2(r.max.x - 24.0, r.min.y),
                    r.max,
                );
                paint_quad_gradient(
                    ui.painter(),
                    shadow_r,
                    Color32::from_rgba_unmultiplied(0, 0, 0, 0),
                    Color32::from_rgba_unmultiplied(0, 0, 0, 140),
                    Color32::from_rgba_unmultiplied(0, 0, 0, 0),
                    Color32::from_rgba_unmultiplied(0, 0, 0, 140),
                );
                if resp.clicked()
                {
                    self.blade = GuideBlade::None;
                }
            });

        let blade_rect = egui::Rect::from_min_max(
            egui::pos2(screen.max.x - blade_w, screen.min.y),
            screen.max,
        );

        egui::Area::new(egui::Id::new("GuideBladePanel"))
            .order(egui::Order::Foreground)
            .fixed_pos(blade_rect.min)
            .show(ctx, |ui| {
                let p = ui.painter();
                p.rect_filled(blade_rect, CornerRadius::ZERO, Theme::BLADE_BG);
                p.line_segment(
                    [blade_rect.left_top(), blade_rect.left_bottom()],
                    Stroke::new(1.0_f32, Theme::BLADE_BORDER),
                );

                egui::Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(Margin { left: 26, right: 26, top: 36, bottom: 22 })
                    .show(ui, |ui| {
                        let inner_size = blade_rect.size() - Vec2::new(52.0, 58.0);
                        ui.set_min_size(inner_size);
                        ui.set_max_size(inner_size);

                        /*Sticky Header: 22px title left, Esc / B + borderless tonal Close right.*/
                        let header = match self.blade
                        {
                            GuideBlade::Library => "Library",
                            GuideBlade::Gallery => "Screenshots",
                            GuideBlade::Display => "Display",
                            GuideBlade::Graphics => "Graphics",
                            GuideBlade::Controls => "Controls",
                            GuideBlade::Settings => "Settings",
                            GuideBlade::None => "",
                        };
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(header).color(Theme::WHITE).size(22.0));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if tonal_button(ui, "Close", true)
                                {
                                    self.blade = GuideBlade::None;
                                }
                                ui.add_space(10.0);
                                ui.label(RichText::new("Esc / B").color(Theme::SECTION_HDR).size(12.0));
                            });
                        });
                        ui.add_space(14.0);
                        let (div_r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), egui::Sense::hover());
                        ui.painter().rect_filled(div_r, CornerRadius::ZERO, Theme::DIVIDER);
                        ui.add_space(16.0);

                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                match self.blade
                                {
                                    GuideBlade::Library => self.blade_library(ui),
                                    GuideBlade::Gallery => self.blade_gallery(ui),
                                    GuideBlade::Display => self.blade_display(ui),
                                    GuideBlade::Graphics => self.blade_graphics(ui, prewarming),
                                    GuideBlade::Controls => self.blade_controls(ui),
                                    GuideBlade::Settings => self.blade_settings(ui),
                                    GuideBlade::None => {}
                                }
                            });
                    });
            });
    }

    fn blade_library(&mut self, ui: &mut egui::Ui)
    {
        blade_section_header(ui, "GAMES");
        if accent_button(ui, "+ Add Game", true)
        {
            self.pick_game();
        }
        ui.add_space(14.0);
        let len = self.cfg.library.len();
        let mut to_remove = None;
        for idx in 0..len
        {
            let entry = self.cfg.library[idx].clone();
            let active = idx == self.cfg.selected_game;
            blade_row_container(ui, active, |ui| {
                ui.label(RichText::new(&entry.title).color(Theme::WHITE).size(15.0));
                ui.add_space(2.0);
                ui.label(RichText::new(tail(&entry.exe, 46)).color(Theme::MUTED).size(11.5));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if tonal_button(ui, if active { "Selected" } else { "Select" }, !active)
                    {
                        self.select_game(idx);
                        save_config(&self.cfg);
                    }
                    ui.add_space(4.0);
                    if tonal_button(ui, "Cover", true)
                    {
                        let ctx = ui.ctx().clone();
                        self.pick_cover_for(&ctx, idx);
                    }
                    ui.add_space(4.0);
                    if tonal_button(ui, "Remove", true)
                    {
                        to_remove = Some(idx);
                    }
                });
            });
            ui.add_space(10.0);
        }
        if let Some(idx) = to_remove
        {
            self.remove_game(idx);
        }
    }

    fn blade_gallery(&mut self, ui: &mut egui::Ui)
    {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            if tonal_button(ui, "Open Folder", true)
            {
                let res = match screenshots_dir()
                {
                    Some(dir) => {
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                        Ok("Opened screenshots folder.".into())
                    }
                    None => Err("Could not locate screenshots folder.".into()),
                };
                self.set_status(res);
            }
            ui.add_space(6.0);
            if tonal_button(ui, "Refresh", true)
            {
                self.screenshots = scan_screenshots();
            }
        });
        ui.add_space(14.0);

        if self.screenshots.is_empty()
        {
            blade_row_container(ui, false, |ui| {
                ui.label(RichText::new("No screenshots yet").color(Theme::WHITE).size(14.0));
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Press F12 in-game to capture a full-resolution PNG screenshot.")
                        .color(Theme::MUTED)
                        .size(12.0),
                );
            });
            return;
        }

        let paths = self.screenshots.clone();
        let avail_w = ui.available_width();
        let gap = 10.0;
        let thumb_w = ((avail_w - gap) * 0.5).max(120.0);
        let thumb_h = (thumb_w * 9.0 / 16.0).round();

        for row_chunk in paths.chunks(2)
        {
            ui.horizontal(|ui| {
                for (col, path) in row_chunk.iter().enumerate()
                {
                    if col > 0
                    {
                        ui.add_space(gap);
                    }
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(thumb_w, thumb_h), egui::Sense::click());
                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    let p = ui.painter();
                    p.rect_filled(rect, CornerRadius::same(8), Theme::TILE);
                    if let Some(tex) = self.load_cached_texture(&ctx, path, 512)
                    {
                        let uv = aspect_fill_uv(tex.size_vec2(), rect.size());
                        p.image(tex.id(), rect.shrink(1.0), uv, Color32::WHITE);
                    }
                    let border_col = if resp.hovered() { Theme::GREEN_LIT } else { Theme::GLASS_BORDER };
                    p.rect_stroke(
                        rect,
                        CornerRadius::same(8),
                        Stroke::new(if resp.hovered() { 1.8_f32 } else { 1.0_f32 }, border_col),
                        egui::StrokeKind::Inside,
                    );
                    if resp.clicked()
                    {
                        let _ = std::process::Command::new("explorer").arg(path).spawn();
                    }
                }
            });
            ui.add_space(gap);
        }
    }

    fn blade_display(&mut self, ui: &mut egui::Ui)
    {
        blade_section_header(ui, "OUTPUT");
        if let Some(v) = segmented_setting_row(
            ui,
            "Resolution",
            None,
            true,
            self.cfg.resolution,
            &[(0, "720p"), (1, "900p"), (2, "1080p"), (3, "1440p")],
        )
        {
            self.cfg.resolution = v;
            save_config(&self.cfg);
        }
        if let Some(v) = segmented_setting_row(
            ui,
            "Window Mode",
            None,
            true,
            self.cfg.borderless,
            &[(true, "Borderless"), (false, "Windowed")],
        )
        {
            self.cfg.borderless = v;
            save_config(&self.cfg);
        }
        if let Some(v) = segmented_setting_row(
            ui,
            "FPS Cap",
            None,
            true,
            self.cfg.fps_cap,
            &[(0, "Off"), (30, "30"), (60, "60")],
        )
        {
            self.cfg.fps_cap = v;
            save_config(&self.cfg);
        }

        ui.add_space(8.0);
        blade_section_header(ui, "UPSCALING & PERFORMANCE");
        let up = self.cfg.upscaler();
        if let Some(v) = segmented_setting_row(
            ui,
            "Upscaler",
            None,
            true,
            up,
            &[(UP_DLSS, "DLSS"), (UP_FSR, "FSR"), (UP_OFF, "Off")],
        )
        {
            self.cfg.upscaler = Some(v);
            if v != UP_OFF && self.cfg.dlss_mode == 0
            {
                self.cfg.dlss_mode = 2;
            }
            save_config(&self.cfg);
        }
        let up = self.cfg.upscaler();
        let native = if up == UP_FSR { "Native" } else { "DLAA" };
        if let Some(v) = segmented_setting_row(
            ui,
            "Quality",
            if up == UP_OFF { Some("Enable DLSS or FSR first") } else { None },
            up != UP_OFF,
            self.cfg.dlss_mode.max(1),
            &[(1, native), (2, "Quality"), (3, "Balanced"), (4, "Perf"), (5, "Ultra")],
        )
        {
            self.cfg.dlss_mode = v;
            save_config(&self.cfg);
        }

        let use_dlss_fg = self.gpu.is_nvidia && up == UP_DLSS;
        let fg_vram_ok = self.gpu.supports_frame_gen(use_dlss_fg);
        let fg_ok = (up == UP_DLSS || up == UP_FSR) && fg_vram_ok;
        let fg_tip = if !fg_vram_ok
        {
            Some("Requires 8 GB+ VRAM")
        }
        else if up == UP_OFF
        {
            Some("Enable DLSS or FSR first")
        }
        else
        {
            None
        };
        if let Some(v) = segmented_setting_row(
            ui,
            "Frame Generation",
            fg_tip,
            fg_ok,
            if fg_ok { self.cfg.fg_times } else { 0 },
            if use_dlss_fg
            {
                &[(0, "Off"), (2, "2x"), (3, "3x"), (4, "4x")]
            }
            else
            {
                &[(0, "Off"), (2, "2x")]
            },
        )
        {
            self.cfg.fg_times = v;
            save_config(&self.cfg);
        }

        let fg_needs_reflex = fg_ok && use_dlss_fg && self.cfg.fg_times >= 2;
        if let Some(v) = pill_toggle_row(
            ui,
            "NVIDIA Reflex",
            if fg_needs_reflex { Some("Kept on while Frame Generation is active") } else { Some("Reduces input latency on NVIDIA GPUs") },
            !fg_needs_reflex,
            self.cfg.reflex || fg_needs_reflex,
        )
        {
            self.cfg.reflex = v;
            save_config(&self.cfg);
        }

        let sharp_f = self.cfg.sharpening.min(10) as f32 / 10.0;
        let sharp_label = if self.cfg.sharpening == 0 { "Off".into() } else { format!("{sharp_f:.2}") };
        if let Some(next) = slider_setting_row(
            ui,
            "Sharpening",
            None,
            true,
            sharp_f,
            0.0..=1.0,
            &sharp_label,
        )
        {
            self.cfg.sharpening = (next * 10.0).round().clamp(0.0, 10.0) as u32;
            save_config(&self.cfg);
        }
    }

    fn blade_graphics(&mut self, ui: &mut egui::Ui, prewarming: bool)
    {
        blade_section_header(ui, "QUALITY & LIGHTING");
        let sx_ok = self.gpu.supports_series_x();
        if let Some(v) = segmented_setting_row(
            ui,
            "Console Profile",
            if sx_ok { None } else { Some("Requires 8 GB+ VRAM") },
            sx_ok,
            if sx_ok { self.cfg.console } else { 0 },
            &[(0, "Series S"), (1, "Series X")],
        )
        {
            self.cfg.console = v;
            self.sync_active_library_entry();
            save_config(&self.cfg);
        }
        if let Some(v) = segmented_setting_row(
            ui,
            "Preset",
            Some("Applies on next game launch"),
            true,
            self.cfg.graphics_profile,
            &[(0, "Low"), (1, "Mid"), (2, "High")],
        )
        {
            self.cfg.graphics_profile = v;
            self.sync_active_library_entry();
            save_config(&self.cfg);
        }
        let rt_ok = self.gpu.supports_ray_tracing();
        if let Some(v) = pill_toggle_row(
            ui,
            "Ray Tracing",
            if rt_ok { Some("Hardware-accelerated lighting and reflections") } else { Some("Requires 8 GB+ VRAM") },
            rt_ok,
            rt_ok && self.cfg.ray_tracing,
        )
        {
            self.cfg.ray_tracing = v;
            save_config(&self.cfg);
        }

        ui.add_space(8.0);
        blade_section_header(ui, "SHADER CACHE");
        blade_row_container(ui, false, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new("Compiled Shaders").color(Theme::WHITE).size(14.0));
                    ui.label(RichText::new(format_size_label(self.cache_bytes)).color(Theme::MUTED).size(12.0));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if tonal_button(ui, "Clear", !prewarming)
                    {
                        start_clear_cache(self.prewarm.clone(), ui.ctx().clone());
                    }
                    ui.add_space(6.0);
                    if tonal_button(ui, if prewarming { "Compiling..." } else { "Compile" }, !prewarming)
                    {
                        save_config(&self.cfg);
                        start_prewarm(&self.cfg, self.prewarm.clone(), ui.ctx().clone());
                    }
                });
            });
        });
    }

    fn blade_controls(&mut self, ui: &mut egui::Ui)
    {
        blade_section_header(ui, "ACTIVE INPUT");
        blade_row_container(ui, false, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Input Device").color(Theme::WHITE).size(14.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (label, col) = if self.pad_connected
                    {
                        ("Xbox Controller", Theme::GREEN_LIT)
                    }
                    else
                    {
                        ("Keyboard & Mouse", Theme::MUTED)
                    };
                    ui.label(RichText::new(label).color(col).size(13.0));
                });
            });
        });
        ui.add_space(10.0);

        let sens_label = format!("{:.2}x", self.cfg.mouse_sens);
        if let Some(next) = slider_setting_row(
            ui,
            "Mouse Sensitivity",
            Some("Camera speed for mouse and keyboard"),
            true,
            self.cfg.mouse_sens,
            0.2..=3.0,
            &sens_label,
        )
        {
            self.cfg.mouse_sens = (next * 20.0).round() / 20.0;
            save_config(&self.cfg);
        }

        ui.add_space(8.0);
        blade_section_header(ui, "SHORTCUTS");
        for (action, keycap) in [
            ("Performance Overlay", "F10"),
            ("Borderless Fullscreen", "F11"),
            ("Save Screenshot", "F12"),
        ]
        {
            blade_row_container(ui, false, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(action).color(Theme::WHITE).size(13.5));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::new(42.0, 24.0), egui::Sense::hover());
                        ui.painter().rect_filled(r, CornerRadius::same(6), Theme::TRACK_BG);
                        ui.painter().rect_stroke(r, CornerRadius::same(6), Stroke::new(1.0_f32, Theme::GLASS_BORDER), egui::StrokeKind::Inside);
                        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, keycap, FontId::proportional(12.0), Theme::WHITE);
                    });
                });
            });
            ui.add_space(8.0);
        }

        ui.add_space(6.0);
        blade_section_header(ui, "BUTTON PROMPTS");
        let mut result = None;
        blade_row_container(ui, false, |ui| {
            ui.label(RichText::new("On-Screen Icons").color(Theme::WHITE).size(14.0));
            ui.label(RichText::new("Swap controller prompts for keyboard & mouse").color(Theme::MUTED).size(12.0));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if tonal_button(ui, "PC Icons", true)
                {
                    result = Some(match crate::Icons::data_rpf_from_exe(&self.cfg.exe)
                    {
                        Some(rpf) => crate::Icons::patch_pc_icons_auto(&rpf).map_err(|e| format!("Failed: {e}")),
                        None => Err("Select a game first.".into()),
                    });
                }
                ui.add_space(6.0);
                if tonal_button(ui, "Backup", true)
                {
                    result = Some(match crate::Icons::data_rpf_from_exe(&self.cfg.exe)
                    {
                        Some(rpf) => crate::Icons::ensure_backup(&rpf)
                            .map(|_| "Original icons backed up.".into())
                            .map_err(|e| format!("Backup failed: {e}")),
                        None => Err("Select a game first.".into()),
                    });
                }
                ui.add_space(6.0);
                let has_bak = crate::Icons::backup_file_path().exists();
                if tonal_button(ui, "Restore", has_bak)
                {
                    result = Some(match crate::Icons::data_rpf_from_exe(&self.cfg.exe)
                    {
                        Some(rpf) => crate::Icons::restore_xbox_icons(&rpf).map_err(|e| format!("Restore failed: {e}")),
                        None => Err("Select a game first.".into()),
                    });
                }
            });
        });
        if let Some(r) = result
        {
            self.set_status(r);
        }
    }

    fn blade_settings(&mut self, ui: &mut egui::Ui)
    {
        /*Section 1: System (passive read-only GPU + VRAM + active FG backend).*/
        blade_section_header(ui, "SYSTEM");
        let fg_text = if self.cfg.fg_times >= 2
        {
            if self.gpu.is_nvidia && self.cfg.upscaler() == UP_DLSS
            {
                "DLSS Frame Generation"
            }
            else
            {
                "AMD FSR 3 Frame Generation"
            }
        }
        else
        {
            "Off"
        };
        blade_row_container(ui, false, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Graphics Card").color(Theme::MUTED).size(13.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(self.gpu.short_label()).color(Theme::WHITE).size(13.0));
                });
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Frame Generation").color(Theme::MUTED).size(13.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(fg_text).color(Theme::WHITE).size(13.0));
                });
            });
        });

        /*Section 2: Runtime Files (clean status rows, Open Folder only when missing).*/
        ui.add_space(16.0);
        blade_section_header(ui, "RUNTIME FILES");
        let statuses = runtime_file_status();
        let any_missing = statuses.iter().any(|(_, ok)| !*ok);
        blade_row_container(ui, false, |ui| {
            for (idx, (name, present)) in statuses.iter().enumerate()
            {
                if idx > 0
                {
                    ui.add_space(8.0);
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new(*name).color(Theme::WHITE).size(13.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (txt, col) = if *present
                        {
                            ("Installed", Theme::GREEN_LIT)
                        }
                        else
                        {
                            ("Not found", Theme::WARN)
                        };
                        ui.label(RichText::new(txt).color(col).size(12.5));
                    });
                });
            }
            if any_missing
            {
                ui.add_space(10.0);
                if tonal_button(ui, "Open Folder", true)
                {
                    let _ = std::process::Command::new("explorer").arg(repo_dir()).spawn();
                }
            }
        });

        /*Section 3: Diagnostics (pill toggle switches + side-by-side tonal Open Logs & Export Zip).*/
        ui.add_space(16.0);
        blade_section_header(ui, "DIAGNOSTICS");
        if let Some(v) = pill_toggle_row(
            ui,
            "Debug Logging",
            Some("Writes session logs and frame timings when enabled"),
            true,
            self.cfg.debug_mode,
        )
        {
            self.cfg.debug_mode = v;
            save_config(&self.cfg);
        }
        if let Some(v) = pill_toggle_row(
            ui,
            "GPU Validation",
            Some("Extra graphics checks while Debug Logging is on (slower)"),
            self.cfg.debug_mode,
            self.cfg.debug_mode && self.cfg.gpu_validation,
        )
        {
            self.cfg.gpu_validation = v;
            save_config(&self.cfg);
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if tonal_button(ui, "Open Logs", true)
            {
                let target = SeriesEmuCore::System::DebugMode::latest_debug_dir()
                    .or_else(SeriesEmuCore::System::AppPaths::LogsDir);
                let res = match target
                {
                    Some(path) if path.exists() => {
                        let _ = std::process::Command::new("explorer").arg(&path).spawn();
                        Ok("Opened logs folder.".into())
                    }
                    _ => Err("No debug logs yet.".into()),
                };
                self.set_status(res);
            }
            ui.add_space(8.0);
            if tonal_button(ui, "Export Zip", true)
            {
                let res = export_debug_zip();
                self.set_status(res);
            }
        });
    }

    pub(in crate::Launcher) fn draw_bottom_hints(&self, p: &egui::Painter, screen: egui::Rect)
    {
        let y = screen.max.y - 16.0;
        let text = "← → Navigate    •    A / Enter Play    •    Tab Menu    •    B / Esc Back";
        p.text(
            egui::pos2(screen.min.x + 36.0, y),
            egui::Align2::LEFT_CENTER,
            text,
            FontId::proportional(12.0),
            Theme::LEGEND,
        );
        if let Some((ref msg, col, at)) = self.status
            && at.elapsed().as_secs_f32() < 5.0
        {
            let short = if msg.chars().count() > 56
            {
                format!("{}…", msg.chars().take(55).collect::<String>())
            }
            else
            {
                msg.clone()
            };
            p.text(
                egui::pos2(screen.max.x - 36.0, y),
                egui::Align2::RIGHT_CENTER,
                short,
                FontId::proportional(12.5),
                col,
            );
        }
    }
}

/*Shared console settings primitives: section header, row container, animated pill toggle, unified recessed segmented track, and horizontal slider.*/

fn blade_section_header(ui: &mut egui::Ui, label: &str)
{
    ui.label(RichText::new(label).color(Theme::SECTION_HDR).size(11.0));
    ui.add_space(8.0);
}

fn blade_row_container(ui: &mut egui::Ui, highlighted: bool, content: impl FnOnce(&mut egui::Ui))
{
    let frame = egui::Frame::new()
        .fill(if highlighted { Theme::ROW_HOT } else { Theme::ROW_BG })
        .stroke(Stroke::new(
            1.0_f32,
            if highlighted { Theme::GREEN_LIT } else { Color32::TRANSPARENT },
        ))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(14));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        content(ui);
    });
}

fn draw_pill_toggle(ui: &mut egui::Ui, id: egui::Id, rect: egui::Rect, enabled: bool, on: bool) -> bool
{
    let resp = ui
        .interact(rect, id, egui::Sense::click())
        .on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
    let t = ui.ctx().animate_bool_with_time(id.with("Anim"), on, 0.14);
    let track_col = if !enabled
    {
        Theme::TRACK_BG
    }
    else
    {
        lerp_color(Theme::TOGGLE_OFF, Theme::GREEN, t)
    };
    let radius = rect.height() * 0.5;
    ui.painter().rect_filled(rect, CornerRadius::same(radius as u8), track_col);
    if enabled && resp.hovered()
    {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            CornerRadius::same((radius + 1.0) as u8),
            Stroke::new(1.2_f32, Theme::GREEN_LIT),
            egui::StrokeKind::Outside,
        );
    }
    let thumb_r = radius - 3.5;
    let thumb_x = egui::lerp((rect.min.x + radius)..=(rect.max.x - radius), t);
    let thumb_col = if enabled { Theme::WHITE } else { Theme::DIM };
    ui.painter().circle_filled(egui::pos2(thumb_x, rect.center().y), thumb_r, thumb_col);
    enabled && resp.clicked()
}

fn pill_toggle_row(
    ui: &mut egui::Ui,
    title: &str,
    subtitle: Option<&str>,
    enabled: bool,
    value: bool,
) -> Option<bool>
{
    let mut changed = None;
    blade_row_container(ui, false, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(title).color(if enabled { Theme::WHITE } else { Theme::DIM }).size(14.0));
                if let Some(sub) = subtitle
                {
                    ui.label(RichText::new(sub).color(Theme::MUTED).size(11.5));
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(42.0, 24.0), egui::Sense::hover());
                if draw_pill_toggle(ui, ui.id().with(("Toggle", title)), rect, enabled, value)
                {
                    changed = Some(!value);
                }
            });
        });
    });
    ui.add_space(10.0);
    changed
}

fn draw_segmented_track<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id: egui::Id,
    rect: egui::Rect,
    enabled: bool,
    value: T,
    options: &[(T, &str)],
) -> Option<T>
{
    if options.is_empty()
    {
        return None;
    }
    let p = ui.painter().clone();
    p.rect_filled(rect, CornerRadius::same(8), Theme::TRACK_BG);

    let pad = 3.0;
    let inner = rect.shrink(pad);
    let seg_w = inner.width() / options.len() as f32;
    let mut picked = None;

    for (idx, &(opt_val, label)) in options.iter().enumerate()
    {
        let seg = egui::Rect::from_min_size(
            egui::pos2(inner.min.x + idx as f32 * seg_w, inner.min.y),
            Vec2::new(seg_w, inner.height()),
        );
        let resp = ui
            .interact(seg, id.with(idx), egui::Sense::click())
            .on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
        let active = opt_val == value;
        if active
        {
            let fill = if enabled { Theme::GREEN } else { Theme::TOGGLE_OFF };
            p.rect_filled(seg, CornerRadius::same(6), fill);
        }
        else if enabled && resp.hovered()
        {
            p.rect_filled(seg, CornerRadius::same(6), Theme::TONAL);
        }
        let text_col = if !enabled
        {
            Theme::DIM
        }
        else if active
        {
            Theme::WHITE
        }
        else if resp.hovered()
        {
            Theme::WHITE
        }
        else
        {
            Theme::MUTED
        };
        p.text(
            seg.center(),
            egui::Align2::CENTER_CENTER,
            label,
            FontId::proportional(12.5),
            text_col,
        );
        if enabled && resp.clicked()
        {
            picked = Some(opt_val);
        }
    }
    picked
}

fn segmented_setting_row<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    title: &str,
    subtitle: Option<&str>,
    enabled: bool,
    value: T,
    options: &[(T, &str)],
) -> Option<T>
{
    let mut picked = None;
    blade_row_container(ui, false, |ui| {
        ui.label(RichText::new(title).color(if enabled { Theme::WHITE } else { Theme::DIM }).size(14.0));
        if let Some(sub) = subtitle
        {
            ui.label(RichText::new(sub).color(Theme::MUTED).size(11.5));
        }
        ui.add_space(10.0);
        let (track_rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), egui::Sense::hover());
        picked = draw_segmented_track(
            ui,
            ui.id().with(("SegTrack", title)),
            track_rect,
            enabled,
            value,
            options,
        );
    });
    ui.add_space(10.0);
    picked
}

fn slider_setting_row(
    ui: &mut egui::Ui,
    title: &str,
    subtitle: Option<&str>,
    enabled: bool,
    value: f32,
    range: std::ops::RangeInclusive<f32>,
    readout: &str,
) -> Option<f32>
{
    let mut next_val = None;
    blade_row_container(ui, false, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).color(if enabled { Theme::WHITE } else { Theme::DIM }).size(14.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(readout).color(Theme::WHITE).size(13.0));
            });
        });
        if let Some(sub) = subtitle
        {
            ui.label(RichText::new(sub).color(Theme::MUTED).size(11.5));
        }
        ui.add_space(10.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), egui::Sense::click_and_drag());
        let min_v = *range.start();
        let max_v = *range.end();
        let span = (max_v - min_v).max(1e-5);
        let mut frac = ((value - min_v) / span).clamp(0.0, 1.0);
        if enabled && (resp.clicked() || resp.dragged())
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let pad = 8.0;
            let track_w = (rect.width() - pad * 2.0).max(1.0);
            frac = ((pos.x - (rect.min.x + pad)) / track_w).clamp(0.0, 1.0);
            next_val = Some(min_v + frac * span);
        }
        let pad = 8.0;
        let cy = rect.center().y;
        let track = egui::Rect::from_min_max(
            egui::pos2(rect.min.x + pad, cy - 3.0),
            egui::pos2(rect.max.x - pad, cy + 3.0),
        );
        ui.painter().rect_filled(track, CornerRadius::same(3), Theme::TRACK_BG);
        let fill = egui::Rect::from_min_max(
            track.min,
            egui::pos2(track.min.x + track.width() * frac, track.max.y),
        );
        ui.painter().rect_filled(fill, CornerRadius::same(3), if enabled { Theme::GREEN } else { Theme::DIM });
        let thumb_x = track.min.x + track.width() * frac;
        ui.painter().circle_filled(egui::pos2(thumb_x, cy), 7.5, if enabled { Theme::WHITE } else { Theme::DIM });
    });
    ui.add_space(10.0);
    next_val
}

/*Borderless tonal button (rgba(255,255,255,0.08) fill, 0.14 on hover, 7px radius, 32px height).*/
pub(in crate::Launcher) fn tonal_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool
{
    let text_col = if enabled { Theme::WHITE } else { Theme::DIM };
    let btn = egui::Button::new(RichText::new(label).color(text_col).size(12.5))
        .fill(if enabled { Theme::TONAL } else { Theme::ROW_BG })
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(7))
        .min_size(Vec2::new(0.0, 32.0));
    ui.add_enabled(enabled, btn)
        .on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default })
        .clicked()
}

pub(in crate::Launcher) fn accent_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool
{
    let btn = egui::Button::new(RichText::new(label).color(Theme::WHITE).size(13.0))
        .fill(if enabled { Theme::GREEN } else { Theme::TRACK_BG })
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(0.0, 34.0));
    ui.add_enabled(enabled, btn)
        .on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default })
        .clicked()
}

fn draw_nav_icon(p: &egui::Painter, c: egui::Pos2, kind: usize, col: Color32)
{
    let stroke = Stroke::new(1.6_f32, col);
    match kind
    {
        0 => {
            for dy in [-5.5_f32, 1.5]
            {
                for dx in [-5.5_f32, 1.5]
                {
                    let sq = egui::Rect::from_min_size(c + Vec2::new(dx, dy), Vec2::splat(4.5));
                    p.rect_stroke(sq, CornerRadius::same(1), stroke, egui::StrokeKind::Inside);
                }
            }
        }
        1 => {
            let mon = egui::Rect::from_center_size(c - Vec2::new(0.0, 1.5), Vec2::new(14.0, 10.0));
            p.rect_stroke(mon, CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
            p.line_segment([c + Vec2::new(-4.0, 6.0), c + Vec2::new(4.0, 6.0)], stroke);
        }
        2 => {
            for (dy, dot_x) in [(-4.0_f32, -2.0_f32), (0.0, 3.0), (4.0, -3.0)]
            {
                let y = c.y + dy;
                p.line_segment([egui::pos2(c.x - 6.5, y), egui::pos2(c.x + 6.5, y)], stroke);
                p.circle_filled(egui::pos2(c.x + dot_x, y), 2.1, col);
            }
        }
        3 => {
            let body = egui::Rect::from_center_size(c, Vec2::new(15.0, 9.0));
            p.rect_stroke(body, CornerRadius::same(4), stroke, egui::StrokeKind::Inside);
            p.circle_filled(c + Vec2::new(-3.5, 0.0), 1.4, col);
            p.circle_filled(c + Vec2::new(3.5, 0.0), 1.4, col);
        }
        /*5: Gallery (camera icon).*/
        5 => {
            let body = egui::Rect::from_center_size(c + Vec2::new(0.0, 1.0), Vec2::new(14.0, 9.5));
            p.rect_stroke(body, CornerRadius::same(2), stroke, egui::StrokeKind::Inside);
            p.circle_stroke(c + Vec2::new(0.0, 1.0), 2.6, stroke);
            p.line_segment([c + Vec2::new(-3.0, -4.5), c + Vec2::new(3.0, -4.5)], stroke);
        }
        _ => {
            p.circle_stroke(c, 5.5, stroke);
            p.circle_filled(c, 2.0, col);
        }
    }
}

fn tail(path: &str, most: usize) -> String
{
    let n = path.chars().count();
    if n <= most
    {
        path.to_owned()
    }
    else
    {
        format!("…{}", path.chars().skip(n - most + 1).collect::<String>())
    }
}

pub(in crate::Launcher) fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32
{
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}
