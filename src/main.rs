// Copyright 2026 Roberto Leinardi.
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.
//
// Adapted from gtk-rs-skills/skills/gtk-rs-new-app/assets/template/src/main.rs at 42eb5e9,
// originally MIT-licensed, Copyright (c) 2026 Roberto Leinardi

//! GST: stress-tests the processor and the memory, and watches the machine meanwhile.

mod application;
mod conditions;
mod config;
mod demo;
mod harness;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the Test view reads it from M4a's task 7 on")
)]
mod history_index;
// The window reads them from M4a's task 2 on (docs/internal/roadmap.md); until then only their tests
// do.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the window reads it from M4a's task 2 on")
)]
mod i18n;
mod machine_source;
mod paths;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the Test view reads it from M4a's task 7 on")
)]
mod sequences;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the setup page reads it from M4a's task 9 on")
)]
mod settings;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the window reads it from M4a's task 2 on")
)]
mod time;
mod widgets;
mod window;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the window reads it from M4a's task 2 on")
)]
mod words;

use std::{
    env, io,
    path::{Path, PathBuf},
};

use gtk::{gio, glib, prelude::*};
use tracing_subscriber::EnvFilter;

use self::application::Application;

fn main() -> glib::ExitCode {
    // INFO for this crate and WARN for everything else; override with RUST_LOG.
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(concat!(env!("CARGO_CRATE_NAME"), "=info,warn")));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(io::stderr)
        .init();

    let args: Vec<String> = env::args().collect();
    if let Some(harness_args) = harness::arguments(&args, config::is_devel()) {
        return harness::run(harness_args);
    }
    // The demo mode (Devel builds only) replaces the time, the directories and the machine before
    // the application reads them.
    let demo = match demo::arguments(&args, config::is_devel()) {
        None => None,
        Some(Err(error)) => {
            tracing::error!("{error}");
            return glib::ExitCode::from(2);
        }
        Some(Ok(demo::Request {
            mode: demo::Mode::ListShots,
            ..
        })) => {
            return match demo::capture::list() {
                Ok(list) => match io::Write::write_all(&mut io::stdout(), list.as_bytes()) {
                    Ok(()) => glib::ExitCode::SUCCESS,
                    Err(error) => {
                        tracing::error!("The list of the shots could not be written: {error}");
                        glib::ExitCode::FAILURE
                    }
                },
                Err(error) => {
                    tracing::error!("The manifest of the capture is not valid: {error}");
                    glib::ExitCode::FAILURE
                }
            };
        }
        Some(Ok(demo::Request {
            args: demo_args,
            mode,
        })) => {
            let capture = match mode {
                demo::Mode::Capture(capture) => Some(capture),
                demo::Mode::Window | demo::Mode::ListShots => None,
            };
            let backend = env::var_os("GSETTINGS_BACKEND");
            let prepared = demo::prepare(demo_args, backend.as_deref()).and_then(|session| {
                let machine = demo_args.state.machine(demo_args.machine);
                demo::load(&session.recording(machine))
                    .map(|root| (session, root, capture))
                    .map_err(demo::PrepareError::Recording)
            });
            match prepared {
                Ok(prepared) => Some(prepared),
                Err(error) => {
                    tracing::error!("{error}");
                    return glib::ExitCode::FAILURE;
                }
            }
        }
    };

    tracing::info!("GST {} ({})", config::VERSION, config::APP_ID);
    init_i18n(Path::new(config::LOCALEDIR));

    let path = match resources_path() {
        Ok(path) => path,
        Err(err) => {
            tracing::error!("Unable to locate the executable: {err}");
            return glib::ExitCode::FAILURE;
        }
    };
    match gio::Resource::load(&path) {
        Ok(resources) => gio::resources_register(&resources),
        Err(err) => {
            tracing::error!(
                "Unable to load the resources from {}: {err}",
                path.display()
            );
            return glib::ExitCode::FAILURE;
        }
    }

    match demo {
        // GTK sees only the program's name: the demo's arguments are not its options.
        Some((session, root, capture)) => {
            let app = Application::demo(session, root, capture);
            let code = app.run_with_args(&args[..1]);
            app.exit_code(code)
        }
        None => Application::new(paths::Paths::resolve(paths::profile())).run(),
    }
}

/// Selects the translation domain.
///
/// The locale itself is set by GTK: `gtk_init`, which runs in the application's `startup`, calls
/// `setlocale(LC_ALL, "")` before any string is translated.
fn init_i18n(locale_dir: &Path) {
    if let Err(err) = gettextrs::bindtextdomain(config::GETTEXT_PACKAGE, locale_dir) {
        tracing::warn!("Unable to bind the text domain: {err}");
    }
    if let Err(err) = gettextrs::textdomain(config::GETTEXT_PACKAGE) {
        tracing::warn!("Unable to switch to the text domain: {err}");
    }
}

/// The path of the compiled `GResource` bundle.
///
/// Under `meson devenv` the uninstalled bundle lives in the build directory, in the `data/`
/// directory next to the binary's `src/`; otherwise it is installed in `PKGDATADIR`.
fn resources_path() -> io::Result<PathBuf> {
    if env::var_os("MESON_DEVENV").is_some() {
        let mut path = env::current_exe()?;
        path.pop();
        path.pop();
        path.push("data/resources/resources.gresource");
        Ok(path)
    } else {
        Ok(PathBuf::from(config::PKGDATADIR).join("resources.gresource"))
    }
}
