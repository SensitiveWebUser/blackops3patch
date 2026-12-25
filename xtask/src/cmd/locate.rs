// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::path::PathBuf;
use std::process::Command as Process;

use anyhow::{Context, Result, bail};

use crate::cli::LocateQuery;
use crate::{Workspace, locate, run};

impl Workspace {
    fn read_exe(&self) -> Result<(PathBuf, Vec<u8>)> {
        let path = locate::exe_path(&self.root, std::env::var_os(locate::EXE_ENV))
            .map_err(anyhow::Error::msg)?;
        let bytes = std::fs::read(&path).with_context(|| {
            format!(
                "reading {} (set {} to the game's exe)",
                path.display(),
                locate::EXE_ENV
            )
        })?;
        Ok((path, bytes))
    }

    pub(crate) fn locate_address(&self, q: LocateQuery) -> Result<()> {
        let (_, bytes) = self.read_exe()?;
        let img = locate::Image::parse(&bytes).map_err(|e| anyhow::anyhow!("{e}"))?;
        let out = match q {
            LocateQuery::Name(n) => img.report_name(&n).map_err(anyhow::Error::msg)?,
            LocateQuery::String(s) => img.report_string(&s),
            LocateQuery::Pattern(p) => {
                img.report_pattern(&locate::parse_pattern(&p).map_err(anyhow::Error::msg)?)
            }
        };
        print!("{out}");
        Ok(())
    }

    pub(crate) fn disasm(&self, at: &str, len: Option<u32>) -> Result<()> {
        let (path, bytes) = self.read_exe()?;
        let img = locate::Image::parse(&bytes).map_err(|e| anyhow::anyhow!("{e}"))?;
        let rva = match img.named(at).map_err(anyhow::Error::msg)? {
            Some((_, rva)) => rva,
            None => locate::parse_rva(at).map_err(anyhow::Error::msg)?,
        };
        let len = len.unwrap_or(locate::DEFAULT_DISASM_LEN);
        if let Some(e) = img
            .entropy_around(rva)
            .filter(|&e| e > locate::ENCRYPTED_ENTROPY)
        {
            eprintln!(
                "warning: the bytes at 0x{rva:X} look encrypted on disk ({e:.2} bits/byte): this \
                 disassembly is noise. Point {} at a decrypted dump instead.",
                locate::EXE_ENV
            );
        }
        run(Process::new(locate::OBJDUMP).args(locate::objdump_args(
            &path,
            img.image_base(),
            rva,
            len,
            true,
        )))
    }

    pub(crate) fn verify_redirects(&self) -> Result<()> {
        let (path, bytes) = self.read_exe()?;
        let img = locate::Image::parse(&bytes).map_err(|e| anyhow::anyhow!("{e}"))?;
        if let Err(why) = img.require_supported() {
            bail!("{}: {why}", path.display());
        }
        let base = img.image_base();
        let have_objdump = Process::new(locate::OBJDUMP)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success());
        if !have_objdump {
            eprintln!(
                "warning: {} not on PATH; instruction boundaries are unchecked",
                locate::OBJDUMP
            );
        }
        let boundary = |chunk: u32, rva: u32| -> Option<bool> {
            if !have_objdump {
                return None;
            }
            let len = rva.checked_sub(chunk)?.checked_add(locate::MAX_INSN_LEN)?;
            let site = base.wrapping_add(u64::from(rva));
            let out = Process::new(locate::OBJDUMP)
                .args(locate::objdump_args(&path, base, chunk, len, false))
                .output()
                .ok()
                .filter(|o| o.status.success())?;
            let (starts, bad) =
                locate::instruction_starts(&String::from_utf8_lossy(&out.stdout), site);
            Some(!bad && starts.contains(&site))
        };
        print!(
            "{}",
            img.report_redirects(&boundary)
                .map_err(anyhow::Error::msg)?
        );
        Ok(())
    }
}
