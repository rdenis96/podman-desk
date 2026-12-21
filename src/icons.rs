//! Icons drawn with the painter: egui's bundled fonts have no symbol glyphs, and a font file would be one more thing to ship.
//! Every icon is designed on a 16 x 16 grid around the centre and scaled by `size / 16`.
use eframe::egui::{self, epaint::{Mesh, PathShape}, pos2, vec2, Color32, Painter, Pos2, Shape, Stroke};

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Containers, Images, Volumes, Networks, Pods, Machines, System, Settings,
    Refresh, Search, Logs, Shell, More, Copy, Close, Check, Info, Warn, Sun, Moon, Hull,
}

/// Draws `icon` centred on `c`, `size` points wide, in one colour.
pub fn paint(p: &Painter, icon: Icon, c: Pos2, size: f32, col: Color32) {
    let k = size / 16.0;
    let q = |x: f32, y: f32| c + vec2(x, y) * k;
    let st = Stroke::new((1.5 * k).max(1.0), col);
    let line = |pts: &[(f32, f32)]| p.add(Shape::line(pts.iter().map(|&(x, y)| q(x, y)).collect(), st));
    let seg = |a: (f32, f32), b: (f32, f32)| p.line_segment([q(a.0, a.1), q(b.0, b.1)], st);
    let outline = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| p.rect_stroke(egui::Rect::from_two_pos(q(x0, y0), q(x1, y1)), r * k, st, egui::StrokeKind::Middle);
    let dot = |x: f32, y: f32, r: f32| p.circle_filled(q(x, y), r * k, col);
    let ring = |x: f32, y: f32, r: f32| p.circle_stroke(q(x, y), r * k, st);
    // Points of an ellipse arc, degrees clockwise from the right.
    let arc = |x: f32, y: f32, rx: f32, ry: f32, a0: f32, a1: f32| -> Vec<(f32, f32)> {
        (0..=16).map(|i| { let a = (a0 + (a1 - a0) * i as f32 / 16.0).to_radians(); (x + rx * a.cos(), y + ry * a.sin()) }).collect()
    };
    match icon {
        Icon::Containers => { outline(-6.5, -5.5, 6.5, 5.5, 2.5); seg((-6.5, -1.0), (6.5, -1.0)); dot(-3.5, 2.7, 0.9); }
        Icon::Images => { outline(-6.5, -5.5, 6.5, 5.5, 2.5); line(&[(-5.0, 3.5), (-1.5, -0.5), (1.0, 2.0), (3.0, 0.0), (5.5, 3.5)]); dot(3.0, -2.5, 1.0); }
        Icon::Volumes => {
            line(&arc(0.0, -4.0, 5.5, 2.0, 0.0, 360.0));
            seg((-5.5, -4.0), (-5.5, 4.0)); seg((5.5, -4.0), (5.5, 4.0));
            line(&arc(0.0, 4.0, 5.5, 2.0, 0.0, 180.0));
            line(&arc(0.0, 0.0, 5.5, 2.0, 0.0, 180.0));
        }
        Icon::Networks => { seg((0.0, -3.5), (-4.5, 3.5)); seg((0.0, -3.5), (4.5, 3.5)); seg((-4.5, 4.0), (4.5, 4.0)); for (x, y) in [(0.0, -4.5), (-5.0, 4.0), (5.0, 4.0)] { p.circle_filled(q(x, y), 2.4 * k, col); } }
        Icon::Pods => { let hex: Vec<(f32, f32)> = (0..=6).map(|i| { let a = (i as f32 * 60.0 - 90.0).to_radians(); (7.0 * a.cos(), 7.0 * a.sin()) }).collect(); line(&hex); dot(0.0, 0.0, 1.8); }
        Icon::Machines => { outline(-7.0, -6.0, 7.0, 3.5, 2.0); seg((0.0, 3.5), (0.0, 6.5)); seg((-3.5, 6.5), (3.5, 6.5)); }
        Icon::System => { line(&[(-7.5, 0.5), (-3.5, 0.5), (-1.5, -5.5), (1.5, 6.0), (3.5, 0.5), (7.5, 0.5)]); }
        Icon::Settings => {
            for (y, x) in [(-4.5, -2.5), (0.0, 3.0), (4.5, -1.0)] { seg((-7.0, y), (7.0, y)); p.circle_filled(q(x, y), 2.3 * k, col); }
        }
        Icon::Refresh => {
            line(&arc(0.0, 0.0, 5.5, 5.5, -60.0, 230.0));
            // Arrowhead at the start of the arc (at -60 degrees).
            let (hx, hy) = (5.5 * (-60.0_f32).to_radians().cos(), 5.5 * (-60.0_f32).to_radians().sin());
            line(&[(hx + 3.2, hy - 0.6), (hx, hy), (hx + 0.4, hy + 3.6)]);
        }
        Icon::Search => { ring(-1.5, -1.5, 5.0); seg((2.3, 2.3), (6.8, 6.8)); }
        Icon::Logs => { seg((-6.5, -4.5), (6.5, -4.5)); seg((-6.5, 0.0), (6.5, 0.0)); seg((-6.5, 4.5), (1.0, 4.5)); }
        Icon::Shell => { line(&[(-6.0, -4.5), (-1.0, 0.0), (-6.0, 4.5)]); seg((1.0, 5.0), (7.0, 5.0)); }
        Icon::More => { for x in [-5.0, 0.0, 5.0] { dot(x, 0.0, 1.5); } }
        Icon::Copy => { outline(-2.5, -2.5, 6.5, 6.5, 2.0); line(&[(-4.0, 3.5), (-6.5, 3.5), (-6.5, -6.5), (3.5, -6.5), (3.5, -4.0)]); }
        Icon::Close => { seg((-4.5, -4.5), (4.5, 4.5)); seg((4.5, -4.5), (-4.5, 4.5)); }
        Icon::Check => { line(&[(-5.0, 0.5), (-1.5, 4.0), (5.5, -4.0)]); }
        Icon::Info => { ring(0.0, 0.0, 7.0); seg((0.0, -0.5), (0.0, 3.5)); dot(0.0, -3.2, 0.9); }
        Icon::Warn => { line(&[(0.0, -6.5), (7.0, 5.5), (-7.0, 5.5), (0.0, -6.5)]); seg((0.0, -2.0), (0.0, 1.5)); dot(0.0, 3.6, 0.8); }
        Icon::Sun => { dot(0.0, 0.0, 3.5); for i in 0..8 { let a = (i as f32 * 45.0).to_radians(); seg((5.5 * a.cos(), 5.5 * a.sin()), (7.5 * a.cos(), 7.5 * a.sin())); } }
        Icon::Moon => {
            // Outer circle r 7 minus a circle r 6 four px to the right; they cross at +-58.8 degrees on the outer, +-93.6 on the inner.
            let mut pts = arc(-1.5, 0.0, 7.0, 7.0, 58.8, 301.2);
            pts.extend(arc(2.5, 0.0, 6.0, 6.0, 266.4, 93.6));
            p.add(Shape::Path(PathShape::closed_line(pts.iter().map(|&(x, y)| q(x, y)).collect(), st)));
        }
        // The brand mark: a hull riding a wave.
        Icon::Hull => {
            p.add(Shape::convex_polygon(vec![q(-6.5, 0.5), q(6.5, 0.5), q(4.0, 4.5), q(-4.0, 4.5)], col, Stroke::NONE));
            seg((0.0, 0.0), (0.0, -6.0));
            p.add(Shape::convex_polygon(vec![q(0.8, -6.0), q(0.8, -1.2), q(4.8, -1.2)], col, Stroke::NONE));
        }
    }
}

