//! Was auf Mac, Windows und Linux verschieden ist: wohin Solid JAK gehört, ob es läuft, wie man es
//! beendet, und wie es ins Startmenü kommt.

use std::path::{Path, PathBuf};
use std::process::Command;

pub type Res<T> = Result<T, String>;

pub use here::*;

/// Führt ein Programm aus und gibt zurück, was es schreibt (unter Windows ohne schwarzes Fenster).
pub fn output(program: &str, args: &[&str]) -> Option<String> {
    let o = quiet(Command::new(program).args(args)).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn quiet(c: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

#[cfg_attr(windows, allow(dead_code))]
fn parse_df(text: &str) -> Option<u64> {
    text.lines().nth(1)?.split_whitespace().nth(3)?.parse::<u64>().ok().map(|k| k * 1024)
}

/// Läuft das Programm mit dieser Nummer noch? Beendet, aber noch nicht abgeholt (Z), zählt als zu.
#[cfg(unix)]
pub fn alive(pid: u32) -> bool {
    output("ps", &["-p", &pid.to_string(), "-o", "stat="]).is_some_and(|s| !s.trim().is_empty() && !s.trim().starts_with('Z'))
}

#[cfg(unix)]
pub fn free_bytes(dir: &Path) -> Option<u64> {
    parse_df(&output("df", &["-k", "-P", &dir.to_string_lossy()])?)
}

#[cfg(target_os = "macos")]
mod here {
    use super::*;

    pub const APP: &str = "Solid JAK.app";
    pub const STAGE: &str = "Solid JAK (wird installiert).app";
    pub const ASIDE: &str = "Solid JAK (alte Version).app";
    /// Das Programm darin.
    pub const EXE: &str = "Contents/MacOS/SolidJAK";
    pub const COMPUTER: &str = "Mac";
    const BUNDLE_ID: &str = "de.jak.solidjak";

    pub fn home() -> Option<PathBuf> {
        std::env::var_os("HOME").filter(|v| !v.is_empty()).map(PathBuf::from)
    }

    /// Für alle Benutzer, und das eigene „Programme“.
    pub fn programs(home: &Path) -> (PathBuf, PathBuf) {
        (PathBuf::from("/Applications"), home.join("Applications"))
    }

    /// Einstellungen des Fensters und eigene Werkzeuge und Vorlagen. Im Ordner „SolidCraft“ liegen
    /// auch ungespeicherte Konstruktionen, darum nur dieser Teil.
    pub fn settings(home: &Path) -> Vec<PathBuf> {
        let support = home.join("Library/Application Support");
        vec![support.join("Solid-JAK"), support.join("SolidCraft/solidjak")]
    }

    pub fn running(exe: &Path) -> bool {
        // macOS nennt unter „comm“ den ganzen Pfad; „args“ beginnt überall damit.
        let lines = |what: &str| output("ps", &["-axo", what]).unwrap_or_default();
        let path = exe.to_string_lossy();
        lines("comm=").lines().any(|l| l.trim() == path) || lines("args=").lines().any(|l| l.trim().strip_prefix(&*path).is_some_and(|r| r.is_empty() || r.starts_with(' ')))
    }

    pub fn ask_to_quit(_exe: &Path) {
        // Nicht warten: solange Solid JAK nach dem Speichern fragt, antwortet das Skript nicht.
        let _ = Command::new("osascript").args(["-e", &format!("tell application id \"{BUNDLE_ID}\" to quit")]).spawn();
    }

    /// Passt der Rechner?
    pub fn fits() -> (bool, String) {
        let version = output("sw_vers", &["-productVersion"]).unwrap_or_default();
        // Unter Rosetta meldet uname „x86_64“, der Chip ist trotzdem von Apple.
        let apple = output("uname", &["-m"]).is_some_and(|m| m == "arm64") || output("sysctl", &["-n", "hw.optional.arm64"]).is_some_and(|v| v == "1");
        judge(apple, &version)
    }

    pub fn judge(apple: bool, version: &str) -> (bool, String) {
        let major = version.split('.').next().and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
        match (apple, major >= 11) {
            (true, true) => (true, format!("Apple-Chip, macOS {version}.")),
            (false, _) => (false, "Solid JAK braucht einen Mac mit Apple-Chip (M1 oder neuer).".into()),
            (true, false) => (false, format!("Solid JAK braucht macOS 11 oder neuer, hier läuft {version}.")),
        }
    }

    /// Finder und Dock lesen Symbol und Version neu.
    pub fn integrate(app: &Path, _home: &Path, _version: &str) -> Res<()> {
        let _ = Command::new("touch").arg(app).status();
        Ok(())
    }

    pub fn forget(_home: &Path) {}

    pub fn start(app: &Path) {
        let _ = Command::new("open").arg(app).status();
    }

    pub fn show(app: &Path) {
        let _ = Command::new("open").arg("-R").arg(app).status();
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn a_mac_needs_an_apple_chip_and_macos_11() {
            assert_eq!(super::judge(true, "26.1"), (true, "Apple-Chip, macOS 26.1.".into()));
            assert!(!super::judge(true, "10.15.7").0 && !super::judge(false, "26.0").0);
        }
    }
}

#[cfg(target_os = "linux")]
mod here {
    use super::*;

    pub const APP: &str = "solid-jak";
    pub const STAGE: &str = "solid-jak.wird-installiert";
    pub const ASIDE: &str = "solid-jak.alte-version";
    pub const EXE: &str = "SolidJAK";
    pub const COMPUTER: &str = "Rechner";
    /// Wie das Fenster heißt (`jak_update::WINDOW_ID`): so finden Leiste und Startmenü zusammen.
    const ID: &str = "de.jak.solidjak";
    /// So neu muss die Grundbibliothek des Systems (glibc) sein: Ubuntu 22.04, Debian 12, Fedora 36.
    const GLIBC: (u32, u32) = (2, 35);

    pub fn home() -> Option<PathBuf> {
        std::env::var_os("HOME").filter(|v| !v.is_empty()).map(PathBuf::from)
    }

    fn data(home: &Path) -> PathBuf {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute() && !cfg!(test)).unwrap_or_else(|| home.join(".local/share"))
    }

    /// Nur im eigenen Bereich, das braucht keinen Administrator.
    pub fn programs(home: &Path) -> (PathBuf, PathBuf) {
        (home.join(".local/lib"), home.join(".local/lib"))
    }

    pub fn settings(home: &Path) -> Vec<PathBuf> {
        vec![data(home).join("solidjak"), data(home).join("solidcraft/solidjak")]
    }

    fn pids(exe: &Path) -> Vec<u32> {
        let exe = exe.canonicalize().unwrap_or_else(|_| exe.to_path_buf());
        let Ok(list) = std::fs::read_dir("/proc") else { return vec![] };
        list.flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).filter(|p| std::fs::read_link(format!("/proc/{p}/exe")).is_ok_and(|x| x == exe)).collect()
    }

    pub fn running(exe: &Path) -> bool {
        !pids(exe).is_empty()
    }

    /// Das Fenster schließt sich; Ungespeichertes bleibt zur Wiederherstellung.
    pub fn ask_to_quit(exe: &Path) {
        for p in pids(exe) {
            let _ = Command::new("kill").args(["-TERM", &p.to_string()]).status();
        }
    }

    pub fn fits() -> (bool, String) {
        let name = std::fs::read_to_string("/etc/os-release").ok().and_then(|t| t.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|n| n.trim_matches('"').to_string()))).unwrap_or_else(|| "Linux".into());
        judge(std::env::consts::ARCH, &output("getconf", &["GNU_LIBC_VERSION"]).unwrap_or_default(), &name)
    }

    pub fn judge(arch: &str, glibc: &str, name: &str) -> (bool, String) {
        let mut v = glibc.trim_start_matches("glibc").trim().split('.').map(|n| n.parse::<u32>().unwrap_or(0));
        let v = (v.next().unwrap_or(0), v.next().unwrap_or(0));
        if arch != "x86_64" {
            (false, "Solid JAK braucht einen Rechner mit Intel- oder AMD-Prozessor (64 Bit).".into())
        } else if v < GLIBC {
            (false, format!("{name} ist zu alt. Es läuft ab Ubuntu 22.04, Linux Mint 21, Debian 12 und Fedora 36."))
        } else {
            (true, format!("{name}, 64 Bit."))
        }
    }

    fn entry(home: &Path) -> PathBuf {
        data(home).join(format!("applications/{ID}.desktop"))
    }

    fn icon(home: &Path) -> PathBuf {
        data(home).join(format!("icons/hicolor/512x512/apps/{ID}.png"))
    }

    /// Ein Eintrag im Startmenü, einer zum Entfernen, und das Symbol.
    pub fn integrate(app: &Path, home: &Path, _version: &str) -> Res<()> {
        let quoted = |p: PathBuf| format!("\"{}\"", p.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"").replace('$', "\\$").replace('`', "\\`").replace('%', "%%"));
        let (exe, remove, picture) = (quoted(app.join(EXE)), quoted(app.join("Solid JAK entfernen")), icon(home));
        let text = format!("[Desktop Entry]\nType=Application\nName=Solid JAK\nGenericName=CAD und CAM\nComment=Konstruieren, Fräsen planen und simulieren\nExec={exe} %f\nIcon={}\nTerminal=false\nStartupNotify=true\nStartupWMClass={ID}\nCategories=Graphics;3DGraphics;Engineering;\nKeywords=CAD;CAM;Fräsen;G-Code;\nMimeType=model/step;\nActions=entfernen;\n\n[Desktop Action entfernen]\nName=Solid JAK entfernen\nExec={remove} --entfernen\n", picture.display());
        for (path, bytes) in [(entry(home), text.into_bytes()), (picture, include_bytes!("../../../assets/solidjak/app_icon_512.png").to_vec())] {
            if let Some(d) = path.parent() {
                std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
            }
            std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        refresh(home);
        Ok(())
    }

    fn refresh(home: &Path) {
        if !cfg!(test) {
            let _ = output("update-desktop-database", &[&data(home).join("applications").to_string_lossy()]);
        }
    }

    pub fn forget(home: &Path) {
        let _ = std::fs::remove_file(entry(home));
        let _ = std::fs::remove_file(icon(home));
        refresh(home);
    }

    pub fn start(app: &Path) {
        use std::os::unix::process::CommandExt as _;
        // Eigene Gruppe: Solid JAK bleibt offen, wenn der Installer zugeht.
        let _ = Command::new(app.join(EXE)).process_group(0).spawn();
    }

    pub fn show(app: &Path) {
        let _ = Command::new("xdg-open").arg(app).spawn();
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn an_old_system_or_another_processor_is_refused() {
            assert_eq!(super::judge("x86_64", "glibc 2.39", "Ubuntu 24.04"), (true, "Ubuntu 24.04, 64 Bit.".into()));
            assert!(super::judge("x86_64", "glibc 2.35", "x").0);
            assert!(!super::judge("x86_64", "glibc 2.31", "Ubuntu 20.04").0 && !super::judge("aarch64", "glibc 2.39", "x").0 && !super::judge("x86_64", "", "Alpine").0);
        }
    }
}

