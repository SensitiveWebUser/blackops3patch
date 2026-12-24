// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub const ACTIVATE: &str = "blackops3patch_activate";
pub const PATCH_EXPORTS: [&str; 1] = [ACTIVATE];
pub const PATCH_EXTRA_EXPORTS: [&str; 1] = ["DllMain"];

pub const DSOUND_EXPORTS: [(u16, &str); 12] = [
    (1, "DirectSoundCreate"),
    (2, "DirectSoundEnumerateA"),
    (3, "DirectSoundEnumerateW"),
    (4, "DllCanUnloadNow"),
    (5, "DllGetClassObject"),
    (6, "DirectSoundCaptureCreate"),
    (7, "DirectSoundCaptureEnumerateA"),
    (8, "DirectSoundCaptureEnumerateW"),
    (9, "GetDeviceID"),
    (10, "DirectSoundFullDuplexCreate"),
    (11, "DirectSoundCreate8"),
    (12, "DirectSoundCaptureCreate8"),
];

pub fn dsound_export_name(ordinal: u16) -> Option<&'static str> {
    DSOUND_EXPORTS
        .iter()
        .find(|(o, _)| *o == ordinal)
        .map(|(_, n)| *n)
}

pub fn dsound_module_definition() -> String {
    let mut def = String::from("EXPORTS\n");
    for (ordinal, name) in DSOUND_EXPORTS {
        let private = if name.starts_with("Dll") {
            " PRIVATE"
        } else {
            ""
        };
        def.push_str(&format!("    {name} @{ordinal}{private}\n"));
    }
    def
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_lists_are_complete_and_distinct() {
        assert_eq!(PATCH_EXPORTS, ["blackops3patch_activate"]);
        let mut d: Vec<&str> = DSOUND_EXPORTS.iter().map(|(_, n)| *n).collect();
        d.sort_unstable();
        d.dedup();
        assert_eq!(d.len(), 12);
        assert!(!d.contains(&ACTIVATE));
    }

    #[test]
    fn dsound_ordinals_are_dense_from_one() {
        let ordinals: Vec<u16> = DSOUND_EXPORTS.iter().map(|(o, _)| *o).collect();
        assert_eq!(ordinals, (1..=12).collect::<Vec<u16>>());
    }

    #[test]
    fn dsound_create8_is_ordinal_11() {
        assert_eq!(dsound_export_name(11), Some("DirectSoundCreate8"));
        assert_eq!(dsound_export_name(5), Some("DllGetClassObject"));
        assert_eq!(dsound_export_name(0), None);
        assert_eq!(dsound_export_name(13), None);
    }

    #[test]
    fn module_definition_pins_every_ordinal() {
        let def = dsound_module_definition();
        assert!(def.starts_with("EXPORTS\n"));
        assert!(def.contains("    DirectSoundCreate8 @11\n"));
        assert!(def.contains("    DllGetClassObject @5 PRIVATE\n"));
        assert!(!def.contains("DllMain"));
        assert_eq!(def.lines().filter(|l| l.contains(" @")).count(), 12);
    }
}
