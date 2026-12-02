//! The emulation fields of `open` and `emulate`: one parser (`from_args`), the schema, and the state that a call reports.
//! The engine part is `bare::Emulation` (`docs/internal/design-emulation.md`).

use crate::devices;
use bare_drive::{Emulation, Geo};
use serde_json::{Map, Value, json};

/// The fields of `open` and `emulate` (not of `common`: the other tools keep their schema size). A JSON `null` clears a field.
pub(crate) fn schema() -> Value {
    json!({
        "device": {"type": "string", "enum": devices::names(), "description": "A preset: size, scale factor, user agent, touch. The fields below override it."},
        "color_scheme": {"type": "string", "enum": ["light", "dark", "no-preference"], "description": "prefers-color-scheme (no-preference: what the desktop says)."},
        "reduced_motion": {"type": "string", "enum": ["reduce", "no-preference"], "description": "prefers-reduced-motion."},
        "user_agent": {"type": "string", "description": "User-Agent, navigator.userAgent and appVersion. A string with iPhone or iPad has no client hints (no userAgentData); Android sets the hint platform."},
        "device_scale_factor": {"type": "number", "description": "devicePixelRatio and the resolution media feature, 0.5 to 8. Layout and screenshots stay at 1x."},
        "is_mobile": {"type": "boolean", "description": "userAgentData.mobile, sec-ch-ua-mobile, window.screen is the page size, and (pointer: coarse) unless has_touch is false."},
        "has_touch": {"type": "boolean", "description": "maxTouchPoints 5, ontouchstart, (pointer: coarse), (hover: none)."},
        "locale": {"type": "string", "description": "A BCP 47 tag such as fr-CA: navigator.language and languages, Accept-Language on every request (also to localhost), and the default locale of Intl. Intl has data for English only, so other languages format as en-US. Date.toLocaleString, Number.toLocaleString and localeCompare do not follow it."},
        "geolocation": {"type": "object", "properties": {"latitude": {"type": "number"}, "longitude": {"type": "number"}, "accuracy": {"type": "number", "description": "Metres, default 0."}}, "required": ["latitude", "longitude"], "description": "The position that navigator.geolocation gives. Without geolocation_permission, it grants the permission. A watcher of a live page gets the new position at once. null clears it (error code 2 when the permission is granted)."},
        "geolocation_permission": {"type": "string", "enum": ["granted", "denied"], "description": "The permission geolocation, for every origin of the session (also navigator.permissions.query). Not saved in a profile. denied gives error code 1. With no value and no position, the permission of the origin applies, else denied."},
        "timezone": {"type": "string", "description": "An IANA zone such as Asia/Kolkata: the local zone of Date and the default zone of Intl.DateTimeFormat. It applies at once; a page that read a value keeps it."},
    })
}

/// The fields of `emulate`: those of `open`, a size and `reset`.
pub(crate) fn emulate_schema() -> Value {
    let mut p = schema();
    let o = p.as_object_mut().expect("object");
    o.insert("width".into(), json!({"type": "integer", "description": "Page width in pixels."}));
    o.insert("height".into(), json!({"type": "integer", "description": "Page height in pixels."}));
    o.insert("reset".into(), json!({"type": "boolean", "description": "Clear every field first, then apply the others."}));
    p
}

const SIZE_MAX: u64 = 16384;

