//! The workspace (#77): inner windows with tabs that are moved, resized,
//! minimized, maximized and snapped into layouts (#168). The model keeps
//! where they are; the desk keeps what is being dragged and which is on top.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use telepad_app::Msg;
use telepad_app::workspace::{
    Group, Rect, SNAP_LAYOUTS, Win, WsMsg, ZONE_MAX, Zone, edge_zone, zone_rect,
};
use telepad_core::prefs::Current;

use crate::core::Core;
use crate::icons::{self, icon, label};
use crate::pages::{close_msg, default_size, title};
use crate::theme::{HOVER, pal};
use crate::ui::{Framed, P, quiet_tool, tool};

const TITLE_H: f32 = 28.0;
const STRIP_H: f32 = 34.0;
const MIN: [f32; 2] = [320.0, 200.0];
/// Snap picker tiles.
const TILE: [f32; 2] = [84.0, 54.0];
const PAD: f32 = 8.0;

/// Draws a page.
pub type Pages = Rc<dyn Fn(Win, &mut Window, &mut App) -> AnyElement>;

/// One window's page as a view of its own (#296). It is kept as drawn until
/// the model changes, a second passes (ages, timers) or something inside it
/// asks; a spinner turning in the top bar or in another window leaves it.
pub struct PageView {
    win: Win,
    pages: Pages,
    /// The page shows the time ([`crate::clock`]) as last built.
    reads_clock: Rc<Cell<bool>>,
    /// Changes not drawn yet, and when the first of them came ([`LATER`]).
    pending: Option<(u64, std::time::Instant)>,
    _subs: [Subscription; 2],
}

/// The focused window shows a change in the same frame. The others follow
/// once changes pause for this long, at the latest after [`LATEST`], all in
/// one frame: a key press costs one page (#296).
const LATER: std::time::Duration = std::time::Duration::from_millis(50);
const LATEST: std::time::Duration = std::time::Duration::from_millis(250);

impl PageView {
    fn new(core: &Entity<Core>, win: Win, pages: Pages, cx: &mut Context<Self>) -> Self {
        Self {
            win,
            pages,
            reads_clock: Rc::default(),
            pending: None,
            _subs: [
                cx.observe(core, |v, core, cx| {
                    if core.read(cx).state.model.ws.focused == Some(v.win) {
                        v.pending = None;
                        cx.notify();
                        return;
                    }
                    match &mut v.pending {
                        Some((n, _)) => *n += 1,
                        None => {
                            v.pending = Some((0, std::time::Instant::now()));
                            cx.spawn(async move |this, cx| {
                                let mut seen = 0;
                                loop {
                                    cx.background_executor().timer(LATER).await;
                                    let done = this.update(cx, |v, cx| {
                                        let Some((n, first)) = v.pending else {
                                            return true;
                                        };
                                        if n == seen || first.elapsed() >= LATEST {
                                            v.pending = None;
                                            cx.notify();
                                            return true;
                                        }
                                        seen = n;
                                        false
                                    });
                                    if done.unwrap_or(true) {
                                        break;
                                    }
                                }
                            })
                            .detach();
                        }
                    }
                }),
                cx.observe_global::<crate::core::Clock>(|v, cx| {
                    if v.reads_clock.get() {
                        cx.notify();
                    }
                }),
            ],
        }
    }
}

impl Render for PageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf::page_drawn(self.win);
        let flag = self.reads_clock.clone();
        flag.set(false);
        let start = std::time::Instant::now();
        let inner = crate::clock::reading(&flag, || (self.pages)(self.win, window, cx));
        crate::perf::page_time(self.win, start.elapsed());
        crate::clock::Watch {
            flag,
            inner,
            win: self.win,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    Move,
    Right,
    Bottom,
    Corner,
}

struct Drag {
    group: u64,
    win: Win,
    how: How,
    /// Mouse and window when the drag began.
    from: Point<Pixels>,
    base: Rect,
    live: Rect,
    moved: bool,
    zone: Option<Zone>,
    /// Escape: no snapping until the mouse is released.
    no_snap: bool,
    unsnap: Option<Rect>,
    /// It was maximized when the drag began.
    maximized: bool,
}

