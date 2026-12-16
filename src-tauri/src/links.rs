//! onecamp:// links: a link in a mail, a doc or another app that opens a page
//! of the workspace in the app.
//!
//! Only `onecamp://open/<path>` is a link, and only for a path under `/app/`
//! (with its query, never a fragment): `onecamp://open/app/chat/<id>` opens
//! `/app/chat/<id>` on the workspace the person chose. Anything else is
//! refused and logged: another host, a path outside `/app/`, a `.` or `..`
//! segment (written plainly or percent-encoded), a backslash, a user, a port,
//! another scheme. A link only ever names a path, so it can never lead the
//! window to another site, and it is never handed to the opener or a shell.
//! The page's own access checks decide what the person sees there.

use tauri::Url;

/// The scheme registered for the app (tauri.conf.json, plugins.deep-link).
pub const SCHEME: &str = "onecamp";

/// The longest route a link may carry.
const MAX_ROUTE: usize = 2048;

/// The route `link` asks to open (`/app/...`, with its query), or `None` when
/// it is not a link the app opens.
pub fn route_of(link: &str) -> Option<String> {
    // The raw text first: the parser would quietly turn a backslash into a
    // slash and resolve `..`, and either is a sign of a crafted link.
    if link.len() > MAX_ROUTE + 32 || link.contains('\\') {
        return None;
    }
    let url = Url::parse(link).ok()?;
    if url.scheme() != SCHEME
        || !url.host_str().is_some_and(|h| h.eq_ignore_ascii_case("open"))
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let path = url.path();
    if !path.starts_with("/app/") || path.contains("//") {
        return None;
    }
    let dots = |seg: &str| {
        let s = seg.to_ascii_lowercase().replace("%2e", ".");
        s == "." || s == ".."
    };
    if path.split('/').any(dots) || link_has_dot_segment(link) {
        return None;
    }
    let route = match url.query() {
        Some(q) if !q.is_empty() => format!("{path}?{q}"),
        _ => path.to_string(),
    };
    (route.len() <= MAX_ROUTE).then_some(route)
}

/// Whether the link as written (before the parser resolves it) has a `.` or
/// `..` segment in its path.
fn link_has_dot_segment(link: &str) -> bool {
    let rest = link.split_once("://").map(|(_, r)| r).unwrap_or(link);
    let path = rest.split(['?', '#']).next().unwrap_or("");
    path.split('/').skip(1).any(|seg| {
        let s = seg.to_ascii_lowercase().replace("%2e", ".");
        s == "." || s == ".."
    })
}

#[cfg(test)]
mod tests {
    use super::route_of;

    #[test]
    fn opens_app_routes() {
        for (link, want) in [
            ("onecamp://open/app/chat/a11ce000-0000-4000-8000-00000000000a", "/app/chat/a11ce000-0000-4000-8000-00000000000a"),
            ("onecamp://open/app/channel/c1?thread=p9&x=1", "/app/channel/c1?thread=p9&x=1"),
            ("onecamp://open/app/docs/d1#heading", "/app/docs/d1"),
            ("ONECAMP://OPEN/app/inbox", "/app/inbox"),
            ("onecamp://open/app/search?q=a%20b", "/app/search?q=a%20b"),
        ] {
            assert_eq!(route_of(link).as_deref(), Some(want), "{link}");
        }
    }

    #[test]
    fn refuses_everything_else() {
        for link in [
            "",
            "onecamp://open/admin",
            "onecamp://open/app",
            "onecamp://open/application/x",
            "onecamp://open/",
            "onecamp://elsewhere/app/chat",
            "onecamp://evil.example/app/chat",
            "onecamp:/app/chat",
            "onecamp:app/chat",
            "onecamp://open:8080/app/chat",
            "onecamp://user:pw@open/app/chat",
            "onecamp://open/app/../admin",
            "onecamp://open/app/%2e%2e/admin",
            "onecamp://open/app/%2E./admin",
            "onecamp://open/app/./chat",
            "onecamp://open/app/x/..",
            "onecamp://open/app\\..\\admin",
            "onecamp://open/app//evil.example/x",
            "https://onecamp.acme.com/app/chat",
            "http://open/app/chat",
            "javascript:alert(1)//onecamp://open/app/x",
            "file:///app/chat",
            "mailto:open@app",
        ] {
            assert_eq!(route_of(link), None, "accepted {link:?}");
        }
        let long = format!("onecamp://open/app/{}", "a".repeat(4096));
        assert_eq!(route_of(&long), None, "accepted a 4 KB link");
    }
}
