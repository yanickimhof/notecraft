//! Hostile input: the importers, parsers and renderers must never panic, hang or write outside
//! their folder, whatever a stranger's file contains. Inputs are mutated with a fixed seed so a
//! failure can be replayed.
#![allow(clippy::unwrap_used)]

use notecraft_core::{
    blocks, formula, frontmatter, import_csv, import_zip, page::Page, publish_html, render, Workspace,
};
use std::fs;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const SEEDS: &[&str] = &[
    "# Title\n\nSome **bold** and *italic* and `code` and [link](https://example.com) and [[Wiki]].\n\n- one\n  - two\n1. a\n2. b\n\n> quote\n\n```rust\nfn main() {}\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n- [ ] todo\n- [x] done\n\n![cap](img.png)<!--w:50:l-->\n\n$$x^2$$\n\n<!--c:red-->\n",
    "---\ntitle: Hi\nid: abc\nparent: x\n---\nBody [x](javascript:alert(1))\n",
    "<p>Hello <b>w</b><script>alert(1)</script><img src=x onerror=alert(1)><a href=\"javascript:alert(1)\">x</a></p><table><tr><td>1</td></tr></table>",
    "a,b,c\n1,2,3\n\"q\"\"uote\",\"multi\nline\",x\n",
    "{=SUM(1,2)} IF(1,2,3) prop(\"a\") + 1 * (2 - 3) / 0",
];

fn mutate(rng: &mut Rng, s: &str) -> String {
    let mut b: Vec<u8> = s.as_bytes().to_vec();
    for _ in 0..1 + rng.below(8) {
        if b.is_empty() {
            b.push(b'x');
        }
        match rng.below(6) {
            0 => {
                let i = rng.below(b.len());
                b[i] = rng.next() as u8;
            }
            1 => {
                let i = rng.below(b.len());
                b.remove(i);
            }
            2 => {
                let i = rng.below(b.len());
                let c = b"<>[]()`*_~|#!\\\n\"'&;{}$-".to_vec();
                b.insert(i, c[rng.below(c.len())]);
            }
            3 => {
                let i = rng.below(b.len());
                let j = (i + rng.below(40)).min(b.len());
                let chunk = b[i..j].to_vec();
                for _ in 0..1 + rng.below(30) {
                    b.splice(i..i, chunk.clone());
                }
            }
            4 => b.truncate(rng.below(b.len() + 1)),
            _ => {
                let i = rng.below(b.len() + 1);
                b.splice(i..i, "\u{202e}\u{0}\u{feff}é🙂".bytes());
            }
        }
    }
    String::from_utf8_lossy(&b).into_owned()
}

fn no_panic(label: &str, input: &str, f: impl FnOnce()) {
    if catch_unwind(AssertUnwindSafe(f)).is_err() {
        let n = input.len().min(300);
        panic!("{label} panicked on input: {:?}", &input.as_bytes()[..n]);
    }
}

#[test]
fn parsers_and_renderers_survive_mutated_input() {
    let mut rng = Rng(0x9e3779b97f4a7c15);
    for round in 0..4000 {
        let seed = SEEDS[round % SEEDS.len()];
        let s = mutate(&mut rng, seed);
        no_panic("from_markdown", &s, || {
            let bl = blocks::from_markdown(&s);
            let md = blocks::to_markdown(&bl);
            let _ = blocks::from_markdown(&md);
            let none = |_: &str| None;
            let _ = render::to_html("t", &bl, &none);
            let _ = render::html_body(&bl, &none);
            let _ = render::to_eml("t", &bl, &none);
        });
        no_panic("Page::parse", &s, || {
            let _ = Page::parse(&s, "fallback");
        });
        no_panic("frontmatter", &s, || {
            let (_, _) = frontmatter::split(&s);
        });
        no_panic("csv", &s, || {
            let _ = import_csv::parse_csv(&s);
            let _ = import_csv::parse_date(&s);
        });
        no_panic("formula", &s, || {
            let _ = formula::check(&s);
        });
        no_panic("rich markdown", &s, || {
            let _ = notecraft_core::import_rich_md::convert(&s);
            let _ = notecraft_core::import_html::clipboard_html_to_markdown(&s);
        });
    }
}

