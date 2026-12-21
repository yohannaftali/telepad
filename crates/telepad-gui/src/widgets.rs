//! Small drawing helpers and colours shared by the views.

use std::time::Instant;

use eframe::egui::{self, Color32, RichText};
use telepad_app::{Flag, FlagKind, HostState, Msg, Severity};
use telepad_core::config::{Access, HostEntry};

use crate::icons;

pub const TEMP_WARM: f32 = 70.0;
pub const TEMP_HOT: f32 = 85.0;
/// Telepad's own colours, one set per theme so text stays readable (WCAG AA,
/// 4.5:1 against the panel background; checked by a test).
pub struct Palette {
    pub red: Color32,
    pub amber: Color32,
    pub green: Color32,
    pub blue: Color32,
    pub cyan: Color32,
    pub purple: Color32,
    pub grey: Color32,
    /// Usage-bar fills (red, amber, green, blue) under the theme's own bar text colour.
    pub bar: [Color32; 4],
    /// Action buttons (#76, #83), indexed by `Act`: danger, edit, add, caution.
    pub act: [ActColors; 4],
    /// Table headers (#151).
    pub head: HeadColors,
    /// The table filter row under the navy title band (#223): a lighter blue
    /// in the light theme, a darker one in the dark theme.
    pub filter_row: Color32,
    /// Inner window title bars (#167): focused, not focused.
    pub title: [Color32; 2],
    /// Text on the focused title bar (#218: navy in both themes).
    pub title_text: Color32,
    /// Navy buttons (#218): the shown page in the sidebar, pager buttons.
    pub nav: ActColors,
    /// Tabs that are not shown (#225): light blue in the light theme, dark
    /// blue in the dark one; the shown tab is `nav`.
    pub tab: ActColors,
}

/// The navy shared by both themes (#218): the dark theme's selection colour.
const NAV: ActColors = act(0x1e3f8a, 0x1e4fb8, 0x16306a, 0xf1f5ff);
/// Table headers in both themes (#218: the light theme took the dark one's).
const HEAD: HeadColors = HeadColors {
    bg: Color32::from_rgb(0x22, 0x35, 0x5c),
    text: Color32::from_rgb(0xe2, 0xe8, 0xf4),
    hover_bg: Color32::from_rgb(0x1e, 0x4f, 0xb8),
    hover_text: Color32::WHITE,
    line: Color32::from_rgb(0x4f, 0x86, 0xe8),
};
/// Focused inner window title bar in both themes (#167, #218).
const TITLE_ON: Color32 = Color32::from_rgb(0x22, 0x3d, 0x75);

/// Table header colours (#151): the header band stands apart from the rows,
/// and a sortable title lights up under the mouse.
#[derive(Clone, Copy)]
pub struct HeadColors {
    pub bg: Color32,
    pub text: Color32,
    pub hover_bg: Color32,
    pub hover_text: Color32,
    /// The line under the header.
    pub line: Color32,
}

/// Filled action-button colours: rest / hover / pressed fill and the text on them.
#[derive(Clone, Copy)]
pub struct ActColors {
    pub fill: Color32,
    pub hover: Color32,
    pub press: Color32,
    pub text: Color32,
}

const fn act(fill: u32, hover: u32, press: u32, text: u32) -> ActColors {
    const fn c(v: u32) -> Color32 {
        Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
    }
    ActColors {
        fill: c(fill),
        hover: c(hover),
        press: c(press),
        text: c(text),
    }
}

pub const DARK: Palette = Palette {
    red: Color32::from_rgb(0xf0, 0x5a, 0x5a),
    amber: Color32::from_rgb(0xe8, 0xa3, 0x26),
    green: Color32::from_rgb(0x3f, 0xb9, 0x6e),
    blue: Color32::from_rgb(0x5a, 0xa2, 0xf0),
    cyan: Color32::from_rgb(0x2c, 0xc0, 0xe8),
    purple: Color32::from_rgb(0xb3, 0x92, 0xec),
    grey: Color32::from_rgb(0xb4, 0xbc, 0xc8),
    bar: [
        Color32::from_rgb(0xa8, 0x2a, 0x2a),
        Color32::from_rgb(0x8a, 0x50, 0x00),
        Color32::from_rgb(0x1b, 0x6b, 0x3c),
        Color32::from_rgb(0x1c, 0x5a, 0x9c),
    ],
    // Deep, muted fills with light text: they sit calmly on the dark panels.
    act: [
        act(0x8f1d1d, 0xa82424, 0x731616, 0xffe4e4),
        act(0xca8a04, 0xdb9a10, 0xa87203, 0x1a1000),
        act(0x166534, 0x1b7a3f, 0x11522a, 0xe6ffee),
        act(0xb45309, 0xbd5410, 0x92400e, 0xffffff),
    ],
    // Dark navy, no green / teal tint (#167).
    head: HEAD,
    filter_row: Color32::from_rgb(0x16, 0x24, 0x40),
    title: [TITLE_ON, Color32::from_rgb(0x24, 0x28, 0x31)],
    title_text: Color32::WHITE,
    nav: NAV,
    tab: act(0x1a2a4c, 0x243a68, 0x15223e, 0xdbe6fb),
};

pub const LIGHT: Palette = Palette {
    red: Color32::from_rgb(0xb9, 0x1c, 0x1c),
    amber: Color32::from_rgb(0x8a, 0x52, 0x00),
    green: Color32::from_rgb(0x15, 0x6b, 0x34),
    blue: Color32::from_rgb(0x1d, 0x4e, 0xd8),
    cyan: Color32::from_rgb(0x0e, 0x60, 0x7a),
    purple: Color32::from_rgb(0x6d, 0x28, 0xd9),
    grey: Color32::from_rgb(0x4b, 0x55, 0x63),
    bar: [
        Color32::from_rgb(0xfe, 0xca, 0xca),
        Color32::from_rgb(0xfc, 0xd3, 0x4d),
        Color32::from_rgb(0x86, 0xef, 0xac),
        Color32::from_rgb(0x93, 0xc5, 0xfd),
    ],
    // Brighter fills for the light panels (a clear red, not the dark theme's maroon).
    act: [
        act(0xdc2626, 0xc81e1e, 0xb21a1a, 0xffffff),
        act(0xfacc15, 0xf0bf0a, 0xd9ab06, 0x422006),
        act(0x15803d, 0x13703a, 0x0f5e30, 0xffffff),
        act(0xc2410c, 0xb23c0b, 0x9a3412, 0xffffff),
    ],
    // The dark theme's navy (#218); a window that is not focused stays a
    // light blue-grey (#167), so the focused one is obvious.
    head: HEAD,
    filter_row: Color32::from_rgb(0xc6, 0xd6, 0xf2),
    title: [TITLE_ON, Color32::from_rgb(0xe3, 0xe9, 0xf1)],
    title_text: Color32::WHITE,
    nav: NAV,
    tab: act(0xd6e4fb, 0xbfd4f6, 0xa9c3f0, 0x1a3366),
};