pub struct Desk {
    core: Entity<Core>,
    pages: Pages,
    /// The page of every window on the screen, kept while it is shown.
    views: HashMap<Win, Entity<PageView>>,
    /// The workspace on the screen.
    area: Bounds<Pixels>,
    /// Group ids, the one on top last.
    order: Vec<u64>,
    /// Last `raise` seen of each group.
    raised: HashMap<u64, u64>,
    drag: Option<Drag>,
    /// The group whose maximize button shows the snap layouts.
    flyout: Option<u64>,
}

/// At least 320 × 200, no bigger than the workspace, never left of or above
/// it, and the title bar always reachable.
pub fn fit([x, y, w, h]: Rect, [aw, ah]: [f32; 2]) -> Rect {
    [
        x.clamp(0.0, (aw - 120.0).max(0.0)),
        y.clamp(0.0, (ah - TITLE_H - 8.0).max(0.0)),
        w.max(MIN[0]).min(aw.max(MIN[0])),
        h.max(MIN[1]).min(ah.max(MIN[1])),
    ]
}

/// Where a window that was never moved stands: cascading.
pub fn cascade(n: usize, win: Win, [aw, ah]: [f32; 2]) -> Rect {
    let step = 28.0 * (n % 8) as f32;
    let [w, h] = default_size(win);
    [
        12.0 + step,
        12.0 + step,
        w.min(aw - 20.0 - step),
        h.min(ah - 20.0 - step),
    ]
}

/// Size of the picker holding every layout tile.
fn picker_size() -> [f32; 2] {
    let n = SNAP_LAYOUTS.len() as f32;
    [PAD + n * (TILE[0] + PAD), TILE[1] + 2.0 * PAD]
}

/// Every zone of the snap picker with its rectangle inside the picker.
fn picker_zones() -> Vec<(Rect, Zone)> {
    let mut all = Vec::new();
    for (k, zones) in SNAP_LAYOUTS.iter().enumerate() {
        let x = PAD + k as f32 * (TILE[0] + PAD) + 4.0;
        let (w, h) = (TILE[0] - 8.0, TILE[1] - 8.0);
        for z in zones.iter() {
            all.push((
                [
                    x + z[0] * w + 1.5,
                    PAD + 4.0 + z[1] * h + 1.5,
                    z[2] * w - 3.0,
                    z[3] * h - 3.0,
                ],
                *z,
            ));
        }
    }
    all
}

fn inside([x, y, w, h]: Rect, px: f32, py: f32) -> bool {
    px >= x && px <= x + w && py >= y && py <= y + h
}

/// While a window is dragged with the mouse at `(x, y)` of the workspace:
/// is the picker shown, and the zone the window would snap to.
pub fn drag_zone(x: f32, y: f32, [aw, ah]: [f32; 2]) -> (bool, Option<Zone>) {
    let [w, h] = picker_size();
    let left = aw / 2.0 - w / 2.0;
    let near = y <= 140.0 && x >= left - 60.0 && x <= left + w + 60.0;
    if near {
        if let Some((_, z)) = picker_zones()
            .into_iter()
            .find(|(r, _)| inside(*r, x - left, y - 6.0))
        {
            return (true, Some(z));
        }
        if inside([left, 6.0, w, h], x, y) {
            return (true, None);
        }
    }
    (near, edge_zone(x, y, aw, ah))
}

fn at([x, y, w, h]: Rect) -> Div {
    div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h))
}

impl Desk {
    pub fn new(core: Entity<Core>, pages: Pages, cx: &mut Context<Self>) -> Self {
        cx.observe(&core, |s, _, cx| {
            s.sort(cx);
            cx.notify();
        })
        .detach();
        let mut s = Self {
            core,
            pages,
            views: HashMap::new(),
            area: Bounds::default(),
            order: Vec::new(),
            raised: HashMap::new(),
            drag: None,
            flyout: None,
        };
        s.sort(cx);
        s
    }

