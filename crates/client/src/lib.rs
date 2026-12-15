//! `iwbtg-client <package>`: opens a game package in a window (docs/ARCHITECTURE.md).
//! `iwbtg-client --select <folder>`: a placeholder list of the packages in a folder; quitting a
//! game goes back to it (docs/ARCHITECTURE.md).
//! `iwbtg-client --ui-gallery`: the UI kit's component gallery (docs/ARCHITECTURE.md).
//!
//! The sim ticks at the game's rate on a fixed clock, whatever the frame rate; every visible
//! instance with a sprite is drawn where the sim last put it.
//!
//! Each module owns its command-line flags and its systems; it exposes both from one
//! `Registration` item (a clap `Args` group and a Bevy `Plugin`). The list below is the only
//! place a module is named: the `client_modules!` macro declares it, flattens its group into the
//! command line, and runs its startup checks and plugin in list order. A new module adds one
//! line here and a `Registration` in its own file, so parallel client work doesn't collide in
//! this file (#530, docs/ARCHITECTURE.md).

// The browser build has no command line: `web.rs` fetches a package and runs the same module list
// with every group's default, so the CLI path is compiled there but not called.
#![cfg_attr(target_arch = "wasm32", allow(dead_code, unused_imports))]

mod input;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
mod instance;
mod locale;
mod logging;
mod registration;
mod render_fix;
mod save_hint;
#[cfg(any(test, all(target_arch = "wasm32", target_os = "unknown")))]
mod scene_state;
mod settings;
mod startup_profile;
mod storage;
#[cfg(test)]
mod testkit;
mod time;
#[cfg(any(test, all(target_arch = "wasm32", target_os = "unknown")))]
mod web;

use std::process::ExitCode;

use clap::Parser;

// One line per feature module. The order is the order startup checks and plugins run: the shell
// first (the other plugins use its states), the bindings before the screen flags (`--show-bindings`
// ends startup), the screens and the UI before their standalone modes (`--ui-gallery`,
// `card.preview`), and the run plugins last.
client_modules! {
    shell,
    developer,
    bindings,
    controls,
    perf,
    screen,
    hud,
    ui,
    card,
    profile,
    package,
    savefile,
    audio,
    mods,
    view,
    art,
    visual,
    practice,
    retry,
    skip,
    pause,
    results,
    session,
    viewer,
    ghost,
    stats,
    livesplit,
    replays,
    import,
    overlay,
    loading,
    particles,
    death_blood,
    script_draw,
    script_error,
    updater,
    settings_screen,
    room_check,
}

/// The native entry point: parses the command line and runs the client.
#[cfg(not(target_arch = "wasm32"))]
pub fn run() -> ExitCode {
    let mut args = Args::parse();
    // A second double-click hands its package to the running client and exits (#647).
    if let Some(package) = args.package.package.as_deref()
        && instance::hand_off(package)
    {
        return ExitCode::SUCCESS;
    }
    // A double-click has no package and no mode: open the main menu on the folder beside the
    // client, the way a desktop app starts, instead of printing a missing-argument error to a
    // console nobody sees (#1606). Explicit `--select` and standalone modes keep their meaning.
    let standalone = args.ui.ui_gallery
        || args.ui.route_preview
        || args.card.card_preview.is_some()
        || args.controls.controls.is_some()
        || !args.bindings.bind.is_empty()
        || args.bindings.show_bindings;
    if args.package.package.is_none()
        && args.shell.select.is_none()
        && !standalone
        && let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        args.shell.select = Some(dir.to_path_buf());
    }
    // The settings file gives the defaults the flags override (settings.rs).
    let settings = settings::load(false);
    // What the modules need from each other's flags before any plugin is built.
    let startup = registration::Startup {
        package: args.package.package.clone(),
        library: args.shell.select.clone(),
        ranked: args.view.ranked,
        trace_mode: args.package.trace_mode,
        window: args.screen.window,
        ratio: args
            .screen
            .ratio
            .as_deref()
            .and_then(|r| screen::parse_ratio(r).ok().flatten()),
        // Resolved once (#1204): flag, then the settings file, then the build.
        developer: iwbtg_format::developer::resolve(
            args.developer.explicit(),
            settings.developer,
            cfg!(feature = "dev"),
        ),
    };
    // The language first: the standalone modes below draw text too.
    if let Err(e) = settings_screen::apply_language(&args.settings_screen) {
        return exit_code(Err(e));
    }
    // Validate the flags and open any standalone mode (gallery, card preview, `--show-bindings`).
    if let Some(result) = args.prepare(&startup) {
        return exit_code(result);
    }
    let first = args.package.package.clone();
    let trace_mode = args.package.trace_mode;
    // Only a client that will show the normal UI takes a hand-off; a standalone mode ignores it.
    instance::serve();
    let result = view::run(first.as_deref(), args.view.clone(), trace_mode, move |app| {
        // Developer builds answer the Bevy Remote Protocol on 127.0.0.1:15702 (`cargo xtask
        // live`), and only while the resolved developer mode is on (#1204).
        #[cfg(feature = "dev")]
        {
            if startup.developer.is_on() {
                app.add_plugins(bevy_brp_extras::BrpExtrasPlugin::default());
            }
        }
        args.add_plugins(app, &startup)
    });
    exit_code(result)
}

fn exit_code(result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// In a browser there is no command line: `web.rs` opens the UI gallery or fetches a package over
/// HTTP and runs the client (docs/ARCHITECTURE.md).
#[cfg(target_arch = "wasm32")]
pub fn run_web() {
    #[cfg(target_os = "unknown")]
    {
        input::watch_unmapped_pads();
        web::start();
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    /// Clap checks the flattened groups only when it builds the command: two modules with the same
    /// flag or group name fail here instead of at start-up.
    #[test]
    fn the_command_line_is_consistent() {
        super::Args::command().debug_assert();
    }

    /// The release metadata is the only thing that registers `.iwbz` with the OS; a typo there
    /// is otherwise found only after an install (#647).
    #[test]
    fn release_metadata_registers_iwbz() {
        let windows = include_str!("../../../packaging/windows/iwbtg-client.iss");
        assert!(windows.contains(r#"Subkey: "Software\Classes\.iwbz""#));
        assert!(windows.contains(r#"ValueData: "IWBTGCollection.iwbz""#));
        assert!(windows.contains("DefaultIcon"));
        assert!(windows.contains(r#"ValueData: """{app}\iwbtg-client.exe"" ""%1""""#));

        let desktop = include_str!("../../../packaging/linux/iwbtg-client.desktop");
        assert!(desktop.contains("MimeType=application/x-iwbz;"));
        let mime = include_str!("../../../packaging/linux/iwbtg-collection.xml");
        assert!(mime.contains(r#"<mime-type type="application/x-iwbz">"#));
        assert!(mime.contains(r#"<glob pattern="*.iwbz"/>"#));
    }
}
