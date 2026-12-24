// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::addr::{self, Rva};
use game_data::anchors::{
    CONNECTION_ACTIVE, CONNECTION_STATE_GATE, CRT_FSOPEN, CRT_POPEN, HKS_IO_OPEN, HKS_IO_POPEN,
    PRESENCE_PARTY_INIT, XASSET_POOL_ALLOC, XASSET_POOL_INIT,
};
use game_data::layout::{self, client_connection as cc, lua, netadr, presence, scrvm, xasset};

use super::matcher::{Expect, Insn, Shows, call_target, callee, jmp_target};
use super::{Image, Loaded, check, disasm, function_insns, loaded, log2, skip};

macro_rules! f {
    ($name:ident) => {
        (stringify!($name), addr::$name)
    };
}

fn width(bytes: usize) -> &'static str {
    match bytes {
        1 => "BYTE",
        2 => "WORD",
        4 => "DWORD",
        8 => "QWORD",
        16 => "XMMWORD",
        _ => panic!("no operand is {bytes} bytes wide"),
    }
}

fn as_u64(v: usize) -> u64 {
    u64::try_from(v).expect("fits")
}

fn as_u32(v: usize) -> u32 {
    u32::try_from(v).expect("fits")
}

type Pred = Box<dyn Fn(&[Insn], u64) -> bool>;

