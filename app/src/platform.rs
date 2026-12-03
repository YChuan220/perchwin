//! The bits that need Windows itself: a panel that floats above everything and never takes the keyboard (except while
//! you type an answer you clicked into), and opening a folder in VS Code without a console window flashing up.

use tauri::WebviewWindow;

#[cfg(windows)]
mod imp {
    use tauri::WebviewWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    };

    fn hwnd(w: &WebviewWindow) -> Option<windows_sys::Win32::Foundation::HWND> {
        // Whatever version of the `windows` crate Tauri uses, its HWND wraps the raw handle.
        w.hwnd().ok().map(|h| h.0 as _)
    }

    /// No taskbar button, no Alt+Tab entry, never activated by a click: like Perch's non-activating NSPanel.
    pub fn make_panel(w: &WebviewWindow) {
        let Some(h) = hwnd(w) else { return };
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex | (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST) as isize);
        }
    }

    /// Shows the panel on top without taking focus from what you are doing.
    pub fn show_quietly(w: &WebviewWindow) {
        let Some(h) = hwnd(w) else {
            let _ = w.show();
            return;
        };
        unsafe {
            ShowWindow(h, SW_SHOWNOACTIVATE);
            SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }

    /// Hides the panel. Straight through Win32, like `show_quietly`: Tauri never saw the panel shown, so its own `hide`
    /// thinks there is nothing to do and the empty, transparent window stays on screen, catching clicks.
    pub fn hide(w: &WebviewWindow) {
        let Some(h) = hwnd(w) else {
            let _ = w.hide();
            return;
        };
        unsafe {
            ShowWindow(h, SW_HIDE);
        }
    }

    /// Lets the panel take the keyboard, for the text box you just clicked: it may be activated for now, and comes to
    /// the front. Returns the window that had the keyboard (to give it back), and whether the panel got it.
    ///
    /// Windows only lets a program take the foreground when it received the last input; your click on the card counts,
    /// which is why this happens only right after one.
    pub fn take_keyboard(w: &WebviewWindow) -> (isize, bool) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow};
        let Some(h) = hwnd(w) else { return (0, w.set_focus().is_ok()) };
        unsafe {
            let prev = GetForegroundWindow();
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex & !(WS_EX_NOACTIVATE as isize));
            // Tauri's own focus also moves it into the page; plain Win32 is the fallback.
            let _ = w.set_focus();
            if GetForegroundWindow() != h {
                SetForegroundWindow(h);
            }
            let prev = if prev == h { std::ptr::null_mut() } else { prev };
            (prev as isize, GetForegroundWindow() == h)
        }
    }

    /// Back to a panel that never takes the keyboard, and the keyboard back to the window that had it (if it is still
    /// there).
    pub fn give_back_keyboard(w: &WebviewWindow, prev: isize) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsWindow, SetForegroundWindow};
        let Some(h) = hwnd(w) else { return };
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE as isize);
            let prev = prev as windows_sys::Win32::Foundation::HWND;
            // Only when the panel still has it: if you clicked elsewhere meanwhile, that window keeps it.
            if !prev.is_null() && IsWindow(prev) != 0 && GetForegroundWindow() == h {
                SetForegroundWindow(prev);
            }
        }
    }

    /// How long since your last key press or mouse move, in milliseconds. Needs no permission.
    pub fn idle_ms() -> u64 {
        use windows_sys::Win32::System::SystemInformation::GetTickCount;
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
        let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        unsafe {
            if GetLastInputInfo(&mut info) == 0 {
                return 0;
            }
            // Both are 32-bit tick counts that wrap every 49 days; the difference survives the wrap.
            GetTickCount().wrapping_sub(info.dwTime) as u64
        }
    }

    /// A presentation, a full-screen game or video, or Focus assist's "busy": not the moment to speak up.
    pub fn quiet() -> bool {
        use windows_sys::Win32::UI::Shell::{
            SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
        };
        let mut state = 0;
        unsafe {
            if SHQueryUserNotificationState(&mut state) != 0 {
                return false;
            }
        }
        matches!(state, QUNS_BUSY | QUNS_PRESENTATION_MODE | QUNS_RUNNING_D3D_FULL_SCREEN)
    }

    pub fn open_in_vscode(folder: &str) -> bool {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // `code` is a .cmd script, so it goes through cmd. Opening a folder VS Code already shows brings that window forward.
        std::process::Command::new("cmd").args(["/C", "code", folder]).creation_flags(CREATE_NO_WINDOW).spawn().is_ok()
    }
}

#[cfg(not(windows))]
mod imp {
    use tauri::WebviewWindow;
    pub fn make_panel(_: &WebviewWindow) {}
    pub fn show_quietly(w: &WebviewWindow) {
        let _ = w.show();
    }
    pub fn hide(w: &WebviewWindow) {
        let _ = w.hide();
    }
    pub fn take_keyboard(w: &WebviewWindow) -> (isize, bool) {
        (0, w.set_focus().is_ok())
    }
    pub fn give_back_keyboard(_: &WebviewWindow, _: isize) {}
    pub fn open_in_vscode(folder: &str) -> bool {
        std::process::Command::new("code").arg(folder).spawn().is_ok()
    }
    pub fn idle_ms() -> u64 {
        0
    }
    pub fn quiet() -> bool {
        false
    }
}

pub fn make_panel(w: &WebviewWindow) {
    imp::make_panel(w)
}
pub fn show_quietly(w: &WebviewWindow) {
    imp::show_quietly(w)
}
pub fn hide(w: &WebviewWindow) {
    imp::hide(w)
}
pub fn take_keyboard(w: &WebviewWindow) -> (isize, bool) {
    imp::take_keyboard(w)
}
pub fn give_back_keyboard(w: &WebviewWindow, prev: isize) {
    imp::give_back_keyboard(w, prev)
}
pub fn open_in_vscode(folder: &str) -> bool {
    imp::open_in_vscode(folder)
}
pub fn idle_ms() -> u64 {
    imp::idle_ms()
}
pub fn quiet() -> bool {
    imp::quiet()
}
