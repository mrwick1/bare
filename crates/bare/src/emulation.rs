//! Device emulation for an agent (`docs/internal/design-emulation.md`, design A): what a session pretends to be.
//!
//! `Emulation` is plain data. A session holds one (`SessionConfig::emulation`) and gives it to each document that it loads
//! (`Browser::set_emulation`). `None` is the real browser, and costs nothing. The values reach the page in four ways:
//! - Media features (`prefers-color-scheme`, `prefers-reduced-motion`, `pointer`, `hover`, `resolution`): the thread-local
//!   `bare_css::at_rules::Prefs`. `@media`, `<link media>` and `matchMedia` read it. A rule set records it (`rule_cache`).
//! - `navigator` and `window`: `Dom::emu` (`userAgent`, `appVersion`, `platform`, `userAgentData`, `maxTouchPoints`), the
//!   `devicePixelRatio` and `screen` data properties, and the `on<touch>` handler names (`browser_handlers::set_touch`).
//! - The wire: `browser_web::wire_identity` (`User-Agent` and the client hints).
//! - A live change: `Browser::set_emulation` again. The media lists fire `change`. A page that read a value keeps it
//!   (`userAgent` and `appVersion` are read again by the page, not pushed).
//!
//! The thread-locals belong to the page thread. Every document load calls `set_emulation`, also with `None`, so a thread that
//! served an emulated session does not leak it to the next one.

use crate::browser::{Browser, R};
use crate::eng::{Eng, Ops};
use bare_css::at_rules::{self, Prefs};
use std::rc::Rc;
use std::sync::Arc;

/// What a session pretends to be. The default is the real browser.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Emulation {
    /// `Some(true)`: `prefers-color-scheme: dark`. `Some(false)`: light. `None`: what the desktop says.
    pub dark: Option<bool>,
    /// `prefers-reduced-motion: reduce`.
    pub reduced_motion: bool,
    /// `User-Agent`, `navigator.userAgent` and `appVersion`.
    pub user_agent: Option<String>,
    /// `navigator.platform`.
    pub platform: Option<String>,
    /// `devicePixelRatio` and the `resolution` feature. Layout and paint stay at 1x.
    pub device_scale_factor: Option<f32>,
    /// `userAgentData.mobile`, `sec-ch-ua-mobile`, and a coarse pointer unless `has_touch` is `Some(false)`.
    pub is_mobile: bool,
    /// Touch: `maxTouchPoints`, `ontouchstart`, a coarse pointer with no hover. `None`: as `is_mobile`.
    pub has_touch: Option<bool>,
    /// The size that `window.screen` reports, in CSS pixels. `None`: 1280 x 800.
    pub screen: Option<(f32, f32)>,
    /// A canonical BCP 47 tag (`Emulation::locale_tag`): `navigator.language`, `Accept-Language`, and the default locale of `Intl`.
    pub locale: Option<String>,
    /// An IANA zone name (`Emulation::zone_known`): the local zone of `Date` and of the default zone of `Intl.DateTimeFormat`.
    pub timezone: Option<String>,
    /// The position that `navigator.geolocation` gives. `None`: no position (error code 2).
    pub geolocation: Option<Geo>,
    /// The permission "geolocation" of every origin: `Some(true)` granted, `Some(false)` denied. `None`: granted when there is a position, else the
    /// decision of the origin in the store, else denied.
    pub geolocation_permission: Option<bool>,
    /// Track layout shifts and contentful paints from the start of each document (`browser_perf_observer.rs`), so `buffered: true` gives
    /// those of the load. Not device emulation; it rides here because the session gives it to each document.
    pub vitals: bool,
    /// The input that the driver selected for the origin of its open URL.
    pub microphone: Option<Arc<FakeMicrophone>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FakeMicrophone {
    pub(crate) origin: String,
    pub(crate) loopback: bool,
    pub(crate) wav: Arc<bare_rtc::wav::Wav>,
}

impl FakeMicrophone {
    pub fn read(url: &str, path: &std::path::Path) -> Result<Arc<Self>, String> {
        let url = crate::browser_navigation_url::parse(url, None).map_err(|_| "microphone WAV needs a secure http(s) URL")?;
        if !crate::resources::potentially_trustworthy(&url.u) || url.origin() == "null" {
            return Err("microphone WAV needs a secure http(s) URL".into());
        }
        if !crate::browser_webrtc::on() {
            return Err("microphone WAV requires WebRTC (BARE_WEBRTC=0 is set)".into());
        }
        let host = &url.u.host;
        let loopback = host == "localhost" || host.ends_with(".localhost")
            || host.trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
        Ok(Arc::new(Self { origin: url.origin(), loopback, wav: Arc::new(bare_rtc::wav::Wav::read(path)?) }))
    }
}

/// A position, in degrees and metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geo {
    pub latitude: f64,
    pub longitude: f64,
    pub accuracy: f64,
}

impl Emulation {
    /// Does the page have the touch interfaces (`maxTouchPoints`, the `on<touch>` handlers)?
    pub fn touch(&self) -> bool {
        self.has_touch == Some(true)
    }

