//! Containers: the Docker section of a host page, and the Docker / Podman
//! page with every container of every host by stack.

use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::portainer::PtMsg;
use telepad_app::{Msg, StackRow, docker_stacks};
use telepad_core::docker_actions::{ContainerAction, StackAction};
use telepad_core::model::{Container, HostReport, Manager, PortainerRole};

use crate::hosts::{search_box, status_dot};
use crate::icons::{self, label};
use crate::menu::Item;
use crate::table::{Col, Table};
use crate::theme::{Ink, pal};
use crate::ui::{Fold, P, facts, tool, wrap};

const TERMINAL_HINT: &str = "Opens a terminal that shows the command, runs it after Enter";

/// Web page of a Portainer server on this host: https on 9443, http on 9000.
fn portainer_url(r: &HostReport, host: &str) -> Option<String> {
    let (_, c) = r
        .docker
        .portainer()
        .into_iter()
        .find(|(role, _)| *role == PortainerRole::Server)?;
    let port = |inside: u16| c.published.iter().find(|p| p.container_port == inside);
    match (port(9443), port(9000)) {
        (Some(p), _) => Some(format!("https://{host}:{}/", p.host_port)),
        (None, Some(p)) => Some(format!("http://{host}:{}/", p.host_port)),
        _ => None,
    }
}

/// The actions of a container: its ☰ and its right-click menu.
fn container_items(p: &P<'_>, c: &Container, host: usize, alias: &str) -> Vec<Item> {
    let red = pal(p.cx).danger;
    let mut items = vec![Item::Label(c.name.clone())];
    if let Some(t) = telepad_core::db::detect::container_target(alias, c) {
        items.push(Item::new(
            p,
            icons::DATABASE,
            format!("Open database ({})…", t.engine.title()),
            Msg::Db(telepad_app::db::DbMsg::Open(t)),
        ));
    }
    items.extend([Item::Sep, Item::Label(TERMINAL_HINT.into())]);
    for action in ContainerAction::ALL {
        if !action.available(&c.state) {
            continue;
        }
        let glyph = match action {
            ContainerAction::Shell => icons::TERMINAL,
            ContainerAction::Logs => icons::INFO,
            ContainerAction::Remove => icons::TRASH,
            ContainerAction::Restart => icons::REFRESH,
            _ => icons::CONTAINER,
        };
        let msg = Msg::DockerAction {
            host,
            container: c.id.clone(),
            action,
        };
        let item = Item::new(p, glyph, action.title(), msg);
        items.push(if action.destructive() {
            item.color(red)
        } else {
            item
        });
    }
    items.push(Item::Sep);
    items.push(Item::new(
        p,
        icons::COPY,
        "How it runs…",
        Msg::ShowRunInfo {
            host,
            container: c.id.clone(),
        },
    ));
    items
}

