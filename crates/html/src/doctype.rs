//! The mode of a page from its doctype (HTML standard, "The initial insertion mode"). An old doctype asks for quirks mode or limited quirks mode.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Standards,
    /// "Almost standards": only the heights of lines are as in quirks mode.
    Limited,
    Quirks,
}

/// A public identifier that starts with one of these asks for quirks mode.
const OLD: [&str; 55] = [
    "+//silmaril//dtd html pro v0r11 19970101//",
    "-//as//dtd html 3.0 aswedit + extensions//",
    "-//advasoft ltd//dtd html 3.0 aswedit + extensions//",
    "-//ietf//dtd html 2.0 level 1//",
    "-//ietf//dtd html 2.0 level 2//",
    "-//ietf//dtd html 2.0 strict level 1//",
    "-//ietf//dtd html 2.0 strict level 2//",
    "-//ietf//dtd html 2.0 strict//",
    "-//ietf//dtd html 2.0//",
    "-//ietf//dtd html 2.1e//",
    "-//ietf//dtd html 3.0//",
    "-//ietf//dtd html 3.2 final//",
    "-//ietf//dtd html 3.2//",
    "-//ietf//dtd html 3//",
    "-//ietf//dtd html level 0//",
    "-//ietf//dtd html level 1//",
    "-//ietf//dtd html level 2//",
    "-//ietf//dtd html level 3//",
    "-//ietf//dtd html strict level 0//",
    "-//ietf//dtd html strict level 1//",
    "-//ietf//dtd html strict level 2//",
    "-//ietf//dtd html strict level 3//",
    "-//ietf//dtd html strict//",
    "-//ietf//dtd html//",
    "-//metrius//dtd metrius presentational//",
    "-//microsoft//dtd internet explorer 2.0 html strict//",
    "-//microsoft//dtd internet explorer 2.0 html//",
    "-//microsoft//dtd internet explorer 2.0 tables//",
    "-//microsoft//dtd internet explorer 3.0 html strict//",
    "-//microsoft//dtd internet explorer 3.0 html//",
    "-//microsoft//dtd internet explorer 3.0 tables//",
    "-//netscape comm. corp.//dtd html//",
    "-//netscape comm. corp.//dtd strict html//",
    "-//o'reilly and associates//dtd html 2.0//",
    "-//o'reilly and associates//dtd html extended 1.0//",
    "-//o'reilly and associates//dtd html extended relaxed 1.0//",
    "-//sq//dtd html 2.0 hotmetal + extensions//",
    "-//softquad software//dtd hotmetal pro 6.0::19990601::extensions to html 4.0//",
    "-//softquad//dtd hotmetal pro 4.0::19971010::extensions to html 4.0//",
    "-//spyglass//dtd html 2.0 extended//",
    "-//sun microsystems corp.//dtd hotjava html//",
    "-//sun microsystems corp.//dtd hotjava strict html//",
    "-//w3c//dtd html 3 1995-03-24//",
    "-//w3c//dtd html 3.2 draft//",
    "-//w3c//dtd html 3.2 final//",
    "-//w3c//dtd html 3.2//",
    "-//w3c//dtd html 3.2s draft//",
    "-//w3c//dtd html 4.0 frameset//",
    "-//w3c//dtd html 4.0 transitional//",
    "-//w3c//dtd html experimental 19960712//",
    "-//w3c//dtd html experimental 970421//",
    "-//w3c//dtd w3 html//",
    "-//w3o//dtd w3 html 3.0//",
    "-//webtechs//dtd mozilla html 2.0//",
    "-//webtechs//dtd mozilla html//",
];

impl Mode {
    /// The mode of a doctype with this name (in lowercase) and the text `rest` after it.
    pub fn of(name: &str, rest: &str) -> Mode {
        let rest = rest.trim_ascii();
        if name != "html" {
            return Mode::Quirks;
        }
        if rest.is_empty() {
            return Mode::Standards;
        }
        let word = |w: &str| rest.get(..w.len()).filter(|s| s.eq_ignore_ascii_case(w)).map(|_| &rest[w.len()..]);
        let (public, system) = if let Some(rest) = word("public") {
            let Some((public, rest)) = quoted(rest) else { return Mode::Quirks };
            let system = if rest.trim_ascii().is_empty() { None } else { quoted(rest).map(|s| s.0) };
            if system.is_none() && !rest.trim_ascii().is_empty() {
                return Mode::Quirks;
            }
            (public.to_ascii_lowercase(), system)
        } else if let Some((system, _)) = word("system").and_then(quoted) {
            (String::new(), Some(system))
        } else {
            return Mode::Quirks;
        };
        let late = |v: &str| ["frameset//", "transitional//"].iter().any(|k| public.strip_prefix(v).is_some_and(|p| p.starts_with(k)));
        if matches!(public.as_str(), "-//w3o//dtd w3 html strict 3.0//en//" | "-/w3c/dtd html 4.0 transitional/en" | "html")
            || system.is_some_and(|s| s.eq_ignore_ascii_case("http://www.ibm.com/data/dtd/v11/ibmxhtml1-transitional.dtd"))
            || OLD.iter().any(|o| public.starts_with(o))
        {
            return Mode::Quirks;
        }
        match (late("-//w3c//dtd html 4.01 "), system.is_none_or(str::is_empty)) {
            (true, true) => Mode::Quirks,
            (true, false) => Mode::Limited,
            _ if late("-//w3c//dtd xhtml 1.0 ") => Mode::Limited,
            _ => Mode::Standards,
        }
    }
}

/// The text in quotes at the start of `s`, and the rest.
fn quoted(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_ascii_start();
    let q = s.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    s[1..].split_once(q)
}

#[cfg(test)]
mod tests {
    use super::Mode::{self, *};

    #[test]
    fn the_identifiers_give_the_mode() {
        for (rest, want) in [
            ("", Standards),
            (" SYSTEM 'about:legacy-compat'", Standards),
            (" PUBLIC \"-//W3C//DTD HTML 4.01//EN\" \"http://www.w3.org/TR/html4/strict.dtd\"", Standards),
            (" PUBLIC \"-//W3C//DTD XHTML 1.0 Strict//EN\" \"x\"", Standards),
            (" PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\" \"x\"", Limited),
            (" public '-//W3C//DTD HTML 4.01 Transitional//EN' 'x'", Limited),
            (" PUBLIC \"-//W3C//DTD HTML 4.01 Transitional//EN\"", Quirks),
            (" PUBLIC \"-//W3C//DTD HTML 3.2 Final//EN\"", Quirks),
            (" PUBLIC \"-//IETF//DTD HTML//EN\"", Quirks),
            (" nonsense", Quirks),
        ] {
            assert_eq!(Mode::of("html", rest), want, "{rest}");
        }
        assert_eq!(Mode::of("", ""), Quirks);
    }
}