#[cfg(windows)]
mod here {
    use super::*;
    use windows::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{HSTRING, Interface as _};
    use windows_registry::CURRENT_USER;

    pub const APP: &str = "Solid JAK";
    pub const STAGE: &str = "Solid JAK (wird installiert)";
    pub const ASIDE: &str = "Solid JAK (alte Version)";
    pub const EXE: &str = "SolidJAK.exe";
    pub const COMPUTER: &str = "Rechner";
    /// Hier stehen die Einträge von „Installierte Apps“ in den Einstellungen.
    const LISTED: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\SolidJAK";

    fn var(n: &str) -> Option<PathBuf> {
        std::env::var_os(n).filter(|v| !v.is_empty()).map(PathBuf::from)
    }

    pub fn home() -> Option<PathBuf> {
        var("USERPROFILE")
    }

    /// `AppData\Local` und `AppData\Roaming`; in den Tests immer im Probeordner.
    fn data(home: &Path, name: &str, folder: &str) -> PathBuf {
        var(name).filter(|_| !cfg!(test)).unwrap_or_else(|| home.join("AppData").join(folder))
    }

    /// Nur für den angemeldeten Benutzer, das braucht keinen Administrator.
    pub fn programs(home: &Path) -> (PathBuf, PathBuf) {
        let own = data(home, "LOCALAPPDATA", "Local").join("Programs");
        (own.clone(), own)
    }