/// Compose actions of a stack, or the way to Portainer.
fn stack_controls(
    p: &P<'_>,
    r: &HostReport,
    stack: &str,
    manager: &Manager,
    host: usize,
    alias: &str,
    address: &str,
) -> Vec<AnyElement> {
    match manager {
        Manager::Compose { .. } => {
            let (red, stack) = (pal(p.cx).danger, stack.to_string());
            let core = p.core.clone();
            vec![
                p.button(("compose", host), icons::STACK, "Compose")
                    .compact()
                    .on_click(move |e, w, cx| {
                        let p = P::new(&core, cx);
                        let mut items = vec![Item::Label(TERMINAL_HINT.into()), Item::Sep];
                        items.extend(StackAction::ALL.into_iter().map(|action| {
                            let msg = Msg::StackAction {
                                host,
                                stack: stack.clone(),
                                action,
                            };
                            let item = Item::new(&p, icons::STACK, action.title(), msg);
                            if action.destructive() {
                                item.color(red)
                            } else {
                                item
                            }
                        }));
                        crate::menu::open(&core, &items, e.position(), w, cx);
                    })
                    .into_any_element(),
            ]
        }
        Manager::Portainer { .. } => {
            let open = Msg::Portainer(PtMsg::OpenStackFor {
                alias: alias.to_string(),
                name: stack.to_string(),
            });
            // Its Stack page in the registered Portainer of this host (#176).
            let page = p
                .button(("open-stack", host), icons::STACK, "Open stack")
                .compact()
                .tooltip(
                    "Its Stack page in Telepad: containers and editor, through the registered \
                     Portainer that manages this host",
                )
                .on_click(p.send(open));
            let there = match portainer_url(r, address) {
                Some(url) => p
                    .link(("in-portainer", host), "Open in Portainer")
                    .tooltip({
                        let tip = format!("{url}\nPortainer stacks are changed in Portainer");
                        move |w, cx| Tooltip::new(tip.clone()).build(w, cx)
                    })
                    .on_click(p.send(Msg::OpenUrl(url)))
                    .into_any_element(),
                None => p
                    .note("change it in Portainer")
                    .id(("elsewhere", host))
                    .tooltip(|w, cx| {
                        Tooltip::new("Managed by a Portainer server elsewhere (agent on this host)")
                            .build(w, cx)
                    })
                    .into_any_element(),
            };
            vec![page.into_any_element(), there]
        }
        Manager::Standalone => Vec::new(),
    }
}

fn host_ports(c: &Container) -> String {
    let mut v: Vec<String> = Vec::new();
    for p in &c.published {
        let s = p.host_port.to_string();
        if !v.contains(&s) {
            v.push(s);
        }
    }
    v.join(", ")
}

/// Runtime, and how this host's containers are managed.
pub fn summary(p: &P<'_>, r: &HostReport, host_ip: &str) -> Div {
    let runtime = match r.docker.runtime.as_str() {
        "" => "unknown".to_string(),
        s => s.to_string(),
    };
    let portainer = r.docker.portainer();
    let mut lines = div().flex().flex_col().gap_0p5();
    if portainer.is_empty() {
        lines =
            lines.child("No Portainer on this host — stacks run via docker compose or docker run");
    }
    for (role, c) in portainer {
        let ports = host_ports(c);
        let text = match role {
            PortainerRole::Server => format!(
                "Portainer server ({}) — manages this host through the local socket{}{}",
                c.name,
                if c.mounts_socket {
                    " /var/run/docker.sock"
                } else {
                    ""
                },
                if ports.is_empty() {
                    String::new()
                } else {
                    format!(" · UI on host port {ports}")
                }
            ),
            PortainerRole::Agent => format!(
                "Portainer agent ({}) — managed by a remote Portainer server via {host_ip}:{}",
                c.name,
                if ports.is_empty() {
                    "9001".to_string()
                } else {
                    ports
                }
            ),
        };
        lines = lines.child(p.color(pal(p.cx).special, text));
    }
    let (mut pt, mut cp, mut st) = (0, 0, 0);
    for (_, cs) in r.docker.stacks() {
        match r.docker.stack_manager(&cs) {
            Manager::Portainer { .. } => pt += 1,
            Manager::Compose { .. } => cp += 1,
            Manager::Standalone => st += cs.len(),
        }
    }
    lines = lines.child(p.note(format!(
        "{pt} Portainer stack(s) · {cp} docker compose stack(s) · {st} standalone container(s)"
    )));
    facts(vec![
        ("Runtime".into(), runtime.into_any_element()),
        ("Management".into(), lines.into_any_element()),
    ])
}

fn manager_text(p: &P<'_>, m: &Manager) -> Div {
    let c = pal(p.cx);
    match m {
        Manager::Portainer { stack_id } => {
            p.color(c.special, format!("Portainer stack #{stack_id}"))
        }
        Manager::Compose { dir, files } => {
            let file = files.rsplit(['/', '\\']).next().unwrap_or(files);
            let file = match file {
                "" => String::new(),
                f => format!(" ({f})"),
            };
            p.color(c.highlight, format!("docker compose in {dir}{file}"))
        }
        Manager::Standalone => p.color(c.muted, "docker run (no compose)"),
    }
}