/// Telepad's light theme (#86). egui's own light colours put panels, windows
/// and buttons on nearly the same white (panel and window gray 248, buttons
/// gray 230 without a border), so nothing stood apart. Here: a grey app
/// background, white windows with a border, and buttons / inputs with a
/// visible fill and border.
pub fn light_visuals() -> egui::Visuals {
    // Blue-grey (slate) instead of neutral grey (#167): sidebar, top bar,
    // buttons, inputs and borders share one cool scale; windows stay white.
    let c = |v: u32| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
    let mut v = egui::Visuals::light();
    v.panel_fill = c(0xd9e1ec);
    v.window_fill = c(0xffffff);
    v.window_stroke = egui::Stroke::new(1.0, c(0x9aa9bf));
    v.window_shadow.color = Color32::from_black_alpha(40);
    v.faint_bg_color = c(0xeef2f8);
    v.extreme_bg_color = c(0xffffff);
    v.code_bg_color = c(0xe9eef6);
    v.selection.bg_fill = c(0xb9cdf0);
    v.selection.stroke = egui::Stroke::new(1.0, c(0x1e3a8a));
    let w = &mut v.widgets;
    w.noninteractive.bg_stroke = egui::Stroke::new(1.0, c(0xbfcadb));
    w.noninteractive.fg_stroke = egui::Stroke::new(1.0, c(0x1e293b));
    // Secondary ("weak") text near black, not a faded grey (#181).
    v.weak_text_color = Some(c(LIGHT_WEAK));
    for (st, fill, border, text) in [
        (&mut w.inactive, 0xd5deea, 0x93a3ba, 0x15202f),
        (&mut w.hovered, 0xc3d1e4, 0x64789a, 0x0b1320),
        (&mut w.active, 0xadc0da, 0x475a7a, 0x000000),
        (&mut w.open, 0xc3d1e4, 0x64789a, 0x0b1320),
    ] {
        st.weak_bg_fill = c(fill);
        st.bg_fill = c(fill);
        st.bg_stroke = egui::Stroke::new(1.0, c(border));
        st.fg_stroke.color = c(text);
    }
    // The pointing hand over every button, link and other clickable widget (#223).
    v.interact_cursor = Some(egui::CursorIcon::PointingHand);
    v
}

/// Text colours of the themes (#181): normal and secondary ("weak") text.
const DARK_TEXT: u32 = 0xdde1e7;
const DARK_WEAK: u32 = 0xaeb6c2;
const LIGHT_WEAK: u32 = 0x475569;

/// Telepad's dark theme: egui's own, with a dark blue selection instead of
/// its teal one (#167), so selected rows and focused titles read navy.
pub fn dark_visuals() -> egui::Visuals {
    let mut v = egui::Visuals::dark();
    // egui draws text at grey 140 and weak text at 60 % of it: hard to read.
    // Near-white text and a light weak grey instead (#181).
    let c = |v: u32| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
    v.widgets.noninteractive.fg_stroke.color = c(DARK_TEXT);
    v.widgets.inactive.fg_stroke.color = c(0xe4e7ec);
    v.weak_text_color = Some(c(DARK_WEAK));
    v.selection.bg_fill = Color32::from_rgb(0x1e, 0x3f, 0x8a);
    v.selection.stroke = egui::Stroke::new(1.0, Color32::from_rgb(0xe6, 0xee, 0xff));
    v.interact_cursor = Some(egui::CursorIcon::PointingHand);
    v
}

/// Rects where `hand_cursor` leaves the arrow this frame, with the layer
/// they belong to: clickable table rows, which are rows to select, not links.
fn no_hand_id() -> egui::Id {
    egui::Id::unique("telepad-no-hand")
}

/// Keep the arrow over `rect` on `layer` this frame (table bodies, #223).
/// Only widgets on that same layer keep it: a checkbox in an inner window
/// lying over the table still gets the hand.
pub fn no_hand(ctx: &egui::Context, layer: egui::LayerId, rect: egui::Rect) {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Vec<(egui::LayerId, egui::Rect)>>(no_hand_id())
            .push((layer, rect))
    });
}

/// The pointing hand over every clickable widget (#223). egui 0.37 applies
/// `Visuals::interact_cursor` to buttons only; checkboxes, radio buttons,
/// combo boxes, collapsing headers and clickable labels keep the arrow. Run
/// once at the end of a frame: when nothing set a cursor and the widget a
/// click would reach senses clicks but not drags (title bars, panes and
/// resize handles drag), show the hand. Text fields and resize edges set
/// their own cursor first, so they keep it.
pub fn hand_cursor(ctx: &egui::Context) {
    let skip: Vec<(egui::LayerId, egui::Rect)> = ctx
        .data_mut(|d| d.remove_temp(no_hand_id()))
        .unwrap_or_default();
    if ctx.output(|o| o.cursor_icon) != egui::CursorIcon::Default || ctx.dragged_id().is_some() {
        return;
    }
    let Some(p) = ctx.pointer_hover_pos() else {
        return;
    };
    let clickable = ctx.viewport(|v| {
        v.hits.click.is_some_and(|w| {
            // An `Area`'s own background senses clicks to come to the
            // front (inner windows): not a link.
            let area = w.id == w.layer_id.id.with("move");
            // A table row under the pointer, on the widget's own layer.
            let row = skip.iter().any(|(l, r)| *l == w.layer_id && r.contains(p));
            w.enabled
                && !area
                && !row
                && w.sense.senses_click()
                && !w.sense.senses_drag()
                && w.interact_rect.contains(p)
        })
    });
    if clickable {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

static DARK_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Set once per frame from the active egui theme.
pub fn set_dark_mode(dark: bool) {
    DARK_MODE.store(dark, std::sync::atomic::Ordering::Relaxed);
}

pub fn pal() -> &'static Palette {
    if DARK_MODE.load(std::sync::atomic::Ordering::Relaxed) {
        &DARK
    } else {
        &LIGHT
    }
}

/// Fill for a usage bar: the text on it must stay readable in both themes.
pub fn usage_fill(pct: f32) -> Color32 {
    let [red, amber, green, _] = pal().bar;
    if pct >= 90.0 {
        red
    } else if pct >= 75.0 {
        amber
    } else {
        green
    }
}

pub fn info_fill() -> Color32 {
    pal().bar[3]
}

pub fn nginx_color() -> Color32 {
    pal().blue
}

pub fn portainer_color() -> Color32 {
    pal().cyan
}

pub fn connect_icon(e: &HostEntry) -> &'static str {
    match e.access {
        Access::Ssh => icons::TERMINAL,
        Access::Rdp => icons::MONITOR,
    }
}

pub fn host_os(h: &HostState) -> icons::OsKind {
    if h.entry.access == Access::Rdp {
        return icons::OsKind::Windows;
    }
    match h.shown() {
        Some(r) => icons::detect(&r.os_name, &r.os_pretty, &r.os_type, &r.kernel),
        None => icons::OsKind::Unknown,
    }
}

pub fn usage_color(pct: f32) -> Color32 {
    if pct >= 90.0 {
        pal().red
    } else if pct >= 75.0 {
        pal().amber
    } else {
        pal().green
    }
}

/// Hot = red, warm = yellow, normal = blue.
pub fn temp_color(c: f32) -> Color32 {
    if c >= TEMP_HOT {
        pal().red
    } else if c >= TEMP_WARM {
        pal().amber
    } else {
        pal().blue
    }
}

pub fn temp_level(c: f32) -> &'static str {
    if c >= TEMP_HOT {
        "Hot (85 °C or more)"
    } else if c >= TEMP_WARM {
        "Warm (70–85 °C)"
    } else {
        "Normal (below 70 °C)"
    }
}

