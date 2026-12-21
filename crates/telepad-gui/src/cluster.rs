//! Docker Swarm and Kubernetes: the section of a host page and their pages.

use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use telepad_app::{ClusterKind, Msg, cluster_rows};
use telepad_core::cluster::{Kube, Swarm, SwarmNode, Workload};
use telepad_core::docker_actions::{NodeAction, ServiceAction, WorkloadAction};
use telepad_core::model::HostReport;

use crate::docker::host_link;
use crate::icons::{self, label};
use crate::menu::Item;
use crate::table::{Col, Table};
use crate::theme::pal;
use crate::ui::{Fold, P, wrap};

const TERMINAL_HINT: &str = "Opens a terminal that shows the command, runs it once confirmed";

/// True when the section has something to show.
pub fn has_cluster(r: &HostReport) -> bool {
    r.cluster.swarm.is_some() || r.cluster.kube.is_some() || r.cluster.kube_error.is_some()
}

/// The cluster section of a host page.
pub fn section(
    p: &P<'_>,
    r: &HostReport,
    host: usize,
    key: &str,
    shown_by: Option<&str>,
) -> Vec<AnyElement> {
    if let Some(alias) = shown_by {
        return vec![
            wrap()
                .child(p.note("Same cluster as"))
                .child(
                    p.link("same-cluster", alias.to_string())
                        .on_click(p.send(Msg::SelectAlias(alias.to_string()))),
                )
                .child(p.note("— shown there"))
                .into_any_element(),
        ];
    }
    let mut v = problems(p, r);
    if let Some(sw) = &r.cluster.swarm {
        v.extend(swarm(p, sw, host, key));
    }
    if let Some(e) = &r.cluster.kube_error {
        v.push(p.note(format!("Kubernetes: {e}")).into_any_element());
    }
    if let Some(k) = &r.cluster.kube {
        v.extend(kube(p, k, host, key));
    }
    v
}

fn problems(p: &P<'_>, r: &HostReport) -> Vec<AnyElement> {
    let red: Hsla = rgb(pal(p.cx).red).into();
    r.cluster
        .degraded()
        .into_iter()
        .map(|t| {
            label(icons::WARNING, t.to_string())
                .text_color(red)
                .into_any_element()
        })
        .collect()
}

/// The Kubernetes / Docker Swarm page (#84): every cluster once, with the
/// hosts Telepad reached it from.
pub fn page(p: &P<'_>, kind: ClusterKind) -> AnyElement {
    let m = p.m;
    let rows = cluster_rows(m, kind);
    let name = match kind {
        ClusterKind::Kube => "Kubernetes",
        ClusterKind::Swarm => "Docker Swarm",
    };
    let page = div()
        .id("cluster-page")
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(format!("{} {name} cluster(s)", rows.len())),
        );
    if rows.is_empty() {
        let why = if m.hosts.iter().all(|h| h.report.is_none()) {
            "No host has reported yet.".to_string()
        } else {
            format!("No {name} cluster found on your hosts.")
        };
        return page.child(p.note(why)).into_any_element();
    }
    page.children(rows.into_iter().filter_map(|row| {
        let h = m.hosts.get(row.host)?;
        let r = h.report.as_ref()?;
        let key = &h.entry.alias;
        let body = match kind {
            ClusterKind::Kube => r.cluster.kube.as_ref().map(|k| kube(p, k, row.host, key)),
            ClusterKind::Swarm => r.cluster.swarm.as_ref().map(|s| swarm(p, s, row.host, key)),
        };
        Some(
            div()
                .flex()
                .flex_none()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded(px(6.))
                .border_1()
                .border_color(p.cx.theme().border)
                .child(
                    wrap()
                        .child(p.note("Reached from"))
                        .children(row.hosts.iter().map(|&i| host_link(p, i, "cluster-host"))),
                )
                .children(problems(p, r))
                .children(body.into_iter().flatten()),
        )
    }))
    .into_any_element()
}

fn heading(text: &str) -> AnyElement {
    div()
        .pt_1()
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.to_string())
        .into_any_element()
}

fn hinted(items: Vec<Item>) -> Vec<Item> {
    let mut v = vec![Item::Label(TERMINAL_HINT.into()), Item::Sep];
    v.extend(items);
    v
}

fn node_items(p: &P<'_>, n: &SwarmNode, host: usize) -> Vec<Item> {
    NodeAction::ALL
        .into_iter()
        .filter(|a| a.available(&n.availability))
        .map(|action| {
            let msg = Msg::SwarmNode {
                host,
                node_id: n.id.clone(),
                action,
            };
            Item::new(p, icons::NETWORK, action.title(), msg)
        })
        .collect()
}

