use super::{AppWindow, mini};

#[cfg(windows)]
pub fn claim() -> Option<isize> {
    use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows::Win32::System::Threading::{CreateEventW, SetEvent};
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    let profile = sound::config::config_dir().display().to_string().to_lowercase();
    let name = format!("Local\\card0re.Sound.{}", profile.replace(['\\', '/', ':'], "_"));
    unsafe {
        let Ok(event) = CreateEventW(None, false, false, &windows::core::HSTRING::from(name)) else {
            return Some(0);
        };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let _ = SetEvent(event);
            return None;
        }
        Some(event.0 as isize)
    }
}

#[cfg(windows)]
pub fn listen(event: isize, ui: slint::Weak<AppWindow>) {
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
    std::thread::spawn(move || {
        while unsafe { WaitForSingleObject(HANDLE(event as _), INFINITE) } == WAIT_OBJECT_0 {
            if ui.upgrade_in_event_loop(|_| mini::restore()).is_err() {
                return;
            }
        }
    });
}

#[cfg(not(windows))]
pub fn claim() -> Option<isize> {
    Some(0)
}

#[cfg(not(windows))]
pub fn listen(_: isize, _: slint::Weak<AppWindow>) {}
