use super::*;

#[cfg(windows)]
fn poll_xinput_buttons() -> Option<u16>
{
    use std::ffi::c_void;
    use std::sync::OnceLock;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};

    #[repr(C)]
    #[derive(Default)]
    struct XInputGamepad
    {
        buttons: u16,
        left_trigger: u8,
        right_trigger: u8,
        thumb_lx: i16,
        thumb_ly: i16,
        thumb_rx: i16,
        thumb_ry: i16,
    }
    #[repr(C)]
    #[derive(Default)]
    struct XInputState
    {
        packet: u32,
        gamepad: XInputGamepad,
    }
    type GetStateFn = unsafe extern "system" fn(u32, *mut XInputState) -> u32;

    static FN_PTR: OnceLock<Option<GetStateFn>> = OnceLock::new();
    let get_state = (*FN_PTR.get_or_init(|| {
        for dll in [b"xinput1_4.dll\0".as_slice(), b"xinput9_1_0.dll\0".as_slice()]
        {
            // SAFETY: standard Windows system DLL lookup.
            let h = unsafe { LoadLibraryA(dll.as_ptr()) };
            if !h.is_null()
            {
                // SAFETY: valid module handle and NUL-terminated symbol name.
                if let Some(p) = unsafe { GetProcAddress(h, b"XInputGetState\0".as_ptr()) }
                {
                    // SAFETY: XInputGetState signature matches GetStateFn.
                    let f: GetStateFn = unsafe { std::mem::transmute::<*const c_void, GetStateFn>(p as *const c_void) };
                    return Some(f);
                }
            }
        }
        None
    }))?;

    let mut state = XInputState::default();
    // SAFETY: valid stack-allocated XInputState pointer.
    if unsafe { get_state(0, &mut state) } == 0
    {
        let mut mask = state.gamepad.buttons;
        if state.gamepad.thumb_lx < -16000 { mask |= 0x0004; }
        if state.gamepad.thumb_lx > 16000 { mask |= 0x0008; }
        if state.gamepad.thumb_ly > 16000 { mask |= 0x0001; }
        if state.gamepad.thumb_ly < -16000 { mask |= 0x0002; }
        Some(mask)
    }
    else
    {
        None
    }
}

