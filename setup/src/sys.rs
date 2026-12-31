//! Alles, was Windows direkt betrifft: Dateien, Verknüpfungen, Registry.
use crate::{EXE, NAME, UNINST, VERSION};
use std::fs;
use std::io::ErrorKind;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use windows::core::{Interface, GUID, HSTRING, PWSTR};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_LocalAppData, FOLDERID_Programs, FOLDERID_RoamingAppData, IShellLinkW, SHGetKnownFolderPath, ShellLink, KF_FLAG_DEFAULT,
};
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
use winreg::RegKey;

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\SlowedReverbStudio";
const NO_WINDOW: u32 = 0x0800_0000;

pub enum Fail {
    Running,
    Denied(PathBuf),
    Other(String),
}

fn known(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let p: PWSTR = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None::<HANDLE>).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

/// Nur anlegen, nie vorhandene Einstellungen überschreiben.
pub fn first_settings(json: &str) {
    if let Some(d) = known(&FOLDERID_RoamingAppData).map(|d| d.join("SlowedReverbStudio")) {
        let f = d.join("settings.json");
        if !f.exists() && fs::create_dir_all(&d).is_ok() {
            let _ = fs::write(f, json);
        }
    }
}

pub fn default_dir() -> PathBuf {
    known(&FOLDERID_LocalAppData).unwrap_or_else(|| PathBuf::from(r"C:\")).join("Programs").join(NAME)
}

pub fn installed_dir() -> Option<PathBuf> {
    let k = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(KEY, KEY_READ).ok()?;
    let d: String = k.get_value("InstallLocation").ok()?;
    let d = PathBuf::from(d);
    d.join(EXE).exists().then_some(d)
}

fn links() -> [Option<PathBuf>; 2] {
    let f = |id| known(id).map(|d| d.join(format!("{NAME}.lnk")));
    [f(&FOLDERID_Desktop), f(&FOLDERID_Programs)]
}

fn shortcut(lnk: &Path, target: &Path) -> windows::core::Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&HSTRING::from(target.as_os_str()))?;
        if let Some(d) = target.parent() {
            l.SetWorkingDirectory(&HSTRING::from(d.as_os_str()))?;
        }
        l.SetIconLocation(&HSTRING::from(target.as_os_str()), 0)?;
        l.SetDescription(&HSTRING::from(NAME))?;
        l.cast::<IPersistFile>()?.Save(&HSTRING::from(lnk.as_os_str()), true)
    }
}

/// Erst daneben schreiben, dann austauschen: Ein Abbruch hinterlässt nie eine halbe Datei.
fn put(path: &Path, data: &[u8]) -> Result<(), Fail> {
    let new = path.with_extension("new");
    let conv = |e: std::io::Error| match e.kind() {
        ErrorKind::PermissionDenied => Fail::Denied(path.parent().unwrap_or(path).into()),
        _ => Fail::Other(e.to_string()),
    };
    fs::write(&new, data).map_err(conv)?;
    if let Err(e) = fs::rename(&new, path) {
        let _ = fs::remove_file(&new);
        return Err(if path.exists() { Fail::Running } else { Fail::Other(e.to_string()) });
    }
    Ok(())
}

pub fn install(dir: &Path, app: &[u8], stub: &[u8], desk: bool, menu: bool) -> Result<(), Fail> {
    fs::create_dir_all(dir).map_err(|e| match e.kind() {
        ErrorKind::PermissionDenied => Fail::Denied(dir.into()),
        _ => Fail::Other(e.to_string()),
    })?;
    let exe = dir.join(EXE);
    put(&exe, app)?;
    put(&dir.join(UNINST), stub)?;
    let mut warn = None;
    for (lnk, on) in links().into_iter().zip([desk, menu]) {
        if let (Some(l), true) = (lnk, on) {
            if let Err(e) = shortcut(&l, &exe) {
                warn = Some(e.to_string());
            }
        }
    }
    let reg = || -> std::io::Result<()> {
        let (k, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(KEY)?;
        let un = format!("\"{}\"", dir.join(UNINST).display());
        k.set_value("DisplayName", &NAME)?;
        k.set_value("DisplayVersion", &VERSION)?;
        k.set_value("Publisher", &"tauro_sonrix, sorito_kun")?;
        k.set_value("URLInfoAbout", &crate::ui::CHANNEL)?;
        k.set_value("DisplayIcon", &exe.display().to_string())?;
        k.set_value("InstallLocation", &dir.display().to_string())?;
        k.set_value("UninstallString", &un)?;
        k.set_value("QuietUninstallString", &format!("{un} /S"))?;
        k.set_value("EstimatedSize", &(((app.len() + stub.len()) / 1024) as u32))?;
        k.set_value("NoModify", &1u32)?;
        k.set_value("NoRepair", &1u32)?;
        Ok(())
    };
    reg().map_err(|e| Fail::Other(e.to_string()))?;
    warn.map_or(Ok(()), |w| Err(Fail::Other(w)))
}

/// Entfernt nur Dateien, die der Installer selbst angelegt hat.
pub fn uninstall(dir: &Path, settings: bool) -> Result<(), Fail> {
    let gone = |p: &Path| {
        // Das aufrufende Uninstall.exe braucht einen Moment, bis es beendet ist
        for _ in 0..25 {
            match fs::remove_file(p) {
                Ok(()) => return true,
                Err(e) if e.kind() == ErrorKind::NotFound => return true,
                Err(_) => std::thread::sleep(Duration::from_millis(80)),
            }
        }
        false
    };
    if !gone(&dir.join(EXE)) {
        return Err(Fail::Running);
    }
    let left = !gone(&dir.join(UNINST));
    for l in links().into_iter().flatten() {
        let _ = fs::remove_file(l);
    }
    // Nur wenn der Ordner leer ist
    let _ = fs::remove_dir(dir);
    let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(KEY);
    if settings {
        if let Some(d) = known(&FOLDERID_RoamingAppData).map(|d| d.join("SlowedReverbStudio")) {
            let _ = fs::remove_file(d.join("settings.json"));
            let _ = fs::remove_dir(d);
        }
    }
    if left {
        return Err(Fail::Other(format!("{}", dir.join(UNINST).display())));
    }
    Ok(())
}

/// Eine laufende EXE kann sich nicht selbst löschen, deshalb arbeitet eine Kopie in %TEMP%.
pub fn relaunch(me: &Path, silent: bool) {
    let tmp = std::env::temp_dir().join(format!("SRS-Uninstall-{}.exe", std::process::id()));
    if fs::copy(me, &tmp).is_err() {
        return;
    }
    let mut c = Command::new(&tmp);
    c.arg("/uninstall").arg(me.parent().unwrap_or(me));
    if silent {
        c.arg("/S");
    }
    let _ = c.current_dir(std::env::temp_dir()).spawn();
}

pub fn remove_self(me: &Path) {
    let ours = me.file_name().is_some_and(|n| n.to_string_lossy().starts_with("SRS-Uninstall-"));
    if ours {
        let _ = Command::new("cmd.exe")
            .raw_arg(format!("/D /C ping -n 3 127.0.0.1 >nul & del /f /q \"{}\"", me.display()))
            .creation_flags(NO_WINDOW)
            .spawn();
    }
}
