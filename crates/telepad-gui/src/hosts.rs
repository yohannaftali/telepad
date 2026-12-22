//! The Hosts page: every host as a table or as cards, live.
//! Also the hosts of one group or cluster, and a host's right-click menu.

use std::rc::Rc;
use std::time::Instant;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::Button;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::grid::{self, Dir};
use telepad_app::sets::{StMsg, list, shown_name};
use telepad_app::{
    Flag, FlagKind, HostState, Model, Msg, Sort, SortKey, can_reorder, drop_index, fullest_disk,
    hottest, overview_rows, state_flags,
};
use telepad_core::config::{Access, SetKind};
use telepad_core::model::{HostReport, PortainerRole, human_kb};

use crate::icons::{self, icon, label};
use crate::menu::{self, Item};
use crate::table::{Col, Controlled, Kind, Table};
use crate::theme::pal;
use crate::ui::{P, Part};

/// Columns before Group / Cluster and Updated.
const COLUMNS: [SortKey; 11] = [
    SortKey::Status,
    SortKey::Host,
    SortKey::Description,
    SortKey::Address,
    SortKey::Os,
    SortKey::Flags,
    SortKey::Cpu,
    SortKey::Memory,
    SortKey::Disk,
    SortKey::Temp,
    SortKey::Docker,
];

fn keys(extra: &[SetKind]) -> Vec<SortKey> {
    let extra = extra.iter().map(|k| match k {
        SetKind::Group => SortKey::Group,
        SetKind::Cluster => SortKey::Cluster,
    });
    COLUMNS
        .into_iter()
        .chain(extra)
        .chain([SortKey::Updated])
        .collect()
}

/// The OS column never gets narrower: the icon and the longest
/// [`ReadErrorKind::label`](telepad_core::collector::ReadErrorKind::label) fit (#303).
const OS_LEAST: f32 = 164.0;

fn column(key: SortKey) -> Col {
    let title = match key {
        SortKey::Status => "",
        SortKey::Temp => "Temp",
        k => k.title(),
    };
    let name = key.title().to_lowercase();
    let col = Col::new(title).named(key.title()).tip(format!(
        "Click to sort by {name} (again to reverse, a third time for inventory order). Columns \
         fit the page by themselves; drag a border to set a width, double-click it to go back \
         to automatic."
    ));
    match key {
        SortKey::Status => col.width(46.),
        SortKey::Os => col.beside(22.).least(OS_LEAST).grow(),
        SortKey::Description | SortKey::Docker => col.grow(),
        SortKey::Host => col.keep(),
        SortKey::Cpu => col.width(90.).least(56.),
        SortKey::Memory => col.width(170.).least(100.),
        SortKey::Disk => col.width(150.).least(90.),
        SortKey::Flags => col.width(170.).grow(),
        // The pause sign.
        SortKey::Updated => col.beside(16.),
        _ => col,
    }
}

/// Hosts in display order: search and sort, then only one group / cluster.
pub fn view_rows(m: &Model, filter: &str, sort: Sort, only: Option<(SetKind, &str)>) -> Vec<usize> {
    let mut rows = overview_rows(m, filter, sort);
    if let Some((kind, name)) = only {
        rows.retain(|&i| m.hosts[i].entry.set(kind).eq_ignore_ascii_case(name));
    }
    rows
}

/// The Hosts page.
pub fn page(p: &P<'_>) -> AnyElement {
    let cards_on = p.d.overview_cards;
    div()
        .size_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(toolbar(p))
        .child(if cards_on {
            cards(p, &view_rows(p.m, &p.d.filter, p.d.sort, None))
        } else {
            let extra: Vec<SetKind> = p.d.sets.hosts_columns.iter().copied().collect();
            div()
                .flex_1()
                .min_h_0()
                .child(table(p, &p.d.filter, None, &extra, 0))
                .into_any_element()
        })
        .into_any_element()
}