/// Rotations per second for a fan at `frac` of the host's fastest fan:
/// a slow idle turn at 0, about 2.5 turns/s at full speed.
pub fn fan_turns_per_sec(frac: f32) -> f32 {
    0.25 + 2.25 * frac.clamp(0.0, 1.0)
}

/// A painted four-blade fan that spins faster the higher `frac` (0..=1) is.
pub fn spinning_fan(ui: &mut egui::Ui, size: f32, frac: f32) -> egui::Response {
    use std::f32::consts::TAU;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let time = ui.input(|i| i.time) as f32;
        // Wrap time so the angle keeps float precision in long sessions.
        let angle = (time % 3600.0) * fan_turns_per_sec(frac) * TAU;
        let c = rect.center();
        let r = size * 0.5;
        let color = Color32::from_rgb(0x2b, 0x8a, 0xd6);
        let p = ui.painter();
        p.circle_stroke(
            c,
            r - 0.5,
            egui::Stroke::new(1.0, color.gamma_multiply(0.6)),
        );
        let at = |a: f32, d: f32| c + egui::vec2(a.cos(), a.sin()) * d;
        for k in 0..4 {
            let a = angle + k as f32 * TAU / 4.0;
            let blade = vec![
                at(a - 0.30, r * 0.22),
                at(a - 0.10, r * 0.85),
                at(a + 0.45, r * 0.80),
                at(a + 0.20, r * 0.22),
            ];
            p.add(egui::Shape::convex_polygon(
                blade,
                color,
                egui::Stroke::NONE,
            ));
        }
        p.circle_filled(c, r * 0.22, color);
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(16));
    }
    resp.on_hover_text(format!("{:.0}% of the fastest fan", frac * 100.0))
}

pub fn status_dot(ui: &mut egui::Ui, h: &HostState) {
    let color = match (h.loading, h.online()) {
        (_, Some(false)) => pal().red,
        (_, Some(true)) => pal().green,
        (true, None) => pal().blue,
        (false, None) => pal().grey,
    };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.5, color);
}

pub fn bar(ui: &mut egui::Ui, pct: f32, text: String, width: f32) {
    ui.add(
        egui::ProgressBar::new((pct / 100.0).clamp(0.0, 1.0))
            .desired_width(width)
            .fill(usage_fill(pct))
            .text(text),
    );
}

pub fn ago(t: Option<Instant>) -> String {
    t.map_or("never".into(), |t| ago_secs(t.elapsed().as_secs()))
}

/// [`ago`] for a time that may lie before this run (#122, saved facts).
pub fn ago_seen(t: Option<telepad_app::Seen>) -> String {
    t.map_or("never".into(), |t| {
        ago_secs(t.age(Instant::now()).as_secs())
    })
}

fn ago_secs(s: u64) -> String {
    if s < 60 {
        format!("{s}s ago")
    } else if s < 3600 {
        format!("{}m ago", s / 60)
    } else if s < 2 * 86400 {
        format!("{}h {}m ago", s / 3600, s % 3600 / 60)
    } else {
        format!("{}d {}h ago", s / 86400, s % 86400 / 3600)
    }
}

/// Drag-and-drop payload: index of the host being dragged.
#[derive(Debug, Clone, Copy)]
pub struct HostDrag(pub usize);

/// The ⋮⋮ handle a host is dragged by.
pub fn grip_handle(ui: &mut egui::Ui, i: usize) {
    ui.dnd_drag_source(ui.make_persistent_id(("host-drag", i)), HostDrag(i), |ui| {
        ui.label(RichText::new(icons::GRIP).weak())
    })
    .response
    .on_hover_cursor(egui::CursorIcon::Grab)
    .on_hover_text("Drag to reorder");
}

/// A host row (`resp`) that a dragged host can be dropped on: a line marks the
/// upper or lower edge under the pointer, and the release becomes a move.
pub fn drop_target(resp: &egui::Response, onto: usize, accent: Color32, out: &mut Vec<Msg>) {
    let Some(pos) = resp.ctx.pointer_latest_pos() else {
        return;
    };
    let below = pos.y > resp.rect.center().y;
    if resp.dnd_hover_payload::<HostDrag>().is_some() {
        let y = if below {
            resp.rect.bottom()
        } else {
            resp.rect.top()
        };
        resp.ctx.layer_painter(resp.layer_id).hline(
            resp.rect.x_range(),
            y,
            egui::Stroke::new(2.5, accent),
        );
    }
    if let Some(drag) = resp.dnd_release_payload::<HostDrag>() {
        out.push(Msg::MoveHost {
            from: drag.0,
            to: telepad_app::drop_index(drag.0, onto, below),
        });
    }
}

/// Soft tint under an unshown sidebar page or the sidebar toggle while the
/// mouse is on it (#224); stronger while pressed.
pub fn side_tint(pressed: bool) -> Color32 {
    NAV.fill.gamma_multiply(if pressed { 0.4 } else { 0.22 })
}

/// One sidebar page (#224): a flat row as wide as the sidebar with a fixed
/// icon column and the name left-aligned, or a square icon when the sidebar
/// is folded. The shown page is navy (#218) with an accent bar on its left
/// edge; the others have no box and get a soft tint under the mouse.
pub fn nav_button(
    ui: &mut egui::Ui,
    shown: bool,
    icon: &str,
    name: &str,
    folded: bool,
) -> egui::Response {
    let size = if folded {
        egui::vec2(40.0, 36.0)
    } else {
        egui::vec2(ui.available_width(), 34.0)
    };
    let (rect, resp) = if folded {
        ui.vertical_centered(|ui| ui.allocate_exact_size(size, egui::Sense::click()))
            .inner
    } else {
        ui.allocate_exact_size(size, egui::Sense::click())
    };
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, shown, name));
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if ui.is_rect_visible(rect) {
        let nav = pal().nav;
        let pressed = resp.is_pointer_button_down_on();
        let fill = match (shown, pressed, resp.hovered()) {
            (true, true, _) => nav.press,
            (true, false, true) => nav.hover,
            (true, false, false) => nav.fill,
            (false, p, true) => side_tint(p),
            (false, _, false) => Color32::TRANSPARENT,
        };
        let painter = ui.painter();
        painter.rect_filled(rect, 6.0, fill);
        let v = ui.visuals();
        let (icon_c, text_c) = if shown {
            (nav.text, nav.text)
        } else if resp.hovered() {
            (v.strong_text_color(), v.strong_text_color())
        } else {
            (v.text_color(), v.strong_text_color())
        };
        let icon_x = if folded {
            rect.center().x
        } else {
            if shown {
                let bar = egui::Rect::from_min_size(
                    rect.min + egui::vec2(0.0, 8.0),
                    egui::vec2(3.0, rect.height() - 16.0),
                );
                painter.rect_filled(bar, 1.5, HEAD.line);
            }
            rect.left() + 22.0
        };
        painter.text(
            egui::pos2(icon_x, rect.center().y),
            egui::Align2::CENTER_CENTER,
            icon,
            egui::FontId::proportional(18.0),
            icon_c,
        );
        if !folded {
            painter.with_clip_rect(rect.shrink(2.0)).text(
                egui::pos2(rect.left() + 42.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                name,
                egui::FontId::proportional(14.5),
                text_c,
            );
        }
    }
    if folded {
        resp.on_hover_text(name)
    } else {
        resp
    }
}