fn service_items(p: &P<'_>, service: &str, host: usize) -> Vec<Item> {
    ServiceAction::ALL
        .into_iter()
        .map(|action| {
            let msg = Msg::SwarmService {
                host,
                service: service.to_string(),
                action,
            };
            Item::new(p, icons::CONTAINER, action.title(), msg)
        })
        .collect()
}

fn stack_items(p: &P<'_>, stack: &str, host: usize) -> Vec<Item> {
    let msg = Msg::SwarmStackRemove {
        host,
        stack: stack.to_string(),
    };
    vec![Item::new(p, icons::TRASH, "Remove stack…", msg).color(pal(p.cx).red)]
}

fn workload_items(p: &P<'_>, w: &Workload, host: usize) -> Vec<Item> {
    WorkloadAction::ALL
        .into_iter()
        .filter(|a| *a != WorkloadAction::Scale || w.kind.scalable())
        .map(|action| {
            let msg = Msg::KubeWorkload {
                host,
                namespace: w.namespace.clone(),
                name: w.name.clone(),
                action,
            };
            Item::new(p, icons::STACK, action.title(), msg)
        })
        .collect()
}

/// How a column of the tables below is drawn.
#[derive(Clone, Copy)]
enum Ink {
    Weak(usize),
    /// Green when the row is in order, else red.
    Ok(usize),
    Amber(usize),
    Red(usize),
}

