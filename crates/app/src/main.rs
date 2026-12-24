// No console window beside the app on Windows. `numo relay` still gets the pipes it's given.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
mod audio;
// Windows has no call audio yet, so it gets a stand-in that never starts.
#[cfg(not(target_os = "macos"))]
#[path = "audio_off.rs"]
mod audio;
mod call;
mod chat;
mod face;
mod keys;
mod library;
mod look;
mod trial;
mod view;

use std::{
    env,
    path::{Path, PathBuf},
    process::ExitCode,
};

use chat::{Chat, Start};
use gpui_kit::component::TitleBar;
use gpui_kit::*;

actions!(numo, [NewBot, AddFolder, Stop, UsePlan, UseKey, Quit]);

assets::icon_assets!(CallIcons, [Phone, MicOff, MessageSquare, AudioLines]);
// A handset laid down, drawn for Numo, as the icon sets only have a crossed-out phone.
pub const HANG_UP: &str = "icons/hang-up.svg";

// gpui-kit's own icons, plus the few Numo adds for calls.
struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if path == HANG_UP {
            return Ok(Some(std::borrow::Cow::Borrowed(include_bytes!("hang-up.svg"))));
        }
        match CallIcons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut all = assets::Assets.list(path)?;
        all.extend(CallIcons.list(path)?);
        Ok(all)
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        // Claude Code runs this to reach the tools in the open app.
        ["relay", door] => match numo_core::relay(Path::new(door)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("numo relay: {error}");
                ExitCode::FAILURE
            }
        },
        ["trial"] => open_app(Start::Trial),
        [folder] => open_app(Start::Folder(PathBuf::from(folder))),
        _ => open_app(Start::Fresh),
    }
}

fn open_app(start: Start) -> ExitCode {
    application().with_assets(Icons).run(move |cx| {
        gpui_kit::init(cx);
        look::apply(cx);
        cx.set_quit_mode(QuitMode::LastWindowClosed);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([
            // Secondary is Cmd on a Mac and Ctrl elsewhere.
            KeyBinding::new("secondary-n", NewBot, None),
            KeyBinding::new("secondary-o", AddFolder, None),
            KeyBinding::new("secondary-.", Stop, None),
            KeyBinding::new("secondary-q", Quit, None),
        ]);
        cx.set_menus([Menu::new("Numo").items([
            MenuItem::action("New Bot…", NewBot),
            MenuItem::action("Add a Folder…", AddFolder),
            MenuItem::action("Stop", Stop),
            MenuItem::separator(),
            MenuItem::action("Use Your Claude Plan…", UsePlan),
            MenuItem::action("Use an API Key…", UseKey),
            MenuItem::separator(),
            MenuItem::action("Quit Numo", Quit),
        ])]);

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1060.), px(740.)), cx)),
            window_min_size: Some(size(px(700.), px(520.))),
            titlebar: Some(TitlebarOptions {
                traffic_light_position: Some(point(px(18.), px(19.))),
                ..TitleBar::title_bar_options()
            }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| Chat::new(start, window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
    ExitCode::SUCCESS
}
