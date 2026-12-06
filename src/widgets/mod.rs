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

//! The views and cards of the window, each a widget of its own with its own template.

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the setup page of M4a's task 9 opens the dialog")
)]
mod cpu_chooser;
mod interrupted_card;
mod quick_check_card;
mod test_view;

#[cfg_attr(
    not(test),
    expect(
        unused_imports,
        reason = "the setup page of M4a's task 9 opens the dialog"
    )
)]
pub(crate) use cpu_chooser::CpuChooser;
pub(crate) use interrupted_card::InterruptedCard;
pub(crate) use quick_check_card::QuickCheckCard;
pub(crate) use test_view::TestView;
