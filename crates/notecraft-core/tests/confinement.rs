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
    outside: PathBuf,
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
    Env { index: base.join("idx").join("index.db"), _tmp: tmp, root, outside, secret }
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

// ------------------------------------------------------------ archives and manifests: ids used as names

fn tar_entry(name: &str, body: &[u8]) -> Vec<u8> {
    let mut h = vec![0u8; 512];
    h[..name.len()].copy_from_slice(name.as_bytes());
    h[124..135].copy_from_slice(format!("{:011o}", body.len()).as_bytes());
    h[156] = b'0';
    h.extend_from_slice(body);
    h.resize(512 + body.len().div_ceil(512) * 512, 0);
    h
}

#[cfg(unix)]
#[test]
fn a_page_file_that_is_a_link_out_of_the_workspace_is_not_read() {
    let e = env();
    drop(e.open()); // creates the layout
    let target = e.outside.join("notes-of-someone-else.md");
    fs::write(&target, format!("---\nid: leak1\ntitle: Leak\n---\n\n{}\n", String::from_utf8_lossy(SECRET))).unwrap();
    std::os::unix::fs::symlink(&target, e.root.join("pages").join("leak.md")).unwrap();
    let ws = e.open();
    let shown = ws.pages.values().any(|p| p.blocks.iter().any(|b| b.text.contains("SECRET-OUTSIDE")));
    assert!(!shown, "a symbolic link in the synced folder made a file outside the workspace readable");
}

#[cfg(unix)]
#[test]
fn a_database_folder_that_is_a_link_out_of_the_workspace_is_never_written() {
    let e = env();
    let db_id;
    {
        let mut ws = e.open();
        db_id = ws.create_database(None, "Tasks").unwrap();
    }
    // move the real database outside, leave a link in its place (a synced folder can carry one)
    let dbs = e.root.join("databases");
    let dir = fs::read_dir(&dbs).unwrap().flatten().find(|d| d.path().is_dir()).unwrap().path();
    let elsewhere = e.outside.join("db");
    fs::rename(&dir, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &dir).unwrap();
    let before = {
        let mut v = Vec::new();
        walk(&elsewhere, &mut v);
        v.len()
    };
    let mut ws = e.open();
    let _ = ws.add_row(&db_id, None, "written where?");
    let mut after = Vec::new();
    walk(&elsewhere, &mut after);
    assert_eq!(after.len(), before, "a row was written outside the workspace through a linked folder: {after:?}");
}

#[cfg(unix)]
#[test]
fn restoring_a_snapshot_never_reads_through_a_linked_files_folder() {
    let e = env();
    let mut ws = e.open();
    let id = ws.create_page(None, "Doc").unwrap();
    let doc = DocId::Page(id);
    ws.blocks_mut(&doc).unwrap().push(Block::new(BlockKind::Paragraph, "mine"));
    ws.save(&doc).unwrap();
    let snap = ws.snapshot_docs(std::slice::from_ref(&doc), "test").unwrap().unwrap();
    let dir = ws.snapshot_dir().join(&snap);
    // the snapshot folder is a plain folder on disk: its `files` becomes a link to the user's home
    let home = e.outside.join("home");
    fs::create_dir_all(home.join("assets")).unwrap();
    fs::copy(&e.secret, home.join("assets/id_rsa.png")).unwrap();
    fs::remove_dir_all(dir.join("files")).unwrap();
    std::os::unix::fs::symlink(&home, dir.join("files")).unwrap();
    let mut info: serde_json::Value = serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    info["files"] = serde_json::json!(["assets/id_rsa.png"]);
    fs::write(dir.join("manifest.json"), serde_json::to_vec(&info).unwrap()).unwrap();
    let _ = ws.restore_snapshot(&snap);
    assert!(leaked_into(&e.root).is_empty(), "a restore copied a file from outside into the synced notes");
}

