// Pure-Rust SDF renderer for the application icon (shared by `build.rs` and runtime).

pub const ICON_SIZE: u32 = 64;

/// Renders the 64x64 RGBA application icon: an anodized dark-slate rounded
/// badge with a crisp border and an amber magnifying glass mark.
#[must_use]
pub fn render_rgba() -> Vec<u8> {
    let size = ICON_SIZE as usize;
    let mut rgba = vec![0u8; size * size * 4];

    for py in 0..size {
        for px in 0..size {
            // Normalized coordinates in [-1.0, 1.0].
            let x = ((px as f32 + 0.5) / size as f32) * 2.0 - 1.0;
            let y = ((py as f32 + 0.5) / size as f32) * 2.0 - 1.0;

            let color = sample_pixel(x, y);
            let idx = (py * size + px) * 4;
            rgba[idx] = color[0];
            rgba[idx + 1] = color[1];
            rgba[idx + 2] = color[2];
            rgba[idx + 3] = color[3];
        }
    }

    rgba
}

fn sample_pixel(x: f32, y: f32) -> [u8; 4] {
    let aa = 2.0 / ICON_SIZE as f32;

    // Outer rounded square container.
    let bg_dist = sd_rounded_box(x, y, 0.88, 0.88, 0.28);
    let bg_alpha = smooth_coverage(bg_dist, aa);
    if bg_alpha <= 0.001 {
        return [0, 0, 0, 0];
    }

    // Subtle vertical studio-slate gradient.
    let grad = ((y + 1.0) * 0.5).clamp(0.0, 1.0);
    let mut r = lerp(30.0, 18.0, grad);
    let mut g = lerp(34.0, 21.0, grad);
    let mut b = lerp(44.0, 28.0, grad);

    // Inner steel rim highlight.
    let border_dist = (bg_dist + 0.055).abs() - 0.025;
    let border_cov = smooth_coverage(border_dist, aa) * 0.85;
    r = lerp(r, 64.0, border_cov);
    g = lerp(g, 73.0, border_cov);
    b = lerp(b, 94.0, border_cov);

    // Subtle recessed lens interior disc.
    let cx = -0.10_f32;
    let cy = -0.10_f32;
    let lens_r = 0.34_f32;
    let d_center = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
    let lens_fill_cov = smooth_coverage(d_center - lens_r, aa) * 0.32;
    r = lerp(r, 229.0, lens_fill_cov * 0.35);
    g = lerp(g, 154.0, lens_fill_cov * 0.35);
    b = lerp(b, 62.0, lens_fill_cov * 0.35);

    // Magnifying glass ring + diagonal handle in warm amber (#E59A3E).
    let ring_dist = (d_center - lens_r).abs() - 0.085;
    let handle_dist = sd_segment(x, y, 0.16, 0.16, 0.52, 0.52) - 0.095;
    let glyph_dist = ring_dist.min(handle_dist);
    let glyph_cov = smooth_coverage(glyph_dist, aa);

    r = lerp(r, 235.0, glyph_cov);
    g = lerp(g, 160.0, glyph_cov);
    b = lerp(b, 66.0, glyph_cov);

    [
        r.round().clamp(0.0, 255.0) as u8,
        g.round().clamp(0.0, 255.0) as u8,
        b.round().clamp(0.0, 255.0) as u8,
        (bg_alpha * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

fn sd_rounded_box(x: f32, y: f32, half_w: f32, half_h: f32, radius: f32) -> f32 {
    let qx = x.abs() - half_w + radius;
    let qy = y.abs() - half_h + radius;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    outside + inside - radius
}

fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let denom = bax * bax + bay * bay;
    let h = if denom > 0.0 {
        ((pax * bax + pay * bay) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = pax - bax * h;
    let dy = pay - bay * h;
    (dx * dx + dy * dy).sqrt()
}

fn smooth_coverage(dist: f32, aa: f32) -> f32 {
    let t = ((0.5 * aa - dist) / aa).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
