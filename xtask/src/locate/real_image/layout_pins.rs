// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::mem::offset_of;
use std::collections::BTreeSet;

use game_data::addr::{self, Rva};
use game_data::anchors::{
    GSC_EXPORT_FINDER, INFO_RESPONSE_LOBBY_READER, INFO_RESPONSE_READER, JOIN_PARTY_READER,
    LOBBY_STATE_GAME_READER, LUI_NOTIFY_SENDER, MEMBER_RECORD_SETUP, MSG_ENTITY_READER,
    SV_CONNECTIONLESS, TEXT_GLYPH_PARSER, TEXT_WRAP_PARSER,
};
use game_data::caps;
use game_data::layout::{
    self, MsgT, NETSRC_MAX, active_client, cmd_args, gsc, info_response, instant_message as im,
    join_party, lobby_kind, lobby_msg_fields as frames, lui_notify, netadr, presence, rows_end,
};
use game_data::netproto::connectionless;

use super::identities::dvar_hash;
use super::map_pins::lua_enum;
use super::matcher::{
    call_setup, direct_target, leaves_the_run, rip_target, traced_from, traced_furthest, trip_count,
};
use super::net_pins::{Call, package_calls};
use super::shapes::{
    Captures, Line, Pin, all_fits, callees, lines, listing, names, proved, rva_of,
};
use super::{Image, Insn, Loaded, disasm, im_switch, insns, loaded, packager_of, skip};

fn code(l: &Loaded, img: &Image, rva: u32) -> Vec<Line> {
    listing(l, img, rva).expect("a function")
}

fn nth_callee(l: &Loaded, img: &Image, func: Rva, n: usize) -> Rva {
    Rva(callees(&code(l, img, func.0))
        .nth(n)
        .expect("a direct call"))
}

fn c_string(img: &Image, target: &str) -> Option<Vec<u8>> {
    let rva = rva_of(target, 0)?;
    let b = (1..=64).rev().find_map(|n| img.bytes_at(rva, n))?;
    Some(b[..b.iter().position(|&c| c == 0)?].to_vec())
}

/// The packager, struct offset and key of every row one call reads; a call in a counted loop
/// reads a row on each pass.
fn rows_read(img: &Image, list: &[Insn], call: &Call) -> Vec<(u32, i64, Vec<u8>)> {
    let base = img.image_base();
    let passes = (call.at..list.len())
        .find_map(|back| {
            let to = direct_target(&list[back], list[back].mnemonic(), base)?;
            let head = list[..=call.at].iter().position(|i| i.rva == to)?;
            Some(trip_count(list, head, back).expect("a counted loop"))
        })
        .unwrap_or(1);
    let first = traced_from(list, call.at, "r8", "rcx").expect("a field of the struct");
    let last = traced_furthest(list, call.at, "r8", "rcx", base).expect("a fixed stride");
    let step = (last - first) / (passes - 1).max(1);
    let key = call_setup(list, call.at)
        .iter()
        .find_map(rip_target)
        .and_then(|a| c_string(img, &format!("{:#x}", a - base)))
        .expect("a key");
    (0..passes)
        .map(|pass| (call.pkg, first + step * pass, key.clone()))
        .collect()
}

#[test]
fn the_join_party_header_is_read_in_the_games_order() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let list = insns(l, &img, JOIN_PARTY_READER);
    let calls = package_calls(&list, img.image_base());
    let after = join_party::MEMBER.len() + join_party::TRAILER.len();
    let read: Vec<_> = calls[..calls.len() - after]
        .iter()
        .flat_map(|c| rows_read(&img, &list, c))
        .collect();
    let want: Vec<_> = join_party::HEADER
        .iter()
        .map(|f| {
            let (packager, _) = packager_of(f.kind).expect("a keyed kind");
            (packager.0, f.off as i64, f.key.to_bytes().to_vec())
        })
        .collect();
    assert_eq!(read, want);

    let sized: Vec<_> = join_party::HEADER
        .iter()
        .filter_map(|f| Some((f.off, packager_of(f.kind)?.1?)))
        .collect();
    let [(off, max)] = sized[..] else {
        panic!("one sized row, got {sized:?}");
    };
    let password = Pin::of(
        "the password's size, over a counter that ran out",
        JOIN_PARTY_READER.1,
        &[
            "dec $zero",
            "jne _",
            "..",
            "lea r8,[_+$off]",
            "lea r9d,[$zero+$max]",
        ],
    )
    .shows(&[("off", off), ("max", max as usize)]);
    proved(l, &img, &[password]);
}

