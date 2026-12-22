//! Docker / Podman actions and the read-only "how it runs" view.
//!
//! Actions never run in the background: they become a small POSIX `sh` script
//! that runs in a terminal the user opened. It prints the exact command, waits
//! for Enter (or `yes` for destructive ones) and only then runs it — the second
//! documented exception to Telepad's read-only rule (see AGENTS.md).
//!
//! Container IDs, compose project names and paths come from the host (labels
//! are set by whoever started the container), so they are validated and every
//! argument is single-quoted before it reaches the remote shell.

pub use telepad_domain::docker_actions::*;

use serde_json::Value;

use crate::platform::shell_quote;

pub fn parse_run_info(container: &str, out: &str) -> RunInfo {
    let mut info = RunInfo {
        container: container.to_string(),
        ..Default::default()
    };
    if let Some(e) = out.lines().find_map(|l| l.strip_prefix("ERR ")) {
        info.error = Some(e.to_string());
        return info;
    }
    let mut section: Option<String> = None;
    let mut inspect = String::new();
    for line in out.lines() {
        if line == "===INSPECT===" {
            section = Some(String::new());
            continue;
        }
        if let Some(f) = line
            .strip_prefix("===FILE ")
            .and_then(|l| l.strip_suffix("==="))
        {
            section = Some(f.to_string());
            info.compose_files.push((f.to_string(), String::new()));
            continue;
        }
        match section.as_deref() {
            Some("") => {
                inspect.push_str(line);
                inspect.push('\n');
            }
            Some(_) => {
                if let Some((_, text)) = info.compose_files.last_mut() {
                    text.push_str(&mask_line(line));
                    text.push('\n');
                }
            }
            None => {}
        }
    }
    match serde_json::from_str::<Value>(&inspect) {
        Ok(v) => match v.get(0) {
            Some(c) => info.docker_run = docker_run(c),
            None => info.error = Some("docker inspect returned nothing".into()),
        },
        Err(_) => info.error = Some(inspect.trim().chars().take(300).collect()),
    }
    info
}

fn s<'a>(v: &'a Value, path: &[&str]) -> &'a str {
    path.iter()
        .try_fold(v, |v, k| v.get(*k))
        .and_then(Value::as_str)
        .unwrap_or("")
}

