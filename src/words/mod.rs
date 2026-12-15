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

//! Text a run, an export or the command line could also say, with no GTK in it (the rule "Words
//! without GTK", architecture.md): this module and its children use no `gtk`, `adw`, `glib` or
//! `gio` path, which the `words_without_gtk` meta-test checks. Strings only the window says stay in
//! the Blueprint templates.
//!
//! The UI never shows an engine type's `Display`, which is English for logs and the harness: it
//! shows these words.

pub(crate) mod about;
pub(crate) mod background;
pub(crate) mod cli;
pub(crate) mod cpu_map;
pub(crate) mod format;
pub(crate) mod hardware;
pub(crate) mod history;
pub(crate) mod interrupted;
pub(crate) mod kinds;
pub(crate) mod notify;
pub(crate) mod preferences;
pub(crate) mod report;
pub(crate) mod retest;
pub(crate) mod run;
pub(crate) mod sensors;
pub(crate) mod sequences;
pub(crate) mod setup;
pub(crate) mod share;
pub(crate) mod test_view;
pub(crate) mod tray;
pub(crate) mod warnings;
