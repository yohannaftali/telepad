//! Telepad's domain (#302): hosts, reports and settings as values, the rules
//! about them, and the parsers of what a host printed.
//!
//! Nothing here opens a file, a connection or a database, asks the OS or
//! knows a window; the time and the home folder are parameters. JSON, TOML
//! and SQLite belong to `telepad-core`, which has a module of the same name
//! wherever a type here is read or written, and passes these types on.
pub mod alias;
pub mod authorized_keys;
pub mod certs;
pub mod cluster;
pub mod collector;
pub mod config;
pub mod config_bundle;
pub mod db;
pub mod docker_actions;
pub mod eol;
pub mod features;
pub mod files;
pub mod gpu;
pub mod history;
pub mod hostsync;
pub mod local;
pub mod local_keys;
pub mod login_log;
pub mod macos;
pub mod model;
pub mod parse;
pub mod portainer;
pub mod prefs;
pub mod programs;
pub mod rdp;
pub mod release_sign;
pub mod seclog;
pub mod secret;
pub mod security;
pub mod shell;
pub mod store;
pub mod strategy;
pub mod table_export;
pub mod update;
