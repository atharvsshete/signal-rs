pub mod app;
pub mod theme;

use gpui::{App, Bounds, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_platform::application;

use crate::app::SignalGpuiApp;

pub fn run() {
    application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1100.0), px(740.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| cx.new(|cx| SignalGpuiApp::new_persistent(Some(cx))),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