fn toolbar(p: &P<'_>) -> Div {
    let d = p.d;
    let bar = div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(search_box(p))
        .child(p.note("View"))
        .child(
            view_button(p, icons::OVERVIEW, "Table", !d.overview_cards)
                .on_click(p.send(Msg::SetOverviewCards(false))),
        )
        .child(
            view_button(p, icons::GAUGE, "Cards", d.overview_cards)
                .on_click(p.send(Msg::SetOverviewCards(true))),
        );
    if d.overview_cards {
        return bar.child(p.note("Sort by")).children(card_sort(p));
    }
    let why = match (d.filter.trim().is_empty(), d.sort.key.is_none()) {
        (true, true) => None,
        (false, true) => Some("clear the search"),
        (true, false) => Some("click the sorted header until its arrow is gone"),
        (false, false) => {
            Some("clear the search and click the sorted header until its arrow is gone")
        }
    };
    bar.children(SetKind::ALL.map(|kind| {
        Checkbox::new(kind.title())
            .label(kind.title())
            .tooltip(format!("Show the {} column", kind.as_str()))
            .checked(d.sets.hosts_columns.contains(&kind))
            .on_click(p.edit(move |d, on: &bool| {
                if *on {
                    d.sets.hosts_columns.insert(kind);
                } else {
                    d.sets.hosts_columns.remove(&kind);
                }
            }))
    }))
    .children(why.map(|why| {
        p.note("")
            .text_size(px(12.))
            .child(label(icons::GRIP, format!("To reorder hosts, {why}")))
    }))
}

/// Half of the Table / Cards switch.
pub fn view_button(p: &P<'_>, glyph: &'static str, text: &'static str, on: bool) -> impl Part {
    let t = p.cx.theme();
    label(glyph, text)
        .id(text)
        .role(Role::Button)
        .aria_label(text)
        .h(px(26.))
        .px_2()
        .rounded(px(4.))
        .cursor_pointer()
        .map(|d| {
            if on {
                d.bg(t.sidebar_primary)
                    .text_color(t.sidebar_primary_foreground)
            } else {
                d.hover(|s| s.bg(t.accent))
            }
        })
        .test_support()
}

/// The search box of the Hosts and Docker pages.
pub fn search_box(p: &P<'_>) -> Div {
    div().w(px(230.)).child(
        p.field("filter", &p.d.filter, |d, text| d.filter = text)
            .placeholder("Search host, IP, OS, container"),
    )
}

/// The cards' order: a list of keys, and its direction.
fn card_sort(p: &P<'_>) -> Vec<AnyElement> {
    let now = p.d.sort;
    let core = p.core.clone();
    let choose = Button::new("card-sort")
        .outline()
        .label(now.key.map_or("Inventory order", SortKey::title))
        .dropdown_caret(true)
        .dropdown_menu(move |menu, _, _| {
            let item = |text: &'static str, to: Sort, on: bool| {
                let core = core.clone();
                PopupMenuItem::new(text)
                    .checked(on)
                    .on_click(move |_, _, cx| {
                        core.update(cx, |c, cx| c.send(Msg::SetSort(to), cx));
                    })
            };
            let first = item("Inventory order", Sort::default(), now.key.is_none());
            SortKey::ALL
                .into_iter()
                .fold(menu.scrollable(true).item(first), |menu, key| {
                    let to = Sort {
                        key: Some(key),
                        descending: key.starts_descending(),
                    };
                    menu.item(item(key.title(), to, now.key == Some(key)))
                })
        });
    let mut v = vec![choose.into_any_element()];
    if now.key.is_some() {
        let (glyph, text) = if now.descending {
            (icons::CARET_DOWN, "Highest / Z first")
        } else {
            (icons::CARET_UP, "Lowest / A first")
        };
        let to = Sort {
            descending: !now.descending,
            ..now
        };
        v.push(
            p.button("card-dir", glyph, text)
                .tooltip("Click to reverse")
                .on_click(p.send(Msg::SetSort(to)))
                .into_any_element(),
        );
    }
    v
}

