// KaelOS - script de compilacion.
// Inyecta el manifiesto de Windows:
//   - release -> requireAdministrator (el .exe final siempre pide UAC)
//   - debug   -> asInvoker (permite `cargo test` y `tauri dev` sin elevacion;
//                con requireAdministrator los binarios de test fallan con os error 740)
fn main() {
    println!("cargo:rerun-if-changed=windows/app-admin.manifest");
    println!("cargo:rerun-if-changed=windows/app-dev.manifest");
    // tauri-build no lo vigila: sin esto el .exe conserva el icono anterior.
    println!("cargo:rerun-if-changed=icons/icon.ico");

    let release = std::env::var("PROFILE").map(|p| p == "release").unwrap_or(false);
    let manifest = if release {
        include_str!("windows/app-admin.manifest")
    } else {
        include_str!("windows/app-dev.manifest")
    };

    let windows = tauri_build::WindowsAttributes::new().app_manifest(manifest);
    let attrs = tauri_build::Attributes::new().windows_attributes(windows);
    tauri_build::try_build(attrs).expect("error al ejecutar tauri-build");
}
