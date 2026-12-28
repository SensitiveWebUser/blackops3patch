// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

const VC_RUNTIME: [&str; 2] = ["vcruntime140", "msvcp140"];

pub const FORBIDDEN_DLL_IMPORT_PREFIXES: [&str; 5] = [
    VC_RUNTIME[0],
    VC_RUNTIME[1],
    "libwinpthread",
    "libstdc++",
    "libgcc",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Artifact {
    Patch,
    Proxy,
}

impl Artifact {
    pub fn file_name(self) -> &'static str {
        match self {
            Artifact::Patch => contracts::files::PATCH_DLL,
            Artifact::Proxy => contracts::files::PROXY_DLL,
        }
    }
}

pub type Want = (&'static str, Option<u16>);

pub fn expected_patch_exports() -> Vec<Want> {
    let mut v: Vec<Want> = contracts::exports::PATCH_EXPORTS
        .iter()
        .chain(&contracts::exports::PATCH_EXTRA_EXPORTS)
        .map(|n| (*n, None))
        .collect();
    v.sort_unstable();
    v
}

pub fn expected_proxy_exports() -> Vec<Want> {
    let mut v: Vec<Want> = contracts::exports::DSOUND_EXPORTS
        .iter()
        .map(|(o, n)| (*n, Some(*o)))
        .collect();
    v.sort_unstable();
    v
}

fn lossy(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

pub fn check_exports(image: &[u8], expected: &[Want]) -> Vec<String> {
    let exports = match pe::Pe::parse(image, pe::Layout::File).and_then(|p| p.exports()) {
        Ok(e) => e,
        Err(e) => return vec![format!("cannot read the export directory: {e}")],
    };
    let mut found: Vec<(String, u32)> = exports
        .iter()
        .map(|e| (lossy(&e.name), e.ordinal))
        .collect();
    found.sort_unstable();
    let mut problems = Vec::new();
    for w in found.windows(2) {
        if let [(a, _), (b, _)] = w
            && a == b
        {
            problems.push(format!("duplicate export `{a}`"));
        }
    }
    for (name, ordinal) in expected {
        let at: Vec<u32> = found
            .iter()
            .filter(|(f, _)| f == name)
            .map(|(_, o)| *o)
            .collect();
        match (at.first(), ordinal) {
            (None, _) => problems.push(format!("missing export `{name}`")),
            (Some(&got), Some(want)) if got != u32::from(*want) => {
                problems.push(format!("export `{name}` is ordinal {got}, not {want}"))
            }
            _ => {}
        }
    }
    for (f, _) in &found {
        if !expected.iter().any(|(n, _)| n == f) {
            problems.push(format!("unexpected export `{f}`"));
        }
    }
    problems.dedup();
    problems
}

pub fn check_imports(image: &[u8], prefixes: &[&str]) -> Vec<String> {
    let imports = match pe::Pe::parse(image, pe::Layout::File).and_then(|p| p.imports()) {
        Ok(i) => i,
        Err(e) => return vec![format!("cannot read the import directory: {e}")],
    };
    imports
        .iter()
        .map(|i| lossy(&i.dll))
        .filter(|dll| {
            let lower = dll.to_ascii_lowercase();
            prefixes.iter().any(|p| lower.starts_with(p))
        })
        .map(|dll| format!("forbidden runtime import `{dll}`"))
        .collect()
}

fn has_marker(image: &[u8], marker: &[u8]) -> bool {
    !marker.is_empty() && image.windows(marker.len()).any(|w| w == marker)
}

pub fn check_contains(image: &[u8], marker: &[u8]) -> Vec<String> {
    if has_marker(image, marker) {
        Vec::new()
    } else {
        vec![format!(
            "ASCII marker `{}` not found in the file",
            lossy(marker)
        )]
    }
}

pub fn check_absent(image: &[u8], marker: &[u8]) -> Vec<String> {
    if has_marker(image, marker) {
        vec![format!(
            "contains `{}`: a devdump build, which is never distributed",
            lossy(marker)
        )]
    } else {
        Vec::new()
    }
}

/// A build machine's path (`roots`, each followed by a separator), in UTF-8 or UTF-16LE: panic
/// lines and the PDB path would carry it to users. A root of one character is ignored.
pub fn check_no_build_paths(image: &[u8], roots: &[String]) -> Vec<String> {
    let mut problems = Vec::new();
    for root in roots.iter().filter(|r| r.chars().count() > 1) {
        let found = ['/', '\\'].iter().any(|sep| {
            let text = format!("{root}{sep}");
            let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            has_marker(image, text.as_bytes()) || has_marker(image, &wide)
        });
        if found {
            problems.push(format!("contains the build path `{root}`"));
        }
    }
    problems
}

pub fn check_file_name(names_in_dir: &[String], expected: &str) -> Vec<String> {
    let mut problems = Vec::new();
    if expected != expected.to_ascii_lowercase() {
        problems.push(format!("artifact name `{expected}` is not lowercase"));
    }
    if !names_in_dir.iter().any(|n| n == expected) {
        problems.push(format!("`{expected}` not found (exact spelling)"));
    }
    for n in names_in_dir {
        if n != expected && n.eq_ignore_ascii_case(expected) {
            problems.push(format!("`{n}` differs from `{expected}` only in case"));
        }
    }
    problems
}

/// `devdump`: only a `build --devdump` patch DLL must carry the marker; every other DLL must not.
pub fn verify_dll(artifact: Artifact, image: &[u8], devdump: bool) -> Vec<String> {
    let mut problems = Vec::new();
    if pe::header_ids(image).is_none() {
        problems.push(String::from("not an AMD64 PE image"));
    }
    match artifact {
        Artifact::Patch => {
            problems.extend(check_exports(image, &expected_patch_exports()));
        }
        Artifact::Proxy => {
            problems.extend(check_exports(image, &expected_proxy_exports()));
            problems.extend(check_contains(image, contracts::files::PROXY_MARKER));
        }
    }
    let marker = contracts::files::DEVDUMP_MARKER;
    let hang_marker = contracts::files::HANG_MARKER;
    if devdump && artifact == Artifact::Patch {
        problems.extend(check_contains(image, marker));
        problems.extend(check_contains(image, hang_marker));
    } else {
        problems.extend(check_absent(image, marker));
        problems.extend(check_absent(image, hang_marker));
    }
    problems.extend(check_imports(image, &FORBIDDEN_DLL_IMPORT_PREFIXES));
    problems
}

pub const FORBIDDEN_INSTALLER_IMPORT_PREFIXES: [&str; 3] =
    [VC_RUNTIME[0], VC_RUNTIME[1], "webview2loader"];

pub const INSTALLER_LOAD_FLAGS: u16 = 0x800;

pub fn verify_installer_exe(image: &[u8]) -> Vec<String> {
    let mut problems = check_imports(image, &FORBIDDEN_INSTALLER_IMPORT_PREFIXES);
    let flags = pe::Pe::parse(image, pe::Layout::File).and_then(|p| p.dependent_load_flags());
    if flags != Ok(INSTALLER_LOAD_FLAGS) {
        problems.push(format!(
            "its imports must load from the system folder only (DependentLoadFlags {INSTALLER_LOAD_FLAGS:#x}), found {flags:x?}"
        ));
    }
    problems
}

/// `strip` keeps `.debug_gdb_scripts`, which is data the program loads.
const DEBUG_SECTIONS: [&[u8]; 2] = [b".debug_info", b".debug_line"];

/// The section names of a 64-bit little-endian ELF file.
fn elf_sections(image: &[u8]) -> Option<Vec<&[u8]>> {
    let int = |at: usize, len: usize| -> Option<usize> {
        let bytes = image.get(at..at.checked_add(len)?)?;
        let n = bytes
            .iter()
            .rev()
            .fold(0u64, |n, b| (n << 8) | u64::from(*b));
        usize::try_from(n).ok()
    };
    if !image.starts_with(b"\x7fELF\x02\x01") {
        return None;
    }
    let (table, size) = (int(0x28, 8)?, int(0x3A, 2)?);
    let (count, names) = (int(0x3C, 2)?, int(0x3E, 2)?);
    let header = |i: usize| table.checked_add(i.checked_mul(size)?);
    let strings = int(header(names)?.checked_add(0x18)?, 8)?;
    (0..count)
        .map(|i| {
            let name = image.get(strings.checked_add(int(header(i)?, 4)?)?..)?;
            name.split(|b| *b == 0).next()
        })
        .collect()
}

/// The file players download: a program for Linux, without its debug information.
pub fn verify_linux_installer(image: &[u8]) -> Vec<String> {
    match elf_sections(image) {
        None => vec!["is not a Linux program".to_owned()],
        Some(names) if names.iter().any(|n| DEBUG_SECTIONS.contains(n)) => {
            vec!["still has its debug information".to_owned()]
        }
        Some(_) => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pe::Layout;
    use pe::test_image::{ImportSpec, Spec, build};

    fn image(exports: &[&str], imports: &[&str]) -> Vec<u8> {
        let mut spec = Spec::with_exports(
            &exports
                .iter()
                .enumerate()
                .map(|(i, n)| (*n, 0x1010 + i as u32))
                .collect::<Vec<_>>(),
        );
        spec.imports = imports
            .iter()
            .map(|d| ImportSpec::new(d, &["SomeFunction"]))
            .collect();
        if imports.is_empty() {
            spec.no_import_directory = true;
        }
        build(&spec, Layout::File).bytes
    }

    fn image_of(want: &[Want], imports: &[&str]) -> Vec<u8> {
        let names: Vec<&str> = want.iter().map(|(n, _)| *n).collect();
        let mut img = Spec::with_exports(
            &names
                .iter()
                .enumerate()
                .map(|(i, n)| (*n, 0x1010 + i as u32))
                .collect::<Vec<_>>(),
        );
        img.export_ordinals = want
            .iter()
            .enumerate()
            .map(|(i, (_, o))| o.unwrap_or(100 + i as u16))
            .collect();
        img.imports = imports
            .iter()
            .map(|d| ImportSpec::new(d, &["SomeFunction"]))
            .collect();
        img.no_import_directory = imports.is_empty();
        build(&img, Layout::File).bytes
    }

    fn with_marker(mut img: Vec<u8>) -> Vec<u8> {
        img.extend_from_slice(b"\0blackops3patch.dll\0");
        img
    }

    #[test]
    fn expected_sets_are_the_contract_lists_and_only_the_patch_adds_dllmain() {
        let patch = expected_patch_exports();
        assert_eq!(
            patch,
            [("DllMain", None), ("blackops3patch_activate", None)]
        );
        let proxy = expected_proxy_exports();
        assert_eq!(proxy.len(), 12);
        assert!(proxy.iter().all(|(n, _)| *n != "DllMain"));
        assert!(proxy.contains(&("DirectSoundCreate8", Some(11))));
        assert!(proxy.contains(&("DllGetClassObject", Some(5))));
    }

    #[test]
    fn exact_exports_pass() {
        for want in [expected_patch_exports(), expected_proxy_exports()] {
            let img = image_of(&want, &["KERNEL32.dll"]);
            assert_eq!(check_exports(&img, &want), Vec::<String>::new());
        }
    }

    #[test]
    fn a_proxy_export_at_the_wrong_ordinal_is_named() {
        let mut names: Vec<&str> = contracts::exports::DSOUND_EXPORTS
            .iter()
            .map(|(_, n)| *n)
            .collect();
        names.sort_unstable();
        let alphabetical: Vec<Want> = names
            .iter()
            .enumerate()
            .map(|(i, n)| (*n, Some(i as u16 + 1)))
            .collect();
        let p = check_exports(&image_of(&alphabetical, &[]), &expected_proxy_exports());
        assert!(
            p.iter()
                .any(|m| m.contains("`DirectSoundCreate8`") && m.contains("not 11")),
            "{p:?}"
        );
        let mut swapped = expected_proxy_exports();
        for w in &mut swapped {
            w.1 = match w.1 {
                Some(11) => Some(5),
                Some(5) => Some(11),
                o => o,
            };
        }
        let p = check_exports(&image_of(&swapped, &[]), &expected_proxy_exports());
        assert_eq!(p.len(), 2, "{p:?}");
    }

    #[test]
    fn a_built_proxy_exports_exactly_the_system_ordinals() {
        let Some(path) = std::env::var_os("BO3P_PROXY_DLL").filter(|p| !p.is_empty()) else {
            return;
        };
        let image = std::fs::read(&path).expect("BO3P_PROXY_DLL is readable");
        assert_eq!(
            check_exports(&image, &expected_proxy_exports()),
            Vec::<String>::new()
        );
    }

    #[test]
    fn dllmain_on_the_proxy_is_unexpected() {
        let mut want = expected_proxy_exports();
        want.push(("DllMain", None));
        let p = check_exports(&image_of(&want, &[]), &expected_proxy_exports());
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].contains("unexpected") && p[0].contains("DllMain"));
    }

    #[test]
    fn missing_export_is_named() {
        let mut want = expected_patch_exports();
        want.retain(|(n, _)| *n != "blackops3patch_activate");
        let p = check_exports(&image_of(&want, &[]), &expected_patch_exports());
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(
            p[0].contains("missing") && p[0].contains("blackops3patch_activate"),
            "{p:?}"
        );
    }

    #[test]
    fn extra_export_is_named() {
        let mut want = expected_proxy_exports();
        want.push(("rust_eh_personality", None));
        let p = check_exports(&image_of(&want, &[]), &expected_proxy_exports());
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].contains("unexpected") && p[0].contains("rust_eh_personality"));
    }

    #[test]
    fn export_names_are_case_sensitive() {
        let mut want = expected_patch_exports();
        want.retain(|(n, _)| *n != "blackops3patch_activate");
        want.push(("BlackOps3Patch_Activate", None));
        let p = check_exports(&image_of(&want, &[]), &expected_patch_exports());
        assert_eq!(p.len(), 2, "{p:?}");
    }

    #[test]
    fn duplicate_export_is_a_problem() {
        let mut want = expected_patch_exports();
        want.push(("blackops3patch_activate", None));
        let p = check_exports(&image_of(&want, &[]), &expected_patch_exports());
        assert!(p.iter().any(|m| m.contains("duplicate")), "{p:?}");
    }

    #[test]
    fn no_export_directory_or_garbage_is_a_problem() {
        let spec = Spec {
            no_export_directory: true,
            no_import_directory: true,
            ..Spec::default()
        };
        let img = build(&spec, Layout::File).bytes;
        assert!(!check_exports(&img, &expected_patch_exports()).is_empty());
        assert!(!check_exports(b"not a PE", &expected_patch_exports()).is_empty());
        assert!(!check_exports(&[], &expected_patch_exports()).is_empty());
    }

    #[test]
    fn forbidden_imports_are_case_insensitive_prefixes() {
        for dll in [
            "libwinpthread-1.dll",
            "LIBSTDC++-6.DLL",
            "libgcc_s_seh-1.dll",
        ] {
            let img = image(&["DllMain"], &["kernel32.dll", dll]);
            let p = check_imports(&img, &FORBIDDEN_DLL_IMPORT_PREFIXES);
            assert_eq!(p.len(), 1, "{dll}: {p:?}");
            assert!(p[0].contains(dll), "{p:?}");
        }
        let img = image(&["DllMain"], &["VCRUNTIME140.dll", "msvcp140_1.dll"]);
        assert_eq!(check_imports(&img, &FORBIDDEN_DLL_IMPORT_PREFIXES).len(), 2);
    }

    #[test]
    fn ordinary_imports_pass() {
        let img = image(
            &["DllMain"],
            &[
                "KERNEL32.dll",
                "msvcrt.dll",
                "ntdll.dll",
                "api-ms-win-core-synch-l1-2-0.dll",
            ],
        );
        assert_eq!(
            check_imports(&img, &FORBIDDEN_DLL_IMPORT_PREFIXES),
            Vec::<String>::new()
        );
        assert_eq!(
            check_imports(&image(&["DllMain"], &[]), &FORBIDDEN_DLL_IMPORT_PREFIXES),
            Vec::<String>::new()
        );
    }

    #[test]
    fn unparseable_image_fails_the_import_check() {
        assert!(!check_imports(b"MZ", &FORBIDDEN_DLL_IMPORT_PREFIXES).is_empty());
    }

    #[test]
    fn marker_must_be_ascii_bytes() {
        let img = with_marker(image(&["DllMain"], &[]));
        assert!(check_contains(&img, b"blackops3patch.dll").is_empty());
        let mut utf16 = image(&["DllMain"], &[]);
        for c in "blackops3patch.dll".encode_utf16() {
            utf16.extend_from_slice(&c.to_le_bytes());
        }
        let p = check_contains(&utf16, b"blackops3patch.dll");
        assert_eq!(p.len(), 1);
        assert!(p[0].contains("blackops3patch.dll"));
        assert!(!check_contains(&[], b"x").is_empty());
    }

    #[test]
    fn file_name_must_be_exact_and_unique_ignoring_case() {
        let n = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(
            check_file_name(&n(&["blackops3patch.dll", "x.pdb"]), "blackops3patch.dll").is_empty()
        );
        assert!(!check_file_name(&n(&["BlackOps3Patch.dll"]), "blackops3patch.dll").is_empty());
        assert!(!check_file_name(&n(&[]), "blackops3patch.dll").is_empty());
        assert_eq!(
            check_file_name(
                &n(&["blackops3patch.dll", "BLACKOPS3PATCH.DLL"]),
                "blackops3patch.dll"
            )
            .len(),
            1
        );
        assert!(!check_file_name(&n(&["Foo.dll"]), "Foo.dll").is_empty());
    }

    #[test]
    fn verify_dll_patch_good_and_bad() {
        let good = image_of(&expected_patch_exports(), &["KERNEL32.dll"]);
        assert_eq!(
            verify_dll(Artifact::Patch, &good, false),
            Vec::<String>::new()
        );
        let bad = image(&contracts::exports::PATCH_EXPORTS, &["libgcc_s_seh-1.dll"]);
        assert_eq!(verify_dll(Artifact::Patch, &bad, false).len(), 2);
    }

    #[test]
    fn verify_dll_proxy_needs_the_marker() {
        let bare = image_of(&expected_proxy_exports(), &["KERNEL32.dll"]);
        assert_eq!(verify_dll(Artifact::Proxy, &bare, false).len(), 1);
        let marked = with_marker(bare);
        assert_eq!(
            verify_dll(Artifact::Proxy, &marked, false),
            Vec::<String>::new()
        );
        let patch = image_of(&expected_patch_exports(), &[]);
        assert!(verify_dll(Artifact::Patch, &patch, false).is_empty());
    }

    #[test]
    fn verify_dll_forbids_vc_runtime_and_mingw_runtime() {
        let img = with_marker(image_of(
            &expected_proxy_exports(),
            &["VCRUNTIME140.dll", "libwinpthread-1.dll"],
        ));
        assert_eq!(verify_dll(Artifact::Proxy, &img, false).len(), 2);
    }

    #[test]
    fn release_dll_with_devdump_marker_fails() {
        let mut marked = image_of(&expected_patch_exports(), &["KERNEL32.dll"]);
        marked.extend_from_slice(b"\0BO3P-DEVDUMP\0");
        let p = verify_dll(Artifact::Patch, &marked, false);
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].contains("BO3P-DEVDUMP") && p[0].contains("never distributed"));
        let mut dev = marked.clone();
        dev.extend_from_slice(b"\0BO3P-HANGDUMP\0");
        assert!(verify_dll(Artifact::Patch, &dev, true).is_empty());
        let bare = image_of(&expected_patch_exports(), &["KERNEL32.dll"]);
        assert_eq!(verify_dll(Artifact::Patch, &bare, true).len(), 2);
        let mut proxy = with_marker(image_of(&expected_proxy_exports(), &["KERNEL32.dll"]));
        proxy.extend_from_slice(b"BO3P-DEVDUMP");
        assert_eq!(verify_dll(Artifact::Proxy, &proxy, true).len(), 1);
    }

    #[test]
    fn release_dll_with_hang_marker_is_a_problem() {
        let mut marked = image_of(&expected_patch_exports(), &["KERNEL32.dll"]);
        marked.extend_from_slice(b"\0BO3P-HANGDUMP\0");
        let p = verify_dll(Artifact::Patch, &marked, false);
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].contains("BO3P-HANGDUMP"));
        let mut both = marked.clone();
        both.extend_from_slice(b"\0BO3P-DEVDUMP\0");
        assert!(verify_dll(Artifact::Patch, &both, true).is_empty());
    }

    #[test]
    fn devdump_dll_without_hang_marker_is_a_problem() {
        let mut dev_only = image_of(&expected_patch_exports(), &["KERNEL32.dll"]);
        dev_only.extend_from_slice(b"\0BO3P-DEVDUMP\0");
        let p = verify_dll(Artifact::Patch, &dev_only, true);
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].contains("BO3P-HANGDUMP"));
    }

    fn installer_image(imports: &[&str], load_config: Option<(u32, u16)>) -> Vec<u8> {
        let spec = Spec {
            imports: imports
                .iter()
                .map(|d| ImportSpec::new(d, &["SomeFunction"]))
                .collect(),
            load_config,
            ..Spec::default()
        };
        build(&spec, Layout::File).bytes
    }

    #[test]
    fn installer_exe_rule() {
        let good = Some((80, INSTALLER_LOAD_FLAGS));
        let ok = installer_image(&["KERNEL32.dll", "USER32.dll"], good);
        assert_eq!(verify_installer_exe(&ok), [""; 0]);
        let bad = installer_image(&["VCRUNTIME140.dll"], good);
        assert_eq!(verify_installer_exe(&bad).len(), 1);
        let split = installer_image(&["KERNEL32.dll", "WebView2Loader.dll"], good);
        assert_eq!(verify_installer_exe(&split).len(), 1);
    }

    #[test]
    fn an_installer_that_could_load_a_dll_from_its_own_folder_is_a_problem() {
        for config in [None, Some((80, 0)), Some((64, INSTALLER_LOAD_FLAGS))] {
            let image = installer_image(&["KERNEL32.dll"], config);
            let p = verify_installer_exe(&image);
            assert_eq!(p.len(), 1, "{config:?}: {p:?}");
            assert!(p[0].contains("0x800"), "{p:?}");
        }
    }

    #[test]
    fn a_build_machine_path_in_an_artifact_is_a_problem() {
        let roots = [
            "/home/me".to_owned(),
            "C:\\Users\\me".to_owned(),
            "/".to_owned(),
        ];
        assert!(check_no_build_paths(b"src/lib.rs /home/mesa /rustc/x", &roots).is_empty());
        let utf8 = check_no_build_paths(b"x/home/me/.cargo/registry/a.rs", &roots);
        assert_eq!(utf8.len(), 1, "{utf8:?}");
        assert!(utf8[0].contains("/home/me"));
        let wide: Vec<u8> = "C:\\Users\\me\\t.pdb"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(check_no_build_paths(&wide, &roots).len(), 1);
        let mixed = check_no_build_paths(b"C:\\Users\\me/x /home/me\\y", &roots);
        assert_eq!(mixed.len(), 2, "{mixed:?}");
    }

    #[test]
    fn artifact_file_names_come_from_contracts() {
        assert_eq!(Artifact::Patch.file_name(), "blackops3patch.dll");
        assert_eq!(Artifact::Proxy.file_name(), "dsound.dll");
    }

    fn elf(names: &[&str]) -> Vec<u8> {
        let mut strings = vec![0u8];
        let mut offsets = Vec::new();
        for n in names {
            offsets.push(u32::try_from(strings.len()).unwrap());
            strings.extend_from_slice(n.as_bytes());
            strings.push(0);
        }
        let table = 0x40 + strings.len();
        let mut image = b"\x7fELF\x02\x01".to_vec();
        image.resize(0x40, 0);
        image[0x28..0x30].copy_from_slice(&(table as u64).to_le_bytes());
        image[0x3A..0x3C].copy_from_slice(&0x40u16.to_le_bytes());
        let count = u16::try_from(names.len()).unwrap();
        image[0x3C..0x3E].copy_from_slice(&count.to_le_bytes());
        image.extend_from_slice(&strings);
        for o in offsets {
            let mut header = [0u8; 0x40];
            header[..4].copy_from_slice(&o.to_le_bytes());
            header[0x18..0x20].copy_from_slice(&0x40u64.to_le_bytes());
            image.extend_from_slice(&header);
        }
        image
    }

    #[test]
    fn a_linux_installer_is_an_elf_without_debug_information() {
        assert!(verify_linux_installer(&elf(&[".text", ".data"])).is_empty());
        let mut mentions = elf(&[".text"]);
        mentions.extend_from_slice(b"\0.debug_info\0");
        assert!(verify_linux_installer(&mentions).is_empty());
        assert!(verify_linux_installer(&elf(&[".text", ".debug_gdb_scripts"])).is_empty());
        let kept = verify_linux_installer(&elf(&[".text", ".debug_line"]));
        assert_eq!(kept, ["still has its debug information"]);
        for bad in [&b"MZ"[..], b"\x7fELF\x02\x01", b""] {
            assert_eq!(verify_linux_installer(bad), ["is not a Linux program"]);
        }
    }

    /// This test's own program is a real one, built with debug information.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_real_program_with_debug_information_is_refused() {
        let own = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        assert_eq!(
            verify_linux_installer(&own),
            ["still has its debug information"]
        );
    }
}
