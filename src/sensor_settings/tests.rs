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

use std::{
    sync::{Mutex, mpsc::Receiver},
    time::Duration,
};

use machine::{Root, test_util::Tree};
use tempfile::TempDir;

use super::*;

const NCT: &str = "/sys/devices/platform/nct6775.656/hwmon/hwmon2";

fn id(channel: &str) -> SensorId {
    SensorId {
        driver: "nct6798".to_owned(),
        device: "/sys/devices/platform/nct6775.656".to_owned(),
        channel: channel.to_owned(),
    }
}

fn dual() -> SensorId {
    SensorId {
        driver: "dual".to_owned(),
        device: "/sys/devices/platform/dual.0".to_owned(),
        channel: "temp1".to_owned(),
    }
}

/// A board with "Water In" (temp7, labelled), temp1 (no label), curr1 and in0, and two hwmon
/// devices under one parent that share their identities.
fn machine() -> (Tree, Sensors) {
    let tree = Tree::new();
    tree.file(&format!("{NCT}/name"), "nct6798\n")
        .file(&format!("{NCT}/temp7_input"), "31000\n")
        .file(&format!("{NCT}/temp7_label"), "Water In\n")
        .file(&format!("{NCT}/temp1_input"), "40000\n")
        .file(&format!("{NCT}/curr1_input"), "9000\n")
        .file(&format!("{NCT}/in0_input"), "1200\n")
        .link(&format!("{NCT}/device"), "../..")
        .link(
            "/sys/class/hwmon/hwmon2",
            "../../devices/platform/nct6775.656/hwmon/hwmon2",
        );
    for number in [3, 4] {
        let dir = format!("/sys/devices/platform/dual.0/hwmon/hwmon{number}");
        tree.file(&format!("{dir}/name"), "dual\n")
            .file(&format!("{dir}/temp1_input"), format!("{number}0000\n"))
            .link(&format!("{dir}/device"), "../..")
            .link(
                &format!("/sys/class/hwmon/hwmon{number}"),
                &format!("../..{}", &dir[4..]),
            );
    }
    let sensors = Sensors::read(&Root::live(tree.path()));
    (tree, sensors)
}

fn target(settings: &SensorSettings, sensors: &Sensors, id: &SensorId) -> Target {
    settings
        .target(sensors, id, "Derived power")
        .expect("a target")
}

fn pair() -> Pair {
    Pair {
        current: id("curr1"),
        voltage: id("in0"),
    }
}

#[test]
fn the_identities_of_the_tree_are_as_the_tests_expect() {
    let (_tree, sensors) = machine();
    assert!(matches!(
        sensors.resolve(&id("temp7")),
        Resolution::Unique(_)
    ));
    assert_eq!(sensors.resolve(&dual()), Resolution::Ambiguous);
}

#[test]
fn a_rename_is_trimmed_and_the_original_name_is_no_rename() {
    let (_tree, sensors) = machine();
    let mut settings = SensorSettings::default();
    let water = target(&settings, &sensors, &id("temp7"));
    assert_eq!(water.original(), "Water In");
    settings.rename(&water, "  Loop  ");
    assert_eq!(settings.name(&id("temp7")), Some("Loop"));
    settings.rename(&water, " Water In ");
    assert_eq!(settings.name(&id("temp7")), None, "the driver's label");
    settings.rename(&water, "Loop");
    settings.rename(&water, "   ");
    assert_eq!(settings.name(&id("temp7")), None, "an empty name");

    let unlabelled = target(&settings, &sensors, &id("temp1"));
    assert_eq!(unlabelled.original(), "temp1");
    settings.rename(&unlabelled, "temp1");
    assert_eq!(settings.name(&id("temp1")), None, "the input name");
    assert_eq!(
        settings,
        SensorSettings::default(),
        "nothing is left behind"
    );
}

