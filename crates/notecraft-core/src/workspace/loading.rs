//! Free helpers that read pages, rows and databases from disk.

use super::*;

/// Fingerprint of the text of each file read while loading.
pub(super) type Seen = HashMap<PathBuf, u64>;

pub(super) fn mentions_of(blocks: &[Block]) -> Vec<String> {
    let mut v = Vec::new();
    for b in blocks {
        if b.kind.has_rich_text() {
            for m in inline::mentions(&b.text) {
                if !v.contains(&m) {
                    v.push(m);
                }
            }
        }
    }
    v
}

pub(super) fn rename_in_blocks(blocks: &mut [Block], old: &str, new: &str) -> bool {
    let mut changed = false;
    for b in blocks.iter_mut() {
        if b.kind.has_rich_text() {
            if let Some(t) = inline::rename_mentions(&b.text, old, new) {
                b.text = t;
                changed = true;
            }
        }
    }
    changed
}

pub(super) fn md_files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "md") && !is_hidden(p) && is_plain_file(p))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// Every page file below `dir`, in its folders too.
pub(super) fn md_tree(dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.filter_map(|e| e.ok()) {
            let p = e.path();
            if is_hidden(&p) {
                continue;
            }
            match e.file_type() {
                Ok(t) if t.is_dir() && depth < 64 => walk(&p, depth + 1, out),
                // a symbolic link is never read: it could lead out of the workspace (or to a device)
                Ok(t) if t.is_file() && p.extension().is_some_and(|e| e == "md") => out.push(p),
                _ => {}
            }
        }
    }
    let mut v = Vec::new();
    walk(dir, 0, &mut v);
    v.sort();
    v
}

/// Whether `p` is a symbolic link (or a Windows junction).
pub(super) fn is_link(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
}

/// A regular file, not a link to one.
pub(super) fn is_plain_file(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_file())
}

pub(super) fn is_hidden(p: &Path) -> bool {
    p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))
}

pub(super) fn stem(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

/// Pick the original among files that claim the same id; the others become conflicts.
///
/// Files are grouped by id, and only the ids claimed by several files are ranked (which needs a
/// look at the files on disk): a workspace without conflicts costs one hash lookup per file.
pub(super) fn split_duplicates<T>(
    found: Vec<(PathBuf, T)>,
    id_of: impl Fn(&T) -> String,
    doc_of: impl Fn(&str) -> DocId,
    title_of: impl Fn(&T) -> String,
    conflicts: &mut Vec<Conflict>,
    warnings: &mut Vec<String>,
) -> Vec<(PathBuf, T)> {
    let mut groups: BTreeMap<String, Vec<(PathBuf, T)>> = BTreeMap::new();
    for (path, t) in found {
        groups.entry(id_of(&t)).or_default().push((path, t));
    }
    let mut kept: Vec<(PathBuf, T)> = Vec::with_capacity(groups.len());
    for (id, mut group) in groups {
        if group.len() > 1 {
            group.sort_by_cached_key(|(path, t)| sync::original_rank(path, &id, &title_of(t)));
        }
        let mut it = group.into_iter();
        let Some(first) = it.next() else { continue };
        for (path, _) in it {
            if sync::looks_like_conflict_copy(&stem(&path)) && sync::same_text(&first.0, &path) {
                // a sync tool duplicated an unchanged file ("Page 2.md"): nothing to choose, tidy it up
                if fs::remove_file(&path).is_ok() {
                    continue;
                }
            }
            warnings.push(format!("{}: another version of {} (conflict)", path.display(), first.0.display()));
            conflicts.push(Conflict { doc: doc_of(&id), original: first.0.clone(), copy: path });
        }
        kept.push(first);
    }
    kept
}

/// Run `f` over the items on several threads, keeping the order of the results.
/// Reading and parsing thousands of small files is the cost of opening a large workspace.
pub(super) fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(8);
    if items.len() < 256 || threads < 2 {
        return items.iter().map(&f).collect();
    }
    let chunk = items.len().div_ceil(threads);
    std::thread::scope(|scope| {
        let handles: Vec<_> =
            items.chunks(chunk).map(|part| scope.spawn(|| part.iter().map(&f).collect::<Vec<R>>())).collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    })
}

pub(super) fn newer_format_warning(path: &Path, format: u32) -> String {
    format!(
        "{} {}: written by a newer NøteCraft (format {format}, this version reads up to {})",
        crate::NEWER_FORMAT,
        path.display(),
        crate::FORMAT_VERSION
    )
}

/// Record a warning when a file declares a format this version does not know.
pub(super) fn note_newer_format(text: &str, path: &Path, warnings: &mut Vec<String>) {
    if let (Some(yaml), _) = crate::frontmatter::split(text) {
        let format = crate::frontmatter::declared_format(yaml);
        if format > crate::FORMAT_VERSION {
            warnings.push(newer_format_warning(path, format));
        }
    }
}

