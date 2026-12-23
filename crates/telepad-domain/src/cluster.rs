//! Docker Swarm (managers) and Kubernetes as the remote script prints them.
//! Swarm's JSON lines are read by `telepad_core::cluster`.

use serde::Serialize;

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Cluster {
    pub swarm: Option<Swarm>,
    pub kube: Option<Kube>,
    /// kubectl is installed but the cluster cannot be read (no kubeconfig access).
    pub kube_error: Option<String>,
}

impl Cluster {
    /// Something in the cluster needs attention (only managers / kubectl hosts know).
    pub fn degraded(&self) -> Vec<String> {
        let mut v = Vec::new();
        if let Some(s) = &self.swarm {
            v.extend(s.problems());
        }
        if let Some(k) = &self.kube {
            v.extend(k.problems());
        }
        v
    }

    /// Short badge for the overview: "Swarm manager", "Swarm worker", "k8s".
    pub fn badge(&self) -> Option<String> {
        let mut parts = Vec::new();
        if let Some(s) = &self.swarm {
            parts.push(if s.manager {
                "Swarm manager"
            } else {
                "Swarm worker"
            });
        }
        if self.kube.is_some() || self.kube_error.is_some() {
            parts.push("k8s");
        }
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    /// Identifies the cluster across hosts, so several managers show it once.
    pub fn key(&self) -> Option<String> {
        let swarm = self
            .swarm
            .as_ref()
            .filter(|s| s.manager && !s.cluster_id.is_empty())
            .map(|s| format!("swarm:{}", s.cluster_id));
        let kube = self
            .kube
            .as_ref()
            .filter(|k| !k.cluster_id.is_empty())
            .map(|k| format!("k8s:{}", k.cluster_id));
        swarm.or(kube)
    }
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Swarm {
    pub manager: bool,
    pub cluster_id: String,
    pub node_id: String,
    pub nodes: Vec<SwarmNode>,
    /// (stack name, number of services)
    pub stacks: Vec<(String, u32)>,
    pub services: Vec<SwarmService>,
    /// Tasks that should run but do not (pending, starting, failed...).
    pub failing_tasks: Vec<SwarmTask>,
}

impl Swarm {
    pub fn problems(&self) -> Vec<String> {
        let mut v = Vec::new();
        for n in &self.nodes {
            if n.status != "Ready" {
                v.push(format!("node {} is {}", n.hostname, n.status));
            }
        }
        for s in &self.services {
            if s.degraded() {
                v.push(format!(
                    "service {} has {}/{} replicas",
                    s.name, s.running, s.desired
                ));
            }
        }
        v
    }
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct SwarmNode {
    pub id: String,
    pub hostname: String,
    /// Ready / Down / Unknown
    pub status: String,
    /// Active / Pause / Drain
    pub availability: String,
    /// Leader / Reachable / Unreachable, empty for workers.
    pub manager_status: String,
    pub engine: String,
    pub is_self: bool,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct SwarmService {
    pub id: String,
    pub name: String,
    /// Stack it belongs to (`<stack>_<service>`), empty if created by hand.
    pub stack: String,
    pub mode: String,
    pub image: String,
    pub ports: String,
    pub running: u32,
    pub desired: u32,
}

impl SwarmService {
    pub fn degraded(&self) -> bool {
        self.running < self.desired
    }
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct SwarmTask {
    pub name: String,
    pub node: String,
    pub state: String,
    pub error: String,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Kube {
    /// `kubectl`, `k3s kubectl` or `microk8s kubectl`.
    pub tool: String,
    /// UID of the kube-system namespace (stable per cluster).
    pub cluster_id: String,
    pub nodes: Vec<KubeNode>,
    pub workloads: Vec<Workload>,
    pub pods_total: u32,
    /// Not running, waiting (CrashLoopBackOff, ImagePullBackOff...) or restarting a lot.
    pub problem_pods: Vec<Pod>,
}

impl Kube {
    pub fn namespaces(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self
            .workloads
            .iter()
            .map(|w| w.namespace.as_str())
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    pub fn problems(&self) -> Vec<String> {
        let mut v = Vec::new();
        for n in &self.nodes {
            if !n.ready {
                v.push(format!("node {} is not ready", n.name));
            }
        }
        for w in &self.workloads {
            if w.degraded() {
                v.push(format!(
                    "{} {}/{} has {}/{} ready",
                    w.kind.singular(),
                    w.namespace,
                    w.name,
                    w.ready,
                    w.desired
                ));
            }
        }
        if !self.problem_pods.is_empty() {
            v.push(format!("{} pod(s) with problems", self.problem_pods.len()));
        }
        v
    }
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct KubeNode {
    pub name: String,
    pub ready: bool,
    pub version: String,
}

#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq, Eq)]
pub enum WorkloadKind {
    #[default]
    Deployment,
    StatefulSet,
    DaemonSet,
}

impl WorkloadKind {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "deployments" => Some(Self::Deployment),
            "statefulsets" => Some(Self::StatefulSet),
            "daemonsets" => Some(Self::DaemonSet),
            _ => None,
        }
    }

    /// kubectl resource name (`deployment/<name>`).
    pub fn singular(self) -> &'static str {
        match self {
            Self::Deployment => "deployment",
            Self::StatefulSet => "statefulset",
            Self::DaemonSet => "daemonset",
        }
    }

    /// DaemonSets have one pod per node and cannot be scaled.
    pub fn scalable(self) -> bool {
        self != Self::DaemonSet
    }
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Workload {
    pub kind: WorkloadKind,
    pub namespace: String,
    pub name: String,
    pub ready: u32,
    pub desired: u32,
}

impl Workload {
    pub fn degraded(&self) -> bool {
        self.ready < self.desired
    }
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Pod {
    pub namespace: String,
    pub name: String,
    pub phase: String,
    pub restarts: u32,
    /// Waiting reason, e.g. CrashLoopBackOff.
    pub reason: String,
}

/// `1/3` or `1/3 (max 2 per node)` → (1, 3).
pub fn replicas(s: &str) -> (u32, u32) {
    let first = s.split_whitespace().next().unwrap_or("");
    let (a, b) = first.split_once('/').unwrap_or(("0", "0"));
    (a.parse().unwrap_or(0), b.parse().unwrap_or(0))
}

/// `===KUBE===`: `ERR ...` (kubectl without access), or `tool=`, `id=`,
/// `node=name|Ready status|version`, `wl=kind|ns|name|ready|desired`,
/// `pod=ns|name|phase|restart counts|waiting reasons` (problem pods only), `pods=N`.
pub fn parse_kube(lines: &[String]) -> (Option<Kube>, Option<String>) {
    let err = lines
        .iter()
        .find_map(|l| l.strip_prefix("ERR "))
        .map(String::from);
    let Some(tool) = lines.iter().find_map(|l| l.strip_prefix("tool=")) else {
        return (None, err);
    };
    let mut k = Kube {
        tool: tool.to_string(),
        ..Default::default()
    };
    let num = |s: &str| s.trim().parse::<u32>().unwrap_or(0);
    for line in lines {
        let Some((kind, rest)) = line.split_once('=') else {
            continue;
        };
        let f: Vec<&str> = rest.split('|').collect();
        match (kind, f.as_slice()) {
            ("id", [id]) => k.cluster_id = id.to_string(),
            ("node", [name, ready, version, ..]) => k.nodes.push(KubeNode {
                name: name.to_string(),
                ready: *ready == "True",
                version: version.to_string(),
            }),
            ("wl", [kind, ns, name, ready, desired, ..]) => {
                if let Some(kind) = WorkloadKind::parse(kind) {
                    k.workloads.push(Workload {
                        kind,
                        namespace: ns.to_string(),
                        name: name.to_string(),
                        ready: num(ready),
                        desired: num(desired),
                    });
                }
            }
            ("pod", [ns, name, phase, restarts, reasons, ..]) => k.problem_pods.push(Pod {
                namespace: ns.to_string(),
                name: name.to_string(),
                phase: phase.to_string(),
                restarts: restarts
                    .split_whitespace()
                    .map(num)
                    .fold(0, |a, b| a.saturating_add(b)),
                reason: reasons.split_whitespace().next().unwrap_or("").to_string(),
            }),
            ("pods", [n]) => k.pods_total = num(n),
            _ => {}
        }
    }
    (Some(k), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kube_without_access() {
        let lines = vec!["ERR kubectl found but no access to the cluster".to_string()];
        let (k, err) = parse_kube(&lines);
        assert!(k.is_none());
        assert!(err.unwrap().contains("no access"));
        let c = Cluster {
            kube_error: Some("x".into()),
            ..Default::default()
        };
        assert_eq!(c.badge().as_deref(), Some("k8s"));
    }
}
