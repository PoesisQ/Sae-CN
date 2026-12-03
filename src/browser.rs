use slint::{
    Window,
    winit_030::{
        WinitWindowAccessor,
        winit::raw_window_handle::{HasWindowHandle, RawWindowHandle},
    },
};
use std::{ffi::c_void, ptr};

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        parent: *mut c_void,
        operation: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show: i32,
    ) -> isize;
}

/// Returns false only when Windows fails to open the confirmed web URL.
pub(crate) fn confirm_and_open(window: &Window, uri: &str) -> bool {
    let dialog = rfd::MessageDialog::new()
        .set_title("在系统浏览器打开外部链接？")
        .set_description(uri)
        .set_buttons(rfd::MessageButtons::YesNo);
    let (dialog, parent) = window
        .with_winit_window(|native| {
            let parent = native
                .window_handle()
                .ok()
                .and_then(|handle| match handle.as_raw() {
                    RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as *mut c_void),
                    _ => None,
                });
            (dialog.clone().set_parent(native), parent)
        })
        .unwrap_or((dialog, None));
    if dialog.show() != rfd::MessageDialogResult::Yes {
        return true;
    }
    let url: Vec<u16> = uri.encode_utf16().chain(std::iter::once(0)).collect();
    let open = [b'o' as u16, b'p' as u16, b'e' as u16, b'n' as u16, 0];
    // The input is a validated web URL. Let Windows resolve its browser association.
    let result = unsafe {
        ShellExecuteW(
            parent.unwrap_or(ptr::null_mut()),
            open.as_ptr(),
            url.as_ptr(),
            ptr::null(),
            ptr::null(),
            1,
        )
    };
    result > 32
}
