use super::*;

pub(in crate::Launcher) fn draw_titlebar(ctx: &egui::Context) {
    let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    egui::TopBottomPanel::top("SeriesEmuTitlebar")
        .exact_height(Theme::TITLEBAR_H)
        .show_separator_line(false)
        .frame(egui::Frame::new().fill(Theme::SHELL))
        .show(ctx, |ui| {
            let full = ui.max_rect();
            let btn_w = 46.0;
            let drag_rect =
                egui::Rect::from_min_max(full.min, egui::pos2(full.max.x - btn_w * 3.0, full.max.y));
            let drag = ui.interact(drag_rect, ui.id().with("drag"), egui::Sense::click_and_drag());
            if drag.drag_started_by(egui::PointerButton::Primary) {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            if drag.double_clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
            }
            for (idx, id) in ["min", "max", "close"].into_iter().enumerate() {
                let x0 = full.max.x - btn_w * (3 - idx) as f32;
                let r = egui::Rect::from_min_max(egui::pos2(x0, full.min.y), egui::pos2(x0 + btn_w, full.max.y));
                let resp = ui.interact(r, ui.id().with(id), egui::Sense::click());
                let hot = resp.hovered();
                if hot {
                    let bg = if idx == 2 { Color32::from_rgb(0xC4, 0x2B, 0x1C) } else { Theme::FOCUS };
                    ui.painter().rect_filled(r, CornerRadius::ZERO, bg);
                }
                let stroke = Stroke::new(1.0_f32, if hot { Theme::WHITE } else { Theme::MUTED });
                let c = r.center();
                let p = ui.painter();
                match idx {
                    0 => {
                        p.line_segment([egui::pos2(c.x - 5.0, c.y), egui::pos2(c.x + 5.0, c.y)], stroke);
                    }
                    1 => {
                        let sq = egui::Rect::from_center_size(c, Vec2::splat(9.0));
                        p.rect_stroke(sq, CornerRadius::same(1), stroke, egui::StrokeKind::Inside);
                    }
                    _ => {
                        p.line_segment([egui::pos2(c.x - 5.0, c.y - 5.0), egui::pos2(c.x + 5.0, c.y + 5.0)], stroke);
                        p.line_segment([egui::pos2(c.x + 5.0, c.y - 5.0), egui::pos2(c.x - 5.0, c.y + 5.0)], stroke);
                    }
                }
                if resp.clicked() {
                    match idx {
                        0 => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                        1 => ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max)),
                        _ => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                    }
                }
            }
        });
}

pub(in crate::Launcher) fn draw_prewarm_modal(ctx: &egui::Context, prog: &PrewarmProgress) {
    let screen = ctx.screen_rect();
    let scrim = egui::LayerId::new(egui::Order::Middle, egui::Id::new("SeriesEmuPrewarmScrim"));
    ctx.layer_painter(scrim)
        .rect_filled(screen, CornerRadius::ZERO, Theme::SHELL.gamma_multiply_u8(230));

    egui::Area::new(egui::Id::new("SeriesEmuPrewarmModal"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(Theme::PANEL)
                .stroke(Stroke::new(1.0_f32, Theme::EDGE))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(28, 24))
                .show(ui, |ui| {
                    ui.set_width(420.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Compiling shaders").color(Theme::WHITE).size(19.0));
                        if let Some(f) = prog.fraction {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("{:.0}%", (f * 100.0).clamp(0.0, 100.0)))
                                        .color(Theme::WHITE)
                                        .size(19.0),
                                );
                            });
                        }
                    });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("The first start after an update is faster once this is done.")
                            .color(Theme::MUTED)
                            .size(13.0),
                    );
                    ui.add_space(18.0);
                    let (bar, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 4.0), egui::Sense::hover());
                    ui.painter().rect_filled(bar, CornerRadius::same(2), Theme::EDGE);
                    let fill = match prog.fraction {
                        Some(f) => egui::Rect::from_min_size(bar.min, Vec2::new(bar.width() * f.clamp(0.0, 1.0), 4.0)),
                        None => {
                            let t = (prog.started.elapsed().as_secs_f32() * 0.6) % 1.0;
                            let seg = bar.width() * 0.25;
                            let x = bar.min.x - seg + (bar.width() + seg) * t;
                            egui::Rect::from_min_max(
                                egui::pos2(x.max(bar.min.x), bar.min.y),
                                egui::pos2((x + seg).min(bar.max.x), bar.max.y),
                            )
                        }
                    };
                    if fill.width() > 0.5 {
                        ui.painter().rect_filled(fill, CornerRadius::same(2), Theme::GREEN_LIT);
                    }
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&prog.stage).color(Theme::MUTED).size(13.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{} s", prog.started.elapsed().as_secs()))
                                    .color(Theme::MUTED)
                                    .size(13.0),
                            );
                        });
                    });
                });
        });
}

/// What a row's control does this frame.
pub(in crate::Launcher) enum RowKind<'a> {
    /// A value picked from a short list with the arrows or the left and right
    /// keys, like a console's settings menu.
    Cycle { options: &'a [&'a str], index: usize },
    /// Anything else, drawn by the page in the space on the right.
    Custom,
}
