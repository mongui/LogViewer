//! Log handling independent of the UI: profiles, reading and parsing files
//! into rows, filters, date parsing, format detection, compressed files and
//! file change notifications.

pub mod detect;
pub mod filter;
pub mod filter_worker;
pub mod gz;
pub mod loader;
pub mod parser;
pub mod profile;
pub mod store;
pub mod timestamp;
pub mod watcher;
