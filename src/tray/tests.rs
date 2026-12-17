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

use super::*;
use crate::tray_model::TrayIcon;

fn tray(model: TrayModel) -> (CautesTray, async_channel::Receiver<TrayMessage>) {
    let mut lifecycle = TrayLifecycle::<()>::default();
    let generation = lifecycle.enable().expect("the tray is off");
    let slot = ModelSlot::default();
    slot.publish(model);
    let (sender, receiver) = async_channel::unbounded();
    (CautesTray::new(generation, slot, sender), receiver)
}

/// Each item's label (an empty one for a separator), a disabled one in brackets, the submenu's
/// labels indented.
fn labels(items: &[MenuItem<CautesTray>]) -> Vec<String> {
    let mut shown = Vec::new();
    for item in items {
        match item {
            MenuItem::Standard(item) if item.enabled => shown.push(item.label.clone()),
            MenuItem::Standard(item) => shown.push(format!("[{}]", item.label)),
            MenuItem::Separator => shown.push(String::new()),
            MenuItem::SubMenu(menu) => {
                shown.push(menu.label.clone());
                shown.extend(
                    labels(&menu.submenu)
                        .into_iter()
                        .map(|label| format!("  {label}")),
                );
            }
            MenuItem::Checkmark(item) => shown.push(item.label.clone()),
            MenuItem::RadioGroup(_) => shown.push("radio".to_owned()),
        }
    }
    shown
}

fn running() -> TrayModel {
    TrayModel {
        window_shown: true,
        status: "All Cores: 20 min of 1 h, no errors".to_owned(),
        temperature: Some("Hottest: Tctl 52.3 °C".to_owned()),
        control: RunControl::Stop,
        icon: TrayIcon::Running,
    }
}

#[test]
fn a_live_run_offers_stop() {
    let (tray, _) = tray(running());
    assert_eq!(
        labels(&ksni::Tray::menu(&tray)),
        [
            "Hide Cautes",
            "",
            "[All Cores: 20 min of 1 h, no errors]",
            "[Hottest: Tctl 52.3 °C]",
            "",
            "Stop Test",
            "",
            "Quit",
        ]
    );
    assert_eq!(
        ksni::Tray::icon_name(&tray),
        format!("{}-tray-running-symbolic", config::APP_ID)
    );
    assert_eq!(ksni::Tray::tool_tip(&tray).title, "Cautes");
}

#[test]
fn a_stopping_run_reads_stopping_and_cannot_be_clicked() {
    let (tray, _) = tray(TrayModel {
        control: RunControl::Stopping,
        ..running()
    });
    assert_eq!(labels(&ksni::Tray::menu(&tray))[5], "[Stopping…]");
}

#[test]
fn no_run_offers_the_starts_and_no_temperature_without_a_sensor() {
    let (tray, _) = tray(TrayModel {
        window_shown: false,
        status: "No test running".to_owned(),
        temperature: None,
        control: RunControl::Start,
        icon: TrayIcon::Idle,
    });
    assert_eq!(
        labels(&ksni::Tray::menu(&tray)),
        [
            "Show Cautes",
            "",
            "[No test running]",
            "",
            "Start",
            "  Quick Check",
            "  All Cores, 1 hour",
            "  Core by Core, 1 round",
            "  Memory, 4 rounds",
            "  Overnight",
            "  Undervolt Check",
            "",
            "Quit",
        ]
    );
    assert_eq!(
        ksni::Tray::icon_name(&tray),
        format!("{}-tray-idle-symbolic", config::APP_ID)
    );
}

#[test]
fn underscores_are_shown_not_taken_as_access_keys() {
    let (tray, _) = tray(TrayModel {
        status: "My_Run: 1 min, no errors".to_owned(),
        temperature: Some("Hottest: CPU_Package 50.0 °C".to_owned()),
        ..running()
    });
    let labels = labels(&ksni::Tray::menu(&tray));
    assert_eq!(labels[2], "[My__Run: 1 min, no errors]");
    assert_eq!(labels[3], "[Hottest: CPU__Package 50.0 °C]");
}

#[test]
fn clicks_carry_the_trays_generation() {
    let (mut tray, receiver) = tray(TrayModel::default());
    let items = ksni::Tray::menu(&tray);
    let MenuItem::Standard(toggle) = &items[0] else {
        panic!("Show / Hide is a standard item");
    };
    (toggle.activate)(&mut tray);
    let MenuItem::SubMenu(start) = &items[4] else {
        panic!("Start is a submenu");
    };
    let MenuItem::Standard(memory) = &start.submenu[3] else {
        panic!("a start is a standard item");
    };
    (memory.activate)(&mut tray);
    let MenuItem::Standard(quit) = &items[6] else {
        panic!("Quit is a standard item");
    };
    (quit.activate)(&mut tray);
    ksni::Tray::activate(&mut tray, 0, 0);
    let actions: Vec<TrayAction> = std::iter::from_fn(|| receiver.try_recv().ok())
        .map(|message| {
            assert_eq!(message.generation, tray.generation);
            message.action
        })
        .collect();
    assert_eq!(
        actions,
        [
            TrayAction::ToggleWindow,
            TrayAction::Start(StartChoice::Memory),
            TrayAction::Quit,
            TrayAction::ToggleWindow,
        ]
    );
}

#[test]
fn the_tray_reads_the_latest_model() {
    let (tray, _) = tray(running());
    tray.model.publish(TrayModel {
        window_shown: false,
        ..running()
    });
    assert_eq!(labels(&ksni::Tray::menu(&tray))[0], "Show Cautes");
}
