//! Desktop notices that open their page when clicked.
//!
//! The notification plugin raises a page's `new Notification()` but never says
//! when one is clicked, so the page could only guess: it opened a notice's
//! page when the person came back to the window soon after one. Here the app
//! raises the notice itself where the system reports the click, and a click
//! brings the window forward and opens the notice's page at once:
//!
//! - Linux: through the desktop's notification server, as its default action
//!   (a click on the notice), when the server offers actions. GNOME, KDE,
//!   dunst and most others do.
//! - Windows: a click on the toast, while the app runs.
//! - macOS: not here (the command says so); the page raises the notice through
//!   the plugin and keeps opening it when the person comes back.
//!
//! The page learns whether the click will be reported (the command's answer)
//! and keeps its come-back route only when it will not.

use tauri::AppHandle;

use crate::links;

/// Raises a notice for the workspace's page. `route` is the page it opens
/// (a path under /app/); anything else is dropped and the click only brings
/// the window forward. Answers whether a click on it will be reported.
#[tauri::command]
pub async fn desktop_notify(app: AppHandle, title: String, body: String, route: Option<String>) -> Result<bool, String> {
    let route = route.and_then(|r| links::route_of(&format!("{}://open{r}", links::SCHEME)));
    tauri::async_runtime::spawn_blocking(move || show(app, title, body, route))
        .await
        .map_err(|e| e.to_string())?
}

/// What a click on a notice does.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn clicked(app: &AppHandle, route: Option<&str>) {
    match route {
        Some(route) => crate::open_route(app, route),
        None => crate::show_main(app),
    }
}

/// Notices still waiting for a click, each on a thread of its own (until it
/// is clicked or closed). Past this many, a notice is raised without one.
#[cfg(any(target_os = "linux", windows))]
static WAITING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[cfg(any(target_os = "linux", windows))]
const MAX_WAITING: usize = 32;

#[cfg(any(target_os = "linux", windows))]
fn wait_in_background(wait: impl FnOnce() + Send + 'static) {
    use std::sync::atomic::Ordering;
    WAITING.fetch_add(1, Ordering::SeqCst);
    std::thread::spawn(move || {
        wait();
        WAITING.fetch_sub(1, Ordering::SeqCst);
    });
}

#[cfg(any(target_os = "linux", windows))]
fn room_to_wait() -> bool {
    WAITING.load(std::sync::atomic::Ordering::SeqCst) < MAX_WAITING
}

#[cfg(target_os = "linux")]
fn show(app: AppHandle, title: String, body: String, route: Option<String>) -> Result<bool, String> {
    let mut n = notify_rust::Notification::new();
    n.summary(&title).body(&body).auto_icon();
    let clicks = room_to_wait()
        && notify_rust::get_capabilities().is_ok_and(|caps| caps.iter().any(|c| c == "actions"));
    if clicks {
        // The default action is the notice itself: a click on it, no button.
        n.action("default", "Open");
    }
    let handle = n.show().map_err(|e| e.to_string())?;
    if clicks {
        wait_in_background(move || {
            handle.wait_for_action(|action| {
                if action == "default" {
                    clicked(&app, route.as_deref());
                }
            })
        });
    }
    Ok(clicks)
}

#[cfg(windows)]
fn show(app: AppHandle, title: String, body: String, route: Option<String>) -> Result<bool, String> {
    let mut n = notify_rust::Notification::new();
    n.summary(&title).body(&body).auto_icon();
    // As the notification plugin does: the installed app's own id, so the
    // toast carries its name and icon (a development build has none).
    let exe = tauri::utils::platform::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().map(|d| d.display().to_string()).unwrap_or_default();
    let sep = std::path::MAIN_SEPARATOR;
    if !(dir.ends_with(&format!("{sep}target{sep}debug")) || dir.ends_with(&format!("{sep}target{sep}release"))) {
        n.app_id(&app.config().identifier);
    }
    let clicks = room_to_wait();
    let handle = n.show().map_err(|e| e.to_string())?;
    if clicks {
        wait_in_background(move || {
            let _ = handle.wait_for_response(|response: &notify_rust::NotificationResponse| {
                if response.is_default_action() {
                    clicked(&app, route.as_deref());
                }
            });
        });
    }
    Ok(clicks)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn show(_app: AppHandle, _title: String, _body: String, _route: Option<String>) -> Result<bool, String> {
    Err("Notices go through the notification plugin here.".into())
}
