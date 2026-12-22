//! Docker Swarm and Kubernetes, as seen from one host: model and parsers for
//! the `===SWARM===` and `===KUBE===` sections of `script.sh`. Pure, no I/O.

pub use telepad_domain::cluster::*;

use serde_json::Value;

fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

/// `===SWARM===`: `info=<state>|<manager>|<cluster id>|<node id>`, then
/// `node=`, `stack=`, `service=`, `task=` lines with `docker ... --format '{{json .}}'`.
pub fn parse_swarm(lines: &[String]) -> Option<Swarm> {
    let info = lines.iter().find_map(|l| l.strip_prefix("info="))?;
    let mut it = info.split('|');
    if it.next()? != "active" {
        return None;
    }
    let mut sw = Swarm {
        manager: it.next() == Some("true"),
        cluster_id: it.next().unwrap_or("").to_string(),
        node_id: it.next().unwrap_or("").to_string(),
        ..Default::default()
    };
    for line in lines {
        let Some((kind, json)) = line.split_once('=') else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<Value>(json) else {
            continue;
        };
        match kind {
            "node" => sw.nodes.push(SwarmNode {
                id: field(&v, "ID").into(),
                hostname: field(&v, "Hostname").into(),
                status: field(&v, "Status").into(),
                availability: field(&v, "Availability").into(),
                manager_status: field(&v, "ManagerStatus").into(),
                engine: field(&v, "EngineVersion").into(),
                is_self: v.get("Self").and_then(Value::as_bool).unwrap_or(false),
            }),
            "stack" => sw.stacks.push((
                field(&v, "Name").into(),
                field(&v, "Services").parse().unwrap_or(0),
            )),
            "service" => {
                let (running, desired) = replicas(field(&v, "Replicas"));
                sw.services.push(SwarmService {
                    id: field(&v, "ID").into(),
                    name: field(&v, "Name").into(),
                    mode: field(&v, "Mode").into(),
                    image: field(&v, "Image").into(),
                    ports: field(&v, "Ports").into(),
                    running,
                    desired,
                    stack: String::new(),
                })
            }
            "task" => sw.failing_tasks.push(SwarmTask {
                name: field(&v, "Name").into(),
                node: field(&v, "Node").into(),
                state: field(&v, "CurrentState").into(),
                error: field(&v, "Error").into(),
            }),
            _ => {}
        }
    }
    // `docker stack deploy` names services `<stack>_<service>`; longest stack name wins.
    let mut stacks: Vec<&str> = sw.stacks.iter().map(|(n, _)| n.as_str()).collect();
    stacks.sort_by_key(|s| std::cmp::Reverse(s.len()));
    for s in &mut sw.services {
        if let Some(st) = stacks.iter().find(|st| {
            s.name
                .strip_prefix(**st)
                .is_some_and(|r| r.starts_with('_'))
        }) {
            s.stack = st.to_string();
        }
    }
    Some(sw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::sections;

    fn fixture(name: &str) -> String {
        let p = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read_to_string(p).unwrap_or_default()
    }

    #[test]
    fn swarm_manager_fixture() {
        let s = sections(&fixture("swarm_manager.txt"));
        let sw = parse_swarm(&s["SWARM"]).expect("swarm");
        assert!(sw.manager);
        assert_eq!(sw.cluster_id, "q1w2e3r4t5y6u7i8o9p0asdfg");
        assert_eq!(sw.nodes.len(), 3);
        assert!(sw.nodes[0].is_self && sw.nodes[0].manager_status == "Leader");
        assert_eq!(sw.nodes[2].status, "Down");
        assert_eq!(
            sw.stacks,
            [("shop".to_string(), 2), ("shop_api".to_string(), 1)]
        );
        let stacks: Vec<&str> = sw.services.iter().map(|s| s.stack.as_str()).collect();
        assert_eq!(
            stacks,
            ["shop", "shop", "shop_api", ""],
            "longest prefix wins"
        );
        assert_eq!((sw.services[1].running, sw.services[1].desired), (1, 3));
        assert_eq!(sw.services[3].desired, 2, "global with constraints");
        assert_eq!(sw.failing_tasks.len(), 1);
        assert!(sw.failing_tasks[0].error.contains("no suitable node"));
        assert_eq!(
            sw.problems(),
            [
                "node worker-02 is Down",
                "service shop_web has 1/3 replicas"
            ]
        );
        let c = Cluster {
            swarm: Some(sw),
            ..Default::default()
        };
        assert_eq!(c.badge().as_deref(), Some("Swarm manager"));
        assert_eq!(c.key().as_deref(), Some("swarm:q1w2e3r4t5y6u7i8o9p0asdfg"));
    }

    #[test]
    fn swarm_inactive_or_worker() {
        let lines = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(parse_swarm(&lines(&["info=inactive|false||"])), None);
        assert_eq!(parse_swarm(&[]), None);
        let w = parse_swarm(&lines(&["info=active|false||n0d3"])).expect("worker");
        assert!(!w.manager && w.nodes.is_empty());
        let c = Cluster {
            swarm: Some(w),
            ..Default::default()
        };
        assert_eq!(c.badge().as_deref(), Some("Swarm worker"));
        assert_eq!(c.key(), None, "workers cannot see the cluster");
    }

    #[test]
    fn kube_fixture() {
        let s = sections(&fixture("kube_k3s.txt"));
        let (k, err) = parse_kube(&s["KUBE"]);
        assert_eq!(err, None);
        let k = k.expect("kube");
        assert_eq!(k.tool, "k3s kubectl");
        assert_eq!(k.cluster_id, "6b3f0c1e-2d4a-4b5c-9e8f-7a6b5c4d3e2f");
        assert_eq!(k.nodes.len(), 2);
        assert!(k.nodes[0].ready && !k.nodes[1].ready);
        assert_eq!(k.workloads.len(), 4);
        assert_eq!(k.namespaces(), ["kube-system", "shop"]);
        assert_eq!(k.pods_total, 14);
        assert_eq!(k.problem_pods.len(), 2);
        assert_eq!(k.problem_pods[0].reason, "CrashLoopBackOff");
        assert_eq!(k.problem_pods[0].restarts, 42);
        assert_eq!(
            k.problems(),
            [
                "node edge-02 is not ready",
                "deployment shop/web has 1/2 ready",
                "2 pod(s) with problems"
            ]
        );
    }
}