/// The sidebar's show names / icons only button (#224): a square icon button
/// without a box, tinted under the mouse like the pages.
pub fn side_toggle(ui: &mut egui::Ui, icon: &str, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(34.0, 32.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    let resp = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip);
    if ui.is_rect_visible(rect) {
        let pressed = resp.is_pointer_button_down_on();
        let v = ui.visuals();
        let color = if resp.hovered() {
            ui.painter().rect_filled(rect, 6.0, side_tint(pressed));
            v.strong_text_color()
        } else {
            v.text_color()
        };
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            icon,
            egui::FontId::proportional(19.0),
            color,
        );
    }
    resp
}

/// A small heading over a group of sidebar pages (#224); a thin line when the
/// sidebar is folded.
pub fn side_section(ui: &mut egui::Ui, title: &str, folded: bool) {
    ui.add_space(8.0);
    if folded {
        ui.separator();
    } else {
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.label(RichText::new(title.to_uppercase()).small().strong().weak());
        });
    }
    ui.add_space(2.0);
}

/// One tab of a tab bar (#225): rounded at the top only, filled light blue
/// (light theme) or dark blue (dark theme) while not shown and navy while
/// shown, so a tab never looks like a button. Use inside `tab_bar`.
pub fn tab(ui: &mut egui::Ui, shown: bool, text: impl Into<egui::WidgetText>) -> egui::Response {
    let c = if shown { pal().nav } else { pal().tab };
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = egui::vec2(12.0, 5.0);
        let w = &mut ui.visuals_mut().widgets;
        for (state, fill) in [
            (&mut w.inactive, c.fill),
            (&mut w.hovered, c.hover),
            (&mut w.active, c.press),
        ] {
            state.weak_bg_fill = fill;
            state.bg_fill = fill;
            state.bg_stroke = egui::Stroke::NONE;
            state.fg_stroke.color = c.text;
            state.expansion = 0.0;
            state.corner_radius = egui::CornerRadius {
                nw: 6,
                ne: 6,
                sw: 0,
                se: 0,
            };
        }
        ui.add(egui::Button::new(text).min_size(egui::vec2(0.0, 28.0)))
    })
    .inner
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A row of `tab`s standing on a navy line as wide as the page (#225).
pub fn tab_bar<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let r = ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        add(ui)
    });
    let y = r.response.rect.bottom() + 1.0;
    let x = ui.max_rect().x_range();
    ui.painter()
        .hline(x, y, egui::Stroke::new(2.0, pal().nav.fill));
    ui.add_space(6.0);
    r.inner
}

/// What an action button does, which sets its colour (#76).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    /// Deletes, removes, drops or revokes: red.
    Danger,
    /// Changes something in place: yellow.
    Edit,
    /// Adds or creates: green.
    Add,
    /// Opens a session that can change things (SSH, RDP): amber / orange.
    Caution,
}

impl Act {
    pub fn colors(self) -> ActColors {
        pal().act[self as usize]
    }
}

/// A filled action button (red / yellow / green by `kind`), with hover and
/// pressed shades; disabled it is drawn faded like any disabled widget.
pub fn act_button(ui: &mut egui::Ui, enabled: bool, kind: Act, text: &str) -> egui::Response {
    act_widget(ui, enabled, kind, text, false)
}

/// Small icon-only (or short) variant of `act_button` for table rows.
pub fn act_small(ui: &mut egui::Ui, enabled: bool, kind: Act, text: &str) -> egui::Response {
    act_widget(ui, enabled, kind, text, true)
}

fn act_widget(
    ui: &mut egui::Ui,
    enabled: bool,
    kind: Act,
    text: &str,
    small: bool,
) -> egui::Response {
    // Colours set on this Ui and put back right after: a child Ui (scope)
    // would keep a wrapping row from moving the button to the next line.
    let c = kind.colors();
    let saved = ui.visuals().widgets.clone();
    let w = &mut ui.visuals_mut().widgets;
    for (state, fill) in [
        (&mut w.inactive, c.fill),
        (&mut w.hovered, c.hover),
        (&mut w.active, c.press),
    ] {
        state.weak_bg_fill = fill;
        state.bg_fill = fill;
        state.fg_stroke.color = c.text;
        state.bg_stroke = egui::Stroke::new(1.0, fill);
        state.corner_radius = egui::CornerRadius::same(5);
    }
    let mut b =
        egui::Button::new(RichText::new(text).color(c.text)).wrap_mode(egui::TextWrapMode::Extend);
    if small {
        b = b.small();
    }
    let r = ui.add_enabled(enabled, b);
    ui.visuals_mut().widgets = saved;
    r
}

/// Right-click menu of a host row or card (#83): SSH / RDP, Files, the
/// databases Telepad detected on it (host and containers), then open, edit,
/// clone and delete. Coloured like the buttons they replace.
pub fn host_menu(ui: &mut egui::Ui, m: &telepad_app::Model, i: usize, out: &mut Vec<Msg>) {
    let Some(h) = m.hosts.get(i) else { return };
    let has_rdp = m.rdp.contains_key(&h.entry.alias);
    let paused = m.host_paused(h);
    let item = |ui: &mut egui::Ui, text: RichText, msg: Msg, out: &mut Vec<Msg>| {
        if ui.button(text).clicked() {
            out.push(msg);
            ui.close();
        }
    };
    ui.label(RichText::new(&h.entry.alias).strong());
    ui.separator();
    let open = match h.entry.access {
        Access::Ssh => "Open SSH",
        Access::Rdp => "Open RDP",
    };
    item(
        ui,
        act_text(Act::Caution, &icons::label(connect_icon(&h.entry), open)),
        Msg::Ssh(i),
        out,
    );
    // An SSH host with saved Remote Desktop settings (#102).
    if h.entry.access == Access::Ssh && has_rdp {
        item(
            ui,
            act_text(Act::Caution, &icons::label(icons::MONITOR, "Open RDP")),
            Msg::OpenRdp(i),
            out,
        );
    }
    if h.entry.access == Access::Ssh {
        item(
            ui,
            act_text(Act::Edit, &icons::label(icons::FOLDER, "Files")),
            Msg::Files(telepad_app::files::FmMsg::Open(h.entry.alias.clone())),
            out,
        );
    }
    if let Some(r) = &h.report {
        let mut dbs = telepad_core::db::detect::host_targets(&h.entry.alias, r);
        dbs.extend(
            r.docker
                .containers
                .iter()
                .filter_map(|c| telepad_core::db::detect::container_target(&h.entry.alias, c)),
        );
        if !dbs.is_empty() {
            ui.separator();
            ui.label(RichText::new("Databases").weak().small());
            for t in dbs {
                let label = icons::label(icons::DATABASE, &t.title());
                item(
                    ui,
                    RichText::new(label),
                    Msg::Db(telepad_app::db::DbMsg::Open(t)),
                    out,
                );
            }
        }
    }
    ui.separator();
    // Pause this host's automatic checks (#122).
    if !h.entry.unmonitored {
        let (icon, text) = if paused {
            (icons::PLAY, "Resume updates")
        } else {
            (icons::PAUSE, "Pause updates")
        };
        item(
            ui,
            RichText::new(icons::label(icon, text)),
            Msg::PauseHosts {
                aliases: vec![h.entry.alias.clone()],
                paused: !paused,
            },
            out,
        );
    }
    // Group / cluster (#144, #145): move the host, or take it out.
    for kind in telepad_core::config::SetKind::ALL {
        let current = h.entry.set(kind);
        let icon = match kind {
            telepad_core::config::SetKind::Group => icons::FOLDERS,
            telepad_core::config::SetKind::Cluster => icons::CIRCLES_THREE,
        };
        let shown = telepad_app::sets::shown_name(kind, current);
        ui.menu_button(
            icons::label(icon, &format!("{}: {shown}", kind.title())),
            |ui| {
                let sets = telepad_app::sets::list(m, kind);
                if sets.is_empty() {
                    ui.label(
                        RichText::new(format!(
                            "No {}s yet: add them on the {}s page",
                            kind.as_str(),
                            kind.title()
                        ))
                        .weak(),
                    );
                }
                let assign = |name: &str| {
                    Msg::Sets(telepad_app::sets::StMsg::Assign {
                        kind,
                        aliases: vec![h.entry.alias.clone()],
                        name: name.to_string(),
                    })
                };
                for s in sets {
                    if ui.radio(current == s.name, &s.name).clicked() {
                        out.push(assign(&s.name));
                        ui.close();
                    }
                }
                ui.separator();
                if ui.radio(current.is_empty(), kind.none_name()).clicked() {
                    out.push(assign(""));
                    ui.close();
                }
            },
        );
    }
    ui.separator();
    item(
        ui,
        RichText::new(icons::label(icons::DESKTOP, "Open host window")),
        Msg::Select(Some(i)),
        out,
    );
    item(
        ui,
        act_text(Act::Edit, &icons::label(icons::EDIT, "Edit")),
        Msg::Edit(i),
        out,
    );
    item(
        ui,
        RichText::new(icons::label(
            icons::CLONE,
            "Clone (User, Port, IdentityFile)",
        )),
        Msg::Clone(i),
        out,
    );
    item(
        ui,
        act_text(Act::Danger, &icons::label(icons::TRASH, "Delete…")),
        Msg::Delete(i),
        out,
    );
}

