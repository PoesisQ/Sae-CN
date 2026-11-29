//! Win32 can clip a blit to the visible desktop while Slint's retained buffer
//! already holds newer pixels. Repaint newly exposed client pixels as well as
//! changes to the scene.
use slint::Window;
use slint::private_unstable_api::re_exports::{LogicalPoint, LogicalRect, WindowInner};
use slint::winit_030::{
    WinitWindowAccessor,
    winit::raw_window_handle::{HasWindowHandle, RawWindowHandle},
};
use std::ffi::c_void;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(C)]
struct PixelRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl PixelRect {
    fn clipped_to(self, other: Self) -> Self {
        let rect = Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        };
        if rect.empty() { Self::default() } else { rect }
    }

    fn empty(self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetUpdateRect(window: *mut c_void, rect: *mut PixelRect, erase: i32) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
}

const SM_XVIRTUALSCREEN: i32 = 76;
const SM_YVIRTUALSCREEN: i32 = 77;
const SM_CXVIRTUALSCREEN: i32 = 78;
const SM_CYVIRTUALSCREEN: i32 = 79;

#[derive(Default)]
pub(crate) struct Exposure {
    shown: PixelRect,
}

impl Exposure {
    pub fn moved(&mut self, window: &Window) {
        let Some((origin, size)) = window
            .with_winit_window(|native| {
                native
                    .inner_position()
                    .ok()
                    .map(|origin| (origin, native.inner_size()))
            })
            .flatten()
        else {
            return;
        };
        let desktop = unsafe {
            let left = GetSystemMetrics(SM_XVIRTUALSCREEN) - origin.x;
            let top = GetSystemMetrics(SM_YVIRTUALSCREEN) - origin.y;
            PixelRect {
                left,
                top,
                right: left + GetSystemMetrics(SM_CXVIRTUALSCREEN),
                bottom: top + GetSystemMetrics(SM_CYVIRTUALSCREEN),
            }
        };
        let drawn = PixelRect {
            right: size.width as i32,
            bottom: size.height as i32,
            ..PixelRect::default()
        }
        .clipped_to(desktop);
        let retained = drawn.clipped_to(std::mem::replace(&mut self.shown, drawn));
        if drawn == retained {
            return;
        }
        if retained.empty() {
            invalidate(window, drawn);
        } else {
            for area in [
                PixelRect {
                    bottom: retained.top,
                    ..drawn
                },
                PixelRect {
                    top: retained.bottom,
                    ..drawn
                },
                PixelRect {
                    top: retained.top,
                    bottom: retained.bottom,
                    right: retained.left,
                    ..drawn
                },
                PixelRect {
                    top: retained.top,
                    bottom: retained.bottom,
                    left: retained.right,
                    ..drawn
                },
            ] {
                invalidate(window, area);
            }
        }
        window.request_redraw();
    }
}

// Honor WM_PAINT's actual update rectangle, including exposure between screens
// or after an overlapping window moves. Internal redraw requests have no RECT.
pub(crate) fn native_damage(window: &Window) {
    let Some(hwnd) = window
        .with_winit_window(|native| match native.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as *mut c_void),
            _ => None,
        })
        .flatten()
    else {
        return;
    };
    let mut area = PixelRect::default();
    if unsafe { GetUpdateRect(hwnd, &mut area, 0) } != 0 {
        invalidate(window, area);
    }
}

pub(crate) fn redraw_canvas(window: &Window) {
    let size = window.size();
    invalidate(
        window,
        PixelRect {
            right: size.width as i32,
            bottom: size.height as i32,
            ..PixelRect::default()
        },
    );
    window.request_redraw();
}

fn invalidate(window: &Window, area: PixelRect) {
    if area.empty() {
        return;
    }
    let scale = window.scale_factor();
    let rect = LogicalRect::new(
        LogicalPoint::new(area.left as f32 / scale, area.top as f32 / scale),
        (
            ((area.right - area.left) as f32 / scale),
            ((area.bottom - area.top) as f32 / scale),
        )
            .into(),
    );
    WindowInner::from_pub(window)
        .window_adapter()
        .renderer()
        .mark_dirty_region(rect.into());
}