/// A chevron pointing right at `openness` 0 and down at 1.
pub fn chevron(p: &Painter, c: Pos2, size: f32, openness: f32, col: Color32) {
    let k = size / 16.0;
    let a = openness * std::f32::consts::FRAC_PI_2;
    let rot = |x: f32, y: f32| c + vec2(x * a.cos() - y * a.sin(), x * a.sin() + y * a.cos()) * k;
    p.add(Shape::line(vec![rot(-2.5, -4.5), rot(2.5, 0.0), rot(-2.5, 4.5)], Stroke::new((1.6 * k).max(1.0), col)));
}

/// A filled area under a line (vertices fade to nothing at the bottom), then the line itself.
pub fn area(p: &Painter, pts: &[Pos2], base_y: f32, col: Color32, fill_alpha: f32, width: f32) {
    if pts.len() < 2 { return; }
    let top = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), (fill_alpha * 255.0) as u8);
    let bottom = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 0);
    let mut m = Mesh::default();
    for w in pts.windows(2) {
        let i = m.vertices.len() as u32;
        m.colored_vertex(w[0], top);
        m.colored_vertex(pos2(w[0].x, base_y), bottom);
        m.colored_vertex(w[1], top);
        m.colored_vertex(pos2(w[1].x, base_y), bottom);
        m.add_triangle(i, i + 1, i + 2);
        m.add_triangle(i + 1, i + 3, i + 2);
    }
    p.add(Shape::mesh(m));
    p.add(Shape::line(pts.to_vec(), Stroke::new(width, col)));
}
