// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::netproto::client_command::{VIDEO_START, VIDEO_START_LOOPED};

use crate::protections::sites::VideoInput;
use crate::protections::{Evidence, Protection, Switch, registry};

pub const CINEMATIC_STREAM_FLAG: u32 = game_data::layout::cinematic::STREAM_FLAG;

pub const HOST_CLIENT_NUM: i32 = 0;

pub fn is_remote_url(name: &[u8]) -> bool {
    name.split(|&b| b == b';').any(starts_with_scheme)
}

fn starts_with_scheme(part: &[u8]) -> bool {
    let Some((&first, rest)) = part.split_first() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    let scheme_len = rest
        .iter()
        .take_while(|&&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        .count();
    rest.get(scheme_len..)
        .is_some_and(|after| after.starts_with(b"://"))
}

pub fn is_video_start(command: &[u8]) -> bool {
    command.eq_ignore_ascii_case(VIDEO_START) || command.eq_ignore_ascii_case(VIDEO_START_LOOPED)
}

input_class! {
    pub enum RemoteVideoUrlClass {
        RemoteVideoStart => "remote-video-start",
        RemoteUrl => "cinematic-url",
    }
}

pub struct RemoteVideoUrl;

impl Protection for RemoteVideoUrl {
    const ID: &'static str = "STEAM-020";
    type Input<'a> = VideoInput<'a>;
    type Class = RemoteVideoUrlClass;

    fn switch() -> &'static Switch {
        &registry::STEAM_020
    }

    // STEAM-020: Videos and cinematics started from a network address.
    fn inspect(i: &VideoInput<'_>) -> Option<Evidence<RemoteVideoUrlClass>> {
        let class = match *i {
            VideoInput::ClientCommand {
                client_num,
                command,
            } if client_num != HOST_CLIENT_NUM && is_video_start(command) => {
                RemoteVideoUrlClass::RemoteVideoStart
            }
            VideoInput::Cinematic { name, flags }
                if flags & CINEMATIC_STREAM_FLAG == 0 && is_remote_url(name) =>
            {
                RemoteVideoUrlClass::RemoteUrl
            }
            _ => return None,
        };
        Some(Evidence { class, value: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::InputClass;
    use proptest::prelude::*;

    fn cinematic(name: &[u8], flags: u32) -> Option<RemoteVideoUrlClass> {
        RemoteVideoUrl::inspect(&VideoInput::Cinematic { name, flags }).map(|e| e.class)
    }

    fn command(client_num: i32, command: &[u8]) -> Option<RemoteVideoUrlClass> {
        RemoteVideoUrl::inspect(&VideoInput::ClientCommand {
            client_num,
            command,
        })
        .map(|e| e.class)
    }

    #[test]
    fn is_remote_url_table() {
        let table: [(&[u8], bool); 10] = [
            (b"http://example.invalid/v.mkv", true),
            (b"HTTPS://example.invalid/v", true),
            (b"cp_mi_cairo_intro", false),
            (b"", false),
            (b"rtmp://example.invalid", true),
            (b"intro;https://example.invalid", true),
            (b"intro;outro", false),
            (b"://no-scheme", false),
            (b"1http://example.invalid", false),
            (b"video/http_like_name", false),
        ];
        for (name, want) in table {
            assert_eq!(
                is_remote_url(name),
                want,
                "{}",
                String::from_utf8_lossy(name)
            );
        }
    }

    #[test]
    fn is_video_start_matches_both_commands_in_any_case() {
        assert!(is_video_start(b"video_start"));
        assert!(is_video_start(b"VIDEO_START_LOOPED"));
        assert!(!is_video_start(b"video_stop"));
        assert!(!is_video_start(b"video_start_"));
        assert!(!is_video_start(b""));
    }

    #[test]
    fn steam_020_refuses_video_start_from_a_remote_client_only() {
        assert_eq!(
            command(1, b"video_start"),
            Some(RemoteVideoUrlClass::RemoteVideoStart)
        );
        assert_eq!(
            command(17, b"video_start_looped"),
            Some(RemoteVideoUrlClass::RemoteVideoStart)
        );
        assert_eq!(command(HOST_CLIENT_NUM, b"video_start"), None);
        assert_eq!(command(1, b"say"), None);
        assert_eq!(command(1, b"video_stop"), None);
    }

    #[test]
    fn steam_020_refuses_a_url_unless_the_caller_streams() {
        for flags in [0, 0x10, 0x12, 0x20, 0x30, 0x32, 0x100, 0x182] {
            assert_eq!(
                cinematic(b"https://example.invalid/v", flags),
                Some(RemoteVideoUrlClass::RemoteUrl),
                "{flags:#x}"
            );
            assert_eq!(cinematic(b"cp_mi_cairo_intro", flags), None, "{flags:#x}");
        }
        assert_eq!(cinematic(b"https://example.invalid/live", 0x200), None);
    }

    #[test]
    fn class_names_are_fixed() {
        assert_eq!(
            RemoteVideoUrlClass::RemoteVideoStart.name(),
            "remote-video-start"
        );
        assert_eq!(RemoteVideoUrlClass::RemoteUrl.name(), "cinematic-url");
    }

    #[test]
    fn steam_020_switch_matches_id() {
        assert_eq!(RemoteVideoUrl::switch().id(), RemoteVideoUrl::ID);
    }

    proptest! {
        #[test]
        fn steam_020_inspect_never_panics(
            bytes in proptest::collection::vec(any::<u8>(), 0..64),
            client_num in any::<i32>(),
            flags in any::<u32>(),
        ) {
            let _ = RemoteVideoUrl::inspect(&VideoInput::Cinematic { name: &bytes, flags });
            let _ = RemoteVideoUrl::inspect(&VideoInput::ClientCommand {
                client_num,
                command: &bytes,
            });
        }
    }
}
