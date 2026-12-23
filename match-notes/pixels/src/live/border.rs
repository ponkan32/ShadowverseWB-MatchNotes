//! Non-interactive decoration. The Windows capture indicator stays enabled.
use std::ptr::{null, null_mut};
use windows_sys::{
    Win32::{
        Foundation::{HWND, POINT, RECT, SIZE},
        Graphics::{
            Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Gdi::*,
        },
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::w,
};

const ICE: [[u8; 3]; 7] = [
    [103, 151, 216],
    [179, 239, 250],
    [220, 255, 255],
    [148, 230, 234],
    [219, 250, 255],
    [175, 193, 239],
    [244, 182, 221],
];

fn paint(pixels: &mut [u32], w: usize, h: usize, pearl: bool) {
    pixels.fill(0);
    let thickness = if pearl { 6 } else { 3 };
    for y in 0..h {
        let dy = y.min(h - 1 - y);
        let ink = |x: usize| -> u32 {
            let dx = x.min(w - 1 - x);
            let edge = dx.min(dy);
            let diamond =
                (x.abs_diff(w / 2) + dy.abs_diff(4)).min(y.abs_diff(h / 2) + dx.abs_diff(4));
            if pearl && diamond <= 5 {
                return match diamond {
                    0..=2 => 0xff9fcef7,
                    3..=4 => 0xffefffff,
                    _ => 0xff57729b,
                };
            }
            if edge >= thickness {
                return 0;
            }
            if !pearl {
                return [0xff80c3ea, 0xffd4f8ff, 0xffa7e1fa][edge];
            }
            let t = 3.0 * (x as f32 / w as f32 + y as f32 / h as f32);
            let i = (t as usize).min(5);
            let mut color = 0xff000000;
            for c in 0..3 {
                let a = ICE[i][c] as f32;
                let b = ICE[i + 1][c] as f32;
                let v = a + (b - a) * (t - i as f32);
                let v = match edge {
                    0 | 5 => v * 0.46,
                    1 => v * 0.83,
                    2 => v * 0.4 + 153.,
                    3 => v,
                    _ => v * 0.72,
                };
                color |= (v as u32) << (16 - c * 8);
            }
            color
        };
        let line = &mut pixels[y * w..(y + 1) * w];
        if dy < 10 {
            for (x, p) in line.iter_mut().enumerate() {
                *p = ink(x)
            }
        } else {
            for x in 0..10 {
                line[x] = ink(x);
                line[w - 1 - x] = ink(w - 1 - x)
            }
        }
    }
}

pub struct Border {
    hwnd: HWND,
    game: HWND,
    pearl: bool,
    last: Option<[i32; 4]>,
    dpi: DPI_AWARENESS_CONTEXT,
}
impl Border {
    pub fn new(game: u32, mode: &str) -> Option<Self> {
        if !matches!(mode, "pearl" | "sky") {
            return None;
        }
        // SAFETY: stock STATIC class, no custom pointer or foreign window ownership.
        unsafe {
            let dpi = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("MatchNotes Frame"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            );
            if hwnd.is_null() {
                SetThreadDpiAwarenessContext(dpi);
                return None;
            }
            Some(Self {
                hwnd,
                game: game as usize as HWND,
                pearl: mode == "pearl",
                last: None,
                dpi,
            })
        }
    }
    fn draw(&self, x: i32, y: i32, w: i32, h: i32) -> bool {
        // SAFETY: 32-bit top-down DIB, dimensions bounded in tick(). Restore
        // the original bitmap before destroying the private GDI objects.
        unsafe {
            let mut info = BITMAPINFO::default();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w;
            info.bmiHeader.biHeight = -h;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return false;
            }
            let mut bits = null_mut();
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bmp.is_null() {
                DeleteDC(dc);
                return false;
            }
            let prev = SelectObject(dc, bmp);
            let data = std::slice::from_raw_parts_mut(bits.cast::<u32>(), (w * h) as usize);
            paint(data, w as usize, h as usize, self.pearl);
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let ok = UpdateLayeredWindow(
                self.hwnd,
                null_mut(),
                &POINT { x, y },
                &SIZE { cx: w, cy: h },
                dc,
                &POINT { x: 0, y: 0 },
                0,
                &blend,
                ULW_ALPHA,
            );
            SelectObject(dc, prev);
            DeleteObject(bmp);
            DeleteDC(dc);
            ok != 0
        }
    }
    pub fn tick(&mut self) {
        // SAFETY: all calls run on the creating thread. Keep the frame just
        // above the game in normal Z order, never pin it over unrelated apps.
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, self.hwnd, 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&msg);
            }
            let mut rect = RECT::default();
            if IsWindowVisible(self.game) == 0
                || IsIconic(self.game) != 0
                || DwmGetWindowAttribute(
                    self.game,
                    DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                    (&raw mut rect).cast(),
                    size_of::<RECT>() as u32,
                ) != 0
            {
                ShowWindow(self.hwnd, SW_HIDE);
                self.last = None;
                return;
            }
            let bounds = [
                rect.left + 3,
                rect.top + 3,
                rect.right - rect.left - 6,
                rect.bottom - rect.top - 6,
            ];
            let [x, y, w, h] = bounds;
            if !(100..=10000).contains(&w) || !(100..=6000).contains(&h) {
                ShowWindow(self.hwnd, SW_HIDE);
                self.last = None;
                return;
            }
            let above = GetWindow(self.game, GW_HWNDPREV);
            if self.last == Some(bounds) && above == self.hwnd {
                return;
            }
            if self.last.is_none_or(|a| a[2..] != bounds[2..]) && !self.draw(x, y, w, h) {
                return;
            }
            let flags = SWP_NOSIZE
                | SWP_NOACTIVATE
                | SWP_SHOWWINDOW
                | if above == self.hwnd { SWP_NOZORDER } else { 0 };
            let insert = if !above.is_null()
                && GetWindowLongW(above, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0
            {
                HWND_TOP
            } else {
                above
            };
            SetWindowPos(self.hwnd, insert, x, y, 0, 0, flags);
            self.last = Some(bounds);
        }
    }
}
impl Drop for Border {
    fn drop(&mut self) {
        // SAFETY: destroyed on the creating thread before its DPI context is restored.
        unsafe {
            DestroyWindow(self.hwnd);
            SetThreadDpiAwarenessContext(self.dpi);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transparent_play_area_and_palette() {
        for pearl in [false, true] {
            let mut p = vec![1; 320 * 180];
            paint(&mut p, 320, 180, pearl);
            for y in 10..170 {
                assert!(p[320 * y + 10..320 * y + 310].iter().all(|v| *v == 0))
            }
            assert_eq!(p[0] >> 24, 255);
            if pearl {
                assert_ne!(p[2 * 320 + 10], p[2 * 320 + 310])
            } else {
                assert_eq!(p[322], 0xffd4f8ff)
            }
        }
    }
}
