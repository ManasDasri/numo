mod chat;
mod look;
mod trial;
mod view;

use std::{
    env, io,
    path::{Path, PathBuf},
    process::ExitCode,
};

use chat::{Chat, Start};
use gpui_kit::component::TitleBar;
use gpui_kit::*;
use numo_core::{mcp, tools::Workspace};

actions!(numo, [Quit]);

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["mcp", folder] => serve_tools(folder),
        ["trial"] => open_app(Start::Trial),
        [folder] => open_app(Start::Folder(PathBuf::from(folder))),
        _ => open_app(Start::Fresh),
    }
}

fn serve_tools(folder: &str) -> ExitCode {
    let served = Workspace::open(Path::new(folder))
        .and_then(|workspace| mcp::serve(&workspace, io::stdin().lock(), io::stdout()));
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("numo mcp: {error}");
            ExitCode::FAILURE
        }
    }
}

fn open_app(start: Start) -> ExitCode {
    application().with_assets(assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        look::apply(cx);
        cx.set_quit_mode(QuitMode::LastWindowClosed);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.set_menus([Menu::new("Numo").items([MenuItem::action("Quit Numo", Quit)])]);

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(760.), px(720.)), cx)),
            window_min_size: Some(size(px(420.), px(400.))),
            titlebar: Some(TitleBar::title_bar_options()),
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