/// A hosts table: every host, or those of one group / cluster.
pub fn table(
    p: &P<'_>,
    filter: &str,
    only: Option<(SetKind, &str)>,
    extra: &[SetKind],
    salt: u64,
) -> Table {
    let (m, d) = (p.m, p.d);
    let key = format!("hosts:{salt}");
    let keys = Rc::new(keys(extra));
    let all = view_rows(m, filter, d.sort, only);
    let mut filters = d
        .tables
        .get(&key)
        .map(|s| s.filters.clone())
        .unwrap_or_default();
    filters.resize(keys.len(), String::new());
    let filtered = filters.iter().any(|f| !f.trim().is_empty());
    let rows: Vec<usize> = all
        .iter()
        .copied()
        .filter(|&i| {
            !filtered || {
                let h = &m.hosts[i];
                let cells: Vec<String> = keys.iter().map(|&k| cell_text(m, h, k)).collect();
                grid::row_matches(&cells, &filters)
            }
        })
        .collect();
    let title = match only {
        Some((kind, "")) => format!("Hosts - {}", kind.none_name()),
        Some((_, name)) => format!("Hosts - {name}"),
        None => "Hosts".to_string(),
    };
    let sort = keys.iter().enumerate().find_map(|(c, &k)| {
        let dir = if d.sort.direction(k)? {
            Dir::Desc
        } else {
            Dir::Asc
        };
        Some((c, dir))
    });
    // Dragging rows changes the inventory order: only on the full list.
    let reorder = only.is_none() && can_reorder(filter, false, d.sort) && !filtered;
    let (core, model) = (p.core.clone(), p.core.clone());
    let (k1, k2, k3, k4) = (keys.clone(), keys.clone(), keys.clone(), keys.clone());
    let cols = keys.iter().map(|&k| column(k)).collect();
    Table::controlled(
        p,
        key.clone(),
        title,
        cols,
        Controlled {
            sort,
            on_sort: Rc::new(move |c, cx| {
                let msg = Msg::SortBy(k1[c]);
                core.update(cx, |core, cx| core.send(msg, cx));
            }),
            filters: Some(filters),
            set_filter: Rc::new(move |d, c, text| {
                *d.tables.entry(key.clone()).or_default().filter_mut(c) = text;
            }),
            rows: Rc::new(rows),
            all: Some(Rc::new(all)),
            text: Rc::new(move |i, c, cx| {
                let m = &model.read(cx).state.model;
                m.hosts
                    .get(i)
                    .map_or(String::new(), |h| cell_text(m, h, k2[c]))
            }),
        },
    )
    .kind(Kind::Fill)
    .row_h(30.)
    .cell(move |i, c, p| {
        let h = p.m.hosts.get(i)?;
        cell(p, h, i, k3[c], reorder)
    })
    .menu(|i, _, p| host_menu(p, i))
    // A host's group / cluster opens its hosts page (#163); an empty cell,
    // like every other cell, opens the host.
    .on_click(move |i, c, p| {
        let h = p.m.hosts.get(i)?;
        let kind = match k4[c] {
            SortKey::Group => Some(SetKind::Group),
            SortKey::Cluster => Some(SetKind::Cluster),
            _ => None,
        };
        Some(match kind.map(|k| (k, h.entry.set(k))) {
            Some((kind, name)) if !name.is_empty() => Msg::Sets(StMsg::OpenHosts {
                kind,
                name: name.to_string(),
            }),
            _ => Msg::Select(Some(i)),
        })
    })
    .map(|t| {
        if reorder {
            t.reorder(|from, onto, below| {
                Some(Msg::MoveHost {
                    from,
                    to: drop_index(from, onto, below),
                })
            })
        } else {
            t
        }
    })
}

