mod app;
mod audio;
mod cli;
mod detect;
mod discogs;
mod export;
mod ffmpeg;
mod history;
mod player;
mod ui;
mod update;

use std::path::PathBuf;

use eframe::egui;

#[cfg(windows)]
mod console {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
        fn FreeConsole() -> i32;
    }

    /// True when the console exists only for this program (started from Explorer or by
    /// dropping a file on the .exe), so it closes as soon as the program ends.
    pub fn is_own() -> bool {
        let mut ids = [0u32; 4];
        unsafe { GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) == 1 }
    }

    pub fn hide() {
        unsafe {
            FreeConsole();
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    match cli::parse(args) {
        Ok(cli::Mode::Help) => println!("{}", cli::HELP),
        Ok(cli::Mode::Cli(o)) => {
            let code = cli::run(o);
            #[cfg(windows)]
            if console::is_own() {
                println!("\nFertig – Enter schließt das Fenster.");
                let _ = std::io::stdin().read_line(&mut String::new());
            }
            std::process::exit(code);
        }
        Ok(cli::Mode::Gui { open, screenshot }) => {
            #[cfg(windows)]
            if console::is_own() {
                console::hide();
            }
            if let Err(e) = run_gui(open, screenshot) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    }
}

/// The window title with the version from Cargo.toml, the one place the number is kept
/// (a compiled program has to be built again for a new number anyway).
fn window_title() -> String {
    format!("Vinyl Slicer v{}", env!("CARGO_PKG_VERSION"))
}

fn run_gui(open: Option<PathBuf>, screenshot: Option<PathBuf>) -> eframe::Result {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(window_title())
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([960.0, 600.0]);
    if screenshot.is_some() {
        // Design review: VINYL_SLICER_SHOT_SIZE=960x600 captures another window size.
        let size = std::env::var("VINYL_SLICER_SHOT_SIZE").ok().and_then(|s| {
            let (w, h) = s.trim().split_once(['x', 'X'])?;
            Some([w.trim().parse::<f32>().ok()?, h.trim().parse::<f32>().ok()?])
        });
        if let Some([w, h]) = size {
            viewport = viewport.with_inner_size([w.max(960.0), h.max(600.0)]);
        }
        // Never steal focus from the person while a check takes the picture.
        viewport = viewport.with_active(false);
        #[cfg(windows)]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions { viewport, ..Default::default() };
    #[cfg(target_os = "macos")]
    if screenshot.is_some() {
        options.event_loop_builder = Some(Box::new(|builder| {
            use eframe::winit::platform::macos::EventLoopBuilderExtMacOS;
            builder.with_activate_ignoring_other_apps(false);
        }));
    }
    eframe::run_native(
        "Vinyl Slicer",
        options,
        Box::new(move |cc| Ok(Box::new(app::SlicerApp::new(cc, open, screenshot)))),
    )
}

#[cfg(test)]
mod tests {
    use super::window_title;

    #[test]
    fn window_title_shows_the_version_of_the_project_file() {
        let version = env!("CARGO_PKG_VERSION");
        assert_eq!(window_title(), format!("Vinyl Slicer v{version}"));
    }
}