#[test]
fn hiding_unpins_and_undo_pins_again_at_the_end() {
    let (_tree, sensors) = machine();
    let mut settings = SensorSettings::default();
    let water = target(&settings, &sensors, &id("temp7"));
    let core = target(&settings, &sensors, &id("temp1"));
    settings.pin(&water);
    settings.pin(&core);
    let hidden = settings.hide(&water);
    assert!(hidden.unpinned());
    assert!(settings.is_hidden(&id("temp7")));
    assert_eq!(settings.pins(), [id("temp1")]);
    settings.undo_hide(hidden);
    assert!(!settings.is_hidden(&id("temp7")));
    assert_eq!(settings.pins(), [id("temp1"), id("temp7")]);

    let hidden = settings.hide(&core);
    settings.show(&core);
    assert_eq!(settings.pins(), [id("temp7")], "Show does not pin");
    drop(hidden);
    settings.hide(&core).unpinned();
    settings.pin(&core);
    assert_eq!(
        settings.pins(),
        [id("temp7")],
        "a hidden sensor is not pinned"
    );
}

#[test]
fn pins_keep_their_order_and_unpinning_removes() {
    let (_tree, sensors) = machine();
    let mut settings = SensorSettings::default();
    for channel in ["temp1", "temp7", "temp1"] {
        let target = target(&settings, &sensors, &id(channel));
        settings.pin(&target);
    }
    assert_eq!(settings.pins(), [id("temp1"), id("temp7")]);
    assert!(settings.unpin(&id("temp1")));
    assert!(!settings.unpin(&id("temp1")));
    assert_eq!(settings.pins(), [id("temp7")]);
}

#[test]
fn a_pin_on_the_derived_power_applies_only_while_it_is_on() {
    let (_tree, sensors) = machine();
    let mut settings = SensorSettings::default();
    assert_eq!(
        settings.target(&sensors, &derived_id(), "Derived power"),
        Err(Refused::DerivedOff)
    );
    settings.set_derived(pair());
    let derived = target(&settings, &sensors, &derived_id());
    assert_eq!(derived.original(), "Derived power");
    settings.pin(&derived);
    assert_eq!(settings.pinned(&sensors), [&derived_id()]);
    settings.turn_off_derived();
    assert!(settings.pinned(&sensors).is_empty(), "ignored while off");
    assert_eq!(settings.pins(), [derived_id()], "but kept");
}

#[test]
fn derived_power_off_then_on_gives_back_its_name_hidden_state_and_pin() {
    let (_tree, sensors) = machine();
    let mut settings = SensorSettings::default();
    settings.set_derived(pair());
    let derived = target(&settings, &sensors, &derived_id());
    settings.rename(&derived, "CPU power");
    settings.pin(&derived);
    let before = settings.clone();
    settings.turn_off_derived();
    settings.set_derived(pair());
    assert_eq!(settings, before);
    assert_eq!(settings.name(&derived_id()), Some("CPU power"));
    assert_eq!(settings.pinned(&sensors), [&derived_id()]);

    let hidden = settings.hide(&derived);
    assert!(hidden.unpinned());
    settings.turn_off_derived();
    settings.set_derived(pair());
    assert!(settings.is_hidden(&derived_id()));
}

#[test]
fn reset_clears_names_and_hidden_sensors_and_returns_to_the_initial_pins() {
    let (_tree, sensors) = machine();
    let initial = [id("temp7")];
    let mut settings = SensorSettings::with_pins(&initial);
    let core = target(&settings, &sensors, &id("temp1"));
    let water = target(&settings, &sensors, &id("temp7"));
    settings.rename(&core, "Core");
    settings.pin(&core);
    settings.hide(&water).unpinned();
    settings.set_derived(pair());
    settings.reset(&initial);
    assert_eq!(settings.name(&id("temp1")), None);
    assert!(!settings.is_hidden(&id("temp7")));
    assert_eq!(settings.pins(), initial);
    assert_eq!(
        settings.derived(),
        Some(&pair()),
        "the pair is no name, hide or pin"
    );
    settings.reset(&[]);
    assert!(
        settings.pins().is_empty(),
        "a real machine starts with no pins"
    );
}