    pub fn settings(home: &Path) -> Vec<PathBuf> {
        vec![data(home, "APPDATA", "Roaming").join("Solid JAK"), data(home, "LOCALAPPDATA", "Local").join(r"SolidCraft\solidjak")]
    }

    /// Ein laufendes Programm lässt sich unter Windows nicht zum Schreiben öffnen.
    pub fn running(exe: &Path) -> bool {
        const SHARING_VIOLATION: i32 = 32;
        const ACCESS_DENIED: i32 = 5;
        match std::fs::OpenOptions::new().write(true).open(exe) {
            Err(e) => matches!(e.raw_os_error(), Some(SHARING_VIOLATION | ACCESS_DENIED)),
            Ok(_) => false,
        }
    }

    pub fn alive(pid: u32) -> bool {
        // SAFETY: Aufrufe von Windows mit geprüften Werten; der Griff wird geschlossen.
        unsafe {
            let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else { return false };
            let waits = WaitForSingleObject(h, 0) == WAIT_TIMEOUT;
            let _ = CloseHandle(h);
            waits
        }
    }

    pub fn free_bytes(dir: &Path) -> Option<u64> {
        let mut free = 0;
        // SAFETY: `free` lebt länger als der Aufruf.
        unsafe { GetDiskFreeSpaceExW(&HSTRING::from(dir.as_os_str()), Some(&mut free), None, None) }.ok()?;
        Some(free)
    }