/// The state that the fields of `args` give on top of `base`, and the size that they set (`None`: unchanged). A preset replaces the fields of a
/// device; a named field overrides it; `null` clears a field. `size` is the size of the page now: a mobile device with no screen of its own
/// reports it.
pub(crate) fn from_args(args: &Value, base: Emulation, size: (u32, u32)) -> Result<(Emulation, Option<(u32, u32)>), String> {
    let mut e = if args.get("reset").and_then(Value::as_bool) == Some(true) { Emulation::default() } else { base };
    let mut new_size = None;
    let num = |k: &str| -> Result<Option<u64>, String> {
        match args.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v.as_u64().filter(|n| (1..=SIZE_MAX).contains(n)).map(Some).ok_or(format!("{k} must be a whole number from 1 to {SIZE_MAX}")),
        }
    };
    if let Some(name) = args.get("device").and_then(Value::as_str) {
        let d = devices::find(name).ok_or_else(|| format!("unknown device {name:?}: use one of {}", devices::names().join(", ")))?;
        e.user_agent = d.user_agent.map(String::from);
        e.platform = d.platform.map(String::from);
        e.device_scale_factor = (d.scale != 1.0).then_some(d.scale);
        e.is_mobile = d.mobile;
        e.has_touch = d.touch.then_some(true);
        e.screen = Some(d.screen);
        new_size = Some((d.width, d.height));
    }
    if let Some(w) = num("width")? {
        new_size = Some((w as u32, new_size.map_or(size.1, |s| s.1)));
    }
    if let Some(h) = num("height")? {
        new_size = Some((new_size.map_or(size.0, |s| s.0), h as u32));
    }
    let field = |k: &str, ok: &[&str]| -> Result<Option<Option<String>>, String> {
        match args.get(k) {
            None => Ok(None),
            Some(Value::Null) => Ok(Some(None)),
            Some(v) => match v.as_str() {
                Some(s) if ok.contains(&s) => Ok(Some(Some(s.to_string()))),
                _ => Err(format!("{k} must be one of {}", ok.join(", "))),
            },
        }
    };
    let boolean = |k: &str| -> Result<Option<Option<bool>>, String> {
        match args.get(k) {
            None => Ok(None),
            Some(Value::Null) => Ok(Some(None)),
            Some(v) => v.as_bool().map(|b| Some(Some(b))).ok_or(format!("{k} must be true or false")),
        }
    };
    if let Some(v) = field("color_scheme", &["light", "dark", "no-preference"])? {
        e.dark = match v.as_deref() {
            Some("dark") => Some(true),
            Some("light") => Some(false),
            _ => None,
        };
    }
    if let Some(v) = field("reduced_motion", &["reduce", "no-preference"])? {
        e.reduced_motion = v.as_deref() == Some("reduce");
    }
    match args.get("user_agent") {
        None => {}
        Some(Value::Null) => e.user_agent = None,
        Some(Value::String(s)) if s.is_empty() => e.user_agent = None,
        // The string goes into a header: no control character, so no line break.
        Some(Value::String(s)) if s.len() <= 1024 && !s.chars().any(char::is_control) => e.user_agent = Some(s.clone()),
        Some(_) => return Err("user_agent must be a text of at most 1024 characters with no control character".into()),
    }
    match args.get("device_scale_factor") {
        None => {}
        Some(Value::Null) => e.device_scale_factor = None,
        Some(v) => match v.as_f64().filter(|f| (0.5..=8.0).contains(f)) {
            Some(f) => e.device_scale_factor = Some(f as f32),
            None => return Err("device_scale_factor must be a number from 0.5 to 8".into()),
        },
    }
    if let Some(v) = boolean("is_mobile")? {
        e.is_mobile = v.unwrap_or(false);
    }
    if let Some(v) = boolean("has_touch")? {
        e.has_touch = v;
    }
    for (k, set) in [("locale", &mut e.locale), ("timezone", &mut e.timezone)] {
        match args.get(k) {
            None => {}
            Some(Value::Null) => *set = None,
            Some(Value::String(s)) if s.is_empty() => *set = None,
            Some(Value::String(s)) => {
                let v = if k == "locale" { Emulation::locale_tag(s) } else { Emulation::zone_known(s).then(|| s.clone()) };
                *set = Some(v.ok_or_else(|| if k == "locale" { format!("locale {s:?} is not a well formed BCP 47 tag, for example fr-CA") } else { format!("timezone {s:?} is not an IANA zone name, for example Asia/Kolkata") })?);
            }
            Some(_) => return Err(format!("{k} must be a text")),
        }
    }
    match args.get("geolocation") {
        None => {}
        Some(Value::Null) => e.geolocation = None,
        Some(v) => {
            let n = |k: &str, lo: f64, hi: f64| v.get(k).and_then(Value::as_f64).filter(|x| (lo..=hi).contains(x));
            let accuracy = match v.get("accuracy") {
                None | Some(Value::Null) => Some(0.0),
                Some(a) => a.as_f64().filter(|x| *x >= 0.0),
            };
            match (n("latitude", -90.0, 90.0), n("longitude", -180.0, 180.0), accuracy) {
                (Some(latitude), Some(longitude), Some(accuracy)) => e.geolocation = Some(Geo { latitude, longitude, accuracy }),
                _ => return Err("geolocation must be {latitude: -90 to 90, longitude: -180 to 180, accuracy: metres, 0 or more}".into()),
            }
        }
    }
    if let Some(v) = field("geolocation_permission", &["granted", "denied"])? {
        e.geolocation_permission = v.map(|p| p == "granted");
    }
    // A mobile page with no device screen reports its own size, as a phone does.
    if e.is_mobile && e.screen.is_none() {
        let s = new_size.unwrap_or(size);
        e.screen = Some((s.0 as f32, s.1 as f32));
    }
    Ok((e, new_size.filter(|s| *s != size)))
}

/// The state in force, as `emulate` reports it, and the fields that the page may have read before the change.
pub(crate) fn state(e: &Emulation, size: (u32, u32)) -> Value {
    let mut o = Map::new();
    o.insert("width".into(), json!(size.0));
    o.insert("height".into(), json!(size.1));
    o.insert("color_scheme".into(), json!(match e.dark { Some(true) => "dark", Some(false) => "light", None => "no-preference" }));
    o.insert("reduced_motion".into(), json!(if e.reduced_motion { "reduce" } else { "no-preference" }));
    o.insert("user_agent".into(), json!(e.user_agent));
    o.insert("device_scale_factor".into(), json!(e.device_scale_factor.unwrap_or(1.0)));
    o.insert("is_mobile".into(), json!(e.is_mobile));
    o.insert("has_touch".into(), json!(e.touch()));
    o.insert("screen".into(), json!(e.screen.map(|s| [s.0, s.1])));
    o.insert("locale".into(), json!(e.locale));
    o.insert("timezone".into(), json!(e.timezone));
    o.insert("geolocation".into(), json!(e.geolocation.map(|g| json!({"latitude": g.latitude, "longitude": g.longitude, "accuracy": g.accuracy}))));
    o.insert("geolocation_permission".into(), json!(e.geolocation_permission.map(|p| if p { "granted" } else { "denied" })));
    Value::Object(o)
}

/// The fields that changed and that a page reads at boot: they take effect for a page that reads them again, so the page needs a reload.
pub(crate) fn reload_to_apply(old: &Emulation, new: &Emulation) -> Vec<&'static str> {
    let mut v = Vec::new();
    for (name, changed) in [("user_agent", old.user_agent != new.user_agent), ("is_mobile", old.is_mobile != new.is_mobile), ("has_touch", old.touch() != new.touch())] {
        if changed {
            v.push(name);
        }
    }
    v
}
