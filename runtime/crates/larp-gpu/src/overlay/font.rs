//! The overlay's typography: crisp anti-aliased proportional Windows GDI
//! ("Segoe UI" with full Cyrillic + Latin + Unicode symbol support), cached
//! per-span onto a reusable 32-bit DIBSection, with a built-in Scale2x
//! bitmap fallback (ASCII + Cyrillic) for headless tests.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// Glyphs from 0x20 (space) to 0x7E (tilde) for fallback bitmap rendering.
const GLYPHS: [&str; 95] = [
    "...../...../...../...../...../...../...../...../.....", // space
    "..#../..#../..#../..#../..#../...../..#../...../.....", // !
    ".#.#./.#.#./...../...../...../...../...../...../.....", // "
    ".#.#./.#.#./#####/.#.#./#####/.#.#./.#.#./...../.....", // #
    "..#../.####/#.#../.###./..#.#/####./..#../...../.....", // $
    "##.../##..#/...#./..#../.#.../#..##/...##/...../.....", // %
    ".##../#..#./#.#../.#.../#.#.#/#..#./.##.#/...../.....", // &
    "..#../..#../...../...../...../...../...../...../.....", // '
    "...#./..#../.#.../.#.../.#.../..#../...#./...../.....", // (
    ".#.../..#../...#./...#./...#./..#../.#.../...../.....", // )
    "...../..#../#.#.#/.###./#.#.#/..#../...../...../.....", // *
    "...../..#../..#../#####/..#../..#../...../...../.....", // +
    "...../...../...../...../...../..#../..#../.#.../.....", // ,
    "...../...../...../#####/...../...../...../...../.....", // -
    "...../...../...../...../...../...../..#../...../.....", // .
    "...../....#/...#./..#../.#.../#..../...../...../.....", // /
    ".###./#...#/#..##/#.#.#/##..#/#...#/.###./...../.....", // 0
    "..#../.##../..#../..#../..#../..#../.###./...../.....", // 1
    ".###./#...#/....#/...#./..#../.#.../#####/...../.....", // 2
    "#####/...#./..#../...#./....#/#...#/.###./...../.....", // 3
    "...#./..##./.#.#./#..#./#####/...#./...#./...../.....", // 4
    "#####/#..../####./....#/....#/#...#/.###./...../.....", // 5
    "..##./.#.../#..../####./#...#/#...#/.###./...../.....", // 6
    "#####/....#/...#./..#../.#.../.#.../.#.../...../.....", // 7
    ".###./#...#/#...#/.###./#...#/#...#/.###./...../.....", // 8
    ".###./#...#/#...#/.####/....#/...#./.##../...../.....", // 9
    "...../...../..#../...../...../..#../...../...../.....", // :
    "...../...../..#../...../...../..#../.#.../...../.....", // ;
    "...#./..#../.#.../#..../.#.../..#../...#./...../.....", // <
    "...../...../#####/...../#####/...../...../...../.....", // =
    ".#.../..#../...#./....#/...#./..#../.#.../...../.....", // >
    ".###./#...#/....#/...#./..#../...../..#../...../.....", // ?
    ".###./#...#/....#/.##.#/#.#.#/#.#.#/.###./...../.....", // @
    ".###./#...#/#...#/#####/#...#/#...#/#...#/...../.....", // A
    "####./#...#/#...#/####./#...#/#...#/####./...../.....", // B
    ".###./#...#/#..../#..../#..../#...#/.###./...../.....", // C
    "###../#..#./#...#/#...#/#...#/#..#./###../...../.....", // D
    "#####/#..../#..../####./#..../#..../#####/...../.....", // E
    "#####/#..../#..../####./#..../#..../#..../...../.....", // F
    ".###./#...#/#..../#.###/#...#/#...#/.####/...../.....", // G
    "#...#/#...#/#...#/#####/#...#/#...#/#...#/...../.....", // H
    ".###./..#../..#../..#../..#../..#../.###./...../.....", // I
    "..###/...#./...#./...#./...#./#..#./.##../...../.....", // J
    "#...#/#..#./#.#../##.../#.#../#..#./#...#/...../.....", // K
    "#..../#..../#..../#..../#..../#..../#####/...../.....", // L
    "#...#/##.##/#.#.#/#.#.#/#...#/#...#/#...#/...../.....", // M
    "#...#/#...#/##..#/#.#.#/#..##/#...#/#...#/...../.....", // N
    ".###./#...#/#...#/#...#/#...#/#...#/.###./...../.....", // O
    "####./#...#/#...#/####./#..../#..../#..../...../.....", // P
    ".###./#...#/#...#/#...#/#.#.#/#..#./.##.#/...../.....", // Q
    "####./#...#/#...#/####./#.#../#..#./#...#/...../.....", // R
    ".####/#..../#..../.###./....#/....#/####./...../.....", // S
    "#####/..#../..#../..#../..#../..#../..#../...../.....", // T
    "#...#/#...#/#...#/#...#/#...#/#...#/.###./...../.....", // U
    "#...#/#...#/#...#/#...#/#...#/.#.#./..#../...../.....", // V
    "#...#/#...#/#...#/#.#.#/#.#.#/#.#.#/.#.#./...../.....", // W
    "#...#/#...#/.#.#./..#../.#.#./#...#/#...#/...../.....", // X
    "#...#/#...#/#...#/.#.#./..#../..#../..#../...../.....", // Y
    "#####/....#/...#./..#../.#.../#..../#####/...../.....", // Z
    ".###./.#.../.#.../.#.../.#.../.#.../.###./...../.....", // [
    "...../#..../.#.../..#../...#./....#/...../...../.....", // backslash
    ".###./...#./...#./...#./...#./...#./.###./...../.....", // ]
    "..#../.#.#./#...#/...../...../...../...../...../.....", // ^
    "...../...../...../...../...../...../#####/...../.....", // _
    ".#.../..#../...../...../...../...../...../...../.....", // `
    "...../...../.###./....#/.####/#...#/.####/...../.....", // a
    "#..../#..../#.##./##..#/#...#/#...#/####./...../.....", // b
    "...../...../.###./#..../#..../#...#/.###./...../.....", // c
    "....#/....#/.##.#/#..##/#...#/#...#/.####/...../.....", // d
    "...../...../.###./#...#/#####/#..../.###./...../.....", // e
    "..##./.#..#/.#.../###../.#.../.#.../.#.../...../.....", // f
    "...../...../.####/#...#/#...#/#...#/.####/....#/.###.", // g
    "#..../#..../#.##./##..#/#...#/#...#/#...#/...../.....", // h
    "..#../...../.##../..#../..#../..#../.###./...../.....", // i
    "...#./...../..##./...#./...#./...#./...#./#..#./.##..", // j
    "#..../#..../#..#./#.#../##.../#.#../#..#./...../.....", // k
    ".##../..#../..#../..#../..#../..#../.###./...../.....", // l
    "...../...../##.#./#.#.#/#.#.#/#.#.#/#.#.#/...../.....", // m
    "...../...../#.##./##..#/#...#/#...#/#...#/...../.....", // n
    "...../...../.###./#...#/#...#/#...#/.###./...../.....", // o
    "...../...../####./#...#/#...#/#...#/####./#..../#....", // p
    "...../...../.####/#...#/#...#/#...#/.####/....#/....#", // q
    "...../...../#.##./##..#/#..../#..../#..../...../.....", // r
    "...../...../.###./#..../.###./....#/####./...../.....", // s
    ".#.../.#.../###../.#.../.#.../.#..#/..##./...../.....", // t
    "...../...../#...#/#...#/#...#/#..##/.##.#/...../.....", // u
    "...../...../#...#/#...#/#...#/.#.#./..#../...../.....", // v
    "...../...../#...#/#...#/#.#.#/#.#.#/.#.#./...../.....", // w
    "...../...../#...#/.#.#./..#../.#.#./#...#/...../.....", // x
    "...../...../#...#/#...#/#...#/#...#/.####/....#/.###.", // y
    "...../...../#####/...#./..#../.#.../#####/...../.....", // z
    "...#./..#../..#../.#.../..#../..#../...#./...../.....", // {
    "..#../..#../..#../..#../..#../..#../..#../...../.....", // |
    ".#.../..#../..#../...#./..#../..#../.#.../...../.....", // }
    "...../...../.#.../#.#.#/...#./...../...../...../.....", // ~
];