fn im_case(l: &Loaded, img: &Image, im_type: u8) -> Vec<Line> {
    let mut list = disasm(l, img, im_switch(l, img).case(img, im_type), 0x80);
    let end = list.iter().position(|i| leaves_the_run(i.mnemonic()));
    list.truncate(end.expect("the case ends"));
    lines(&list, img)
}

#[test]
fn each_instant_message_type_reaches_its_own_handler() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    for (im_type, text) in [
        (im::JOIN_REQUEST, "PLATFORM_INVITE_NOT_JOINABLE\0"),
        (im::DW_CONNECTED, "We're connected!\0"),
    ] {
        let handled = callees(&im_case(l, &img, im_type))
            .any(|f| listing(l, &img, f).is_ok_and(|list| names(&img, &list, text)));
        assert!(handled, "type {im_type} does not name {text:?}");
    }

    let case = im_case(l, &img, im::CBUF);
    let run = ["mov $text,rax", "..", "mov r8,$text", "..", "call $run"];
    let run = all_fits(&run, &case, &Captures::new());
    let run = rva_of(&run.first().expect("a command to run")["run"], 0).expect("a direct call");
    let runner = Pin::of(
        "the command runner",
        nth_callee(l, &img, Rva(run), 0),
        &["call $tls", "..", "cmp DWORD PTR [_+_*4+$argc],0x0"],
    )
    .given(&[("tls", addr::SYS_GET_TLS)])
    .shows(&[("argc", cmd_args::ARGC)]);
    proved(l, &img, &[runner]);
}

#[test]
fn the_message_cursor_fields_match_the_game() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let bit_reader = nth_callee(l, &img, MSG_ENTITY_READER.1, 0);
    let init = nth_callee(l, &img, addr::NET_SEND_PACKET, 1);
    proved(
        l,
        &img,
        &[
            Pin::of(
                "a packet's net source",
                addr::NET_GET_PACKET,
                &[
                    "mov $msg,rdx",
                    "..",
                    "call $read",
                    "movzx $byte,al",
                    "mov $source,$byte",
                    "..",
                    "sar $source,0x4",
                    "and $source,0xf",
                    "mov DWORD PTR [$msg+$id],$source",
                    "..",
                    "cmp DWORD PTR [$msg+$id],$max",
                    "ja _",
                ],
            )
            .given(&[("read", addr::MSG_READ_BYTE)])
            .shows(&[
                ("id", offset_of!(MsgT, target_local_net_id)),
                ("max", NETSRC_MAX as usize),
            ]),
            Pin::of(
                "the bit cursor",
                bit_reader,
                &[
                    "mov $bit,DWORD PTR [rcx+$at]",
                    "mov $msg,rcx",
                    "and $bit,0x7",
                    "..",
                    "mov $count,DWORD PTR [rcx+$readcount]",
                    "..",
                    "lea $bits,[8*$count]",
                    "mov DWORD PTR [$msg+$at],$bits",
                ],
            )
            .shows(&[
                ("at", offset_of!(MsgT, bit)),
                ("readcount", offset_of!(MsgT, readcount)),
            ]),
            Pin::of(
                "the last entity",
                MSG_ENTITY_READER.1,
                &[
                    "mov $msg,rcx",
                    "call _",
                    "test eax,eax",
                    "je _",
                    "inc DWORD PTR [$msg+$at]",
                    "jmp _",
                    "..",
                    "call _",
                    "mov DWORD PTR [$msg+$at],eax",
                ],
            )
            .shows(&[("at", offset_of!(MsgT, last_entity_ref))]),
            Pin::of(
                "the last eight bytes the init clears",
                init,
                &[
                    "xor $zero,$zero",
                    "mov QWORD PTR [$msg],$zero",
                    "mov QWORD PTR [$msg+_],$zero",
                    "mov QWORD PTR [$msg+_],$zero",
                    "mov QWORD PTR [$msg+_],$zero",
                    "mov QWORD PTR [$msg+$flush],$zero",
                ],
            )
            .shows(&[("flush", offset_of!(MsgT, flush))]),
        ],
    );
}

