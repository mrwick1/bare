//! The answers of `fontconfig`, kept in a file of the cache folder. The start of the library reads all of its settings (31 M instructions,
//! 5 ms). With the file, a process whose questions were asked before does not load the library.
//!
//! The file is text. The first line has the environment that the library reads. A line `=`, a time and a path is a folder or a file that the
//! answers come from, with the time of its last change. Each other line is a question, and after a tab the answer (nothing: no font).
//! When a time or the environment is not the same, a new file takes the place of the old one.

use bare_os::fontconfig::Found;
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The variables that change what the library answers.
const ENV: [&str; 17] = [
    "HOME", "LANG", "LC_ALL", "LC_CTYPE", "FC_LANG", "XDG_CONFIG_HOME", "XDG_CONFIG_DIRS", "XDG_DATA_HOME", "XDG_DATA_DIRS", "XDG_CACHE_HOME", "XDG_CURRENT_DESKTOP", "FONTCONFIG_FILE", "FONTCONFIG_PATH", "FONTCONFIG_SYSROOT",
    "FONTCONFIG_USE_MMAP", "FC_DEBUG", "SOURCE_DATE_EPOCH",
];

/// A file of this size takes no more lines, and the next process starts it again: pages choose the questions.
const FULL: usize = 64 << 10;

#[derive(Default)]
pub struct Answers {
    /// The file, until the first question opens it.
    path: Option<PathBuf>,
    text: String,
    /// Open to add lines. Another process can put a new file in its place. Then our lines go to the old one, and nobody reads them.
    file: Option<File>,
}

/// The time of the last change after 1970, or zero for a missing file.
fn changed(path: &Path) -> Duration {
    path.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).unwrap_or_default()
}

fn environment() -> String {
    format!("bare fonts 1 {:?}\n", ENV.map(std::env::var_os))
}

/// Folders and files that change the answers when they appear, and the list of the installed libraries.
fn others() -> impl Iterator<Item = PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    [".config/fontconfig", ".config/fontconfig/conf.d", ".fonts.conf", ".fonts.conf.d", ".fonts", ".local/share/fonts"].into_iter().map(move |f| home.join(f)).chain(["/etc/fonts", "/etc/ld.so.cache", "/usr/local/share/fonts"].map(PathBuf::from))
}

/// The lines before the answers, or `None` when a source changed after `start` or its path does not fit in a line.
fn head(sources: Vec<PathBuf>, start: Duration) -> Option<String> {
    let mut all: Vec<PathBuf> = sources.iter().filter(|p| p.is_file()).filter_map(|p| Some(p.parent()?.to_path_buf())).chain(others()).collect();
    all.extend(sources);
    all.sort_unstable();
    all.dedup();
    let mut out = environment();
    for p in all {
        let (time, name) = (changed(&p), p.to_str().filter(|n| !n.contains('\n'))?);
        if time >= start {
            return None;
        }
        let _ = writeln!(out, "={} {name}", time.as_nanos());
    }
    Some(out)
}

/// Are the environment and all sources of this file as they were?
fn holds(text: &str) -> bool {
    let same = |line: &str| line.split_once(' ').is_some_and(|(time, path)| time.parse() == Ok(changed(Path::new(path)).as_nanos()));
    text.len() < FULL && text.ends_with('\n') && text.strip_prefix(&environment()).is_some_and(|rest| rest.lines().map_while(|l| l.strip_prefix('=')).all(same))
}

/// The answer to `question` in the lines of `text`.
fn read(text: &str, question: &str) -> Option<Option<Found>> {
    let answer = text.lines().find_map(|l| l.strip_prefix(question)?.strip_prefix('\t'))?;
    if answer.is_empty() {
        return Some(None);
    }
    let mut parts = answer.splitn(4, ' ');
    let (index, weight, italic) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    Some(Some(Found { path: parts.next()?.into(), index, weight, italic }))
}

impl Answers {
    pub fn at(path: Option<PathBuf>) -> Answers {
        Answers { path, ..Answers::default() }
    }

    /// The kept answer to `question`, or the one of `ask`, which is then kept.
    pub fn get(&mut self, question: &str, sources: impl FnOnce() -> Option<Vec<PathBuf>>, ask: impl FnOnce() -> Option<Found>) -> Option<Found> {
        if let Some(path) = self.path.take() {
            self.open(&path, sources);
        }
        if let Some(known) = read(&self.text, question) {
            return known;
        }
        let found = ask();
        if let Some(file) = &mut self.file
            && self.text.len() < FULL
            && !question.contains(char::is_control)
        {
            let answer = match &found {
                None => String::new(),
                Some(f) => match f.path.to_str().filter(|p| !p.contains('\n')) {
                    Some(p) => format!("{} {} {} {p}", f.index, f.weight, f.italic),
                    None => return found,
                },
            };
            // One write for each line: processes that add at the same time do not mix their lines.
            let line = format!("{question}\t{answer}\n");
            let _ = file.write_all(line.as_bytes());
            self.text.push_str(&line);
        }
        found
    }

    fn open(&mut self, path: &Path, sources: impl FnOnce() -> Option<Vec<PathBuf>>) {
        self.text = std::fs::read_to_string(path).unwrap_or_default();
        if holds(&self.text) {
            self.file = OpenOptions::new().append(true).open(path).ok();
            return;
        }
        self.text.clear();
        let Ok(start) = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH) else { return };
        let Some(head) = sources().and_then(|s| head(s, start)) else { return };
        let _ = path.parent().map(std::fs::create_dir_all);
        let new = path.with_extension(format!("{}.new", std::process::id()));
        self.file = OpenOptions::new().append(true).create_new(true).open(&new).ok().filter(|mut f| f.write_all(head.as_bytes()).is_ok());
        if std::fs::rename(&new, path).is_err() {
            let _ = std::fs::remove_file(&new);
            self.file = None;
        }
    }
}

#[cfg(test)]
#[path = "font_answers_tests.rs"]
mod tests;