pub(super) fn load_pages(
    dir: &Path,
    warnings: &mut Vec<String>,
    conflicts: &mut Vec<Conflict>,
    seen: &mut Seen,
) -> BTreeMap<String, Page> {
    if is_link(dir) {
        warnings.push(format!("{}: a symbolic link, not read", dir.display()));
        return BTreeMap::new();
    }
    let files = md_tree(dir);
    let parsed = par_map(&files, |path| {
        let mut notes = Vec::new();
        let mut foreign = false;
        let mut print = None;
        let page = fs::read_to_string(path).map_err(Error::from).and_then(|t| {
            print = Some(super::vault::text_fingerprint(&t));
            note_newer_format(&t, path, &mut notes);
            foreign = !crate::frontmatter::split(&t).0.is_some_and(|y| y.lines().any(|l| l.starts_with("id:")));
            Page::parse(&t, &stem(path))
        });
        (page.map(|p| (p, foreign)), notes, print)
    });
    let mut found = Vec::with_capacity(files.len());
    for (path, (page, notes, print)) in files.into_iter().zip(parsed) {
        warnings.extend(notes);
        seen.extend(print.map(|f| (path.clone(), f)));
        match page {
            Ok(p) => found.push((path, p)),
            Err(e) => warnings.push(format!("{}: {e}", path.display())),
        }
    }
    // a file written by another app inside the folder of a page belongs to that page
    let owners: std::collections::HashMap<PathBuf, String> =
        found.iter().map(|(path, (p, _))| (path.with_extension(""), p.meta.id.clone())).collect();
    let found: Vec<(PathBuf, Page)> = found
        .into_iter()
        .map(|(path, (mut p, foreign))| {
            if foreign && p.meta.parent.is_none() {
                p.meta.parent = path.parent().and_then(|d| owners.get(d)).cloned();
            }
            (path, p)
        })
        .collect();
    let kept = split_duplicates(
        found,
        |p: &Page| p.meta.id.clone(),
        |id| DocId::Page(id.to_string()),
        |p: &Page| p.meta.title.clone(),
        conflicts,
        warnings,
    );
    kept.into_iter()
        .map(|(path, mut p)| {
            p.path = Some(path);
            (p.meta.id.clone(), p)
        })
        .collect()
}

pub(super) fn load_rows(
    dir: &Path,
    db: &str,
    warnings: &mut Vec<String>,
    conflicts: &mut Vec<Conflict>,
    seen: &mut Seen,
) -> BTreeMap<String, Row> {
    if is_link(dir) {
        warnings.push(format!("{}: a symbolic link, not read", dir.display()));
        return BTreeMap::new();
    }
    let files = md_files(dir);
    let parsed = par_map(&files, |path| {
        let mut notes = Vec::new();
        let mut print = None;
        let row = fs::read_to_string(path).map_err(Error::from).and_then(|t| {
            print = Some(super::vault::text_fingerprint(&t));
            note_newer_format(&t, path, &mut notes);
            Row::parse(&t)
        });
        (row, notes, print)
    });
    let mut found = Vec::with_capacity(files.len());
    for (path, (row, notes, print)) in files.into_iter().zip(parsed) {
        warnings.extend(notes);
        seen.extend(print.map(|f| (path.clone(), f)));
        match row {
            Ok(mut r) => {
                if r.meta.title.is_empty() && r.meta.created.is_empty() {
                    r.meta.created = crate::now_string();
                }
                found.push((path, r));
            }
            Err(e) => warnings.push(format!("{}: {e}", path.display())),
        }
    }
    let db = db.to_string();
    let kept = split_duplicates(
        found,
        |r: &Row| r.meta.id.clone(),
        |id| DocId::Row(db.clone(), id.to_string()),
        |r: &Row| r.meta.title.clone(),
        conflicts,
        warnings,
    );
    kept.into_iter()
        .map(|(path, mut r)| {
            r.path = Some(path);
            (r.meta.id.clone(), r)
        })
        .collect()
}

pub(super) fn load_databases(
    dir: &Path,
    warnings: &mut Vec<String>,
    conflicts: &mut Vec<Conflict>,
    seen: &mut Seen,
) -> BTreeMap<String, Database> {
    let mut dbs = BTreeMap::new();
    if is_link(dir) {
        warnings.push(format!("{}: a symbolic link, not read", dir.display()));
        return dbs;
    }
    // a database folder that is a symbolic link is skipped: its rows would be read and written elsewhere
    let mut dirs: Vec<PathBuf> = fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| e.path())
                .filter(|p| !is_hidden(p))
                .collect()
        })
        .unwrap_or_default();
    dirs.sort();
    for d in dirs {
        let schema_path = d.join("schema.json");
        if ["schema.json", "rows", "templates"].iter().any(|n| is_link(&d.join(n))) {
            warnings.push(format!("{}: holds a symbolic link, skipped", d.display()));
            continue;
        }
        let schema: Schema = match fs::read_to_string(&schema_path).map_err(Error::from).and_then(|t| {
            seen.insert(schema_path.clone(), super::vault::text_fingerprint(&t));
            serde_json::from_str(&t).map_err(Error::from)
        }) {
            Ok(s) => s,
            Err(e) => {
                warnings.push(format!("{}: {e}", schema_path.display()));
                continue;
            }
        };
        if schema.format > crate::FORMAT_VERSION {
            warnings.push(newer_format_warning(&schema_path, schema.format));
        }
        if dbs.contains_key(&schema.id) {
            warnings.push(format!("{}: same database id as another folder; skipped", d.display()));
            continue;
        }
        // other versions of schema.json made by a sync tool
        for other in sync::schema_files(&d).into_iter().filter(|p| p != &schema_path) {
            conflicts.push(Conflict {
                doc: DocId::Database(schema.id.clone()),
                original: schema_path.clone(),
                copy: other,
            });
        }
        let rows = load_rows(&d.join("rows"), &schema.id, warnings, conflicts, seen);
        let mut tpl_conflicts = Vec::new();
        let templates = load_rows(&d.join("templates"), &schema.id, warnings, &mut tpl_conflicts, seen);
        dbs.insert(schema.id.clone(), Database { schema, rows, templates, dir: d });
    }
    dbs
}
