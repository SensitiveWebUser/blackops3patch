// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::HashSet;

use game_data::addr::{self, Rva};
use game_data::anchors::{TEXT_GLYPH_PARSER, TEXT_WRAP_PARSER};
use game_data::exceptions::{REDIRECTS, RedirectAction};
use game_data::patches::MEMORY_PATCHES;

use super::shapes::{Pin, captured, proved};

const BY_KIND: &[&str] = &[
    "fault: movzx $kind,BYTE PTR [rax+$type]",
    "test $kind,$kind",
    "je _",
    "dec $kind",
    "je _",
    "dec $kind",
    "jne $done",
];
const BY_KIND_COMPARED: &[&str] = &[
    "fault: movzx $kind,BYTE PTR [rax+$type]",
    "cmp $kind,0x1",
    "jbe _",
    "cmp $kind,0x2",
    "jne _",
];
const SERVER_LOOKUP: &[&str] = &[
    "xor ecx,ecx",
    "call $argument",
    "?",
    "?",
    "mov edx,eax",
    "mov _,eax",
    "call $lookup",
];
const CLIENT_LOOKUP: &[&str] = &[
    "mov edx,0x1",
    "mov ecx,edx",
    "mov _,rax",
    "call $argument",
    "?",
    "?",
    "mov edx,eax",
    "mov _,eax",
    "call $lookup",
];
const KEEP_FIELD: &[&str] = &["mov _,rax"];

const CLIENTFIELD_SHARED: &[&str] = &["lookup", "argument", "type", "offset", "shift", "mask"];