    /// Schließt das Fenster, als hätte man auf × gedrückt: Solid JAK fragt nach Ungespeichertem.
    pub fn ask_to_quit(_exe: &Path) {
        let _ = output("taskkill", &["/IM", EXE]);
    }

    pub fn fits() -> (bool, String) {
        let key = windows_registry::LOCAL_MACHINE.open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
        let build = key.and_then(|k| k.get_string("CurrentBuildNumber")).ok().and_then(|b| b.parse().ok()).unwrap_or(0);
        judge(build)
    }

    pub fn judge(build: u32) -> (bool, String) {
        match build {
            // Nicht zu lesen: kein Grund, jemanden abzuweisen.
            0 => (true, "64 Bit.".into()),
            22_000.. => (true, "Windows 11.".into()),
            17_763.. => (true, "Windows 10.".into()),
            _ => (false, "Solid JAK braucht Windows 10 (ab 2018) oder Windows 11.".into()),
        }
    }

    fn links(home: &Path) -> [PathBuf; 2] {
        let desktop = output("powershell", &["-NoProfile", "-Command", "[Environment]::GetFolderPath('Desktop')"]).filter(|d| !d.is_empty() && !cfg!(test)).map(PathBuf::from);
        [data(home, "APPDATA", "Roaming").join(r"Microsoft\Windows\Start Menu\Programs\Solid JAK.lnk"), desktop.unwrap_or_else(|| home.join("Desktop")).join("Solid JAK.lnk")]
    }

    fn link(from: &Path, app: &Path) -> windows::core::Result<()> {
        // SAFETY: gewöhnliche COM-Aufrufe in einem eigenen Faden; alles wird vor CoUninitialize frei.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let made = (|| {
                let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                l.SetPath(&HSTRING::from(app.join(EXE).as_os_str()))?;
                l.SetWorkingDirectory(&HSTRING::from(app.as_os_str()))?;
                l.SetDescription(&HSTRING::from("Konstruieren, Fräsen planen und simulieren"))?;
                l.cast::<IPersistFile>()?.Save(&HSTRING::from(from.as_os_str()), true)
            })();
            CoUninitialize();
            made
        }
    }

    /// Startmenü, Schreibtisch, und der Eintrag unter „Installierte Apps“.
    pub fn integrate(app: &Path, home: &Path, version: &str) -> Res<()> {
        let links = links(home);
        let to = app.to_path_buf();
        std::thread::spawn(move || {
            for l in links {
                if let Some(d) = l.parent() {
                    std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
                }
                link(&l, &to).map_err(|e| format!("Verknüpfung {}: {e}", l.display()))?;
            }
            Ok::<(), String>(())
        })
        .join()
        .map_err(|_| "Die Verknüpfungen ließen sich nicht anlegen".to_string())??;
        if cfg!(test) {
            return Ok(());
        }
        let key = CURRENT_USER.create(LISTED).map_err(|e| e.to_string())?;
        let remove = format!("\"{}\" --entfernen", app.join("Solid JAK entfernen.exe").display());
        for (name, value) in [("DisplayName", "Solid JAK".to_string()), ("DisplayVersion", version.to_string()), ("Publisher", "Solid JAK".into()), ("DisplayIcon", app.join(EXE).display().to_string()), ("InstallLocation", app.display().to_string()), ("UninstallString", remove)] {
            key.set_string(name, value).map_err(|e| e.to_string())?;
        }
        for name in ["NoModify", "NoRepair"] {
            key.set_u32(name, 1).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn forget(home: &Path) {
        for l in links(home) {
            let _ = std::fs::remove_file(l);
        }
        if !cfg!(test) {
            let _ = CURRENT_USER.remove_tree(LISTED);
        }
    }

    pub fn start(app: &Path) {
        let _ = Command::new(app.join(EXE)).current_dir(app).spawn();
    }

    pub fn show(app: &Path) {
        let _ = Command::new("explorer").arg(app).spawn();
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn windows_10_and_11_fit() {
            assert_eq!(super::judge(26_100), (true, "Windows 11.".into()));
            assert_eq!(super::judge(19_045), (true, "Windows 10.".into()));
            assert!(!super::judge(9_600).0 && super::judge(0).0);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_free_space_is_read() {
        assert_eq!(super::parse_df("Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/disk3s5 482797652 300000000 47000000 87% /System/Volumes/Data\n"), Some(47_000_000 * 1024));
        assert!(super::free_bytes(&std::env::temp_dir()).is_some_and(|b| b > 0));
        assert!(super::alive(std::process::id()));
    }
}
