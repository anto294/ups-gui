//! The battery icon, drawn at run time: its fill is the charge, its colour the state.
//! A small rasterizer on signed distances, so as not to depend on a graphics library.

use crate::nut::Level;

// ---------------------------
//   Colours
// ---------------------------
/// The colour of a state: green on line, orange on battery and when the UPS protects nothing,
/// red when the battery is low, grey when unknown.
pub fn level_rgb(level: Level) -> [u8; 3] {
    match level {
        Level::Online => [0x2e, 0xcc, 0x71],
        Level::OnBattery | Level::Testing | Level::Unprotected => [0xf3, 0x9c, 0x12],
        Level::LowBattery => [0xe7, 0x4c, 0x3c],
        Level::Unknown => [0x9e, 0x9e, 0x9e],
    }
}

// ---------------------------
//   Style
// ---------------------------
/// The look of the outline, to choose by the background of the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// A light outline, for dark panels.
    Light,
    /// A dark outline, for light panels.
    Dark,
    /// A light outline with a dark halo: readable on any background.
    Contrast,
}

/// How the icon is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// The outline.
    pub style: Style,
    /// Whether the fill has the colour of the outline too, for as long as all is well: green goes,
    /// and the colours that ask for attention stay.
    pub minimal: bool,
}

/// The light outline.
const LIGHT: [u8; 3] = [0xf5, 0xf5, 0xf5];
/// The dark outline.
const DARK: [u8; 3] = [0x23, 0x26, 0x29];
/// The halo.
const BLACK: [u8; 3] = [0, 0, 0];

// ---------------------------
//   render
// ---------------------------
/// The icon as RGBA pixels (alpha not premultiplied), `size` by `size`.
/// A `level` of None is a UPS that cannot be reached: an empty battery, barred. One that protects
/// nothing is an empty battery with an exclamation mark. A `charge` of None is a charge the UPS
/// does not give: the battery is drawn full. While `charging`, a bolt is beside the battery.
pub fn render(size: u32, level: Option<Level>, charge: Option<u8>, charging: bool, look: Look) -> Vec<u8> {
    let mut c = Canvas::new(size as usize);
    // The outline and the symbols.
    let line = match look.style {
        Style::Dark => DARK,
        Style::Light | Style::Contrast => LIGHT,
    };
    let halo = look.style == Style::Contrast;

    // The geometry is on a 64 by 64 grid. The battery is in the middle, or makes room for the bolt.
    let charging = charging && level.is_some_and(|level| level != Level::Unprotected);
    let left = if charging { 4.0 } else { 16.0 };
    let body = Rect {
        x: left,
        y: 13.0,
        w: 32.0,
        h: 46.0,
        r: 6.0,
    };
    let cap = Rect {
        x: left + 9.0,
        y: 4.0,
        w: 14.0,
        h: 8.0,
        r: 2.0,
    };

    if halo {
        c.paint(BLACK, 0.6, |x, y| body.sd(x, y).abs() - 4.5);
        c.paint(BLACK, 0.6, |x, y| cap.grow(2.0).sd(x, y));
        c.paint(BLACK, 0.35, |x, y| body.sd(x, y));
    }

    if let Some(level) = level.filter(|level| *level != Level::Unprotected) {
        let frac = charge.map_or(1.0, |v| (f32::from(v) / 100.0).clamp(0.08, 1.0));
        let inner = Rect {
            x: left + 5.0,
            y: 18.0,
            w: 22.0,
            h: 36.0,
            r: 2.0,
        };
        let h = inner.h * frac;
        let fill = Rect {
            y: inner.y + inner.h - h,
            h,
            ..inner
        };
        let colour = if look.minimal && matches!(level, Level::Online | Level::Unknown) {
            line
        } else {
            level_rgb(level)
        };
        c.paint(colour, 1.0, |x, y| fill.sd(x, y));
    }

    c.paint(line, 1.0, |x, y| body.sd(x, y).abs() - 2.25);
    c.paint(line, 1.0, |x, y| cap.sd(x, y));

    if level.is_none() {
        // A diagonal bar: the UPS cannot be reached.
        let (a, b) = ((12.0, 56.0), (52.0, 10.0));
        if halo {
            c.paint(BLACK, 0.6, |x, y| sd_segment((x, y), a, b) - 5.0);
        }
        c.paint(line, 1.0, |x, y| sd_segment((x, y), a, b) - 2.5);
    } else if level == Some(Level::Unprotected) {
        // An exclamation mark, in the colour of a warning: the devices are not protected.
        let (top, bottom, dot) = ((32.0, 22.0), (32.0, 38.0), (32.0, 48.0));
        let mark = level_rgb(Level::Unprotected);
        c.paint(mark, 1.0, |x, y| sd_segment((x, y), top, bottom) - 3.0);
        c.paint(mark, 1.0, |x, y| sd_segment((x, y), dot, dot) - 3.2);
    } else if charging {
        const BOLT: [(f32, f32); 6] = [
            (56.0, 16.0),
            (42.0, 38.0),
            (50.5, 38.0),
            (47.0, 56.0),
            (62.0, 32.0),
            (53.5, 32.0),
        ];
        if halo {
            c.paint(BLACK, 0.6, |x, y| sd_polygon((x, y), &BOLT) - 2.0);
        }
        c.paint(line, 1.0, |x, y| sd_polygon((x, y), &BOLT));
    }

    c.into_rgba()
}

