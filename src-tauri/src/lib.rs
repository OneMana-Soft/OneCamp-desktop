//! OneCamp for the desktop: the workspace's own web app in a native window.
//!
//! The app holds no copy of OneCamp. It loads the address of the workspace the
//! person uses, so it is always the version their server runs, and adds what a
//! browser tab cannot: its own window and dock icon, a tray icon that keeps it
//! running for notifications, native notifications, and updates of the shell.
//!
//! Security model:
//! - The setup page (bundled) may call `open_workspace`; nothing remote may.
//! - The workspace's origin may call the notification plugin, granted at run
//!   time once its address is known, and nothing else.
//! - On Linux, the workspace's origin may use the camera, the microphone and
//!   screen capture. No other page may, and no page gets any other permission
//!   (calls.rs). macOS and Windows ask the person themselves.
//! - Any window a page tries to open goes to the system browser, so links in
//!   messages never turn into app windows with app privileges.
//! - An onecamp:// link only ever names a page under /app/ of the saved
//!   workspace (links.rs); it never leads the window anywhere else.

use std::sync::Mutex;

#[cfg(target_os = "linux")]
mod calls;
mod dictation;
mod links;
mod notices;

use tauri::{
    ipc::CapabilityBuilder,
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    webview::{NewWindowResponse, PageLoadEvent},
    AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_autostart::{ManagerExt as _, MacosLauncher};
use tauri_plugin_deep_link::DeepLinkExt;
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_store::StoreExt;
use tauri_plugin_updater::UpdaterExt;
use tauri_plugin_window_state::StateFlags;

const STORE: &str = "settings.json";
const WORKSPACE_KEY: &str = "workspace_url";
const OPEN_AT_LOGIN_KEY: &str = "open_at_login";
const MAIN: &str = "main";
/// What the app is started with at login: it then stays in the tray.
const AUTOSTART_ARG: &str = "--autostart";
/// The event the workspace's pages follow to open a route (the web app's
/// lib/desktopApp DESKTOP_OPEN_ROUTE_EVENT; components/fcm/FCMHandler).
const OPEN_ROUTE_EVENT: &str = "onecamp:desktop-open-route";

/// Set while the app is quitting, so closing the window then really quits
/// instead of hiding to the tray.
struct Quitting(Mutex<bool>);

/// The workspace page in the window, as far as links are concerned.
#[derive(Default)]
struct Page {
    /// The page has said it follows routes (`desktop_ready`) since it began
    /// loading, so a route can go to it without loading it again.
    ready: bool,
    /// A link that came before any workspace was chosen, opened once one is.
    pending: Option<String>,
}

/// What the tray icon's tooltip says.
#[derive(Default)]
struct TrayStatus {
    listening: bool,
    unread: u32,
}

/// Turns what a person typed into the workspace's origin, or says what is wrong.
/// https only, except a local address for development.
pub fn normalize_workspace(input: &str) -> Result<Url, String> {
    let s = input.trim();
    if s.is_empty() {
        return Err("Enter your workspace address.".into());
    }
    let with_scheme = if s.contains("://") { s.to_string() } else { format!("https://{s}") };
    let url = Url::parse(&with_scheme).map_err(|_| "That is not a web address.".to_string())?;
    let host = url.host_str().unwrap_or("").to_string();
    if host.is_empty() {
        return Err("That is not a web address.".into());
    }
    let local = host == "localhost" || host == "127.0.0.1";
    match url.scheme() {
        "https" => {}
        "http" if local => {}
        _ => return Err("Use the https:// address of your workspace.".into()),
    }
    let mut origin = url.clone();
    origin.set_path("/");
    origin.set_query(None);
    origin.set_fragment(None);
    let _ = origin.set_username("");
    let _ = origin.set_password(None);
    Ok(origin)
}

fn saved_workspace(app: &AppHandle) -> Option<Url> {
    let store = app.store(STORE).ok()?;
    let v = store.get(WORKSPACE_KEY)?;
    normalize_workspace(v.as_str()?).ok()
}

/// Lets the workspace's own pages use native notifications and on-device
/// dictation. Nothing else, and no other site.
fn grant_workspace(app: &AppHandle, origin: &Url) {
    let pattern = format!("{}*", origin.as_str());
    let cap = CapabilityBuilder::new("workspace")
        .remote(pattern)
        .local(false)
        .window(MAIN)
        .permission("notification:default")
        .permission("allow-set-badge")
        .permission("allow-desktop-ready")
        .permission("allow-desktop-notify")
        .permission("allow-dictation-status")
        .permission("allow-dictation-install")
        .permission("allow-dictation-start")
        .permission("allow-dictation-stop")
        .permission("allow-dictation-cancel");
    if let Err(e) = app.add_capability(cap) {
        eprintln!("could not grant notifications to the workspace: {e}");
    }
}

/// Called by the bundled setup page with what the person typed.
#[tauri::command]
fn open_workspace(app: AppHandle, url: String) -> Result<(), String> {
    let origin = normalize_workspace(&url)?;
    let store = app.store(STORE).map_err(|e| e.to_string())?;
    store.set(WORKSPACE_KEY, serde_json::json!(origin.as_str()));
    store.save().map_err(|e| e.to_string())?;
    grant_workspace(&app, &origin);
    let window = app.get_webview_window(MAIN).ok_or("The window is gone. Restart OneCamp.")?;
    // A link that came before the workspace was chosen opens now.
    let pending = app.state::<Mutex<Page>>().lock().unwrap().pending.take();
    let start = pending.and_then(|route| origin.join(&route).ok()).filter(|u| u.origin() == origin.origin());
    window.navigate(start.unwrap_or(origin)).map_err(|e| e.to_string())
}

/// The workspace's page says it follows routes from now until it next loads.
#[tauri::command]
fn desktop_ready(app: AppHandle) {
    app.state::<Mutex<Page>>().lock().unwrap().ready = true;
}

/// The workspace's unread count, for the dock or taskbar and the tray.
/// macOS shows it on the dock icon and Linux where the dock reads the Unity
/// launcher count; Windows has no count, so its taskbar button gets a dot.
#[tauri::command]
fn set_badge(app: AppHandle, count: u32) {
    let count = count.min(99_999);
    if let Some(w) = app.get_webview_window(MAIN) {
        #[cfg(not(windows))]
        let _ = w.set_badge_count((count > 0).then_some(i64::from(count)));
        #[cfg(windows)]
        let _ = w.set_overlay_icon((count > 0).then(unread_dot));
    }
    tray_status(&app, |s| s.unread = count);
}

/// The dot on the Windows taskbar button while something is unread.
#[cfg_attr(not(windows), allow(dead_code))]
fn unread_dot() -> tauri::image::Image<'static> {
    const SIZE: u32 = 16;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (dx, dy) = (x as f32 - 7.5, y as f32 - 7.5);
            let inside = dx * dx + dy * dy <= 7.0 * 7.0;
            rgba.extend_from_slice(if inside { &[0xE1, 0x1D, 0x48, 0xFF] } else { &[0, 0, 0, 0] });
        }
    }
    tauri::image::Image::new_owned(rgba, SIZE, SIZE)
}

