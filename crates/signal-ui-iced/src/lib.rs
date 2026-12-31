pub mod app;
pub mod theme;

use app::SignalIcedApp;

pub fn run() -> iced::Result {
    iced::application(
        SignalIcedApp::boot,
        SignalIcedApp::update,
        SignalIcedApp::view,
    )
    .title(SignalIcedApp::title)
    .theme(SignalIcedApp::theme)
    .subscription(SignalIcedApp::subscription)
    .run()
}