    /// Is the primary pointer coarse, and is there no hover?
    pub fn coarse(&self) -> bool {
        self.has_touch.unwrap_or(self.is_mobile)
    }

    pub fn prefs(&self) -> Prefs {
        Prefs { dark: self.dark, reduced_motion: self.reduced_motion, coarse: self.coarse(), no_hover: self.coarse(), dppx: self.device_scale_factor.unwrap_or(1.0) }
    }

    /// Does the user agent send client hints (`sec-ch-ua`, `userAgentData`)? Safari on iPhone and iPad has none.
    pub fn hints(&self) -> bool {
        self.user_agent.as_deref().is_none_or(|u| !u.contains("iPhone") && !u.contains("iPad"))
    }

    /// The emulated permission "geolocation", if the emulation sets one.
    pub fn geo_permission(&self) -> Option<bool> {
        self.geolocation_permission.or(self.geolocation.map(|_| true))
    }

    /// The canonical form of a language tag, or `None` when it is not well formed.
    pub fn locale_tag(tag: &str) -> Option<String> {
        bare_vex::canonical_locale(tag)
    }

    /// Is `name` a time zone that the engine knows?
    pub fn zone_known(name: &str) -> bool {
        bare_vex::is_zone(name)
    }

    /// `Accept-Language`: the tag, then its language alone (`fr-CA,fr;q=0.9`).
    pub fn accept_language(&self) -> Option<String> {
        let tag = self.locale.as_deref()?;
        Some(match tag.split_once('-') {
            Some((lang, _)) => format!("{tag},{lang};q=0.9"),
            None => tag.to_string(),
        })
    }

    /// The values of `navigator.languages`: the tag, then its language alone.
    pub fn languages(&self) -> Option<Vec<&str>> {
        let tag = self.locale.as_deref()?;
        Some(tag.split_once('-').map_or(vec![tag], |(lang, _)| vec![tag, lang]))
    }

    /// Is the platform of the client hints Android?
    pub fn android(&self) -> bool {
        self.user_agent.as_deref().is_some_and(|u| u.contains("Android"))
    }
}

impl<E: Eng> Browser<E> {
    /// Set what this document pretends to be (`None`: nothing). Call it before scripts run, or later to change it: every live
    /// `MediaQueryList` is evaluated again and `change` fires at each one that changed (the count is the result). A fatal error
    /// of the media lists halts them for good, as for `set_viewport`.
    pub fn set_emulation(&mut self, e: Option<&Emulation>) -> R<E, usize> {
        let dom = self.dom.clone();
        let new = e.filter(|e| **e != Emulation::default()).map(|e| Rc::new(e.clone()));
        let old = dom.emu.replace(new.clone());
        let prefs = new.as_deref().map_or(Prefs::DEFAULT, Emulation::prefs);
        let before = at_rules::prefs();
        at_rules::set_prefs(prefs);
        crate::browser_handlers::set_touch(new.as_deref().is_some_and(Emulation::touch));
        // A zone or a tag that the caller did not check is ignored: the machine's zone, and the built-in locale.
        bare_vex::set_zone(new.as_deref().and_then(|e| e.timezone.as_deref()).filter(|z| bare_vex::is_zone(z)));
        bare_vex::set_default_locale(new.as_deref().and_then(|e| e.locale.as_deref()));
        if old.is_none() && new.is_none() {
            return Ok(0);
        }
        if let Some(e) = dom.plat.s.borrow().halted {
            return Err(e);
        }
        let (old, new) = (old.as_deref(), new.as_deref());
        let geo_moved = old.map(|e| (e.geolocation, e.geo_permission())) != new.map(|e| (e.geolocation, e.geo_permission()));
        self.it.host_scope_o(|it| {
            crate::browser_web::refresh_navigator(&dom, it)?;
            if old.and_then(|e| e.device_scale_factor) != new.and_then(|e| e.device_scale_factor) {
                crate::browser_basics::define(&dom, it, "devicePixelRatio")?;
            }
            if old.and_then(|e| e.screen) != new.and_then(|e| e.screen) {
                crate::browser::define_screen(&dom, it)?;
            }
            if geo_moved {
                dom.geo_changed(it)?;
            }
            if old.and_then(|e| e.locale.as_deref()) != new.and_then(|e| e.locale.as_deref()) {
                dom.fire_window(it, "languagechange", &[])?;
            }
            Ok(())
        })?;
        if geo_moved {
            self.fire_permission_changes()?;
        }
        dom.fetch.client.borrow_mut().set_identity(crate::browser_web::wire_identity(new));
        if before == prefs {
            return Ok(0);
        }
        // The rules were read with the old media features, and the media lists and the styles were made from them.
        *dom.computed.cache.borrow_mut() = None;
        dom.computed.sheet_gen.set(dom.computed.sheet_gen.get() + 1);
        let vp = dom.plat.s.borrow().viewport;
        let r = self.set_viewport_inner(&dom, vp);
        if let Err(e) = r {
            dom.plat.s.borrow_mut().halted = Some(e);
        }
        r
    }
}

