//! Which containers and hosts run a database Telepad can open, from data the
//! collector already has (container images and IPs, listening ports).

pub use telepad_domain::db::detect::*;

/// Database user name from a container's environment, over the normal
/// read-only SSH login; `None` when there is none or it cannot be read.
pub fn fetch_env_user(
    settings: &crate::collector::SshSettings,
    host: &crate::config::HostEntry,
    container_id: &str,
) -> Option<String> {
    let script = env_user_script(container_id)?;
    let (out, _, _) = crate::collector::run_script(settings, host, &script).ok()?;
    parse_env_user(&out)
}
