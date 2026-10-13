//! Calls in the Linux app.
//!
//! On macOS and Windows the webview asks the person, through the system's own
//! prompt, before a page may use the camera or the microphone, so calls need
//! nothing from the app there. This module is Linux only.
//!
//! On Linux the window is WebKitGTK, which refuses every camera and microphone
//! request the app does not answer, and whose `enable-media-stream` and
//! `enable-webrtc` settings start off before WebKitGTK 2.46 (from 2.46 media
//! capture starts on, and WebRTC follows the build). So the app switches both
//! on for its window and answers each request itself: the workspace the person
//! chose may use the camera, the microphone and screen sharing. No other page
//! may, and no page gets any other permission: location, the browser's own
//! notifications, pointer lock, device names before a call, and so on.
//!
//! WebRTC itself is compiled into WebKitGTK only when a build asks for it (it
//! is an experimental feature upstream). Debian, Ubuntu, Fedora and Arch build
//! it without, so there `RTCPeerConnection` stays missing, whatever is switched
//! on here, and a call has to run in the browser. Where WebKitGTK was built
//! with WebRTC, calls run in the app.
//!
//! The answer goes by the page the window has committed to showing, not by the
//! address it reports: while a navigation is pending, WebKitGTK already reports
//! the new address, so a page that started loading the workspace and then asked
//! could be taken for the workspace. WebKitGTK 2.50 refuses such a request
//! itself, before asking the app; this does not rely on that.

use std::sync::{Arc, Mutex};

use tauri::{
    webview::{PermissionKind, PermissionResponse},
    Url, WebviewWindow,
};

/// Whether the page at `page` may use `kind`, given the saved `workspace`.
///
/// Only the camera, the microphone and screen sharing are ever allowed, and
/// only to a page with exactly the workspace's origin: the same scheme, host
/// and port. Before a workspace is chosen, or before a page has loaded, nothing
/// is allowed.
pub fn decide(workspace: Option<&Url>, page: Option<&Url>, kind: PermissionKind) -> PermissionResponse {
    let media = matches!(kind, PermissionKind::Camera | PermissionKind::Microphone | PermissionKind::DisplayCapture);
    let ours = match (workspace, page) {
        (Some(workspace), Some(page)) => {
            let origin = workspace.origin();
            origin.is_tuple() && origin == page.origin()
        }
        _ => false,
    };
    if media && ours {
        PermissionResponse::Allow
    } else {
        PermissionResponse::Deny
    }
}

/// The address of the page the window last committed to showing.
#[derive(Clone, Default)]
pub struct ShownPage(Arc<Mutex<Option<Url>>>);

impl ShownPage {
    pub fn get(&self) -> Option<Url> {
        self.0.lock().unwrap().clone()
    }
}

/// Switches WebRTC and media capture on in the window's WebKitGTK view, and
/// keeps `shown` up to date as pages commit.
///
/// Runs before the first page commits: the view is built and given its address
/// in the same main-loop turn, so the first page already gets these settings.
pub fn enable(window: &WebviewWindow, shown: ShownPage) -> tauri::Result<()> {
    window.with_webview(move |platform| {
        use webkit2gtk::{LoadEvent, SettingsExt, WebViewExt};

        let view = platform.inner();
        if let Some(settings) = WebViewExt::settings(&view) {
            settings.set_enable_webrtc(true);
            settings.set_enable_media_stream(true);
            // Test builds only: WebKit's fake camera and microphone stand in
            // for real ones (Cargo.toml, tests/linux-calls).
            #[cfg(feature = "mock-capture")]
            settings.set_enable_mock_capture_devices(true);
        }
        view.connect_load_changed(move |view, event| {
            if matches!(event, LoadEvent::Committed) {
                *shown.0.lock().unwrap() = view.uri().and_then(|uri| Url::parse(uri.as_str()).ok());
            }
        });
    })
}

#[cfg(test)]
mod tests {
    use super::decide;
    use crate::normalize_workspace;
    use tauri::{
        webview::{PermissionKind, PermissionResponse},
        Url,
    };

