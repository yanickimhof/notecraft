//! Page tags: short lowercase words kept in the front matter (`tags:`), a second way of
//! finding pages next to the tree.

use crate::workspace::{DocId, Workspace};
use crate::{Error, Result};
use std::collections::BTreeMap;

/// The stored form of what was typed: no leading `#`, lowercase, spaces turned into `-`.
/// `None` when nothing is left.
pub fn normalize(raw: &str) -> Option<String> {
    let words: Vec<String> = raw.trim().trim_start_matches('#').split_whitespace().map(|w| w.to_lowercase()).collect();
    let tag: String = words.join("-").chars().filter(|c| !c.is_control() && *c != ',' && *c != '#').collect();
    (!tag.is_empty()).then_some(tag)
}

/// Normalised tags, each once, in the order given.
pub fn clean(tags: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in tags.iter().filter_map(|t| normalize(t)) {
        if !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

/// A page found by its tags.
#[derive(Debug, Clone, PartialEq)]
pub struct Tagged {
    pub id: String,
    pub title: String,
    pub icon: String,
    /// Titles of the pages above it, joined with " / ".
    pub path: String,
    pub tags: Vec<String>,
}

impl Workspace {
    /// Replace the tags of a page.
    pub fn set_tags(&mut self, id: &str, tags: &[String]) -> Result<()> {
        let doc = DocId::Page(id.to_string());
        self.ensure_unlocked(&doc)?;
        let p = self.pages.get_mut(id).ok_or_else(|| Error::NotFound(id.to_string()))?;
        p.meta.tags = clean(tags);
        self.touch(&doc);
        self.save(&doc)
    }

    /// Rename a tag on every page that carries it, archived and trashed ones included.
    /// Renaming to a tag already in use merges the two. Nothing changes when one of
    /// those pages is locked. Returns the number of pages changed.
    pub fn rename_tag(&mut self, old: &str, new: &str) -> Result<usize> {
        let new = normalize(new).ok_or_else(|| Error::Invalid("a tag needs a name".into()))?;
        let mut docs: Vec<DocId> = self
            .pages
            .values()
            .filter(|p| p.meta.tags.iter().any(|t| t == old))
            .map(|p| DocId::Page(p.meta.id.clone()))
            .collect();
        if new == old || docs.is_empty() {
            return Ok(0);
        }
        docs.sort_by_key(|d| d.key());
        for d in &docs {
            self.ensure_unlocked(d)?;
        }
        self.snapshot_docs(&docs, "rename tag")?;
        for d in &docs {
            let DocId::Page(id) = d else { continue };
            let p = self.pages.get_mut(id).ok_or_else(|| Error::NotFound(id.clone()))?;
            let renamed: Vec<String> =
                p.meta.tags.iter().map(|t| if t == old { new.clone() } else { t.clone() }).collect();
            p.meta.tags = clean(&renamed);
            self.save_page(id)?;
        }
        Ok(docs.len())
    }

    /// Pages that are neither in the trash nor archived, directly or through a parent.
    fn listed_pages(&self) -> impl Iterator<Item = &crate::page::Page> {
        self.pages.values().filter(|p| {
            let doc = DocId::Page(p.meta.id.clone());
            !p.meta.tags.is_empty()
                && self.is_live(&doc)
                && !self
                    .breadcrumbs(&doc)
                    .iter()
                    .any(|a| matches!(a, DocId::Page(i) if self.pages.get(i).is_some_and(|p| p.meta.archived)))
        })
    }

    /// Every tag in use with its number of pages, the most used first.
    pub fn all_tags(&self) -> Vec<(String, usize)> {
        let mut count: BTreeMap<String, usize> = BTreeMap::new();
        for p in self.listed_pages() {
            for t in &p.meta.tags {
                *count.entry(t.clone()).or_default() += 1;
            }
        }
        let mut v: Vec<_> = count.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v
    }

    /// Pages carrying all of `tags`, by title.
    pub fn pages_tagged(&self, tags: &[String]) -> Vec<Tagged> {
        let mut v: Vec<Tagged> = self
            .listed_pages()
            .filter(|p| tags.iter().all(|t| p.meta.tags.contains(t)))
            .map(|p| {
                let mut above = self.breadcrumbs(&DocId::Page(p.meta.id.clone()));
                above.retain(|d| d.id() != p.meta.id);
                Tagged {
                    id: p.meta.id.clone(),
                    title: p.meta.title.clone(),
                    icon: p.meta.icon.clone(),
                    path: above.iter().map(|d| self.title(d)).collect::<Vec<_>>().join(" / "),
                    tags: p.meta.tags.clone(),
                }
            })
            .collect();
        v.sort_by_key(|t| t.title.to_lowercase());
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_is_stored_the_same_way() {
        for typed in ["banane", "#banane", " Banane ", "##BANANE"] {
            assert_eq!(normalize(typed).as_deref(), Some("banane"), "{typed}");
        }
        assert_eq!(normalize("banane split").as_deref(), Some("banane-split"));
        assert_eq!(normalize("#"), None);
        assert_eq!(clean(&["A".into(), "#a".into(), "b".into()]), vec!["a", "b"]);
    }

    #[test]
    fn tags_are_saved_counted_and_filtered() {
        let dir = std::env::temp_dir().join(format!("nc-tags-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut ws = Workspace::open(&dir).unwrap();
        let top = ws.create_page(None, "Top").unwrap();
        let a = ws.create_page(Some(&top), "A").unwrap();
        let b = ws.create_page(None, "B").unwrap();
        ws.set_tags(&a, &["#Ski".into(), "family".into()]).unwrap();
        ws.set_tags(&b, &["ski".into()]).unwrap();
        assert_eq!(ws.all_tags(), vec![("ski".to_string(), 2), ("family".to_string(), 1)]);
        let both = ws.pages_tagged(&["ski".into(), "family".into()]);
        assert_eq!(both.len(), 1);
        assert_eq!((both[0].title.as_str(), both[0].path.as_str()), ("A", "Top"));
        // they survive a reload, and a trashed parent hides them
        let mut ws = Workspace::open(&dir).unwrap();
        assert_eq!(ws.pages[&a].meta.tags, vec!["ski", "family"]);
        ws.trash_doc(&DocId::Page(top)).unwrap();
        assert_eq!(ws.all_tags(), vec![("ski".to_string(), 1)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn renaming_a_tag_changes_every_page_and_merges() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = Workspace::open(dir.path()).unwrap();
        let a = w.create_page(None, "A").unwrap();
        let b = w.create_page(Some(&a), "B").unwrap();
        w.set_tags(&a, &["ski".into(), "neige".into()]).unwrap();
        w.set_tags(&b, &["ski".into()]).unwrap();
        assert_eq!(w.rename_tag("ski", "#Neige").unwrap(), 2);
        assert_eq!(w.pages[&a].meta.tags, vec!["neige".to_string()]);
        assert_eq!(w.all_tags(), vec![("neige".to_string(), 2)]);
        assert!(w.rename_tag("neige", "  ").is_err());

        // one locked page: nothing changes anywhere
        w.pages.get_mut(&b).unwrap().meta.locked = true;
        w.save_page(&b).ok();
        w.pages.get_mut(&b).unwrap().meta.locked = true;
        assert!(w.rename_tag("neige", "hiver").is_err());
        assert_eq!(w.pages[&a].meta.tags, vec!["neige".to_string()]);
        drop(w);
        let w = Workspace::open(dir.path()).unwrap();
        assert_eq!(w.all_tags(), vec![("neige".to_string(), 2)]);
    }
}
