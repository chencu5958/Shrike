//! The static check on a module DLL, before Windows maps it into the game's
//! process.
//!
//! [`audit_pe`] reads the PE by hand (nothing of the file is executed or
//! loaded) and refuses: anything that is not a 64-bit PE32+ DLL, a managed
//! image, TLS callbacks, a section that is both writable and executable, and
//! any import (normal or delay-loaded) of an API a module has no business
//! calling — see [`blocked_import`]. An import table Core cannot read
//! refuses the module too. This is a heuristic barrier, not a sandbox: a DLL
//! that passes still runs in the game's own process with the game's rights.

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?))
}

/// A NUL-terminated string at `o` (at most 256 bytes).
fn cstr_at(b: &[u8], o: usize) -> Option<String> {
    let rest = b.get(o..)?;
    let end = rest.iter().take(256).position(|&c| c == 0)?;
    std::str::from_utf8(&rest[..end]).ok().map(str::to_string)
}

/// Why an imported API is refused: the category, or `None` for a normal one.
fn blocked_import(name: &str) -> Option<&'static str> {
    let groups: &[(&'static str, &[&str])] = &[
        (
            "process injection",
            &[
                "OpenProcess",
                "NtOpenProcess",
                "ReadProcessMemory",
                "NtReadVirtualMemory",
                "WriteProcessMemory",
                "NtWriteVirtualMemory",
                "VirtualAllocEx",
                "VirtualAllocExNuma",
                "VirtualProtectEx",
                "VirtualFreeEx",
                "CreateRemoteThread",
                "CreateRemoteThreadEx",
                "NtCreateThreadEx",
                "RtlCreateUserThread",
                "QueueUserAPC",
                "SetThreadContext",
                "GetThreadContext",
                "Wow64SetThreadContext",
                "SuspendThread",
                "NtSuspendProcess",
                "NtResumeProcess",
                "DuplicateHandle",
                "DebugActiveProcess",
                "SetThreadToken",
                "ImpersonateLoggedOnUser",
            ],
        ),
        (
            "input hooking",
            &[
                "SetWindowsHookExA",
                "SetWindowsHookExW",
                "BlockInput",
                "SendInput",
                "keybd_event",
                "mouse_event",
                "GetAsyncKeyState",
                "GetKeyState",
                "GetKeyboardState",
                "SetKeyboardState",
                "FindWindowA",
                "FindWindowW",
                "FindWindowExA",
                "FindWindowExW",
                "EnumWindows",
                "SetForegroundWindow",
                "SwitchDesktop",
                "OpenInputDesktop",
            ],
        ),
        (
            "network access",
            &[
                "WinHttpOpen",
                "WinHttpConnect",
                "WinHttpOpenRequest",
                "WinHttpSendRequest",
                "WinHttpReceiveResponse",
                "WinHttpReadData",
                "WinHttpWriteData",
                "InternetOpenA",
                "InternetOpenW",
                "InternetOpenUrlA",
                "InternetOpenUrlW",
                "InternetConnectA",
                "InternetConnectW",
                "HttpOpenRequestA",
                "HttpOpenRequestW",
                "HttpSendRequestA",
                "HttpSendRequestW",
                "URLDownloadToFileA",
                "URLDownloadToFileW",
                "URLDownloadToCacheFileA",
                "URLDownloadToCacheFileW",
                "WSAStartup",
                "WSASocketA",
                "WSASocketW",
                "socket",
                "connect",
                "send",
                "sendto",
                "recv",
                "recvfrom",
                "getaddrinfo",
                "gethostbyname",
                "DnsQuery_A",
                "DnsQuery_W",
            ],
        ),
        (
            "starting processes",
            &[
                "CreateProcessA",
                "CreateProcessW",
                "CreateProcessAsUserA",
                "CreateProcessAsUserW",
                "WinExec",
                "ShellExecuteA",
                "ShellExecuteW",
                "ShellExecuteExA",
                "ShellExecuteExW",
                "system",
                "_wsystem",
                "popen",
                "_popen",
            ],
        ),
        (
            "loading other libraries",
            &[
                "LoadLibraryExA",
                "LoadLibraryExW",
                "LoadPackagedLibrary",
                "LdrLoadDll",
                "LdrGetProcedureAddress",
                "SetDllDirectoryA",
                "SetDllDirectoryW",
                "AddDllDirectory",
            ],
        ),
        (
            "registry writes",
            &[
                "RegSetValueA",
                "RegSetValueW",
                "RegSetValueExA",
                "RegSetValueExW",
                "RegSetKeyValueA",
                "RegSetKeyValueW",
                "RegCreateKeyA",
                "RegCreateKeyW",
                "RegCreateKeyExA",
                "RegCreateKeyExW",
                "RegDeleteKeyA",
                "RegDeleteKeyW",
                "RegDeleteKeyExA",
                "RegDeleteKeyExW",
                "RegDeleteTreeA",
                "RegDeleteTreeW",
                "RegDeleteValueA",
                "RegDeleteValueW",
                "RegOpenKeyExA",
                "RegOpenKeyExW",
                "RegQueryValueExA",
                "RegQueryValueExW",
                "SHSetValueA",
                "SHSetValueW",
            ],
        ),
        (
            "deleting or moving files",
            &[
                "DeleteFileA",
                "DeleteFileW",
                "MoveFileA",
                "MoveFileW",
                "MoveFileExA",
                "MoveFileExW",
                "CopyFileA",
                "CopyFileW",
                "CopyFileExA",
                "CopyFileExW",
                "CreateDirectoryA",
                "CreateDirectoryW",
                "RemoveDirectoryA",
                "RemoveDirectoryW",
                "SetFileAttributesA",
                "SetFileAttributesW",
            ],
        ),
    ];
    for (why, names) in groups {
        if names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            return Some(why);
        }
    }
    None
}