/// Rebuild a `docker run` command from one `docker inspect` object, one option
/// per line. Approximate: image defaults (env, cmd) show up as explicit options.
pub fn docker_run(c: &Value) -> String {
    let mut lines: Vec<String> = vec!["docker run".into(), "-d".into()];
    let mut opt = |k: &str, v: &str| lines.push(format!("{k} {}", shell_quote(v)));
    let strings = |v: Option<&Value>| -> Vec<String> {
        v.and_then(Value::as_array)
            .map(|x| {
                x.iter()
                    .filter_map(|i| i.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    };
    let name = s(c, &["Name"]).trim_start_matches('/');
    if !name.is_empty() {
        opt("--name", name);
    }
    let hc = c.get("HostConfig").cloned().unwrap_or(Value::Null);
    let restart = s(&hc, &["RestartPolicy", "Name"]);
    if !restart.is_empty() && restart != "no" {
        let max = hc
            .get("RestartPolicy")
            .and_then(|r| r.get("MaximumRetryCount"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if restart == "on-failure" && max > 0 {
            opt("--restart", &format!("on-failure:{max}"));
        } else {
            opt("--restart", restart);
        }
    }
    let mut net = s(&hc, &["NetworkMode"]).to_string();
    // Portainer stores the network ID; show the name when it is unambiguous.
    if valid_id(&net)
        && let Some(nets) = c
            .get("NetworkSettings")
            .and_then(|n| n.get("Networks"))
            .and_then(Value::as_object)
        && let Some(name) = nets
            .iter()
            .find(|(_, v)| s(v, &["NetworkID"]) == net)
            .map(|(k, _)| k.clone())
            .or_else(|| {
                (nets.len() == 1)
                    .then(|| nets.keys().next().cloned())
                    .flatten()
            })
    {
        net = name;
    }
    if !net.is_empty() && net != "default" && net != "bridge" {
        opt("--network", &net);
    }
    for cap in strings(hc.get("CapAdd")) {
        opt("--cap-add", &cap);
    }
    if let Some(bindings) = hc.get("PortBindings").and_then(Value::as_object) {
        let mut ports: Vec<_> = bindings.iter().collect();
        ports.sort_by(|x, y| x.0.cmp(y.0));
        let mut seen: Vec<String> = Vec::new();
        for (cport, binds) in ports {
            let cport = cport.strip_suffix("/tcp").unwrap_or(cport);
            for b in binds.as_array().into_iter().flatten() {
                let spec = match (s(b, &["HostIp"]), s(b, &["HostPort"])) {
                    ("" | "0.0.0.0" | "::", "") => cport.to_string(),
                    ("" | "0.0.0.0" | "::", hp) => format!("{hp}:{cport}"),
                    (ip, hp) => format!("{ip}:{hp}:{cport}"),
                };
                if !seen.contains(&spec) {
                    opt("-p", &spec);
                    seen.push(spec);
                }
            }
        }
    }
    for m in c
        .get("Mounts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let src = match s(m, &["Type"]) {
            "volume" => s(m, &["Name"]),
            _ => s(m, &["Source"]),
        };
        let dst = s(m, &["Destination"]);
        if src.is_empty() || dst.is_empty() {
            continue;
        }
        let ro = m.get("RW").and_then(Value::as_bool) == Some(false);
        opt("-v", &format!("{src}:{dst}{}", if ro { ":ro" } else { "" }));
    }
    let cfg = c.get("Config").cloned().unwrap_or(Value::Null);
    for e in strings(cfg.get("Env")) {
        opt("-e", &mask_env(&e));
    }
    if hc.get("Privileged").and_then(Value::as_bool) == Some(true) {
        lines.push("--privileged".into());
    }
    let image = s(&cfg, &["Image"]);
    let mut last = shell_quote(if image.is_empty() { "<image>" } else { image });
    for arg in strings(cfg.get("Cmd")) {
        last.push(' ');
        last.push_str(&shell_quote(&arg));
    }
    lines.push(last);
    lines.join(" \\\n  ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Container;

    #[test]
    fn reconstructs_docker_run_with_secrets_masked() {
        let inspect = r#"[{
          "Name": "/shop-db",
          "NetworkSettings": {"Networks": {"shop_default": {"NetworkID": "9f3c2d3e4f5a6b7c8d9e0f1a2b3c4d5e6f7a8b9c0d1e2f3a4b5c6d7e8f9a0b1c"}}},
          "Config": {"Image": "mariadb:11", "Cmd": ["mariadbd"],
                     "Env": ["MARIADB_ROOT_PASSWORD=hunter2", "TZ=Asia/Jakarta",
                             "DATABASE_URL=mysql://app:s3cret@db:3306/shop"]},
          "HostConfig": {"RestartPolicy": {"Name": "unless-stopped", "MaximumRetryCount": 0},
                         "NetworkMode": "9f3c2d3e4f5a6b7c8d9e0f1a2b3c4d5e6f7a8b9c0d1e2f3a4b5c6d7e8f9a0b1c",
                         "PortBindings": {"3306/tcp": [{"HostIp": "127.0.0.1", "HostPort": "3307"}],
                                          "8080/tcp": [{"HostIp": "", "HostPort": "8080"},
                                                       {"HostIp": "::", "HostPort": "8080"}]}},
          "Mounts": [{"Type": "volume", "Name": "shop_db", "Destination": "/var/lib/mysql", "RW": true},
                     {"Type": "bind", "Source": "/srv/shop/my.cnf", "Destination": "/etc/my.cnf", "RW": false}]
        }]"#;
        let out = format!(
            "===INSPECT===\n{inspect}\n===FILE /srv/shop/compose.yml===\nservices:\n  db:\n    environment:\n      MARIADB_ROOT_PASSWORD: hunter2\n      - API_TOKEN=abc\n      TZ: Asia/Jakarta\n"
        );
        let info = parse_run_info("shop-db", &out);
        assert_eq!(info.error, None);
        let run = &info.docker_run;
        assert!(run.starts_with("docker run \\\n  -d"), "{run}");
        for want in [
            "--name shop-db",
            "--restart unless-stopped",
            "--network shop_default",
            "-p 127.0.0.1:3307:3306",
            "-p 8080:8080",
            "-v shop_db:/var/lib/mysql",
            "-v /srv/shop/my.cnf:/etc/my.cnf:ro",
            "-e 'MARIADB_ROOT_PASSWORD=***'",
            "-e TZ=Asia/Jakarta",
            "-e 'DATABASE_URL=mysql://app:***@db:3306/shop'",
            "mariadb:11",
            "mariadbd",
        ] {
            assert!(run.contains(want), "missing {want:?} in\n{run}");
        }
        assert_eq!(run.matches("-p 8080:8080").count(), 1, "IPv4/IPv6 merged");
        assert!(!run.contains("hunter2") && !run.contains("s3cret"));
        let (path, text) = &info.compose_files[0];
        assert_eq!(path, "/srv/shop/compose.yml");
        assert!(text.contains("MARIADB_ROOT_PASSWORD: ***") && text.contains("- API_TOKEN=***"));
        assert!(text.contains("TZ: Asia/Jakarta") && !text.contains("hunter2"));
    }

    const ID: &str = "4f1c2d3e4f5a6b7c8d9e0f1a2b3c4d5e6f7a8b9c0d1e2f3a4b5c6d7e8f9a0b1c";

    fn container() -> Container {
        Container {
            id: ID.into(),
            name: "shop-web".into(),
            state: "running".into(),
            stack: "shop".into(),
            working_dir: "/srv/shop".into(),
            config_files: "/srv/shop/compose.yml,/srv/shop/compose.override.yml".into(),
            ..Default::default()
        }
    }

    #[test]
    fn actions_offered_by_state() {
        use ContainerAction::*;
        let on = |s: &str| -> Vec<ContainerAction> {
            ContainerAction::ALL
                .into_iter()
                .filter(|a| a.available(s))
                .collect()
        };
        assert_eq!(on("running"), [Shell, Logs, Stop, Restart, Pause, Kill]);
        assert_eq!(on("exited"), [Logs, Start, Restart, Remove]);
        assert_eq!(on("paused"), [Logs, Stop, Restart, Unpause]);
    }

    #[test]
    fn run_info_reports_errors() {
        assert_eq!(
            parse_run_info("x", "ERR docker not usable\n")
                .error
                .as_deref(),
            Some("docker not usable")
        );
        let e = parse_run_info("x", "===INSPECT===\nError: No such object: abc\n").error;
        assert!(e.unwrap().contains("No such object"));
        let mut bad = container();
        bad.id = "$(reboot)".into();
        assert!(run_info_script(&bad).is_err());
        let ok = run_info_script(&container()).unwrap();
        assert!(ok.contains("head -c 200000 /srv/shop/compose.yml"));
        let mut pt = container();
        pt.working_dir = "/data/compose/185".into();
        pt.config_files = "/data/compose/185/docker-compose.yml".into();
        assert!(
            !run_info_script(&pt).unwrap().contains("===FILE"),
            "Portainer files are not on the host"
        );
        assert!(
            !ok.contains("sudo docker"),
            "read-only fetch never prompts for sudo"
        );
    }
}