#[test]
fn an_unknown_or_ambiguous_identity_is_no_target_and_its_settings_are_kept() {
    let (_tree, sensors) = machine();
    let gone = id("temp9");
    let text = r#"format = 1

[[pins]]
driver = "dual"
device = "/sys/devices/platform/dual.0"
channel = "temp1"

[[pins]]
driver = "nct6798"
device = "/sys/devices/platform/nct6775.656"
channel = "temp9"

[[sensor]]
driver = "dual"
device = "/sys/devices/platform/dual.0"
channel = "temp1"
name = "Was unique"
"#;
    let settings = from_toml(text).expect("parses");
    assert_eq!(
        settings.target(&sensors, &dual(), ""),
        Err(Refused::Ambiguous)
    );
    assert_eq!(settings.target(&sensors, &gone, ""), Err(Refused::Missing));
    assert!(settings.pinned(&sensors).is_empty(), "they apply to no row");
    assert_eq!(settings.name(&dual()), Some("Was unique"), "but are kept");
    let again = from_toml(&to_toml(&settings).expect("written")).expect("parses");
    assert_eq!(again, settings, "and written back");
    assert_eq!(again.pins(), [dual(), gone]);
}

#[test]
fn a_round_trip_keeps_everything() {
    let (_tree, sensors) = machine();
    let mut settings = SensorSettings::default();
    let water = target(&settings, &sensors, &id("temp7"));
    let core = target(&settings, &sensors, &id("temp1"));
    settings.rename(&water, "Loop \"in\" — ünïcode");
    settings.pin(&core);
    settings.pin(&water);
    settings.hide(&core).unpinned();
    settings.set_derived(pair());
    let text = to_toml(&settings).expect("written");
    assert!(text.starts_with("format = 1\n"), "{text}");
    assert_eq!(from_toml(&text).expect("parses"), settings);
    assert_eq!(
        from_toml("format = 1\n").expect("parses"),
        SensorSettings::default()
    );
}

#[test]
fn the_example_of_architecture_md_reads() {
    let text = r#"format = 1

[[pins]]
driver = "nct6798"
device = "/sys/devices/platform/nct6775.656"
channel = "temp7"

[derived]
current = { driver = "nct6798", device = "/sys/devices/platform/nct6775.656", channel = "curr1" }
voltage = { driver = "nct6798", device = "/sys/devices/platform/nct6775.656", channel = "in0" }

[[sensor]]
driver = "nct6798"
device = "/sys/devices/platform/nct6775.656"
channel = "temp7"
name = "Loop"

[[sensor]]
driver = "nct6798"
device = "/sys/devices/platform/nct6775.656"
channel = "temp1"
hidden = true
"#;
    let settings = from_toml(text).expect("parses");
    assert_eq!(settings.pins(), [id("temp7")]);
    assert_eq!(settings.derived(), Some(&pair()));
    assert_eq!(settings.name(&id("temp7")), Some("Loop"));
    assert!(settings.is_hidden(&id("temp1")));
}

#[test]
fn a_file_that_pins_a_hidden_sensor_loads_it_unpinned() {
    let text = r#"format = 1

[[pins]]
driver = "nct6798"
device = "/sys/devices/platform/nct6775.656"
channel = "temp7"

[[sensor]]
driver = "nct6798"
device = "/sys/devices/platform/nct6775.656"
channel = "temp7"
hidden = true
"#;
    let settings = from_toml(text).expect("parses");
    assert!(settings.is_hidden(&id("temp7")));
    assert!(settings.pins().is_empty());
}

#[test]
fn files_of_another_format_or_shape_are_refused() {
    assert!(matches!(
        from_toml("format = 2\n"),
        Err(LoadError::Future(2))
    ));
    assert!(matches!(
        from_toml("format = 0\n"),
        Err(LoadError::UnknownFormat(0))
    ));
    assert!(matches!(from_toml("pins = []\n"), Err(LoadError::NoFormat)));
    assert!(matches!(
        from_toml("format = 1\ncolour = \"red\"\n"),
        Err(LoadError::Syntax(_))
    ));
    assert!(matches!(from_toml("format = "), Err(LoadError::Syntax(_))));
}

/// A disk in memory whose writes wait for the test to let them through, one at a time.
struct SlowDisk {
    files: Mutex<BTreeMap<PathBuf, Vec<u8>>>,
    written: Mutex<Vec<SensorSettings>>,
    gate: Mutex<Receiver<()>>,
    read_error: Option<io::ErrorKind>,
}