/// Text in the action colour for menu entries and headings, where a filled
/// button would look out of place (readable on the panel background).
pub fn act_text(kind: Act, text: &str) -> RichText {
    let p = pal();
    RichText::new(text).color(match kind {
        Act::Danger => p.red,
        Act::Edit => p.amber,
        Act::Add => p.green,
        Act::Caution => p.amber,
    })
}

pub fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(title).heading().size(17.0));
    ui.separator();
}

pub fn severity_color(s: Severity) -> Color32 {
    match s {
        Severity::Danger => usage_color(95.0),
        Severity::Warn => usage_color(80.0),
        Severity::Info => pal().blue,
    }
}

pub fn flag_icon(k: FlagKind) -> &'static str {
    match k {
        FlagKind::EndOfSupport => icons::WARNING,
        FlagKind::Reboot => icons::REFRESH,
        FlagKind::Updates => icons::IMPORT,
        FlagKind::Cluster => icons::STACK,
        FlagKind::Security => icons::SHIELD_WARNING,
        FlagKind::Certificate => icons::LOCK,
    }
}

/// Maintenance flags as coloured icon + short label, details on hover.
/// One flag chip's text, in the normal text size (#143: small was hard to read).
pub fn chip_text(f: &Flag) -> RichText {
    RichText::new(format!("{} {}", flag_icon(f.kind), f.short)).color(severity_color(f.severity))
}

pub fn flag_chips(ui: &mut egui::Ui, flags: &[Flag]) {
    for f in flags {
        ui.label(chip_text(f)).on_hover_text(&f.detail);
    }
}

/// Text of a table cell: plain, cut with "…", so the row takes the click
/// (#137, #153).
pub fn cell_text(ui: &mut egui::Ui, t: impl Into<egui::WidgetText>) -> egui::Response {
    ui.add(egui::Label::new(t).truncate().selectable(false))
}

/// Height of a [`pager_bar`] footer.
pub const PAGER_H: f32 = 34.0;
/// Below this width the pager's controls go on a line of their own (#152).
pub const PAGER_WIDE: f32 = 680.0;

/// Height the pager footer takes at this width.
pub fn pager_height(width: f32) -> f32 {
    if width >= PAGER_WIDE {
        PAGER_H
    } else {
        2.0 * PAGER_H + 6.0
    }
}

/// The footer pager of a table (#138, #140, #152), as in the Senar / wtbapp
/// tables: `Record [1 - 20] of 279` on the left; on the right Rows per page
/// (typed; above 100 asks first), first / previous / `Page [n] of N` / next /
/// last and the continuous-mode toggle (∞ / numbered list). `total`:
/// `None` while the count is not known (shown as "of many"). Returns
/// `true` when the page or the size changed.
pub fn pager_bar(
    ui: &mut egui::Ui,
    p: &mut telepad_app::pager::Pager,
    total: Option<usize>,
    salt: impl std::hash::Hash + std::fmt::Debug + Copy,
) -> bool {
    let mut changed = false;
    let known = total.unwrap_or(usize::MAX / 2);
    let info = match total {
        Some(t) => p.record_info(t),
        None => {
            let (s, e, _) = p.range(known);
            format!("Record [{} - {e}] of many", s + 1)
        }
    };
    if ui.available_width() >= PAGER_WIDE {
        ui.horizontal(|ui| {
            ui.set_min_height(PAGER_H - 8.0);
            ui.label(RichText::new(&info).weak());
            ask_size(ui, p, &mut changed);
            // Right-aligned: drawn from the right edge, so in reverse.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                pager_controls(ui, p, total, known, salt, true, &mut changed);
            });
        });
    } else {
        ui.label(RichText::new(&info).weak());
        ask_size(ui, p, &mut changed);
        ui.horizontal_wrapped(|ui| {
            pager_controls(ui, p, total, known, salt, false, &mut changed);
        });
    }
    changed
}

/// A navy pager button with light text (#218); egui fades it when disabled.
fn nav_small(text: impl Into<String>) -> egui::Button<'static> {
    let nav = pal().nav;
    egui::Button::new(RichText::new(text.into()).color(nav.text))
        .fill(nav.fill)
        .small()
}

/// "N rows per page makes the list slow. Continue?" Yes / No.
fn ask_size(ui: &mut egui::Ui, p: &mut telepad_app::pager::Pager, changed: &mut bool) {
    if let Some(n) = p.ask {
        ui.horizontal(|ui| {
            ui.colored_label(
                usage_color(80.0),
                format!("{n} rows per page makes the list slow. Continue?"),
            );
            if ui.small_button("Yes").clicked() {
                *changed |= p.answer(true);
            }
            if ui.small_button("No").clicked() {
                p.answer(false);
            }
        });
    }
}

