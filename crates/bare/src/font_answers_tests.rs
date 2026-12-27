use super::*;

/// A folder that stands for a folder of fonts, with the file of the answers next to it.
struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Place {
        let dir = std::env::temp_dir().join(format!("bare-font-answers-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("fonts")).unwrap();
        let place = Place(dir);
        place.touch(1000);
        place
    }

    /// The folder of fonts changed at this second.
    fn touch(&self, at: u64) {
        File::open(self.0.join("fonts")).unwrap().set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(at)).unwrap();
    }

    /// The answer of a new process, and whether it asked the library, which knows `font`.
    fn ask(&self, question: &str, font: Option<Found>) -> (Option<Found>, bool) {
        let mut asked = false;
        let found = Answers::at(Some(self.0.join("cache/fonts.txt"))).get(question, || Some(vec![self.0.join("fonts")]), || {
            asked = true;
            font
        });
        (found, asked)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn font(path: &str) -> Option<Found> {
    Some(Found { path: path.into(), index: 2, weight: 700.0, italic: true })
}

#[test]
fn the_next_process_does_not_ask_again() {
    let place = Place::new("again");
    assert_eq!(place.ask("family 400 100 false arial", font("/f/A b.ttc")), (font("/f/A b.ttc"), true));
    assert_eq!(place.ask("family 400 100 false nothing", None), (None, true));
    assert_eq!(place.ask("family 400 100 false arial", None), (font("/f/A b.ttc"), false));
    assert_eq!(place.ask("family 400 100 false nothing", font("/f/x")), (None, false));
    // The start of another question is not its answer.
    assert_eq!(place.ask("family 400 100 false aria", None), (None, true));
}

#[test]
fn a_change_of_the_fonts_drops_the_answers() {
    let place = Place::new("change");
    place.ask("name A", None);
    place.touch(2000);
    assert_eq!(place.ask("name A", font("/f/a")), (font("/f/a"), true));
    assert_eq!(place.ask("name A", None), (font("/f/a"), false));
}

#[test]
fn a_page_cannot_write_a_line() {
    let place = Place::new("line");
    place.ask("name x\nname Arial\t0 400 false /f/bad", None);
    assert_eq!(place.ask("name Arial", None), (None, true));
}

#[test]
fn a_change_while_the_library_starts_keeps_no_file() {
    let place = Place::new("race");
    place.touch(1 << 33);
    place.ask("name A", None);
    assert_eq!(place.ask("name A", font("/f/a")), (font("/f/a"), true));
}

#[test]
fn a_broken_file_starts_again() {
    let place = Place::new("broken");
    place.ask("name A", None);
    let file = place.0.join("cache/fonts.txt");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, &text[..text.len() - 1]).unwrap();
    assert_eq!(place.ask("name A", font("/f/a")), (font("/f/a"), true));
}