/// Text of a cell: filters, exports and screen readers use it.
pub fn cell_text(m: &Model, h: &HostState, key: SortKey) -> String {
    let r = h.report.as_ref();
    match key {
        SortKey::Status => if h.error.is_some() {
            "down"
        } else if r.is_some() {
            "up"
        } else if m.host_paused(h) {
            "paused"
        } else {
            "not checked"
        }
        .into(),
        SortKey::Host => h.entry.alias.clone(),
        SortKey::Description => h.entry.note.clone(),
        SortKey::Address => h.entry.hostname.clone(),
        SortKey::Os => os_text(m, h),
        SortKey::Flags => match r {
            Some(_) => state_flags(h)
                .iter()
                .map(|f| f.short.clone())
                .collect::<Vec<_>>()
                .join(", "),
            None => String::new(),
        },
        SortKey::Cpu => r
            .and_then(|r| r.cpu_usage_pct)
            .map_or(String::new(), |c| format!("{c:.0}%")),
        SortKey::Memory => r
            .and_then(|r| r.memory.as_ref())
            .map_or(String::new(), |m| {
                format!("{} / {}", human_kb(m.used_kb()), human_kb(m.total_kb))
            }),
        SortKey::Disk => r.and_then(fullest_disk).map_or(String::new(), |d| {
            format!("{} {:.0}%", d.mount, d.used_pct())
        }),
        SortKey::Temp => r
            .and_then(hottest)
            .map_or(String::new(), |t| format!("{t:.0}°C")),
        SortKey::Docker => r.and_then(docker_text).unwrap_or_default(),
        SortKey::Group => h.entry.set(SetKind::Group).to_string(),
        SortKey::Cluster => h.entry.set(SetKind::Cluster).to_string(),
        SortKey::Updated => ago(h.updated),
    }
}

fn os_text(m: &Model, h: &HostState) -> String {
    if let (Some(r), None) = (&h.report, &h.error) {
        return r.os_pretty.clone();
    }
    let state = match &h.error {
        // The kind too: it is what the cell shows, so a filter finds it.
        Some(e) => format!("{}: {e}", e.kind.label()),
        None if h.loading => "loading…".into(),
        None if m.host_paused(h) => "paused".into(),
        None => "queued".into(),
    };
    match known_os(h) {
        Some(os) => format!("{state} · last known: {os}"),
        None => state,
    }
}

/// The OS from the last good read, of this session or an earlier one.
fn known_os(h: &HostState) -> Option<&str> {
    let os = h.shown()?.os_pretty.as_str();
    (!os.is_empty()).then_some(os)
}

/// "12/14 running · agent" (with "(podman)"), or `None` without Docker.
pub fn docker_text(r: &HostReport) -> Option<String> {
    if r.docker.unavailable.is_some() {
        return None;
    }
    let run = r.docker.containers.iter().filter(|c| c.running()).count();
    let role = match r.docker.portainer().first() {
        Some((PortainerRole::Server, _)) => " · Portainer",
        Some((PortainerRole::Agent, _)) => " · agent",
        None => "",
    };
    let rt = if r.docker.is_podman() {
        " (podman)"
    } else {
        ""
    };
    let badge = r
        .cluster
        .badge()
        .map(|b| format!(" · {b}"))
        .unwrap_or_default();
    Some(format!(
        "{run}/{} running{rt}{role}{badge}",
        r.docker.containers.len()
    ))
}

pub fn ago(t: Option<Instant>) -> String {
    let Some(s) = t.map(|t| crate::clock::since(t).as_secs()) else {
        return "never".into();
    };
    match s {
        0..60 => format!("{s}s ago"),
        60..3600 => format!("{}m ago", s / 60),
        3600..172_800 => format!("{}h {}m ago", s / 3600, s % 3600 / 60),
        _ => format!("{}d {}h ago", s / 86400, s % 86400 / 3600),
    }
}

/// A usage bar with its text.
pub fn bar(p: &P<'_>, pct: f32, text: impl Into<SharedString>) -> Div {
    bar_of(p, pct, pal(p.cx).usage_fill(pct), text)
}

/// A bar in a colour of its own.
pub fn bar_of(p: &P<'_>, pct: f32, fill: Hsla, text: impl Into<SharedString>) -> Div {
    div()
        .relative()
        .w_full()
        .h(px(18.))
        .rounded(px(4.))
        .overflow_hidden()
        .bg(p.cx.theme().muted)
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .h_full()
                .w(relative((pct / 100.).clamp(0., 1.)))
                .bg(fill),
        )
        .child(
            div()
                .absolute()
                .size_full()
                .px_1p5()
                .text_size(px(12.))
                .line_height(px(18.))
                .truncate()
                .child(text.into()),
        )
}

