//! The server's MCP tools: mail, and for now the calendar, contacts, Files,
//! notes and settings (their domains are still in the server). rave-mcp's
//! `tools` is the core every tool goes through (the registry and its order,
//! the limits, the untrusted-data wrapper, a route's answer), re-exported
//! here; [`SERVER_TOOLS`] is registered into it (`super::install_host`), so
//! these run through the same scope, limits and audit as rave-mcp's own.
//!
//! A tool's definition (name, scope, description, schema) sits next to its
//! handler in a file per domain under `tools/`. They call the feature modules
//! (`crate::calendar`, `crate::notebook`, ...) as the web's routes do; some
//! still run a route handler with the request's session (`super::ToolCtx`)
//! and read its JSON. Folders are plain names here (the web's ids are
//! encrypted per session, see [`mailbox`]).

/// rave-mcp's tool core, at its old path.
pub use rave_mcp::tools::*;

use super::{ToolCtx, ToolError, ToolOutput, ToolReply};

/// A tool's `run` (see [`ToolDef`]): its handler, called with the server's
/// context ([`server_ctx`]) and the arguments parsed into its own argument
/// struct (`run!(handler)`), with none (`run!(handler, no_args)`), or with a
/// fixed flag (`run!(handler, true)`). The handler's future goes on the
/// heap: the tools' futures are large, and one more layer of them on the
/// stack overflows a test thread's in debug builds.
macro_rules! run {
    ($f:path, no_args) => {
        |ctx, _| {
            Box::pin(async move {
                let ctx = &$crate::mcp::tools::server_ctx(ctx)?;
                $crate::mcp::tools::reply($f(ctx).await)
            })
        }
    };
    ($f:path, $flag:literal) => {
        |ctx, args| {
            Box::pin(async move {
                let ctx = &$crate::mcp::tools::server_ctx(ctx)?;
                $crate::mcp::tools::reply($f(ctx, $crate::mcp::tools::parse(args)?, $flag).await)
            })
        }
    };
    ($f:path) => {
        |ctx, args| {
            Box::pin(async move {
                let ctx = &$crate::mcp::tools::server_ctx(ctx)?;
                $crate::mcp::tools::reply($f(ctx, $crate::mcp::tools::parse(args)?).await)
            })
        }
    };
}

mod attachments;
mod calendars;
mod contacts;
mod draft_parts;
mod events;
mod files;
mod files_docs;
mod files_write;
mod filters;
mod mail_draft;
mod mail_organize;
mod mail_read;
mod mailbox;
mod notebook;
mod send;
mod settings;
mod shared_assign;

/// The server's tools. A new tool: its `ToolDef` in its domain's file, a
/// line here, and its name in rave-mcp's `tools::ORDER` (where `tools/list`
/// shows it).
pub static SERVER_TOOLS: &[ToolDef] = &[
    mail_read::SEARCH_MAIL,
    mail_read::GET_MESSAGE,
    mail_read::GET_THREAD,
    mail_read::GET_ATTACHMENT_TEXT,
    attachments::GET_ATTACHMENT,
    mail_read::LIST_FOLDERS,
    mail_read::LIST_ACCOUNTS,
    mail_read::LOOKUP_CONTACT,
    mail_draft::CREATE_DRAFT,
    mail_draft::DRAFT_REPLY,
    mail_draft::UPDATE_DRAFT,
    mail_draft::DELETE_DRAFT,
    mail_organize::MOVE,
    mail_organize::ARCHIVE,
    mail_organize::SET_FLAGS,
    mail_organize::ADD_TAGS,
    mail_organize::REMOVE_TAGS,
    mail_organize::CREATE_TAG,
    mail_organize::SNOOZE,
    mail_organize::UNSNOOZE,
    mail_organize::MUTE,
    mail_organize::UNMUTE,
    mail_organize::MARK_FOLDER_READ,
    shared_assign::GET_ASSIGNMENTS,
    shared_assign::ASSIGN,
    send::SEND_DRAFT,
    events::LIST_EVENTS,
    events::FIND_FREE_TIME,
    calendars::LIST_CALENDARS,
    events::CREATE_EVENT,
    events::RESPOND_TO_INVITATION,
    events::UPDATE_EVENT,
    events::DELETE_EVENT,
    contacts::SEARCH_CONTACTS,
    contacts::GET_CONTACT,
    contacts::CREATE_CONTACT,
    contacts::UPDATE_CONTACT,
    contacts::DELETE_CONTACT,
    settings::GET_VACATION,
    settings::LIST_FILTERS,
    settings::LIST_TAGS,
    filters::CREATE,
    filters::UPDATE,
    filters::DELETE,
    files::LIST,
    files::SEARCH,
    files::GET,
    files::READ_TEXT,
    files::CONTENT,
    files_docs::GET,
    files_write::CREATE_FOLDER,
    files_write::CREATE_TEXT_FILE,
    files_write::MOVE_FILE,
    files_write::ADD_TAGS,
    files_write::REMOVE_TAGS,
    files_docs::SET,
    notebook::LIST,
    notebook::SEARCH,
    notebook::GET,
    notebook::GET_DAY,
    notebook::CREATE,
    notebook::UPDATE,
    notebook::ADD_TO_DAY,
];

/// The server's context for one of its tools: the request's `AppServices`
/// (from the extensions rave-mcp hands on), the session and the token.
pub fn server_ctx(ctx: &rave_mcp::ToolCtx) -> Result<ToolCtx, ToolError> {
    let Some(services) = crate::app::AppServices::from_extensions(&ctx.ext) else {
        tracing::error!("MCP: a request without the server's services");
        return Err(ToolError::from("Rave could not do this (internal error)"));
    };
    Ok(ToolCtx { services, session: ctx.session.clone(), token: ctx.token.clone() })
}

#[cfg(test)]
pub fn max_attachment_file_bytes() -> usize {
    attachments::MAX_FILE_BYTES
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn every_tool_has_a_valid_schema_and_the_untrusted_note() {
        crate::hosts::install_all();
        let mut config = crate::config::AppConfig::test_defaults();
        config.files_enabled = true;
        let all = list(&crate::auth::app_tokens::MCP_SCOPES.join(" "), &config);
        assert_eq!(all.len(), super::super::tool_count());
        for t in &all {
            assert_eq!(t["inputSchema"]["type"], "object", "{}", t["name"]);
            assert!(t["description"].as_str().unwrap().contains("untrusted"), "{}", t["name"]);
        }
        let read = list("mail.read", &config);
        assert!(read.iter().all(|t| find(t["name"].as_str().unwrap()).unwrap().scope == "mail.read"));
        assert!(list("unread:read", &config).is_empty());
        // Files off: their tools are not offered.
        assert!(!list("files.read", &config).is_empty());
        config.files_enabled = false;
        assert!(list("files.read", &config).is_empty());
        assert_eq!(list(&crate::auth::app_tokens::MCP_SCOPES.join(" "), &config).len(), rave_mcp::tools::all().filter(|t| !t.scope.starts_with("files.")).count());
        // Notes off (or the demo): neither are theirs.
        assert!(!list("notes.read notes.write", &config).is_empty());
        config.notes_enabled = false;
        assert!(list("notes.read notes.write", &config).is_empty());
    }
}
