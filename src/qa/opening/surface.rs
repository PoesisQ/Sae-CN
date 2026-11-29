//! Sample the Win32 client surface. Slint's snapshot renders a fresh buffer
//! and cannot detect a stale piece of a previously presented frame.
use super::{Result, Run, ensure};
use crate::ReaderWindow;
use slint::winit_030::{WinitWindowAccessor, winit};
use slint::{ComponentHandle, PhysicalPosition, PhysicalSize};
use std::{
    ffi::c_void,
    time::{Duration, Instant},
};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[link(name = "user32")]
unsafe extern "system" {
    fn GetDC(window: *mut c_void) -> *mut c_void;
    fn ReleaseDC(window: *mut c_void, dc: *mut c_void) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn GetPixel(dc: *mut c_void, x: i32, y: i32) -> u32;
}

const TEXT: &str = "tests/fixtures/core-utf-8.txt";

pub(super) struct Probe {
    step: u8,
    since: Instant,
    started: Instant,
    inside: PhysicalPosition,
    outside: PhysicalPosition,
    partly_back: PhysicalPosition,
    moving: bool,
    moves: u32,
}

impl Probe {
    pub(super) fn new(moving: bool) -> Self {
        let now = Instant::now();
        Self {
            step: 0,
            since: now,
            started: now,
            inside: PhysicalPosition::default(),
            outside: PhysicalPosition::default(),
            partly_back: PhysicalPosition::default(),
            moving,
            moves: 0,
        }
    }

    pub(super) fn tick(&mut self, ui: &ReaderWindow, run: &mut Run) -> Result<bool> {
        ensure!(
            self.started.elapsed() < Duration::from_secs(12),
            "TXT surface probe stalled at {}",
            self.step
        );
        let wait = if self.step == 3 && self.moving {
            70
        } else {
            140
        };
        if self.since.elapsed() < Duration::from_millis(wait) {
            return Ok(false);
        }
        let window = ui.window();
        match self.step {
            0 => {
                let (origin, monitor) = window
                    .with_winit_window(|native| {
                        native
                            .available_monitors()
                            .max_by_key(|m| i64::from(m.position().x) + i64::from(m.size().width))
                            .map(|m| (m.position(), m.size()))
                    })
                    .flatten()
                    .ok_or_else(|| anyhow::anyhow!("No native monitor for TXT surface probe"))?;
                let scale = window.scale_factor();
                let width = ((1180.0 * scale) as u32).min(monitor.width.saturating_sub(100));
                let height = ((840.0 * scale) as u32).min(monitor.height.saturating_sub(116));
                window.set_size(PhysicalSize::new(width, height));
                self.inside = PhysicalPosition::new(origin.x + 36, origin.y + 36);
                self.outside = PhysicalPosition::new(
                    origin.x + monitor.width as i32 - width as i32 * 3 / 4,
                    self.inside.y,
                );
                self.partly_back = PhysicalPosition::new(
                    origin.x + monitor.width as i32 - width as i32 * 96 / 100,
                    self.inside.y,
                );
                window.set_position(self.inside);
            }
            1 => {
                let cover = sample_columns(ui, &[93, 96, 98])?;
                run.snapshots
                    .push(super::json!({"phase":"cover","edge":cover}));
                ensure!(
                    cover
                        .iter()
                        .any(|&value| value != u32::MAX && value != paper(ui)),
                    "Could not see the presented cover"
                );
                window.set_position(self.outside);
            }
            2 => {
                ensure!(ui.get_home_session(), "TXT test did not start on the cover");
                super::click_picker(ui, Some(TEXT.into()))?;
            }
            3 => {
                if !ui.get_has_document() {
                    return Ok(false);
                }
                if ui.get_home_session() {
                    if self.moving {
                        let frames = ui.get_home_reveal_frames();
                        let sample = sample_columns(ui, &[4])?;
                        run.snapshots.push(
                            super::json!({"phase":"moving","revealed":frames,"visible":sample}),
                        );
                        self.moves += 1;
                        window.set_position(PhysicalPosition::new(
                            self.outside.x - 8 * self.moves as i32,
                            self.outside.y + 2 * self.moves as i32,
                        ));
                        self.since = Instant::now();
                    }
                    return Ok(false);
                }
                ensure!(
                    ui.get_home_reveal_frames() > 0 && ui.invoke_home_resources() == 0,
                    "TXT did not complete its grain reveal"
                );
                if self.moving {
                    let first = run.snapshots.iter().find(|s| s["phase"] == "moving");
                    let visible_changed = first.is_some_and(|first| {
                        run.snapshots.iter().any(|s| {
                            s["phase"] == "moving"
                                && s["revealed"] != first["revealed"]
                                && s["visible"] != first["visible"]
                        })
                    });
                    ensure!(
                        self.moves >= 2 && visible_changed,
                        "Native window moves did not repaint the visible reveal while the timer waited"
                    );
                }
                window.set_position(self.partly_back);
            }
            4 => {
                let reading = sample_columns(ui, &[93])?;
                run.snapshots.push(
                    super::json!({"phase":"partly-returned","edge":reading,"paper":paper(ui)}),
                );
                ensure!(
                    reading.iter().all(|&value| value == paper(ui)),
                    "The first visible strip remained stale while the window was still partly off-screen"
                );
                window.set_position(self.inside);
            }
            _ => {
                let reading = sample_columns(ui, &[93, 96, 98])?;
                let expected = paper(ui);
                run.snapshots.push(super::json!({"phase":"returned","edge":reading,"paper":expected,"reveal_frames":ui.get_home_reveal_frames()}));
                ensure!(
                    reading.iter().all(|&value| value == expected),
                    "Returning from off-screen left {} stale edge samples",
                    reading.iter().filter(|&&value| value != expected).count()
                );
                return Ok(true);
            }
        }
        self.step += 1;
        self.since = Instant::now();
        run.operations += 1;
        Ok(false)
    }
}

fn paper(ui: &ReaderWindow) -> u32 {
    let c = ui.get_canvas_color();
    u32::from(c.red()) | (u32::from(c.green()) << 8) | (u32::from(c.blue()) << 16)
}

fn sample_columns(ui: &ReaderWindow, columns: &[u32]) -> Result<Vec<u32>> {
    let size = ui.window().size();
    let hwnd = ui
        .window()
        .with_winit_window(|native| match native.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as *mut c_void),
            _ => None,
        })
        .flatten()
        .ok_or_else(|| anyhow::anyhow!("No Win32 client to sample"))?;
    // The device context belongs only to this synthetic reader window.
    unsafe {
        let dc = GetDC(hwnd);
        ensure!(!dc.is_null(), "Could not read the Win32 client surface");
        let mut pixels = Vec::with_capacity(5 * columns.len());
        for y in [16, 32, 54, 73, 90] {
            for &x in columns {
                pixels.push(GetPixel(
                    dc,
                    (size.width * x / 100) as i32,
                    (size.height * y / 100) as i32,
                ));
            }
        }
        ReleaseDC(hwnd, dc);
        Ok(pixels)
    }
}