fn flag_icon(k: FlagKind) -> &'static str {
    match k {
        FlagKind::EndOfSupport => icons::WARNING,
        FlagKind::Reboot => icons::REFRESH,
        FlagKind::Updates => icons::IMPORT,
        FlagKind::Cluster => icons::STACK,
        FlagKind::Security => icons::SHIELD_WARNING,
        FlagKind::Certificate => icons::LOCK,
    }
}

/// Flags as coloured icons with a short text, details on hover.
pub fn flag_chips(p: &P<'_>, flags: Vec<Flag>) -> impl Iterator<Item = AnyElement> {
    let c = pal(p.cx);
    flags.into_iter().enumerate().map(move |(n, f)| {
        let tip = SharedString::from(f.detail);
        label(flag_icon(f.kind), f.short)
            .flex_none()
            .id(("flag", n))
            .text_color(c.severity(f.severity))
            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            .into_any_element()
    })
}

pub fn status_dot(p: &P<'_>, h: &HostState) -> Div {
    let c = pal(p.cx);
    div()
        .flex_none()
        .size(px(9.))
        .rounded_full()
        .bg(rgb(match (h.loading, h.online()) {
            (_, Some(false)) => c.red,
            (_, Some(true)) => c.green,
            (true, None) => c.blue,
            (false, None) => c.grey,
        }))
}

/// Logo of a host's system, an empty slot when it is not known.
pub fn os_logo(p: &P<'_>, h: &HostState, size: f32) -> AnyElement {
    let slot = div().flex_none().size(px(size));
    if h.entry.access == Access::Rdp {
        return windows_logo(size);
    }
    let Some(r) = h.shown() else {
        return slot.into_any_element();
    };
    match crate::assets::os_logo(r) {
        Some((path, c)) => svg()
            .flex_none()
            .size(px(size))
            .path(path)
            .text_color(c.map_or(p.cx.theme().foreground, |c| rgb(c).into()))
            .into_any_element(),
        None if format!("{}{}", r.os_type, r.os_name)
            .to_lowercase()
            .contains("windows") =>
        {
            windows_logo(size)
        }
        None => slot.into_any_element(),
    }
}

fn windows_logo(size: f32) -> AnyElement {
    icon(icons::WINDOWS)
        .text_size(px(size))
        .text_color(rgb(0x0078d4))
        .into_any_element()
}

/// Cells that are more than their text.
fn cell(p: &P<'_>, h: &HostState, i: usize, key: SortKey, grip: bool) -> Option<AnyElement> {
    let (m, c) = (p.m, pal(p.cx));
    let r = h.report.as_ref();
    let text = || cell_text(m, h, key);
    Some(match key {
        SortKey::Status => div()
            .flex()
            .items_center()
            .gap_1()
            .when(grip, |d| {
                d.child(icon(icons::GRIP).text_size(px(12.)).text_color(p.weak()))
            })
            .child(status_dot(p, h))
            .into_any_element(),
        SortKey::Host => div()
            .truncate()
            .font_weight(FontWeight::SEMIBOLD)
            .child(text())
            .into_any_element(),
        SortKey::Description => div().truncate().italic().child(text()).into_any_element(),
        SortKey::Os => {
            let tip = SharedString::from(text());
            let line = div().id(("os", i)).flex().items_center().gap_1p5();
            match &h.error {
                // The kind of failure fits a narrow column (#303); the tooltip,
                // and the host page have the whole message.
                Some(e) => line
                    .text_color(rgb(c.red))
                    .child(icon(icons::WARNING))
                    .child(
                        div()
                            .id(("os-kind", i))
                            .role(Role::Label)
                            .test_support()
                            .aria_label(e.kind.label())
                            .flex_none()
                            .child(e.kind.label()),
                    )
                    .children(known_os(h).map(|os| {
                        div()
                            .truncate()
                            .text_color(p.weak())
                            .child(format!("last known: {os}"))
                    })),
                None => line
                    .text_color(if r.is_some() {
                        p.cx.theme().foreground
                    } else {
                        p.weak()
                    })
                    .children(r.map(|_| os_logo(p, h, 16.)))
                    .child(div().truncate().child(tip.clone())),
            }
            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            .into_any_element()
        }
        SortKey::Flags => div()
            .flex()
            .gap_2()
            .overflow_hidden()
            .when(r.is_some(), |d| d.children(flag_chips(p, state_flags(h))))
            .into_any_element(),
        SortKey::Cpu | SortKey::Memory | SortKey::Disk => {
            let pct = r.and_then(|r| match key {
                SortKey::Cpu => r.cpu_usage_pct,
                SortKey::Memory => r.memory.as_ref().map(|m| m.used_pct()),
                _ => fullest_disk(r).map(|d| d.used_pct()),
            })?;
            bar(p, pct, text()).into_any_element()
        }
        SortKey::Temp => div()
            .text_color(c.temp(r.and_then(hottest)?))
            .child(text())
            .into_any_element(),
        SortKey::Group | SortKey::Cluster => {
            let name = text();
            if name.is_empty() {
                return None;
            }
            p.link(("set", i), name).truncate().into_any_element()
        }
        SortKey::Updated => {
            let paused = m.host_paused(h);
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_color(if paused {
                    rgb(c.amber).into()
                } else {
                    p.weak()
                })
                .children(paused.then(|| icon(icons::PAUSE)))
                .child(text())
                .into_any_element()
        }
        _ => return None,
    })
}

