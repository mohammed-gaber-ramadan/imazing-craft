use eframe::egui::{self, Color32, Vec2};
pub fn icon() -> egui::IconData {
    let image = image::load_from_memory(include_bytes!("../assets/imazing-craft.png"))
        .expect("bundled app icon")
        .to_rgba8();
    egui::IconData {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    }
}
pub fn paint(ui: &egui::Ui, rect: egui::Rect) {
    let p = ui.painter();
    p.rect_filled(rect, 8., Color32::from_rgb(52, 109, 235));
    let point = |x: f32, y: f32| rect.min + Vec2::new(rect.width() * x, rect.height() * y);
    p.rect_stroke(
        egui::Rect::from_min_max(point(0.2, 0.23), point(0.72, 0.7)),
        3.,
        egui::Stroke::new(1.5_f32, Color32::from_rgb(155, 216, 255)),
        egui::StrokeKind::Inside,
    );
    p.rect_filled(
        egui::Rect::from_min_max(point(0.28, 0.32), point(0.82, 0.81)),
        3.,
        Color32::WHITE,
    );
    p.rect_filled(
        egui::Rect::from_min_max(point(0.33, 0.37), point(0.77, 0.76)),
        1.,
        Color32::from_rgb(45, 110, 233),
    );
    p.circle_filled(point(0.43, 0.47), rect.width() * 0.04, Color32::WHITE);
    p.add(egui::Shape::convex_polygon(
        vec![
            point(0.36, 0.7),
            point(0.49, 0.53),
            point(0.58, 0.62),
            point(0.66, 0.5),
            point(0.75, 0.7),
        ],
        Color32::from_rgb(220, 245, 255),
        egui::Stroke::NONE,
    ));
}
