//! Paths read from a file (an imported export, a page of the synced folder, a backup manifest) never
//! lead out of their folder: absolute paths, `..` and symbolic links are refused. Legitimate
//! imports, with pictures in sub-folders, keep working.
#![allow(clippy::unwrap_used)]

use notecraft_core::{blocks::Block, BlockKind, DocId, Workspace};
use std::fs;
use std::path::{Path, PathBuf};

const SECRET: &[u8] = b"SECRET-OUTSIDE-THE-WORKSPACE-7f3a";

fn walk(p: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = fs::read_dir(p) {
        for e in rd.flatten() {
            let path = e.path();
            let ft = e.file_type().unwrap();
            if ft.is_dir() {
                walk(&path, out);
            } else if ft.is_file() {
                out.push(path);
            }
        }
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// Files below `dir` that hold the secret.
fn leaked_into(dir: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    walk(dir, &mut all);
    all.into_iter().filter(|f| fs::read(f).is_ok_and(|b| contains(&b, SECRET))).collect()
}

struct Env {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    index: PathBuf,
    secret: PathBuf,
}

fn env() -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let root = base.join("notes");
    let outside = base.join("private");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&outside).unwrap();
    let secret = outside.join("secret.png");
    fs::write(&secret, SECRET).unwrap();
    Env { index: base.join("idx").join("index.db"), _tmp: tmp, root, secret }
}

impl Env {
    fn open(&self) -> Workspace {
        Workspace::open_at(&self.root, &self.index).unwrap()
    }
}

// ------------------------------------------------------------ imports: reads outside the export

#[test]
fn imported_markdown_cannot_pull_a_file_by_absolute_path() {
    let e = env();
    let export = e._tmp.path().join("export");
    fs::create_dir_all(&export).unwrap();
    fs::write(export.join("note.md"), format!("# Note\n\n![x]({})\n", e.secret.display())).unwrap();
    let mut ws = e.open();
    let _ = notecraft_core::import_any::import_any(&mut ws, &export.join("note.md"), None);
    assert!(leaked_into(&e.root).is_empty(), "a file outside the export was copied into the workspace");
}

#[test]
fn imported_markdown_cannot_pull_a_file_through_dot_dot() {
    let e = env();
    let export = e._tmp.path().join("export");
    fs::create_dir_all(&export).unwrap();
    fs::write(export.join("note.md"), "# Note\n\n![x](../private/secret.png)\n").unwrap();
    let mut ws = e.open();
    let _ = notecraft_core::import_any::import_any(&mut ws, &export.join("note.md"), None);
    assert!(leaked_into(&e.root).is_empty(), "../ in an image link copied a file from outside the export");
}

