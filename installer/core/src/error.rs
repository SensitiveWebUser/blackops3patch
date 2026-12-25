// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::fmt;
use std::io;

use crate::guard::{LinkedGameDir, NotAGameDir, is_file_in_use};
use crate::mods::InvalidHash;
use crate::payload::PayloadError;
use crate::safe_write::LinkedFile;

pub(crate) fn marked<T: std::error::Error + 'static>(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|inner| inner.is::<T>())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorCode {
    GameIsRunning,
    NeedsElevation,
    AccessDenied,
    EmbeddedPayloadMissing,
    EmbeddedPayloadInvalid(String),
    PayloadUnreadable,
    NotFound,
    AlreadyExists,
    DiskFull,
    ReadOnlyFilesystem,
    InvalidHash,
    LaunchFailed,
    GameVersionUnsupported,
    GameVersionUnreadable,
    PrefsDirUnavailable,
    NotAGameDir,
    LinkedGameDir,
    LinkedFile,
    ReleaseNotConfigured,
    BadTag,
    OpenFailed,
    NotALog,
    LogMissing,
    RunsElevated,
    IoOther(Option<i32>),
}

impl ErrorCode {
    pub fn from_io(e: &io::Error) -> Self {
        if marked::<NotAGameDir>(e) {
            return ErrorCode::NotAGameDir;
        }
        if marked::<LinkedGameDir>(e) {
            return ErrorCode::LinkedGameDir;
        }
        if marked::<LinkedFile>(e) {
            return ErrorCode::LinkedFile;
        }
        if marked::<InvalidHash>(e) {
            return ErrorCode::InvalidHash;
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

    pub fn code(&self) -> &'static str {
        match self {
            ErrorCode::GameIsRunning => "GAME_IS_RUNNING",
            ErrorCode::NeedsElevation => "NEEDS_ELEVATION",
            ErrorCode::AccessDenied => "ACCESS_DENIED",
            ErrorCode::EmbeddedPayloadMissing => "EMBEDDED_PAYLOAD_MISSING",
            ErrorCode::EmbeddedPayloadInvalid(_) => "EMBEDDED_PAYLOAD_INVALID",
            ErrorCode::PayloadUnreadable => "PAYLOAD_UNREADABLE",
            ErrorCode::NotFound => "NOT_FOUND",
            ErrorCode::AlreadyExists => "ALREADY_EXISTS",
            ErrorCode::DiskFull => "DISK_FULL",
            ErrorCode::ReadOnlyFilesystem => "READ_ONLY_FILESYSTEM",
            ErrorCode::InvalidHash => "INVALID_HASH",
            ErrorCode::LaunchFailed => "LAUNCH_FAILED",
            ErrorCode::GameVersionUnsupported => "GAME_VERSION_UNSUPPORTED",
            ErrorCode::GameVersionUnreadable => "GAME_VERSION_UNREADABLE",
            ErrorCode::PrefsDirUnavailable => "PREFS_DIR_UNAVAILABLE",
            ErrorCode::NotAGameDir => "NOT_A_GAME_DIR",
            ErrorCode::LinkedGameDir => "LINKED_GAME_DIR",
            ErrorCode::LinkedFile => "LINKED_FILE",
            ErrorCode::ReleaseNotConfigured => "RELEASE_NOT_CONFIGURED",
            ErrorCode::BadTag => "BAD_TAG",
            ErrorCode::OpenFailed => "OPEN_FAILED",
            ErrorCode::NotALog => "NOT_A_LOG",
            ErrorCode::LogMissing => "LOG_MISSING",
            ErrorCode::RunsElevated => "RUNS_ELEVATED",
            ErrorCode::IoOther(_) => "IO_OTHER",
        }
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

#[cfg(any(test, feature = "specta"))]
fn every_code() -> Vec<ErrorCode> {
    macro_rules! every {
        ($($value:expr => $pattern:pat),+ $(,)?) => {{
            #[allow(dead_code)]
            fn exhaustive(c: &ErrorCode) {
                match c {
                    $($pattern => {})+
                }
            }
            vec![$($value),+]
        }};
    }
    every![
        ErrorCode::GameIsRunning => ErrorCode::GameIsRunning,
        ErrorCode::NeedsElevation => ErrorCode::NeedsElevation,
        ErrorCode::AccessDenied => ErrorCode::AccessDenied,
        ErrorCode::EmbeddedPayloadMissing => ErrorCode::EmbeddedPayloadMissing,
        ErrorCode::EmbeddedPayloadInvalid(String::new()) => ErrorCode::EmbeddedPayloadInvalid(_),
        ErrorCode::PayloadUnreadable => ErrorCode::PayloadUnreadable,
        ErrorCode::NotFound => ErrorCode::NotFound,
        ErrorCode::AlreadyExists => ErrorCode::AlreadyExists,
        ErrorCode::DiskFull => ErrorCode::DiskFull,
        ErrorCode::ReadOnlyFilesystem => ErrorCode::ReadOnlyFilesystem,
        ErrorCode::InvalidHash => ErrorCode::InvalidHash,
        ErrorCode::LaunchFailed => ErrorCode::LaunchFailed,
        ErrorCode::GameVersionUnsupported => ErrorCode::GameVersionUnsupported,
        ErrorCode::GameVersionUnreadable => ErrorCode::GameVersionUnreadable,
        ErrorCode::PrefsDirUnavailable => ErrorCode::PrefsDirUnavailable,
        ErrorCode::NotAGameDir => ErrorCode::NotAGameDir,
        ErrorCode::LinkedGameDir => ErrorCode::LinkedGameDir,
        ErrorCode::LinkedFile => ErrorCode::LinkedFile,
        ErrorCode::ReleaseNotConfigured => ErrorCode::ReleaseNotConfigured,
        ErrorCode::BadTag => ErrorCode::BadTag,
        ErrorCode::OpenFailed => ErrorCode::OpenFailed,
        ErrorCode::NotALog => ErrorCode::NotALog,
        ErrorCode::LogMissing => ErrorCode::LogMissing,
        ErrorCode::RunsElevated => ErrorCode::RunsElevated,
        ErrorCode::IoOther(None) => ErrorCode::IoOther(_),
    ]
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
            PayloadError::Unreadable(_) => ErrorCode::PayloadUnreadable,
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
        let e = io::Error::new(io::ErrorKind::NotFound, NotAGameDir);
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