impl eframe::App for LauncherApp
{
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame)
    {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = Theme::SHELL;
        visuals.window_fill = Theme::PANEL;
        visuals.extreme_bg_color = Theme::TILE;
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, Theme::WHITE);
        visuals.widgets.inactive.weak_bg_fill = Theme::GLASS_CIRCLE;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Theme::GLASS_BORDER);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, Theme::WHITE);
        visuals.widgets.hovered.weak_bg_fill = Theme::GLASS_CIRCLE_HOT;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Theme::GREEN_LIT);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Theme::WHITE);
        visuals.selection.bg_fill = Theme::GREEN;
        visuals.selection.stroke = Stroke::new(1.0_f32, Theme::GREEN_LIT);
        ctx.set_visuals(visuals);

        let prewarm_snap = self.prewarm.lock().unwrap().clone();
        let prewarming = matches!(prewarm_snap, PrewarmState::Running(_));
        if prewarming
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        }
        else
        {
            /*Refresh clock & gamepad state gently.*/
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }

        if let PrewarmState::Done(ref msg) = prewarm_snap
        {
            self.cache_bytes = cache_size_bytes();
            self.set_status(Ok(msg.clone()));
            *self.prewarm.lock().unwrap() = PrewarmState::Idle;
        }
        else if let PrewarmState::Failed(ref msg) = prewarm_snap
        {
            self.set_status(Err(msg.clone()));
            *self.prewarm.lock().unwrap() = PrewarmState::Idle;
        }

        /*Poll XInput controller for dashboard navigation.*/
        #[cfg(windows)]
        let pad_pressed = {
            if let Some(mask) = poll_xinput_buttons()
            {
                self.pad_connected = true;
                let pressed = mask & !self.prev_pad_buttons;
                self.prev_pad_buttons = mask;
                ctx.request_repaint_after(std::time::Duration::from_millis(45));
                pressed
            }
            else
            {
                self.pad_connected = false;
                self.prev_pad_buttons = 0;
                0
            }
        };
        #[cfg(not(windows))]
        let pad_pressed = 0u16;

        let typing = ctx.memory(|m| m.focused().is_some());
        if !typing
        {
            let (enter, esc, left, right, tab) = ctx.input(|i| {
                (
                    i.key_pressed(egui::Key::Enter),
                    i.key_pressed(egui::Key::Escape),
                    i.key_pressed(egui::Key::ArrowLeft),
                    i.key_pressed(egui::Key::ArrowRight),
                    i.key_pressed(egui::Key::Tab),
                )
            });
            let pad_left = (pad_pressed & 0x0004) != 0;
            let pad_right = (pad_pressed & 0x0008) != 0;
            let pad_lb = (pad_pressed & 0x0100) != 0;
            let pad_rb = (pad_pressed & 0x0200) != 0;
            let pad_a = (pad_pressed & 0x1000) != 0;
            let pad_b = (pad_pressed & 0x2000) != 0;

            if esc || pad_b
            {
                self.blade = GuideBlade::None;
                self.context_tile = None;
            }
            else if tab || pad_rb
            {
                self.blade = match self.blade
                {
                    GuideBlade::None => BLADE_CYCLE[0],
                    cur => {
                        let k = BLADE_CYCLE.iter().position(|&b| b == cur).unwrap_or(0);
                        BLADE_CYCLE[(k + 1) % BLADE_CYCLE.len()]
                    }
                };
            }
            else if pad_lb
            {
                self.blade = match self.blade
                {
                    GuideBlade::None => BLADE_CYCLE[BLADE_CYCLE.len() - 1],
                    cur => {
                        let k = BLADE_CYCLE.iter().position(|&b| b == cur).unwrap_or(0);
                        BLADE_CYCLE[(k + BLADE_CYCLE.len() - 1) % BLADE_CYCLE.len()]
                    }
                };
            }
            else if self.blade == GuideBlade::None && !prewarming
            {
                if enter || pad_a
                {
                    self.trigger_play(ctx);
                }
                if !self.cfg.library.is_empty()
                {
                    if left || pad_left
                    {
                        let next = self.cfg.selected_game.saturating_sub(1);
                        self.select_game(next);
                        save_config(&self.cfg);
                    }
                    if right || pad_right
                    {
                        let next = (self.cfg.selected_game + 1).min(self.cfg.library.len() - 1);
                        self.select_game(next);
                        save_config(&self.cfg);
                    }
                }
            }
        }

        /*Full-bleed Console Home Dashboard canvas (no left sidebar, no text tab header).*/
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Theme::SHELL))
            .show(ctx, |ui| {
                let screen = ui.max_rect();
                let hero_tint = self
                    .cfg
                    .library
                    .get(self.cfg.selected_game)
                    .map(|e| accent_for_title(&e.title));
                draw_atmospheric_background(ui.painter(), screen, hero_tint);
                /*If the focused game has cover/splash art, softly blend it across the upper hero backdrop.*/
                if let Some(hero_tex) = self.resolve_cover_texture(ctx, self.cfg.selected_game)
                {
                    let hero_bg = egui::Rect::from_min_max(
                        screen.min,
                        egui::pos2(screen.max.x, screen.min.y + screen.height() * 0.68),
                    );
                    let uv = aspect_fill_uv(hero_tex.size_vec2(), hero_bg.size());
                    ui.painter().image(
                        hero_tex.id(),
                        hero_bg,
                        uv,
                        Color32::from_rgba_unmultiplied(255, 255, 255, 62),
                    );
                    /*Smooth dark fade from hero image into lower dashboard canvas.*/
                    paint_quad_gradient(
                        ui.painter(),
                        hero_bg,
                        Color32::from_rgba_unmultiplied(11, 15, 20, 110),
                        Color32::from_rgba_unmultiplied(11, 15, 20, 75),
                        Color32::from_rgba_unmultiplied(8, 11, 15, 245),
                        Color32::from_rgba_unmultiplied(8, 11, 15, 245),
                    );
                }
                draw_titlebar_controls(ctx, &ui.painter().clone(), ui, screen);

                let pad_x = 36.0;
                let inner_w = (screen.width() - pad_x * 2.0).max(400.0);

                /*Zone 1: Floating Top Bar (top ~8%).*/
                let top_bar = egui::Rect::from_min_size(
                    egui::pos2(screen.min.x + pad_x, screen.min.y + Theme::TITLEBAR_H + 8.0),
                    Vec2::new(inner_w, 44.0),
                );
                self.draw_top_bar(ui, top_bar);

                /*Zone 4: Bottom 4-Card Frosted Acrylic Strip (equal 120px height).*/
                let bottom_h = 120.0;
                let hint_h = 30.0;
                let cards_rect = egui::Rect::from_min_size(
                    egui::pos2(screen.min.x + pad_x, screen.max.y - hint_h - bottom_h),
                    Vec2::new(inner_w, bottom_h),
                );

                /*Zone 3: Horizontal Game Tile Row.*/
                let row_h = 172.0;
                let row_rect = egui::Rect::from_min_size(
                    egui::pos2(screen.min.x + pad_x, cards_rect.min.y - 18.0 - row_h),
                    Vec2::new(inner_w, row_h),
                );

                /*Zone 2: Open Hero Space with clean 24px vertical separation above the game tile row.*/
                let hero_rect = egui::Rect::from_min_max(
                    egui::pos2(screen.min.x + pad_x, top_bar.max.y + 12.0),
                    egui::pos2(screen.max.x - pad_x, row_rect.min.y - 24.0),
                );

                self.draw_hero(ui, hero_rect, prewarming);
                self.draw_game_row(ui, row_rect, prewarming);
                self.draw_bottom_cards(ui, cards_rect, &prewarm_snap);
                self.draw_bottom_hints(ui.painter(), screen);
            });

        /*Slide-in Frosted Guide Overlay Blade.*/
        self.draw_guide_blade(ctx, prewarming);
    }
}

