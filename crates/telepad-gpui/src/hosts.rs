//! The Hosts page: every host as a table with live data (`overview.rs` of the
//! egui window).

use std::time::Instant;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::table::{Column, TableDelegate, TableState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::*;
use telepad_app::sets::{StMsg, list, shown_name};
use telepad_app::{
    FlagKind, HostState, Model, Msg, SortKey, fullest_disk, hottest, overview_rows, state_flags,
};
use telepad_core::config::{Access, SetKind};
use telepad_core::model::{HostReport, PortainerRole, human_kb};

use crate::core::Core;
use crate::icons::{self, icon, label};
use crate::theme::pal;

/// Sort key, title, width.
const COLUMNS: [(SortKey, &str, f32); 14] = [
    (SortKey::Status, "", 34.),
    (SortKey::Host, "Host", 130.),
    (SortKey::Description, "Description", 160.),
    (SortKey::Address, "Address", 120.),
    (SortKey::Os, "OS", 190.),
    (SortKey::Flags, "Flags", 170.),
    (SortKey::Cpu, "CPU", 90.),
    (SortKey::Memory, "Memory", 160.),
    (SortKey::Disk, "Fullest disk", 150.),
    (SortKey::Temp, "Temp", 70.),
    (SortKey::Docker, "Docker", 150.),
    (SortKey::Group, "Group", 110.),
    (SortKey::Cluster, "Cluster", 110.),
    (SortKey::Updated, "Updated", 90.),
];

pub struct Hosts {
    core: Entity<Core>,
    /// Indices into `Model::hosts`, filtered and sorted.
    pub rows: Vec<usize>,
}

impl Hosts {
    pub fn new(core: Entity<Core>, cx: &App) -> Self {
        let mut h = Self {
            core,
            rows: Vec::new(),
        };
        h.fill(cx);
        h
    }

    pub fn fill(&mut self, cx: &App) {
        let s = &self.core.read(cx).state;
        self.rows = overview_rows(&s.model, &s.drafts.filter, s.drafts.sort);
    }
}

impl TableDelegate for Hosts {
    fn columns_count(&self, _: &App) -> usize {
        COLUMNS.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, i: usize, _: &App) -> Column {
        let (_, title, w) = COLUMNS[i];
        Column::new(format!("c{i}"), title).width(px(w))
    }

    /// The model keeps the order, so the title sends `SortBy` itself.
    fn render_th(
        &mut self,
        col: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let (key, title, _) = COLUMNS[col];
        let caret = self.core.read(cx).state.drafts.sort.direction(key);
        let core = self.core.clone();
        div()
            .id(("sort", col))
            .role(Role::Button)
            .test_support()
            .aria_label(format!("Sort by {}", key.title()))
            .size_full()
            .flex()
            .items_center()
            .justify_between()
            .cursor_pointer()
            .child(div().truncate().child(title))
            .children(caret.map(|down| {
                icon(if down {
                    icons::CARET_DOWN
                } else {
                    icons::CARET_UP
                })
                .text_size(px(11.))
            }))
            .on_click(move |_, _, cx| core.update(cx, |c, cx| c.send(Msg::SortBy(key), cx)))
    }

    fn context_menu(
        &mut self,
        row: usize,
        menu: PopupMenu,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        match self.rows.get(row) {
            Some(&i) => host_menu(menu, &self.core, i, cx),
            None => menu,
        }
    }

    fn render_td(
        &mut self,
        row: usize,
        col: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let m = &self.core.read(cx).state.model;
        let Some(h) = self.rows.get(row).and_then(|&i| m.hosts.get(i)) else {
            return div().into_any_element();
        };
        cell(m, h, row, COLUMNS[col].0, cx)
    }

    fn cell_label(&self, row: usize, col: usize, cx: &App) -> Option<SharedString> {
        let m = &self.core.read(cx).state.model;
        let h = m.hosts.get(*self.rows.get(row)?)?;
        Some(cell_text(m, h, COLUMNS[col].0).into())
    }
}

/// Text of a cell; also what a screen reader says.
pub fn cell_text(m: &Model, h: &HostState, key: SortKey) -> String {
    let r = h.report.as_ref();
    match key {
        SortKey::Status => match (h.loading, h.online()) {
            (_, Some(true)) => "up",
            (_, Some(false)) => "down",
            (true, None) => "loading",
            (false, None) => "not checked",
        }
        .into(),
        SortKey::Host => h.entry.alias.clone(),
        SortKey::Description => h.entry.note.clone(),
        SortKey::Address => h.entry.hostname.clone(),
        SortKey::Os => os_text(m, h),
        SortKey::Flags => state_flags(h)
            .iter()
            .map(|f| f.short.clone())
            .collect::<Vec<_>>()
            .join(", "),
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
    if let Some(r) = &h.report {
        return r.os_pretty.clone();
    }
    let known = h
        .known
        .as_ref()
        .map(|k| k.os_pretty.as_str())
        .filter(|s| !s.is_empty())
        .map_or(String::new(), |os| format!(" · last known: {os}"));
    let state = match &h.error {
        Some(e) => e.as_str(),
        None if h.loading => "loading…",
        None if m.host_paused(h) => "paused",
        None => "queued",
    };
    format!("{state}{known}")
}

fn docker_text(r: &HostReport) -> Option<String> {
    if r.docker.unavailable.is_some() {
        return None;
    }
    let run = r.docker.containers.iter().filter(|c| c.running()).count();
    let role = match r.docker.portainer().first() {
        Some((PortainerRole::Server, _)) => " · Portainer",
        Some((PortainerRole::Agent, _)) => " · agent",
        None => "",
    };
    Some(format!("{run}/{} running{role}", r.docker.containers.len()))
}

fn ago(t: Option<Instant>) -> String {
    let Some(s) = t.map(|t| t.elapsed().as_secs()) else {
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
fn bar(pct: f32, text: String, cx: &App) -> AnyElement {
    let bar = div()
        .relative()
        .w_full()
        .h(px(18.))
        .rounded(px(4.))
        .overflow_hidden()
        .bg(cx.theme().muted)
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .h_full()
                .w(relative((pct / 100.).clamp(0., 1.)))
                .bg(pal(cx).usage_fill(pct)),
        )
        .child(
            div()
                .absolute()
                .size_full()
                .px_1p5()
                .text_size(px(12.))
                .line_height(px(18.))
                .truncate()
                .child(text),
        );
    div()
        .size_full()
        .flex()
        .items_center()
        .child(bar)
        .into_any_element()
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

fn cell(m: &Model, h: &HostState, row: usize, key: SortKey, cx: &App) -> AnyElement {
    let p = pal(cx);
    let weak = cx.theme().muted_foreground;
    let r = h.report.as_ref();
    let text = cell_text(m, h, key);
    match key {
        SortKey::Status => {
            let c = match (h.loading, h.online()) {
                (_, Some(false)) => p.red,
                (_, Some(true)) => p.green,
                (true, None) => p.blue,
                (false, None) => p.grey,
            };
            div()
                .h_full()
                .flex()
                .items_center()
                .child(div().size(px(9.)).rounded_full().bg(rgb(c)))
                .into_any_element()
        }
        SortKey::Host => div()
            .truncate()
            .font_weight(FontWeight::SEMIBOLD)
            .child(text)
            .into_any_element(),
        SortKey::Description => div().truncate().italic().child(text).into_any_element(),
        SortKey::Os => {
            let color = match (r, &h.error) {
                (Some(_), _) => cx.theme().foreground,
                (None, Some(_)) => rgb(p.red).into(),
                _ => weak,
            };
            let logo = r.and_then(crate::assets::os_logo).map(|(path, c)| {
                svg()
                    .flex_none()
                    .size(px(16.))
                    .path(path)
                    .text_color(c.map_or(cx.theme().foreground, |c| rgb(c).into()))
            });
            let tip = SharedString::from(text.clone());
            div()
                .id(("os", row))
                .flex()
                .items_center()
                .gap_1p5()
                .text_color(color)
                .children(logo)
                .child(div().truncate().child(text))
                .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                .into_any_element()
        }
        SortKey::Flags => div()
            .flex()
            .gap_2()
            .overflow_hidden()
            .children(state_flags(h).into_iter().enumerate().map(|(n, f)| {
                let tip = SharedString::from(f.detail);
                label(flag_icon(f.kind), f.short)
                    .id(("flag", row * 16 + n))
                    .text_color(p.severity(f.severity))
                    .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            }))
            .into_any_element(),
        SortKey::Cpu | SortKey::Memory | SortKey::Disk => {
            let pct = r.and_then(|r| match key {
                SortKey::Cpu => r.cpu_usage_pct,
                SortKey::Memory => r.memory.as_ref().map(|m| m.used_pct()),
                _ => fullest_disk(r).map(|d| d.used_pct()),
            });
            match pct {
                Some(pct) => bar(pct, text, cx),
                None => div().into_any_element(),
            }
        }
        SortKey::Temp => match r.and_then(hottest) {
            Some(t) => div().text_color(p.temp(t)).child(text).into_any_element(),
            None => div().into_any_element(),
        },
        SortKey::Updated => {
            let paused = m.host_paused(h);
            div()
                .flex()
                .gap_1()
                .text_color(if paused { rgb(p.amber).into() } else { weak })
                .children(paused.then(|| icon(icons::PAUSE)))
                .child(text)
                .into_any_element()
        }
        _ => div().truncate().child(text).into_any_element(),
    }
}

/// A menu row with an icon in its risk colour that sends `msg`.
fn entry(
    core: &Entity<Core>,
    glyph: &'static str,
    text: &'static str,
    color: Option<u32>,
    msg: Msg,
) -> PopupMenuItem {
    let core = core.clone();
    PopupMenuItem::element(move |_, _| {
        let l = label(glyph, text);
        match color {
            Some(c) => l.text_color(rgb(c)),
            None => l,
        }
    })
    .accessibility_label(text)
    .on_click(move |_, _, cx| core.update(cx, |c, cx| c.send(msg.clone(), cx)))
}

/// A host's right-click menu, as in the egui window. Groups and clusters are
/// listed in it: the table hands out no context to build a submenu with.
fn host_menu(menu: PopupMenu, core: &Entity<Core>, i: usize, cx: &App) -> PopupMenu {
    let p = pal(cx);
    let m = &core.read(cx).state.model;
    let Some(h) = m.hosts.get(i) else {
        return menu;
    };
    let alias = &h.entry.alias;
    let ssh = h.entry.access == Access::Ssh;
    let (glyph, text) = if ssh {
        (icons::TERMINAL, "Open SSH")
    } else {
        (icons::MONITOR, "Open RDP")
    };
    let mut menu = menu.label(alias.clone()).separator().item(entry(
        core,
        glyph,
        text,
        Some(p.amber),
        Msg::Ssh(i),
    ));
    if ssh && m.rdp.contains_key(alias) {
        let msg = Msg::OpenRdp(i);
        menu = menu.item(entry(core, icons::MONITOR, "Open RDP", Some(p.amber), msg));
    }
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
        menu = menu.separator().item(entry(core, glyph, text, None, msg));
    }
    for kind in SetKind::ALL {
        let now = h.entry.set(kind);
        menu = menu.separator().label(kind.title());
        let names = list(m, kind).iter().map(|s| s.name.as_str());
        for name in names.chain([""]) {
            let core = core.clone();
            let msg = Msg::Sets(StMsg::Assign {
                kind,
                aliases: vec![alias.clone()],
                name: name.to_string(),
            });
            menu = menu.item(
                PopupMenuItem::new(shown_name(kind, name).to_string())
                    .checked(name == now)
                    .on_click(move |_, _, cx| {
                        core.update(cx, |c, cx| c.send(msg.clone(), cx));
                    }),
            );
        }
    }
    let open = Msg::Select(Some(i));
    let delete = Msg::Delete(i);
    menu.separator()
        .item(entry(core, icons::DESKTOP, "Open host window", None, open))
        .item(entry(core, icons::TRASH, "Delete…", Some(p.red), delete))
}