#[test]
fn a_joplin_archive_never_writes_outside_its_scratch_folder() {
    let e = env();
    let victim = tempfile::Builder::new().prefix("jexvictim").tempdir().unwrap();
    let target = victim.path().join("planted");
    let rid = target.display().to_string();
    assert!(!rid.contains('.'), "the test needs a path without dots: {rid}");
    let mut tar = Vec::new();
    tar.extend(tar_entry("n1.md", b"Note\n\nbody\n\nid: n1\nparent_id: \ntype_: 1"));
    tar.extend(tar_entry("r1.md", format!("x.txt\n\nid: {rid}\nfile_extension: txt\ntype_: 4").as_bytes()));
    tar.extend(tar_entry(&format!("resources/{rid}"), b"written by the archive"));
    tar.extend(vec![0u8; 1024]);
    let file = e.outside.join("evil.jex");
    fs::write(&file, tar).unwrap();
    let mut ws = e.open();
    let _ = notecraft_core::import_any::import_any(&mut ws, &file, None);
    assert!(!target.exists(), "the archive created {}", target.display());
}

#[test]
fn a_forged_snapshot_manifest_cannot_make_pruning_delete_a_folder_elsewhere() {
    let e = env();
    let ws = e.open();
    let victim = e.outside.join("Documents");
    fs::create_dir_all(&victim).unwrap();
    fs::write(victim.join("thesis.docx"), b"years of work").unwrap();
    let base = ws.snapshot_dir();
    for (dir, id) in
        [("20990101T000000", "20990101T000000".to_string()), ("20000101T000000", victim.display().to_string())]
    {
        fs::create_dir_all(base.join(dir)).unwrap();
        let info = serde_json::json!({"id": id, "time": "", "reason": "forged", "items": [], "files": []});
        fs::write(base.join(dir).join("manifest.json"), info.to_string()).unwrap();
    }
    ws.prune_snapshots(1);
    assert!(victim.join("thesis.docx").exists(), "pruning deleted a folder outside the snapshots");
}

#[test]
fn automatic_backups_never_remove_a_folder_named_by_a_forged_manifest() {
    let e = env();
    let ws = e.open();
    let victim = e.outside.join("Photos");
    fs::create_dir_all(&victim).unwrap();
    fs::write(victim.join("a.jpg"), b"jpg").unwrap();
    let base = ws.snapshot_dir();
    let now = jiff::Timestamp::now().to_string();
    for (dir, id) in
        [("20990101T000001", "20990101T000001".to_string()), ("20990101T000000", victim.display().to_string())]
    {
        fs::create_dir_all(base.join(dir).join("files")).unwrap();
        let info = serde_json::json!({"id": id, "time": now, "reason": notecraft_core::backup::AUTO_REASON, "items": [], "files": []});
        fs::write(base.join(dir).join("manifest.json"), info.to_string()).unwrap();
    }
    notecraft_core::backup::prune_auto(&base);
    assert!(victim.join("a.jpg").exists(), "the automatic backups removed a folder outside the snapshots");
    let listed: Vec<String> = notecraft_core::snapshot::list_snapshots_in(&base).into_iter().map(|i| i.id).collect();
    assert!(listed.iter().all(|id| !id.contains('/')), "a forged id is listed: {listed:?}");
}

// ------------------------------------------------------------ imports: hidden files and links in the export

#[test]
fn an_import_never_takes_hidden_files() {
    let e = env();
    let export = e._tmp.path().join("export");
    fs::create_dir_all(export.join(".ssh")).unwrap();
    fs::create_dir_all(export.join("img")).unwrap();
    fs::copy(&e.secret, export.join(".ssh/id_rsa.png")).unwrap();
    fs::copy(&e.secret, export.join("img/.env.png")).unwrap();
    fs::write(
        export.join("note.md"),
        "# Note\n\n![a](.ssh/id_rsa.png)\n\n![b](img/.env.png)\n\n[c](.ssh/id_rsa.png)\n",
    )
    .unwrap();
    fs::write(export.join("page.html"), "<p><img src=\".ssh/id_rsa.png\"><a href=\"img/.env.png\">x</a></p>").unwrap();
    let mut ws = e.open();
    let _ = notecraft_core::import_any::import_any(&mut ws, &export.join("note.md"), None);
    let _ = notecraft_core::import_any::import_any(&mut ws, &export.join("page.html"), None);
    let _ = notecraft_core::import_any::import_any(&mut ws, &export, None);
    assert!(leaked_into(&e.root).is_empty(), "a hidden file of the export was copied into the notes");
}

