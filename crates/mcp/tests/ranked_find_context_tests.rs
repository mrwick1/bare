#[path = "../../drive/tests/common/mod.rs"]
mod common;

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

#[test]
fn ranked_find_uses_product_and_section_context() {
    let url = common::serve_route(|_, _, _, _| {
        (
            200,
            "text/html",
            br##"<!doctype html>
<article><h2>First book</h2><form><button>Add to basket</button></form></article>
<article><h2>Soumission</h2><form><button>Add to basket</button></form></article>
<h2>Overview <a href="#overview" title="Edit section: Overview">edit</a></h2>
<h2>History <a href="#history" title="Edit section: History">edit</a></h2>"##
                .to_vec(),
        )
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_bare-mcp"))
        .env_remove("BARE_RANK_MODEL")
        .env_remove("BARE_RANK_FEEDBACK")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut call = |id, name, arguments: Value| {
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc":"2.0","id":id,"method":"tools/call",
            "params":{"name":name,"arguments":arguments}})
        )
        .unwrap();
        let mut reply = String::new();
        stdout.read_line(&mut reply).unwrap();
        let value: Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(value["id"], id);
        value["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    call(1, "open", json!({"url":url, "timeout_ms":1000}));
    let book = call(
        2,
        "find",
        json!({"role":"button","name":"Add to basket","query":"Add Soumission to basket"}),
    );
    let edit = call(
        3,
        "find",
        json!({"role":"link","name":"edit","query":"Edit the History section"}),
    );
    drop(stdin);
    child.wait().unwrap();
    assert!(
        book.lines().nth(1).unwrap().contains("Soumission"),
        "{book}"
    );
    assert!(
        edit.lines().nth(1).unwrap().contains("href=#history"),
        "{edit}"
    );
}
