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

mod bit_histogram;
mod busy_button;
mod card_part;
mod cooling_card;
mod cpu_chooser;
mod cpu_map;
mod derived_power_dialog;
mod errors_section;
mod events_section;
pub(crate) mod graph;
mod graph_card;
mod hardware_view;
mod history_view;
mod interrupted_card;
mod memory_card;
mod package_card;
mod pinned_graph;
mod pinned_rows;
mod preferences_dialog;
mod quick_check_card;
mod result_page;
mod result_sections;
mod run_view;
mod sensors_view;
mod sequence_page;
mod setup_page;
mod share_dialog;
mod temperature_bar;
mod test_view;

pub(crate) use bit_histogram::BitHistogram;
pub(crate) use busy_button::{BusyButton, spin_while_animated};
pub(crate) use cooling_card::CoolingCard;
pub(crate) use cpu_chooser::CpuChooser;
pub(crate) use cpu_map::CpuMap;
pub(crate) use derived_power_dialog::DerivedPowerDialog;
pub(crate) use errors_section::ErrorsSection;
pub(crate) use events_section::EventsSection;
pub(crate) use graph_card::GraphCard;
pub(crate) use hardware_view::HardwareView;
pub(crate) use history_view::HistoryView;
pub(crate) use interrupted_card::InterruptedCard;
pub(crate) use memory_card::MemoryCard;
pub(crate) use package_card::PackageCard;
pub(crate) use pinned_graph::PinnedGraph;
pub(crate) use pinned_rows::PinnedRows;
pub(crate) use preferences_dialog::PreferencesDialog;
pub(crate) use quick_check_card::QuickCheckCard;
pub(crate) use result_page::ResultPage;
pub(crate) use result_sections::ResultSections;
pub(crate) use run_view::RunView;
pub(crate) use sensors_view::{ScrollTarget, SensorsView};
pub(crate) use sequence_page::SequencePage;
pub(crate) use setup_page::SetupPage;
pub(crate) use share_dialog::ShareDialog;
pub(crate) use temperature_bar::TemperatureBar;
pub(crate) use test_view::{ScrollTo, TestView};