    const MEDIA: [PermissionKind; 3] = [PermissionKind::Camera, PermissionKind::Microphone, PermissionKind::DisplayCapture];

    fn answer(workspace: &str, page: &str, kind: PermissionKind) -> PermissionResponse {
        let workspace = normalize_workspace(workspace).unwrap();
        let page = Url::parse(page).unwrap();
        decide(Some(&workspace), Some(&page), kind)
    }

    #[test]
    fn the_workspace_may_use_camera_microphone_and_screen() {
        for page in [
            "https://onecamp.acme.com/",
            "https://onecamp.acme.com/app/channel/42?call=1#x",
            "https://onecamp.acme.com:443/app",
            "https://ONECAMP.Acme.com/app",
        ] {
            for kind in MEDIA {
                assert_eq!(answer("onecamp.acme.com", page, kind), PermissionResponse::Allow, "{page} {kind}");
            }
        }
        // A workspace run locally for development.
        for kind in MEDIA {
            assert_eq!(answer("http://localhost:3000", "http://localhost:3000/app", kind), PermissionResponse::Allow);
        }
    }

    #[test]
    fn other_origins_are_refused() {
        for page in [
            "https://evil.example/",
            // Lookalikes of the workspace's host.
            "https://onecamp.acme.com.evil.example/",
            "https://onecamp-acme.com/",
            "https://onecamp.acme.co/",
            "https://onecamp.acme.com./",
            "https://onecamp.acme.com@evil.example/",
            // Its parent domain and its subdomains are other origins.
            "https://acme.com/",
            "https://www.onecamp.acme.com/",
            // http against https, and another port.
            "http://onecamp.acme.com/",
            "https://onecamp.acme.com:8443/",
            "wss://onecamp.acme.com/",
            // The bundled setup page and pages with no origin of their own.
            "tauri://localhost/index.html",
            "about:blank",
            "data:text/html,<script>navigator.mediaDevices.getUserMedia({video:true})</script>",
            "file:///home/me/call.html",
        ] {
            for kind in MEDIA {
                assert_eq!(answer("onecamp.acme.com", page, kind), PermissionResponse::Deny, "{page} {kind}");
            }
        }
        for page in ["http://127.0.0.1:3000/", "http://localhost:3001/", "https://localhost:3000/"] {
            for kind in MEDIA {
                assert_eq!(answer("http://localhost:3000", page, kind), PermissionResponse::Deny, "{page} {kind}");
            }
        }
    }

    #[test]
    fn other_permissions_are_refused_even_to_the_workspace() {
        for kind in [
            PermissionKind::Geolocation,
            PermissionKind::Notifications,
            PermissionKind::ClipboardRead,
            PermissionKind::Midi,
            PermissionKind::Sensors,
            PermissionKind::MediaKeySystemAccess,
            PermissionKind::LocalFonts,
            PermissionKind::WindowManagement,
            PermissionKind::PointerLock,
            PermissionKind::AutomaticDownloads,
            PermissionKind::FileSystemAccess,
            PermissionKind::Autoplay,
            // WebKitGTK's device names, clipboard, storage access and media
            // keys requests all arrive as Other.
            PermissionKind::Other,
        ] {
            assert_eq!(answer("onecamp.acme.com", "https://onecamp.acme.com/app", kind), PermissionResponse::Deny, "{kind}");
        }
    }

    #[test]
    fn nothing_before_a_workspace_or_a_page() {
        let workspace = normalize_workspace("onecamp.acme.com").unwrap();
        let page = Url::parse("https://onecamp.acme.com/app").unwrap();
        for kind in MEDIA {
            // The setup page, before anyone has chosen a workspace.
            assert_eq!(decide(None, Some(&page), kind), PermissionResponse::Deny);
            // Before the window has committed to any page.
            assert_eq!(decide(Some(&workspace), None, kind), PermissionResponse::Deny);
            assert_eq!(decide(None, None, kind), PermissionResponse::Deny);
        }
    }
}