impl SlowDisk {
    fn new(read_error: Option<io::ErrorKind>) -> (Arc<Self>, mpsc::Sender<()>) {
        let (open, gate) = mpsc::channel();
        let disk = Arc::new(Self {
            files: Mutex::new(BTreeMap::new()),
            written: Mutex::new(Vec::new()),
            gate: Mutex::new(gate),
            read_error,
        });
        (disk, open)
    }

    /// Returns once the writer is waiting at the gate.
    fn wait_at_gate(&self) {
        while self.gate.try_lock().is_ok() {
            thread::yield_now();
        }
    }

    fn written(&self) -> Vec<SensorSettings> {
        self.written.lock().expect("not poisoned").clone()
    }
}

impl Disk for SlowDisk {
    fn read(&self, path: &Path) -> Result<Vec<u8>, CappedReadError> {
        if let Some(kind) = self.read_error {
            return Err(CappedReadError::Io(io::Error::from(kind)));
        }
        self.files
            .lock()
            .expect("not poisoned")
            .get(path)
            .cloned()
            .ok_or_else(|| CappedReadError::Io(io::ErrorKind::NotFound.into()))
    }

    fn replace(&self, path: &Path, contents: &[u8]) -> io::Result<()> {
        self.gate
            .lock()
            .expect("not poisoned")
            .recv_timeout(Duration::from_secs(5))
            .expect("the test lets the write through");
        let text = std::str::from_utf8(contents).expect("text");
        self.written
            .lock()
            .expect("not poisoned")
            .push(from_toml(text).expect("a file Cautes reads"));
        self.files
            .lock()
            .expect("not poisoned")
            .insert(path.to_path_buf(), contents.to_vec());
        Ok(())
    }
}

#[test]
fn hide_undo_then_shutdown_at_once_leaves_the_sensor_shown() {
    let (_tree, sensors) = machine();
    let (disk, open) = SlowDisk::new(None);
    let path = PathBuf::from("/config/cautes/sensors.toml");
    let mut store = Store::open_with(disk.clone(), path.clone(), Vec::new());
    let water = target(store.settings(), &sensors, &id("temp7"));
    assert_eq!(water.id(), &id("temp7"));
    store.edit(|settings| settings.pin(&water));
    // The pin's write is held at the gate while Hide and Undo come.
    disk.wait_at_gate();
    let hidden = store.edit(|settings| settings.hide(&water));
    store.edit(|settings| settings.undo_hide(hidden));
    assert_eq!(store.outstanding(), 3);
    open.send(()).expect("the writer waits");
    open.send(()).expect("the writer waits");
    store.finish();

    let written = disk.written();
    assert_eq!(
        written.len(),
        2,
        "the pin, then the newest state: the hidden one never"
    );
    let last = &written[1];
    assert!(!last.is_hidden(&id("temp7")));
    assert_eq!(last.pins(), [id("temp7")]);

    let restarted = Store::open_with(disk, path, Vec::new());
    assert!(!restarted.settings().is_hidden(&id("temp7")));
    assert_eq!(restarted.settings().pins(), [id("temp7")]);
}

#[test]
fn a_newer_state_replaces_a_pending_older_one() {
    let (_tree, sensors) = machine();
    let (disk, open) = SlowDisk::new(None);
    let mut store = Store::open_with(disk.clone(), PathBuf::from("/s.toml"), Vec::new());
    let water = target(store.settings(), &sensors, &id("temp7"));
    store.edit(|settings| settings.rename(&water, "One"));
    // The first write is at the gate, so the next two are pending together.
    disk.wait_at_gate();
    store.edit(|settings| settings.rename(&water, "Two"));
    store.edit(|settings| settings.rename(&water, "Three"));
    open.send(()).expect("the writer waits");
    open.send(()).expect("the writer waits");
    store.finish();
    let names: Vec<Option<String>> = disk
        .written()
        .iter()
        .map(|settings| settings.name(&id("temp7")).map(str::to_owned))
        .collect();
    assert_eq!(names, [Some("One".to_owned()), Some("Three".to_owned())]);
}