#[test]
fn pathological_shapes_finish_quickly() {
    let start = std::time::Instant::now();
    let deep_quote = ">".repeat(5000) + " x";
    let deep_list: String = (0..3000).map(|i| format!("{}- x\n", "  ".repeat(i % 60))).collect();
    let deep_html = "<div>".repeat(20000) + "x";
    let many_brackets = "[".repeat(20000) + &"]".repeat(20000);
    let emphasis = "*a ".repeat(20000);
    let backticks = "`".repeat(50000);
    let wide_table = format!("|{}|\n|{}|\n", "a|".repeat(5000), "-|".repeat(5000));
    let big_cell_csv = format!("a,b\n\"{}\",2\n", "x".repeat(5_000_000));
    for (n, s) in [&deep_quote, &deep_list, &deep_html, &many_brackets, &emphasis, &backticks, &wide_table]
        .into_iter()
        .enumerate()
    {
        eprintln!("shape {n}: parse");
        let bl = blocks::from_markdown(s);
        eprintln!("shape {n}: render");
        let _ = blocks::to_markdown(&bl);
        let none = |_: &str| None;
        let _ = render::to_html("t", &bl, &none);
        eprintln!("shape {n}: html import");
        let _ = notecraft_core::import_html::clipboard_html_to_markdown(s);
    }
    let _ = import_csv::parse_csv(&big_cell_csv);
    let deep_formula = "(".repeat(5000) + "1" + &")".repeat(5000);
    let _ = formula::check(&deep_formula);
    assert!(start.elapsed().as_secs() < 60, "pathological input took {:?}", start.elapsed());
}

#[test]
fn published_links_never_carry_script_schemes() {
    for bad in [
        "javascript:alert(1)",
        " JaVaScRiPt:alert(1)",
        "java\tscript:alert(1)",
        "vbscript:x",
        "data:text/html;base64,PHNjcmlwdD4=",
        "file:///etc/passwd",
        "//evil.example/x",
        "\u{0}javascript:alert(1)",
    ] {
        let got = publish_html::safe_url(bad);
        assert!(got.is_none(), "accepted {bad:?} as {got:?}");
    }
    for good in ["https://a.b/c?d=e#f", "http://a.b", "mailto:a@b.c", "#section"] {
        assert!(publish_html::safe_url(good).is_some(), "refused {good:?}");
    }
}

#[test]
fn rendered_html_has_no_live_script() {
    let md = "<script>alert(1)</script>\n\n[x](javascript:alert(1))\n\n![i](x\" onerror=\"alert(1))\n\n<img src=x onerror=alert(1)>\n\n`</script><script>`\n\n# <b onmouseover=alert(1)>h\n\n| <i onclick=1> | b |\n|--|--|\n| x | y |\n";
    let bl = blocks::from_markdown(md);
    let none = |_: &str| None;
    for html in [render::to_html("<script>t</script>", &bl, &none), render::html_body(&bl, &none)] {
        let low = html.to_ascii_lowercase();
        assert!(!low.contains("<script>alert"), "live script in output");
        assert!(!low.contains("<img src=x onerror"), "raw img handler in output");
        assert!(!low.contains("href=\"javascript:"), "javascript link in output");
        assert!(!low.contains("<b onmouseover"), "raw handler in heading");
    }
}

fn make_zip(path: &Path, files: &[(&str, &[u8])]) {
    use std::io::Write;
    let f = fs::File::create(path).unwrap();
    let mut z = zip::ZipWriter::new(f);
    let opts = zip::write::SimpleFileOptions::default();
    for (n, d) in files {
        z.start_file(*n, opts).unwrap();
        z.write_all(d).unwrap();
    }
    z.finish().unwrap();
}

