use super::LoginWindow;
use slint::ComponentHandle;
use std::cell::RefCell;
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::{NewWindowResponse, Rect, WebContext, WebView, WebViewBuilder};

struct Login {
    window: LoginWindow,
    webview: Option<WebView>,
    timer: slint::Timer,
}

thread_local! {
    static LOGIN: RefCell<Option<Login>> = const { RefCell::new(None) };
}

pub fn open() {
    if LOGIN.with(|l| l.borrow().as_ref().map(|l| l.window.show()).is_some()) {
        return;
    }
    let Ok(window) = LoginWindow::new() else { return };
    window.window().on_close_requested(|| {
        slint::Timer::single_shot(std::time::Duration::ZERO, close);
        slint::CloseRequestResponse::HideWindow
    });
    if window.show().is_err() {
        return;
    }
    LOGIN.with(|l| {
        *l.borrow_mut() = Some(Login {
            window,
            webview: None,
            timer: slint::Timer::default(),
        })
    });
    slint::Timer::single_shot(std::time::Duration::from_millis(50), attach);
}

fn attach() {
    LOGIN.with(|l| {
        let mut l = l.borrow_mut();
        let Some(login) = l.as_mut() else { return };
        let size = login.window.window().size();
        let mut context = WebContext::new(Some(sound::config::config_dir().join("webview")));
        let webview = WebViewBuilder::new_with_web_context(&mut context)
            .with_url("https://soundcloud.com/signin")
            .with_new_window_req_handler(|_, _| NewWindowResponse::Allow)
            .with_bounds(Rect {
                position: PhysicalPosition::new(0, 0).into(),
                size: PhysicalSize::new(size.width, size.height).into(),
            })
            .build_as_child(&login.window.window().window_handle());
        let Ok(webview) = webview else { return };
        login.webview = Some(webview);
        login
            .timer
            .start(slint::TimerMode::Repeated, std::time::Duration::from_secs(1), check);
    });
}

fn check() {
    let tokens = LOGIN.with(|l| {
        let l = l.borrow();
        let cookies = l.as_ref()?.webview.as_ref()?.cookies_for_url("https://soundcloud.com").ok()?;
        let get = |name: &str| cookies.iter().find(|c| c.name() == name).map(|c| c.value().to_string());
        let access = get("oauth_token").filter(|t| sound::auth::is_fresh(t, sound::auth::now_secs()))?;
        Some((access, get("oauth_refresh_token")))
    });
    if let Some((access, refresh)) = tokens {
        close();
        super::sign_in(access, refresh);
    }
}

fn close() {
    let taken = LOGIN.with(|l| l.try_borrow_mut().map(|mut l| l.take()));
    let Ok(taken) = taken else {
        slint::Timer::single_shot(std::time::Duration::from_millis(100), close);
        return;
    };
    if let Some(login) = taken {
        login.timer.stop();
        drop(login.webview);
        let _ = login.window.hide();
    }
}
