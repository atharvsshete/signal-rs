pub mod app;
pub mod gifs;
pub mod icons;
pub mod theme;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_platform::application;

use crate::app::SignalGpuiApp;
use crate::icons::SignalIcons;

pub fn run() {
    let open_link_on_start = std::env::args().any(|a| a == "--link" || a == "--login");
    application()
        .with_assets(SignalIcons)
        .run(move |cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(1100.0), px(740.0)), cx);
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
