//! The colour scheme of the desktop, for `prefers-color-scheme`. Read once when a window starts.
//!
//! `BARE_COLOR_SCHEME=dark|light` wins. On Linux the GTK settings (`gtk-4.0/settings.ini`, then `gtk-3.0`) give
//! `gtk-application-prefer-dark-theme`. On macOS the setting
//! `AppleInterfaceStyle` gives it. Elsewhere the scheme is light.
//! Gap: the XDG desktop portal (`org.freedesktop.appearance` `color-scheme`) is not read: it needs D-Bus. A change while
//! the browser runs is not seen.

#[cfg(test)]
#[path = "scheme_tests.rs"]
mod tests;

/// Does the desktop prefer a dark scheme?
pub fn prefers_dark() -> bool {
    if let Some(dark) = scheme_from_env(std::env::var("BARE_COLOR_SCHEME").ok().as_deref()) {
        return dark;
    }
    desktop_dark().unwrap_or(false)
}

/// The setting exists only while the Mac is dark.
#[cfg(target_os = "macos")]
fn desktop_dark() -> Option<bool> {
    let cf = crate::framework::CoreFoundation::get()?;
    // SAFETY: the key is a live string, and the caller owns the value, which is a string.
    unsafe {
        let v = crate::framework::Owned::new((cf.CFPreferencesCopyAppValue)(cf.string("AppleInterfaceStyle")?.get(), cf.kCFPreferencesCurrentApplication))?;
        Some(cf.text(v.get())? == "Dark")
    }
}

#[cfg(not(target_os = "macos"))]
fn desktop_dark() -> Option<bool> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let path = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(std::path::PathBuf::from);
    let config = path("XDG_CONFIG_HOME").or_else(|| path("HOME").map(|h| h.join(".config")))?;
    ["gtk-4.0", "gtk-3.0"].iter().find_map(|d| std::fs::read_to_string(config.join(d).join("settings.ini")).ok()).map(|t| dark_in_ini(&t))
}

fn scheme_from_env(v: Option<&str>) -> Option<bool> {
    match v?.to_ascii_lowercase().as_str() {
        "dark" => Some(true),
        "light" => Some(false),
        _ => None,
    }
}

#[cfg(any(test, not(target_os = "macos")))]
fn dark_in_ini(text: &str) -> bool {
    text.lines().filter_map(|l| l.split_once('=')).any(|(k, v)| k.trim() == "gtk-application-prefer-dark-theme" && matches!(v.trim(), "1" | "true"))
}