/// The finder takes any namespace when asked for the empty one; the entry's first word is the one
/// it hands back beside the bytecode address.
#[test]
fn the_script_tables_match_the_games_linker() {
    use gsc::ScriptExport as Export;
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let name = offset_of!(Export, function_name);
    assert_eq!(offset_of!(Export, checksum), 0);
    proved(
        l,
        &img,
        &[
            Pin::of(
                "the export finder",
                GSC_EXPORT_FINDER.1,
                &[
                    "lea $entry,[$table+$name]",
                    "..",
                    "cmp DWORD PTR [$entry],_",
                    "jne _",
                    "cmp $space,$any",
                    "je $found",
                    "cmp DWORD PTR [$entry+$namespace],$space",
                    "je $found",
                    "..",
                    "add $entry,$size",
                    "..",
                    "found: ?",
                    "lea $index,?",
                    "or BYTE PTR [$table+$index*4+$flags],0x1",
                    "lea $export,[$table+$index*4]",
                    "test $out,$out",
                    "je _",
                    "mov $checksum,DWORD PTR [$export]",
                    "mov DWORD PTR [$out],$checksum",
                    "mov $code,DWORD PTR [$export+$bytecode]",
                    "..",
                    "add $code,_",
                ],
            )
            .shows(&[
                ("name", name),
                ("any", dvar_hash("") as usize),
                ("namespace", offset_of!(Export, function_namespace) - name),
                ("size", gsc::EXPORT_ENTRY_SIZE),
                ("flags", offset_of!(Export, parameter_flags) + 1),
                ("bytecode", offset_of!(Export, bytecode_offset)),
            ]),
            Pin::of(
                "the fixup table",
                nth_callee(l, &img, addr::SCR_GSC_OBJ_LINK, 4),
                &[
                    "mov $file,rdx",
                    "..",
                    "mov $fixup,DWORD PTR [rdx+$at]",
                    "add $fixup,$file",
                    "..",
                    "mov $value,QWORD PTR [$fixup]",
                    "add $value,$file",
                    "mov $where,QWORD PTR [$fixup+0x8]",
                    "mov QWORD PTR [$file+$where],$value",
                    "..",
                    "lea $fixup,[$fixup+0x10]",
                ],
            )
            .shows(&[("at", gsc::FIXUP_TABLE_OFFSET)]),
        ],
    );
}

fn compared(img: &Image, list: &[Line]) -> BTreeSet<Vec<u8>> {
    const COMPARE: &[&str] = &["lea rdx,[rip:$name]", "mov rcx,_", "call _", "test eax,eax"];
    const COMPARE_LATER: &[&str] = &[
        "lea rdx,[rip:$name]",
        "mov rcx,_",
        "?",
        "call _",
        "test eax,eax",
    ];
    [COMPARE, COMPARE_LATER]
        .iter()
        .flat_map(|shape| all_fits(shape, list, &Captures::new()))
        .filter_map(|c| c_string(img, &c["name"]))
        .collect()
}

fn command_table(img: &Image, list: &[Line]) -> Vec<Vec<u8>> {
    let shape = [
        "lea $row,[rip:$table]",
        "mov rdx,$row",
        "mov rdx,QWORD PTR [rdx]",
        "mov rcx,_",
        "call _",
        "test eax,eax",
    ];
    let entry = |table: u32, k: u32| {
        let name = img.bytes_at(table + k * 16, 8)?.try_into().ok()?;
        let name = u64::from_le_bytes(name).checked_sub(img.image_base())?;
        c_string(img, &format!("{name:#x}")).filter(|s| !s.is_empty())
    };
    all_fits(&shape, list, &Captures::new())
        .iter()
        .filter_map(|c| rva_of(&c["table"], 0))
        .flat_map(|table| (0..64).map_while(move |k| entry(table, k)))
        .collect()
}

#[test]
fn the_client_handles_the_allowed_connectionless_commands() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let client = code(l, &img, addr::CL_CONNECTIONLESS_CMD.0);
    let mut handled = compared(&img, &client);
    let asks = ["call $f", "test al,al", "jne _"];
    for ask in all_fits(&asks, &client, &Captures::new()) {
        let f = rva_of(&ask["f"], 0).expect("a direct call");
        if let Ok(f) = listing(l, &img, f) {
            handled.extend(compared(&img, &f));
            handled.extend(command_table(&img, &f));
        }
    }
    let unhandled: Vec<&[u8]> = connectionless::SERVER_TO_CLIENT
        .into_iter()
        .chain(connectionless::CLIENT_ACCEPTS)
        .chain([connectionless::REQUEST_STATS.to_bytes()])
        .filter(|c| !handled.contains(*c))
        .collect();
    assert_eq!(unhandled, [&b"infoResponse"[..], b"cfl"]);
    let server = compared(&img, &code(l, &img, SV_CONNECTIONLESS.1.0));
    assert!(server.contains(&b"cfl"[..]), "the server's cfl");
}