fn clientfield_pins() -> Vec<Pin> {
    let fault = |site, names, shape: &[&[&'static str]]| {
        Pin::at(names, &[("fault", site)], &shape.concat()).naming(names)
    };
    let server = &[SERVER_LOOKUP, BY_KIND];
    let server_kept = &[SERVER_LOOKUP, KEEP_FIELD, BY_KIND_COMPARED];
    let client = &[CLIENT_LOOKUP, BY_KIND];
    vec![
        fault(
            addr::CLIENTFIELD_CSC_CRASH_1,
            "Cannot call GetPlayerStateClientField on",
            client,
        ),
        fault(
            addr::CLIENTFIELD_CSC_CRASH_2,
            "Cannot call GetUIModelClientField on",
            client,
        ),
        fault(
            addr::CLIENTFIELD_CSC_CRASH_3,
            "Cannot call GetWorldClientField before first snapshot",
            &[
                &["lea ecx,[rdx+0x1]", "call $argument"],
                &SERVER_LOOKUP[2..],
                BY_KIND,
            ],
        ),
        fault(
            addr::CLIENTFIELD_GSC_CRASH_1,
            "Cannot call GetClientField on",
            &[&["mov edx,eax", "mov ecx,_", "call $lookup"], BY_KIND],
        ),
        fault(
            addr::CLIENTFIELD_GSC_CRASH_2,
            "GScr_CodeGetPlayerStateClientField: must",
            server,
        ),
        fault(
            addr::CLIENTFIELD_GSC_CRASH_3,
            "GScr_CodeGetUIModelClientField: must",
            server,
        ),
        fault(
            addr::CLIENTFIELD_GSC_CRASH_4,
            "Cannot call GetWorldClientField on",
            server,
        ),
        fault(
            addr::CLIENTFIELD_GSC_CRASH_5,
            "GScr_CodeIncrementPlayerStateClientField: must",
            server_kept,
        ),
        fault(
            addr::CLIENTFIELD_GSC_CRASH_6,
            "Cannot call IncrementClientField on a non-'counter' type clientuimodel",
            server_kept,
        ),
        fault(
            addr::CLIENTFIELD_GSC_CRASH_7,
            "Cannot call IncrementWorldClientField on",
            &[SERVER_LOOKUP, BY_KIND_COMPARED],
        ),
        fault(
            addr::CLIENTFIELD_GSC_CRASH_8,
            "Cannot call SetPlayerStateClientField on",
            &[SERVER_LOOKUP, KEEP_FIELD, BY_KIND],
        ),
        Pin::at(
            "set world",
            &[
                ("fault", addr::CLIENTFIELD_GSC_CRASH_9),
                ("done", addr::CLIENTFIELD_GSC_CRASH_9_RESUME),
            ],
            &[
                SERVER_LOOKUP,
                KEEP_FIELD,
                BY_KIND,
                &[
                    "..",
                    "done: mov _,QWORD PTR [rsp+_]",
                    "add rsp,_",
                    "pop _",
                    "ret",
                ],
            ]
            .concat(),
        )
        .naming("Cannot call SetWorldClientField on"),
        Pin::at(
            "float clientfield value",
            &[
                ("value", addr::CLIENTFIELD_CRASH_A_1),
                ("width", addr::CLIENTFIELD_CRASH_A_2),
                ("done", addr::CLIENTFIELD_CRASH_A_RESUME),
            ],
            &[
                "call $lookup",
                "?",
                "value: movzx ecx,BYTE PTR [rax+$shift]",
                "mov $at,DWORD PTR [rax+$offset]",
                "?",
                "mov $bits,DWORD PTR [$at+_]",
                "and $bits,DWORD PTR [rax+$mask]",
                "shr $bits,cl",
                "?",
                "call $lookup",
                "..",
                "width: mov ecx,DWORD PTR [rax+_]",
                "mov eax,0x1",
                "shl eax,cl",
                "dec eax",
                "..",
                "divss xmm0,_",
                "mulss xmm0,_",
                "done: add rsp,_",
                "pop _",
                "ret",
            ],
        ),
        Pin::at(
            "integer clientfield value",
            &[
                ("value", addr::CLIENTFIELD_CRASH_B),
                ("done", addr::CLIENTFIELD_CRASH_B_RESUME),
            ],
            &[
                "call $lookup",
                "value: mov $at,DWORD PTR [rax+$offset]",
                "mov $bits,DWORD PTR [$at+_]",
                "movzx ecx,BYTE PTR [rax+$shift]",
                "and $bits,DWORD PTR [rax+$mask]",
                "shr $bits,cl",
                "mov eax,$bits",
                "done: add rsp,_",
                "pop _",
                "ret",
            ],
        ),
    ]
}

fn exception_pins() -> Vec<Pin> {
    vec![
        Pin::at(
            "killcam animation keys",
            &[
                ("fault", addr::KILLCAM_ANIM_CRASH),
                ("done", addr::KILLCAM_ANIM_CRASH_RESUME),
            ],
            &[
                "jne $next",
                "movd xmm0,_",
                "?",
                "?",
                "cvttss2si $key,xmm0",
                "mov $at,$key",
                "prefetcht0 BYTE PTR [$at+$keys]",
                "fault: movzx $first,BYTE PTR [$at+$keys]",
                "cmp $frame,$first",
                "jae _",
                "..",
                "mov _,QWORD PTR [$values+_*2]",
                "?",
                "?",
                "?",
                "?",
                "mov _,QWORD PTR [$values+_*2+0x8]",
                "..",
                "next: ?",
                "..",
                "jne _",
                "done: mov rcx,QWORD PTR [rbp-_]",
                "xor rcx,rsp",
                "call _",
            ],
        ),
        Pin::at(
            "zombie-barrier weapon",
            &[
                ("fault", addr::ZBARRIER_ATTACH_WEAPON_CRASH),
                ("done", addr::ZBARRIER_ATTACH_WEAPON_CRASH_RESUME),
            ],
            &[
                "mov $list,QWORD PTR [$entity+_]",
                "fault: movzx eax,BYTE PTR [$list+$count]",
                "cmp al,0x20",
                "jae _",
                "..",
                "inc al",
                "mov BYTE PTR [$list+$count],al",
                "..",
                "test $model,$model",
                "je $done",
                "mov _,DWORD PTR [$entity+_]",
                "..",
                "call _",
                "done: mov rcx,QWORD PTR [rsp+_]",
                "xor rcx,rsp",
            ],
        ),
        Pin::at(
            "script animation rate",
            &[
                ("fault", addr::ASM_SET_ANIMATION_RATE_CRASH),
                ("store", addr::ASM_SET_ANIMATION_RATE_CRASH_RESUME),
            ],
            &[
                "mov $table,QWORD PTR [_+_]",
                "mov ecx,DWORD PTR [rax]",
                "fault: call QWORD PTR [$table+_]",
                "mov $actor,rax",
                "test rax,rax",
                "jne $found",
                "..",
                "found: xor edx,edx",
                "xor ecx,ecx",
                "call _",
                "store: movss DWORD PTR [$actor+_],xmm0",
                "add rsp,_",
            ],
        )
        .naming("ASM: ASMSetAnimationRate should only be called on actors."),
        Pin::at(
            "orphaned script thread",
            &[
                ("fault", addr::ORPHANED_THREAD_CRASH),
                ("done", addr::ORPHANED_THREAD_CRASH_RESUME),
            ],
            &[
                "sub rsp,$frame",
                "fault: movzx $values,WORD PTR [r9+_]",
                "mov _,DWORD PTR [r9+_]",
                "..",
                "mov $stack,r9",
                "..",
                "test $values,$values",
                "je _",
                "..",
                "mov _,QWORD PTR [_+_+$fs]",
                "..",
                "mov rcx,$stack",
                "call _",
                "done: lea r11,[rsp+$frame]",
                "..",
                "mov rsp,r11",
            ],
        )
        .given(&[("fs", addr::SCRVM_FS)]),
        Pin::at(
            "character-index value",
            &[
                ("entry", addr::FL_SOME_WEIRD_CHARACTER_INDEX),
                ("fault", addr::CHARACTER_INDEX_CRASH),
                ("absent", addr::CHARACTER_INDEX_CRASH_RESUME),
            ],
            &[
                "entry: ?",
                "?",
                "mov $slot,QWORD PTR [rcx+_*8+_]",
                "fault: mov $pairs,QWORD PTR [$slot+_]",
                "test $pairs,$pairs",
                "je $absent",
                "..",
                "cmp DWORD PTR [$pairs+_],r8d",
                "je $found",
                "..",
                "absent: movss xmm0,DWORD PTR [rip:_]",
                "ret",
                "found: movss xmm0,DWORD PTR [$pairs+_]",
                "ret",
            ],
        ),
        Pin::at(
            "text width",
            &[
                ("fault", addr::LUA_CRASH_1),
                ("done", addr::LUA_CRASH_1_RIP),
            ],
            &[
                "mov $text,rdx",
                "..",
                "cmovle $limit,_",
                "fault: cmp BYTE PTR [$text],_",
                "je $done",
                "..",
                "cmp _,$limit",
                "jge _",
                "..",
                "done: movaps _,XMMWORD PTR [rsp+_]",
            ],
        ),
        Pin::at(
            "binding text length",
            &[("fault", addr::LUA_CRASH_2)],
            &[
                "loop: inc $n",
                "fault: cmp BYTE PTR [rdx+$n],0x0",
                "jne $loop",
                "lea $size,[$n+0x1]",
                "cmp $size,0x1000",
            ],
        ),
        Pin::at(
            "translated text",
            &[("fault", addr::LUA_CRASH_3)],
            &[
                "mov $cursor,$text",
                "..",
                "fault: cmp BYTE PTR [$text],_",
                "je _",
                "..",
                "movzx _,BYTE PTR [$cursor]",
            ],
        )
        .naming("Could not translate part of %s"),
        Pin::at(
            "translated string",
            &[("fault", addr::LUA_CRASH_4)],
            &[
                "fault: cmp BYTE PTR [rcx],0x15",
                "mov $text,rcx",
                "jne _",
                "inc $text",
            ],
        )
        .naming("Could not translate string"),
        Pin::at(
            "unlockable item table",
            &[
                ("fault", addr::REDIRECT_ROW_10_FAULT),
                ("fail", addr::REDIRECT_ROW_10_RESUME),
            ],
            &[
                "call _",
                "xor $zero,$zero",
                "mov QWORD PTR [rbp-_],rax",
                "mov _,$zero",
                "fault: cmp DWORD PTR [rax+_],$zero",
                "jbe _",
                "..",
                "test al,al",
                "je $fail",
                "mov al,0x1",
                "jmp $done",
                "fail: xor al,al",
                "done: mov rcx,QWORD PTR [rbp+_]",
                "xor rcx,rsp",
            ],
        ),
        Pin::at(
            "client record with no snapshot",
            &[("fault", addr::ZNS_CRASH), ("fail", addr::ZNS_CRASH_RESUME)],
            &[
                "test $records,$records",
                "jne _",
                "xor eax,eax",
                "jmp $fault",
                "..",
                "imul rax,rax,_",
                "add rax,$records",
                "fault: cmp QWORD PTR [rax+_],0x0",
                "jne $found",
                "fail: xor eax,eax",
                "pop rbp",
                "ret",
                "found: movzx eax,BYTE PTR [rax+_]",
            ],
        ),
        Pin::at(
            "entity impact type",
            &[
                ("fault", addr::CG_GET_ENTITY_IMPACT_TYPE_CRASH),
                ("done", addr::CG_GET_ENTITY_IMPACT_TYPE_CRASH_RESUME),
            ],
            &[
                "movsx _,WORD PTR [rdx+$type]",
                "..",
                "mov $entity,rdx",
                "..",
                "mov $impacts,rax",
                "xor eax,eax",
                "fault: cmp WORD PTR [$entity+$type],0x1",
                "setne al",
                "mov eax,DWORD PTR [$impacts+rax*4+_]",
                "done: mov _,QWORD PTR [rsp+_]",
            ],
        ),
        Pin::at(
            "bone lookup",
            &[
                ("fault", addr::DOBJ_GET_BONE_INDEX_CRASH),
                ("done", addr::DOBJ_GET_BONE_INDEX_CRASH_RESUME),
            ],
            &[
                "fault: movzx $models,BYTE PTR [rcx+_]",
                "..",
                "cmp _,WORD PTR [rcx+_]",
                "jge _",
                "..",
                "or eax,?",
                "mov WORD PTR [_],ax",
                "xor eax,eax",
                "..",
                "mov _,QWORD PTR [rsp+_]",
                "done: add rsp,_",
                "pop _",
                "pop _",
                "ret",
            ],
        ),
    ]
}

const COPY_BY_LENGTH: &[&str] = &[
    "site: mov_ $len,BYTE PTR [rdx+_]",
    "lea rcx,[rsp+_]",
    "add rdx,_",
    "mov r8,$len",
    "call $copy",
    "cmp $len,0x100",
    "jae _",
];

fn patch_pins() -> Vec<Pin> {
    vec![
        Pin::at(
            "'sl' argument count",
            &[("site", addr::SL_FIX_COM_ERROR_2)],
            &[
                "cmp ecx,0x3",
                "je _",
                "xor edx,edx",
                "mov DWORD PTR [rsp+_],ecx",
                "lea r9,[rip:$format]",
                "lea r8d,[rdx+_]",
                "lea rcx,[rip:_]",
                "site: ?",
                "..",
                "mov rcx,QWORD PTR [rsp+_]",
                "xor rcx,rsp",
            ],
        )
        .strings(&[(
            "format",
            "\x15'sl' client command received with %i parameters",
        )]),
        Pin::at(
            "'sl' entity number",
            &[("site", addr::SL_FIX_COM_ERROR_1)],
            &[
                "xor edx,edx",
                "lea r9,[rip:$format]",
                "lea rcx,[rip:_]",
                "lea r8d,[rdx+_]",
                "mov DWORD PTR [rsp+_],_",
                "site: ?",
                "..",
                "mov rcx,QWORD PTR [rsp+_]",
                "xor rcx,rsp",
            ],
        )
        .strings(&[("format", "\x15'sl' client command received with entnum")]),
        Pin::at(
            "glob length",
            &[("site", addr::READGLOB_MOVZX_PROTECT)],
            &[
                "call _",
                "site: mov_ $len,ax",
                "cmp $len,$room",
                "jbe _",
                "..",
                "mov r8d,$room",
                "..",
                "call $read",
            ],
        )
        .given(&[("read", addr::MSG_READ_DATA)]),
        Pin::at(
            "command token length",
            &[("site", addr::CMD_TOKENIZE_STRING_INTERNAL_PATCH)],
            &[
                "movsxd $n,_",
                "inc _",
                "site: cmp $n,_",
                "jb _",
                "cmp $end,0x30",
                "jae _",
                "..",
                "mov BYTE PTR [rsp+$end+_],0x0",
            ],
        )
        .into_insn(3),
        Pin::at(
            "process priority",
            &[
                ("high", addr::PROCESS_PRIORITY_PATCH_1),
                ("normal", addr::PROCESS_PRIORITY_PATCH_2),
            ],
            &[
                "high: mov $a,_",
                "normal: mov $b,_",
                "cmp _,0x7",
                "cmove $b,$a",
                "call QWORD PTR [rip:_]",
                "mov edx,$b",
                "mov rcx,rax",
                "call QWORD PTR [rip:_]",
            ],
        )
        .into_insn(1),
        Pin::at(
            "glyph name length",
            &[("site", addr::MOVZX_PATCH_1)],
            COPY_BY_LENGTH,
        )
        .within(TEXT_GLYPH_PARSER.1)
        .given(&[("copy", addr::QMEMCPY)])
        .into_insn(2),
        Pin::at(
            "wrapped glyph name length",
            &[("site", addr::MOVZX_PATCH_2)],
            COPY_BY_LENGTH,
        )
        .within(TEXT_WRAP_PARSER.1)
        .given(&[("copy", addr::QMEMCPY)])
        .into_insn(2),
    ]
}

fn hook_pins() -> Vec<Pin> {
    vec![
        Pin::of(
            "Havok debugger server",
            addr::HK_VISUAL_DEBUGGER_SERVE,
            &[
                "mov $port,edx",
                "..",
                "mov r8d,$port",
                "mov rcx,_",
                "call QWORD PTR [_+_]",
            ],
        )
        .naming("Server created and will poll for new client(s) on port "),
        Pin::of(
            "lobby message printer",
            addr::LOBBY_MSG_RW_PRINT_MESSAGE,
            &[
                "test dl,dl",
                "jne $print",
                "..",
                "print: lea rdx,[rsp+$position]",
                "mov rcx,$message",
                "call _",
                "..",
                "call $read",
                "..",
                "call $debug",
                "..",
                "lea rdx,[rsp+$position]",
                "mov rcx,$message",
                "call _",
            ],
        )
        .given(&[
            ("read", addr::MSG_READ_BYTE),
            ("debug", addr::LOBBY_MSG_RW_PRINT_DEBUG_MESSAGE),
        ]),
    ]
}

#[test]
fn every_redirect_site_is_the_instruction_its_row_describes() {
    image_or_skip!(l, img);
    proved(l, &img, &exception_pins());
    let rows = proved(l, &img, &clientfield_pins());
    for name in CLIENTFIELD_SHARED {
        let values: HashSet<_> = rows.iter().filter_map(|c| c.get(name)).collect();
        assert_eq!(values.len(), 1, "the rows disagree on {name}: {values:?}");
    }
}

#[test]
fn every_byte_patch_site_is_the_instruction_it_corrects() {
    image_or_skip!(l, img);
    proved(l, &img, &patch_pins());
}

#[test]
fn hooks_with_a_like_neighbour_are_the_right_one() {
    image_or_skip!(l, img);
    proved(l, &img, &hook_pins());
}

#[test]
fn a_pin_with_a_wrong_value_is_refused() {
    const FORMAT: &str = "\x15'sl' client command received with %i parameters";
    const OTHER: &str = "\x15'sl' client command received with %i parameterz";
    image_or_skip!(l, img);
    let holds = |pin: &Pin| captured(l, &img, pin).is_ok();
    for mut pin in [clientfield_pins(), exception_pins(), patch_pins()]
        .into_iter()
        .flatten()
    {
        assert!(holds(&pin), "a pin does not hold as written");
        for i in 0..pin.sites.len() {
            let (name, site) = pin.sites[i];
            pin.sites[i].1 = Rva(site.0 + 1);
            assert!(!holds(&pin), "0x{:X}: {name} matched one byte on", site.0);
            pin.sites[i].1 = site;
        }
    }

    let count = || {
        Pin::of(
            "'sl' argument count",
            addr::SL_FIX_COM_ERROR_2,
            &["cmp ecx,$count", "..", "lea r9,[rip:$format]"],
        )
    };
    let read = || {
        Pin::of(
            "glob length",
            addr::READGLOB_MOVZX_PROTECT,
            &["cmp $len,$room", "..", "mov r8d,$room", "..", "call $read"],
        )
    };
    for (what, right, wrong) in [
        ("name", count().naming(FORMAT), count().naming(OTHER)),
        (
            "string",
            count().strings(&[("format", FORMAT)]),
            count().strings(&[("format", OTHER)]),
        ),
        (
            "value",
            count()
                .strings(&[("format", FORMAT)])
                .shows(&[("count", 3)]),
            count()
                .strings(&[("format", FORMAT)])
                .shows(&[("count", 4)]),
        ),
        (
            "address",
            read().given(&[("read", addr::MSG_READ_DATA)]),
            read().given(&[("read", Rva(addr::MSG_READ_DATA.0 + 1))]),
        ),
    ] {
        assert!(holds(&right), "the right {what} was refused");
        assert!(!holds(&wrong), "the wrong {what} matched");
    }
}

#[test]
fn every_redirect_and_patch_site_is_pinned() {
    let pinned: HashSet<u32> = [clientfield_pins(), exception_pins(), patch_pins()]
        .iter()
        .flatten()
        .flat_map(|p| p.sites.iter().map(|s| s.1.0))
        .collect();
    let redirects = REDIRECTS.iter().flat_map(|r| {
        let resume = match r.action {
            RedirectAction::Jump { rip, .. } => Some(rip),
            _ => None,
        };
        r.faults.iter().copied().chain(resume)
    });
    let patches = MEMORY_PATCHES.iter().map(|p| p.protect_at);
    for site in redirects.chain(patches) {
        assert!(pinned.contains(&site.0), "0x{:X} has no pin", site.0);
    }
}

#[test]
fn an_entry_without_a_proof_is_named_by_no_instruction() {
    image_or_skip!(img);
    let entry = addr::NAME_0;
    let bytes = game_data::layout::player::NAME_CAPACITY as u32;
    let wanted: HashSet<u32> = (entry.0..entry.0 + bytes).collect();
    let mut named = img.disp32_sites(&wanted);
    named.retain(|_, sites| {
        sites.retain(|&d| img.function_of(d).is_some());
        !sites.is_empty()
    });
    assert!(
        named.is_empty(),
        "NAME_0 can be proved now, so prove it: {named:X?}"
    );
}
