//! What SPOOL knows and may do. No network, and no clock of its own: whoever calls says
//! what time it is. The service on the server and the app on the phone share it, so they read the same
//! types, follow the same rules and use the same words.

pub mod api;
pub mod command;
pub mod conf;
pub mod confirm;
pub mod console;
pub mod cool;
pub mod facts;
pub mod first;
pub mod guard;
pub mod history;
pub mod locks;
pub mod materials;
pub mod messages;
pub mod patch;
pub mod report;
pub mod route;
pub mod settings;
#[cfg(feature = "files")]
pub mod sliced;
pub mod spools;
pub mod texts;
pub mod time;
pub mod tint;
pub mod view;
pub mod wire;
pub mod words;