// ---------------------------
//   rgba_to_argb
// ---------------------------
/// Turns RGBA into ARGB32 in network order, the format of StatusNotifierItem.
pub fn rgba_to_argb(mut data: Vec<u8>) -> Vec<u8> {
    for px in data.chunks_exact_mut(4) {
        px.rotate_right(1);
    }
    data
}

// ---------------------------
//   png
// ---------------------------
/// Turns RGBA pixels, `size` by `size`, into a PNG file, for the panel of Plasma. Its data is kept
/// as it is, not compressed: an icon is a few kilobytes, and no library is needed.
pub fn png(size: u32, rgba: &[u8]) -> Vec<u8> {
    let row = size as usize * 4;
    // Each row of the picture after the number of its filter: none.
    let mut raw = Vec::with_capacity((row + 1) * size as usize);
    for line in rgba.chunks_exact(row) {
        raw.push(0);
        raw.extend_from_slice(line);
    }
    // A zlib stream of stored blocks of deflate, each of 65535 bytes at most.
    let mut zlib = vec![0x78, 0x01];
    let last = raw.len().div_ceil(0xffff) - 1;
    for (i, block) in raw.chunks(0xffff).enumerate() {
        let len = block.len() as u16;
        zlib.push(u8::from(i == last));
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&size.to_be_bytes());
    header.extend_from_slice(&size.to_be_bytes());
    // Eight bits a channel, RGBA, the only compression, filter and order there are.
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in [(b"IHDR", &header), (b"IDAT", &zlib), (b"IEND", &Vec::new())] {
        file.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = file.len();
        file.extend_from_slice(kind);
        file.extend_from_slice(data);
        let crc = crc32(&file[start..]);
        file.extend_from_slice(&crc.to_be_bytes());
    }
    file
}

/// The checksum of a zlib stream.
fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// The checksum of a chunk of PNG.
fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

// ---------------------------
//   Canvas
// ---------------------------
/// The picture being drawn.
struct Canvas {
    /// Its side in pixels.
    size: usize,
    /// Pixels per unit of the 64 by 64 grid.
    scale: f32,
    /// The pixels, premultiplied.
    px: Vec<[f32; 4]>,
}

impl Canvas {
    /// A transparent picture of that side.
    fn new(size: usize) -> Self {
        Self {
            size,
            scale: size as f32 / 64.0,
            px: vec![[0.0; 4]; size * size],
        }
    }

