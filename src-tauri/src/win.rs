//! Kleine Windows-Helfer: Bildschirme, laufendes Spiel, freier Platz, geschützter Speicher.
use anyhow::{anyhow, Result};
use serde::Serialize;
use std::path::Path;
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::{CloseHandle, LocalFree, HLOCAL, HWND};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow};

#[derive(Clone, Debug, Serialize)]
pub struct Monitor {
    pub index: u32,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub handle: u64,
}

/// Bildschirme der ersten Grafikkarte, in derselben Reihenfolge wie FFmpegs ddagrab.
pub fn monitors() -> Vec<Monitor> {
    let mut out = vec![];
    unsafe {
        let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() else { return out };
        let Ok(a) = f.EnumAdapters1(0) else { return out };
        let mut i = 0;
        while let Ok(o) = a.EnumOutputs(i) {
            if let Ok(d) = o.GetDesc() {
                let r = d.DesktopCoordinates;
                out.push(Monitor { index: i, x: r.left, y: r.top, width: (r.right - r.left) as u32, height: (r.bottom - r.top) as u32, handle: d.Monitor.0 as u64 });
            }
            i += 1;
        }
    }
    out
}

fn is_game(name: &str) -> bool {
    let n = name.to_lowercase();
    n.contains("fivem") && n.contains("gtaprocess")
}

pub fn game_running() -> bool {
    unsafe {
        let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = false;
        let mut ok = Process32FirstW(s, &mut e).is_ok();
        while ok && !found {
            let len = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
            found = is_game(&String::from_utf16_lossy(&e.szExeFile[..len]));
            ok = Process32NextW(s, &mut e).is_ok();
        }
        let _ = CloseHandle(s);
        found
    }
}

pub fn front_window() -> isize {
    unsafe { GetForegroundWindow().0 as isize }
}

pub fn to_front(hwnd: isize) {
    unsafe {
        let _ = SetForegroundWindow(HWND(hwnd as *mut _));
    }
}

pub fn game_in_front() -> bool {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_FORMAT(0), PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(p);
        ok && is_game(String::from_utf16_lossy(&buf[..len as usize]).rsplit('\\').next().unwrap_or(""))
    }
}

pub fn free_bytes(dir: &Path) -> u64 {
    let mut free = 0u64;
    unsafe {
        match GetDiskFreeSpaceExW(&HSTRING::from(dir), Some(&mut free), None, None) {
            Ok(_) => free,
            Err(_) => u64::MAX,
        }
    }
}

fn dpapi(data: &[u8], protect: bool) -> Result<Vec<u8>> {
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        if protect {
            CryptProtectData(&input, None, None, None, None, 0, &mut out)
        } else {
            CryptUnprotectData(&input, None, None, None, None, 0, &mut out)
        }
        .map_err(|e| anyhow!("Windows-Tresor: {e}"))?;
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(out.pbData as *mut _)));
        Ok(v)
    }
}

pub fn protect(data: &[u8]) -> Result<Vec<u8>> {
    dpapi(data, true)
}

pub fn unprotect(data: &[u8]) -> Result<Vec<u8>> {
    dpapi(data, false)
}