/// Changes what the tray knows and says it on the icon's tooltip: listening
/// (dictation.rs) first, then the unread count.
pub(crate) fn tray_status(app: &AppHandle, change: impl FnOnce(&mut TrayStatus)) {
    let tip = {
        let mut s = app.state::<Mutex<TrayStatus>>().inner().lock().unwrap();
        change(&mut s);
        if s.listening {
            "OneCamp is listening…".to_string()
        } else if s.unread > 0 {
            format!("OneCamp · {} unread", s.unread)
        } else {
            "OneCamp".to_string()
        }
    };
    if let Some(tray) = app.tray_by_id("main") {
        let _ = tray.set_tooltip(Some(tip));
    }
}

/// Follows an onecamp:// link: its page opens, anything else is refused.
fn follow_link(app: &AppHandle, link: &str) {
    match links::route_of(link) {
        Some(route) => open_route(app, &route),
        None => {
            let shown: String = link.chars().take(200).collect();
            eprintln!("refused a link that is not onecamp://open/app/…: {shown:?}");
        }
    }
}

/// Opens `route` (a path under /app/ with its query, links::route_of) in the
/// window, on the saved workspace and nowhere else, and brings it forward.
/// A page that follows routes gets it at once, as a click in the app would;
/// otherwise the window loads it.
pub(crate) fn open_route(app: &AppHandle, route: &str) {
    let Some(w) = app.get_webview_window(MAIN) else { return };
    let Some(home) = saved_workspace(app) else {
        app.state::<Mutex<Page>>().lock().unwrap().pending = Some(route.to_string());
        bring_forward(&w);
        return;
    };
    let Some(target) = home.join(route).ok().filter(|u| u.origin() == home.origin()) else { return };
    let on_home = w.url().is_ok_and(|u| u.origin() == home.origin());
    let ready = {
        let state = app.state::<Mutex<Page>>();
        let mut page = state.lock().unwrap();
        if !(page.ready && on_home) {
            page.ready = false;
        }
        page.ready
    };
    if ready {
        let detail = serde_json::to_string(route).unwrap_or_default();
        let event = serde_json::to_string(OPEN_ROUTE_EVENT).unwrap_or_default();
        let _ = w.eval(format!("window.dispatchEvent(new CustomEvent({event},{{detail:{detail}}}))"));
    } else {
        let _ = w.navigate(target);
    }
    bring_forward(&w);
}

