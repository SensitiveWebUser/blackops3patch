// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::fmt;
use std::io;

use crate::guard::is_file_in_use;
use crate::payload::PayloadError;

macro_rules! error_codes {
    ($($variant:ident $(($payload:ty = $sample:expr))? => $code:literal,)*) => {
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub enum ErrorCode {
            $($variant $(($payload))?,)*
        }

        impl ErrorCode {
            pub fn code(&self) -> &'static str {
                match self {
                    $(ErrorCode::$variant { .. } => $code,)*
                }
            }
        }

        #[cfg(any(test, feature = "specta"))]
        fn every_code() -> Vec<ErrorCode> {
            vec![$(ErrorCode::$variant $(($sample))?),*]
        }
    };
}

error_codes! {
    GameIsRunning => "GAME_IS_RUNNING",
    NeedsElevation => "NEEDS_ELEVATION",
    AccessDenied => "ACCESS_DENIED",
    EmbeddedPayloadMissing => "EMBEDDED_PAYLOAD_MISSING",
    EmbeddedPayloadInvalid(String = String::new()) => "EMBEDDED_PAYLOAD_INVALID",
    PayloadUnreadable => "PAYLOAD_UNREADABLE",
    NotFound => "NOT_FOUND",
    AlreadyExists => "ALREADY_EXISTS",
    DiskFull => "DISK_FULL",
    ReadOnlyFilesystem => "READ_ONLY_FILESYSTEM",
    InvalidHash => "INVALID_HASH",
    LaunchFailed => "LAUNCH_FAILED",
    GameVersionUnsupported => "GAME_VERSION_UNSUPPORTED",
    GameVersionUnreadable => "GAME_VERSION_UNREADABLE",
    PrefsDirUnavailable => "PREFS_DIR_UNAVAILABLE",
    NotAGameDir => "NOT_A_GAME_DIR",
    LinkedGameDir => "LINKED_GAME_DIR",
    LinkedFile => "LINKED_FILE",
    ReleaseNotConfigured => "RELEASE_NOT_CONFIGURED",
    BadTag => "BAD_TAG",
    OpenFailed => "OPEN_FAILED",
    NotALog => "NOT_A_LOG",
    LogMissing => "LOG_MISSING",
    RunsElevated => "RUNS_ELEVATED",
    IoOther(Option<i32> = None) => "IO_OTHER",
}

impl std::error::Error for ErrorCode {}

impl ErrorCode {
    pub fn from_io(e: &io::Error) -> Self {
        let inner = e.get_ref().and_then(|i| i.downcast_ref::<Self>());
        if let Some(code) = inner {
            return code.clone();
        }
        if is_file_in_use(e) {
            return ErrorCode::GameIsRunning;
        }
        match e.kind() {
            io::ErrorKind::PermissionDenied => ErrorCode::AccessDenied,
            io::ErrorKind::NotFound => ErrorCode::NotFound,
            io::ErrorKind::AlreadyExists => ErrorCode::AlreadyExists,
            io::ErrorKind::StorageFull => ErrorCode::DiskFull,
            io::ErrorKind::ReadOnlyFilesystem => ErrorCode::ReadOnlyFilesystem,
            _ => ErrorCode::IoOther(e.raw_os_error()),
        }
    }

    pub fn from_install_io(e: &io::Error) -> Self {
        match Self::from_io(e) {
            ErrorCode::AccessDenied if cfg!(windows) => ErrorCode::NeedsElevation,
            code => code,
        }
    }

    pub fn from_prefs_io(e: &io::Error) -> Self {
        match Self::from_io(e) {
            ErrorCode::GameIsRunning => ErrorCode::IoOther(e.raw_os_error()),
            code => code,
        }
    }

    pub(crate) fn io(self, kind: io::ErrorKind) -> io::Error {
        io::Error::new(kind, self)
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErrorCode::EmbeddedPayloadInvalid(name) => write!(f, "{}:{name}", self.code()),
            ErrorCode::IoOther(Some(n)) => write!(f, "{}:{n}", self.code()),
            _ => f.write_str(self.code()),
        }
    }
}

