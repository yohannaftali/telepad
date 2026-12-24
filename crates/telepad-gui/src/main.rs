//! Telepad's window: one GPUI window with the pages as inner windows on the
//! model of `telepad-app` and the effects of `telepad-runtime`.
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
mod clock;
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
mod formula;
mod host;
mod host_editor;
mod host_sync;
mod hosts;
mod icons;
mod keymap;
mod keys;
mod logins;
mod markup;
mod menu;
mod mykeys;
mod pages;
mod perf;
mod picker;
mod portainer;
mod preview;
mod schemes;
mod security;
mod sets;
mod shell;
mod strategy;
mod table;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_perf;
mod text_editor;
mod theme;
mod turn;
mod ui;

use std::sync::Arc;

use gpui_kit::*;

/// Files given on the command line.
#[derive(Default, Clone)]
pub struct Args {
    pub config: Option<String>,
    pub db: Option<String>,
    pub prefs: Option<String>,
    pub history: Option<String>,
    pub update_db: Option<String>,
    /// Only opens this host's terminal, as the Open SSH button does.
    pub open_ssh: Option<String>,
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
            "--open-ssh" => a.open_ssh = it.next(),
            _ => {}
        }
    }
    a
}

/// The window's icon where the system does not take it from the program
/// (X11); a broken picture leaves the default one.
fn app_icon() -> Option<Arc<image::RgbaImage>> {
    let png = include_bytes!("../assets/icon/telepad.png");
    let icon = image::load_from_memory(png).ok()?;
    Some(Arc::new(icon.into_rgba8()))
}

/// No graphics card with a Vulkan driver, but OpenGL is there.
#[cfg(target_os = "linux")]
fn better_with_opengl() -> bool {
    use std::task::{Context, Poll, Waker};

    let devices = |backend: wgpu::Backends| {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: backend,
            flags: wgpu::InstanceFlags::default(),
            backend_options: wgpu::BackendOptions::default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            display: None,
        });
        let all = std::pin::pin!(instance.enumerate_adapters(backend));
        match all.poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(all) => all,
            // Not outside a browser.
            Poll::Pending => Vec::new(),
        }
    };
    let hardware = |a: &wgpu::Adapter| a.get_info().device_type != wgpu::DeviceType::Cpu;
    !devices(wgpu::Backends::VULKAN).iter().any(hardware) && !devices(wgpu::Backends::GL).is_empty()
}

#[cfg(not(target_os = "linux"))]
fn better_with_opengl() -> bool {
    false
}

fn main() {
    let started = std::time::Instant::now();
    let args = args();
    if let Some(alias) = &args.open_ssh {
        let done = telepad_core::open_ssh_alias(args.config.as_deref(), args.db.as_deref(), alias);
        std::process::exit(i32::from(done.is_err()));
    }
    // Before any thread starts: may replace this process.
    telepad_core::platform::opengl_without_a_graphics_driver(better_with_opengl);
    application().with_assets(assets::Assets).run(move |cx| {
        init(cx);
        if let Err(e) = assets::add_fonts(cx) {
            eprintln!("fonts: {e}");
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
                title: Some("Telepad".into()),
                ..Default::default()
            }),
            app_id: Some("telepad".into()),
            icon: app_icon(),
            ..Default::default()
        };
        let window = open_window(options, cx, move |w, cx| {
            let core = core::Core::start(&args, w.window_handle(), cx);
            w.on_next_frame(move |_, _| {
                println!("first frame after {} ms", started.elapsed().as_millis());
            });
            cx.new(|cx| shell::Shell::new(core, w, cx))
        });
        cx.spawn(async move |_| {
            // Without a window nobody could end the program.
            if let Err(e) = window.await {
                eprintln!("Telepad cannot open its window: {e:#}");
                #[cfg(target_os = "linux")]
                eprintln!("It needs OpenGL (libEGL, Mesa) or Vulkan, on X11 or Wayland.");
                std::process::exit(1);
            }
        })
        .detach();
        cx.activate(true);
    });
}
