//! The `solidcraft` program: the desktop app in [`solidcraft::run`].
//!
//! Kept to this one call so a binary built outside this tree can run the same app with a kernel of
//! its own registered first (`solidcraft::register_kernel`).

#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    // Solid JAK 28/30: auch tiefe Rechnungen am Modell sollen in jedem Nebenfaden Platz haben
    // (Bytes). Auf dem Mac steht das schon im Programmpaket, unter Windows und Linux nirgends.
    if std::env::var_os("RUST_MIN_STACK").is_none() {
        // SAFETY: das Allererste im Programm, es läuft noch kein zweiter Faden.
        #[allow(unsafe_code)]
        unsafe {
            std::env::set_var("RUST_MIN_STACK", "16777216");
        }
    }
    solidcraft::run()
}
