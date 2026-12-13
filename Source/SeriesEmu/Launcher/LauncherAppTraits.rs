use super::*;

impl eframe::App for LauncherApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = Theme::SHELL;
        visuals.window_fill = Theme::PANEL;
        visuals.extreme_bg_color = Theme::PANEL;
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, Theme::WHITE);
        visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Theme::EDGE);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, Theme::WHITE);
        visuals.widgets.hovered.weak_bg_fill = Theme::FOCUS;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Theme::MUTED);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Theme::WHITE);
        visuals.widgets.active.weak_bg_fill = Theme::EDGE;
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, Theme::GREEN_LIT);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Theme::WHITE);
        visuals.selection.bg_fill = Theme::GREEN;
        visuals.selection.stroke = Stroke::new(1.0_f32, Theme::GREEN_LIT);
        visuals.text_cursor.stroke = Stroke::new(1.5_f32, Theme::GREEN_LIT);
        ctx.set_visuals(visuals);

        let prewarm_snap = self.prewarm.lock().unwrap().clone();
        let prewarming = matches!(prewarm_snap, PrewarmState::Running(_));
        if prewarming {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        }
        let typing = ctx.memory(|m| m.focused().is_some());
        if !prewarming && !typing {
            let (enter, up, down, tab) = ctx.input(|i| {
                (
                    i.key_pressed(egui::Key::Enter),
                    i.key_pressed(egui::Key::ArrowUp),
                    i.key_pressed(egui::Key::ArrowDown),
                    i.key_pressed(egui::Key::Tab),
                )
            });
            if enter {
                self.trigger_play(ctx);
            }
            if self.row_count > 0 {
                if up {
                    self.focus = (self.focus + self.row_count - 1) % self.row_count;
                }
                if down {
                    self.focus = (self.focus + 1) % self.row_count;
                }
            }
            if tab {
                let k = PAGES.iter().position(|p| p.0 == self.section).unwrap_or(0);
                self.section = PAGES[(k + 1) % PAGES.len()].0;
                self.focus = 0;
            }
        }

        draw_titlebar(ctx);

        egui::SidePanel::left("SeriesEmuConsole")
            .exact_width(Theme::SIDE_W)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(Theme::SHELL))
            .show(ctx, |ui| self.console_side(ui, prewarming));

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Theme::SHELL)
                    .inner_margin(Margin { left: 40, right: 48, top: 22, bottom: 22 }),
            )
            .show(ctx, |ui| {
                let area = ui.max_rect();
                let pivot_h = self.pivot(ui, area.min);
                self.grid = Grid {
                    x: area.min.x,
                    y: area.min.y + pivot_h + 28.0,
                    width: area.width(),
                    col: 0,
                    bottom: area.min.y + pivot_h + 28.0,
                };
                self.help = None;
                let mut slot = 0;
                match self.section {
                    Section::Display => self.display_page(ui, &mut slot),
                    Section::Graphics => self.graphics_page(ui, &mut slot),
                    Section::Controls => self.controls_page(ui, &mut slot),
                }
                self.row_count = slot;
                if self.focus >= slot {
                    self.focus = slot.saturating_sub(1);
                }
                self.help_panel(ui, egui::pos2(area.min.x, self.grid.bottom + 26.0), area.width());
                self.key_hints(ui, area.right_bottom());
            });

        if let PrewarmState::Running(ref prog) = prewarm_snap {
            draw_prewarm_modal(ctx, prog);
        }
    }
}

pub fn show() {
    let cfg = load_config();
    let launched = Arc::new(Mutex::new(None));
    let launched_out = launched.clone();
    let prewarm = Arc::new(Mutex::new(PrewarmState::Idle));

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("SeriesEmu")
            .with_decorations(false)
            .with_inner_size([1120.0, 700.0])
            .with_min_inner_size([1040.0, 640.0])
            .with_resizable(true)
            .with_icon(egui::IconData {
                // The SeriesEmu badge, 64 x 64 RGBA (made from SeriesEmu-logo.svg).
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
            Ok(Box::new(LauncherApp {
                cfg,
                section: Section::Display,
                launched,
                prewarm,
                status: None,
                focus: 0,
                row_count: 0,
                grid: Grid::default(),
                help: None,
            }))
        }),
    );

    if let Some(chosen) = launched_out.lock().unwrap().take() {
        let _ = launch_game_process(&chosen);
    }
}