    /// Windows opened, restored or clicked come to the front.
    fn sort(&mut self, cx: &App) {
        let ws = &self.core.read(cx).state.model.ws;
        self.order
            .retain(|id| ws.groups.iter().any(|g| g.id == *id));
        let mut front = Vec::new();
        for g in &ws.groups {
            if self.raised.insert(g.id, g.raise) != Some(g.raise) || !self.order.contains(&g.id) {
                front.push((g.raise, g.id));
            }
        }
        front.sort_unstable();
        if let Some(g) = ws
            .focused
            .and_then(|w| ws.groups.iter().find(|g| g.tabs.contains(&w)))
            && front.is_empty()
        {
            front.push((g.raise, g.id));
        }
        for (_, id) in front {
            self.order.retain(|o| *o != id);
            self.order.push(id);
        }
    }

    /// Where a window is now, while it is dragged too.
    fn place(&self, g: &Group, all: &[Group]) -> Rect {
        let area = self.size();
        match &self.drag {
            Some(d) if d.group == g.id && d.moved => d.live,
            _ if g.maximized => [1.0, 1.0, area[0] - 2.0, area[1] - 2.0],
            _ => self.normal(g, all),
        }
    }

    /// Where a window is when it is not maximized: what Restore gives.
    fn normal(&self, g: &Group, all: &[Group]) -> Rect {
        let area = self.size();
        let n = all
            .iter()
            .filter(|o| !o.minimized)
            .position(|o| o.id == g.id);
        let first = || cascade(n.unwrap_or(0), g.active_win(), area);
        fit(g.rect.unwrap_or_else(first), area)
    }

    /// The maximize button, its snap layouts and the way between them: the
    /// layouts go when the mouse leaves it.
    fn flyout_rect(&self, cx: &App) -> Option<Rect> {
        let all = &self.core.read(cx).state.model.ws.groups;
        let r = self.place(all.iter().find(|g| Some(g.id) == self.flyout)?, all);
        let [w, h] = picker_size();
        Some([r[0] + r[2] - w - 8.0, r[1], w + 16.0, h + TITLE_H + 12.0])
    }

    fn size(&self) -> [f32; 2] {
        [self.area.size.width.into(), self.area.size.height.into()]
    }

    fn send(&self, msg: Msg, cx: &mut App) {
        self.core.update(cx, |c, cx| c.send(msg, cx));
    }

    /// The mouse inside the workspace.
    fn local(&self, p: Point<Pixels>) -> [f32; 2] {
        let d = p - self.area.origin;
        [d.x.into(), d.y.into()]
    }

    fn start(&mut self, g: &Group, rect: Rect, how: How, e: &MouseDownEvent, cx: &App) {
        // Dragged by its title a maximized window gets its normal size back,
        // like one dragged out of a snap zone (#326).
        let normal = g
            .maximized
            .then(|| self.normal(g, &self.core.read(cx).state.model.ws.groups));
        self.drag = Some(Drag {
            group: g.id,
            win: g.active_win(),
            how,
            from: e.position,
            base: rect,
            live: rect,
            moved: false,
            zone: None,
            no_snap: false,
            unsnap: g.unsnap.or(normal),
            maximized: g.maximized,
        });
        self.flyout = None;
    }

    fn drag_to(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        let (area, [mx, my]) = (self.size(), self.local(p));
        let Some(d) = &mut self.drag else { return };
        let by = p - d.from;
        let (dx, dy): (f32, f32) = (by.x.into(), by.y.into());
        if !d.moved && dx.abs() < 3.0 && dy.abs() < 3.0 {
            return;
        }
        if !d.moved
            && d.how == How::Move
            && let Some([_, _, w, h]) = d.unsnap
        {
            // Dragged out of its zone: the old size back, under the mouse
            // at the same place across (#168).
            let across = ((mx - d.base[0]) / d.base[2]).clamp(0.0, 1.0);
            d.base = [mx - across * w, d.base[1], w, h];
        }
        d.moved = true;
        let [x, y, w, h] = d.base;
        d.live = match d.how {
            How::Move => fit([x + dx, y + dy, w, h], area),
            How::Right => fit([x, y, w + dx, h], area),
            How::Bottom => fit([x, y, w, h + dy], area),
            How::Corner => fit([x, y, w + dx, h + dy], area),
        };
        d.zone = (d.how == How::Move && !d.no_snap)
            .then(|| drag_zone(mx, my, area).1)
            .flatten();
        cx.notify();
    }