/// `2491→443/tcp` for published ports (IPv4 / IPv6 merged), then internal ones.
fn container_ports(c: &Container) -> (String, String) {
    let mut published: Vec<String> = Vec::new();
    for p in &c.published {
        let local = p.host_ip == "127.0.0.1" || p.host_ip == "::1";
        let s = format!(
            "{}→{}/{}{}",
            p.host_port,
            p.container_port,
            p.proto,
            if local { " (local)" } else { "" }
        );
        if !published.contains(&s) {
            published.push(s);
        }
    }
    let internal: Vec<&str> = c
        .ports
        .split(',')
        .map(str::trim)
        .filter(|x| !x.is_empty() && !x.contains("->"))
        .collect();
    (published.join(", "), internal.join(", "))
}

/// Green when all run, grey when none does, amber in between.
fn running_color(p: &P<'_>, running: usize, total: usize) -> Ink {
    let c = pal(p.cx);
    if running == total {
        c.success
    } else if running == 0 {
        c.muted
    } else {
        c.warning
    }
}

/// The stacks of a host. `host`: inventory index; `None` for My Computer
/// (#129): no actions, only "Open database".
pub fn stacks(
    p: &P<'_>,
    r: &HostReport,
    host: Option<usize>,
    alias: &str,
    address: &str,
) -> Vec<AnyElement> {
    r.docker
        .stacks()
        .into_iter()
        .map(|(stack, containers)| {
            let running = containers.iter().filter(|c| c.running()).count();
            let name = if stack.is_empty() {
                "(standalone)"
            } else {
                stack
            };
            let color = running_color(p, running, containers.len());
            let text = format!("{name}   {running}/{} running", containers.len());
            let manager = r.docker.stack_manager(&containers);
            let controls = host.map(|h| stack_controls(p, r, stack, &manager, h, alias, address));
            let head = move |_| {
                label(icons::STACK, text.clone())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color)
                    .into_any_element()
            };
            Fold::new(SharedString::from(format!("stack:{stack}")), true, head)
                .beside(manager_text(p, &manager))
                .beside(wrap().children(controls.into_iter().flatten()))
                .child(container_table(p, r, host, alias, stack, &containers))
                .into_any_element()
        })
        .collect()
}

