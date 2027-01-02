// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

mod conf;
mod engine;
mod files;
mod fragment;
mod lobby;
mod netauth;
mod pe;
mod voice;

use crate::run::Target;

pub const ALL: &[Target] = &[
    netauth::WIRE,
    netauth::SEAL,
    netauth::BUNDLE,
    engine::ENGINE,
    fragment::FRAGMENT,
    lobby::LOBBY,
    lobby::INFO_RESPONSE,
    voice::VOICE,
    pe::PE,
    conf::CONF,
    files::MODS_ANSWERS,
    files::CRASH_LOG,
    files::LAST_SESSION,
    files::LIBRARY_PATHS,
];

#[cfg(test)]
mod tests {
    macro_rules! gate {
        ($($test:ident $at:literal $name:literal),* $(,)?) => {
            $(#[test]
            fn $test() {
                assert_eq!(super::ALL[$at].name, $name);
                crate::run::with_stack(|| crate::run::gate(&super::ALL[$at]));
            })*

            #[test]
            fn every_target_is_in_the_gate() {
                assert_eq!(super::ALL.len(), [$($name),*].len());
            }
        };
    }

    gate! {
        wire 0 "wire",
        seal 1 "seal",
        bundle 2 "bundle",
        engine 3 "engine",
        fragment 4 "fragment",
        lobby 5 "lobby",
        info_response 6 "info-response",
        voice 7 "voice",
        pe 8 "pe",
        conf 9 "conf",
        mods_answers 10 "mods-answers",
        crash_log 11 "crash-log",
        last_session 12 "last-session",
        library_paths 13 "library-paths",
    }
}
