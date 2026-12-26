//! Persistent multi-agent collaboration primitives.
//!
//! The macOS application treats this module as a small local service.  The
//! worker owns the SQLite connection and exposes a versioned JSON-lines
//! protocol so the UI never performs blocking repository or database work on
//! the main thread.

pub mod artifact;
pub mod budget;
pub mod evaluation;
pub mod event_log;
pub mod lifecycle;
pub mod memory;
pub mod model;
pub mod plugin;
pub mod policy;
pub mod projection;
pub mod protocol;
pub mod run;
pub mod scheduler;
pub mod schema;
pub mod store;
pub mod task_graph;
pub mod trigger;
pub mod worker;
