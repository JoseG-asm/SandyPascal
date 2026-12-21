//! Live raster shadow-map policy for the title's known depth atlases.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use windows::Win32::Graphics::Direct3D12::D3D12_VIEWPORT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Mode {
    All = 0,
    Near = 1,
    Off = 2,
    Close = 3,
}

static MODE: AtomicU8 = AtomicU8::new(Mode::All as u8);
static LIVE_OVERRIDE: AtomicBool = AtomicBool::new(false);

pub fn set(mode: Mode) {
    MODE.store(mode as u8, Ordering::Relaxed);
}

/// Called when the user changes `Shadow rendering` live in the F10 menu,
/// overriding any startup `LARP_SKIP_SHADOW_MESH` env var without restarting.
pub fn set_live(mode: Mode) {
    MODE.store(mode as u8, Ordering::Relaxed);
    LIVE_OVERRIDE.store(true, Ordering::Release);
}

pub(crate) fn live_override() -> Option<Mode> {
    LIVE_OVERRIDE.load(Ordering::Acquire).then(Mode::current)
}

fn log_atlas_once(width: u32, height: u32, array_size: u32, slice: u32, tile: u32, mode: Mode, skipped: bool) {
    static SEEN: OnceLock<Mutex<HashSet<(u32, u32, u32, u32, u8, bool)>>> = OnceLock::new();
    let seen = SEEN.get_or_init(|| Mutex::new(HashSet::new()));
    if let Ok(mut guard) = seen.lock()
        && guard.len() < 48
        && guard.insert((width, height, array_size, tile, mode as u8, skipped))
    {
        tracing::info!(
            "shadow_rendering: target {}x{} array={} slice={} tile={} mode={} skipped={}",
            width,
            height,
            array_size,
            slice,
            tile,
            match mode {
                Mode::All => "all",
                Mode::Near => "near",
                Mode::Close => "close",
                Mode::Off => "off",
            },
            skipped,
        );
    }
}

/// True when `(width, height, array_size)` with square `tile` is a sun cascade
/// shadow atlas (handles both stock Series S/X sizes and `sun_shadow_tile_cap`
/// such as `512` -> `512x512x4`, `256x256x4`, `512x2048`, `1024x1024` 2x2).
pub(crate) fn is_sun_cascade_atlas(width: u32, height: u32, array_size: u32, tile: u32) -> bool {
    if tile == 0 {
        return false;
    }
    // 4-slice Texture2DArray (excludes 6-slice local-light cube maps).
    let array_4 = array_size == 4
        && width == height
        && (256..=2048).contains(&width)
        && tile == width;
    // Vertical 1x4 cascade atlas (256x1024, 512x2048, 768x3072, 1024x4096, 1280x5120...).
    let vertical_1x4 = array_size <= 1
        && height == width.saturating_mul(4)
        && (256..=2048).contains(&width)
        && tile == width;
    // 2x2 square cascade atlas (e.g. 512x512 with 256px tiles, 1024x1024 with 512px tiles).
    let grid_2x2 = array_size <= 1
        && width == height
        && tile.saturating_mul(2) == width
        && (256..=1024).contains(&tile);
    // Legacy explicit Series S/X sizes (keeps compatibility with callers passing array_size=0/1).
    let known = matches!(
        (width, height),
        (256, 256)
            | (512, 512)
            | (768, 768)
            | (256, 1024)
            | (512, 2048)
            | (768, 3072)
            | (1024, 4096)
            | (1280, 5120)
    ) && (array_size <= 4);
    array_4 || vertical_1x4 || grid_2x2 || known
}

impl Mode {
    pub(crate) fn current() -> Self {
        match MODE.load(Ordering::Relaxed) {
            1 => Self::Near,
            2 => Self::Off,
            3 => Self::Close,
            _ => Self::All,
        }
    }