/// A table with coloured columns, and the actions of a row in its last
/// column and on right-click.
#[allow(clippy::too_many_arguments)]
fn table(
    p: &P<'_>,
    key: String,
    title: String,
    cols: Vec<Col>,
    cells: Vec<Vec<String>>,
    ink: &[Ink],
    ok: Vec<bool>,
    actions: Option<Rc<dyn Fn(&P<'_>, usize) -> Vec<Item>>>,
) -> AnyElement {
    let (ink, text, last) = (ink.to_vec(), Rc::new(cells.clone()), cols.len() - 1);
    let row_items = actions.clone();
    Table::new(p, key, title, cols, cells)
        .cell(move |row, col, p| {
            if let Some(items) = &actions
                && col == last
            {
                let items = items.clone();
                return Some(
                    p.menu_button(("menu", row), "Actions", move |p| hinted(items(p, row)))
                        .into_any_element(),
                );
            }
            let c = pal(p.cx);
            let color: Hsla = ink.iter().find_map(|i| match *i {
                Ink::Weak(n) if n == col => Some(p.weak()),
                Ink::Ok(n) if n == col => {
                    let good = ok.get(row).copied().unwrap_or(true);
                    Some(rgb(if good { c.green } else { c.red }).into())
                }
                Ink::Amber(n) if n == col => Some(rgb(c.amber).into()),
                Ink::Red(n) if n == col => Some(rgb(c.red).into()),
                _ => None,
            })?;
            let t = text.get(row)?.get(col)?.clone();
            Some(
                div()
                    .truncate()
                    .text_color(color)
                    .child(t)
                    .into_any_element(),
            )
        })
        .menu(move |row, _, p| {
            row_items
                .as_ref()
                .map(|f| hinted(f(p, row)))
                .unwrap_or_default()
        })
        .into_any_element()
}

fn cols(names: &[&'static str]) -> Vec<Col> {
    names
        .iter()
        .map(|n| match *n {
            "" => Col::action("", 36.),
            "Ports" => Col::new(*n).mono(),
            n => Col::new(n),
        })
        .collect()
}

fn swarm(p: &P<'_>, sw: &Swarm, host: usize, key: &str) -> Vec<AnyElement> {
    if !sw.manager {
        return vec![
            p.note("Swarm worker — nodes and services can only be read on a manager")
                .into_any_element(),
        ];
    }
    let mut v = vec![
        div()
            .child(format!(
                "Docker Swarm manager · {} node(s) · {} stack(s) · {} service(s)",
                sw.nodes.len(),
                sw.stacks.len(),
                sw.services.len()
            ))
            .into_any_element(),
        heading("Nodes"),
    ];
    let nodes = sw.nodes.clone();
    v.push(table(
        p,
        format!("swarm-nodes:{key}"),
        format!("Swarm nodes ({key})"),
        cols(&["Node", "Status", "Availability", "Manager", "Engine", ""]),
        sw.nodes
            .iter()
            .map(|n| {
                vec![
                    if n.is_self {
                        format!("{} (this host)", n.hostname)
                    } else {
                        n.hostname.clone()
                    },
                    n.status.clone(),
                    n.availability.clone(),
                    n.manager_status.clone(),
                    n.engine.clone(),
                    String::new(),
                ]
            })
            .collect(),
        &[Ink::Ok(1), Ink::Weak(4)],
        sw.nodes.iter().map(|n| n.status == "Ready").collect(),
        Some(Rc::new(move |p, row| node_items(p, &nodes[row], host))),
    ));
    v.push(heading("Services"));
    let names: Vec<String> = sw.services.iter().map(|s| s.name.clone()).collect();
    v.push(table(
        p,
        format!("swarm-services:{key}"),
        format!("Swarm services ({key})"),
        cols(&["Service", "Stack", "Mode", "Replicas", "Image", "Ports", ""]),
        sw.services
            .iter()
            .map(|s| {
                vec![
                    s.name.clone(),
                    s.stack.clone(),
                    s.mode.clone(),
                    format!("{}/{}", s.running, s.desired),
                    s.image.clone(),
                    s.ports.clone(),
                    String::new(),
                ]
            })
            .collect(),
        &[Ink::Weak(1), Ink::Weak(4), Ink::Ok(3)],
        sw.services.iter().map(|s| !s.degraded()).collect(),
        Some(Rc::new(move |p, row| service_items(p, &names[row], host))),
    ));
    if !sw.stacks.is_empty() {
        v.push(heading("Stacks"));
        let names: Vec<String> = sw.stacks.iter().map(|(n, _)| n.clone()).collect();
        v.push(table(
            p,
            format!("swarm-stacks:{key}"),
            format!("Swarm stacks ({key})"),
            cols(&["Stack", "Services", ""]),
            sw.stacks
                .iter()
                .map(|(name, n)| vec![name.clone(), n.to_string(), String::new()])
                .collect(),
            &[Ink::Weak(1)],
            Vec::new(),
            Some(Rc::new(move |p, row| stack_items(p, &names[row], host))),
        ));
    }
    if !sw.failing_tasks.is_empty() {
        v.push(heading("Tasks not running"));
        v.push(table(
            p,
            format!("swarm-tasks:{key}"),
            format!("Swarm tasks not running ({key})"),
            cols(&["Task", "Node", "State", "Error"]),
            sw.failing_tasks
                .iter()
                .map(|t| {
                    vec![
                        t.name.clone(),
                        t.node.clone(),
                        t.state.clone(),
                        t.error.clone(),
                    ]
                })
                .collect(),
            &[Ink::Amber(2), Ink::Weak(3)],
            Vec::new(),
            None,
        ));
    }
    v
}

fn kube(p: &P<'_>, k: &Kube, host: usize, key: &str) -> Vec<AnyElement> {
    let mut v = vec![
        div()
            .child(format!(
                "Kubernetes via {} · {} node(s) · {} namespace(s) · {} workload(s) · {} pod(s)",
                k.tool,
                k.nodes.len(),
                k.namespaces().len(),
                k.workloads.len(),
                k.pods_total
            ))
            .into_any_element(),
        heading("Nodes"),
        table(
            p,
            format!("kube-nodes:{key}"),
            format!("Kubernetes nodes ({key})"),
            cols(&["Node", "Ready", "Version"]),
            k.nodes
                .iter()
                .map(|n| {
                    vec![
                        n.name.clone(),
                        if n.ready { "Ready" } else { "Not ready" }.to_string(),
                        n.version.clone(),
                    ]
                })
                .collect(),
            &[Ink::Ok(1), Ink::Weak(2)],
            k.nodes.iter().map(|n| n.ready).collect(),
            None,
        ),
    ];
    let workloads = k.workloads.clone();
    let text = format!("Workloads ({})", k.workloads.len());
    let list = table(
        p,
        format!("kube-wl:{key}"),
        format!("Kubernetes workloads ({key})"),
        cols(&["Namespace", "Name", "Kind", "Ready", ""]),
        k.workloads
            .iter()
            .map(|w| {
                vec![
                    w.namespace.clone(),
                    w.name.clone(),
                    w.kind.singular().to_string(),
                    format!("{}/{}", w.ready, w.desired),
                    String::new(),
                ]
            })
            .collect(),
        &[Ink::Weak(0), Ink::Ok(3)],
        k.workloads.iter().map(|w| !w.degraded()).collect(),
        Some(Rc::new(move |p, row| {
            workload_items(p, &workloads[row], host)
        })),
    );
    v.push(
        Fold::new(
            SharedString::from(format!("workloads:{key}")),
            k.workloads.len() <= 60,
            move |_| {
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text.clone())
                    .into_any_element()
            },
        )
        .child(list)
        .into_any_element(),
    );
    if !k.problem_pods.is_empty() {
        v.push(heading("Problem pods"));
        v.push(table(
            p,
            format!("kube-pods:{key}"),
            format!("Kubernetes problem pods ({key})"),
            cols(&["Namespace", "Pod", "Phase", "Reason", "Restarts"]),
            k.problem_pods
                .iter()
                .map(|x| {
                    vec![
                        x.namespace.clone(),
                        x.name.clone(),
                        x.phase.clone(),
                        x.reason.clone(),
                        x.restarts.to_string(),
                    ]
                })
                .collect(),
            &[Ink::Weak(0), Ink::Red(3)],
            Vec::new(),
            None,
        ));
    }
    v
}
