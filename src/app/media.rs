use super::AppWindow;
use super::state::subscribe;
use slint::ComponentHandle;
use sound::bus::PlaybackEvent;
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, PlatformConfig};

pub fn hwnd(window: &slint::Window) -> Option<*mut std::ffi::c_void> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match window.window_handle().window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get() as *mut std::ffi::c_void),
        _ => None,
    }
}

pub fn attach(ui: &AppWindow) {
    let Some(hwnd) = hwnd(ui.window()) else { return };
    let Ok(mut controls) = MediaControls::new(PlatformConfig {
        display_name: "Sound",
        dbus_name: "sound",
        hwnd: Some(hwnd),
    }) else {
        return;
    };
    let weak = ui.as_weak();
    let attached = controls.attach(move |e: MediaControlEvent| {
        let _ = weak.upgrade_in_event_loop(move |ui| match e {
            MediaControlEvent::Play | MediaControlEvent::Pause | MediaControlEvent::Toggle => ui.invoke_play_pause(),
            MediaControlEvent::Stop => super::playback::stop_to_start(),
            MediaControlEvent::Next => ui.invoke_next(),
            MediaControlEvent::Previous => ui.invoke_prev(),
            _ => {}
        });
    });
    if attached.is_err() {
        return;
    }
    subscribe(move |e| {
        let _ = match e {
            PlaybackEvent::Started(t) => {
                let cover = t.cover_url().map(|u| sound::covers::art_url_50(u).replace("-t50x50", "-t500x500"));
                let _ = controls.set_metadata(MediaMetadata {
                    title: Some(&t.title),
                    artist: Some(&t.user.username),
                    duration: Some(std::time::Duration::from_millis(t.duration)),
                    cover_url: cover.as_deref(),
                    ..Default::default()
                });
                controls.set_playback(MediaPlayback::Playing { progress: None })
            }
            PlaybackEvent::Resumed => controls.set_playback(MediaPlayback::Playing { progress: None }),
            PlaybackEvent::Paused => controls.set_playback(MediaPlayback::Paused { progress: None }),
            PlaybackEvent::Stopped => controls.set_playback(MediaPlayback::Stopped),
            PlaybackEvent::Progress(_) | PlaybackEvent::Finished { .. } => Ok(()),
        };
    });
}

#[cfg(windows)]
pub fn register_identity() {
    use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(windows::core::w!("card0re.Sound")) };
    let _ = create_start_menu_shortcut("card0re.Sound");
}

#[cfg(not(windows))]
pub fn register_identity() {}

#[cfg(windows)]
fn create_start_menu_shortcut(aumid: &str) -> windows::core::Result<()> {
    use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile, STGM_READWRITE,
    };
    use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
    use windows::Win32::UI::Shell::{IShellLinkW, SLGP_RAWPATH, ShellLink};
    use windows::core::{HSTRING, Interface};

    let Some(appdata) = std::env::var_os("APPDATA") else {
        return Ok(());
    };
    let path = std::path::Path::new(&appdata).join(r"Microsoft\Windows\Start Menu\Programs\Sound.lnk");
    let path = HSTRING::from(path.as_os_str());
    let exe = HSTRING::from(std::env::current_exe()?.as_os_str());
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = link.cast()?;
        let store: IPropertyStore = link.cast()?;
        if file.Load(&path, STGM_READWRITE).is_ok() {
            let mut target = [0u16; 1024];
            link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
            let len = target.iter().position(|&c| c == 0).unwrap_or(target.len());
            if target[..len] == exe[..] && store.GetValue(&PKEY_AppUserModel_ID)?.to_string() == aumid {
                return Ok(());
            }
        }
        link.SetPath(&exe)?;
        store.SetValue(&PKEY_AppUserModel_ID, &PROPVARIANT::from(aumid))?;
        store.Commit()?;
        file.Save(&path, true)
    }
}