    fn drop_here(&mut self, cx: &mut Context<Self>) {
        let area = self.size();
        let Some(d) = self.drag.take() else { return };
        cx.notify();
        if !d.moved {
            return;
        }
        let msg = match d.zone {
            Some(z) if z == ZONE_MAX && d.maximized => return,
            Some(z) if z == ZONE_MAX => WsMsg::ToggleMaximize(d.win),
            Some(z) => WsMsg::Snap {
                win: d.win,
                rect: zone_rect(z, area[0], area[1]),
                from: d.base,
            },
            None => WsMsg::Geometry {
                win: d.win,
                rect: d.live.map(f32::round),
            },
        };
        self.send(Msg::Ws(msg), cx);
    }

    /// Measures the workspace and follows the mouse while something is
    /// dragged, also outside the workspace.
    fn tracker(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let desk = cx.entity();
        let paint = desk.clone();
        let dragging = self.drag.is_some();
        let flyout = self.flyout_rect(cx);
        canvas(
            move |b, _, cx| {
                desk.update(cx, |s, cx| {
                    if s.area != b {
                        s.area = b;
                        let size = s.size();
                        s.core.update(cx, |c, _| c.state.drafts.ws_area = size);
                        cx.notify();
                    }
                });
            },
            move |_, _, w, _| {
                if let Some(r) = flyout {
                    let desk = paint.clone();
                    w.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            desk.update(cx, |s, cx| {
                                let [x, y] = s.local(e.position);
                                if !inside(r, x, y) {
                                    s.flyout = None;
                                    cx.notify();
                                }
                            });
                        }
                    });
                }
                if !dragging {
                    return;
                }
                let (moving, up, esc) = (paint.clone(), paint.clone(), paint);
                // Escape: no snapping until the mouse is released.
                w.on_key_event(move |e: &KeyDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && e.keystroke.key == "escape" {
                        esc.update(cx, |s, cx| {
                            if let Some(d) = &mut s.drag {
                                d.no_snap = true;
                                d.zone = None;
                                cx.notify();
                            }
                        });
                    }
                });
                w.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        moving.update(cx, |s, cx| {
                            if e.pressed_button.is_some() {
                                s.drag_to(e.position, cx);
                            } else {
                                // Released outside the window.
                                s.drop_here(cx);
                            }
                        });
                    }
                });
                w.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        up.update(cx, |s, cx| s.drop_here(cx));
                    }
                });
            },
        )
        .absolute()
        .size_full()
    }

    /// The layout tiles at the top left of `r`; with a mouse position the
    /// zone under it is lit, with `pick` a click chooses one.
    fn tiles(
        &self,
        r: [f32; 2],
        lit: Option<Zone>,
        pick: Option<(&Group, Rect)>,
        cx: &Context<Self>,
    ) -> Div {
        let t = cx.theme();
        let [w, h] = picker_size();
        let area = self.size();
        at([r[0], r[1], w, h])
            .occlude()
            .framed(8., t)
            .bg(t.popover)
            .shadow_lg()
            .children(picker_zones().into_iter().enumerate().map(|(n, (r, z))| {
                at(r)
                    .id(("zone", n))
                    .role(Role::Button)
                    .test_support()
                    .aria_label(format!("Snap layout {}", n + 1))
                    .framed(2., t)
                    .bg(if lit == Some(z) {
                        t.primary
                    } else {
                        t.secondary
                    })
                    .when_some(pick, |d, (g, from)| {
                        let (win, core) = (g.active_win(), self.core.clone());
                        d.cursor_pointer()
                            .hover(|s| s.bg(t.primary))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.flyout = None;
                                let msg = WsMsg::Snap {
                                    win,
                                    rect: zone_rect(z, area[0], area[1]),
                                    from,
                                };
                                core.update(cx, |c, cx| c.send(Msg::Ws(msg), cx));
                            }))
                    })
            }))
    }

    fn title_bar(
        &self,
        p: &P<'_>,
        g: &Group,
        rect: Rect,
        focused: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let active = g.active_win();
        let t = cx.theme();
        let c = pal(cx);
        let (bg, fg) = if focused {
            (c.title, c.title_text.into())
        } else {
            (c.title_idle, t.foreground)
        };
        let back = match active {
            Win::SetHosts(id) => telepad_app::sets::back_target(p.m, id).map(|w| (id, w)),
            _ => None,
        };
        let back_msg = back.map(|(id, _)| Msg::Sets(telepad_app::sets::StMsg::Back(id)));
        let others: Vec<Win> =
            p.m.ws
                .groups
                .iter()
                .filter(|o| o.id != g.id)
                .map(Group::active_win)
                .collect();
        let (grabbed, maximized) = (g.clone(), g.maximized);
        // No tooltip: the snap layouts open there.
        let max = quiet_tool(
            "max",
            if maximized {
                icons::CORNERS_IN
            } else {
                icons::CORNERS_OUT
            },
            if maximized { "Restore" } else { "Maximize" },
        );
        let gid = g.id;
        div()
            .id("title")
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .h(px(TITLE_H))
            .px_1p5()
            .rounded(px(4.))
            .bg(bg)
            .text_color(fg)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                    if e.click_count == 2 {
                        s.drag = None;
                        s.send(Msg::Ws(WsMsg::ToggleMaximize(active)), cx);
                    } else {
                        s.start(&grabbed, rect, How::Move, e, cx);
                        cx.notify();
                    }
                }),
            )
            .children(back.zip(back_msg.clone()).map(|((_, parent), msg)| {
                tool(
                    "back",
                    icons::ARROW_LEFT,
                    format!("Back to {}", title(p.m, parent).1),
                )
                .on_click(p.send(msg))
            }))
            .child(self.tabs(p, g, back_msg, cx))
            .child(div().flex_1())
            .when(!others.is_empty() || g.tabs.len() > 1, |d| {
                d.child(self.tab_menu(p, g, others, fg))
            })
            .child(
                tool("min", icons::MINUS, "Minimize")
                    .on_click(p.send(Msg::Ws(WsMsg::Minimize(active)))),
            )
            .child(
                max.on_hover(cx.listener(move |s, over: &bool, _, cx| {
                    if *over && s.drag.is_none() {
                        s.flyout = Some(gid);
                        cx.notify();
                    }
                }))
                .on_click(p.send(Msg::Ws(WsMsg::ToggleMaximize(active)))),
            )
            .child(tool("close", icons::X, "Close").on_click(p.send(close_msg(active))))
    }

    /// The page's title, or one tab per page.
    fn tabs(&self, p: &P<'_>, g: &Group, back: Option<Msg>, cx: &Context<Self>) -> Div {
        let active = g.active_win();
        let row = div()
            .flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .overflow_hidden();
        if g.tabs.len() == 1 {
            let (glyph, name) = title(p.m, active);
            let text = label(glyph, name).font_weight(FontWeight::SEMIBOLD).px_1();
            return row.child(match back {
                Some(msg) => text
                    .id("title-back")
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(p.send(msg))
                    .into_any_element(),
                None => text.into_any_element(),
            });
        }
        row.children(g.tabs.iter().enumerate().map(|(n, &t)| {
            let (glyph, name) = title(p.m, t);
            let core = p.core.clone();
            let on = t == active;
            label(glyph, name.clone())
                .id(("tab", n))
                .role(Role::Tab)
                .test_support()
                .aria_label(name)
                .px_2()
                .h(px(22.))
                .rounded(px(4.))
                .cursor_pointer()
                .map(|d| {
                    if on {
                        d.bg(cx.theme().sidebar_primary)
                            .text_color(cx.theme().sidebar_primary_foreground)
                            .font_weight(FontWeight::SEMIBOLD)
                    } else {
                        d.hover(|s| s.bg(HOVER))
                    }
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(p.send(Msg::Ws(WsMsg::ActivateTab(t))))
                .on_mouse_down(MouseButton::Middle, move |_, _, cx| {
                    core.update(cx, |c, cx| c.send(close_msg(t), cx));
                })
                .tooltip(|w, cx| Tooltip::new("Middle-click closes this tab").build(w, cx))
        }))
    }

    /// Put this page into another window as a tab, or into its own.
    fn tab_menu(
        &self,
        p: &P<'_>,
        g: &Group,
        others: Vec<Win>,
        fg: Hsla,
    ) -> impl IntoElement + use<> {
        let active = g.active_win();
        let own = g.tabs.len() > 1;
        let names: Vec<(Win, String)> = others.into_iter().map(|o| (o, title(p.m, o).1)).collect();
        let core = p.core.clone();
        div()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Button::new("tabs-menu")
                    .ghost()
                    .compact()
                    .h(px(22.))
                    .accessibility_label("Tabs")
                    .tooltip("Tabs: put this page in another window, or in its own")
                    .child(icon(icons::STACK).text_color(fg))
                    .dropdown_menu(move |mut menu, _, _| {
                        let item = |text: &str, msg: WsMsg| {
                            let core = core.clone();
                            PopupMenuItem::new(text.to_string()).on_click(move |_, _, cx| {
                                core.update(cx, |c, cx| c.send(Msg::Ws(msg.clone()), cx));
                            })
                        };
                        if own {
                            menu = menu.item(item("Own window", WsMsg::Detach(active)));
                        }
                        if !names.is_empty() {
                            menu = menu.label("Show as a tab in");
                        }
                        for (o, name) in &names {
                            menu = menu.item(item(
                                name,
                                WsMsg::Merge {
                                    win: active,
                                    into: *o,
                                },
                            ));
                        }
                        menu
                    }),
            )
    }

    #[cfg(test)]
    pub fn page_of(&self, win: Win) -> Option<EntityId> {
        self.views.get(&win).map(|v| v.entity_id())
    }

    /// The view of `win`'s page, made the first time it shows.
    fn page_view(&mut self, win: Win, cx: &mut Context<Self>) -> Entity<PageView> {
        let (core, pages) = (self.core.clone(), self.pages.clone());
        self.views
            .entry(win)
            .or_insert_with(|| cx.new(|cx| PageView::new(&core, win, pages, cx)))
            .clone()
    }

    fn window(
        &self,
        p: &P<'_>,
        g: &Group,
        rect: Rect,
        focused: bool,
        body: AnyElement,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let t = cx.theme();
        let active = g.active_win();
        let already = p.m.ws.focused == Some(active);
        let core = p.core.clone();
        let edge = |how: How, d: Div, cursor: CursorStyle| {
            let g = g.clone();
            d.absolute().cursor(cursor).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                    s.start(&g, rect, how, e, cx);
                    cx.notify();
                }),
            )
        };
        at(rect)
            .id(("win", g.id as usize))
            .occlude()
            .flex()
            .flex_col()
            .gap_1()
            .p(px(6.))
            .framed(8., t)
            .bg(t.background)
            .when(focused, |d| d.shadow_lg())
            // Pressing anywhere in it makes it the window keys go to.
            .capture_any_mouse_down(move |_, _, cx| {
                if !already {
                    core.update(cx, |c, cx| c.send(Msg::Ws(WsMsg::Focus(active)), cx));
                }
            })
            .child(self.title_bar(p, g, rect, focused, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(body),
            )
            .when(!g.maximized, |d| {
                d.child(edge(
                    How::Right,
                    div().right_0().top(px(TITLE_H)).bottom(px(12.)).w(px(6.)),
                    CursorStyle::ResizeLeftRight,
                ))
                .child(edge(
                    How::Bottom,
                    div().left_0().right(px(12.)).bottom_0().h(px(6.)),
                    CursorStyle::ResizeUpDown,
                ))
                .child(edge(
                    How::Corner,
                    div().right_0().bottom_0().size(px(12.)),
                    CursorStyle::ResizeUpLeftDownRight,
                ))
            })
    }
}

