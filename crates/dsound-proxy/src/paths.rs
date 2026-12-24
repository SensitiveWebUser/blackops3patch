// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub const MAX_PATH: usize = 260;

/// The path of a file next to this DLL from a `GetModuleFileNameW` result; empty or `>= MAX_PATH`
/// is `None`. Only `\` separates, and the prefix (including `\\?\`) is kept byte for byte.
pub fn sibling_path(module_path: &[u16], leaf: &str) -> Option<Vec<u16>> {
    if module_path.is_empty() || module_path.len() >= MAX_PATH {
        return None;
    }
    let slash = module_path.iter().rposition(|&c| c == u16::from(b'\\'))?;
    let dir = module_path.get(..=slash)?;
    let leaf: Vec<u16> = leaf.encode_utf16().collect();
    if dir.len().checked_add(leaf.len())? >= MAX_PATH {
        return None;
    }
    let mut out = Vec::with_capacity(MAX_PATH);
    out.extend_from_slice(dir);
    out.extend_from_slice(&leaf);
    Some(out)
}

pub fn data_dir_path(module_path: &[u16]) -> Option<Vec<u16>> {
    sibling_path(module_path, contracts::files::DATA_DIR)
}

pub fn log_file_path(module_path: &[u16]) -> Option<Vec<u16>> {
    let leaf = format!(
        "{}\\{}",
        contracts::files::DATA_DIR,
        contracts::files::PROXY_LOG
    );
    sibling_path(module_path, &leaf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn sibling_path_vectors() {
        let leaf = "blackops3patch.dll";
        assert_eq!(
            sibling_path(&w(r"C:\Games\BO3\dsound.dll"), leaf),
            Some(w(r"C:\Games\BO3\blackops3patch.dll"))
        );
        assert_eq!(
            sibling_path(&w(r"C:\dsound.dll"), leaf),
            Some(w(r"C:\blackops3patch.dll"))
        );
        assert_eq!(
            sibling_path(&w(r"\\?\C:\x\dsound.dll"), leaf),
            Some(w(r"\\?\C:\x\blackops3patch.dll"))
        );
        assert_eq!(sibling_path(&w("dsound.dll"), leaf), None);
        assert_eq!(sibling_path(&w("C:/fwd/slash/dsound.dll"), leaf), None);
        assert_eq!(sibling_path(&[], leaf), None);
        let mut long = w("C:\\");
        long.resize(MAX_PATH, u16::from(b'a'));
        assert_eq!(sibling_path(&long, leaf), None);
    }

    #[test]
    fn sibling_path_exact_bound() {
        let leaf = "blackops3patch.dll";
        let at = |idx: usize| {
            let mut p = vec![u16::from(b'a'); idx];
            p.push(u16::from(b'\\'));
            p.extend(w("dsound.dll"));
            p
        };
        assert_eq!(sibling_path(&at(240), leaf).map(|p| p.len()), Some(259));
        assert_eq!(sibling_path(&at(241), leaf), None);
    }

    #[test]
    fn the_log_lives_in_the_patch_folder_beside_the_proxy() {
        let module = w(r"C:\Games\BO3\dsound.dll");
        assert_eq!(
            data_dir_path(&module),
            Some(w(r"C:\Games\BO3\blackops3patch"))
        );
        assert_eq!(
            log_file_path(&module),
            Some(w(r"C:\Games\BO3\blackops3patch\blackops3patch-dsound.log"))
        );
        assert_eq!(data_dir_path(&w("dsound.dll")), None);
        assert_eq!(log_file_path(&[]), None);
    }
}
