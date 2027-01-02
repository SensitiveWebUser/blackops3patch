// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::mem::offset_of;

use game_data::addr;
use game_data::anchors::DW_INSTANT_HANDLE_LOBBY_MESSAGE;
use game_data::layout::LobbyMsg;

use super::matcher::{
    Insn, call_target, direct_target, hex_after, imm, negative_imm, off, operands, row, via,
};
use super::{Image, Loaded, controls_miss, disasm, function_insns, jump_table, rows_hold};

const IM_COPY_AT: usize = 0x20;

pub(super) struct ImSwitch {
    first: u64,
    cases: Vec<u32>,
    default: u32,
}

fn rebase(insn: &Insn) -> Option<u64> {
    let (m, _, src) = operands(&insn.text)?;
    (m == "add").then(|| negative_imm(src))?
}

pub(super) fn im_switch(l: &Loaded, img: &Image) -> ImSwitch {
    let base = img.image_base();
    let list = function_insns(l, img, addr::DW_INSTANT_DISPATCH_MESSAGE.0).expect("dispatcher");
    let at = list
        .iter()
        .position(|i| rebase(i).is_some())
        .expect("the type switch's rebase");
    let first = rebase(&list[at]).expect("rebase immediate");
    let span = hex_after(&list[at + 1].text, ",0x").expect("the switch's range compare");
    assert_eq!(list[at + 1].mnemonic(), "cmp", "{}", list[at + 1].text);
    let default = direct_target(&list[at + 2], "ja", base).expect("default target");
    let rest = &list[at + 3..];
    assert!(
        rest.iter()
            .take(4)
            .any(|i| i.mnemonic() == "lea" && i.text.ends_with(&format!("# {base:#x}"))),
        "the jump table is not image-base relative"
    );
    let load = rest
        .iter()
        .take(4)
        .find(|i| i.text.contains("*4+0x"))
        .expect("the jump-table load");
    let table = u32::try_from(hex_after(&load.text, "*4+0x").expect("table")).expect("table RVA");
    let cases = usize::try_from(span + 1).expect("the case count");
    ImSwitch {
        first,
        cases: jump_table(img, table, cases).expect("the jump table"),
        default,
    }
}

impl ImSwitch {
    pub(super) fn case(&self, im_type: u8) -> u32 {
        u64::from(im_type)
            .checked_sub(self.first)
            .and_then(|i| self.cases.get(usize::try_from(i).ok()?))
            .copied()
            .unwrap_or(self.default)
    }
}

fn first_call(l: &Loaded, img: &Image, rva: u32, window: u32) -> Option<u32> {
    let base = img.image_base();
    disasm(l, img, rva, window)
        .iter()
        .find_map(|i| call_target(i, base))
}

#[test]
fn instant_message_constants_agree_with_the_dispatcher() {
    use game_data::layout::instant_message as im;
    image_or_skip!(l, img);
    let rows = [
        row(
            f!(DW_INSTANT_DISPATCH_MESSAGE),
            imm("cmp", u64::from(im::MARKER)),
            "the marker before the type byte",
        ),
        row(
            DW_INSTANT_HANDLE_LOBBY_MESSAGE,
            imm("mov", im::BUFFER as u64),
            "the lobby-message copy's cap",
        ),
        row(
            DW_INSTANT_HANDLE_LOBBY_MESSAGE,
            via("lea", "rsp", IM_COPY_AT),
            "the lobby-message copy",
        ),
        row(
            DW_INSTANT_HANDLE_LOBBY_MESSAGE,
            via("QWORD", "rsp", IM_COPY_AT + im::BUFFER),
            "the stack cookie right past the copy",
        ),
    ];
    rows_hold(l, &img, &rows, "instant-message");
    let controls = [
        off(
            f!(DW_INSTANT_DISPATCH_MESSAGE),
            imm("cmp", u64::from(im::MARKER) + 1),
        ),
        off(
            DW_INSTANT_HANDLE_LOBBY_MESSAGE,
            imm("mov", im::BUFFER as u64 + 1),
        ),
        off(
            DW_INSTANT_HANDLE_LOBBY_MESSAGE,
            via("QWORD", "rsp", IM_COPY_AT + im::BUFFER + 1),
        ),
    ];
    controls_miss(l, &img, &controls);

    let sw = im_switch(l, &img);
    for (name, t) in [
        ("lobby message", im::LOBBY_MESSAGE),
        ("command buffer", im::CBUF),
        ("join request", im::JOIN_REQUEST),
        ("Demonware connected", im::DW_CONNECTED),
    ] {
        assert_ne!(sw.case(t), sw.default, "{name} ({t}) is no case");
    }
    for t in [
        im::LOBBY_MESSAGE - 1,
        im::LOBBY_MESSAGE + 1,
        im::CBUF - 1,
        im::JOIN_REQUEST + 1,
        im::DW_CONNECTED - 1,
        im::DW_CONNECTED + 1,
    ] {
        assert_eq!(sw.case(t), sw.default, "control {t} is a case");
    }
    let lobby = sw.case(im::LOBBY_MESSAGE);
    assert_eq!(
        first_call(l, &img, lobby, 0x20),
        Some(DW_INSTANT_HANDLE_LOBBY_MESSAGE.1.0),
        "the lobby-message case hands the body to the lobby-message handler"
    );
    for t in [im::CBUF, im::JOIN_REQUEST, im::DW_CONNECTED] {
        assert_ne!(
            first_call(l, &img, sw.case(t), 0x20),
            Some(DW_INSTANT_HANDLE_LOBBY_MESSAGE.1.0),
            "control: case {t} is not the lobby-message case"
        );
    }
    assert_eq!(
        first_call(l, &img, DW_INSTANT_HANDLE_LOBBY_MESSAGE.1.0, 0x80),
        Some(addr::MSG_READ_DATA.0),
        "the lobby-message handler copies with MSG_ReadData"
    );
    let handle_im = disasm(l, &img, DW_INSTANT_HANDLE_LOBBY_MESSAGE.1.0, 0x80)
        .iter()
        .filter_map(|i| call_target(i, img.image_base()))
        .nth(1);
    assert_eq!(handle_im, Some(addr::LOBBY_MSG_HANDLE_IM.0));
}