impl serde::Serialize for ErrorCode {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

#[cfg(feature = "specta")]
impl specta::Type for ErrorCode {
    fn definition(types: &mut specta::Types) -> specta::datatype::DataType {
        use specta::datatype::{DataType, NamedDataType};
        const NAME: &str = "ErrorCode";
        if let Some(named) = types.into_unsorted_iter().find(|n| n.name == NAME) {
            return DataType::Reference(named.reference(Vec::new()));
        }
        let union = every_code()
            .iter()
            .map(|c| match c {
                ErrorCode::EmbeddedPayloadInvalid(_) => format!("`{}:${{string}}`", c.code()),
                ErrorCode::IoOther(_) => format!("\"{0}\" | `{0}:${{number}}`", c.code()),
                _ => format!("\"{}\"", c.code()),
            })
            .collect::<Vec<_>>()
            .join(" | ");
        let named = NamedDataType::new(NAME, types, |_, ndt| {
            ndt.ty = Some(DataType::Reference(specta_typescript::define(union)));
        });
        DataType::Reference(named.reference(Vec::new()))
    }
}

impl From<PayloadError> for ErrorCode {
    fn from(e: PayloadError) -> Self {
        match e {
            PayloadError::MissingExport(name) => ErrorCode::EmbeddedPayloadInvalid(name.into()),
            PayloadError::Unreadable => ErrorCode::PayloadUnreadable,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::stub_game_dir;

    #[test]
    fn codes_are_stable_strings() {
        assert_eq!(ErrorCode::GameIsRunning.to_string(), "GAME_IS_RUNNING");
        assert_eq!(ErrorCode::NeedsElevation.to_string(), "NEEDS_ELEVATION");
        assert_eq!(
            ErrorCode::EmbeddedPayloadMissing.to_string(),
            "EMBEDDED_PAYLOAD_MISSING"
        );
        assert_eq!(
            ErrorCode::EmbeddedPayloadInvalid("blackops3patch_activate".into()).to_string(),
            "EMBEDDED_PAYLOAD_INVALID:blackops3patch_activate"
        );
        assert_eq!(ErrorCode::IoOther(Some(5)).to_string(), "IO_OTHER:5");
        assert_eq!(ErrorCode::IoOther(None).to_string(), "IO_OTHER");
        assert_eq!(ErrorCode::RunsElevated.to_string(), "RUNS_ELEVATED");
        assert_eq!(ErrorCode::NotAGameDir.to_string(), "NOT_A_GAME_DIR");
        assert_eq!(
            ErrorCode::PayloadUnreadable.to_string(),
            "PAYLOAD_UNREADABLE"
        );
    }

    #[test]
    fn not_a_game_dir_is_its_own_code() {
        let e = ErrorCode::NotAGameDir.io(io::ErrorKind::NotFound);
        assert_eq!(ErrorCode::from_io(&e), ErrorCode::NotAGameDir);
        assert_eq!(ErrorCode::from_install_io(&e), ErrorCode::NotAGameDir);
        assert_eq!(
            ErrorCode::from_io(&io::Error::from(io::ErrorKind::NotFound)),
            ErrorCode::NotFound
        );
    }

    #[test]
    fn io_kinds_map() {
        use std::io::{Error, ErrorKind as K};
        assert_eq!(
            ErrorCode::from_io(&Error::from(K::PermissionDenied)),
            ErrorCode::AccessDenied
        );
        assert_eq!(
            ErrorCode::from_io(&Error::from(K::NotFound)),
            ErrorCode::NotFound
        );
        assert_eq!(
            ErrorCode::from_io(&Error::from(K::AlreadyExists)),
            ErrorCode::AlreadyExists
        );
        assert_eq!(
            ErrorCode::from_io(&Error::from(K::StorageFull)),
            ErrorCode::DiskFull
        );
        assert_eq!(
            ErrorCode::from_io(&Error::from(K::ReadOnlyFilesystem)),
            ErrorCode::ReadOnlyFilesystem
        );
        assert!(matches!(
            ErrorCode::from_io(&Error::from(K::InvalidInput)),
            ErrorCode::IoOther(_)
        ));
        #[cfg(not(windows))]
        assert_eq!(
            ErrorCode::from_io(&Error::from_raw_os_error(32)),
            ErrorCode::IoOther(Some(32))
        );
    }

    #[test]
    fn errors_map_to_the_codes_the_ui_compares_exactly() {
        use contracts::exports::ACTIVATE;
        assert_eq!(
            ErrorCode::from(PayloadError::MissingExport(ACTIVATE)),
            ErrorCode::EmbeddedPayloadInvalid(ACTIVATE.into())
        );
        assert_eq!(
            ErrorCode::from(PayloadError::Unreadable),
            ErrorCode::PayloadUnreadable
        );

        assert_eq!(
            ErrorCode::from_install_io(&io::Error::from(io::ErrorKind::PermissionDenied)),
            if cfg!(windows) {
                ErrorCode::NeedsElevation
            } else {
                ErrorCode::AccessDenied
            }
        );
        let other = io::Error::other("boom");
        assert_eq!(ErrorCode::from_install_io(&other), ErrorCode::IoOther(None));
        let in_use = io::Error::from_raw_os_error(32);
        assert_eq!(
            ErrorCode::from_install_io(&in_use) == ErrorCode::GameIsRunning,
            cfg!(windows)
        );
        assert_eq!(
            is_file_in_use(&io::Error::from_raw_os_error(33)),
            cfg!(windows)
        );
    }

    #[test]
    fn prefs_failures_never_say_the_game_is_running() {
        use std::io::{Error, ErrorKind as K};
        assert_eq!(
            ErrorCode::from_prefs_io(&Error::from_raw_os_error(32)),
            ErrorCode::IoOther(Some(32))
        );
        assert_eq!(
            ErrorCode::from_prefs_io(&Error::from_raw_os_error(33)),
            ErrorCode::IoOther(Some(33))
        );
        assert_eq!(
            ErrorCode::from_prefs_io(&Error::from(K::PermissionDenied)),
            ErrorCode::AccessDenied
        );
    }

    #[test]
    fn only_the_mod_clear_says_invalid_hash() {
        let d = stub_game_dir("bad-hash");
        let e = crate::mods::clear_mod_answer(&d, "abc").unwrap_err();
        assert_eq!(ErrorCode::from_io(&e), ErrorCode::InvalidHash);
        assert_eq!(ErrorCode::from_install_io(&e), ErrorCode::InvalidHash);
        assert_eq!(
            ErrorCode::from_io(&io::Error::new(io::ErrorKind::InvalidInput, "abc")),
            ErrorCode::IoOther(None)
        );
    }

    #[test]
    fn every_wire_form_starts_with_its_code() {
        for c in every_code() {
            assert!(c.to_string().starts_with(c.code()), "{c}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn unwritable_folder_save_is_access_denied() {
        use crate::config::PatchConfig;
        use crate::test_support::set_mode;
        let d = stub_game_dir("ro");
        set_mode(&d, 0o555);
        if std::fs::write(d.join("probe"), b"").is_ok() {
            eprintln!("skipped: this user can write a 0o555 folder (running as root?)");
            return;
        }
        let e = PatchConfig::default().save(&d).unwrap_err();
        assert_eq!(ErrorCode::from_io(&e), ErrorCode::AccessDenied);
    }
}