/// A glyph's size before smoothing (fallback bitmap).
pub(crate) const WIDTH: usize = 5;
pub(crate) const HEIGHT: usize = 9;

fn cyrillic_pattern(c: char) -> Option<&'static str> {
    Some(match c {
        'А' => ".###./#...#/#...#/#####/#...#/#...#/#...#/...../.....",
        'Б' => "#####/#..../#..../####./#...#/#...#/####./...../.....",
        'В' => "####./#...#/#...#/####./#...#/#...#/####./...../.....",
        'Г' => "#####/#..../#..../#..../#..../#..../#..../...../.....",
        'Д' => "..##./.#..#/.#..#/.#..#/.#..#/#####/#...#/...../.....",
        'Е' => "#####/#..../#..../####./#..../#..../#####/...../.....",
        'Ё' => ".#.#./#####/#..../####./#..../#..../#####/...../.....",
        'Ж' => "#.#.#/#.#.#/.###./..#../.###./#.#.#/#.#.#/...../.....",
        'З' => ".###./#...#/....#/.###./....#/#...#/.###./...../.....",
        'И' => "#...#/#...#/#..##/#.#.#/##..#/#...#/#...#/...../.....",
        'Й' => ".###./#...#/#..##/#.#.#/##..#/#...#/#...#/...../.....",
        'К' => "#...#/#..#./#.#../##.../#.#../#..#./#...#/...../.....",
        'Л' => "..###/.#..#/.#..#/.#..#/.#..#/#...#/#...#/...../.....",
        'М' => "#...#/##.##/#.#.#/#.#.#/#...#/#...#/#...#/...../.....",
        'Н' => "#...#/#...#/#...#/#####/#...#/#...#/#...#/...../.....",
        'О' => ".###./#...#/#...#/#...#/#...#/#...#/.###./...../.....",
        'П' => "#####/#...#/#...#/#...#/#...#/#...#/#...#/...../.....",
        'Р' => "####./#...#/#...#/####./#..../#..../#..../...../.....",
        'С' => ".###./#...#/#..../#..../#..../#...#/.###./...../.....",
        'Т' => "#####/..#../..#../..#../..#../..#../..#../...../.....",
        'У' => "#...#/#...#/#...#/.####/....#/#...#/.###./...../.....",
        'Ф' => "..#../.###./#.#.#/#.#.#/#.#.#/.###./..#../...../.....",
        'Х' => "#...#/#...#/.#.#./..#../.#.#./#...#/#...#/...../.....",
        'Ц' => "#..#./#..#./#..#./#..#./#..#./#####/....#/...../.....",
        'Ч' => "#...#/#...#/#...#/.####/....#/....#/....#/...../.....",
        'Ш' => "#.#.#/#.#.#/#.#.#/#.#.#/#.#.#/#.#.#/#####/...../.....",
        'Щ' => "#.#.#/#.#.#/#.#.#/#.#.#/#.#.#/#####/....#/...../.....",
        'Ъ' => "##.../.#.../.#.../.###./.#..#/.#..#/.###./...../.....",
        'Ы' => "#...#/#...#/#...#/###.#/#.#.#/#.#.#/###.#/...../.....",
        'Ь' => "#..../#..../#..../####./#...#/#...#/####./...../.....",
        'Э' => ".###./#...#/....#/..###/....#/#...#/.###./...../.....",
        'Ю' => "#.##./#.#.#/###.#/#.#.#/#.#.#/#.#.#/#.##./...../.....",
        'Я' => ".####/#...#/#...#/.####/..#.#/.#..#/#...#/...../.....",
        'а' => "...../...../.###./....#/.####/#...#/.####/...../.....",
        'б' => "..##./.#.../#..../####./#...#/#...#/.###./...../.....",
        'в' => "...../...../####./#...#/####./#...#/####./...../.....",
        'г' => "...../...../#####/#..../#..../#..../#..../...../.....",
        'д' => "...../...../..##./.#..#/.#..#/#####/#...#/...../.....",
        'е' => "...../...../.###./#...#/#####/#..../.###./...../.....",
        'ё' => ".#.#./...../.###./#...#/#####/#..../.###./...../.....",
        'ж' => "...../...../#.#.#/.###./..#../.###./#.#.#/...../.....",
        'з' => "...../...../####./....#/..##./....#/####./...../.....",
        'и' => "...../...../#...#/#..##/#.#.#/##..#/#...#/...../.....",
        'й' => ".###./...../#...#/#..##/#.#.#/##..#/#...#/...../.....",
        'к' => "...../...../#..#./#.#../##.../#.#../#..#./...../.....",
        'л' => "...../...../..###/.#..#/.#..#/#...#/#...#/...../.....",
        'м' => "...../...../#...#/##.##/#.#.#/#...#/#...#/...../.....",
        'н' => "...../...../#...#/#...#/#####/#...#/#...#/...../.....",
        'о' => "...../...../.###./#...#/#...#/#...#/.###./...../.....",
        'п' => "...../...../#####/#...#/#...#/#...#/#...#/...../.....",
        'р' => "...../...../####./#...#/#...#/####./#..../#..../.....",
        'с' => "...../...../.###./#..../#..../#...#/.###./...../.....",
        'т' => "...../...../#####/..#../..#../..#../..#../...../.....",
        'у' => "...../...../#...#/#...#/#...#/.####/....#/.###./.....",
        'ф' => "...../..#../.###./#.#.#/#.#.#/.###./..#../...../.....",
        'х' => "...../...../#...#/.#.#./..#../.#.#./#...#/...../.....",
        'ц' => "...../...../#..#./#..#./#..#./#####/....#/...../.....",
        'ч' => "...../...../#...#/#...#/.####/....#/....#/...../.....",
        'ш' => "...../...../#.#.#/#.#.#/#.#.#/#.#.#/#####/...../.....",
        'щ' => "...../...../#.#.#/#.#.#/#.#.#/#####/....#/...../.....",
        'ъ' => "...../...../##.../.#.../.###./.#..#/.###./...../.....",
        'ы' => "...../...../#...#/#...#/###.#/#.#.#/###.#/...../.....",
        'ь' => "...../...../#..../#..../####./#...#/####./...../.....",
        'э' => "...../...../####./....#/..###/....#/####./...../.....",
        'ю' => "...../...../#.##./###.#/#.#.#/#.#.#/#.##./...../.....",
        'я' => "...../...../.####/#...#/.####/.#..#/#...#/...../.....",
        '—' | '–' => "...../...../...../#####/...../...../...../...../.....",
        '·' | '•' => "...../...../...../..#../...../...../...../...../.....",
        '×' => "...../...../#...#/.#.#./..#../.#.#./#...#/...../.....",
        '«' => "...../...../..#.#/.#.#./#.#../.#.#./..#.#/...../.....",
        '»' => "...../...../#.#../.#.#./..#.#/.#.#./#.#../...../.....",
        '←' => "...../...../..#../.#.../#####/.#.../..#../...../.....",
        '→' => "...../...../..#../...#./#####/...#./..#../...../.....",
        '↑' => "...../..#../.#.#./#.#.#/..#../..#../..#../...../.....",
        '↓' => "...../..#../..#../..#../#.#.#/.#.#./..#../...../.....",
        _ => return None,
    })
}

