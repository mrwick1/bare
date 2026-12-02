//! Device presets for `open device=NAME` and `emulate device=NAME`. The engine crates carry no preset data.
//!
//! The values and the user agent strings are from the device list of Playwright (Apache-2.0), checked against the copy in
//! `playwright-core` 1.58.2 on 2026-12-02. `width` and `height` are the viewport of the list. `screen` is its `screen` when it has
//! one, else the viewport. `platform` is `navigator.platform` (the list has none).

pub(crate) struct Device {
    pub name: &'static str,
    pub width: u32,
    pub height: u32,
    pub screen: (f32, f32),
    pub scale: f32,
    pub mobile: bool,
    pub touch: bool,
    /// `None`: keep the user agent of Bare.
    pub user_agent: Option<&'static str>,
    pub platform: Option<&'static str>,
}

pub(crate) const DEVICES: [Device; 6] = [
    Device {
        name: "iPhone 15",
        width: 393,
        height: 659,
        screen: (393.0, 852.0),
        scale: 3.0,
        mobile: true,
        touch: true,
        user_agent: Some("Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Mobile/15E148 Safari/604.1"),
        platform: Some("iPhone"),
    },
    Device {
        name: "Pixel 7",
        width: 412,
        height: 839,
        screen: (412.0, 915.0),
        scale: 2.625,
        mobile: true,
        touch: true,
        user_agent: Some("Mozilla/5.0 (Linux; Android 14; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/145.0.7632.6 Mobile Safari/537.36"),
        platform: Some("Linux armv81"),
    },
    Device {
        name: "Galaxy S9+",
        width: 320,
        height: 658,
        screen: (320.0, 658.0),
        scale: 4.5,
        mobile: true,
        touch: true,
        user_agent: Some("Mozilla/5.0 (Linux; Android 8.0.0; SM-G965U Build/R16NW) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/145.0.7632.6 Mobile Safari/537.36"),
        platform: Some("Linux armv8l"),
    },
    Device {
        name: "iPad Pro 11",
        width: 834,
        height: 1194,
        screen: (834.0, 1194.0),
        scale: 2.0,
        mobile: true,
        touch: true,
        user_agent: Some("Mozilla/5.0 (iPad; CPU OS 12_2 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Mobile/15E148 Safari/604.1"),
        platform: Some("iPad"),
    },
    Device {
        name: "iPad Mini",
        width: 768,
        height: 1024,
        screen: (768.0, 1024.0),
        scale: 2.0,
        mobile: true,
        touch: true,
        user_agent: Some("Mozilla/5.0 (iPad; CPU OS 12_2 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Mobile/15E148 Safari/604.1"),
        platform: Some("iPad"),
    },
    Device { name: "Desktop 1080p", width: 1920, height: 1080, screen: (1920.0, 1080.0), scale: 1.0, mobile: false, touch: false, user_agent: None, platform: None },
];

/// The preset called `name`, in any case.
pub(crate) fn find(name: &str) -> Option<&'static Device> {
    DEVICES.iter().find(|d| d.name.eq_ignore_ascii_case(name.trim()))
}

pub(crate) fn names() -> Vec<&'static str> {
    DEVICES.iter().map(|d| d.name).collect()
}