/// The containers of one stack (#153: sort, filter, menu).
fn container_table(
    p: &P<'_>,
    r: &HostReport,
    host: Option<usize>,
    alias: &str,
    stack: &str,
    containers: &[&Container],
) -> Table {
    let cols = vec![
        Col::action("", 24.),
        Col::new("Container"),
        Col::new("Image"),
        Col::new("Status"),
        Col::new("IP address").mono(),
        Col::new("Host port → container").mono(),
        Col::new("Internal").mono(),
        Col::action("", 36.),
    ];
    let cells = containers
        .iter()
        .map(|c| {
            let ips: Vec<String> = c
                .networks
                .iter()
                .filter(|(_, ip)| !ip.is_empty())
                .map(|(n, ip)| format!("{ip} ({n})"))
                .collect();
            let (published, internal) = container_ports(c);
            vec![
                String::new(),
                c.name.clone(),
                c.image.clone(),
                c.status.clone(),
                ips.join(", "),
                published,
                internal,
                String::new(),
            ]
        })
        .collect();
    let rows: Rc<Vec<Container>> = Rc::new(containers.iter().map(|c| (*c).clone()).collect());
    // Databases published on this computer open on 127.0.0.1 (#129).
    let local = match host {
        None => telepad_core::local::db_targets(r),
        Some(_) => Vec::new(),
    };
    let (alias, menu_rows) = (alias.to_string(), rows.clone());
    let menu_alias = alias.clone();
    Table::new(
        p,
        format!("docker:{alias}:{stack}"),
        format!("Containers of {alias} {stack}"),
        cols,
        cells,
    )
    .cell(move |row, col, p| {
        let c = rows.get(row)?;
        let colors = pal(p.cx);
        Some(match col {
            0 => div()
                .size(px(9.))
                .rounded_full()
                .bg(if c.running() {
                    colors.success
                } else {
                    colors.muted
                })
                .into_any_element(),
            1 => {
                let name = div()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(c.name.clone())
                    .when(c.is_nginx(), |d| d.text_color(colors.info))
                    .when(c.portainer_role().is_some(), |d| {
                        d.text_color(colors.special)
                    });
                if c.mounts_socket {
                    name.id(("name", row))
                        .tooltip(|w, cx| Tooltip::new("Mounts the Docker socket").build(w, cx))
                        .into_any_element()
                } else {
                    name.into_any_element()
                }
            }
            2 => p.note(c.image.clone()).truncate().into_any_element(),
            6 => p
                .mono(container_ports(c).1)
                .text_color(p.weak())
                .truncate()
                .into_any_element(),
            7 => match host {
                Some(host) => {
                    let (rows, alias) = (rows.clone(), alias.clone());
                    p.menu_button(
                        ("menu", row),
                        "Shell, logs, start / stop… and how it runs",
                        move |p| container_items(p, &rows[row], host, &alias),
                    )
                    .into_any_element()
                }
                None => {
                    let t = local.iter().find(|t| t.container == c.name)?.clone();
                    let tip = format!(
                        "Open {} on 127.0.0.1:{} — tables, data, queries",
                        t.engine.title(),
                        t.port
                    );
                    tool(("db", row), icons::DATABASE, tip)
                        .on_click(p.send(Msg::Db(telepad_app::db::DbMsg::Open(t))))
                        .into_any_element()
                }
            },
            _ => return None,
        })
    })
    .menu(move |row, _, p| match (host, menu_rows.get(row)) {
        (Some(host), Some(c)) => container_items(p, c, host, &menu_alias),
        _ => Vec::new(),
    })
}

/// The Docker / Podman page.
pub fn page(p: &P<'_>) -> AnyElement {
    let (m, filter) = (p.m, &p.d.filter);
    let rows = docker_stacks(m, filter);
    let with_docker = m
        .hosts
        .iter()
        .filter(|h| {
            h.report
                .as_ref()
                .is_some_and(|r| r.docker.unavailable.is_none() && !r.rdp_only)
        })
        .count();
    let containers: usize = rows.iter().map(|r| r.containers.len()).sum();
    let running: usize = rows.iter().map(StackRow::running).sum();
    let stacks = rows.iter().filter(|r| !r.name.is_empty()).count();
    let head = wrap()
        .child(search_box(p))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(format!(
            "{stacks} stack(s) · {containers} container(s), {running} running · {with_docker} \
             host(s) with Docker / Podman"
        )))
        .when(!filter.is_empty(), |d| {
            d.child(p.note(format!("matching “{filter}”")))
        });
    let empty = rows.is_empty().then(|| {
        p.note(if m.hosts.iter().all(|h| h.report.is_none()) {
            "No host has reported yet."
        } else if filter.is_empty() {
            "No containers on any host."
        } else {
            "No stack, container, image or host matches the search."
        })
    });
    let shown: Vec<Shown> = rows.iter().map(|r| Shown::of(m, r)).collect();
    div()
        .size_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(head)
        .children(empty)
        .child(div().flex_1().min_h_0().relative().child(Stacks {
            core: p.core.clone(),
            shown: Rc::new(shown),
        }))
        .into_any_element()
}

/// A stack as the page shows it, without borrowing the model.
struct Shown {
    name: String,
    running: usize,
    total: usize,
    /// Host index and the indexes of its containers in this stack.
    hosts: Vec<(usize, Vec<usize>)>,
}