impl Render for Desk {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let core = self.core.clone();
        let groups = core.read(cx).state.model.ws.groups.clone();
        let focused = core.read(cx).state.model.ws.focused;
        let area = self.size();
        // Before it is measured there is nothing to place windows in.
        let ready = area[0] > 0.0;
        let shown: Vec<&Group> = groups.iter().filter(|g| !g.minimized).collect();
        let wanted: Vec<Win> = shown.iter().map(|g| g.active_win()).collect();
        self.views.retain(|win, _| wanted.contains(win));
        let bodies: HashMap<Win, AnyView> = wanted
            .iter()
            .map(|&win| (win, self.page_view(win, cx).into()))
            .collect();
        let place = |g: &Group| self.place(g, &groups);
        let mut windows = Vec::new();
        if ready {
            for id in &self.order {
                let Some(g) = shown.iter().find(|g| g.id == *id) else {
                    continue;
                };
                let win = g.active_win();
                let on = focused == Some(win);
                let rect = place(g);
                // One scope per page: its fields and lists keep their state.
                let Some(view) = bodies.get(&win) else {
                    continue;
                };
                let body = view
                    .clone()
                    .cached(StyleRefinement::default().size_full())
                    .into_any_element();
                let p = P::new(&core, cx);
                windows.push(self.window(&p, g, rect, on, body, cx).into_any_element());
            }
        }
        let p = P::new(&core, cx);
        let t = cx.theme();
        let flyout = self.flyout.and_then(|id| {
            let g = shown.iter().find(|g| g.id == id)?;
            let r = place(g);
            let [w, _] = picker_size();
            Some(self.tiles(
                [(r[0] + r[2] - w).max(0.0), r[1] + TITLE_H + 6.0],
                None,
                Some((g, self.normal(g, &groups))),
                cx,
            ))
        });
        let snap = self.drag.as_ref().filter(|d| d.moved && d.how == How::Move);
        let zone = snap.and_then(|d| d.zone);
        let picker = snap.filter(|d| !d.no_snap).and_then(|_| {
            let [x, y] = self.local(window.mouse_position());
            drag_zone(x, y, area).0.then(|| {
                let [w, _] = picker_size();
                self.tiles([area[0] / 2.0 - w / 2.0, 6.0], zone, None, cx)
            })
        });
        let hint = if core.read(cx).state.model.wss.current == Current::None {
            "Workspace <none>: no windows. Pick a page on the left, or another workspace at the top."
        } else {
            "Pick a page on the left."
        };
        let strip: Vec<_> = groups
            .iter()
            .filter(|g| g.minimized)
            .map(|g| {
                let w = g.active_win();
                let (glyph, name) = title(p.m, w);
                let text = match g.tabs.len() {
                    1 => name,
                    n => format!("{name} +{}", n - 1),
                };
                p.button(("restore", g.id as usize), glyph, &text)
                    .tooltip("Restore")
                    .on_click(p.send(Msg::Ws(WsMsg::Open(w))))
            })
            .collect();
        div()
            .id("desk")
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .bg(t.muted)
                    .child(self.tracker(cx))
                    .when(groups.is_empty(), |d| {
                        d.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(p.note(hint)),
                        )
                    })
                    .children(windows)
                    .children(zone.map(|z| {
                        let [x, y, w, h] = zone_rect(z, area[0], area[1]);
                        at([x + 2.0, y + 2.0, w - 4.0, h - 4.0])
                            .rounded(px(8.))
                            .border_2()
                            .border_color(t.primary)
                            .bg(t.primary.opacity(0.35))
                    }))
                    .children(picker)
                    .children(flyout),
            )
            .when(!strip.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_1()
                        .h(px(STRIP_H))
                        .px_1()
                        .overflow_hidden()
                        .children(strip),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{drag_zone, fit, picker_size, picker_zones};

    #[test]
    fn windows_stay_reachable() {
        let area = [1000.0, 600.0];
        assert_eq!(
            fit([-50.0, -9.0, 100.0, 50.0], area),
            [0.0, 0.0, 320.0, 200.0]
        );
        assert_eq!(
            fit([2000.0, 900.0, 400.0, 300.0], area)[..2],
            [880.0, 564.0]
        );
        assert_eq!(fit([0.0, 0.0, 5000.0, 5000.0], area)[2..], [1000.0, 600.0]);
    }

    #[test]
    fn the_mouse_picks_a_zone() {
        let area = [1200.0, 700.0];
        assert_eq!(drag_zone(600.0, 400.0, area), (false, None));
        assert_eq!(
            drag_zone(2.0, 350.0, area),
            (false, Some([0.0, 0.0, 0.5, 1.0]))
        );
        // The first zone of the first layout, in the picker at the top.
        let left = 600.0 - picker_size()[0] / 2.0;
        let ([x, y, w, h], z) = picker_zones()[0];
        let hit = drag_zone(left + x + w / 2.0, 6.0 + y + h / 2.0, area);
        assert_eq!(hit, (true, Some(z)));
    }
}