struct Custom {
    func: (&'static str, Rva),
    proves: &'static str,
    pred: Pred,
}

fn check_custom(l: &Loaded, img: &Image, rows: &[Custom]) -> Vec<String> {
    let base = img.image_base();
    rows.iter()
        .filter_map(|r| {
            let (name, rva) = r.func;
            match function_insns(l, img, rva.0) {
                Ok(list) if (r.pred)(&list, base) => None,
                Ok(_) => Some(format!("{name}: no instruction shows {}", r.proves)),
                Err(why) => Some(format!("{name}: {why}")),
            }
        })
        .collect()
}

fn entry_problem(l: &Loaded, img: &Image, at: Rva, len: u64, slot: u64) -> Option<String> {
    let list = disasm(l, img, at.0, 32);
    let want = format!("mov    QWORD PTR [rsp+{slot:#x}],rbx");
    let normal = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
    match list.as_slice() {
        [first, next, ..]
            if first.rva == at.0
                && normal(&first.text) == normal(&want)
                && u64::from(next.rva - first.rva) == len =>
        {
            None
        }
        _ => Some(format!(
            "0x{:X} does not start with the {len}-byte rbx save to [rsp+{slot:#x}]",
            at.0
        )),
    }
}

fn first_arg_bound(imm: u64) -> Pred {
    Box::new(move |list, _| {
        list.iter().enumerate().any(|(i, insn)| {
            let Some(reg) = insn
                .text
                .strip_prefix("cmp")
                .map(str::trim)
                .and_then(|ops| ops.strip_suffix(&format!(",{imm:#x}")))
            else {
                return false;
            };
            list.get(..i).is_some_and(|before| {
                before
                    .iter()
                    .any(|b| b.mnemonic() == "mov" && b.text.ends_with(&format!("{reg},ecx")))
            })
        })
    })
}

fn counted_loop(imm: u64) -> Pred {
    const WINDOW: usize = 8;
    Box::new(move |list, _| {
        list.iter().enumerate().any(|(i, insn)| {
            let Some(reg) = insn
                .text
                .strip_prefix("mov")
                .map(str::trim)
                .and_then(|ops| ops.strip_suffix(&format!(",{imm:#x}")))
            else {
                return false;
            };
            list.iter()
                .skip(i + 1)
                .take(WINDOW)
                .any(|n| n.mnemonic() == "dec" && n.text.trim_end().ends_with(reg))
        })
    })
}

fn passes_first_two_to(callee: Rva) -> Pred {
    Box::new(move |list, base| {
        let Some(at) = list.iter().position(|i| i.mnemonic() == "call") else {
            return false;
        };
        let kept = |i: &Insn| {
            let dst = i.text.split_whitespace().nth(1).unwrap_or_default();
            let dst = dst.split(',').next().unwrap_or_default();
            !["rcx", "ecx", "cx", "cl", "rdx", "edx", "dx", "dl"].contains(&dst)
        };
        list.get(at).and_then(|c| call_target(c, base)) == Some(callee.0)
            && list.iter().take(at).all(kept)
    })
}

fn branches_on_type(kind: u32) -> Pred {
    let first = format!(",{:#x}", kind - 1);
    Box::new(move |list, _| {
        list.windows(4).any(|w| {
            matches!(w, [sub, je, dec, je2]
                if sub.mnemonic() == "sub"
                    && sub.text.trim_end().ends_with(&first)
                    && dec.mnemonic() == "dec"
                    && [je, je2].iter().all(|j| j.mnemonic() == "je"))
        })
    })
}

fn null_returns(callee: Rva, results: u64) -> Pred {
    let count = format!("eax,{results:#x}");
    Box::new(move |list, base| {
        let Some(at) = list
            .iter()
            .position(|i| call_target(i, base) == Some(callee.0))
        else {
            return false;
        };
        let after = list.get(at + 1..).unwrap_or_default();
        let Some(test) = after.iter().position(|i| i.mnemonic() == "test") else {
            return false;
        };
        after
            .get(test)
            .is_some_and(|i| i.text.trim_end().ends_with("rax,rax"))
            && after.get(test + 1).is_some_and(|i| i.mnemonic() == "jne")
            && after
                .iter()
                .skip(test + 2)
                .take_while(|i| i.mnemonic() != "ret")
                .any(|i| i.mnemonic() == "mov" && i.text.trim_end().ends_with(&count))
    })
}

fn rip_store_of(target: u32, imm: u64) -> Pred {
    Box::new(move |list, base| {
        let tail = format!("# {:#x}", base + u64::from(target));
        list.iter().any(|i| {
            i.mnemonic() == "mov"
                && i.text.ends_with(&tail)
                && i.text
                    .split('#')
                    .next()
                    .is_some_and(|t| t.trim_end().ends_with(&format!(",{imm:#x}")))
        })
    })
}

fn calls(target: Rva) -> Pred {
    Box::new(move |list, base| list.iter().any(|i| call_target(i, base) == Some(target.0)))
}

fn tail_jumps(target: Rva) -> Pred {
    Box::new(move |list, base| list.iter().any(|i| jmp_target(i, base) == Some(target.0)))
}

struct Pins {
    rows: Vec<Expect>,
    custom: Vec<Custom>,
}

fn pins(delta: usize) -> Pins {
    use Shows::{Access, Imm, Rip, Via};
    let row = |func, shows, proves| Expect {
        func,
        shows,
        proves,
    };
    let via = |op, base, disp| Via { op, base, disp };
    let imm = |mnemonic, imm| Imm { mnemonic, imm };
    let d = delta;
    let du = as_u64(d);
    let pool_54 = as_u32(xasset::SCRIPT_PARSE_TREE * xasset::POOL_STRIDE);
    let stack_slot = scrvm::FUNCTION_STACK_STRIDE * core::mem::size_of::<u64>();
    let rows = vec![
        row(
            f!(SCRVM_ERROR),
            imm("imul", as_u64(scrvm::FATAL_FLAG_STRIDE) + du),
            "the fatal-flag stride",
        ),
        row(
            f!(SCRVM_ERROR),
            Access {
                width: "BYTE",
                disp: addr::SCRVM_FATAL_FLAGS.0 as usize + d,
                imm: None,
            },
            "the u8 fatal flags",
        ),
        row(
            f!(SCRVM_ERROR),
            imm("imul", as_u64(scrvm::ERROR_MESSAGE_STRIDE) + du),
            "the error-message stride",
        ),
        row(
            f!(SCRVM_ERROR),
            Access {
                width: "QWORD",
                disp: addr::SCRVM_ERROR_MESSAGES.0 as usize + d,
                imm: None,
            },
            "the error-message pointers",
        ),
        row(
            f!(SCRVM_ERROR),
            imm("shl", log2(stack_slot) + du),
            "the function-stack stride in i64 elements",
        ),
        row(
            f!(SCRVM_ERROR),
            Access {
                width: "QWORD",
                disp: addr::SCRVM_FS.0 as usize + d,
                imm: None,
            },
            "the function-stack slots",
        ),
        row(
            f!(SCRVM_RUNTIME_ERROR),
            imm("imul", as_u64(scrvm::ERROR_MESSAGE_STRIDE) + du),
            "the error-message stride where the message is set",
        ),
        row(
            f!(SCRVM_RUNTIME_ERROR),
            imm("imul", as_u64(scrvm::FATAL_FLAG_STRIDE) + du),
            "the fatal-flag stride where the flag is set",
        ),
        row(
            f!(SCRVM_RUNTIME_ERROR),
            Access {
                width: "BYTE",
                disp: addr::SCRVM_FATAL_FLAGS.0 as usize + d,
                imm: None,
            },
            "the fatal flag it sets",
        ),
        row(
            f!(LUA_ENGINE_OPEN_URL),
            via("QWORD", "rcx", lua::STATE_BASE + d),
            "lua_State base",
        ),
        row(
            f!(LUA_ENGINE_OPEN_URL),
            via("QWORD", "rcx", lua::STATE_TOP + d),
            "lua_State top",
        ),
        row(
            f!(HKS_LOADER_LUA),
            via("QWORD", "rcx", lua::STATE_BASE + d),
            "lua_State base in the loader",
        ),
        row(
            f!(HKS_LOADER_LUA),
            via("QWORD", "rcx", lua::STATE_TOP + d),
            "lua_State top in the loader",
        ),
        row(
            f!(HKS_IO_LINES),
            via("QWORD", "rcx", lua::STATE_BASE + d),
            "lua_State base in io.lines",
        ),
        row(
            f!(HKS_IO_LINES),
            via("QWORD", "rcx", lua::STATE_TOP + d),
            "lua_State top in io.lines",
        ),
        row(
            f!(HKS_PROFILE_MEMORY_STATS),
            via("QWORD", "rcx", lua::STATE_BASE + d),
            "lua_State base in profile.memorystats",
        ),
        row(
            f!(HKS_PROFILE_GRAPH_HEAP),
            via("QWORD", "rcx", lua::STATE_BASE + d),
            "lua_State base in profile.graphheap",
        ),
        row(
            f!(HKS_OBJECT_TO_STRING),
            imm("and", u64::from(lua::OBJECT_TYPE_MASK) + du),
            "the object type's bits",
        ),
        row(
            f!(HKS_OBJECT_TO_STRING),
            imm("sub", u64::from(lua::OBJECT_NUMBER) + du),
            "the number type",
        ),
        row(
            f!(HKS_OBJECT_TO_STRING),
            via("QWORD", "rdx", lua::OBJECT_VALUE + d),
            "the object's value",
        ),
        row(
            f!(HKS_OBJECT_TO_STRING),
            via("lea", "rcx", lua::STRING_BYTES + d),
            "a string's bytes",
        ),
        row(
            f!(NET_SEND_PACKET),
            via(width(netadr::PORT_LEN), "rdi", netadr::PORT + d),
            "the port the sender byte-swaps",
        ),
        row(
            f!(NET_SEND_PACKET),
            callee(via("BYTE", "rcx", netadr::IP + netadr::IP_LEN - 1 + d)),
            "the last IPv4 byte",
        ),
        row(
            f!(NET_GET_PACKET),
            Access {
                width: width(netadr::PORT_LEN),
                disp: netadr::PORT + d,
                imm: None,
            },
            "the port the receiver stores",
        ),
        row(
            f!(NET_BUNDLE_SEND),
            Access {
                width: "DWORD",
                disp: netadr::TYPE,
                imm: Some(u64::from(netadr::TYPE_LOOPBACK) + du),
            },
            "the loopback type",
        ),
        row(
            CONNECTION_STATE_GATE,
            Rip {
                target: addr::CL_CONNECTION_STATE,
                plus: as_u32(d),
            },
            "the connection state",
        ),
        row(
            CONNECTION_STATE_GATE,
            imm("cmp", u64::from(cc::CONNECTING.unsigned_abs()) + du),
            "the first connecting state",
        ),
        row(
            CONNECTION_STATE_GATE,
            Rip {
                target: addr::CL_CONNECTIONS_PTR,
                plus: as_u32(d),
            },
            "the connection array",
        ),
        row(
            CONNECTION_STATE_GATE,
            via(width(netadr::SIZE), "rbx", cc::SERVER_ADR + d),
            "the server netadr in a connection",
        ),
        row(
            CONNECTION_ACTIVE,
            Rip {
                target: addr::CL_CONNECTION_STATE,
                plus: as_u32(d),
            },
            "the connection state",
        ),
        row(
            CONNECTION_ACTIVE,
            imm("cmp", u64::from(cc::ACTIVE.unsigned_abs()) + du),
            "the active state",
        ),
        row(
            XASSET_POOL_ALLOC,
            Rip {
                target: addr::XASSET_POOLS,
                plus: as_u32(d),
            },
            "the pool table",
        ),
        row(
            XASSET_POOL_ALLOC,
            imm("shl", log2(xasset::POOL_STRIDE) + du),
            "the pool entry stride",
        ),
        row(
            XASSET_POOL_INIT,
            Rip {
                target: addr::XASSET_POOLS,
                plus: pool_54 + as_u32(xasset::POOL_PTR + d),
            },
            "the script pool's record array",
        ),
        row(
            XASSET_POOL_INIT,
            Rip {
                target: addr::XASSET_POOLS,
                plus: pool_54 + as_u32(xasset::ITEM_COUNT + d),
            },
            "the script pool's record count",
        ),
        row(
            f!(LIVE_PRESENCE_SERIALIZE),
            imm("sar", u64::from(presence::COUNT_SHIFT) + du),
            "the party count's shift",
        ),
        row(
            f!(LIVE_PRESENCE_SERIALIZE),
            imm("and", u64::from(presence::COUNT_FIELD.unsigned_abs()) + du),
            "the party count's width",
        ),
    ];
    let netsrc = u64::from(layout::NETSRC_MAX.unsigned_abs()) + du;
    let item_size = pool_54 + as_u32(xasset::ITEM_SIZE);
    let custom = vec![
        Custom {
            func: f!(HKS_OBJECT_TO_STRING),
            proves: "the string type",
            pred: branches_on_type(lua::OBJECT_STRING + as_u32(d)),
        },
        Custom {
            func: HKS_IO_OPEN,
            proves: "nil, a text and a number for a file that did not open",
            pred: null_returns(addr::HKS_IO_FILE_OPEN, 3 + du),
        },
        Custom {
            func: HKS_IO_POPEN,
            proves: "nil, a text and a number for a program that did not start",
            pred: null_returns(addr::HKS_IO_PROCESS_OPEN, 3 + du),
        },
        Custom {
            func: f!(NET_SEND_PACKET),
            proves: "the netsrc bound on the first argument",
            pred: first_arg_bound(netsrc),
        },
        Custom {
            func: PRESENCE_PARTY_INIT,
            proves: "the party slots it clears",
            pred: counted_loop(u64::from(presence::PARTY_SLOTS.unsigned_abs()) + du),
        },
        Custom {
            func: XASSET_POOL_INIT,
            proves: "the script record size",
            pred: rip_store_of(
                addr::XASSET_POOLS.0 + item_size,
                as_u64(xasset::script_parse_tree::SIZE) + du,
            ),
        },
    ];
    Pins { rows, custom }
}

#[test]
fn runtime_layout_values_agree_with_the_instructions_that_use_them() {
    let Some(l) = loaded() else {
        skip();
        return;
    };
    let img = Image::parse(&l.bytes).expect("BO3P_EXE is not a PE image");
    img.require_supported().expect("not the supported build");
    let Pins { rows, custom } = pins(0);
    let mut bad = check(l, &img, &rows);
    bad.extend(check_custom(l, &img, &custom));
    bad.extend(entry_problem(
        l,
        &img,
        addr::SCRVM_ERROR,
        scrvm::ENTRY_LEN,
        scrvm::ENTRY_RBX_SLOT,
    ));
    let edges = [
        Custom {
            func: f!(SCRVM_RUNTIME_ERROR),
            proves: "its tail jump to the script error",
            pred: tail_jumps(addr::SCRVM_ERROR),
        },
        Custom {
            func: f!(LUA_ENGINE_OPEN_URL),
            proves: "its call to the object-to-string converter",
            pred: calls(addr::HKS_OBJECT_TO_STRING),
        },
        Custom {
            func: f!(HKS_IO_FILE_OPEN),
            proves: "its path and mode handed to the C runtime's open",
            pred: passes_first_two_to(CRT_FSOPEN.1),
        },
        Custom {
            func: f!(HKS_IO_PROCESS_OPEN),
            proves: "its call to the C runtime's program start",
            pred: calls(CRT_POPEN.1),
        },
    ];
    bad.extend(check_custom(l, &img, &edges));
    assert!(
        bad.is_empty(),
        "{} rows off:\n{}",
        bad.len(),
        bad.join("\n")
    );

    let Pins { rows, custom } = pins(1);
    let matched: Vec<&str> = rows
        .iter()
        .filter(|r| check(l, &img, core::slice::from_ref(*r)).is_empty())
        .map(|r| r.proves)
        .chain(
            custom
                .iter()
                .filter(|c| check_custom(l, &img, core::slice::from_ref(*c)).is_empty())
                .map(|c| c.proves),
        )
        .collect();
    assert!(matched.is_empty(), "controls matched: {matched:?}");
    for (len, slot) in [
        (scrvm::ENTRY_LEN + 1, scrvm::ENTRY_RBX_SLOT),
        (scrvm::ENTRY_LEN, scrvm::ENTRY_RBX_SLOT + 8),
    ] {
        assert!(entry_problem(l, &img, addr::SCRVM_ERROR, len, slot).is_some());
    }
    let wrong_edges = [
        Custom {
            func: f!(SCRVM_RUNTIME_ERROR),
            proves: "off by one",
            pred: tail_jumps(Rva(addr::SCRVM_ERROR.0 + 1)),
        },
        Custom {
            func: f!(LUA_ENGINE_OPEN_URL),
            proves: "off by one",
            pred: calls(Rva(addr::HKS_OBJECT_TO_STRING.0 + 1)),
        },
        Custom {
            func: ("the opener behind io.popen", addr::HKS_IO_PROCESS_OPEN),
            proves: "another opener",
            pred: passes_first_two_to(CRT_FSOPEN.1),
        },
    ];
    assert_eq!(check_custom(l, &img, &wrong_edges).len(), wrong_edges.len());
}