impl Shown {
    fn of(m: &telepad_app::Model, row: &StackRow<'_>) -> Self {
        let hosts = row
            .hosts()
            .into_iter()
            .map(|i| {
                let all = m.hosts.get(i).and_then(|h| h.report.as_ref());
                let at = row
                    .containers
                    .iter()
                    .filter(|(h, _)| *h == i)
                    .filter_map(|(_, c)| {
                        all?.docker
                            .containers
                            .iter()
                            .position(|x| std::ptr::eq(x, *c))
                    })
                    .collect();
                (i, at)
            })
            .collect();
        Self {
            name: row.name.to_string(),
            running: row.running(),
            total: row.containers.len(),
            hosts,
        }
    }
}

/// One line of the list: the head of a stack, or one of its hosts (`last`
/// closes the stack's box).
#[derive(Clone, Copy)]
enum Line {
    Head {
        stack: usize,
        last: bool,
    },
    Host {
        stack: usize,
        host: usize,
        last: bool,
    },
}

/// Every stack in a list that builds only the part on screen (#296): with
/// hundreds of containers, building them all took longer than a frame.
#[derive(IntoElement)]
struct Stacks {
    core: Entity<crate::core::Core>,
    shown: Rc<Vec<Shown>>,
}

impl RenderOnce for Stacks {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let folded = window.use_keyed_state("docker-folded", cx, |_, _| {
            std::collections::HashSet::<String>::new()
        });
        let state = window.use_keyed_state("docker-stacks", cx, |_, _| {
            (ListState::new(0, ListAlignment::Top, px(600.)), 0u64)
        });
        let mut lines = Vec::new();
        for (k, s) in self.shown.iter().enumerate() {
            let shut = folded.read(cx).contains(&s.name);
            let n = if shut { 0 } else { s.hosts.len() };
            lines.push(Line::Head {
                stack: k,
                last: n == 0,
            });
            for h in 0..n {
                lines.push(Line::Host {
                    stack: k,
                    host: h,
                    last: h + 1 == n,
                });
            }
        }
        // Measured again only when the lines change: measuring asks for
        // another frame, so doing it every time would never stop.
        let sig = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for s in self.shown.iter() {
                (&s.name, s.running, s.total, &s.hosts).hash(&mut h);
            }
            for l in &lines {
                match *l {
                    Line::Head { stack, last } => (0u8, stack, last).hash(&mut h),
                    Line::Host { stack, host, last } => (1u8, stack, host, last).hash(&mut h),
                }
            }
            h.finish()
        };
        let list_state = state.update(cx, |(list, seen), _| {
            if *seen != sig {
                *seen = sig;
                if list.item_count() == lines.len() {
                    list.remeasure_items(0..lines.len());
                } else {
                    list.splice(0..list.item_count(), lines.len());
                }
            }
            list.clone()
        });
        let (core, shown) = (self.core, self.shown);
        let scroll = list_state.clone();
        let items = list(list_state, move |ix, _, cx| {
            let p = P::new(&core, cx);
            match lines.get(ix).copied() {
                Some(Line::Head { stack, last }) => match shown.get(stack) {
                    Some(s) => stack_head(&p, s, &folded, last).into_any_element(),
                    None => div().into_any_element(),
                },
                Some(Line::Host { stack, host, last }) => {
                    match shown.get(stack).and_then(|s| Some((s, s.hosts.get(host)?))) {
                        Some((s, (i, at))) => stack_host(&p, s, *i, at, last).into_any_element(),
                        None => div().into_any_element(),
                    }
                }
                None => div().into_any_element(),
            }
        });
        div()
            .id("docker-page")
            .size_full()
            .child(items.size_full())
            .vertical_scrollbar(&scroll)
    }
}

