//! Trial of Telepad's window with GPUI (#275): the shell and the Hosts page on
//! the real model and runtime. Run with `cargo run -p telepad-gpui`.
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]
// Handlers shared by several elements are `Rc<dyn Fn(…)>`.
#![allow(clippy::type_complexity)]

// GPUI's macros name the crate `gpui`; gpui-kit is it under another name.
extern crate gpui_kit as gpui;

mod assets;
mod certs;
mod cluster;
mod config;
mod core;
mod database;
mod database_dialogs;
mod database_structure;
mod desk;
mod dialogs;
mod docker;
mod file_list;
mod files;
mod files_dialogs;
mod files_panel;
mod host;
mod host_editor;
mod host_sync;
mod hosts;
mod icons;
mod keymap;
mod keys;
mod logins;
mod menu;
mod mykeys;
mod pages;
mod picker;
mod portainer;
mod preview;
mod schemes;
mod security;
mod sets;
mod shell;
mod speed;
mod strategy;
mod table;
#[cfg(test)]
mod tests;
mod text_editor;
mod theme;
mod ui;

use gpui_kit::*;

/// Files given on the command line, as for `telepad`.
#[derive(Default, Clone)]
pub struct Args {
    pub config: Option<String>,
    pub db: Option<String>,
    pub prefs: Option<String>,
    pub history: Option<String>,
    pub update_db: Option<String>,
    /// The 100 000 row page instead of Telepad.
    pub speed: bool,
}

fn args() -> Args {
    let mut a = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        match k.as_str() {
            "--config" => a.config = it.next(),
            "--db" => a.db = it.next(),
            "--prefs" => a.prefs = it.next(),
            "--history" => a.history = it.next(),
            "--update-db" => a.update_db = it.next(),
            "--speed" => a.speed = true,
            _ => {}
        }
    }
    a
}

fn main() {
    let started = std::time::Instant::now();
    // Before any thread starts: may replace this process.
    telepad_core::platform::x11_when_wayland_has_no_vulkan();
    let args = args();
    application().with_assets(assets::Assets).run(move |cx| {
        init(cx);
        if let Err(e) = assets::add_fonts(cx) {
            eprintln!("icon font: {e}");
        }
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1280.), px(800.)), cx)),
            window_min_size: Some(size(px(900.), px(500.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Telepad (GPUI trial)".into()),
                ..Default::default()
            }),
            app_id: Some("telepad-gpui".into()),
            ..Default::default()
        };
        if args.speed {
            theme::apply(true, cx);
            open_window(options, cx, |w, cx| cx.new(|cx| speed::Speed::new(w, cx)))
                .detach_and_log_err(cx);
            return;
        }
        open_window(options, cx, move |w, cx| {
            let core = core::Core::start(&args, cx);
            w.on_next_frame(move |_, _| {
                println!("first frame after {} ms", started.elapsed().as_millis());
            });
            cx.new(|cx| shell::Shell::new(core, w, cx))
        })
        .detach_and_log_err(cx);
    });
}
