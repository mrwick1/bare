//! The system colors (CSS Color 4, section 6.2 and appendix A): `Canvas`, `ButtonText`, `GrayText`. Many of them have another value in a dark scheme, so
//! each one is read as a `light-dark()` of the two. Only a declaration that did not parse asks here: other declarations pay nothing.

/// The name in lowercase, and the color in a light and in a dark scheme, from Chrome 159 on Linux.
const COLORS: [(&str, &str, &str); 44] = [
    ("-webkit-activelink", "#ff0000", "#ff9e9e"),
    ("-webkit-link", "#0000ee", "#9e9eff"),
    ("accentcolor", "#0075ff", "#0075ff"),
    ("accentcolortext", "#ffffff", "#ffffff"),
    ("activeborder", "#000000", "#ffffff"),
    ("activecaption", "#ffffff", "#121212"),
    ("activetext", "#ff0000", "#ff0000"),
    ("appworkspace", "#ffffff", "#121212"),
    ("background", "#ffffff", "#121212"),
    ("buttonborder", "#000000", "#ffffff"),
    ("buttonface", "#efefef", "#6b6b6b"),
    ("buttonhighlight", "#efefef", "#6b6b6b"),
    ("buttonshadow", "#efefef", "#6b6b6b"),
    ("buttontext", "#000000", "#ffffff"),
    ("canvas", "#ffffff", "#121212"),
    ("canvastext", "#000000", "#ffffff"),
    ("captiontext", "#000000", "#ffffff"),
    ("field", "#ffffff", "#3b3b3b"),
    ("fieldtext", "#000000", "#ffffff"),
    ("graytext", "#808080", "#808080"),
    ("highlight", "#0041c6cc", "#0041c6cc"),
    ("highlighttext", "#ffffff", "#ffffff"),
    ("inactiveborder", "#000000", "#ffffff"),
    ("inactivecaption", "#ffffff", "#121212"),
    ("inactivecaptiontext", "#808080", "#808080"),
    ("infobackground", "#ffffff", "#121212"),
    ("infotext", "#000000", "#ffffff"),
    ("linktext", "#0000ee", "#9e9eff"),
    ("mark", "#ffff00", "#ffff00"),
    ("marktext", "#000000", "#000000"),
    ("menu", "#ffffff", "#121212"),
    ("menutext", "#000000", "#ffffff"),
    ("scrollbar", "#ffffff", "#121212"),
    ("selecteditem", "#1967d2", "#99c8ff"),
    ("selecteditemtext", "#ffffff", "#3b3b3b"),
    ("threeddarkshadow", "#000000", "#ffffff"),
    ("threedface", "#efefef", "#6b6b6b"),
    ("threedhighlight", "#000000", "#ffffff"),
    ("threedlightshadow", "#000000", "#ffffff"),
    ("threedshadow", "#000000", "#ffffff"),
    ("visitedtext", "#551a8b", "#d0adf0"),
    ("window", "#ffffff", "#121212"),
    ("windowframe", "#000000", "#ffffff"),
    ("windowtext", "#000000", "#ffffff"),
];

/// How long the names that start with this byte are: one bit for each length. Almost every other word ends here.
const LENGTHS: [u32; 128] = {
    let (mut out, mut i) = ([0; 128], 0);
    while i < COLORS.len() {
        let name = COLORS[i].0.as_bytes();
        out[name[0] as usize] |= 1 << name.len();
        i += 1;
    }
    out
};

/// `text` with each system color replaced, or `None` when it has none.
#[cold]
#[inline(never)]
pub fn replace(text: &str) -> Option<String> {
    let ident = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'\\') || c >= 128;
    let bytes = text.as_bytes();
    // `done`: the end of the text that is in `out`.
    let (mut out, mut done, mut at) = (String::new(), 0, 0);
    while at < bytes.len() {
        let start = at;
        while at < bytes.len() && ident(bytes[at]) {
            at += 1;
        }
        // Not a hash (`#field`), a function (`menu(`) or the text of a string.
        if at > start
            && !(start > 0 && matches!(bytes[start - 1], b'#' | b'"' | b'\'' | b'.' | b'@'))
            && bytes.get(at) != Some(&b'(')
            && let Some(&(_, light, dark)) = color(&bytes[start..at])
        {
            out.push_str(&text[done..start]);
            match light == dark {
                true => out.push_str(light),
                false => out.push_str(&format!("light-dark({light},{dark})")),
            }
            done = at;
        }
        at += 1;
    }
    out.push_str(if done > 0 { &text[done..] } else { "" });
    (done > 0).then_some(out)
}

fn color(word: &[u8]) -> Option<&'static (&'static str, &'static str, &'static str)> {
    let mut low = [0; 24];
    let low = low.get_mut(..word.len()).filter(|_| LENGTHS[usize::from(word[0] | 32) & 127] >> word.len() & 1 == 1)?;
    low.copy_from_slice(word);
    low.make_ascii_lowercase();
    COLORS.binary_search_by(|c| c.0.as_bytes().cmp(low)).ok().map(|i| &COLORS[i])
}

#[cfg(test)]
mod tests {
    use super::replace;

    #[test]
    fn a_system_color_is_its_light_and_dark_value() {
        assert_eq!(replace("1px solid GrayText").unwrap(), "1px solid #808080");
        assert_eq!(replace("1px Mark é, CANVAS").unwrap(), "1px #ffff00 é, light-dark(#ffffff,#121212)");
        assert_eq!(replace("canvasText").unwrap(), "light-dark(#000000,#ffffff)");
        for no in ["red", "#field", "\"menu\"", "menus", "x-menu", "menu(1)"] {
            assert_eq!(replace(no), None, "{no}");
        }
    }
}