/// One card per host, wrapping to the page's width. Only the lines of cards
/// on screen are built (#296).
pub fn cards(p: &P<'_>, rows: &[usize]) -> AnyElement {
    if rows.is_empty() {
        return p.note("No hosts match the search.").into_any_element();
    }
    // What changes a card's height: measured again when it changes.
    let shape: Vec<(usize, u64)> = rows
        .iter()
        .map(|&i| {
            let h = &p.m.hosts[i];
            let r = h.report.as_ref();
            let bits = [
                r.is_some(),
                r.is_some_and(|r| r.cpu_usage_pct.is_some()),
                r.is_some_and(|r| r.memory.is_some()),
                r.is_some_and(|r| fullest_disk(r).is_some()),
                h.entry.hostname.is_empty() && h.entry.note.is_empty(),
                h.entry.set(SetKind::Group).is_empty() && h.entry.set(SetKind::Cluster).is_empty(),
            ]
            .iter()
            .fold(0u64, |a, &b| a << 1 | u64::from(b));
            (i, bits | (state_flags(h).len() as u64) << 8)
        })
        .collect();
    div()
        .flex_1()
        .min_h_0()
        .size_full()
        .child(Cards {
            core: p.core.clone(),
            shape: Rc::new(shape),
        })
        .into_any_element()
}

/// Width of a card and the gap between cards.
const CARD_W: f32 = 310.0;
const CARD_GAP: f32 = 8.0;

#[derive(IntoElement)]
struct Cards {
    core: Entity<crate::core::Core>,
    /// Host index and what decides its card's height.
    shape: Rc<Vec<(usize, u64)>>,
}

struct CardList {
    list: ListState,
    room: f32,
    seen: u64,
}