    /// Composes a shape described by its signed distance (negative inside).
    fn paint(&mut self, rgb: [u8; 3], alpha: f32, sd: impl Fn(f32, f32) -> f32) {
        for py in 0..self.size {
            for px in 0..self.size {
                let x = (px as f32 + 0.5) / self.scale;
                let y = (py as f32 + 0.5) / self.scale;
                let cov = (0.5 - sd(x, y) * self.scale).clamp(0.0, 1.0) * alpha;
                if cov <= 0.0 {
                    continue;
                }
                let p = &mut self.px[py * self.size + px];
                for i in 0..3 {
                    p[i] = f32::from(rgb[i]) / 255.0 * cov + p[i] * (1.0 - cov);
                }
                p[3] = cov + p[3] * (1.0 - cov);
            }
        }
    }

    /// The picture as RGBA bytes, alpha not premultiplied.
    fn into_rgba(self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.px.len() * 4);
        for p in self.px {
            let a = p[3];
            for v in &p[..3] {
                let straight = if a > 0.0 { v / a } else { 0.0 };
                out.push((straight * 255.0).round().clamp(0.0, 255.0) as u8);
            }
            out.push((a * 255.0).round().clamp(0.0, 255.0) as u8);
        }
        out
    }
}

// ---------------------------
//   Shapes
// ---------------------------
/// A rounded rectangle on the grid.
#[derive(Clone, Copy)]
struct Rect {
    /// Left edge.
    x: f32,
    /// Top edge.
    y: f32,
    /// Width.
    w: f32,
    /// Height.
    h: f32,
    /// Corner radius.
    r: f32,
}

impl Rect {
    /// The rectangle made larger by `d` on every side.
    fn grow(self, d: f32) -> Rect {
        Rect {
            x: self.x - d,
            y: self.y - d,
            w: self.w + 2.0 * d,
            h: self.h + 2.0 * d,
            r: self.r + d / 2.0,
        }
    }

    /// The signed distance from the rounded rectangle.
    fn sd(&self, px: f32, py: f32) -> f32 {
        let r = self.r.min(self.w / 2.0).min(self.h / 2.0);
        let qx = (px - (self.x + self.w / 2.0)).abs() - self.w / 2.0 + r;
        let qy = (py - (self.y + self.h / 2.0)).abs() - self.h / 2.0 + r;
        let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
        outside + qx.max(qy).min(0.0) - r
    }
}

