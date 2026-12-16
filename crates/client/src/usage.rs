//! Best-effort usage beacon to the same-origin `/api/e`; failures are ignored.

pub fn track(name: &'static str) {
    let body = format!(r#"{{"app":"xmas","name":"{name}"}}"#);
    if let Some(window) = web_sys::window() {
        let _ = window
            .navigator()
            .send_beacon_with_opt_str("/api/e", Some(&body));
    }
}
