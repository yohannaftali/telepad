//! How a pane of a file window shows its folder (#260): the list prepared
//! once and kept until something changes (a folder can hold 100 000 files),
//! its groups, the icons view with thumbnails, and the View menu.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Color32, RichText};
use telepad_app::files::{
    FileDraft, FileSession, FmMsg, FolderSize, PARENT, Side, SortCol, THUMBS_MAX, join,
    thumbs_blocked, thumbs_on,
};
use telepad_app::{Msg, grid};
use telepad_core::db::human_size;
use telepad_core::files::places::Places;
use telepad_core::files::view::{self, FileType, GroupBy, Look, Mode};
use telepad_core::files::{Entry, Kind, perm_text, time_text};

use crate::icons::{self, label as il};

/// The parent folder ("..") row.
pub(super) const UP: usize = usize::MAX;
/// Group titles: `HEAD + n` is the title of group `n`.
const HEAD: usize = usize::MAX / 2;

/// The group of a title row.
pub(super) fn head(r: usize) -> Option<usize> {
    (HEAD..UP).contains(&r).then(|| r - HEAD)
}

/// What the rows and their texts depend on.
#[derive(Clone, PartialEq)]
pub(super) struct BaseKey {
    pub path: String,
    /// [`telepad_app::files::Pane::rev`], and where its entries are: hidden
    /// tabs count for themselves.
    pub rev: u64,
    pub at: (usize, usize),
    pub hidden: bool,
    pub filter: String,
    pub look: Look,
    pub cols: Vec<SortCol>,
    /// Another number each frame: prepared anew (Compare hides rows).
    pub frame: u64,
}

pub(super) struct Base {
    key: BaseKey,
    pub rows: Vec<Entry>,
    /// Per row the text of each column shown.
    pub cells: Vec<Vec<String>>,
}

pub(super) struct Group {
    pub title: &'static str,
    pub count: usize,
    pub folded: bool,
}

/// The rows as drawn.
pub(super) struct List {
    pub base: Arc<Base>,
    filters: Vec<String>,
    folded: BTreeSet<String>,
    day: i64,
    has_up: bool,
    pub groups: Vec<Group>,
    /// Row numbers, [`UP`] and group titles, in order.
    pub src: Vec<usize>,
    /// Rows that pass the filters, folded groups too.
    pub shown: Vec<usize>,
    /// Names the keys go through: `..` and the rows not folded.
    pub drawn: Vec<String>,
    /// Where in `src` each of `drawn` is.
    pub at: Vec<usize>,
}

fn build_base(key: BaseKey, sizes: &BTreeMap<String, FolderSize>, rows: Vec<Entry>) -> Base {
    let cell = |e: &Entry, c: SortCol| match c {
        SortCol::Name => e.name.clone(),
        SortCol::Size if e.is_dir() => match sizes.get(&e.name) {
            None => String::new(),
            Some(FolderSize::Counting) => "…".into(),
            Some(FolderSize::Done { bytes, partial }) => {
                format!("{}{}", if *partial { "≥ " } else { "" }, human_size(*bytes))
            }
            Some(FolderSize::Failed(_)) => "?".into(),
        },
        SortCol::Size => human_size(e.size),
        SortCol::Modified => time_text(e.mtime),
        SortCol::Permissions => perm_text(e.perm),
        SortCol::Owner => e.owner.clone(),
    };
    let cells = (rows.iter())
        .map(|e| key.cols.iter().map(|&c| cell(e, c)).collect())
        .collect();
    Base { key, rows, cells }
}

