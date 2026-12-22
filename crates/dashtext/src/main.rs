//! Dashtext: quick capture for plain text, inspired by Drafts.

#![cfg_attr(
    all(windows, feature = "windows-gui", not(test)),
    windows_subsystem = "windows"
)]

// gpui-fast's macros emit `gpui::` paths, where gpui-pre's emit `::gpui_kit::`.
extern crate gpui_kit as gpui;

mod api;
mod app;
mod assets;
mod automation;
mod capture;
mod cli;
mod commands;
mod dialogs;
mod drafts;
mod file_editor;
mod guide;
mod heddly;
mod i18n;
mod instance;
mod library;
mod lines;
mod menus;
mod okf;
mod paths;
mod picker;
mod preferences;
mod section_handoff;
mod self_test;
#[cfg(target_os = "linux")]
mod shortcuts;
mod snapshots;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod sync;
mod tag_completion;
#[cfg(test)]
mod test_support;
mod theme;
mod time_format;
mod widget;
#[cfg(windows)]
mod windows_shell;

use std::process::ExitCode;

use anyhow::Context as _;
use clap::Parser as _;
use dashtext_core::Store;

use crate::assets::AppAssets;
use crate::cli::Cli;
use crate::cli::Invocation;
use crate::instance::Claim;
use crate::instance::Request;
use crate::library::Library;
use crate::paths::Paths;

fn main() -> ExitCode {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("warn,dashtext=info"),
    )
    .init();

    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("dashtext: {error:#}");
            // Explorer's Send To target has no console for diagnostics.
            #[cfg(all(windows, feature = "windows-gui", not(test)))]
            windows_shell::report_launch_error(&error);
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> anyhow::Result<()> {
    // A self-test must never open the user's library or contact a running instance.
    if cli.self_test {
        return self_test::run();
    }
    let paths = Paths::resolve()?;

    match cli.run(&paths)? {
        Invocation::Done => Ok(()),
        Invocation::Gui(request) => match instance::claim(&paths, &request)? {
            Claim::Forwarded => Ok(()),
            Claim::Primary(listener) => run_gui(&paths, listener, request),
        },
    }
}

fn run_gui(paths: &Paths, listener: instance::Listener, request: Request) -> anyhow::Result<()> {
    // Answer other launches right away; requests queue until the app runs.
    // Serving only after opening the library would let a slow open look like
    // a stale socket to a second launch.
    let (sender, requests) = async_channel::bounded(16);
    #[cfg(target_os = "macos")]
    let opener = sender.clone();
    let socket = listener.serve(sender)?;

    let library_path = paths.library();
    let store = Store::open(&library_path).with_context(|| {
        format!(
            "could not open the draft library at {}",
            library_path.display()
        )
    })?;

    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    if sync::available() {
        store.sync_init()?;
    }
    let snapshot_paths = paths.clone();
    let application = gpui_kit::application().with_assets(AppAssets);
    #[cfg(target_os = "macos")]
    application.on_reopen(app::reopen);
    #[cfg(target_os = "macos")]
    application.on_open_urls(move |urls| {
        for url in urls {
            if let Ok(url) = url::Url::parse(&url)
                && url.scheme() == "file"
                && let Ok(path) = url.to_file_path()
                && let Some(path) = path.to_str()
                && opener.try_send(Request::Markdown(path.to_owned())).is_err()
            {
                log::warn!("Too many file requests");
            }
        }
    });
    application.run(move |cx| {
        gpui_kit::init(cx);
        cx.set_app_identity(app::APP_ID, "Dashtext");

        commands::bind_keys(cx);
        Library::init(store, cx);
        preferences::Preferences::load(cx);
        snapshots::init(snapshot_paths, cx);
        i18n::init(cx);
        theme::init(cx);
        app::init(cx);
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        if sync::available() {
            sync::start(library_path, cx);
        }

        // Remove the socket on the way out so the next launch starts cleanly.
        let mut socket = Some(socket);
        cx.on_app_quit(move |_| {
            drop(socket.take());
            async {}
        })
        .detach();

        cx.spawn(async move |cx| {
            while let Ok(request) = requests.recv().await {
                cx.update(|cx| app::handle(request, cx));
            }
        })
        .detach();

        let scratchpad = request == Request::Scratchpad;
        app::handle(request, cx);
        #[cfg(windows)]
        windows_shell::init(cx);
        // A Mac capture panel takes keyboard focus without activating the Inbox.
        if !cfg!(target_os = "macos") || scratchpad {
            cx.activate(true);
        }
    });

    Ok(())
}