impl RenderOnce for Cards {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let st = window.use_keyed_state("cards", cx, |_, _| CardList {
            list: ListState::new(0, ListAlignment::Top, px(800.)),
            room: 0.0,
            seen: 0,
        });
        let room = st.read(cx).room;
        let per_line = (((room + CARD_GAP) / (CARD_W + CARD_GAP)).floor() as usize).max(1);
        let lines = self.shape.len().div_ceil(per_line);
        let sig = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (per_line, &*self.shape).hash(&mut h);
            h.finish()
        };
        let state = st.update(cx, |s, _| {
            if s.seen != sig {
                s.seen = sig;
                if s.list.item_count() == lines {
                    s.list.remeasure_items(0..lines);
                } else {
                    s.list.splice(0..s.list.item_count(), lines);
                }
            }
            s.list.clone()
        });
        let (core, shape) = (self.core, self.shape);
        let items = gpui_kit::list(state.clone(), move |n: usize, _, cx| {
            let p = P::new(&core, cx);
            let from = n * per_line;
            let to = (from + per_line).min(shape.len());
            div()
                .flex()
                .gap(px(CARD_GAP))
                .pb(px(CARD_GAP))
                .children(
                    shape
                        .get(from..to)
                        .unwrap_or_default()
                        .iter()
                        .filter(|(i, _)| *i < p.m.hosts.len())
                        .map(|&(i, _)| card(&p, i)),
                )
                .into_any_element()
        });
        let track = st.clone();
        div()
            .id("cards")
            .relative()
            .size_full()
            .child(items.size_full())
            .vertical_scrollbar(&state)
            .child(
                canvas(
                    move |b, _, cx| {
                        track.update(cx, |s, cx| {
                            let w: f32 = b.size.width.into();
                            // Room for the scroll bar.
                            let w = w - 12.0;
                            if (s.room - w).abs() > 0.5 {
                                s.room = w;
                                cx.notify();
                            }
                        });
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
    }
}

fn card(p: &P<'_>, i: usize) -> AnyElement {
    let h = &p.m.hosts[i];
    let t = p.cx.theme();
    let small = |d: Div| d.text_size(px(12.));
    let sub = [h.entry.hostname.as_str(), h.entry.note.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let sets: Vec<AnyElement> = [
        (SetKind::Group, icons::FOLDERS),
        (SetKind::Cluster, icons::CIRCLES_THREE),
    ]
    .into_iter()
    .filter(|(kind, _)| !h.entry.set(*kind).is_empty())
    .map(|(kind, glyph)| {
        let name = h.entry.set(kind).to_string();
        let open = p.send(Msg::Sets(StMsg::OpenHosts {
            kind,
            name: name.clone(),
        }));
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(icon(glyph))
            .child(p.link((kind.as_str(), i), name).on_click(move |e, w, cx| {
                // Its hosts page instead of the host (#163).
                cx.stop_propagation();
                open(e, w, cx);
            }))
            .into_any_element()
    })
    .collect();
    let body = match &h.report {
        Some(r) => {
            let flags = state_flags(h);
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(small(div()).truncate().child(r.os_pretty.clone()))
                .when(!flags.is_empty(), |d| {
                    d.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .children(flag_chips(p, flags)),
                    )
                })
                .children(r.cpu_usage_pct.map(|c| bar(p, c, format!("CPU {c:.0}%"))))
                .children(r.memory.as_ref().map(|m| {
                    let u = m.used_pct();
                    bar(p, u, format!("RAM {u:.0}%"))
                }))
                .children(fullest_disk(r).map(|d| {
                    let u = d.used_pct();
                    bar(p, u, format!("Disk {u:.0}%  {}", d.mount))
                }))
                .child(
                    small(div())
                        .flex()
                        .gap_1()
                        .children(hottest(r).map(|c| {
                            div()
                                .text_color(pal(p.cx).temp(c))
                                .child(format!("{c:.0}°C ·"))
                        }))
                        .child(match docker_text(r) {
                            Some(d) => label(icons::CONTAINER, d).into_any_element(),
                            None => p.note("no Docker").into_any_element(),
                        }),
                )
        }
        None => match &h.error {
            Some(e) => p.red(e.to_string()),
            None if h.loading => p.note("loading…"),
            None => p.note("queued"),
        },
    };
    let core = p.core.clone();
    div()
        .id(("card", i))
        .role(Role::Button)
        .test_support()
        .aria_label(format!("Host {}", h.entry.alias))
        .w(px(310.))
        .min_h(px(190.))
        .flex()
        .flex_col()
        .gap_1()
        .p_2p5()
        .rounded(px(6.))
        .border_1()
        .border_color(t.border)
        .bg(t.background)
        .cursor_pointer()
        .hover(|s| s.border_color(t.ring))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(status_dot(p, h))
                .child(os_logo(p, h, 20.))
                .child(
                    div()
                        .truncate()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(h.entry.alias.clone()),
                ),
        )
        .when(!sub.is_empty(), |d| {
            d.child(p.note(sub).text_size(px(12.)).truncate())
        })
        .when(!sets.is_empty(), |d| {
            d.child(small(div()).flex().gap_3().children(sets))
        })
        .child(body)
        .child(div().flex_1())
        .child(
            p.note(format!("updated {}", ago(h.updated)))
                .text_size(px(12.)),
        )
        .on_click(p.send(Msg::Select(Some(i))))
        .on_mouse_down(MouseButton::Right, move |e, w, cx| {
            let items = host_menu(&P::new(&core, cx), i);
            menu::open(&core, &items, e.position, w, cx);
        })
        .into_any_element()
}