fn build_list(
    base: Arc<Base>,
    filters: &[String],
    folded: BTreeSet<String>,
    now: i64,
    has_up: bool,
) -> List {
    let shown: Vec<usize> = (0..base.rows.len())
        .filter(|&i| grid::row_matches(&base.cells[i], filters))
        .collect();
    let by = base.key.look.group;
    let mut groups = Vec::new();
    let mut src: Vec<usize> = has_up.then_some(UP).into_iter().collect();
    if by == GroupBy::None {
        src.extend(&shown);
    } else {
        // Groups in their order, the rows of each in the order sorted.
        let mut parts: BTreeMap<u8, (&'static str, Vec<usize>)> = BTreeMap::new();
        for &i in &shown {
            let (at, title) = view::group_of(&base.rows[i], by, now);
            parts.entry(at).or_insert((title, Vec::new())).1.push(i);
        }
        for (title, rows) in parts.into_values() {
            let shut = folded.contains(title);
            src.push(HEAD + groups.len());
            groups.push(Group {
                title,
                count: rows.len(),
                folded: shut,
            });
            if !shut {
                src.extend(rows);
            }
        }
    }
    let at: Vec<usize> = (0..src.len()).filter(|&k| head(src[k]).is_none()).collect();
    let name = |k: &usize| match src[*k] {
        UP => PARENT.to_string(),
        r => base.rows[r].name.clone(),
    };
    List {
        drawn: at.iter().map(name).collect(),
        filters: filters.to_vec(),
        folded,
        day: now.div_euclid(86_400),
        has_up,
        groups,
        src,
        shown,
        at,
        base,
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// The list of a pane, prepared only when what it depends on changed;
/// `true`: it is a new one.
#[allow(clippy::too_many_arguments)]
pub(super) fn prepare(
    ui: &egui::Ui,
    s: &FileSession,
    d: &FileDraft,
    side: Side,
    key: BaseKey,
    filters: &[String],
    has_up: bool,
    keep: &dyn Fn(&Entry) -> bool,
) -> (Arc<List>, bool) {
    let id = egui::Id::unique(("files-list-cache", s.id, side));
    let old: Option<Arc<List>> = ui.data(|m| m.get_temp(id));
    let folded: BTreeSet<String> = (d.folded.iter())
        .filter(|(x, _)| *x == side)
        .map(|(_, t)| t.clone())
        .collect();
    let now = unix_now();
    let same_base = old.as_ref().filter(|l| l.base.key == key);
    if let Some(l) = same_base
        && l.filters == filters
        && l.folded == folded
        && l.has_up == has_up
        && (l.day == now.div_euclid(86_400) || key.look.group != GroupBy::Date)
    {
        return (l.clone(), false);
    }
    let base = match same_base {
        Some(l) => l.base.clone(),
        None => {
            let p = s.pane(side);
            let rows = (p.sorted(key.hidden, &key.filter).into_iter())
                .filter(|e| keep(e))
                .cloned()
                .collect();
            Arc::new(build_base(key, &p.sizes, rows))
        }
    };
    let l = Arc::new(build_list(base, filters, folded, now, has_up));
    ui.data_mut(|m| m.insert_temp(id, l.clone()));
    (l, true)
}

/// The icon of a file or folder.
pub(super) fn icon(e: &Entry) -> &'static str {
    if e.is_dir() {
        return icons::FOLDER;
    }
    match e.kind {
        Kind::Link => return icons::LINK,
        Kind::Other => return icons::FILE_DASHED,
        _ => {}
    }
    match FileType::of(e) {
        FileType::Folder => icons::FOLDER,
        FileType::Document => icons::FILE_TEXT,
        FileType::Image => icons::FILE_IMAGE,
        FileType::Audio => icons::FILE_AUDIO,
        FileType::Video => icons::FILE_VIDEO,
        FileType::Archive => icons::FILE_ARCHIVE,
        FileType::Code => icons::FILE_CODE,
        FileType::Script => icons::SCROLL,
        FileType::Database => icons::DATABASE,
        FileType::Key => icons::KEY,
        FileType::Program => icons::GEAR,
        FileType::Other => icons::FILE,
    }
}

/// A group's title: folded or not, how many.
pub(super) fn group_text(g: &Group) -> RichText {
    let caret = if g.folded {
        icons::CARET_RIGHT
    } else {
        icons::CARET_DOWN
    };
    RichText::new(format!("{caret} {} ({})", g.title, g.count)).strong()
}

/// A click on a group's title folds it in or out.
pub(super) fn fold(d: &mut FileDraft, side: Side, g: &Group) {
    let key = (side, g.title.to_string());
    if !d.folded.remove(&key) {
        d.folded.insert(key);
    }
}

type Textures = Arc<Mutex<HashMap<(Side, String), (usize, egui::TextureHandle)>>>;

/// The texture of a thumbnail, made when it is first drawn.
fn texture(
    ui: &egui::Ui,
    s: &FileSession,
    side: Side,
    path: &str,
    t: &Arc<view::Thumb>,
) -> Option<egui::TextureHandle> {
    let id = egui::Id::unique(("files-thumbs", s.id));
    let all: Textures = ui.data_mut(|m| m.get_temp_mut_or_default::<Textures>(id).clone());
    let mut all = all.lock().ok()?;
    let stamp = Arc::as_ptr(t) as usize;
    let key = (side, path.to_string());
    if let Some((x, tex)) = all.get(&key)
        && *x == stamp
    {
        return Some(tex.clone());
    }
    if all.len() > THUMBS_MAX {
        all.retain(|(side, path), _| s.thumbs.holds(*side, path));
    }
    let size = [t.width as usize, t.height as usize];
    let img = egui::ColorImage::from_rgba_unmultiplied(size, &t.rgba);
    let tex = ui.ctx().load_texture("thumb", img, Default::default());
    all.insert(key, (stamp, tex.clone()));
    Some(tex)
}

/// Ctrl + mouse wheel over the icons: their size, in steps.
fn wheel(ui: &egui::Ui, id: u64, side: Side, look: &Look, out: &mut Vec<Msg>) {
    let by = ui.input(|i| i.zoom_delta());
    if by == 1.0 || !ui.rect_contains_pointer(ui.max_rect()) {
        return;
    }
    let key = egui::Id::unique(("files-icon-size", id, side));
    let step = f32::from(view::ICON_STEP);
    let now = f32::from(look.icon);
    // Small turns add up until they make a step.
    let v = (ui.data(|m| m.get_temp::<f32>(key)))
        .filter(|v| (v - now).abs() < step)
        .unwrap_or(now)
        * by;
    let v = v.clamp(f32::from(view::ICON_MIN), f32::from(view::ICON_MAX));
    ui.data_mut(|m| m.insert_temp(key, v));
    let icon = ((v / step).round() * step) as u16;
    if icon != look.icon {
        let look = Look {
            icon,
            ..look.clone()
        };
        out.push(Msg::Files(FmMsg::Look { id, side, look }));
    }
}

/// Draws the right-click menu of a row.
pub(super) type Menu<'a> = &'a mut dyn FnMut(&mut egui::Ui, usize, &mut FileDraft, &mut Vec<Msg>);

/// How one row looks: the colour of its name (`None`: as usual).
pub(super) type Colour<'a> = &'a dyn Fn(&Entry) -> Option<Color32>;

/// The icons view. Returns what is drawn, for clicks and dragging, and how
/// many files a page has.
#[allow(clippy::too_many_arguments)]
pub(super) fn icons_view(
    ui: &mut egui::Ui,
    s: &FileSession,
    d: &mut FileDraft,
    places: &BTreeMap<String, Places>,
    side: Side,
    list: &List,
    scroll: Option<usize>,
    is_sel: &dyn Fn(usize) -> bool,
    colour: Colour,
    menu: Menu,
    out: &mut Vec<Msg>,
) -> (Vec<(usize, egui::Response)>, usize) {
    let id = s.id;
    let p = s.pane(side);
    let look = &list.base.key.look;
    let local = s.local_side(side);
    wheel(ui, id, side, look, out);
    let size = f32::from(look.icon);
    let body = egui::TextStyle::Body.resolve(ui.style());
    let font = egui::FontId::new(body.size * 0.88, body.family);
    let text_h = 2.0 * ui.fonts_mut(|f| f.row_height(&font)) + 2.0;
    let tile = egui::vec2(size + 20.0, size + text_h + 12.0);
    let head_h = ui.text_style_height(&egui::TextStyle::Body) + 8.0;
    let thumbs = thumbs_blocked(s, side).is_none() && thumbs_on(s, side, places);
    let mut hits = Vec::new();
    let mut page = 1;
    let (mut want, mut missing) = (BTreeSet::new(), false);
    egui::ScrollArea::vertical()
        .id_salt(("files-icons", id, side, s.shown_tab_id(side)))
        .auto_shrink([false, false])
        .show_viewport(ui, |ui, vp| {
            let cols = ((ui.available_width() / tile.x) as usize).max(1);
            d.line.insert(side, cols);
            page = ((vp.height() / tile.y) as usize).max(1) * cols;
            // Lines: (top, first of `src`, how many).
            let src = &list.src;
            let mut lines: Vec<(f32, usize, usize)> = Vec::new();
            let (mut y, mut i) = (0.0, 0);
            while i < src.len() {
                lines.push((y, i, 1));
                if head(src[i]).is_some() {
                    y += head_h;
                    i += 1;
                    continue;
                }
                let end = (i + cols).min(src.len());
                let n = (i..end).take_while(|&k| head(src[k]).is_none()).count();
                if let Some(l) = lines.last_mut() {
                    l.2 = n;
                }
                y += tile.y;
                i += n;
            }
            let (left, top) = (ui.max_rect().left(), ui.max_rect().top());
            ui.set_height(y);
            let place = |&(y, first, _): &(f32, usize, usize), k: usize| {
                let x = left + (k - first) as f32 * tile.x;
                egui::Rect::from_min_size(egui::pos2(x, top + y), tile)
            };
            if let Some(k) = scroll {
                let l = lines.partition_point(|l| l.1 <= k).saturating_sub(1);
                if let Some(l) = lines.get(l) {
                    ui.scroll_to_rect(place(l, k), None);
                }
            }
            let from = (lines.partition_point(|l| l.0 < vp.top())).saturating_sub(1);
            for l in lines[from..].iter().take_while(|l| l.0 < vp.bottom()) {
                for (k, &r) in src.iter().enumerate().skip(l.1).take(l.2) {
                    if let Some(g) = head(r) {
                        let g = &list.groups[g];
                        let at = egui::pos2(left, top + l.0);
                        let rect =
                            egui::Rect::from_min_size(at, egui::vec2(ui.available_width(), head_h));
                        let resp = ui.interact(
                            rect,
                            ui.scope_id().with(("g", g.title)),
                            egui::Sense::click(),
                        );
                        let at =
                            egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(4.0, 3.0)));
                        ui.scope_builder(at, |ui| {
                            ui.add(egui::Label::new(group_text(g)).selectable(false));
                        });
                        let title = g.title;
                        resp.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, title)
                        });
                        hits.push((r, resp));
                        continue;
                    }
                    let rect = place(l, k).shrink(2.0);
                    let e = list.base.rows.get(r);
                    let name = e.map_or(PARENT, |e| e.name.as_str());
                    let sense = egui::Sense::click_and_drag();
                    let resp = ui.interact(rect, ui.scope_id().with(("t", name)), sense);
                    resp.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::Button, true, is_sel(r), name)
                    });
                    let v = ui.visuals();
                    let fill = if is_sel(r) {
                        v.selection.bg_fill
                    } else if resp.hovered() {
                        v.widgets.hovered.weak_bg_fill
                    } else {
                        Color32::TRANSPARENT
                    };
                    let text = e.and_then(colour).unwrap_or(if is_sel(r) {
                        v.selection.stroke.color
                    } else {
                        v.text_color()
                    });
                    let weak = v.weak_text_color();
                    ui.painter().rect_filled(rect, 4.0, fill);
                    let square = egui::Rect::from_center_size(
                        egui::pos2(rect.center().x, rect.top() + 4.0 + size / 2.0),
                        egui::vec2(size, size),
                    );
                    let mut drawn = false;
                    if let Some(e) = e.filter(|e| thumbs && view::has_thumb(e)) {
                        let path = join(local, &p.path, &e.name);
                        match s.thumbs.get(side, &path, e) {
                            Some(Some(t)) => {
                                if let Some(tex) = texture(ui, s, side, &path, t) {
                                    let px = tex.size_vec2();
                                    let f = (size / px.x).min(size / px.y);
                                    let at = egui::Rect::from_center_size(square.center(), px * f);
                                    let uv = egui::Rect::from_min_max(
                                        egui::pos2(0.0, 0.0),
                                        egui::pos2(1.0, 1.0),
                                    );
                                    ui.painter().image(tex.id(), at, uv, Color32::WHITE);
                                    drawn = true;
                                }
                            }
                            Some(None) => {}
                            None if e.size <= view::thumb_limit(local) => {
                                missing |= !s.thumbs.waiting(side, &path);
                                want.insert(e.name.clone());
                            }
                            None => {}
                        }
                    }
                    if !drawn {
                        ui.painter().text(
                            square.center(),
                            egui::Align2::CENTER_CENTER,
                            e.map_or(icons::FOLDER, icon),
                            egui::FontId::proportional(size * 0.85),
                            if is_sel(r) { text } else { weak },
                        );
                    }
                    let mut job = egui::text::LayoutJob::simple(
                        name.to_string(),
                        font.clone(),
                        text,
                        tile.x - 10.0,
                    );
                    job.halign = egui::Align::Center;
                    job.wrap.max_rows = 2;
                    job.wrap.break_anywhere = true;
                    let galley = ui.painter().layout_job(job);
                    let at = egui::pos2(rect.center().x, square.bottom() + 2.0);
                    ui.painter().galley(at, galley, text);
                    if let Some(e) = e {
                        resp.context_menu(|ui| menu(ui, r, d, out));
                        let mut tip = vec![e.name.clone()];
                        if !e.is_dir() {
                            tip.push(human_size(e.size));
                        }
                        tip.push(time_text(e.mtime));
                        hits.push((r, resp.on_hover_text(tip.join("\n"))));
                    } else {
                        hits.push((r, resp));
                    }
                }
            }
        });
    if missing {
        let names = want;
        out.push(Msg::Files(FmMsg::ThumbsWant { id, side, names }));
    }
    (hits, page)
}