#[test]
fn the_lui_notify_command_has_the_senders_fixed_fields() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let sender = Pin::of(
        "the LUI-notify command",
        LUI_NOTIFY_SENDER.1,
        &[
            "lea rcx,[rsp+$buffer]",
            "..",
            "mov r8d,$size",
            "..",
            "mov $count,eax",
            "lea $argc,[rax+0x2]",
            "cmp _,$argc",
            "je $format",
            "..",
            "format: lea r8,[rip:$text]",
            "lea rcx,[rsp+$buffer]",
            "mov r9d,_",
            "mov edx,$size",
            "mov DWORD PTR [rsp+$field],$count",
            "..",
            "lea rcx,[rsp+$buffer]",
            "mov edx,$size",
            "call $append",
            "..",
            "lea rcx,[rsp+$buffer]",
            "mov edx,$size",
            "call $append",
        ],
    )
    .shows(&[
        ("size", caps::LUI_NOTIFY_SENDER_BUF),
        ("field", 0x18 + 8 * lui_notify::COUNT_TOKEN),
    ]);
    let text = c_string(&img, &proved(l, &img, &[sender])[0]["text"]).expect("the format");
    let fields = text.iter().filter(|b| **b == b'%').count();
    assert_eq!(Ok(fields), usize::try_from(lui_notify::FIXED_TOKENS));
}

#[test]
fn lobby_kinds_match_the_games_lua_enums() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    for (key, want) in [
        ("LOBBY_MODULE_CLIENT", lobby_kind::MODULE_CLIENT),
        ("LOBBY_TYPE_PRIVATE", lobby_kind::TYPE_PRIVATE),
        ("LOBBY_TYPE_GAME", lobby_kind::TYPE_GAME),
    ] {
        let got = lua_enum(l, &img, key.as_bytes());
        assert_eq!(got, Some(i64::from(want)), "{key}");
    }
    let unchanged = Pin::of(
        "the module reaches the session getter",
        addr::LOBBY_SESSION_GET_CONTROLLING_LOBBY_SESSION,
        &["sub rsp,_", "call $get"],
    )
    .given(&[("get", addr::LOBBY_SESSION_GET_SESSION)]);
    proved(l, &img, &[unchanged]);
}

/// The frame sizes bound our own buffers, so no game code shows them; a frame only has to be its
/// rows rounded up to a register.
#[test]
fn our_own_buffers_are_no_larger_than_their_rows() {
    use frames::{agreement_response, content_relay, migrate_start, migrate_test, reliable_data};
    for (size, rows) in [
        (reliable_data::SIZE, reliable_data::FIELDS),
        (content_relay::SIZE, content_relay::FIELDS),
        (agreement_response::SIZE, agreement_response::FIELDS),
        (migrate_test::SIZE, migrate_test::FIELDS),
        (migrate_start::SIZE, migrate_start::FIELDS),
    ] {
        assert_eq!(
            size,
            rows_end(rows).next_multiple_of(8),
            "{:?}",
            rows[0].key
        );
    }
}

#[test]
fn the_name_buffer_is_a_member_records_name() {
    use active_client as ac;
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let name = ac::XUID + 8;
    let record = Pin::of(
        "a member record's XUID and name",
        MEMBER_RECORD_SETUP.1,
        &[
            "mov $record,r8",
            "..",
            "mov QWORD PTR [$record+$xuid],r9",
            "lea rcx,[$record+$name]",
            "mov edx,$room",
            "call _",
        ],
    )
    .shows(&[("xuid", ac::XUID), ("name", name)]);
    let room = rva_of(&proved(l, &img, &[record])[0]["room"], 0).expect("a size");
    assert!(room as usize >= layout::player::NAME_CAPACITY);
    let second = u32::try_from(ac::PER_CONTROLLER * ac::STRIDE + name).expect("in the pool");
    assert_eq!(addr::NAME_BUFFER.0, addr::ACTIVE_CLIENT_POOL.0 + second);
}

