mod archive;
pub(crate) mod attachments;
mod bundled;
pub(crate) mod network;
mod external_links;
mod file_access;
pub(crate) mod hosts;
pub(crate) mod installation;
pub(crate) mod memos;
mod memo_transfer;
mod todo;
mod manifest;
pub(crate) mod market;
mod official;
mod processes;
pub(crate) mod permissions;
pub mod main_push;
pub mod runtime;
mod web_launcher;

mod registry;
mod search;
pub(crate) mod commands;

pub use registry::{Installed, InstalledSummary, Invocation, Registry};
pub use search::{is_plugin_shortcut, is_window_shortcut, is_content_shortcut};
pub use commands::{launch, stop_all};
use registry::{digest, folder, hex_hash, id};
use search::{keyword_shortcut_key, rule_shortcut_key};
use commands::{close, notify};
use installation::read_installed_archive;

pub const SCHEME: &str = "zplug";
