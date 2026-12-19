//! The network guard only protects if nothing can connect around it. This test reads the source of every
//! other crate and fails when one builds its own HTTP agent, opens a socket, or depends on an HTTP library.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};

fn files(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, ext, out);
        } else if p.extension().is_some_and(|x| x == ext) {
            out.push(p);
        }
    }
}

fn other_crates() -> Vec<PathBuf> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    fs::read_dir(&crates)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && p.file_name().is_some_and(|n| n != "notecraft-net"))
        .collect()
}

#[test]
fn no_other_crate_opens_a_connection() {
    // what only `notecraft_net::Client` may do
    let forbidden = [
        "Agent::config_builder",
        "ureq::Agent::new",
        "ureq::agent(",
        "ureq::get(",
        "ureq::post(",
        "ureq::put(",
        "ureq::delete(",
        "TcpStream::connect",
        "UdpSocket::bind",
        "reqwest::",
        "hyper::Client",
        "isahc::",
        "attohttpc::",
    ];
    let mut wrong = Vec::new();
    for krate in other_crates() {
        let mut sources = Vec::new();
        files(&krate.join("src"), "rs", &mut sources);
        files(&krate.join("examples"), "rs", &mut sources);
        files(&krate.join("tests"), "rs", &mut sources);
        for f in sources {
            let text = fs::read_to_string(&f).unwrap_or_default();
            for (n, line) in text.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                if let Some(bad) = forbidden.iter().find(|b| code.contains(**b)) {
                    wrong.push(format!("{}:{}: {bad}", f.display(), n + 1));
                }
            }
        }
        let manifest = fs::read_to_string(krate.join("Cargo.toml")).unwrap_or_default();
        for lib in ["ureq", "reqwest", "hyper", "isahc", "attohttpc", "curl", "surf", "minreq"] {
            if manifest.lines().any(|l| {
                l.trim_start().starts_with(&format!("{lib} =")) || l.trim_start().starts_with(&format!("{lib}."))
            }) {
                wrong.push(format!("{}: depends on {lib}", krate.join("Cargo.toml").display()));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "these places bypass the network guard (use notecraft_net::Client with a Purpose):\n{}",
        wrong.join("\n")
    );
}

#[test]
fn a_refused_address_never_gets_a_request() {
    use notecraft_net::{Client, Purpose};
    // a model download may only go to Hugging Face: any other host is refused before a request exists
    let client = Client::new(Purpose::ModelDownload, |b| b);
    assert!(client.get("https://example.com/model.bin").is_err());
    assert!(client.post("https://example.com/model.bin").is_err());
    assert!(client.delete("https://example.com/model.bin").is_err());
    assert!(client.put("https://example.com/model.bin").is_err());
    // the guard knows the purpose of its client
    assert_eq!(client.purpose(), Purpose::ModelDownload);
}