/// The box around a stack, cut into list lines: `first` / `last` close it.
fn stack_box(p: &P<'_>, first: bool, last: bool) -> Div {
    let border = p.cx.theme().border;
    let r = px(6.);
    div()
        .flex()
        .flex_col()
        .gap_1()
        .px_2()
        .border_l_1()
        .border_r_1()
        .border_color(border)
        .when(first, |d| d.pt_2().border_t_1().rounded_t(r))
        .when(last, |d| d.pb_2().border_b_1().rounded_b(r))
}

/// A stack's head: open / close, how many run, on which hosts.
fn stack_head(
    p: &P<'_>,
    s: &Shown,
    folded: &Entity<std::collections::HashSet<String>>,
    last: bool,
) -> Div {
    let color = running_color(p, s.running, s.total);
    let (title, glyph) = if s.name.is_empty() {
        ("Standalone containers".to_string(), icons::CONTAINER)
    } else {
        (s.name.clone(), icons::STACK)
    };
    let open = !folded.read(p.cx).contains(&s.name);
    let (name, folded) = (s.name.clone(), folded.clone());
    let head = wrap()
        .child(
            div()
                .id(SharedString::from(format!("overview:{}", s.name)))
                .role(Role::Button)
                .test_support()
                .aria_label(SharedString::from(title.clone()))
                .flex()
                .items_center()
                .gap_1()
                .cursor_pointer()
                .child(crate::icons::icon(if open {
                    icons::CARET_DOWN
                } else {
                    icons::CARET_RIGHT
                }))
                .child(
                    label(glyph, title)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(15.)),
                )
                .on_click(move |_, _, cx| {
                    folded.update(cx, |set, cx| {
                        if !set.remove(&name) {
                            set.insert(name.clone());
                        }
                        cx.notify();
                    });
                }),
        )
        .child(p.color(color, format!("{}/{} running", s.running, s.total)))
        .child(p.note(format!("on {} host(s):", s.hosts.len())))
        .child(wrap().children(s.hosts.iter().map(|(i, _)| host_link(p, *i, "top"))));
    div()
        .when(last, |d| d.pb_2())
        .child(stack_box(p, true, last).child(head))
}

/// One host of a stack: its line and the table of its containers there.
fn stack_host(p: &P<'_>, s: &Shown, i: usize, at: &[usize], last: bool) -> Div {
    let outer = div().when(last, |d| d.pb_2());
    let Some(h) = p.m.hosts.get(i) else {
        return outer;
    };
    let Some(r) = &h.report else {
        return outer;
    };
    let cs: Vec<&Container> = at
        .iter()
        .filter_map(|&k| r.docker.containers.get(k))
        .collect();
    let mut line = wrap()
        .pt_1()
        .child(status_dot(p, h))
        .child(host_link(p, i, "block"));
    if !s.name.is_empty() {
        let manager = r.docker.stack_manager(&cs);
        let alias = &h.entry.alias;
        let address = if h.entry.hostname.is_empty() {
            alias
        } else {
            &h.entry.hostname
        };
        line = line
            .child(manager_text(p, &manager))
            .children(stack_controls(p, r, &s.name, &manager, i, alias, address));
    }
    outer.child(
        stack_box(p, false, last).child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .pl_4()
                .child(line)
                .child(container_table(p, r, Some(i), &h.entry.alias, &s.name, &cs)),
        ),
    )
}

/// A host's name that opens its page.
pub fn host_link(p: &P<'_>, i: usize, id: &'static str) -> AnyElement {
    let Some(h) = p.m.hosts.get(i) else {
        return div().into_any_element();
    };
    let podman = h.report.as_ref().is_some_and(|r| r.docker.is_podman());
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(
            p.link((id, i), h.entry.alias.clone())
                .font_weight(FontWeight::SEMIBOLD)
                .tooltip(|w, cx| Tooltip::new("Open this host").build(w, cx))
                .on_click(p.send(Msg::Select(Some(i)))),
        )
        .when(podman, |d| d.child(p.note("(podman)").text_size(px(12.))))
        .into_any_element()
}
