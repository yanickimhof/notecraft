//! Limits on what an imported file may cost: an archive or a Word file cannot fill the disk, a
//! page header cannot blow up memory, and an encrypted page leaves no plain copy behind. Large
//! legitimate exports still come in.
#![allow(clippy::unwrap_used)]

use notecraft_core::{blocks::Block, BlockKind, DocId, Workspace};
use std::fs;
use std::path::{Path, PathBuf};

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

struct Env {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    index: PathBuf,
    outside: PathBuf,
}

fn env() -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let root = base.join("notes");
    let outside = base.join("private");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&outside).unwrap();
    Env { index: base.join("idx").join("index.db"), _tmp: tmp, root, outside }
}

impl Env {
    fn open(&self) -> Workspace {
        Workspace::open_at(&self.root, &self.index).unwrap()
    }
}

/// A zip of `files` (name, bytes), deflated or stored.
fn make_zip(path: &Path, files: &[(&str, &[u8])], deflate: bool) {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
    let method = if deflate { zip::CompressionMethod::Deflated } else { zip::CompressionMethod::Stored };
    let o = zip::write::SimpleFileOptions::default().compression_method(method).large_file(true);
    for (name, bytes) in files {
        z.start_file(*name, o).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap();
}

fn unpacked_size(dir: &Path) -> u64 {
    let mut files = Vec::new();
    walk(dir, &mut files);
    files.iter().map(|f| fs::metadata(f).unwrap().len()).sum()
}

/// What the budget allows for a zip of `packed` bytes.
fn allowed(packed: u64) -> u64 {
    use notecraft_core::import_zip::{MAX_RATIO, RATIO_SLACK};
    packed * MAX_RATIO + RATIO_SLACK
}

#[test]
fn a_highly_compressed_zip_is_refused_before_filling_the_disk() {
    // 1 GiB of zeros packs into about 1 MiB (a ratio of about 1000:1)
    let tmp = tempfile::tempdir().unwrap();
    let zp = tmp.path().join("bomb.zip");
    {
        use std::io::Write;
        let mut z = zip::ZipWriter::new(fs::File::create(&zp).unwrap());
        let o = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .large_file(true);
        z.start_file("a.bin", o).unwrap();
        let chunk = vec![0u8; 1 << 20];
        for _ in 0..1024 {
            z.write_all(&chunk).unwrap();
        }
        z.finish().unwrap();
    }
    let packed = fs::metadata(&zp).unwrap().len();
    let out = tmp.path().join("out");
    fs::create_dir_all(&out).unwrap();
    let r = notecraft_core::import_zip::extract_zip(&zp, &out);
    let unpacked = unpacked_size(&out);
    assert!(r.is_err(), "a {packed}-byte zip of 1 GiB was accepted");
    assert!(unpacked <= allowed(packed), "{unpacked} bytes left on disk");
}

#[test]
fn zips_inside_a_zip_share_one_budget() {
    // three parts, each fine on its own (40 MiB of zeros, a few KiB packed), stored in an outer zip:
    // together they are far more than the outer file may unpack to
    let tmp = tempfile::tempdir().unwrap();
    let zeros = vec![0u8; 40 << 20];
    let mut parts = Vec::new();
    for n in 1..=3 {
        let p = tmp.path().join(format!("Export-Part-{n}.zip"));
        make_zip(&p, &[(&format!("part{n}/a.bin"), &zeros)], true);
        parts.push((format!("Export-Part-{n}.zip"), fs::read(&p).unwrap()));
    }
    let outer = tmp.path().join("export.zip");
    let files: Vec<(&str, &[u8])> = parts.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    make_zip(&outer, &files, false);
    let packed = fs::metadata(&outer).unwrap().len();
    assert!(allowed(packed) < 120 << 20, "the test needs parts that are too big together");
    let out = tmp.path().join("out");
    fs::create_dir_all(&out).unwrap();
    let r = notecraft_core::import_zip::extract_zip(&outer, &out);
    assert!(r.is_err(), "the parts were unpacked with a budget each");
    assert!(unpacked_size(&out) <= allowed(packed));
}

/// Bytes that do not compress, like a photo or a PDF.
fn noise(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

#[test]
fn a_large_legitimate_export_still_comes_in() {
    // two parts inside a zip, as big services split them: photos and PDFs that do not compress,
    // and pages of text that compress the way real Markdown does
    let tmp = tempfile::tempdir().unwrap();
    let text: String =
        (0..20_000).map(|i| format!("- [ ] item {i}: buy milk, call Anna about the {} report\n", i % 37)).collect();
    let mut parts = Vec::new();
    for n in 1..=2u64 {
        let p = tmp.path().join(format!("Notes-Part-{n}.zip"));
        let photo = noise(24 << 20, n);
        let pdf = noise(8 << 20, n + 10);
        let page = format!("# Page {n}\n\n![photo](photo{n}.jpg)\n\n{text}");
        make_zip(
            &p,
            &[
                (&format!("Notes/Page {n}.md"), page.as_bytes()),
                (&format!("Notes/photo{n}.jpg"), &photo),
                (&format!("Notes/doc{n}.pdf"), &pdf),
                (&format!("Notes/log{n}.txt"), &vec![b'='; 8 << 20]),
            ],
            true,
        );
        parts.push((format!("Notes-Part-{n}.zip"), fs::read(&p).unwrap()));
    }
    let outer = tmp.path().join("Notes.zip");
    let files: Vec<(&str, &[u8])> = parts.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    make_zip(&outer, &files, false);
    let out = tmp.path().join("out");
    fs::create_dir_all(&out).unwrap();
    let n = notecraft_core::import_zip::extract_zip(&outer, &out).unwrap();
    assert_eq!(n, 2 + 8, "two parts, then four files in each");
    assert!(unpacked_size(&out) > 80 << 20);

    // through the whole import too
    let e = env();
    let mut ws = e.open();
    let (_, report) = notecraft_core::import_any::import_any(&mut ws, &outer, None).unwrap();
    assert!(report.pages >= 2 && report.assets >= 2, "{report:?}");
}

#[test]
fn a_word_file_cannot_multiply_one_picture_on_disk() {
    // one picture of 1 MiB (a few KiB packed) shown 200 times. Scaled up, the limits allow
    // 5000 copies of a 128 MiB picture: 640 GiB written into the synced notes from a small file.
    let e = env();
    let p = e.outside.join("bomb.docx");
    {
        use std::io::Write;
        let ns = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main""#;
        let pic = r#"<w:p><w:r><w:drawing><a:graphic><a:graphicData><a:blip r:embed="rId9"/></a:graphicData></a:graphic></w:drawing></w:r></w:p>"#;
        let doc = format!("<?xml version=\"1.0\"?><w:document {ns}><w:body>{}</w:body></w:document>", pic.repeat(200));
        let rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image1.png"/></Relationships>"#;
        let mut z = zip::ZipWriter::new(fs::File::create(&p).unwrap());
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        z.start_file("[Content_Types].xml", o).unwrap();
        z.write_all(b"<Types/>").unwrap();
        z.start_file("word/document.xml", o).unwrap();
        z.write_all(doc.as_bytes()).unwrap();
        z.start_file("word/_rels/document.xml.rels", o).unwrap();
        z.write_all(rels.as_bytes()).unwrap();
        z.start_file("word/media/image1.png", o).unwrap();
        let mut img = b"\x89PNG\r\n\x1a\n".to_vec();
        img.resize(1 << 20, 0);
        z.write_all(&img).unwrap();
        z.finish().unwrap();
    }
    let packed = fs::metadata(&p).unwrap().len();
    let mut ws = e.open();
    let _ = notecraft_core::import_any::import_any(&mut ws, &p, None);
    let mut files = Vec::new();
    walk(&e.root, &mut files);
    let written: u64 = files.iter().map(|f| fs::metadata(f).unwrap().len()).sum();
    assert!(written < 4 << 20, "a {packed}-byte Word file wrote {} MiB into the notes", written >> 20);
    // every place the picture is shown still shows it
    let shown = ws
        .pages
        .values()
        .flat_map(|p| p.blocks.iter())
        .filter(|b| {
            matches!(&b.kind, BlockKind::Image { path } if path.starts_with("assets/")) || b.text.contains("assets/")
        })
        .count();
    assert!(shown >= 1, "the picture is still in the page");
}

#[test]
fn once_a_page_is_encrypted_its_words_are_nowhere_in_clear() {
    let e = env();
    let mut ws = e.open();
    let id = ws.create_page(None, "Diary").unwrap();
    let doc = DocId::Page(id.clone());
    ws.blocks_mut(&doc).unwrap().push(Block::new(BlockKind::Paragraph, "PLAINWORD-zq81x kept private"));
    ws.save(&doc).unwrap();
    // a destructive change elsewhere makes the app take snapshots and backups
    let _ = ws.snapshot_docs(std::slice::from_ref(&doc), "test");
    let _ = notecraft_core::backup::run_backup(&ws.root, &ws.snapshot_dir());
    ws.encrypt_page(&id, "correct horse battery").unwrap();
    ws.lock_vault();
    drop(ws);
    let base = e._tmp.path();
    let mut all = Vec::new();
    walk(base, &mut all);
    let leaks: Vec<_> = all
        .into_iter()
        .filter(|f| !f.starts_with(&e.outside))
        .filter(|f| fs::read(f).is_ok_and(|b| contains(&b, b"PLAINWORD-zq81x")))
        .collect();
    assert!(leaks.is_empty(), "the words of an encrypted page stay in clear in {leaks:?}");
}

#[test]
fn a_page_header_full_of_aliases_is_read_quickly() {
    let mut y = String::from("---\nid: bomb1\ntitle: t\na0: &a0 [x,x,x,x,x,x,x,x,x,x]\n");
    for i in 1..9 {
        let p = i - 1;
        y.push_str(&format!("a{i}: &a{i} [*a{p},*a{p},*a{p},*a{p},*a{p},*a{p},*a{p},*a{p},*a{p},*a{p}]\n"));
    }
    y.push_str("---\n\nbody\n");
    let start = std::time::Instant::now();
    let _ = notecraft_core::Page::parse(&y, "x");
    let _ = notecraft_core::frontmatter::split(&y);
    let e = env();
    fs::write(e.outside.join("bomb.md"), &y).unwrap();
    let mut ws = e.open();
    let _ = notecraft_core::import_any::import_any(&mut ws, &e.outside.join("bomb.md"), None);
    assert!(start.elapsed().as_secs() < 5, "took {:?}", start.elapsed());
}