/// The View menu of a pane.
pub(super) fn menu(
    ui: &mut egui::Ui,
    s: &FileSession,
    side: Side,
    places: &BTreeMap<String, Places>,
    out: &mut Vec<Msg>,
) {
    let id = s.id;
    let now = &s.pane(side).look;
    let config = egui::containers::menu::MenuConfig::new()
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let button = egui::Button::new(il(icons::SLIDERS, "View")).small();
    let (r, _) = egui::containers::menu::MenuButton::from_button(button)
        .config(config)
        .ui(ui, |ui| {
            let mut look = now.clone();
            ui.strong("Show as");
            ui.horizontal(|ui| {
                ui.radio_value(&mut look.mode, Mode::Details, "Details");
                ui.radio_value(&mut look.mode, Mode::Icons, "Icons");
            });
            if look.mode == Mode::Icons {
                let step = f64::from(view::ICON_STEP);
                ui.add(
                    egui::Slider::new(&mut look.icon, view::ICON_MIN..=view::ICON_MAX)
                        .step_by(step)
                        .text("Size (Ctrl + mouse wheel)"),
                );
            }
            ui.separator();
            ui.strong("Groups");
            for g in GroupBy::ALL {
                ui.radio_value(&mut look.group, g, g.title());
            }
            ui.separator();
            // The details view sorts by its headers.
            if look.mode == Mode::Icons {
                ui.strong("Sort by");
                for c in [SortCol::Name, SortCol::Size, SortCol::Modified] {
                    ui.radio_value(&mut look.sort, c, c.title());
                }
                ui.checkbox(&mut look.descending, "Descending");
            } else {
                ui.strong("Columns");
                let owner = !s.local_side(side);
                for c in SortCol::HIDEABLE {
                    if c == SortCol::Owner && !owner {
                        continue;
                    }
                    let mut on = !look.hidden.contains(&c);
                    if ui.checkbox(&mut on, c.title()).changed() {
                        if on {
                            look.hidden.remove(&c);
                        } else {
                            look.hidden.insert(c);
                        }
                    }
                }
            }
            if look != *now {
                out.push(Msg::Files(FmMsg::Look { id, side, look }));
            }
            ui.separator();
            let mut on = thumbs_on(s, side, places);
            let why = thumbs_blocked(s, side);
            let text = if s.local_side(side) {
                "Thumbnails of pictures".to_string()
            } else {
                format!("Thumbnails of pictures on {}", s.host.alias)
            };
            let r = ui
                .add_enabled(why.is_none(), egui::Checkbox::new(&mut on, text))
                .on_hover_text("In the icons view, only for what is on screen; pictures up to 32 MiB here, 4 MiB on a host (each is read over SFTP)")
                .on_disabled_hover_text(why.unwrap_or(""));
            if r.changed() {
                out.push(Msg::Files(FmMsg::ThumbsOn { id, side, on }));
            }
            ui.separator();
            if ui
                .button("Reset to default")
                .on_hover_text("For this folder and those below it")
                .clicked()
            {
                out.push(Msg::Files(FmMsg::LookReset { id, side }));
                ui.close();
            }
        });
    r.on_hover_text(
        "Details or icons, groups and columns; remembered for this folder and those below it",
    );
}