/// The distance from the segment a-b.
fn sd_segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (pax, pay) = (p.0 - a.0, p.1 - a.1);
    let (bax, bay) = (b.0 - a.0, b.1 - a.1);
    let len2 = bax * bax + bay * bay;
    let t = if len2 > 0.0 {
        ((pax * bax + pay * bay) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ((pax - bax * t).powi(2) + (pay - bay * t).powi(2)).sqrt()
}

/// The signed distance from a polygon given by its corners.
fn sd_polygon(p: (f32, f32), pts: &[(f32, f32)]) -> f32 {
    let mut dist = f32::MAX;
    let mut inside = false;
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        dist = dist.min(sd_segment(p, a, b));
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
    }
    if inside {
        -dist
    } else {
        dist
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_png_is_whole() {
        // The values the formats give as examples.
        assert_eq!(crc32(b"IEND"), 0xae42_6082);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
        let look = Look {
            style: Style::Contrast,
            minimal: false,
        };
        // 128 rows of 513 bytes: two blocks of deflate.
        let file = png(128, &render(128, Some(Level::Online), Some(80), true, look));
        assert!(file.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x80\0\0\0\x80\x08\x06"));
        assert!(file.ends_with(b"\0\0\0\0IEND\xae\x42\x60\x82"));
        assert_eq!(file.len(), 8 + 25 + 12 + 2 + 128 * 513 + 2 * 5 + 4 + 12);
    }

    /// A coloured look.
    fn coloured(style: Style) -> Look {
        Look { style, minimal: false }
    }

    #[test]
    fn render_has_expected_size_and_content() {
        let rgba = render(22, Some(Level::Online), Some(50), true, coloured(Style::Contrast));
        assert_eq!(rgba.len(), 22 * 22 * 4);
        // A transparent corner, a drawn centre.
        assert_eq!(rgba[3], 0);
        let center = (11 * 22 + 11) * 4;
        assert!(rgba[center + 3] > 0);
        let argb = rgba_to_argb(rgba.clone());
        assert_eq!(argb[center], rgba[center + 3]);
        assert_eq!(argb[center + 1], rgba[center]);
    }

    #[test]
    fn each_state_has_its_own_drawing() {
        // The centre of the battery, on a 64 by 64 grid: the fill, the bar, or the mark.
        let centre = |level, charge| {
            let rgba = render(64, level, charge, false, coloured(Style::Light));
            let i = (30 * 64 + 32) * 4;
            [rgba[i], rgba[i + 1], rgba[i + 2]]
        };
        assert_eq!(centre(Some(Level::Online), Some(100)), level_rgb(Level::Online));
        // A UPS that answers in a state not known keeps its charge, in grey; one that cannot be
        // reached has the bar, in the colour of the outline, and one in bypass the mark.
        assert_eq!(centre(Some(Level::Unknown), Some(100)), level_rgb(Level::Unknown));
        assert_eq!(centre(None, None), LIGHT);
        assert_eq!(centre(Some(Level::Unprotected), Some(100)), level_rgb(Level::Unprotected));
        // Beside the mark the battery is empty.
        let rgba = render(64, Some(Level::Unprotected), Some(100), false, coloured(Style::Light));
        assert_eq!(rgba[(30 * 64 + 24) * 4 + 3], 0);
    }

    #[test]
    fn a_bolt_is_beside_a_battery_that_charges() {
        // Two points at half height, on a 64 by 64 grid: in the battery moved aside, in the bolt.
        let points = |level, charging| {
            let rgba = render(64, level, Some(100), charging, coloured(Style::Light));
            [20, 52].map(|x| {
                let i = (35 * 64 + x) * 4;
                [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
            })
        };
        let opaque = |[r, g, b]: [u8; 3]| [r, g, b, 0xff];
        let green = opaque(level_rgb(Level::Online));
        assert_eq!(points(Some(Level::Online), true), [green, opaque(LIGHT)]);
        assert_eq!(points(Some(Level::Online), false)[1][3], 0);
        // A UPS that protects nothing has its mark, and no bolt.
        assert_eq!(points(Some(Level::Unprotected), true)[1][3], 0);
    }

    #[test]
    fn styles_change_the_outline() {
        // A point on the left edge of the body, at half height, on a 64 by 64 grid.
        let outline = |style| {
            let rgba = render(64, Some(Level::Online), Some(50), false, coloured(style));
            let i = (36 * 64 + 16) * 4;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        assert_eq!(outline(Style::Light), [0xf5, 0xf5, 0xf5, 0xff]);
        assert_eq!(outline(Style::Dark), [0x23, 0x26, 0x29, 0xff]);
        // Only the contrast style draws the halo, outside the outline.
        let beside = |style| render(64, Some(Level::Online), Some(50), false, coloured(style))[(36 * 64 + 12) * 4 + 3];
        assert_eq!(beside(Style::Light), 0);
        assert!(beside(Style::Contrast) > 0);
    }

    #[test]
    fn the_minimal_look_has_a_colour_only_for_what_asks_attention() {
        let fill = |level| {
            let look = Look {
                style: Style::Dark,
                minimal: true,
            };
            let rgba = render(64, Some(level), Some(100), false, look);
            let i = (30 * 64 + 32) * 4;
            [rgba[i], rgba[i + 1], rgba[i + 2]]
        };
        assert_eq!(fill(Level::Online), DARK);
        assert_eq!(fill(Level::OnBattery), level_rgb(Level::OnBattery));
        assert_eq!(fill(Level::LowBattery), level_rgb(Level::LowBattery));
    }
}