/// The pager's controls, left to right: Rows per page [n] | « ‹ Page [n] of
/// N › » | mode toggle. `reverse`: drawn in a right-to-left layout.
fn pager_controls(
    ui: &mut egui::Ui,
    p: &mut telepad_app::pager::Pager,
    total: Option<usize>,
    known: usize,
    salt: impl std::hash::Hash + std::fmt::Debug + Copy,
    reverse: bool,
    changed: &mut bool,
) {
    use telepad_app::pager::Go;
    #[derive(Clone, Copy)]
    enum Item {
        SizeLabel,
        SizeBox,
        Sep,
        Button(Go),
        PageLabel,
        PageBox,
        OfPages,
        Toggle,
    }
    let mut items = vec![Item::SizeLabel, Item::SizeBox, Item::Sep];
    // Continuous mode has no page buttons (rows load on scroll).
    if !p.continuous {
        items.extend([
            Item::Button(Go::First),
            Item::Button(Go::Prev),
            Item::PageLabel,
            Item::PageBox,
            Item::OfPages,
            Item::Button(Go::Next),
            Item::Button(Go::Last),
            Item::Sep,
        ]);
    }
    items.push(Item::Toggle);
    if reverse {
        items.reverse();
    }
    let pages = p.pages(known);
    let first = p.page.min(pages - 1) == 0;
    let last = total.is_some() && p.page + 1 >= pages;
    let caret = |a: &str, two: bool| {
        if two {
            format!("{a}{a}")
        } else {
            a.to_string()
        }
    };
    for it in items {
        match it {
            Item::SizeLabel => {
                ui.label(p.size_label());
            }
            Item::SizeBox => {
                let r = ui
                    .add(
                        egui::TextEdit::singleline(&mut p.per_page_text)
                            .id_salt(("pager-size", salt))
                            .desired_width(48.0)
                            .hint_text("100"),
                    )
                    .on_hover_text("Type a number (20, 50, 100 …) and press Enter; empty = 100");
                if r.lost_focus() {
                    *changed |= p.apply_per_page();
                }
            }
            Item::Sep => {
                ui.separator();
            }
            Item::Button(go) => {
                let (text, tip, on) = match go {
                    Go::First => (caret(crate::icons::CARET_LEFT, true), "First page", !first),
                    Go::Prev => (
                        caret(crate::icons::CARET_LEFT, false),
                        "Previous page",
                        !first,
                    ),
                    Go::Next => (caret(crate::icons::CARET_RIGHT, false), "Next page", !last),
                    Go::Last => (
                        caret(crate::icons::CARET_RIGHT, true),
                        "Last page",
                        !last && total.is_some(),
                    ),
                };
                if ui
                    .add_enabled(on, nav_small(text))
                    .on_hover_text(tip)
                    .clicked()
                {
                    *changed |= p.go(go, known);
                }
            }
            Item::PageLabel => {
                ui.label("Page");
            }
            Item::PageBox => {
                let r = ui.add(
                    egui::TextEdit::singleline(&mut p.page_text)
                        .id_salt(("pager-page", salt))
                        .desired_width(40.0),
                );
                if r.lost_focus() {
                    *changed |= p.apply_page(known);
                }
            }
            Item::OfPages => {
                ui.label(match total {
                    Some(_) => format!("of {pages}"),
                    None => "of many".into(),
                });
            }
            Item::Toggle => {
                // The mode toggle, last (wtbapp / Senar #1104).
                let (icon, tip) = if p.continuous {
                    (crate::icons::LIST_NUMBERS, "Switch to pages")
                } else {
                    (
                        crate::icons::INFINITY,
                        "Switch to continuous (load more rows on scroll)",
                    )
                };
                if ui.add(nav_small(icon)).on_hover_text(tip).clicked() {
                    p.toggle();
                    *changed = true;
                }
            }
        }
    }
}

