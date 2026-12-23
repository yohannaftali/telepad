//! Terminals: SSH, Docker, Swarm, Kubernetes, BMC.

use super::*;
use crate::state::Drafts;

/// Terminals and container actions.
pub(super) fn containers(
    m: &mut Model,
    d: &mut Drafts,
    fx: &mut Vec<Effect>,
    now: Instant,
    msg: Msg,
) {
    match msg {
        Msg::Ssh(i) => {
            if let Some(h) = m.hosts.get(i) {
                fx.push(match h.entry.access {
                    Access::Rdp => Effect::OpenRdp(h.entry.clone()),
                    Access::Ssh => Effect::OpenSsh(h.entry.clone()),
                });
            }
        }
        Msg::CopySsh(i) => {
            if let Some(h) = m.hosts.get(i) {
                fx.push(Effect::CopySshCommand(h.entry.clone()));
            }
        }
        Msg::BmcSetup(i) => {
            if let Some(h) = m.hosts.get(i) {
                fx.push(Effect::OpenBmcSetup(h.entry.clone()));
            }
        }
        Msg::DockerAction {
            host,
            container,
            action,
        } => {
            let found = m.hosts.get(host).and_then(|h| {
                let c = h
                    .report
                    .as_ref()?
                    .docker
                    .containers
                    .iter()
                    .find(|c| c.id == container)?;
                Some((h.entry.clone(), Plan::container(c, action)))
            });
            match found {
                Some((entry, Ok(plan))) => fx.push(Effect::OpenDockerAction(entry, plan)),
                Some((_, Err(e))) => say(m, now, e),
                None => say(m, now, "That container is gone; refresh the host"),
            }
        }
        Msg::StackAction {
            host,
            stack,
            action,
        } => {
            let found = m.hosts.get(host).and_then(|h| {
                let d = &h.report.as_ref()?.docker;
                let cs: Vec<&Container> =
                    d.containers.iter().filter(|c| c.stack == stack).collect();
                let first = cs.first()?;
                let plan = match d.stack_manager(&cs) {
                    Manager::Portainer { .. } => Err(format!(
                        "{stack} is a Portainer stack: change it in Portainer"
                    )),
                    Manager::Standalone => Err(format!("{stack} is not a compose stack")),
                    Manager::Compose { .. } => {
                        ComposeProject::from_container(first).and_then(|p| Plan::stack(&p, action))
                    }
                };
                Some((h.entry.clone(), plan))
            });
            match found {
                Some((entry, Ok(plan))) => fx.push(Effect::OpenDockerAction(entry, plan)),
                Some((_, Err(e))) => say(m, now, e),
                None => say(m, now, "That stack is gone; refresh the host"),
            }
        }
        Msg::ShowRunInfo { host, container } => {
            let found = m.hosts.get(host).and_then(|h| {
                let c = h
                    .report
                    .as_ref()?
                    .docker
                    .containers
                    .iter()
                    .find(|c| c.id == container)?;
                Some((h.entry.clone(), c.clone()))
            });
            if let Some((entry, c)) = found {
                d.run_info = Some(RunInfoView::Loading {
                    host: entry.alias.to_string(),
                    container: c.name.clone(),
                });
                fx.push(Effect::FetchRunInfo(entry, Box::new(c)));
            }
        }
        Msg::CloseRunInfo => d.run_info = None,
        Msg::SwarmService {
            host,
            service,
            action,
        } => {
            let plan = swarm(m, host).map(|(e, sw)| {
                let ok = sw.services.iter().any(|s| s.name == service);
                (
                    e,
                    if ok {
                        Plan::swarm_service(&service, action)
                    } else {
                        Err(gone("service"))
                    },
                )
            });
            open_plan(m, now, fx, plan);
        }
        Msg::SwarmStackRemove { host, stack } => {
            let plan = swarm(m, host).map(|(e, sw)| {
                let ok = sw.stacks.iter().any(|(s, _)| *s == stack);
                (
                    e,
                    if ok {
                        Plan::swarm_stack_remove(&stack)
                    } else {
                        Err(gone("stack"))
                    },
                )
            });
            open_plan(m, now, fx, plan);
        }
        Msg::SwarmNode {
            host,
            node_id,
            action,
        } => {
            let plan = swarm(m, host).map(|(e, sw)| {
                let plan = match sw.nodes.iter().find(|n| n.id == node_id) {
                    Some(n) => Plan::swarm_node(&n.id, &n.hostname, action),
                    None => Err(gone("node")),
                };
                (e, plan)
            });
            open_plan(m, now, fx, plan);
        }
        Msg::KubeWorkload {
            host,
            namespace,
            name,
            action,
        } => {
            let plan = m.hosts.get(host).and_then(|h| {
                let k = h.report.as_ref()?.cluster.kube.as_ref()?;
                let plan = match k
                    .workloads
                    .iter()
                    .find(|w| w.namespace == namespace && w.name == name)
                {
                    Some(w) => Plan::kube_workload(&k.tool, w, action),
                    None => Err(gone("workload")),
                };
                Some((h.entry.clone(), plan))
            });
            open_plan(m, now, fx, plan);
        }
        Msg::RunInfoLoaded(info) => {
            // Ignore a late answer for a window that was closed or replaced.
            if matches!(&d.run_info, Some(RunInfoView::Loading { container, .. }) if *container == info.container)
            {
                d.run_info = Some(RunInfoView::Ready(info));
            }
        }
        other => debug_assert!(false, "not here: {other:?}"),
    }
}
