//! Security checks (#235-#240): what `secread.sh` reads on a host, the rules
//! that turn it into findings, and the model the Security page shows.
//!
//! Everything here is read-only towards the host. `secread.sh` runs inline as
//! the login user, or as root through the argument-less helper of #236
//! ([`helper`]). Pure functions only: the app layer keeps the approved
//! baseline, the accept marks and the IOC list and passes them in.
pub mod helper;
pub mod ioc;
pub mod profiles;
pub use telepad_domain::security::*;

pub use eval::{Input, evaluate};
