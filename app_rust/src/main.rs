use std::{fs::File, io::Write, panic};
use backtrace;

use dialog::DialogBox;
use display_info::DisplayInfo;
mod cli_tests;
mod commapi;
mod passthru;
mod themes;
mod widgets;
mod windows;

use iced::{window, Font, Size};
use image::ImageFormat;
use themes::images::TRAY_ICON;
use windows::window::MainWindow;

const WIN_WIDTH: u32 = 1600;
const WIN_HEIGHT: u32 = 900;
const MIN_WIN_WIDTH: u32 = 1024;
const MIN_WIN_HEIGHT: u32 = 640;

/// Returns the logical size of the primary screen.
fn get_screen_size() -> Option<(u32, u32)> {
    let screen = DisplayInfo::all()
        .ok()?
        .into_iter()
        .find(|screen| screen.is_primary)?;
    // The size is in physical pixels on Windows only.
    if cfg!(target_os = "windows") {
        let width = (screen.width as f32 / screen.scale_factor) as u32;
        let height = (screen.height as f32 / screen.scale_factor) as u32;
        return Some((width, height));
    }
    Some((screen.width, screen.height))
}

fn main() -> iced::Result {
    let mut window_settings = window::Settings::default();
    // The screen size includes the menu bar, the task bar and the title bar of
    // the window. These are left out with a margin.
    let (max_width, max_height) = get_screen_size()
        .map(|(width, height)| (width * 85 / 100, height * 85 / 100))
        .unwrap_or((WIN_WIDTH, WIN_HEIGHT));
    window_settings.size = Size::new(
        WIN_WIDTH.min(max_width) as f32,
        WIN_HEIGHT.min(max_height) as f32,
    );
    window_settings.min_size = Some(Size::new(
        MIN_WIN_WIDTH.min(max_width) as f32,
        MIN_WIN_HEIGHT.min(max_height) as f32,
    ));

    if let Ok(img) = image::load_from_memory_with_format(TRAY_ICON, ImageFormat::Png) {
        window_settings.icon =
            window::icon::from_rgba(img.to_rgba8().into_raw(), img.width(), img.height()).ok()
    }

    let args = std::env::args();
    for a in args {
        if a == "-debug_ui" {
            themes::set_debug(true)
        }
    }

    panic::set_hook(Box::new(|info|{
        let backtrace = backtrace::Backtrace::new();

        let mut report = String::from("!!! Report crash to https://github.com/rnd-ash/OpenVehicleDiag/issues/ !!!\n");
        report.push_str("\n----\n");
        report.push_str(format!("Reason: {}\nBacktrace:\n{:?}", info, backtrace).as_str());
        report.push_str("\n----\n");
        let time = chrono::Utc::now();
        let path = std::env::current_dir().unwrap().join(format!("ovd_crash-{}.txt", time.format("%F-%H_%M_%S")));
        let _ = File::create(&path).unwrap().write_all(report.as_bytes());

        let mut summary = format!("Reason: {}\n", info);
        summary.push_str(format!("Crash report written to {}\n", &path.as_os_str().to_str().unwrap()).as_str());
        summary.push_str("See crash report for more info on how to report");

        let _res = dialog::Message::new(summary)
            .title("Oh no! OpenVehicleDiag crashed")
            .show();
    }));

    iced::application(MainWindow::new, MainWindow::update, MainWindow::view)
        .title(MainWindow::title)
        .subscription(MainWindow::subscription)
        .theme(MainWindow::theme)
        // The default sans-serif font is Open Sans. Without it, cosmic-text
        // may fall back to a symbol font and no text is shown.
        .default_font(Font::with_name("Fira Sans"))
        .window(window_settings)
        .run()
}