#[test]
fn element_loops_run_to_their_counts() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let pins = [
        (LOBBY_STATE_GAME_READER, layout::LOBBY_CLIENT_SLOTS),
        (INFO_RESPONSE_READER, info_response::LOBBIES),
        (INFO_RESPONSE_LOBBY_READER, info_response::LOBBY_READS),
    ]
    .map(|((what, reader), count)| {
        Pin::of(
            what,
            reader,
            &[
                "head: cmp $i,$count",
                "jge _",
                "..",
                "inc $i",
                "mov rcx,_",
                "cmp $i,$count",
                "setl dl",
                "call $element",
                "test al,al",
                "jne $head",
            ],
        )
        .given(&[("element", addr::LOBBY_MSG_RW_PACKAGE_ELEMENT)])
        .shows(&[("count", count)])
    });
    proved(l, &img, &pins);
}

#[test]
fn bounds_sit_in_the_checks_that_use_them() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    proved(
        l,
        &img,
        &[
            Pin::of(
                "the event-string index",
                addr::CG_PARSE_LUI_NOTIFY,
                &[
                    "cmp $index,$last",
                    "ja _",
                    "..",
                    "mov edx,$index",
                    "call $get",
                ],
            )
            .given(&[("get", addr::BG_CACHE_GET_EVENT_STRING_NAME_FOR_INDEX)])
            .shows(&[("last", caps::EVENT_STRING_COUNT as usize - 1)]),
            Pin::of(
                "the menu-response argument buffers",
                addr::CMD_MENU_RESPONSE_F,
                &["lea rdx,?", "mov r8d,$size", "mov ecx,_", "call $argv"],
            )
            .given(&[("argv", addr::SV_CMD_ARGV_BUFFER)])
            .shows(&[("size", caps::MENU_BUF)]),
            Pin::of(
                "the paragon icon scan",
                addr::PARAGON_ICON_LOOKUP,
                &[
                    "scan: cmp _,DWORD PTR [$icon]",
                    "je _",
                    "inc $i",
                    "inc _",
                    "add $icon,$record",
                    "cmp $i,$count",
                    "jl $scan",
                ],
            )
            .shows(&[
                ("record", caps::PARAGON_ICON_RECORD),
                ("count", caps::PARAGON_ICON_COUNT as usize),
            ]),
            Pin::of(
                "the address type sent through Demonware",
                addr::NET_SEND_PACKET,
                &[
                    "mov $type,DWORD PTR [$to+$at]",
                    "cmp $type,$ip",
                    "je _",
                    "cmp $type,$demonware",
                    "jne _",
                    "movups _,XMMWORD PTR [$to]",
                ],
            )
            .shows(&[
                ("at", netadr::TYPE),
                ("ip", netadr::TYPE_IP as usize),
                ("demonware", netadr::TYPE_DEMONWARE as usize),
            ]),
            Pin::of(
                "the party count's pointer",
                addr::LIVE_PRESENCE_SERIALIZE,
                &[
                    "mov $p,QWORD PTR [_+$at]",
                    "mov $count,DWORD PTR [$p]",
                    "sar $count,$shift",
                    "and $count,$field",
                ],
            )
            .shows(&[
                ("at", presence::COUNT_PTR),
                ("shift", presence::COUNT_SHIFT as usize),
                ("field", presence::COUNT_FIELD as usize),
            ]),
            Pin::of(
                "the expanded message",
                addr::CG_LOCALIZE_MESSAGE_FORMATTER,
                &["lea $n,[_-0x3]", "cmp $n,$max", "jg _"],
            )
            .shows(&[("max", caps::LOCALIZE_EXPANDED_MAX)]),
            Pin::of(
                "the localised string's length",
                addr::SEH_REPLACE_DIRECTIVE_IN_STRING_WITH_BINDING,
                &["lea $n,[_+0x1]", "cmp $n,$max", "jle _"],
            )
            .shows(&[("max", caps::UI_STRING_INPUT_BUF)]),
        ],
    );
    let names = [TEXT_GLYPH_PARSER, TEXT_WRAP_PARSER].map(|(what, parser)| {
        Pin::of(
            what,
            parser,
            &[
                "cmp $i,$max",
                "jge _",
                "?",
                "inc $i",
                "?",
                "mov BYTE PTR [$i+_-0x1],al",
            ],
        )
        .shows(&[("max", caps::TEXT_BUTTON_NAME_BUF)])
    });
    proved(l, &img, &names);
}