#[test]
fn a_zip_of_notes_cannot_pull_a_file_from_the_disk() {
    let e = env();
    let zp = e._tmp.path().join("export.zip");
    {
        use std::io::Write;
        let mut z = zip::ZipWriter::new(fs::File::create(&zp).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("Export/note.md", o).unwrap();
        write!(z, "# Note\n\n![x]({})\n", e.secret.display()).unwrap();
        z.finish().unwrap();
    }
    let mut ws = e.open();
    let _ = notecraft_core::import_any::import_any(&mut ws, &zp, None);
    assert!(leaked_into(&e.root).is_empty(), "a zip downloaded from the web copied a local file into the notes");
}

// ------------------------------------------------------------ pages: exports read outside the workspace

#[test]
fn exporting_a_page_never_embeds_a_file_from_outside_the_workspace() {
    let e = env();
    let mut ws = e.open();
    let id = ws.create_page(None, "Synced page").unwrap();
    let doc = DocId::Page(id);
    // what a page written by someone else in the synced folder can say
    let rel = format!("../{}", e.secret.strip_prefix(e._tmp.path().canonicalize().unwrap()).unwrap().display());
    ws.blocks_mut(&doc).unwrap().push(Block::new(BlockKind::Image { path: rel }, ""));
    ws.save(&doc).unwrap();
    let out = e._tmp.path().join("out");
    let file =
        notecraft_core::import_export::export_page_as(&ws, &doc, &out, notecraft_core::render::Format::Html, false)
            .unwrap();
    let html = fs::read_to_string(file).unwrap();
    let b64 = notecraft_core::render::base64(SECRET);
    assert!(!html.contains(&b64[..24]), "the HTML export embedded a file read from outside the workspace");
}

// ------------------------------------------------------------ backups next to the index

#[test]
fn a_backup_version_is_never_read_from_an_absolute_path() {
    let e = env();
    let ws = e.open();
    let base = ws.snapshot_dir();
    fs::create_dir_all(base.join("20260101T000000")).unwrap();
    let r = notecraft_core::backup::version_text(&base, "20260101T000000", e.secret.to_str().unwrap());
    assert!(r.is_err(), "version_text read a file outside the snapshots: {r:?}");
}

// ------------------------------------------------------------ legitimate imports keep working

#[test]
fn files_in_sub_folders_of_an_export_still_come_in() {
    let e = env();
    let export = e._tmp.path().join("export");
    fs::create_dir_all(export.join("img/sub")).unwrap();
    fs::write(export.join("img/sub/a.png"), b"PNG-A").unwrap();
    fs::write(export.join("img/b.png"), b"PNG-B").unwrap();
    fs::write(export.join("img/c.pdf"), b"PDF-C").unwrap();
    fs::write(export.join("note.md"), "# Note\n\n![a](img/sub/a.png)\n\nSee [the file](./img/c.pdf) here.\n").unwrap();
    fs::write(
        export.join("page.html"),
        "<html><body><h1>Web</h1><p><img src=\"img/b.png\"><img src=\"img/sub/a.png\">\
         <img src=\"data:image/png;base64,UE5HLUQ=\"></p></body></html>",
    )
    .unwrap();
    let mut ws = e.open();
    notecraft_core::import_any::import_any(&mut ws, &export.join("note.md"), None).unwrap();
    notecraft_core::import_any::import_any(&mut ws, &export.join("page.html"), None).unwrap();
    let mut files = Vec::new();
    walk(&e.root.join("assets"), &mut files);
    let contents: Vec<Vec<u8>> = files.iter().map(|f| fs::read(f).unwrap()).collect();
    for want in [&b"PNG-A"[..], b"PNG-B", b"PDF-C", b"PNG-D"] {
        assert!(contents.iter().any(|c| c == want), "{} missing from assets", String::from_utf8_lossy(want));
    }
    let linked: Vec<String> = ws
        .pages
        .values()
        .flat_map(|p| p.blocks.iter())
        .filter_map(|b| match &b.kind {
            BlockKind::Image { path } | BlockKind::File { path } => Some(path.clone()),
            _ => b.text.contains("assets/").then(|| b.text.clone()),
        })
        .collect();
    assert!(linked.len() >= 4 && linked.iter().all(|l| l.contains("assets/")), "{linked:?}");
}

// ------------------------------------------------------------ symbolic links

#[cfg(unix)]
#[test]
fn a_linked_file_is_neither_imported_nor_exported() {
    use std::os::unix::fs::symlink;
    let e = env();
    let export = e._tmp.path().join("export");
    fs::create_dir_all(export.join("img")).unwrap();
    symlink(&e.secret, export.join("img/link.png")).unwrap();
    symlink(e.secret.parent().unwrap(), export.join("linked")).unwrap();
    fs::write(
        export.join("note.md"),
        "# Note\n\n![a](img/link.png)\n\n![b](linked/secret.png)\n\n[c](linked/secret.png)\n",
    )
    .unwrap();
    fs::write(export.join("page.html"), "<p><img src=\"img/link.png\"><img src=\"linked/secret.png\"></p>").unwrap();
    let mut ws = e.open();
    let _ = notecraft_core::import_any::import_any(&mut ws, &export.join("note.md"), None);
    let _ = notecraft_core::import_any::import_any(&mut ws, &export.join("page.html"), None);
    assert!(leaked_into(&e.root).is_empty(), "a linked file was copied into the notes");

    // a link synced into the attachments of the workspace is not read by an export
    fs::create_dir_all(e.root.join("assets")).unwrap();
    symlink(&e.secret, e.root.join("assets/synced.png")).unwrap();
    let id = ws.create_page(None, "Synced").unwrap();
    let doc = DocId::Page(id);
    ws.blocks_mut(&doc).unwrap().push(Block::new(BlockKind::Image { path: "assets/synced.png".into() }, ""));
    let out = e._tmp.path().join("out");
    let file =
        notecraft_core::import_export::export_page_as(&ws, &doc, &out, notecraft_core::render::Format::Html, false)
            .unwrap();
    let html = fs::read_to_string(file).unwrap();
    assert!(!html.contains(&notecraft_core::render::base64(SECRET)[..24]), "the export read through a link");
}

#[test]
fn an_obsidian_note_in_a_folder_still_finds_the_attachments_of_the_vault() {
    let e = env();
    let v = e._tmp.path().join("Vault");
    fs::create_dir_all(v.join(".obsidian")).unwrap();
    fs::create_dir_all(v.join("attachments/2026")).unwrap();
    fs::create_dir_all(v.join("Notes/Deep")).unwrap();
    fs::write(v.join("attachments/2026/pic.png"), b"PNG-VAULT").unwrap();
    fs::write(v.join("attachments/doc.pdf"), b"PDF-VAULT").unwrap();
    fs::write(v.join("Notes/Deep/A.md"), "# A\n\n![[pic.png]]\n\n![[doc.pdf]]\n").unwrap();
    let mut ws = e.open();
    let (_, r) = notecraft_core::import_any::import_any(&mut ws, &v, None).unwrap();
    assert_eq!(r.assets, 2, "{:?}", r.notes);
    let mut files = Vec::new();
    walk(&e.root.join("assets"), &mut files);
    let contents: Vec<Vec<u8>> = files.iter().map(|f| fs::read(f).unwrap()).collect();
    assert!(contents.iter().any(|c| c == b"PNG-VAULT") && contents.iter().any(|c| c == b"PDF-VAULT"));
}
