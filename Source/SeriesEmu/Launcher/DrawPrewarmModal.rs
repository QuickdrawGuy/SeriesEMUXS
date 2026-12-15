use super::*;

pub(in crate::Launcher) fn accent_for_title(title: &str) -> (Color32, Color32)
{
    let mut hash: u32 = 2166136261;
    for b in title.bytes()
    {
        hash ^= u32::from(b);
        hash = hash.wrapping_mul(16777619);
    }
    const PALETTES: [(Color32, Color32); 6] = [
        (Color32::from_rgb(0x11, 0x2F, 0x2C), Color32::from_rgb(0x0B, 0x17, 0x1F)),
        (Color32::from_rgb(0x13, 0x2B, 0x3D), Color32::from_rgb(0x0C, 0x14, 0x1D)),
        (Color32::from_rgb(0x1B, 0x26, 0x3B), Color32::from_rgb(0x0E, 0x18, 0x1C)),
        (Color32::from_rgb(0x15, 0x33, 0x28), Color32::from_rgb(0x0B, 0x15, 0x1A)),
        (Color32::from_rgb(0x1A, 0x2E, 0x36), Color32::from_rgb(0x0B, 0x13, 0x1A)),
        (Color32::from_rgb(0x13, 0x35, 0x31), Color32::from_rgb(0x0B, 0x16, 0x1E)),
    ];
    PALETTES[(hash as usize) % PALETTES.len()]
}

/*Smooth vertex-colored 4-corner gradient quad (zero hard edges or circle artifacts).*/
pub(in crate::Launcher) fn paint_quad_gradient(
    p: &egui::Painter,
    rect: egui::Rect,
    tl: Color32,
    tr: Color32,
    bl: Color32,
    br: Color32,
)
{
    let mut mesh = egui::Mesh::default();
    let uv = egui::Pos2::ZERO;
    mesh.vertices.push(egui::epaint::Vertex { pos: rect.left_top(), uv, color: tl });
    mesh.vertices.push(egui::epaint::Vertex { pos: rect.right_top(), uv, color: tr });
    mesh.vertices.push(egui::epaint::Vertex { pos: rect.right_bottom(), uv, color: br });
    mesh.vertices.push(egui::epaint::Vertex { pos: rect.left_bottom(), uv, color: bl });
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    p.add(egui::Shape::mesh(mesh));
}

pub(in crate::Launcher) fn draw_atmospheric_background(
    p: &egui::Painter,
    rect: egui::Rect,
    hero_tint: Option<(Color32, Color32)>,
)
{
    let (accent_top_right, _) = hero_tint.unwrap_or((
        Color32::from_rgb(0x10, 0x29, 0x2A),
        Color32::from_rgb(0x0B, 0x0F, 0x14),
    ));

    /*Upper half: #0B0F14 top-left -> subtle deep teal/emerald wash top-right -> #111A22 mid.*/
    let mid_y = rect.min.y + rect.height() * 0.54;
    let upper = egui::Rect::from_min_max(rect.min, egui::pos2(rect.max.x, mid_y));
    let lower = egui::Rect::from_min_max(egui::pos2(rect.min.x, mid_y), rect.max);

    let tl = Color32::from_rgb(0x0B, 0x0F, 0x14);
    let tr = accent_top_right;
    let ml = Color32::from_rgb(0x10, 0x18, 0x20);
    let mr = Color32::from_rgb(0x11, 0x1C, 0x23);
    let bl = Color32::from_rgb(0x08, 0x0B, 0x0F);
    let br = Color32::from_rgb(0x08, 0x0B, 0x0F);

    paint_quad_gradient(p, upper, tl, tr, ml, mr);
    paint_quad_gradient(p, lower, ml, mr, bl, br);

    /*Ultra-subtle smooth topographic contour curves (~4.5% opacity) in upper canvas.*/
    let contour_stroke = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(195, 228, 224, 11));
    let samples = 48usize;
    for ring in 0..8
    {
        let base_y = rect.min.y + 48.0 + ring as f32 * 38.0;
        let phase = ring as f32 * 0.72;
        let amp = 12.0 + ring as f32 * 2.2;
        let mut pts = Vec::with_capacity(samples + 1);
        for i in 0..=samples
        {
            let t = i as f32 / samples as f32;
            let x = rect.min.x + t * rect.width();
            let y = base_y
                + (t * 6.28318 * 1.2 + phase).sin() * amp
                + (t * 6.28318 * 2.4 - phase * 0.6).cos() * (amp * 0.3);
            pts.push(egui::pos2(x, y));
        }
        p.add(egui::Shape::line(pts, contour_stroke));
    }
}

/*Completely transparent window chrome over the main canvas (no separate colored top strip).*/
pub(in crate::Launcher) fn draw_titlebar_controls(
    ctx: &egui::Context,
    p: &egui::Painter,
    ui: &mut egui::Ui,
    screen: egui::Rect,
)
{
    let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    let btn_w = 44.0;
    let bar_h = Theme::TITLEBAR_H;
    let drag_rect = egui::Rect::from_min_max(
        screen.min,
        egui::pos2(screen.max.x - btn_w * 3.0, screen.min.y + bar_h),
    );
    let drag = ui.interact(drag_rect, ui.id().with("WinDrag"), egui::Sense::click_and_drag());
    if drag.drag_started_by(egui::PointerButton::Primary)
    {
        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if drag.double_clicked()
    {
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
    }

    for (idx, id) in ["min", "max", "close"].into_iter().enumerate()
    {
        let x0 = screen.max.x - btn_w * (3 - idx) as f32;
        let r = egui::Rect::from_min_max(
            egui::pos2(x0, screen.min.y),
            egui::pos2(x0 + btn_w, screen.min.y + bar_h),
        );
        let resp = ui.interact(r, ui.id().with(("WinBtn", id)), egui::Sense::click());
        let hot = resp.hovered();
        if hot
        {
            let bg = if idx == 2
            {
                Color32::from_rgb(0xC4, 0x2B, 0x1C)
            }
            else
            {
                Theme::TONAL_HOVER
            };
            p.rect_filled(r, CornerRadius::ZERO, bg);
        }
        let stroke = Stroke::new(1.1_f32, if hot { Theme::WHITE } else { Theme::MUTED });
        let c = r.center();
        match idx
        {
            0 => {
                p.line_segment([egui::pos2(c.x - 5.0, c.y), egui::pos2(c.x + 5.0, c.y)], stroke);
            }
            1 => {
                let sq = egui::Rect::from_center_size(c, Vec2::splat(9.0));
                p.rect_stroke(sq, CornerRadius::same(1), stroke, egui::StrokeKind::Inside);
            }
            _ => {
                p.line_segment([egui::pos2(c.x - 4.5, c.y - 4.5), egui::pos2(c.x + 4.5, c.y + 4.5)], stroke);
                p.line_segment([egui::pos2(c.x + 4.5, c.y - 4.5), egui::pos2(c.x - 4.5, c.y + 4.5)], stroke);
            }
        }
        if resp.clicked()
        {
            match idx
            {
                0 => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                1 => ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max)),
                _ => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            }
        }
    }
}