/// A movable dialog that opens in the middle of the app window (#246), each
/// time it is opened. Use it instead of a bare `egui::Window`, which egui
/// places wherever it finds room and then keeps at its last position.
///
/// While open it stays where the user moves it. A dialog that is not
/// `resizable` keeps its centre when its content grows.
pub fn dialog_window<'a>(
    ctx: &egui::Context,
    id: impl std::hash::Hash + std::fmt::Debug,
    title: impl egui::IntoAtoms<'a>,
    resizable: bool,
) -> egui::Window<'a> {
    /// Frames until egui knows the size of a dialog just opened.
    const SETTLE: u64 = 3;
    let id = egui::Id::unique(("telepad-dialog", id));
    let win = egui::Window::new(title)
        .id(id)
        .collapsible(false)
        .resizable(resizable);
    let layer = egui::LayerId::new(egui::Order::Middle, id);
    let frame = ctx.cumulative_frame_nr();
    let key = id.with("opened");
    let opened = if ctx.memory(|m| m.areas().visible_last_frame(&layer)) {
        ctx.data(|d| d.get_temp::<u64>(key)).unwrap_or(0)
    } else {
        ctx.data_mut(|d| d.insert_temp(key, frame));
        frame
    };
    let opening = frame.saturating_sub(opened) < SETTLE;
    // A centre pivot keeps the centre when the content grows; resizing needs
    // the default one (top left), or the opposite edge would move too.
    let win = if resizable {
        win
    } else {
        win.pivot(egui::Align2::CENTER_CENTER)
    };
    if !opening {
        return win;
    }
    let mut pos = ctx.content_rect().center();
    if resizable && let Some(r) = ctx.memory(|m| m.area_rect(id)) {
        pos -= r.size() / 2.0;
    }
    // Not movable for these frames: egui drops `current_pos` of a known
    // window that can be dragged by its title bar.
    win.current_pos(pos).movable(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #151: header text is readable on the header band and on its hover
    /// colour, and the band stands apart from the rows in both themes.
    #[test]
    fn table_header_colours_are_readable_and_stand_out() {
        for (p, rows) in [(&DARK, Color32::from_gray(27)), (&LIGHT, Color32::WHITE)] {
            let h = p.head;
            assert!(contrast(h.text, h.bg) >= 7.0, "header text");
            assert!(contrast(h.hover_text, h.hover_bg) >= 4.5, "hover text");
            assert!(contrast(h.bg, rows) >= 1.3, "band vs rows");
            assert!(contrast(h.hover_bg, h.bg) >= 1.5, "hover vs band");
        }
    }

    /// #167: window titles stay readable on both title bar colours, the
    /// focused one stands apart, and the dark theme has no green / teal
    /// tint (blue clearly above green) in its title, header and selection.
    #[test]
    fn title_bars_and_headers_are_blue_grey_or_navy() {
        for (p, v) in [(&DARK, dark_visuals()), (&LIGHT, light_visuals())] {
            let [on, off] = p.title;
            // The focused bar is navy with light text (#218); the other one
            // keeps the theme's strong text.
            assert!(contrast(p.title_text, on) >= 7.0, "focused title text");
            assert!(contrast(p.title_text, p.nav.hover) >= 4.5, "tab on title");
            assert!(
                contrast(v.strong_text_color(), off) >= 4.5,
                "strong title text"
            );
            assert!(contrast(on, off) >= 1.15, "focused vs not focused");
        }
        let bluish = |c: Color32| c.b() as i32 - c.g() as i32 >= 25;
        let d = dark_visuals();
        for (what, c) in [
            ("title", DARK.title[0]),
            ("header", DARK.head.bg),
            ("header hover", DARK.head.hover_bg),
            ("selection", d.selection.bg_fill),
        ] {
            assert!(bluish(c), "dark {what} {c:?} is not dark blue");
        }
        // Light: the panels and buttons are blue-grey, not neutral grey.
        let l = light_visuals();
        for (what, c) in [
            ("panel", l.panel_fill),
            ("button", l.widgets.inactive.weak_bg_fill),
            ("header", LIGHT.head.bg),
            ("title", LIGHT.title[0]),
        ] {
            assert!(
                c.b() as i32 - c.r() as i32 >= 15,
                "light {what} {c:?} is not blue-grey"
            );
        }
    }

    /// #218: the light theme's headers, focused title bar, shown page and
    /// pager buttons use the dark theme's navy, readable with light text;
    /// selection (rows, text) stays light with dark text.
    #[test]
    fn light_theme_uses_the_dark_navy() {
        assert_eq!(LIGHT.head.bg, DARK.head.bg);
        assert_eq!(LIGHT.title[0], DARK.title[0]);
        assert_eq!(LIGHT.nav.fill, dark_visuals().selection.bg_fill);
        for (p, v) in [(&DARK, dark_visuals()), (&LIGHT, light_visuals())] {
            for (state, fill) in [
                ("rest", p.nav.fill),
                ("hover", p.nav.hover),
                ("pressed", p.nav.press),
            ] {
                let r = contrast(p.nav.text, fill);
                assert!(r >= 4.5, "nav {state}: {r:.2}");
            }
            // Unshown sidebar pages: strong text on the pressed tint (#224).
            let tint = side_tint(true);
            let under = v.panel_fill;
            let a = f32::from(tint.a()) / 255.0;
            let mix = |t: u8, u: u8| (f32::from(t) + f32::from(u) * (1.0 - a)) as u8;
            let shown = Color32::from_rgb(
                mix(tint.r(), under.r()),
                mix(tint.g(), under.g()),
                mix(tint.b(), under.b()),
            );
            let r = contrast(v.strong_text_color(), shown);
            assert!(r >= 4.5, "hovered page text: {r:.2}");
        }
        for p in [&DARK, &LIGHT] {
            for (state, fill) in [
                ("rest", p.tab.fill),
                ("hover", p.tab.hover),
                ("pressed", p.tab.press),
            ] {
                let r = contrast(p.tab.text, fill);
                assert!(r >= 4.5, "tab {state}: {r:.2}");
            }
        }
        // A tab is not a button (#225): its fill differs from a plain button's
        // and from the shown tab's, and it is blue (blue above red and green).
        for (p, v) in [(&DARK, dark_visuals()), (&LIGHT, light_visuals())] {
            let t = p.tab.fill;
            assert_ne!(t, v.widgets.inactive.weak_bg_fill);
            assert_ne!(t, p.nav.fill);
            assert!(t.b() > t.r() && t.b() > t.g(), "blue tab");
        }
        let l = light_visuals();
        assert!(
            contrast(l.text_color(), l.selection.bg_fill) >= 4.5,
            "light selection"
        );
    }

    #[test]
    fn temperature_colours_and_fan_speed() {
        let blue = temp_color(45.0);
        let yellow = temp_color(75.0);
        let red = temp_color(90.0);
        assert!(blue.b() > blue.r() && red.r() > red.b() && yellow.g() > yellow.b());
        assert_eq!(temp_color(TEMP_WARM), yellow);
        assert_eq!(temp_color(TEMP_HOT), red);
        assert!(fan_turns_per_sec(1.0) > fan_turns_per_sec(0.5));
        assert!(fan_turns_per_sec(0.5) > fan_turns_per_sec(0.0));
        assert!(fan_turns_per_sec(0.0) > 0.0);
    }

    fn luminance(c: Color32) -> f64 {
        let ch = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
    }

    fn contrast(a: Color32, b: Color32) -> f64 {
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// Where a dialog is after `frames` frames of `size` (None = closed).
    struct DialogRun {
        ctx: egui::Context,
        resizable: bool,
    }

    impl DialogRun {
        fn new(resizable: bool) -> Self {
            let ctx = egui::Context::default();
            Self { ctx, resizable }
        }

        fn frame(
            &self,
            screen: egui::Vec2,
            content: Option<egui::Vec2>,
            events: Vec<egui::Event>,
        ) -> Option<egui::Rect> {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)),
                events,
                ..Default::default()
            };
            let mut rect = None;
            let mut o = self.ctx.run_ui(input, |ui| {
                let Some(size) = content else { return };
                rect = dialog_window(ui.ctx(), "test", "Test", self.resizable)
                    .default_width(200.0)
                    .show(ui.ctx(), |ui| ui.allocate_space(size))
                    .map(|r| r.response.rect);
            });
            // No renderer in a test: drop the font-atlas upload on purpose.
            o.textures_delta.clear();
            rect
        }
    }

    #[test]
    fn dialogs_open_centred_and_stay_where_they_are_moved() {
        let screen = egui::vec2(1200.0, 800.0);
        let size = Some(egui::vec2(300.0, 150.0));
        let off = |r: egui::Rect, s: egui::Vec2| (r.center() - (s / 2.0).to_pos2()).length();
        for resizable in [false, true] {
            let run = DialogRun::new(resizable);
            // Centred from the first visible frame (the first one only measures).
            run.frame(screen, size, vec![]);
            let mut r = egui::Rect::NOTHING;
            for i in 1..6 {
                r = run.frame(screen, size, vec![]).unwrap();
                assert!(
                    off(r, screen) < 2.0,
                    "resizable {resizable} frame {i}: {r:?}"
                );
            }

            // Dragged by the title bar it stays there while open.
            let from = r.left_top() + egui::vec2(60.0, 12.0);
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            let to = from + egui::vec2(-200.0, -120.0);
            run.frame(screen, size, vec![egui::Event::PointerMoved(from)]);
            run.frame(screen, size, vec![button(from, true)]);
            run.frame(screen, size, vec![egui::Event::PointerMoved(to)]);
            run.frame(screen, size, vec![button(to, false)]);
            let mut moved = r;
            for _ in 0..5 {
                moved = run.frame(screen, size, vec![]).unwrap();
            }
            let by = moved.center() - r.center();
            assert!(
                (by - egui::vec2(-200.0, -120.0)).length() < 3.0,
                "moved {by:?}"
            );

            // Closed and opened again, in a smaller app window: centred again.
            let small = egui::vec2(900.0, 600.0);
            run.frame(small, None, vec![]);
            run.frame(small, None, vec![]);
            for i in 0..5 {
                let r = run.frame(small, size, vec![]).unwrap();
                assert!(off(r, small) < 2.0, "reopened, frame {i}: {r:?}");
            }
        }
        // Content that arrives later (release notes) keeps the centre.
        let run = DialogRun::new(false);
        for _ in 0..8 {
            run.frame(screen, size, vec![]);
        }
        let mut r = egui::Rect::NOTHING;
        for _ in 0..3 {
            r = run
                .frame(screen, Some(egui::vec2(300.0, 400.0)), vec![])
                .unwrap();
        }
        assert!(off(r, screen) < 2.0, "grown: {r:?}");
    }

    /// The cursor `hand_cursor` leaves with the pointer at `at`. Several
    /// frames: an `Area` lays itself out invisibly on its first frame, and
    /// a frame's hit test uses the widgets of the frame before.
    fn cursor_over(at: egui::Pos2, draw: impl Fn(&mut egui::Ui)) -> egui::CursorIcon {
        let ctx = egui::Context::default();
        ctx.set_visuals(light_visuals());
        let input = || egui::RawInput {
            events: vec![egui::Event::PointerMoved(at)],
            ..Default::default()
        };
        let mut icon = egui::CursorIcon::Default;
        for _ in 0..4 {
            let mut o = ctx.run_ui(input(), |ui| {
                draw(ui);
                hand_cursor(ui.ctx());
            });
            icon = o.platform_output.cursor_icon;
            // No renderer in a test: drop the font-atlas upload on purpose.
            o.textures_delta.clear();
        }
        icon
    }

    #[test]
    fn pointing_hand_over_clickables_only() {
        // #223: a checkbox (egui leaves it at the arrow) gets the hand ...
        let at = egui::pos2(14.0, 14.0);
        let checkbox = |ui: &mut egui::Ui| {
            ui.checkbox(&mut true, "Pause");
        };
        assert_eq!(cursor_over(at, checkbox), egui::CursorIcon::PointingHand);
        // ... a text field keeps the I-beam ...
        let field = |ui: &mut egui::Ui| {
            ui.text_edit_singleline(&mut String::from("x"));
        };
        assert_eq!(cursor_over(at, field), egui::CursorIcon::Text);
        // ... and a clickable table row keeps the arrow.
        let row = |ui: &mut egui::Ui| {
            let r = ui.checkbox(&mut true, "Pause");
            no_hand(ui.ctx(), ui.layer_id(), r.rect);
        };
        assert_eq!(cursor_over(at, row), egui::CursorIcon::Default);
        // A checkbox in an inner window lying over a table row still gets
        // the hand: the row keeps the arrow on its own layer only.
        let over_row = |ui: &mut egui::Ui| {
            let table = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 400.0));
            no_hand(ui.ctx(), ui.layer_id(), table);
            egui::Area::new(egui::Id::unique("tp-test-window"))
                .order(egui::Order::Foreground)
                .fixed_pos(egui::pos2(20.0, 20.0))
                .show(ui.ctx(), |ui| {
                    ui.checkbox(&mut true, "Pause");
                });
        };
        assert_eq!(
            cursor_over(egui::pos2(30.0, 30.0), over_row),
            egui::CursorIcon::PointingHand
        );
        // The background of an area (inner windows) keeps the arrow.
        let area = |ui: &mut egui::Ui| {
            egui::Area::new(egui::Id::unique("tp-test-area"))
                .fixed_pos(egui::pos2(0.0, 0.0))
                .show(ui.ctx(), |ui| {
                    ui.allocate_space(egui::vec2(200.0, 200.0));
                });
        };
        assert_eq!(
            cursor_over(egui::pos2(100.0, 100.0), area),
            egui::CursorIcon::Default
        );
        // Nothing under the pointer: the arrow.
        assert_eq!(
            cursor_over(egui::pos2(600.0, 500.0), checkbox),
            egui::CursorIcon::Default
        );
    }

    #[test]
    fn filter_row_is_its_own_blue_and_the_box_stays_readable() {
        // #223: lighter than the navy band in the light theme, darker in the dark one.
        let head = luminance(HEAD.bg);
        assert!(luminance(LIGHT.filter_row) > head);
        assert!(luminance(DARK.filter_row) < head);
        for (p, v) in [(&LIGHT, light_visuals()), (&DARK, dark_visuals())] {
            let blue = |c: Color32| c.b() > c.r() && c.b() > c.g();
            assert!(blue(p.filter_row), "filter row is blue");
            // The box stands out from the row, and its text from the box.
            let field = v.extreme_bg_color;
            let r = contrast(field, p.filter_row);
            assert!(r >= 1.15, "box on filter row: {r:.2}");
            let r = contrast(v.text_color(), field);
            assert!(r >= 4.5, "filter text: {r:.2}");
            let r = contrast(v.weak_text_color(), field);
            assert!(r >= 4.5, "funnel / hint: {r:.2}");
            assert_eq!(v.interact_cursor, Some(egui::CursorIcon::PointingHand));
        }
    }

    #[test]
    fn palette_text_is_readable_on_both_themes() {
        let dark_bg = dark_visuals().panel_fill;
        let light = light_visuals();
        for (theme, p, bg) in [
            ("dark", &DARK, dark_bg),
            ("light panel", &LIGHT, light.panel_fill),
            ("light window", &LIGHT, light.window_fill),
        ] {
            for (name, c) in [
                ("red", p.red),
                ("amber", p.amber),
                ("green", p.green),
                ("blue", p.blue),
                ("cyan", p.cyan),
                ("purple", p.purple),
                ("grey", p.grey),
            ] {
                let r = contrast(c, bg);
                assert!(r >= 4.5, "{theme} {name}: contrast {r:.2} < 4.5");
            }
        }
        // Bar text (egui draws it in the selection stroke colour) on each bar fill.
        for (theme, p, v) in [
            ("dark", &DARK, dark_visuals()),
            ("light", &LIGHT, light_visuals()),
        ] {
            for (i, fill) in p.bar.iter().enumerate() {
                let r = contrast(v.selection.stroke.color, *fill);
                assert!(r >= 4.5, "{theme} bar {i}: contrast {r:.2} < 4.5");
            }
        }
    }

    #[test]
    fn light_theme_layers_stand_apart() {
        let v = light_visuals();
        // Window vs workspace background, button vs window, text on buttons.
        assert!(contrast(v.window_fill, v.panel_fill) > 1.15);
        assert!(contrast(v.widgets.inactive.bg_stroke.color, v.window_fill) >= 2.0);
        assert!(contrast(v.window_stroke.color, v.panel_fill) >= 1.6);
        for st in [&v.widgets.inactive, &v.widgets.hovered, &v.widgets.active] {
            let r = contrast(st.fg_stroke.color, st.weak_bg_fill);
            assert!(r >= 4.5, "button text contrast {r:.2}");
        }
        assert!(contrast(v.widgets.noninteractive.fg_stroke.color, v.panel_fill) >= 4.5);
    }

    #[test]
    fn weak_text_is_readable_and_still_secondary() {
        // #181: WCAG AA (4.5 : 1) on every surface it sits on, and visibly
        // different from normal text.
        for (theme, v, p) in [
            ("dark", dark_visuals(), &DARK),
            ("light", light_visuals(), &LIGHT),
        ] {
            let weak = v.weak_text_color();
            let surfaces = [
                ("window", v.window_fill),
                ("panel", v.panel_fill),
                ("faint stripe", v.faint_bg_color),
                ("extreme", v.extreme_bg_color),
                ("code", v.code_bg_color),
                ("button", v.widgets.inactive.weak_bg_fill),
                ("title", p.title[1]),
            ];
            for (what, bg) in surfaces {
                let r = contrast(weak, bg);
                assert!(r >= 4.5, "{theme} weak text on {what}: {r:.2}");
                let r = contrast(v.text_color(), bg);
                assert!(r >= 7.0, "{theme} text on {what}: {r:.2}");
                let r = contrast(p.grey, bg);
                assert!(r >= 4.5, "{theme} grey on {what}: {r:.2}");
            }
            let r = contrast(v.text_color(), weak);
            assert!(r >= 1.25, "{theme} weak too close to normal text: {r:.2}");
        }
    }

    #[test]
    fn action_buttons_are_readable_and_differ_per_theme() {
        for (theme, p) in [("dark", &DARK), ("light", &LIGHT)] {
            for (i, a) in p.act.iter().enumerate() {
                for (state, fill) in [("rest", a.fill), ("hover", a.hover), ("pressed", a.press)] {
                    let r = contrast(a.text, fill);
                    assert!(r >= 4.5, "{theme} act {i} {state}: contrast {r:.2} < 4.5");
                }
            }
        }
        // A different red (and fills) per theme, not one shared colour.
        for i in 0..4 {
            assert_ne!(DARK.act[i].fill, LIGHT.act[i].fill);
        }
        let d = DARK.act[Act::Danger as usize].fill;
        assert!(d.r() > d.g() && d.r() > d.b());
        let g = LIGHT.act[Act::Add as usize].fill;
        assert!(g.g() > g.r() && g.g() > g.b());
    }
}
