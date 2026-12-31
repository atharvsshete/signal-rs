pub mod app;
pub mod gifs;
pub mod icons;
pub mod theme;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_platform::application;

use crate::app::SignalGpuiApp;
use crate::icons::SignalIcons;

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    let open_link_on_start = args.iter().any(|a| a == "--link" || a == "--login");
    let import_desktop_idx = args.iter().position(|a| a == "--import-desktop");
    let import_desktop_key = import_desktop_idx
        .and_then(|idx| args.get(idx + 1).filter(|v| !v.starts_with("--")).cloned());
    let run_desktop_import = import_desktop_idx.is_some();

    application()
        .with_assets(SignalIcons)
        .run(move |cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(1100.0), px(740.0)), cx);
            let import_key = import_desktop_key.clone();
            let task = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("signal-rs (GPUI AMOLED)".into()),
                        ..Default::default()
                    }),
                    app_id: Some("signal-rs".into()),
                    ..Default::default()
                },
                move |_, cx| {
                    cx.new(|cx| {
                        let mut app = SignalGpuiApp::new_persistent(Some(cx));
                        if run_desktop_import {
                            app.import_from_signal_desktop(import_key.clone());
                        }
                        if open_link_on_start {
                            app.start_device_linking();
                        }
                        app
                    })
                },
            );
            cx.spawn(async move |_| {
                if let Err(err) = task.await {
                    eprintln!("signal-ui-gpui: failed to open window: {err:#}");
                }
            })
            .detach();
            cx.activate(true);
        });
}