pub fn show()
{
    let cfg = load_config();
    let launched = Arc::new(Mutex::new(None));
    let launched_out = launched.clone();
    let prewarm = Arc::new(Mutex::new(PrewarmState::Idle));

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("SeriesEmu")
            .with_decorations(false)
            .with_inner_size([1200.0, 720.0])
            .with_min_inner_size([1060.0, 640.0])
            .with_resizable(true)
            .with_icon(egui::IconData {
                rgba: include_bytes!("../Icon64.rgba").to_vec(),
                width: 64,
                height: 64,
            }),
        ..Default::default()
    };

    let _ = eframe::run_native(
        "SeriesEmu",
        options,
        Box::new(move |cc| {
            install_fonts(&cc.egui_ctx);
            let gpu = GpuSummary::detect();
            let cache_bytes = cache_size_bytes();
            let missing_runtime = missing_runtime_hint();
            let screenshots = scan_screenshots();
            Ok(Box::new(LauncherApp {
                cfg,
                gpu,
                cache_bytes,
                blade: GuideBlade::None,
                missing_runtime,
                launched,
                prewarm,
                status: None,
                prev_pad_buttons: 0,
                pad_connected: false,
                context_tile: None,
                textures: std::collections::HashMap::new(),
                auto_covers: std::collections::HashMap::new(),
                screenshots,
            }))
        }),
    );

    if let Some(chosen) = launched_out.lock().unwrap().take()
    {
        let _ = launch_game_process(&chosen);
    }
}
