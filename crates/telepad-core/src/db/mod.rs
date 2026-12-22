//! Database browser backend (#52–#54): find MariaDB / MySQL / PostgreSQL in
//! containers and on hosts, reach them through an SSH tunnel, read their
//! structure and data, run queries, and change rows / tables only when the
//! user asked for it.
//!
//! The data types here are shared with the app crate; the I/O lives in
//! [`client`] (drivers), [`tunnel`] (ssh -L) and [`secret`] (OS password store).

pub mod client;
pub mod compress;
pub mod detect;
pub mod dump;
pub mod io;
pub mod restore;
pub mod secret;
pub mod tunnel;
pub use telepad_domain::db::*;

pub use detect::DbTarget;