fn saved_into(list: &[Insn], src: &str) -> Option<String> {
    list.iter().find_map(|i| match operands(&i.text)? {
        ("mov", dst, from) if from == src => Some(dst.to_owned()),
        _ => None,
    })
}

fn moved_before_call(list: &[Insn], base: u64, dst: &str, src: &str, target: u32) -> bool {
    list.iter()
        .take_while(|i| call_target(i, base) != Some(target))
        .any(|i| operands(&i.text) == Some(("mov", dst, src)))
}

#[test]
fn instant_message_controller_reaches_handle_im_unchanged() {
    use game_data::layout::instant_message as im;
    image_or_skip!(l, img);
    let base = img.image_base();
    let dispatcher =
        function_insns(l, &img, addr::DW_INSTANT_DISPATCH_MESSAGE.0).expect("dispatcher");
    let bound = |max: u32| {
        let max = format!("{max:#x}");
        dispatcher
            .windows(2)
            .any(|w| operands(&w[0].text) == Some(("cmp", "edx", &max)) && w[1].mnemonic() == "ja")
    };
    assert!(
        bound(im::MAX_CONTROLLER),
        "the dispatcher's controller bound"
    );
    assert!(!bound(im::MAX_CONTROLLER + 1), "control: off by one");
    let kept = saved_into(&dispatcher, "edx").expect("the dispatcher keeps its controller");
    let lobby = im_switch(l, &img).case(im::LOBBY_MESSAGE);
    let case = disasm(l, &img, lobby, 0x20);
    let handler = DW_INSTANT_HANDLE_LOBBY_MESSAGE.1.0;
    assert!(
        moved_before_call(&case, base, "edx", &kept, handler),
        "the lobby-message case passes the dispatcher's controller"
    );
    assert!(
        !moved_before_call(&case, base, "edx", "eax", handler),
        "control: a register the case never passes"
    );
    let body = disasm(l, &img, handler, 0x80);
    let kept = saved_into(&body, "edx").expect("the handler keeps its controller");
    assert!(
        moved_before_call(&body, base, "ecx", &kept, addr::LOBBY_MSG_HANDLE_IM.0),
        "the handler passes its controller to HandleIM"
    );
}

fn type_branches(list: &[Insn], disp: usize) -> Vec<i64> {
    let load = format!("DWORD PTR [rsp+{disp:#x}]");
    let mut out = Vec::new();
    for (k, _) in list
        .iter()
        .enumerate()
        .filter(|(_, i)| i.mnemonic() == "mov" && i.text.ends_with(&load))
    {
        let mut acc = 0i64;
        for i in &list[k + 1..] {
            let ops = i.text.split_whitespace().nth(1).unwrap_or("");
            match i.mnemonic() {
                "test" if ops.split_once(',').is_some_and(|(a, b)| a == b) => out.push(acc),
                "dec" => {
                    acc += 1;
                    out.push(acc);
                }
                "cmp" => match hex_after(ops, ",0x") {
                    Some(v) => out.push(acc + v as i64),
                    None => break,
                },
                m if m.starts_with('j') && m != "jmp" => {}
                _ => break,
            }
        }
        if !out.is_empty() {
            break;
        }
    }
    out
}

#[test]
fn handle_im_prepares_its_read_first_and_branches_on_the_info_types() {
    use game_data::netproto::msg_type::{INFO_REQUEST, INFO_RESPONSE};
    image_or_skip!(l, img);
    let base = img.image_base();
    let list = function_insns(l, &img, addr::LOBBY_MSG_HANDLE_IM.0).expect("HandleIM");
    let call = list
        .iter()
        .position(|i| call_target(i, base).is_some())
        .expect("a call");
    assert_eq!(
        call_target(&list[call], base),
        Some(addr::LOBBY_MSG_RW_PREP_READ_DATA.0),
        "PrepReadData is HandleIM's first call"
    );
    let lm = list[..call]
        .iter()
        .rev()
        .find(|i| i.mnemonic() == "lea" && i.text.contains("rcx,[rsp+"))
        .and_then(|i| hex_after(&i.text, "[rsp+0x"))
        .expect("the LobbyMsg handed to PrepReadData") as usize;
    let at = lm + offset_of!(LobbyMsg, msg_type);
    let want = vec![i64::from(INFO_REQUEST), i64::from(INFO_RESPONSE)];
    assert_eq!(type_branches(&list, at), want, "HandleIM's type branches");
    assert!(
        type_branches(&list, at + 4).is_empty(),
        "control: next field"
    );
}