#[test]
fn zip_slip_and_absolute_paths_stay_inside_the_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let zp = tmp.path().join("evil.zip");
    make_zip(
        &zp,
        &[
            ("../escaped.txt", b"x"),
            ("../../escaped2.txt", b"x"),
            ("/abs/escaped3.txt", b"x"),
            ("a/../../escaped4.txt", b"x"),
            ("..\\escaped5.txt", b"x"),
            ("ok/fine.md", b"# ok"),
        ],
    );
    let dest = tmp.path().join("out");
    fs::create_dir_all(&dest).unwrap();
    let _ = import_zip::extract_zip(&zp, &dest);
    for name in ["escaped.txt", "escaped2.txt", "escaped3.txt", "escaped4.txt", "escaped5.txt"] {
        assert!(!tmp.path().join(name).exists(), "{name} escaped next to the zip");
        assert!(!tmp.path().parent().unwrap().join(name).exists(), "{name} escaped above the folder");
    }
    assert!(!Path::new("/abs/escaped3.txt").exists());
}

#[test]
fn a_zip_bomb_is_refused_or_bounded() {
    let tmp = tempfile::tempdir().unwrap();
    let zp = tmp.path().join("bomb.zip");
    let zeros = vec![0u8; 64 * 1024 * 1024];
    make_zip(&zp, &[("a.bin", &zeros), ("b.bin", &zeros)]);
    let dest = tmp.path().join("out");
    fs::create_dir_all(&dest).unwrap();
    // 128 MiB of zeros is small enough to accept; the point is that it neither hangs nor panics.
    let start = std::time::Instant::now();
    let _ = import_zip::extract_zip(&zp, &dest);
    assert!(start.elapsed().as_secs() < 60);
}

#[test]
fn damaged_files_of_every_importer_are_refused_without_panicking() {
    let tmp = tempfile::tempdir().unwrap();
    let mut rng = Rng(42);
    let docx_like = {
        let p = tmp.path().join("seed.docx");
        make_zip(
            &p,
            &[
                (
                    "word/document.xml",
                    b"<w:document xmlns:w=\"x\"><w:body><w:p><w:r><w:t>hi</w:t></w:r></w:p></w:body></w:document>",
                ),
                ("[Content_Types].xml", b"<Types/>"),
            ],
        );
        fs::read(p).unwrap()
    };
    let enex = b"<?xml version=\"1.0\"?><en-export><note><title>t</title><content><![CDATA[<en-note>hi<en-media hash=\"zz\"/></en-note>]]></content></note></en-export>".to_vec();
    let html = b"<html><body><h1>t</h1><p>x<img src=\"../../../etc/passwd\"></p></body></html>".to_vec();
    let jex_like = docx_like.clone();
    let seeds: Vec<(&str, Vec<u8>)> = vec![
        ("a.docx", docx_like),
        ("a.enex", enex),
        ("a.html", html),
        ("a.csv", b"a,b\n1,2\n".to_vec()),
        ("a.md", b"# t\ntext".to_vec()),
        ("a.jex", jex_like),
        ("a.zip", vec![0x50, 0x4b, 3, 4, 0, 0]),
    ];
    for round in 0..150 {
        let (name, bytes) = &seeds[round % seeds.len()];
        let mut b = bytes.clone();
        for _ in 0..1 + rng.below(6) {
            if b.is_empty() {
                break;
            }
            let i = rng.below(b.len());
            match rng.below(3) {
                0 => b[i] = rng.next() as u8,
                1 => {
                    b.remove(i);
                }
                _ => b.truncate(i),
            }
        }
        let root = tempfile::tempdir().unwrap();
        let ws_dir = root.path().join("ws");
        fs::create_dir_all(&ws_dir).unwrap();
        let file = root.path().join(name);
        fs::write(&file, &b).unwrap();
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            if let Ok(mut ws) = Workspace::open_at(&ws_dir, root.path().join("index.db")) {
                let _ = notecraft_core::import_any::import_any(&mut ws, &file, None);
            }
        }));
        assert!(outcome.is_ok(), "importer panicked on damaged {name} (round {round})");
        for entry in walk(root.path()) {
            assert!(entry.starts_with(root.path()), "file written outside its folder: {entry:?}");
        }
    }
}

fn walk(p: &Path) -> Vec<std::path::PathBuf> {
    let mut v = vec![];
    if let Ok(rd) = fs::read_dir(p) {
        for e in rd.flatten() {
            let path = e.path();
            v.push(path.clone());
            if path.is_dir() {
                v.extend(walk(&path));
            }
        }
    }
    v
}