/// A host's right-click menu (tables, cards, sidebar).
pub fn host_menu(p: &P<'_>, i: usize) -> Vec<Item> {
    use telepad_core::db::detect;
    let c = pal(p.cx);
    let m = p.m;
    let Some(h) = m.hosts.get(i) else {
        return Vec::new();
    };
    let alias = &h.entry.alias;
    let ssh = h.entry.access == Access::Ssh;
    let mut items = vec![Item::Label(alias.clone()), Item::Sep];
    let (glyph, text) = if ssh {
        (icons::TERMINAL, "Open SSH")
    } else {
        (icons::MONITOR, "Open RDP")
    };
    items.push(Item::new(p, glyph, text, Msg::Ssh(i)).color(c.amber));
    if ssh {
        // An SSH host with saved Remote Desktop settings (#102).
        if m.rdp.contains_key(alias) {
            items.push(Item::new(p, icons::MONITOR, "Open RDP", Msg::OpenRdp(i)).color(c.amber));
        }
        let files = Msg::Files(telepad_app::files::FmMsg::Open(alias.clone()));
        items.push(Item::new(p, icons::FOLDER, "Files", files).color(c.amber));
    }
    if let Some(r) = &h.report {
        let mut dbs = detect::host_targets(alias, r);
        dbs.extend(
            r.docker
                .containers
                .iter()
                .filter_map(|c| detect::container_target(alias, c)),
        );
        if !dbs.is_empty() {
            items.extend([Item::Sep, Item::Label("Databases".into())]);
        }
        items.extend(dbs.into_iter().map(|t| {
            let title = t.title();
            Item::new(
                p,
                icons::DATABASE,
                title,
                Msg::Db(telepad_app::db::DbMsg::Open(t)),
            )
        }));
    }
    items.push(Item::Sep);
    if !h.entry.unmonitored {
        let paused = m.host_paused(h);
        let (glyph, text) = if paused {
            (icons::PLAY, "Resume updates")
        } else {
            (icons::PAUSE, "Pause updates")
        };
        let msg = Msg::PauseHosts {
            aliases: vec![alias.clone()],
            paused: !paused,
        };
        items.push(Item::new(p, glyph, text, msg));
    }
    // Group / cluster (#144, #145): move the host, or take it out.
    for kind in SetKind::ALL {
        let now = h.entry.set(kind);
        let glyph = match kind {
            SetKind::Group => icons::FOLDERS,
            SetKind::Cluster => icons::CIRCLES_THREE,
        };
        let assign = |name: &str| {
            Msg::Sets(StMsg::Assign {
                kind,
                aliases: vec![alias.clone()],
                name: name.to_string(),
            })
        };
        let mut sub: Vec<Item> = list(m, kind)
            .iter()
            .map(|s| Item::check(p, &s.name, s.name == now, assign(&s.name)))
            .collect();
        if sub.is_empty() {
            sub.push(Item::Label(format!(
                "No {}s yet: add them on the {}s page",
                kind.as_str(),
                kind.title()
            )));
        }
        sub.push(Item::Sep);
        sub.push(Item::check(p, kind.none_name(), now.is_empty(), assign("")));
        let text = format!("{}: {}", kind.title(), shown_name(kind, now));
        items.push(Item::sub(glyph, text, sub));
    }
    items.push(Item::Sep);
    items.push(Item::new(
        p,
        icons::DESKTOP,
        "Open host window",
        Msg::Select(Some(i)),
    ));
    items.push(Item::new(p, icons::EDIT, "Edit", Msg::Edit(i)).color(c.amber));
    items.push(Item::new(
        p,
        icons::CLONE,
        "Clone (User, Port, IdentityFile)",
        Msg::Clone(i),
    ));
    items.push(Item::new(p, icons::TRASH, "Delete…", Msg::Delete(i)).color(c.red));
    items
}