#[test]
fn an_edit_that_changes_nothing_is_not_written() {
    let (_tree, sensors) = machine();
    let (disk, _open) = SlowDisk::new(None);
    let mut store = Store::open_with(disk, PathBuf::from("/s.toml"), Vec::new());
    let water = target(store.settings(), &sensors, &id("temp7"));
    store.edit(|settings| settings.rename(&water, "Water In"));
    assert_eq!(store.outstanding(), 0);
}

#[test]
fn a_state_above_the_cap_is_not_written_and_stays_in_memory() {
    let (_tree, sensors) = machine();
    let (disk, open) = SlowDisk::new(None);
    let path = PathBuf::from("/s.toml");
    let mut store = Store::open_with(disk.clone(), path.clone(), Vec::new());
    let water = target(store.settings(), &sensors, &id("temp7"));
    store.edit(|settings| settings.rename(&water, "Small"));
    disk.wait_at_gate();
    open.send(()).expect("the writer waits");
    let huge = "x".repeat(usize::try_from(MAX_BYTES).expect("small"));
    store.edit(|settings| settings.rename(&water, &huge));
    let finished = store.settings().clone();
    store.finish();
    assert_eq!(finished.name(&id("temp7")), Some(huge.as_str()));
    assert_eq!(disk.written().len(), 1, "only the small state");
    let restarted = Store::open_with(disk, path, Vec::new());
    assert_eq!(restarted.settings().name(&id("temp7")), Some("Small"));
}

#[test]
fn a_file_that_cannot_be_read_is_never_written() {
    let (_tree, sensors) = machine();
    let (disk, _open) = SlowDisk::new(Some(io::ErrorKind::PermissionDenied));
    let mut store = Store::open_with(disk.clone(), PathBuf::from("/s.toml"), Vec::new());
    let water = target(store.settings(), &sensors, &id("temp7"));
    store.edit(|settings| settings.pin(&water));
    assert_eq!(store.settings().pins(), [id("temp7")], "the change applies");
    assert_eq!(store.outstanding(), 0);
    store.finish();
    assert!(disk.written().is_empty(), "the file is never written");
}

#[test]
fn files_cautes_does_not_read_are_kept_byte_identical_after_an_edit() {
    let (_tree, sensors) = machine();
    let too_large = format!(
        "format = 1\n{}",
        "#".repeat(usize::try_from(MAX_BYTES).expect("small"))
    );
    let cases: [(&str, Vec<u8>); 4] = [
        ("does not parse", b"format = 1\npins = [".to_vec()),
        ("format 2", b"format = 2\nfuture = true\n".to_vec()),
        ("above the cap", too_large.into_bytes()),
        ("not text", vec![0xff, 0xfe, 0x00]),
    ];
    for (case, contents) in cases {
        let dir = TempDir::new().expect("a temporary directory");
        let path = dir.path().join("cautes").join("sensors.toml");
        fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
        fs::write(&path, &contents).expect("written");
        let mut store = Store::open(path.clone(), vec![id("temp7")]);
        assert_eq!(
            store.settings().pins(),
            [id("temp7")],
            "{case}: the initial pins"
        );
        let core = target(store.settings(), &sensors, &id("temp1"));
        store.edit(|settings| settings.pin(&core));
        store.finish();
        assert_eq!(fs::read(&path).expect("kept"), contents, "{case}");
        assert_eq!(
            fs::read_dir(path.parent().expect("a parent"))
                .expect("listed")
                .count(),
            1,
            "{case}: no temporary file either"
        );
    }
}

#[test]
fn a_missing_file_starts_from_the_initial_pins_and_is_written_on_the_first_edit() {
    let (_tree, sensors) = machine();
    let dir = TempDir::new().expect("a temporary directory");
    let path = dir.path().join("cautes-devel").join("sensors.toml");
    let mut store = Store::open(path.clone(), vec![id("temp7")]);
    assert_eq!(store.settings().pins(), [id("temp7")]);
    assert_eq!(store.initial_pins(), [id("temp7")]);
    assert!(!path.exists(), "nothing is written before an edit");
    let core = target(store.settings(), &sensors, &id("temp1"));
    store.edit(|settings| settings.pin(&core));
    store.finish();
    let restarted = Store::open(path, Vec::new());
    assert_eq!(restarted.settings().pins(), [id("temp7"), id("temp1")]);
}