/// The static check on the DLL itself, before Windows maps it into the
/// process: a 64-bit PE32+ DLL with no TLS callbacks, no writable and
/// executable section, and no import from [`blocked_import`]. The import
/// tables are read by hand: a table Core cannot read refuses the module.
pub fn audit_pe(data: &[u8]) -> Result<(), String> {
    if data.get(0..2) != Some(b"MZ") {
        return Err("not a PE file".to_string());
    }
    let pe = u32_at(data, 0x3c).ok_or("truncated PE header")? as usize;
    if data.get(pe..pe + 4) != Some(b"PE\0\0") {
        return Err("not a PE file".to_string());
    }
    let coff = pe + 4;
    let machine = u16_at(data, coff).ok_or("truncated PE header")?;
    let sections = u16_at(data, coff + 2).ok_or("truncated PE header")? as usize;
    let opt_size = u16_at(data, coff + 16).ok_or("truncated PE header")? as usize;
    let characteristics = u16_at(data, coff + 18).ok_or("truncated PE header")?;
    if machine != 0x8664 {
        return Err(format!("not a 64-bit DLL (machine 0x{machine:04x})"));
    }
    if characteristics & 0x2002 != 0x2002 {
        return Err("not a DLL".to_string());
    }
    let opt = coff + 20;
    if data.get(opt) != Some(&0x0b) || data.get(opt + 1) != Some(&0x02) {
        return Err("not a PE32+ image".to_string());
    }
    let num_dirs = u32_at(data, opt + 108)
        .ok_or("truncated optional header")?
        .min(16) as usize;
    let dirs = opt + 112;
    let dir = |i: usize| -> Option<(u32, u32)> {
        if i >= num_dirs || dirs + (i + 1) * 8 > opt + opt_size {
            return None;
        }
        Some((
            u32_at(data, dirs + i * 8)?,
            u32_at(data, dirs + i * 8 + 4)?,
        ))
    };
    if dir(14).is_some_and(|(rva, _)| rva != 0) {
        return Err("is a managed (.NET) image".to_string());
    }
    // Section table: RVA -> file offset, and no section that is both
    // writable and executable.
    let table = opt + opt_size;
    let mut secs: Vec<(u32, u32, u32)> = Vec::new();
    for i in 0..sections {
        let s = table + i * 40;
        let vsize = u32_at(data, s + 8).ok_or("truncated section table")?;
        let vaddr = u32_at(data, s + 12).ok_or("truncated section table")?;
        let raw_size = u32_at(data, s + 16).ok_or("truncated section table")?;
        let raw_ptr = u32_at(data, s + 20).ok_or("truncated section table")?;
        let chars = u32_at(data, s + 36).ok_or("truncated section table")?;
        if chars & 0x8000_0000 != 0 && chars & 0x2000_0000 != 0 {
            return Err("has a writable and executable section".to_string());
        }
        secs.push((vaddr, vsize.max(raw_size), raw_ptr));
    }
    let off_of = |rva: u32| -> Option<usize> {
        let rva = rva as usize;
        if rva < 0x1000 {
            return (rva < data.len()).then_some(rva);
        }
        for &(vaddr, size, raw_ptr) in &secs {
            let v = vaddr as usize;
            if rva >= v && rva < v.saturating_add(size as usize) {
                let off = raw_ptr as usize + (rva - v);
                return (off < data.len()).then_some(off);
            }
        }
        None
    };
    // A TLS directory is fine (every Rust DLL has thread-local data and the
    // linker leaves an (empty) callback array behind); an actual callback in
    // it is not: that code would run before the module's entry point.
    if let Some((rva, size)) = dir(9) {
        if rva != 0 && size != 0 {
            let off = off_of(rva).ok_or("TLS directory is outside the file")?;
            let array = u64_at(data, off + 24).ok_or("truncated TLS directory")?;
            if array != 0 {
                let base = u64_at(data, opt + 24).ok_or("truncated optional header")?;
                let rva = array
                    .checked_sub(base)
                    .and_then(|rva| u32::try_from(rva).ok())
                    .ok_or("has TLS callbacks")?;
                let o = off_of(rva).ok_or("has TLS callbacks")?;
                for _ in 0..16 {
                    let entry = u64_at(data, o).ok_or("has TLS callbacks")?;
                    if entry == 0 {
                        break;
                    }
                    return Err("has TLS callbacks".to_string());
                }
            }
        }
    }
    // Import name table entries are RVAs to IMAGE_IMPORT_BY_NAME (a two-byte
    // hint, then the name); the high bit marks an import by ordinal.
    let check_thunks = |rva: u32, dll: &str, delay: bool| -> Result<(), String> {
        let what = if delay {
            "delay import table"
        } else {
            "import table"
        };
        let mut t = off_of(rva).ok_or_else(|| format!("{what} is outside the file"))?;
        for _ in 0..8192 {
            let v = u64_at(data, t).ok_or_else(|| format!("truncated {what}"))?;
            if v == 0 {
                return Ok(());
            }
            if v & (1 << 63) == 0 {
                let name = u32::try_from(v & 0x7fff_ffff)
                    .ok()
                    .and_then(&off_of)
                    .and_then(|o| o.checked_add(2))
                    .and_then(|o| cstr_at(data, o))
                    .ok_or_else(|| format!("malformed {what}"))?;
                if let Some(why) = blocked_import(&name) {
                    let how = if delay { "delay-loads" } else { "imports" };
                    return Err(format!("{how} {name} from {dll} ({why})"));
                }
            }
            t += 8;
        }
        Err(format!("{what} is too long"))
    };
    if let Some((rva, _)) = dir(1) {
        if rva != 0 {
            let mut off = off_of(rva).ok_or("import table is outside the file")?;
            for _ in 0..512 {
                if off + 20 > data.len() {
                    return Err("truncated import table".to_string());
                }
                let lookup = u32_at(data, off).unwrap_or(0);
                let name_rva = u32_at(data, off + 12).unwrap_or(0);
                let addresses = u32_at(data, off + 16).unwrap_or(0);
                if lookup == 0 && name_rva == 0 && addresses == 0 {
                    break;
                }
                let dll = off_of(name_rva)
                    .and_then(|o| cstr_at(data, o))
                    .ok_or("malformed import table")?;
                let thunks = if lookup != 0 { lookup } else { addresses };
                check_thunks(thunks, &dll, false)?;
                off += 20;
            }
        }
    }
    if let Some((rva, _)) = dir(13) {
        if rva != 0 {
            let mut off = off_of(rva).ok_or("delay import table is outside the file")?;
            for _ in 0..512 {
                if off + 32 > data.len() {
                    return Err("truncated delay import table".to_string());
                }
                let attrs = u32_at(data, off).unwrap_or(0);
                let name_rva = u32_at(data, off + 4).unwrap_or(0);
                let addresses = u32_at(data, off + 12).unwrap_or(0);
                let names = u32_at(data, off + 16).unwrap_or(0);
                if attrs == 0 && name_rva == 0 && addresses == 0 && names == 0 {
                    break;
                }
                if attrs & 1 == 0 {
                    return Err("has a delay import table Core cannot read".to_string());
                }
                let dll = off_of(name_rva)
                    .and_then(|o| cstr_at(data, o))
                    .ok_or("malformed delay import table")?;
                let thunks = if names != 0 { names } else { addresses };
                check_thunks(thunks, &dll, true)?;
                off += 32;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECTION_RVA: usize = 0x1000;
    const SECTION_RAW: usize = 0x400;

    fn set_dir(d: &mut [u8], dirs: usize, i: usize, rva: u32, size: u32) {
        d[dirs + i * 8..dirs + i * 8 + 4].copy_from_slice(&rva.to_le_bytes());
        d[dirs + i * 8 + 4..dirs + i * 8 + 8].copy_from_slice(&size.to_le_bytes());
    }

    /// A minimal PE32+ DLL with the given imports (library -> functions) and
    /// no real code. `tls` sets a TLS directory, `wx` makes the section
    /// writable and executable.
    fn pe(imports: &[(&str, &[&str])], tls: bool, wx: bool) -> Vec<u8> {
        let mut d = vec![0u8; SECTION_RAW + 0x400];
        d[0..2].copy_from_slice(b"MZ");
        d[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        d[0x40..0x44].copy_from_slice(b"PE\0\0");
        let coff = 0x44;
        d[coff..coff + 2].copy_from_slice(&0x8664u16.to_le_bytes());
        d[coff + 2..coff + 4].copy_from_slice(&1u16.to_le_bytes());
        d[coff + 16..coff + 18].copy_from_slice(&240u16.to_le_bytes());
        d[coff + 18..coff + 20].copy_from_slice(&0x2022u16.to_le_bytes());
        let opt = coff + 20;
        d[opt] = 0x0b;
        d[opt + 1] = 0x02;
        d[opt + 108..opt + 112].copy_from_slice(&16u32.to_le_bytes());
        let dirs = opt + 112;
        if tls {
            // TLS directory at +0x2c0, its callback array at +0x300 (one entry).
            set_dir(&mut d, dirs, 9, (SECTION_RVA + 0x2c0) as u32, 40);
            let array_va = (SECTION_RVA + 0x300) as u64;
            d[SECTION_RAW + 0x2c0 + 24..SECTION_RAW + 0x2c0 + 32]
                .copy_from_slice(&array_va.to_le_bytes());
            d[SECTION_RAW + 0x300..SECTION_RAW + 0x308]
                .copy_from_slice(&0x1000u64.to_le_bytes());
        }
        let table = opt + 240;
        d[table..table + 6].copy_from_slice(b".rdata");
        d[table + 8..table + 12].copy_from_slice(&0x400u32.to_le_bytes());
        d[table + 12..table + 16].copy_from_slice(&(SECTION_RVA as u32).to_le_bytes());
        d[table + 16..table + 20].copy_from_slice(&0x400u32.to_le_bytes());
        d[table + 20..table + 24].copy_from_slice(&(SECTION_RAW as u32).to_le_bytes());
        let chars: u32 = 0x4000_0040 | if wx { 0xa000_0000 } else { 0 };
        d[table + 36..table + 40].copy_from_slice(&chars.to_le_bytes());

        let rva = |at: usize| (at - SECTION_RAW + SECTION_RVA) as u32;
        let mut at = SECTION_RAW;
        let desc_at = at;
        at += (imports.len() + 1) * 20;
        let mut descs = Vec::new();
        for (dll, funcs) in imports {
            let name_rva = rva(at);
            d[at..at + dll.len()].copy_from_slice(dll.as_bytes());
            d[at + dll.len()] = 0;
            at += (dll.len() + 8) & !7;
            let ilt_rva = rva(at);
            at += (funcs.len() + 1) * 8;
            let mut entries = Vec::new();
            for f in funcs.iter() {
                entries.push(rva(at));
                d[at + 2..at + 2 + f.len()].copy_from_slice(f.as_bytes());
                d[at + 2 + f.len()] = 0;
                at += (f.len() + 3 + 7) & !7;
            }
            descs.push((ilt_rva, name_rva, ilt_rva, entries));
        }
        let mut o = desc_at;
        for (ilt, name, iat, entries) in &descs {
            d[o..o + 4].copy_from_slice(&ilt.to_le_bytes());
            d[o + 12..o + 16].copy_from_slice(&name.to_le_bytes());
            d[o + 16..o + 20].copy_from_slice(&iat.to_le_bytes());
            o += 20;
            let mut t = SECTION_RAW + (*ilt as usize - SECTION_RVA);
            for e in entries {
                d[t..t + 8].copy_from_slice(&(*e as u64).to_le_bytes());
                t += 8;
            }
        }
        if !imports.is_empty() {
            set_dir(&mut d, dirs, 1, SECTION_RVA as u32, (imports.len() * 20) as u32);
        }
        d
    }

    #[test]
    fn pe_audit_accepts_a_plain_dll() {
        let d = pe(&[("KERNEL32.dll", &["GetTickCount", "HeapAlloc"])], false, false);
        assert_eq!(audit_pe(&d), Ok(()));
        assert_eq!(audit_pe(&pe(&[], false, false)), Ok(()));
    }

    #[test]
    fn pe_audit_refuses() {
        let d = pe(&[("KERNEL32.dll", &["GetTickCount", "WriteProcessMemory"])], false, false);
        let e = audit_pe(&d).unwrap_err();
        assert!(
            e.contains("WriteProcessMemory") && e.contains("KERNEL32.dll") && e.contains("process injection"),
            "{e}"
        );
        let e = audit_pe(&pe(&[("WS2_32.dll", &["socket"])], false, false)).unwrap_err();
        assert!(e.contains("socket") && e.contains("network"), "{e}");
        let e = audit_pe(&pe(&[("KERNEL32.dll", &["LoadLibraryExW"])], false, false)).unwrap_err();
        assert!(e.contains("LoadLibraryExW") && e.contains("libraries"), "{e}");
        let e = audit_pe(&pe(&[("KERNEL32.dll", &["GetTickCount"])], true, false)).unwrap_err();
        assert!(e.contains("TLS"), "{e}");
        let e = audit_pe(&pe(&[("KERNEL32.dll", &["GetTickCount"])], false, true)).unwrap_err();
        assert!(e.contains("executable"), "{e}");
        let mut d = pe(&[("KERNEL32.dll", &["GetTickCount"])], false, false);
        d[0x44] = 0x4c;
        d[0x45] = 0x01;
        assert!(audit_pe(&d).unwrap_err().contains("64-bit"));
        assert!(audit_pe(b"MZ").is_err());
        assert!(audit_pe(&[]).is_err());
    }
}
