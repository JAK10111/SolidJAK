#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;
use std::cell::RefCell;
use std::collections::BTreeSet;

struct Sandbox(PathBuf);

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = Command::new("chmod").args(["-R", "u+rwx"]).arg(&self.0).status();
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn put(root: &Path, file: &str, text: &str) {
    let p = root.join(file);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn plist(id: &str) -> String {
    format!("<dict><key>CFBundleIdentifier</key><string>{id}</string></dict>")
}

const CLAUDE: &str = "Library/Application Support/Claude/claude_desktop_config.json";

/// Ein Mac wie der von JAK, im Kleinen.
fn mac(name: &str) -> (Sandbox, Mac) {
    let root = std::env::temp_dir().join(format!("entfernen-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let home = root.join("jak");
    let m = Mac { home: home.clone(), programs: root.join("Programme"), temp: root.join("T"), me: Some(home.join("SolidJAK/Solid JAK entfernen.app")), real: false };
    for (f, t) in [
        ("Applications/Solid JAK.app/Contents/Info.plist", plist(BUNDLE_ID).as_str()),
        ("Applications/Solid JAK.app/Contents/MacOS/SolidJAK", "programm"),
        ("Applications/Solid JAK 24 Test.app/Contents/Info.plist", &plist("de.jak.solidjak.test")),
        ("Applications/Mach4.app/Contents/Info.plist", &plist("com.artsoft.mach4")),
        ("SolidJAK/Solid JAK entfernen.app/Contents/Info.plist", &plist(OWN_ID)),
        ("SolidJAK/Solid JAK entfernen.zip", "zip"),
        ("SolidJAK/Solid JAK 26.dmg", "dmg"),
        ("SolidJAK/Update25-Protokoll.txt", "log"),
        ("SolidJAK/Update25/solidcraft/Cargo.toml", "x"),
        ("SolidJAK/Update25/solidcraft/crates/a.rs", "x"),
        ("SolidJAK/Update25/solidcraft/apps/b.rs", "x"),
        ("SolidJAK/Update25/solidcraft/tests/probe.step", "probe"),
        ("SolidJAK/Update25/solidcraft/target/debug/deps/a", "bau"),
        ("SolidJAK/Update25/Halter.step", "mein Halter"),
        ("SolidJAK/Teile/Halter.step", "ein anderer Halter"),
        ("SolidJAK/Notizen.txt", "meine Notizen"),
        ("SolidJAK/Update27-Pruefung/zuhause/recovery/1.sc", "von Claude"),
        ("SolidJAK-Sicherungen/2026/Solid JAK.app/Contents/MacOS/SolidJAK", "alt"),
        ("SolidJAK-Sicherungen/Unterlagen/maschine-technik.md", "Notizen"),
        ("Library/Application Support/SolidCraft/imports/0123abcd.sc", "Zweitfassung"),
        ("Library/Application Support/SolidCraft/solidjak/meine_werkzeuge.json", "[]"),
        ("Library/Application Support/SolidCraft/recovery/7.sc", "ungespeichert"),
        ("Library/Application Support/Solid-JAK/app.ron", "x"),
        ("Library/Application Support/Fusion/Teil.step", "fremd"),
        ("Library/Caches/SolidCraft/thumbnails/a.png", "x"),
        ("Library/Preferences/de.jak.solidjak.plist", "x"),
        ("Library/Preferences/com.apple.finder.plist", "x"),
        ("Library/WebKit/de.jak.solidjak.installer/x", "x"),
        ("Library/Logs/DiagnosticReports/SolidJAK-2026.ips", "x"),
        ("Library/Logs/DiagnosticReports/Safari-2026.ips", "x"),
        ("Downloads/SolidJAK_Update_26.zip", "x"),
        ("Downloads/Solid JAK 27 (1).zip", "x"),
        ("Downloads/Solid JAK 27/Solid JAK installieren.app/Contents/Info.plist", &plist("de.jak.solidjak.installer")),
        ("Downloads/Solid JAK Zeichnungen.zip", "x"),
        ("Downloads/Solid JAK 40er Halter/Halter.step", "x"),
        ("Downloads/Platte.step", "x"),
        ("Desktop/Teil.sc", "x"),
        ("Documents/Solid JAK/Teil.sc", "x"),
        ("Documents/Teil.tap", "G0 X0"),
        (".codex/config.toml", "model = \"x\" # bleibt\n\n[mcp_servers.solidcraft]\ncommand = \"/a/solidcraft-cli\"\nargs = [\"mcp\"]\n"),
        (CLAUDE, "{\n  \"keep\": 1,\n  \"mcpServers\": {\n    \"other\": {\"command\": \"o\"},\n    \"solidcraft\": {\"command\": \"/a/solidcraft-cli\", \"args\": [\"mcp\"]}\n  }\n}\n"),
    ] {
        put(&home, f, t);
    }
    put(&root, "T/SolidCraft/thumbnails/x", "x");
    put(&root, "T/solidcraft-links-1234/part.step", "von einem Test");
    put(&root, "C/de.jak.solidjak.installer/x", "x");
    put(&root, "C/com.apple.Safari/x", "x");
    put(&root, "T/fremd/x", "x");
    put(&root, "Programme/Safari.app/Contents/Info.plist", &plist("com.apple.Safari"));
    put(&root, "Fremdes/wichtig.txt", "bleibt");
    fs::hard_link(home.join("SolidJAK/Update25/solidcraft/target/debug/deps/a"), home.join("SolidJAK/Update25/solidcraft/target/debug/a")).unwrap();
    std::os::unix::fs::symlink(root.join("Fremdes"), home.join("SolidJAK/Update25/solidcraft/link")).unwrap();
    std::os::unix::fs::symlink(root.join("Fremdes"), home.join("SolidJAK/Update-Link")).unwrap();
    (Sandbox(root), m)
}

fn tree(root: &Path) -> BTreeSet<String> {
    fn walk(d: &Path, root: &Path, out: &mut BTreeSet<String>) {
        for p in list(d) {
            if fs::symlink_metadata(&p).unwrap().is_dir() { walk(&p, root, out) } else { out.insert(p.strip_prefix(root).unwrap().to_string_lossy().into_owned()); }
        }
    }
    let mut out = BTreeSet::new();
    walk(root, root, &mut out);
    out
}

const ALL: [Kind; 7] = [Kind::Program, Kind::Builds, Kind::Settings, Kind::Traces, Kind::Links, Kind::Packages, Kind::Rust];

#[test]
fn everything_of_solid_jak_goes_and_nothing_else() {
    let (box_, m) = mac("alles");
    let before = tree(&box_.0);
    let found = m.find(&|_| {});
    assert_eq!(tree(&box_.0), before, "Suchen ändert nichts");
    assert_eq!(found.items.iter().map(|i| i.kind).collect::<Vec<_>>(), ALL[..6]);
    let steps = RefCell::new(vec![]);
    let done = m.remove(&found, &ALL, &|s| steps.borrow_mut().push(s)).unwrap();
    assert_eq!(done.failed, Vec::<String>::new());
    let left: BTreeSet<String> = tree(&m.home).into_iter().filter(|p| !p.starts_with(".Trash/")).collect();
    let want: BTreeSet<String> = [
        "Applications/Mach4.app/Contents/Info.plist",
        "SolidJAK/Solid JAK entfernen.app/Contents/Info.plist",
        "Library/Application Support/Fusion/Teil.step",
        "Library/Preferences/com.apple.finder.plist",
        "Library/Logs/DiagnosticReports/Safari-2026.ips",
        "Downloads/Solid JAK Zeichnungen.zip",
        "Downloads/Solid JAK 40er Halter/Halter.step",
        "Downloads/Platte.step",
        "Desktop/Teil.sc",
        "Documents/Solid JAK/Teil.sc",
        "Documents/Teil.tap",
        ".codex/config.toml",
        CLAUDE,
        "Gerettete Zeichnungen aus Solid JAK/7.sc",
        "Gerettete Zeichnungen aus Solid JAK/Halter.step",
        "Gerettete Zeichnungen aus Solid JAK/Halter 2.step",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect();
    assert_eq!(left, want);
    assert_eq!(done.rescued.as_ref().map(|r| r.1), Some(3));
    // Was eine Verknüpfung nur zeigt, bleibt.
    assert_eq!(fs::read_to_string(box_.0.join("Fremdes/wichtig.txt")).unwrap(), "bleibt");
    assert!(box_.0.join("Programme/Safari.app").exists() && box_.0.join("T/fremd/x").exists() && box_.0.join("C/com.apple.Safari/x").exists() && !box_.0.join("C/de.jak.solidjak.installer").exists() && !box_.0.join("T/SolidCraft").exists() && !box_.0.join("T/solidcraft-links-1234").exists());
    // Eigenes, das wir nicht kennen, und die Werkzeugliste sind im Papierkorb.
    for p in ["Notizen.txt", "Teile/Halter.step", "Unterlagen/maschine-technik.md", "SolidCraft/solidjak/meine_werkzeuge.json", "SolidJAK_Update_26.zip"] {
        assert!(m.home.join(".Trash").join(p).exists(), "{p}");
    }
    // Der Balken endet genau beim Gezählten, ohne Nachhelfen am Schluss.
    let bytes: Vec<(u64, u64)> = steps.borrow().iter().filter_map(|s| if let Step::Bytes { done, total } = s { Some((*done, *total)) } else { None }).collect();
    let (last, before_last) = (bytes[bytes.len() - 1], bytes[bytes.len() - 2]);
    assert_eq!((last, before_last.0), ((last.1, last.1), last.1), "{bytes:?}");
    assert!(m.find(&|_| {}).items.is_empty(), "danach ist nichts mehr zu finden");
}

#[test]
fn ai_programs_lose_only_the_solidcraft_entry() {
    let (_box, m) = mac("ki");
    let found = m.find(&|_| {});
    let done = m.remove(&found, &[Kind::Links], &|_| {}).unwrap();
    assert!(done.failed.is_empty() && done.rescued.is_none());
    let claude = fs::read_to_string(m.home.join(CLAUDE)).unwrap();
    assert!(claude.starts_with("{\n  \"keep\": 1,\n  \"mcpServers\": {\n    \"other\": {\"command\": \"o\"}") && !claude.contains("solidcraft"), "{claude}");
    serde_json::from_str::<serde_json::Value>(&claude).unwrap();
    let codex = fs::read_to_string(m.home.join(".codex/config.toml")).unwrap();
    assert!(codex.contains("model = \"x\" # bleibt") && !codex.contains("solidcraft"), "{codex}");
    assert!(m.home.join("Applications/Solid JAK.app").exists(), "nur das Gewählte");
}

#[test]
fn unticked_lines_stay() {
    let (_box, m) = mac("wahl");
    let found = m.find(&|_| {});
    m.remove(&found, &[Kind::Program], &|_| {}).unwrap();
    assert!(!m.home.join("Applications/Solid JAK.app").exists());
    for p in ["SolidJAK/Update25", "SolidJAK-Sicherungen", "Library/Application Support/SolidCraft", "Downloads/SolidJAK_Update_26.zip"] {
        assert!(m.home.join(p).exists(), "{p}");
    }
    assert!(!m.home.join(RESCUE).exists(), "nichts zu retten, wenn die Ordner bleiben");
}

#[test]
fn a_file_that_will_not_go_is_said_and_the_rest_goes_on() {
    let (_box, m) = mac("gesperrt");
    // Ein schreibgeschützter Ordner ist kein Hindernis.
    fs::set_permissions(m.home.join("SolidJAK/Update25/solidcraft/target/debug/deps"), fs::Permissions::from_mode(0o500)).unwrap();
    let found = m.find(&|_| {});
    let done = m.remove(&found, &[Kind::Builds], &|_| {}).unwrap();
    assert!(done.failed.is_empty(), "{:?}", done.failed);
    assert!(!m.home.join("SolidJAK/Update25").exists());
}

#[test]
fn without_a_rescue_nothing_is_deleted() {
    let (_box, m) = mac("rettung");
    // Der Ordner für die geretteten Zeichnungen lässt sich nicht anlegen.
    fs::write(m.home.join(RESCUE), "belegt").unwrap();
    let found = m.find(&|_| {});
    let before = tree(&m.home);
    assert!(m.remove(&found, &ALL, &|_| {}).is_err());
    assert_eq!(tree(&m.home), before);
}

#[test]
fn only_places_of_solid_jak_are_allowed() {
    let (_box, m) = mac("sperre");
    for p in ["", "Library", "Documents", "Downloads", "Desktop", "Applications", "Library/Application Support", "Documents/Solid JAK", "Library/Preferences/com.apple.finder.plist", "Downloads/Platte.step", "SolidJAK/../Documents", ".Trash", ".codex", "Library/Application Support/Claude"] {
        assert!(!m.allowed(&m.home.join(p)), "{p}");
    }
    for p in ["/", "/Applications", "/Applications/Safari.app", "/usr/local/bin", "/usr/local/bin/git", "/System", "Solid JAK"] {
        assert!(!m.allowed(Path::new(p)), "{p}");
    }
    for p in ["SolidJAK", "SolidJAK/Update25", "SolidJAK-Sicherungen", "Applications/Solid JAK.app", "Library/Application Support/SolidCraft", "Library/Caches/de.jak.solidjak"] {
        assert!(m.allowed(&m.home.join(p)), "{p}");
    }
}

#[test]
fn only_programs_from_a_solid_jak_bundle_count_as_running() {
    let ps = "  12 /Users/j/Applications/Solid JAK.app/Contents/MacOS/SolidJAK\n 13 /Applications/Claude.app/Contents/MacOS/Claude\n  14 /Users/j/Applications/Solid JAK.app/Contents/MacOS/solidcraft-cli\n 15 /Users/j/SolidJAK/Solid JAK entfernen.app/Contents/MacOS/SolidJAK-Entfernen\n 16 /opt/SolidCraft.app/Contents/MacOS/solidcraft-cli\n";
    assert_eq!(parse_ps(ps).iter().map(|p| p.0.as_str()).collect::<Vec<_>>(), ["12", "14"]);
    assert_eq!(parse_df("Filesystem 1024-blocks Used Available Capacity Mounted\n/dev/disk3s5 100 80 20 80% /\n"), Some(20 * 1024));
}