fn bring_forward(w: &WebviewWindow) {
    let _ = w.unminimize();
    let _ = w.show();
    let _ = w.set_focus();
}

fn open_at_login(app: &AppHandle) -> bool {
    app.store(STORE).ok().and_then(|s| s.get(OPEN_AT_LOGIN_KEY)).and_then(|v| v.as_bool()).unwrap_or(false)
}

/// Turns "Open at login" on or off with the system, and keeps the choice.
fn set_open_at_login(app: &AppHandle, on: bool) -> Result<(), String> {
    let launcher = app.autolaunch();
    if on { launcher.enable() } else { launcher.disable() }.map_err(|e| e.to_string())?;
    let store = app.store(STORE).map_err(|e| e.to_string())?;
    store.set(OPEN_AT_LOGIN_KEY, serde_json::json!(on));
    store.save().map_err(|e| e.to_string())
}

/// Forgets the workspace and starts again at the setup page.
fn change_workspace(app: &AppHandle) {
    if let Ok(store) = app.store(STORE) {
        store.delete(WORKSPACE_KEY);
        let _ = store.save();
    }
    app.restart();
}

/// Brings the window forward. If a link without a new-tab target led the
/// window away from the workspace, it also goes back, because the app has no
/// back button of its own.
pub(crate) fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        if let (Some(home), Ok(current)) = (saved_workspace(app), w.url()) {
            let away = matches!(current.scheme(), "http" | "https") && current.origin() != home.origin();
            if away {
                app.state::<Mutex<Page>>().lock().unwrap().ready = false;
                let _ = w.navigate(home);
            }
        }
        bring_forward(&w);
    }
}

