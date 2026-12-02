//! Private failure manifests. Page and step data are reduced to fixed labels and counts.

use crate::run::{Report, private, private_dir};
use serde_json::{Value, json};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;

const LOG_LIMIT: usize = 16;
const TAPE_FILES: usize = 128;
const TAPE_BYTES: u64 = 16 << 20;

fn file(path: &Path) -> io::Result<File> {
    let mut opt = OpenOptions::new();
    private(&mut opt);
    opt.create_new(true).write(true).open(path)
}

fn tape(source: &Path, dest: &Path) -> io::Result<bool> {
    let mut files = Vec::new();
    let mut bytes = TAPE_BYTES;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let name = entry.file_name();
        let valid = name
            .to_str()
            .and_then(|n| n.split_once('.'))
            .is_some_and(|(hash, i)| {
                hash.len() == 16
                    && hash.bytes().all(|b| b.is_ascii_hexdigit())
                    && i.parse::<usize>().is_ok()
            });
        if !entry.file_type()?.is_file() || !valid || files.len() == TAPE_FILES {
            return Ok(false);
        }
        let len = entry.metadata()?.len();
        let Some(remaining) = bytes.checked_sub(len) else {
            return Ok(false);
        };
        bytes = remaining;
        files.push((entry, len));
    }
    if files.is_empty() {
        return Ok(false);
    }
    private_dir(dest)?;
    for (entry, len) in files {
        let mut input = File::open(entry.path())?.take(len + 1);
        let mut raw = Vec::new();
        input.read_to_end(&mut raw)?;
        if raw.len() as u64 != len || !raw.starts_with(b"BNT2") {
            return Ok(false);
        }
        file(&dest.join(entry.file_name()))?.write_all(&raw)?;
    }
    Ok(true)
}

pub fn write(
    dir: &Path,
    report: &Report,
    observation: Option<Value>,
    exportable_tape: Option<&Path>,
) -> io::Result<()> {
    let Some((line, failure, _)) = &report.failure else {
        return Ok(());
    };
    private_dir(dir)?;
    let replay = exportable_tape.map_or("omitted", |source| {
        let dest = dir.join("replay");
        match tape(source, &dest) {
            Ok(true) => "exported",
            _ => {
                let _ = fs::remove_dir_all(dest);
                "unavailable"
            }
        }
    });
    let action =
        report
            .steps
            .last()
            .map_or("unknown", |s| match s.text.split_whitespace().next() {
                Some(
                    v @ ("open" | "goto" | "reload" | "back" | "forward" | "click" | "type"
                    | "fill" | "press" | "scroll" | "hover" | "dblclick" | "drag" | "check" | "uncheck"
                    | "select" | "upload" | "expect" | "wait" | "shot" | "timeout" | "cookie"
                    | "save-state"),
                ) => v,
                _ => "unknown",
            });
    let logs: Vec<_> = report
        .logs
        .iter()
        .rev()
        .take(LOG_LIMIT)
        .rev()
        .map(|(line, log)| {
            let level = match log.level {
                level @ ("log" | "warn" | "error" | "exception" | "page" | "fetch" | "info"
                | "debug") => level,
                _ => "other",
            };
            json!({ "line": line, "level": level })
        })
        .collect();
    let kind = match failure.kind {
        kind @ ("cancelled" | "expect" | "page" | "not_found" | "duplicate" | "hidden"
        | "disabled" | "covered" | "detached" | "not_editable" | "no_focus") => kind,
        _ => "other",
    };
    let manifest = json!({
        "version": 1,
        "failure": { "line": line, "action": action, "kind": kind },
        "last_observation": observation,
        "logs": logs,
        "replay": replay,
    });
    writeln!(file(&dir.join("manifest.json"))?, "{manifest}")
}
