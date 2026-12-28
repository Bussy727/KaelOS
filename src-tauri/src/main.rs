// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Modos sin ventana para el desinstalador.
    if std::env::args().any(|a| a == "--restore-all") {
        std::process::exit(kael_optimizer_lib::restore_all_cli());
    }
    if std::env::args().any(|a| a == "--remove-autostart") {
        std::process::exit(kael_optimizer_lib::remove_autostart_cli());
    }
    if std::env::args().any(|a| a == "--firstboot") {
        std::process::exit(kael_optimizer_lib::firstboot_cli());
    }
    // `--tweak <apply|revert|status> <id>`: scripts de C:\KaelOS_Tools.
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--tweak") {
        let (action, id) = (args.get(i + 1).map_or("", |s| s.as_str()), args.get(i + 2).map_or("", |s| s.as_str()));
        std::process::exit(kael_optimizer_lib::tweak_cli(action, id));
    }
    kael_optimizer_lib::run()
}
