//! Значок в трее: меню управления и подсказка с текущим треком. События приходят обработчиком, без опроса.

use super::state::subscribe;
use super::{mini, playback};
use sound::bus::PlaybackEvent;
use std::cell::RefCell;
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

thread_local! {
    static TRAY: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
}

pub fn create() {
    let menu = Menu::new();
    for (id, label) in [
        ("play", "Play / pause"),
        ("next", "Next track"),
        ("mini", "Mini player"),
        ("show", "Show window"),
    ] {
        let _ = menu.append(&MenuItem::with_id(id, label, true, None));
    }
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&MenuItem::with_id("quit", "Quit", true, None));

    MenuEvent::set_event_handler(Some(std::sync::Arc::new(|e: MenuEvent| {
        let id: MenuId = e.id;
        let _ = slint::invoke_from_event_loop(move || match id.as_ref() {
            "play" => playback::play_pause(),
            "next" => playback::next(),
            "mini" => mini::show_mini(),
            "show" => mini::show_main(),
            "quit" => super::quit(),
            _ => {}
        });
    })));
    TrayIconEvent::set_event_handler(Some(|e: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = e
        {
            let _ = slint::invoke_from_event_loop(mini::restore);
        }
    }));

    let Ok(icon) = Icon::from_rgba(sound::icon::rgba(32), 32, 32) else {
        return;
    };
    let Ok(tray) = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("Sound")
        .with_icon(icon)
        .build()
    else {
        return;
    };
    TRAY.with(|t| *t.borrow_mut() = Some(tray));
    subscribe(|e| {
        if let PlaybackEvent::Started(t) = e {
            TRAY.with(|tray| {
                if let Some(tray) = tray.borrow().as_ref() {
                    // подсказка трея ограничена ~127 символами
                    let tip: String = format!("{} — {}", t.title, t.user.username).chars().take(120).collect();
                    let _ = tray.set_tooltip(Some(tip));
                }
            });
        }
    });
}