#[cfg(unix)]
#[test]
fn a_folder_import_does_not_follow_links() {
    use std::os::unix::fs::symlink;
    let e = env();
    let private = e.outside.join("Notes elsewhere");
    fs::create_dir_all(&private).unwrap();
    fs::write(private.join("diary.md"), format!("# Diary\n\n{}\n", String::from_utf8_lossy(SECRET))).unwrap();
    fs::write(private.join("diary.html"), format!("<h1>Diary</h1><p>{}</p>", String::from_utf8_lossy(SECRET))).unwrap();
    for (kind, page) in [("md", "# Index\n\nhello\n"), ("html", "<h1>Index</h1><p>hello</p>")] {
        let export = e._tmp.path().join(format!("export-{kind}"));
        fs::create_dir_all(&export).unwrap();
        fs::write(export.join(format!("index.{kind}")), page).unwrap();
        symlink(&private, export.join("linked")).unwrap();
        symlink(private.join(format!("diary.{kind}")), export.join(format!("diary.{kind}"))).unwrap();
        symlink(&e.secret, export.join("picture.png")).unwrap();
        let mut ws = e.open();
        let _ = notecraft_core::import_any::import_any(&mut ws, &export, None);
        let shown = ws.pages.values().any(|p| p.blocks.iter().any(|b| b.text.contains("SECRET-OUTSIDE")));
        assert!(!shown && leaked_into(&e.root).is_empty(), "a {kind} folder import followed a link");
    }
}

// ------------------------------------------------------------ synced folder: writes through a link

#[cfg(unix)]
#[test]
fn a_linked_page_folder_or_attachment_folder_is_never_written_through() {
    use std::os::unix::fs::symlink;
    let e = env();
    let parent;
    {
        let mut ws = e.open();
        parent = ws.create_page(None, "Parent").unwrap();
        ws.create_page(Some(&parent), "First child").unwrap();
    }
    // the folder of the parent's sub-pages becomes a link to somewhere else
    let mut folders = Vec::new();
    walk_dirs(&e.root.join("pages"), &mut folders);
    let folder = folders.into_iter().next().expect("a sub-page folder");
    let elsewhere = e.outside.join("pages-elsewhere");
    fs::rename(&folder, &elsewhere).unwrap();
    symlink(&elsewhere, &folder).unwrap();
    let assets_elsewhere = e.outside.join("assets-elsewhere");
    fs::create_dir_all(&assets_elsewhere).unwrap();
    fs::remove_dir_all(e.root.join("assets")).unwrap();
    symlink(&assets_elsewhere, e.root.join("assets")).unwrap();
    let count = |d: &Path| {
        let mut v = Vec::new();
        walk(d, &mut v);
        v.len()
    };
    let before = (count(&elsewhere), count(&assets_elsewhere));
    let mut ws = e.open();
    let _ = ws.create_page(Some(&parent), "Second child");
    let _ = ws.add_asset_bytes("x.png", b"png");
    assert_eq!((count(&elsewhere), count(&assets_elsewhere)), before, "a file was written through a link");
}

fn walk_dirs(p: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = fs::read_dir(p) {
        for e in rd.flatten() {
            if e.file_type().unwrap().is_dir() {
                out.push(e.path());
                walk_dirs(&e.path(), out);
            }
        }
    }
}