    pub(crate) fn skips(
        self,
        (width, height, array_size, slice): (u32, u32, u32, u32),
        viewports: &[D3D12_VIEWPORT],
    ) -> bool {
        if self == Self::All || viewports.is_empty() {
            return false;
        }
        let first_tile = viewports[0].Width;
        let tile_u32 = if first_tile > 0.0 && (first_tile - viewports[0].Height).abs() < 0.5 {
            first_tile.round() as u32
        } else {
            0
        };
        let cascades = is_sun_cascade_atlas(width, height, array_size, tile_u32);
        let skip_1536 = self == Self::Close && (width, height) == (1536, 1536);
        let local_shadow = self == Self::Off
            && tile_u32 > 0
            && ((width, height) == (1536, 1536)
                || (width == height && (256..=2048).contains(&width) && array_size >= 4)
                || (width == height && (512..=4096).contains(&width) && tile_u32 <= width));
        if !(cascades || local_shadow || skip_1536) {
            return false;
        }
        let skipped = viewports.iter().all(|vp| {
            let tile = vp.Width;
            if !(tile > 0.0
                && tile == vp.Height
                && vp.TopLeftX >= 0.0
                && vp.TopLeftY >= 0.0
                && vp.TopLeftX + tile <= width as f32
                && vp.TopLeftY + tile <= height as f32)
            {
                return false;
            }
            if self == Self::Off || skip_1536 {
                return true;
            }
            let columns = ((width as f32 / tile).round() as u32).max(1);
            let column = (vp.TopLeftX / tile).round() as u32;
            let row = (vp.TopLeftY / tile).round() as u32;
            let cascade = if slice > 0 { slice } else { row.saturating_mul(columns).saturating_add(column) };
            let keep = if self == Self::Close { 1 } else { 2 };
            cascade >= keep
        });
        log_atlas_once(width, height, array_size, slice, tile_u32, self, skipped);
        skipped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadow_modes_preserve_near_cascades_and_unknown_depth_targets() {
        let top = D3D12_VIEWPORT { Width: 512.0, Height: 512.0, ..Default::default() };
        let far = D3D12_VIEWPORT { TopLeftY: 1024.0, ..top };
        let array = D3D12_VIEWPORT { Width: 768.0, Height: 768.0, ..top };
        let tile512 = D3D12_VIEWPORT { Width: 512.0, Height: 512.0, ..Default::default() };
        let grid_c2 = D3D12_VIEWPORT { TopLeftX: 0.0, TopLeftY: 512.0, ..tile512 };

        assert!(!Mode::Near.skips((512, 2048, 1, 0), &[top]));
        assert!(Mode::Near.skips((512, 2048, 1, 0), &[far]));
        assert!(!Mode::Near.skips((512, 2048, 1, 0), &[top, far]));
        assert!(!Mode::Near.skips((768, 768, 4, 1), &[array]));
        assert!(Mode::Near.skips((768, 768, 4, 2), &[array]));
        // sun_shadow_tile_cap = 512 -> 512x512x4 and 1024x1024 2x2
        assert!(!Mode::Near.skips((512, 512, 4, 0), &[tile512]));
        assert!(!Mode::Near.skips((512, 512, 4, 1), &[tile512]));
        assert!(Mode::Near.skips((512, 512, 4, 2), &[tile512]));
        assert!(Mode::Near.skips((512, 512, 4, 3), &[tile512]));
        assert!(!Mode::Near.skips((1024, 1024, 1, 0), &[tile512]));
        assert!(Mode::Near.skips((1024, 1024, 1, 0), &[grid_c2]));
        // Local 6-face cube maps are untouched by Mode::Near
        assert!(!Mode::Near.skips((512, 512, 6, 2), &[tile512]));
        // Mode::Off disables all shadow atlases including 512x512x4 and 1536x1536
        assert!(Mode::Off.skips((512, 512, 4, 0), &[tile512]));
        assert!(Mode::Off.skips((512, 2048, 1, 0), &[top]));
        assert!(Mode::Off.skips((1536, 1536, 1, 0), &[array]));
        assert!(Mode::Off.skips((512, 512, 6, 2), &[tile512]));
        assert!(!Mode::Off.skips((1920, 1080, 1, 0), &[top]));
        assert!(!Mode::Off.skips((512, 2048, 1, 0), &[]));
        assert!(!Mode::All.skips((512, 2048, 1, 0), &[far]));
        // Mode::Close keeps only cascade 0 and skips 1536x1536 (same as LARP_SKIP_SHADOW_MESH=pascal)
        assert!(!Mode::Close.skips((512, 512, 4, 0), &[tile512]));
        assert!(Mode::Close.skips((512, 512, 4, 1), &[tile512]));
        assert!(Mode::Close.skips((1536, 1536, 1, 0), &[array]));
        assert!(!Mode::Close.skips((512, 512, 6, 2), &[tile512]));
    }
}
