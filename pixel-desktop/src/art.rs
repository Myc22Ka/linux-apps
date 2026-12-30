//! 16x16 pixel art: hand-drawn icons and conversion of themed icons.
use gtk::{cairo, gdk, gdk_pixbuf::{InterpType, Pixbuf}, gio, prelude::*, IconLookupFlags, IconTheme};
use std::collections::HashMap;
pub const N: i32 = 16;

fn colour(c: char) -> Option<u32> {
    Some(match c {
        'k' => 0x080a1a, 'r' => 0x4a3068, 'R' => 0x6d4286, 'w' => 0xffbe5c, 'W' => 0xffe6a0, 'b' => 0x3a2540,
        'B' => 0x54365a, 'g' => 0x8f86ad, 'G' => 0xbdb4d6, 'd' => 0x5d5580, 'l' => 0xecff82, 's' => 0xf0967c,
        _ => return None,
    })
}
pub const HOME: [&str; 16] = ["................", "..........kk....", ".......kk.kBk...", "......kRRkkBk...", ".....kRRRRkBk...",
    "....kRRRRRRkk...", "...kRRrRRrRRk...", "..kRRrRRRRrRRk..", ".kkkkkkkkkkkkkk.", "..kBBBBBBBBBBk..", "..kBkkkkBkkkBk..",
    "..kBkwWkBkskBk..", "..kBkWwkBkskBk..", "..kBkkkkBkwkBk..", "..kbbbbbbkskbk..", "..kkkkkkkkkkkk.."];
pub const TRASH: [&str; 16] = ["................", "......kkkk......", ".....kGGGGk.....", "..kkkkkkkkkkkk..", ".kGGGGGGGGGGGGk.",
    ".kggggggggggggk.", "..kkkkkkkkkkkk..", "..kgGdgGdgGdgk..", "..kgGdgGdgGdgk..", "..kgGdgGdgGdgk..", "..kgGdgGdgGdgk..",
    "..kgGdgGdgGdgk..", "..kgGdgGdgGdgk..", "..kgGdgGdgGdgk..", "...kggggggggk...", "....kkkkkkkk...."];
pub const DISK: [&str; 16] = ["................", "................", "...kkkkkkkkkk...", "..kGGGGGGGGGGk..", "..kGggggggggGk..",
    ".kGggggggggggGk.", ".kGggggggggggGk.", ".kGGGGGGGGGGGGk.", ".kkkkkkkkkkkkkk.", ".kddddddddddddk.", ".kdkkkkkkdddldk.",
    ".kddddddddddddk.", ".kkkkkkkkkkkkkk.", "..kk........kk..", "................", "................"];
pub const SYSTEM: [&str; 16] = ["................", ".kkkkkk.........", "kRRRRRRk........", "kRRRRRRRkkkkkkk.", "kRRRRRRRRRRRRRRk",
    "kkkkkkkkkkkkkkkk", "krrrrrrWWrrrrrrk", "krrrrWrWWrWrrrrk", "krrrrrWWWWrrrrrk", "krrrWWWkkWWWrrrk", "krrrWWWkkWWWrrrk",
    "krrrrrWWWWrrrrrk", "krrrrWrWWrWrrrrk", "krrrrrrWWrrrrrrk", "kkkkkkkkkkkkkkkk", "................"];

fn canvas() -> (cairo::ImageSurface, cairo::Context) {
    let s = cairo::ImageSurface::create(cairo::Format::ARgb32, N, N).expect("surface");
    let c = cairo::Context::new(&s).expect("context");
    (s, c)
}
fn dot(c: &cairo::Context, x: i32, y: i32, rgb: [f64; 3]) {
    c.set_source_rgb(rgb[0], rgb[1], rgb[2]);
    c.rectangle(x.into(), y.into(), 1., 1.);
    let _ = c.fill();
}

pub fn draw(rows: &[&str; 16]) -> cairo::ImageSurface {
    let (s, c) = canvas();
    for (y, row) in rows.iter().enumerate() {
        for (x, h) in row.chars().enumerate().filter_map(|(x, ch)| Some((x, colour(ch)?))) {
            dot(&c, x as i32, y as i32, [16, 8, 0].map(|sh| (h >> sh & 255) as f64 / 255.));
        }
    }
    s
}

/// Enlarged without smoothing.
pub fn pixbuf(s: &cairo::ImageSurface, scale: i32) -> Option<Pixbuf> {
    let big = cairo::ImageSurface::create(cairo::Format::ARgb32, N * scale, N * scale).ok()?;
    let c = cairo::Context::new(&big).ok()?;
    c.scale(scale.into(), scale.into());
    c.set_source_surface(s, 0., 0.).ok()?;
    c.source().set_filter(cairo::Filter::Nearest);
    c.paint().ok()?;
    gdk::pixbuf_get_from_surface(&big, 0, 0, N * scale, N * scale)
}

/// Few tones, a slight night tint and a dark outline.
pub fn pixelate(icon: Option<&gio::Icon>) -> Option<cairo::ImageSurface> {
    let theme = IconTheme::default()?;
    let find = |i: &gio::Icon| theme.lookup_by_gicon(i, 128, IconLookupFlags::FORCE_SIZE)?.load_icon().ok();
    let pb = icon.and_then(find).or_else(|| {
        theme.lookup_icon("application-x-executable", 128, IconLookupFlags::FORCE_SIZE)?.load_icon().ok()
    })?;
    let pb = if pb.has_alpha() { pb } else { pb.add_alpha(false, 0, 0, 0).ok()? };
    let m = N - 2;
    let pb = pb.scale_simple(m, m, InterpType::Hyper)?;
    let (data, stride) = (pb.read_pixel_bytes(), pb.rowstride());
    let mut solid = HashMap::new();
    for (x, y) in (0..m).flat_map(|y| (0..m).map(move |x| (x, y))) {
        let p = &data[(y * stride + x * 4) as usize..][..4];
        if p[3] > 110 {
            let t = [0.36, 0.22, 0.52];
            solid.insert((x + 1, y + 1), [0, 1, 2].map(|i| ((p[i] as f64 / 32.).round() * 32.).min(255.) / 255. * 0.86 + t[i] * 0.14));
        }
    }
    let (s, c) = canvas();
    for (x, y) in solid.keys().flat_map(|&(x, y)| [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]) {
        if !solid.contains_key(&(x, y)) { dot(&c, x, y, [0.03, 0.04, 0.10]) }
    }
    for (&(x, y), &rgb) in &solid { dot(&c, x, y, rgb) }
    Some(s)
}

#[cfg(test)]
mod tests {
    #[test]
    fn art_is_16_by_16() {
        for a in [super::HOME, super::TRASH, super::DISK, super::SYSTEM] {
            for r in a { assert_eq!(r.len(), 16, "{r}") }
        }
    }
}