/// Checks for a newer desktop app. `interactive` is a person asking from the
/// tray, who hears the answer either way; the check at start-up only speaks up
/// when there is something to install.
fn check_for_updates(app: AppHandle, interactive: bool) {
    tauri::async_runtime::spawn(async move {
        let notify = |title: &str, body: String| {
            let _ = app.notification().builder().title(title).body(body).show();
        };
        let updater = match app.updater() {
            Ok(u) => u,
            Err(e) => {
                if interactive {
                    notify("Couldn't check for updates", e.to_string());
                }
                return;
            }
        };
        match updater.check().await {
            Ok(Some(update)) => {
                if !interactive {
                    notify(
                        "An update is ready",
                        format!("OneCamp {} is available. Choose \"Check for updates\" in the tray icon's menu to install it.", update.version),
                    );
                    return;
                }
                notify("Updating OneCamp", format!("Installing {}. OneCamp restarts when it is done.", update.version));
                match update.download_and_install(|_, _| {}, || {}).await {
                    Ok(()) => app.restart(),
                    Err(e) => notify("The update did not install", e.to_string()),
                }
            }
            Ok(None) => {
                if interactive {
                    notify("OneCamp is up to date", format!("You have the newest version, {}.", app.package_info().version));
                }
            }
            Err(e) => {
                if interactive {
                    notify("Couldn't check for updates", e.to_string());
                }
            }
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        // First, so a second launch focuses the running app instead of
        // starting another one. A link it was started with has already gone
        // to the deep-link plugin (the "deep-link" feature), which opens its
        // page; a start at login leaves the window where it is.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            let quiet = argv.iter().skip(1).any(|a| a == AUTOSTART_ARG || a.to_ascii_lowercase().starts_with("onecamp:"));
            if !quiet {
                show_main(app);
            }
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec![AUTOSTART_ARG])))
        // Whether the window shows is the app's to say (hidden after a start
        // at login), so the plugin keeps its size and place only.
        .plugin(tauri_plugin_window_state::Builder::default().with_state_flags(StateFlags::all().difference(StateFlags::VISIBLE)).build())
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(Quitting(Mutex::new(false)))
        .manage(Mutex::new(Page::default()))
        .manage(Mutex::new(TrayStatus::default()))
        .manage(dictation::Dictation::default())
        .invoke_handler(tauri::generate_handler![
            open_workspace,
            desktop_ready,
            set_badge,
            notices::desktop_notify,
            dictation::dictation_status,
            dictation::dictation_install,
            dictation::dictation_start,
            dictation::dictation_stop,
            dictation::dictation_cancel,
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            let saved = saved_workspace(&handle);
            if let Some(origin) = &saved {
                grant_workspace(&handle, origin);
            }

            // Links: a link the app was started with opens its page as the
            // window's first; later ones open in the running window. Linux
            // packages and installers register the scheme; an AppImage (and a
            // development build) registers it itself.
            #[cfg(target_os = "linux")]
            if handle.env().appimage.is_some() || cfg!(debug_assertions) {
                if let Err(e) = app.deep_link().register_all() {
                    eprintln!("could not register onecamp:// links: {e}");
                }
            }
            let first_link = app.deep_link().get_current().ok().flatten().and_then(|urls| urls.into_iter().next());
            let first_route = first_link.as_ref().and_then(|u| links::route_of(u.as_str()));
            if let (Some(link), None) = (&first_link, &first_route) {
                follow_link(&handle, link.as_str()); // logs the refusal
            }
            let links_to = handle.clone();
            app.deep_link().on_open_url(move |event| {
                for url in event.urls() {
                    follow_link(&links_to, url.as_str());
                }
            });

            let start = match (&saved, first_route) {
                (Some(origin), Some(route)) => WebviewUrl::External(
                    origin.join(&route).ok().filter(|u| u.origin() == origin.origin()).unwrap_or_else(|| origin.clone()),
                ),
                (Some(origin), None) => WebviewUrl::External(origin.clone()),
                (None, route) => {
                    handle.state::<Mutex<Page>>().lock().unwrap().pending = route;
                    WebviewUrl::App("index.html".into())
                }
            };
            // Started at login: in the tray, not on top of the person's screen.
            let at_login = std::env::args().skip(1).any(|a| a == AUTOSTART_ARG);
            if open_at_login(&handle) {
                // Again at each start, so the entry follows the app if it moved.
                if let Err(e) = handle.autolaunch().enable() {
                    eprintln!("could not keep Open at login: {e}");
                }
            }

            let opener = handle.clone();
            let builder = WebviewWindowBuilder::new(app, MAIN, start)
                .title("OneCamp")
                .visible(!at_login)
                .inner_size(1280.0, 820.0)
                .min_inner_size(880.0, 560.0)
                // Links that open a new window (a link in a message, a file
                // preview) go to the system browser.
                .on_new_window(move |url, _features| {
                    if matches!(url.scheme(), "http" | "https" | "mailto") {
                        let _ = opener.opener().open_url(url.as_str(), None::<&str>);
                    }
                    NewWindowResponse::Deny
                })
                // Top-level navigation stays in the app: signing in goes
                // through Google, an SSO provider or GitHub and comes back.
                // Only web addresses and the bundled page are loaded.
                .on_navigation(|url| matches!(url.scheme(), "http" | "https" | "tauri" | "asset" | "about"))
                // A page that is loading no longer follows routes until it
                // says so again (desktop_ready).
                .on_page_load(|window, payload| {
                    if payload.event() == PageLoadEvent::Started {
                        window.state::<Mutex<Page>>().lock().unwrap().ready = false;
                    }
                });

            // Calls on Linux: WebKitGTK refuses the camera and the microphone
            // unless the app answers, and the answer is yes only for the saved
            // workspace's own pages (calls.rs).
            #[cfg(target_os = "linux")]
            let shown = calls::ShownPage::default();
            #[cfg(target_os = "linux")]
            let builder = {
                let (handle, shown) = (handle.clone(), shown.clone());
                builder.on_permission_request(move |_, kind| {
                    calls::decide(saved_workspace(&handle).as_ref(), shown.get().as_ref(), kind)
                })
            };
            #[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
            let window = builder.build()?;
            #[cfg(target_os = "linux")]
            if let Err(e) = calls::enable(&window, shown) {
                eprintln!("could not switch on calls in the window: {e}");
            }

            let open = MenuItem::with_id(app, "open", "Open OneCamp", true, None::<&str>)?;
            let login = CheckMenuItem::with_id(app, "login", "Open at login", true, open_at_login(&handle), None::<&str>)?;
            let change = MenuItem::with_id(app, "change", "Change workspace…", true, None::<&str>)?;
            let update = MenuItem::with_id(app, "update", "Check for updates", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit OneCamp", true, None::<&str>)?;
            let menu = Menu::with_items(
                app,
                &[&open, &PredefinedMenuItem::separator(app)?, &login, &change, &update, &PredefinedMenuItem::separator(app)?, &quit],
            )?;
            TrayIconBuilder::with_id("main")
                .icon(app.default_window_icon().cloned().expect("bundled icon"))
                .tooltip("OneCamp")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, event| match event.id.as_ref() {
                    "open" => show_main(app),
                    "login" => {
                        if let Err(e) = set_open_at_login(app, !open_at_login(app)) {
                            eprintln!("could not change Open at login: {e}");
                        }
                        let _ = login.set_checked(open_at_login(app));
                    }
                    "change" => change_workspace(app),
                    "update" => check_for_updates(app.clone(), true),
                    "quit" => {
                        *app.state::<Quitting>().0.lock().unwrap() = true;
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                        show_main(tray.app_handle());
                    }
                })
                .build(app)?;

            check_for_updates(handle, false);
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building OneCamp");

    app.run(|app, event| match event {
        // Closing the window keeps OneCamp in the tray, like a chat app, so
        // messages still arrive. Quit from the tray menu ends it.
        RunEvent::WindowEvent { label, event: WindowEvent::CloseRequested { api, .. }, .. }
            if label == MAIN && !*app.state::<Quitting>().0.lock().unwrap() =>
        {
            api.prevent_close();
            if let Some(w) = app.get_webview_window(MAIN) {
                let _ = w.hide();
            }
        }
        // macOS: clicking the dock icon brings the window back.
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => show_main(app),
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use super::normalize_workspace;

    #[test]
    fn accepts_what_people_type() {
        for (input, want) in [
            ("onecamp.acme.com", "https://onecamp.acme.com/"),
            ("https://onecamp.acme.com/app/chat?x=1#y", "https://onecamp.acme.com/"),
            ("  https://onecamp.acme.com  ", "https://onecamp.acme.com/"),
            ("http://localhost:3000", "http://localhost:3000/"),
            ("https://user:pw@onecamp.acme.com", "https://onecamp.acme.com/"),
        ] {
            assert_eq!(normalize_workspace(input).unwrap().as_str(), want, "{input}");
        }
    }

    #[test]
    fn refuses_what_it_should() {
        for input in ["", "http://onecamp.acme.com", "ftp://x.com", "javascript:alert(1)", "file:///etc/passwd"] {
            assert!(normalize_workspace(input).is_err(), "accepted {input:?}");
        }
    }
}