fn rows(c: char) -> [u8; HEIGHT] {
    let pattern = if let Some(p) = cyrillic_pattern(c) {
        p
    } else {
        let code = c as u32;
        if !(0x20..0x7F).contains(&code) {
            return [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F, 0, 0];
        }
        GLYPHS[(code - 0x20) as usize]
    };
    let mut out = [0u8; HEIGHT];
    for (row, text) in pattern.split('/').enumerate().take(HEIGHT) {
        out[row] = text
            .bytes()
            .fold(0, |bits, b| (bits << 1) | u8::from(b == b'#'));
    }
    out
}

/// The glyph of `c` smoothed to twice its size: `2 * HEIGHT` rows of
/// `2 * WIDTH` pixels, true where set.
pub(crate) fn glyph(c: char) -> [[bool; 2 * WIDTH]; 2 * HEIGHT] {
    let rows = rows(c);
    let at = |x: isize, y: isize| {
        (0..WIDTH as isize).contains(&x)
            && (0..HEIGHT as isize).contains(&y)
            && rows[y as usize] >> (WIDTH as isize - 1 - x) & 1 != 0
    };
    let mut out = [[false; 2 * WIDTH]; 2 * HEIGHT];
    for y in 0..HEIGHT as isize {
        for x in 0..WIDTH as isize {
            let p = at(x, y);
            let (up, left, right, down) = (at(x, y - 1), at(x - 1, y), at(x + 1, y), at(x, y + 1));
            let e0 = if left == up && left != down && up != right { up } else { p };
            let e1 = if up == right && up != left && right != down { right } else { p };
            let e2 = if down == left && down != right && left != up { left } else { p };
            let e3 = if right == down && right != up && down != left { down } else { p };
            let (ox, oy) = (2 * x as usize, 2 * y as usize);
            out[oy][ox] = e0;
            out[oy][ox + 1] = e1;
            out[oy + 1][ox] = e2;
            out[oy + 1][ox + 1] = e3;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Anti-aliased Windows GDI text rasterizer (Segoe UI — crisp proportional
// typography with native Cyrillic, Latin, kerning, and 8-bit alpha blending).
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod gdi {
    use super::*;
    use std::ffi::c_void;

    const DIB_RGB_COLORS: u32 = 0;
    const TRANSPARENT: i32 = 1;
    const ANTIALIASED_QUALITY: u32 = 4;
    const DEFAULT_CHARSET: u32 = 1;
    const OUT_TT_PRECIS: u32 = 4;
    const CLIP_DEFAULT_PRECIS: u32 = 0;
    const FF_SWISS: u32 = 2 << 4;
    const FW_REGULAR: i32 = 400;
    const FW_SEMIBOLD: i32 = 600;

    #[repr(C)]
    struct BitmapInfoHeader {
        bi_size: u32,
        bi_width: i32,
        bi_height: i32,
        bi_planes: u16,
        bi_bit_count: u16,
        bi_compression: u32,
        bi_size_image: u32,
        bi_x_pels_per_meter: i32,
        bi_y_pels_per_meter: i32,
        bi_clr_used: u32,
        bi_clr_important: u32,
    }

    #[repr(C)]
    struct BitmapInfo {
        bmi_header: BitmapInfoHeader,
        bmi_colors: [u32; 1],
    }

    #[repr(C)]
    struct Size {
        cx: i32,
        cy: i32,
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
        fn DeleteDC(hdc: *mut c_void) -> i32;
        fn CreateDIBSection(
            hdc: *mut c_void,
            pbmi: *const BitmapInfo,
            usage: u32,
            ppv_bits: *mut *mut c_void,
            h_section: *mut c_void,
            offset: u32,
        ) -> *mut c_void;
        fn SelectObject(hdc: *mut c_void, h: *mut c_void) -> *mut c_void;
        fn CreateFontW(
            c_height: i32,
            c_width: i32,
            c_escapement: i32,
            c_orientation: i32,
            c_weight: i32,
            b_italic: u32,
            b_underline: u32,
            b_strike_out: u32,
            i_char_set: u32,
            i_out_precision: u32,
            i_clip_precision: u32,
            i_quality: u32,
            i_pitch_and_family: u32,
            psz_face_name: *const u16,
        ) -> *mut c_void;
        fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
        fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
        fn TextOutW(hdc: *mut c_void, x: i32, y: i32, lp_string: *const u16, c: i32) -> i32;
        fn GetTextExtentPoint32W(
            hdc: *mut c_void,
            lp_string: *const u16,
            c: i32,
            psizl: *mut Size,
        ) -> i32;
        fn GdiFlush() -> i32;
    }

    const SURF_W: usize = 1600;
    const SURF_H: usize = 80;

    struct Surface {
        hdc: *mut c_void,
        _bmp: *mut c_void,
        bits: *mut u32,
        fonts: HashMap<(u32, bool), *mut c_void>,
    }

    // SAFETY: guarded by a single `Mutex` and only accessed while locked.
    unsafe impl Send for Surface {}

    impl Surface {
        fn init() -> Option<Self> {
            unsafe {
                let hdc = CreateCompatibleDC(std::ptr::null_mut());
                if hdc.is_null() {
                    return None;
                }
                let bmi = BitmapInfo {
                    bmi_header: BitmapInfoHeader {
                        bi_size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                        bi_width: SURF_W as i32,
                        bi_height: -(SURF_H as i32), // top-down DIB
                        bi_planes: 1,
                        bi_bit_count: 32,
                        bi_compression: 0,
                        bi_size_image: 0,
                        bi_x_pels_per_meter: 0,
                        bi_y_pels_per_meter: 0,
                        bi_clr_used: 0,
                        bi_clr_important: 0,
                    },
                    bmi_colors: [0],
                };
                let mut bits: *mut c_void = std::ptr::null_mut();
                let bmp = CreateDIBSection(
                    hdc,
                    &bmi,
                    DIB_RGB_COLORS,
                    &mut bits,
                    std::ptr::null_mut(),
                    0,
                );
                if bmp.is_null() || bits.is_null() {
                    DeleteDC(hdc);
                    return None;
                }
                SelectObject(hdc, bmp);
                SetBkMode(hdc, TRANSPARENT);
                SetTextColor(hdc, 0x00FF_FFFF);
                Some(Self {
                    hdc,
                    _bmp: bmp,
                    bits: bits.cast::<u32>(),
                    fonts: HashMap::new(),
                })
            }
        }

        fn font(&mut self, px_h: u32, bold: bool) -> *mut c_void {
            let h = px_h.clamp(10, 64);
            if let Some(&f) = self.fonts.get(&(h, bold)) {
                return f;
            }
            let face: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
            // Negative height requests exact character height (em height) in pixels.
            let f = unsafe {
                CreateFontW(
                    -(h as i32),
                    0,
                    0,
                    0,
                    if bold { FW_SEMIBOLD } else { FW_REGULAR },
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_TT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    ANTIALIASED_QUALITY,
                    FF_SWISS,
                    face.as_ptr(),
                )
            };
            if !f.is_null() {
                self.fonts.insert((h, bold), f);
            }
            f
        }

        fn measure(&mut self, text: &str, px_h: u32, bold: bool) -> Option<(u32, u32)> {
            if text.is_empty() {
                return Some((0, px_h));
            }
            let f = self.font(px_h, bold);
            if f.is_null() {
                return None;
            }
            let wide: Vec<u16> = text.encode_utf16().collect();
            let mut sz = Size { cx: 0, cy: 0 };
            unsafe {
                SelectObject(self.hdc, f);
                if GetTextExtentPoint32W(self.hdc, wide.as_ptr(), wide.len() as i32, &mut sz) == 0 {
                    return None;
                }
            }
            Some((sz.cx.max(0) as u32, sz.cy.max(0) as u32))
        }

        fn draw(
            &mut self,
            pixels: &mut [[u8; 3]],
            buf_w: u32,
            buf_h: u32,
            dst_x: u32,
            dst_y: u32,
            max_x: u32,
            text: &str,
            px_h: u32,
            bold: bool,
            colour: [u8; 3],
        ) -> Option<u32> {
            if text.is_empty() || dst_x >= max_x.min(buf_w) || dst_y >= buf_h {
                return Some(0);
            }
            let f = self.font(px_h, bold);
            if f.is_null() {
                return None;
            }
            let wide: Vec<u16> = text.encode_utf16().collect();
            let avail_w = (max_x.min(buf_w) - dst_x) as usize;
            let draw_w_cap = avail_w.min(SURF_W);
            let mut sz = Size { cx: 0, cy: 0 };
            unsafe {
                SelectObject(self.hdc, f);
                if GetTextExtentPoint32W(self.hdc, wide.as_ptr(), wide.len() as i32, &mut sz) == 0 {
                    return None;
                }
                let rw = (sz.cx.max(0) as usize + 2).min(draw_w_cap);
                let rh = (sz.cy.max(0) as usize + 2).min(SURF_H);
                if rw == 0 || rh == 0 {
                    return Some(0);
                }
                // Zero only the dirty sub-rect we are about to draw into.
                for y in 0..rh {
                    std::ptr::write_bytes(self.bits.add(y * SURF_W), 0, rw);
                }
                TextOutW(self.hdc, 0, 0, wide.as_ptr(), wide.len() as i32);
                GdiFlush();
                let copy_h = rh.min((buf_h - dst_y) as usize);
                for y in 0..copy_h {
                    let src_row = self.bits.add(y * SURF_W);
                    let dst_off = (dst_y as usize + y) * buf_w as usize + dst_x as usize;
                    for x in 0..rw {
                        let px = *src_row.add(x);
                        // White text on black background -> grayscale coverage in low byte.
                        let alpha = (px & 0xFF) as u16;
                        if alpha == 0 {
                            continue;
                        }
                        if alpha == 255 {
                            pixels[dst_off + x] = colour;
                        } else {
                            let inv = 255 - alpha;
                            let under = pixels[dst_off + x];
                            pixels[dst_off + x] = [
                                ((u16::from(under[0]) * inv + u16::from(colour[0]) * alpha + 127) / 255) as u8,
                                ((u16::from(under[1]) * inv + u16::from(colour[1]) * alpha + 127) / 255) as u8,
                                ((u16::from(under[2]) * inv + u16::from(colour[2]) * alpha + 127) / 255) as u8,
                            ];
                        }
                    }
                }
                Some(sz.cx.max(0) as u32)
            }
        }
    }

    static GDI: OnceLock<Option<Mutex<Surface>>> = OnceLock::new();

    pub(super) fn draw_text(
        pixels: &mut [[u8; 3]],
        buf_w: u32,
        buf_h: u32,
        dst_x: u32,
        dst_y: u32,
        max_x: u32,
        text: &str,
        px_h: u32,
        bold: bool,
        colour: [u8; 3],
    ) -> Option<u32> {
        let m = GDI.get_or_init(|| Surface::init().map(Mutex::new)).as_ref()?;
        let mut s = m.lock().unwrap_or_else(|e| e.into_inner());
        s.draw(pixels, buf_w, buf_h, dst_x, dst_y, max_x, text, px_h, bold, colour)
    }

    pub(super) fn measure_text(text: &str, px_h: u32, bold: bool) -> Option<(u32, u32)> {
        let m = GDI.get_or_init(|| Surface::init().map(Mutex::new)).as_ref()?;
        let mut s = m.lock().unwrap_or_else(|e| e.into_inner());
        s.measure(text, px_h, bold)
    }
}

/// Measures proportional Segoe UI text `(width_px, height_px)` with fallback.
pub(crate) fn measure_smooth_text(text: &str, px_h: u32, bold: bool) -> (u32, u32) {
    #[cfg(windows)]
    if let Some(sz) = gdi::measure_text(text, px_h, bold) {
        return sz;
    }
    let _ = bold;
    ((text.chars().count() as u32 * px_h * 56) / 100, px_h)
}

/// Renders anti-aliased proportional Segoe UI text (with full Cyrillic support)
/// into `pixels`. Returns `Some(advance_px)` on success, `None` if unavailable.
pub(crate) fn draw_smooth_text(
    pixels: &mut [[u8; 3]],
    buf_w: u32,
    buf_h: u32,
    dst_x: u32,
    dst_y: u32,
    max_x: u32,
    text: &str,
    px_h: u32,
    bold: bool,
    colour: [u8; 3],
) -> Option<u32> {
    #[cfg(windows)]
    {
        gdi::draw_text(pixels, buf_w, buf_h, dst_x, dst_y, max_x, text, px_h, bold, colour)
    }
    #[cfg(not(windows))]
    {
        let _ = (pixels, buf_w, buf_h, dst_x, dst_y, max_x, text, px_h, bold, colour);
        None
    }
}
