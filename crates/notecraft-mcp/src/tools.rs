//! The MCP tools. Pages, rows and databases can be named by id or by exact
//! title. Write tools are listed in [`WRITE_TOOLS`] and refused in read-only mode.

use crate::policy::{Policy, Scope};
use notecraft_core::blocks::{self, Block, BlockKind};
use notecraft_core::database::{
    self, FilterMode, FilterOp, PropKind, PropValue, Property, Sort, StatusGroup, View, ViewKind,
};
use notecraft_core::{DocId, Workspace, import_export};
use notecraft_core::{card_time, kanban};
use serde_json::{Map, Value, json};
use std::path::PathBuf;

mod content;
mod databases;
mod defs;
mod files;
mod follow;
mod helpers;
mod pages;
mod tags;

pub use defs::definitions;
pub(crate) use helpers::find_any;
use helpers::*;

pub enum ToolError {
    Unknown,
    ReadOnly,
    /// Refused by the server's policy (level or scope), with the reason.
    Denied(String),
    Failed(String),
}

impl From<notecraft_core::Error> for ToolError {
    fn from(e: notecraft_core::Error) -> Self {
        ToolError::Failed(e.to_string())
    }
}

type R = Result<String, ToolError>;

/// Entries per page of a listing (a listing stops at 200).
pub const PAGE_SIZE: usize = 200;

fn fail<T>(msg: impl Into<String>) -> Result<T, ToolError> {
    Err(ToolError::Failed(msg.into()))
}

/// Tools that change the workspace (hidden and refused with `--read-only`).
pub const WRITE_TOOLS: &[&str] = &[
    "create_page",
    "update_page",
    "replace_text",
    "append_blocks",
    "insert_blocks",
    "update_block",
    "move_block",
    "delete_block",
    "create_view",
    "update_view",
    "delete_view",
    "create_template",
    "delete_template",
    "rename_page",
    "move_page",
    "duplicate_page",
    "set_icon",
    "set_cover",
    "set_tags",
    "set_favorite",
    "set_reminder",
    "trash_page",
    "lock_page",
    "restore_page",
    "empty_trash",
    "create_database",
    "add_property",
    "rename_property",
    "delete_property",
    "add_row",
    "update_row",
    "delete_row",
    "add_row_from_template",
    "move_card",
    "add_list",
    "rename_list",
    "move_list",
    "delete_list",
    "add_attachment",
    "import_markdown",
    "export_markdown",
];

/// Run a tool.
/// Runs one tool. A bug in a tool must never take the whole server down, so a panic
/// becomes an error answer and the workspace stays usable.
pub fn call(ws: &mut Workspace, name: &str, args: &Value, policy: &Policy, scope: &Scope) -> R {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call_inner(ws, name, args, policy, scope)))
        .unwrap_or_else(|_| Err(ToolError::Failed("internal error while running this tool".into())))
}

fn call_inner(ws: &mut Workspace, name: &str, args: &Value, policy: &Policy, scope: &Scope) -> R {
    policy.check(name)?;
    guard_scope(ws, name, args, scope)?;
    guard_locks(ws, name, args)?;
    if !WRITE_TOOLS.contains(&name) {
        return dispatch(ws, name, args, policy, scope);
    }
    let before = follow::Before::take(ws);
    let answer = dispatch(ws, name, args, policy, scope)?;
    // the change is made: saying it failed would have it made twice
    Ok(match before.follow(ws, scope) {
        Ok(()) => answer,
        Err(e) => format!("{answer}\nWarning: a linked card or line could not be updated: {e}"),
    })
}

fn dispatch(ws: &mut Workspace, name: &str, args: &Value, policy: &Policy, scope: &Scope) -> R {
    match name {
        "list_pages" => pages::list_pages(ws, args, policy, scope),
        "get_page" => pages::get_page(ws, args, policy, scope),
        "search" => pages::search(ws, args, policy, scope),
        "backlinks" => pages::backlinks(ws, args, policy, scope),
        "recent_pages" => pages::recent_pages(ws, args, policy, scope),
        "favorites" => pages::favorites(ws, args, policy, scope),
        "create_page" => pages::create_page(ws, args, policy, scope),
        "replace_text" => pages::replace_text(ws, args, policy, scope),
        "update_page" => pages::update_page(ws, args, policy, scope),
        "append_blocks" => content::append_blocks(ws, args, policy, scope),
        "get_blocks" => content::get_blocks(ws, args, policy, scope),
        "insert_blocks" => content::insert_blocks(ws, args, policy, scope),
        "update_block" => content::update_block(ws, args, policy, scope),
        "move_block" => content::move_block(ws, args, policy, scope),
        "delete_block" => content::delete_block(ws, args, policy, scope),
        "create_view" => databases::create_view(ws, args, policy, scope),
        "update_view" => databases::update_view(ws, args, policy, scope),
        "delete_view" => databases::delete_view(ws, args, policy, scope),
        "create_template" => databases::create_template(ws, args, policy, scope),
        "delete_template" => databases::delete_template(ws, args, policy, scope),
        "lock_page" => pages::lock_page(ws, args, policy, scope),
        "rename_page" => pages::rename_page(ws, args, policy, scope),
        "move_page" => pages::move_page(ws, args, policy, scope),
        "duplicate_page" => pages::duplicate_page(ws, args, policy, scope),
        "set_icon" => pages::set_icon(ws, args, policy, scope),
        "set_cover" => pages::set_cover(ws, args, policy, scope),
        "set_favorite" => pages::set_favorite(ws, args, policy, scope),
        "list_tags" => tags::list_tags(ws, args, policy, scope),
        "find_by_tags" => tags::find_by_tags(ws, args, policy, scope),
        "set_tags" => tags::set_tags(ws, args, policy, scope),
        "list_reminders" => pages::list_reminders(ws, args, policy, scope),
        "set_reminder" => pages::set_reminder(ws, args, policy, scope),
        "trash_page" => pages::trash_page(ws, args, policy, scope),
        "restore_page" => pages::restore_page(ws, args, policy, scope),
        "empty_trash" => pages::empty_trash(ws, args, policy, scope),
        "list_databases" => databases::list_databases(ws, args, policy, scope),
        "get_database" => databases::get_database(ws, args, policy, scope),
        "create_database" => databases::create_database(ws, args, policy, scope),
        "add_property" => databases::add_property(ws, args, policy, scope),
        "rename_property" => databases::rename_property(ws, args, policy, scope),
        "delete_property" => databases::delete_property(ws, args, policy, scope),
        "add_row" => databases::add_row(ws, args, policy, scope),
        "add_row_from_template" => databases::add_row_from_template(ws, args, policy, scope),
        "update_row" => databases::update_row(ws, args, policy, scope),
        "delete_row" => databases::delete_row(ws, args, policy, scope),
        "move_card" => databases::move_card(ws, args, policy, scope),
        "add_list" => databases::add_list(ws, args, policy, scope),
        "rename_list" => databases::rename_list(ws, args, policy, scope),
        "move_list" => databases::move_list(ws, args, policy, scope),
        "delete_list" => databases::delete_list(ws, args, policy, scope),
        "query_rows" => databases::query_rows(ws, args, policy, scope),
        "list_templates" => databases::list_templates(ws, args, policy, scope),
        "add_attachment" => files::add_attachment(ws, args, policy, scope),
        "import_markdown" => files::import_markdown(ws, args, policy, scope),
        "export_markdown" => files::export_markdown(ws, args, policy, scope),
        _ => Err(ToolError::Unknown),
    }
}
