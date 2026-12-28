//! Esquema, rechazos y vista previa. Todo sobre `FakeSystem`; la única lectura
//! real está protegida por la guardia de `WindowsSystem`.

use super::allowed::{self, Accepts};
use super::parse::MAX_ACTIONS;
use super::preview::{preview, Confirmation, Context, ItemStatus, Preview, PACKAGES};
use super::*;
use crate::core::backup::{BackupEngine, Hive, Target};
use crate::core::hardware::tests::{fake_cpu, fake_profile};
use crate::core::hardware::{detect_hardware, CpuVendor, HardwareProfile};
use crate::core::platform::fake::*;
use crate::core::platform::is_protected_service;
use crate::core::platform::{ServiceConfig, SERVICE_AUTO, SERVICE_OFF};
use crate::core::tweaks::catalog::{self, tests::engine, tests::factory};
use crate::core::tweaks::RiskLevel;
use serde_json::{json, Value};
use std::sync::Arc;

fn document(actions: Value) -> Value {
    json!({
        "formatVersion": 1,
        "id": "prueba.playbook",
        "name": "Prueba",
        "description": "Playbook de prueba.",
        "author": "Tests",
        "version": "1.0.0",
        "actions": actions,
    })
}

fn load(actions: Value) -> Result<Playbook, PlaybookError> {
    parse(document(actions).to_string().as_bytes())
}

fn rejected(actions: Value) -> String {
    match load(actions.clone()) {
        Ok(_) => panic!("debía rechazarse: {actions}"),
        Err(e) => e.to_string(),
    }
}

fn tweak(id: &str) -> Value {
    json!({ "type": "tweak", "id": id })
}

fn registry(hive: &str, path: &str, value: &str, data: Value) -> Value {
    json!({ "type": "registry", "hive": hive, "path": path, "value": value, "data": data })
}

const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";

/// Una acción válida de cada tipo.
fn one_of_each() -> Vec<Value> {
    vec![
        tweak("system.gamemode.enable"),
        registry("HKCU", ADVANCED, "ShowSecondsInSystemClock", json!({ "dword": 0 })),
        json!({ "type": "disable_service", "name": "Fax" }),
        json!({ "type": "power_plan", "plan": "balanced" }),
        json!({ "type": "remove_app", "package": "Microsoft.BingNews" }),
        json!({ "type": "theme", "apps": "dark" }),
        json!({ "type": "wallpaper", "bundled": "kaelos" }),
        json!({ "type": "oem_info", "manufacturer": "Acme", "supportUrl": "https://ejemplo.test/ayuda" }),
        json!({ "type": "computer_name", "name": "KAEL-PC" }),
    ]
}

// ───────────────────────────── Esquema ─────────────────────────────

#[test]
fn admite_una_accion_de_cada_tipo() {
    let playbook = load(Value::Array(one_of_each())).unwrap();
    assert_eq!(playbook.steps.len(), 9);
    assert_eq!(playbook.info().id, "prueba.playbook");
}

#[test]
fn los_incluidos_son_validos_y_prudentes() {
    let all = builtins();
    assert_eq!(all.len(), 1, "KaelOS solo lleva el perfil Mega");
    for playbook in all {
        assert!(!playbook.steps.is_empty());
        for step in &playbook.steps {
            if let model::Step::Tweak(id) = step {
                assert_ne!(catalog::handler(id).unwrap().risk_level(), RiskLevel::Advanced, "{id}");
                // Sin beneficio medido: solo si el usuario los activa.
                let isolated = ["system.mmcss.games_priority", "input.mouse.queue_size", "input.keyboard.queue_size", "input.mouse.speed_1to1", "network.tcp.nagle"];
                assert!(!isolated.contains(&&**id), "{id}");
            }
        }
    }
    let mut ids: Vec<_> = all.iter().map(|p| p.info().id.as_str()).collect();
    ids.dedup();
    assert_eq!(ids.len(), all.len(), "ids repetidos");
}

#[test]
fn un_campo_desconocido_rechaza_el_playbook_entero() {
    // En cada tipo de acción, junto a otras válidas.
    for (index, action) in one_of_each().into_iter().enumerate() {
        for extra in ["command", "confirmed", "defender", "path2"] {
            let mut tampered = action.clone();
            tampered[extra] = json!(true);
            let mut actions = one_of_each();
            actions[index] = tampered;
            let message = rejected(Value::Array(actions));
            assert!(message.contains("unknown field"), "{index} {extra}: {message}");
        }
    }
    // Y en la cabecera.
    for extra in ["script", "defender", "disableDefender", "origin", "trusted"] {
        let mut doc = document(Value::Array(one_of_each()));
        doc[extra] = json!("x");
        assert!(matches!(parse(doc.to_string().as_bytes()), Err(PlaybookError::Syntax(_))), "{extra}");
    }
    let nested = registry("HKCU", ADVANCED, "ShowSecondsInSystemClock", json!({ "dword": 0, "string": "0" }));
    rejected(json!([nested]));
}

#[test]
fn no_hay_comandos_scripts_ni_defender() {
    for kind in ["command", "run", "script", "powershell", "exe", "defender", "disable_defender", "file", "download"] {
        let message = rejected(json!([tweak("system.gamemode.enable"), { "type": kind, "value": "x" }]));
        assert!(message.contains("unknown variant"), "{kind}: {message}");
    }
    // Ni por la puerta de atrás: servicios, directivas, paquetes y tweaks de Defender.
    for service in ["WinDefend", "WdNisSvc", "Sense", "SecurityHealthService", "mpssvc", "wuauserv", "vgc", "DiagTrack"] {
        rejected(json!([{ "type": "disable_service", "name": service }]));
    }
    rejected(json!([registry("HKLM", r"SOFTWARE\Policies\Microsoft\Windows Defender", "DisableAntiSpyware", json!({ "dword": 1 }))]));
    rejected(json!([{ "type": "remove_app", "package": "Microsoft.SecHealthUI" }]));
    rejected(json!([tweak("system.defender.disable")]));
}

#[test]
fn el_registro_solo_admite_la_lista() {
    let zero = json!({ "dword": 0 });
    for (hive, path, value) in [
        ("HKCU", r"Software\Microsoft\Windows\CurrentVersion\Run", "x"),
        ("HKLM", r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\a.exe", "Debugger"),
        ("HKLM", r"SYSTEM\CurrentControlSet\Services\vgk", "Start"),
        ("HKLM", r"SYSTEM\CurrentControlSet\Control\DeviceGuard", "EnableVirtualizationBasedSecurity"),
        ("HKLM", r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System", "EnableLUA"),
        // La clave permitida no abre sus otros valores ni sus subclaves.
        ("HKCU", r"Control Panel\Desktop", "SCRNSAVE.EXE"),
        ("HKCU", r"Control Panel\Desktop\WindowMetrics", "SCRNSAVE.EXE"),
        ("HKCU", &format!(r"{ADVANCED}\Sub"), "ShowSecondsInSystemClock"),
        ("HKCU", &format!(r"{ADVANCED}\..\Run"), "ShowSecondsInSystemClock"),
        ("HKCU", &format!(r"\{ADVANCED}"), "ShowSecondsInSystemClock"),
        ("HKLM", ADVANCED, "ShowSecondsInSystemClock"),
    ] {
        let message = rejected(json!([registry(hive, path, value, zero.clone())]));
        assert!(message.contains("no permitida"), "{path} {value}: {message}");
    }
    rejected(json!([registry("HKCR", ADVANCED, "ShowSecondsInSystemClock", zero.clone())]));
    for data in [json!({ "dword": 2 }), json!({ "string": "0" }), json!({ "dword": -1 }), json!({ "binary": [0] }), json!(0), json!({})] {
        rejected(json!([registry("HKCU", ADVANCED, "ShowSecondsInSystemClock", data)]));
    }
    rejected(json!([registry("HKCU", ADVANCED, "Hidden", json!({ "string": "calc.exe" }))]));
    // Mayúsculas indiferentes, como en Windows.
    load(json!([registry("HKCU", &ADVANCED.to_uppercase(), "showsecondsinsystemclock", zero)])).unwrap();
}

#[test]
fn la_lista_permitida_no_incluye_nada_peligroso() {
    let forbidden = [
        "\\run", "runonce", "image file execution options", "\\services\\", "policies", "winlogon", "defender",
        "deviceguard", "secureboot", "\\ci\\", "lsa", "environment", "classes", "shell folders",
    ];
    let sys = factory("playbook_lista");
    let tweak_targets: Vec<String> = catalog::HANDLERS
        .iter()
        .flat_map(|t| t.changes(sys.as_ref()).unwrap())
        .map(|c| c.target.canonical_key())
        .collect();
    // Excepciones aceptadas, una a una.
    let accepted = |path: &str| {
        let p = path.to_lowercase();
        p == allowed::CLASSIC_MENU.to_lowercase()
            || (p.starts_with(r"software\policies\microsoft\") && !p.contains("defender"))
    };
    for setting in &allowed::REGISTRY {
        let lower = format!("\\{}\\{}", setting.path, setting.value).to_lowercase();
        for word in forbidden {
            assert!(accepted(setting.path) || !lower.contains(word), "{lower}: {word}");
        }
        assert!(!setting.value.to_lowercase().ends_with(".exe"), "{lower}");
        // Un valor con tweak propio esquivaría su riesgo y su veredicto.
        let key = Target::registry(setting.hive, setting.path, setting.value).canonical_key();
        assert!(!tweak_targets.contains(&key), "{key} ya es de un tweak");
        match setting.accepts {
            Accepts::Dword(list) => assert!(!list.is_empty()),
            Accepts::Text(list) => assert!(!list.is_empty()),
        }
    }
    let tweak_services: Vec<String> =
        tweak_targets.iter().filter_map(|k| k.strip_prefix("svc:").map(str::to_string)).collect();
    for service in &allowed::SERVICES {
        assert!(!is_protected_service(service.name), "{}", service.name);
        assert!(!tweak_services.contains(&service.name.to_lowercase()), "{}", service.name);
    }
}

#[test]
fn textos_y_formatos_se_comprueban() {
    for bad in [
        json!({ "type": "computer_name", "name": "con espacio" }),
        json!({ "type": "computer_name", "name": "12345" }),
        json!({ "type": "computer_name", "name": "-pc" }),
        json!({ "type": "computer_name", "name": "nombre-demasiado-largo" }),
        json!({ "type": "wallpaper" }),
        json!({ "type": "wallpaper", "color": "#000000" }),
        json!({ "type": "wallpaper", "path": r"\\servidor\recurso\fondo.jpg" }),
        json!({ "type": "oem_info" }),
        json!({ "type": "oem_info", "model": "x".repeat(65) }),
        json!({ "type": "oem_info", "model": "linea\nnueva" }),
        json!({ "type": "oem_info", "model": "al\u{202E}reves" }),
        json!({ "type": "oem_info", "supportUrl": "http://ejemplo.test" }),
        json!({ "type": "oem_info", "supportUrl": "file:///C:/Windows/System32/calc.exe" }),
        json!({ "type": "oem_info", "supportUrl": "https://" }),
        json!({ "type": "theme" }),
        json!({ "type": "theme", "apps": "azul" }),
        json!({ "type": "power_plan", "plan": "ultimate" }),
    ] {
        rejected(json!([bad]));
    }
    for (field, value) in [
        ("id", json!("Con Mayúsculas")),
        ("id", json!("..")),
        ("version", json!("1.0")),
        ("name", json!("   ")),
        ("name", json!("x".repeat(81))),
        ("author", json!("a\u{200B}b")),
        ("description", json!("x".repeat(501))),
        ("actions", json!([])),
        ("actions", json!(null)),
    ] {
        let mut doc = document(json!([tweak("system.gamemode.enable")]));
        doc[field] = value;
        assert!(parse(doc.to_string().as_bytes()).is_err(), "{field}");
    }
    for missing in ["formatVersion", "id", "name", "description", "author", "version", "actions"] {
        let mut doc = document(json!([tweak("system.gamemode.enable")]));
        doc.as_object_mut().unwrap().remove(missing);
        assert!(parse(doc.to_string().as_bytes()).is_err(), "sin {missing}");
    }
}

#[test]
fn version_tamano_y_numero_de_acciones() {
    let mut doc = document(json!([{ "type": "accion_del_futuro" }]));
    doc["formatVersion"] = json!(2);
    assert!(matches!(parse(doc.to_string().as_bytes()), Err(PlaybookError::UnsupportedVersion(2))));

    let many = vec![tweak("system.gamemode.enable"); MAX_ACTIONS + 1];
    assert!(rejected(Value::Array(many)).contains("más de"));
    assert!(matches!(parse(&vec![b' '; MAX_BYTES + 1]), Err(PlaybookError::TooLarge)));

    let valid = document(json!([tweak("system.gamemode.enable")])).to_string();
    parse(format!("\u{FEFF}{valid}").as_bytes()).expect("con marca UTF-8");
    for broken in [format!("{valid} extra"), format!("// nota\n{valid}"), "[]".into(), String::new()] {
        assert!(matches!(parse(broken.as_bytes()), Err(PlaybookError::Syntax(_))), "{broken}");
    }
    assert!(matches!(parse(&[0xFF, 0xFE, 0x00]), Err(PlaybookError::Syntax(_))));
    // Las formas posicionales que `serde` admitiría tampoco valen.
    let listed = json!([1, "prueba.playbook", "Prueba", "d", "a", "1.0.0", [tweak("system.gamemode.enable")]]);
    assert!(matches!(parse(listed.to_string().as_bytes()), Err(PlaybookError::Syntax(_))));
    assert!(rejected(json!([["tweak", "system.gamemode.enable"]])).contains("objetos"));
    // Profundidad absurda: error, no desbordamiento.
    assert!(parse(format!("{}{}", "[".repeat(30_000), "]".repeat(30_000)).as_bytes()).is_err());
}

#[test]
fn las_claves_duplicadas_se_rechazan() {
    let valid = document(json!([tweak("system.gamemode.enable")])).to_string();
    for (from, to) in [
        (r#""name":"Prueba""#, r#""name":"Prueba","name":"Otra""#),
        (r#""type":"tweak""#, r#""type":"tweak","type":"command""#),
        (r#""id":"system.gamemode.enable""#, r#""id":"system.gamemode.enable","id":"system.ui.menu_delay""#),
        (r#""formatVersion":1"#, r#""formatVersion":1,"formatVersion":1"#),
    ] {
        assert!(valid.contains(from), "{from}");
        assert!(parse(valid.replace(from, to).as_bytes()).is_err(), "{to}");
    }
}

#[test]
fn las_repeticiones_y_los_grupos_se_rechazan() {
    for actions in [
        json!([tweak("system.gamemode.enable"), tweak("system.gamemode.enable")]),
        json!([tweak("network.dns.google"), tweak("network.dns.cloudflare")]),
        json!([{ "type": "power_plan", "plan": "balanced" }, { "type": "power_plan", "plan": "high_performance" }]),
        json!([{ "type": "theme", "apps": "dark" }, { "type": "theme", "system": "dark" }]),
        json!([
            registry("HKCU", ADVANCED, "ShowSecondsInSystemClock", json!({ "dword": 0 })),
            registry("HKCU", ADVANCED, "showsecondsinsystemclock", json!({ "dword": 1 }))
        ]),
        json!([{ "type": "disable_service", "name": "Fax" }, { "type": "disable_service", "name": "FAX" }]),
    ] {
        rejected(actions);
    }
}

#[test]
fn el_error_no_repite_textos_ajenos_sin_limpiar() {
    let message = rejected(json!([tweak(&format!("\u{202E}{}", "a".repeat(5000)))]));
    assert!(message.len() < 300 && !message.contains('\u{202E}'), "{message}");
    let message = rejected(json!([{ "type": "tweak", "id": "x", ("\u{202E}".repeat(3000)): 1 }]));
    assert!(message.len() < 500 && !message.contains('\u{202E}'), "{message}");
}

// ───────────────────────────── Vista previa ─────────────────────────────

fn ryzen() -> HardwareProfile {
    fake_profile(fake_cpu(CpuVendor::Amd, false, &[(6, 2, 0, 16)]), &[0x1002], 26200)
}

/// El Windows "de fábrica" de los tweaks, más lo que solo miran los playbooks.
fn machine(name: &str) -> Arc<FakeSystem> {
    let sys = factory(name);
    sys.mem().services.insert("fax".into(), ServiceConfig { start_type: SERVICE_AUTO, delayed_auto: true, running: false });
    sys.seed_key(Hive::HKCU, &format!(r"{PACKAGES}\Microsoft.BingNews_4.55.1_x64__abc"));
    sys.seed_key(Hive::HKCU, &format!(r"{PACKAGES}\Microsoft.BingNewsExtra_1.0.0_x64__abc"));
    sys
}

fn view(playbook: &Playbook, backup: &BackupEngine, hw: &HardwareProfile, elevated: bool) -> Preview {
    preview(playbook, &Context { backup, hw, elevated }).unwrap()
}

fn statuses(preview: &Preview) -> Vec<ItemStatus> {
    preview.items.iter().map(|i| i.status).collect()
}

#[test]
fn la_vista_previa_compara_y_no_escribe() {
    let sys = machine("playbook_vista");
    let backup = engine(&sys);
    let before = (sys.dump_registry(), sys.mem().clone());
    let playbook = load(Value::Array(one_of_each())).unwrap();
    let result = view(&playbook, &backup, &ryzen(), true);

    assert_eq!(statuses(&result), vec![ItemStatus::WillChange; 9], "{:#?}", result.items);
    assert_eq!(result.summary.will_change, 9);
    let change = |item: usize, row: usize| {
        let c = &result.items[item].changes[row];
        (c.current.clone(), c.desired.clone())
    };
    assert_eq!(change(0, 0), ("REG_DWORD 0x00000000 (0)".into(), "REG_DWORD 0x00000001 (1)".into()));
    assert_eq!(change(1, 0).0, "(no existe)");
    assert!(change(2, 0).0.contains("Automático"), "{:?}", change(2, 0));
    assert_eq!(change(3, 0).1, "Equilibrado");
    assert_eq!(change(4, 0), ("Instalada (4.55.1)".into(), "No instalada".into()));
    assert_eq!(result.items[6].changes.len(), 3, "imagen, estilo y mosaico");
    assert!(change(7, 0).1.contains("Acme"));
    assert!(change(8, 0).1.contains("KAEL-PC"));

    let removal = &result.items[4];
    assert!(!removal.reversible && removal.confirmation == Some(Confirmation::Irreversible));
    assert!(result.requires_restore_point);
    assert!(result.items.iter().filter(|i| i.kind != "remove_app").all(|i| i.reversible && i.confirmation.is_none()));

    // La prueba de que mirar no cambia nada.
    assert_eq!((sys.dump_registry(), sys.mem().clone()), before);
    assert!(backup.history(10).unwrap().is_empty());
}

#[test]
fn lo_que_ya_esta_se_reconoce() {
    let sys = machine("playbook_ya");
    let put = |hive, path: &str, name: &str, value: u32| sys.seed_key(hive, path).set_value(name, &value).unwrap();
    put(Hive::HKCU, r"Software\Microsoft\GameBar", "AutoGameModeEnabled", 1);
    put(Hive::HKCU, ADVANCED, "ShowSecondsInSystemClock", 0);
    sys.mem().services.insert("fax".into(), ServiceConfig { start_type: SERVICE_OFF, delayed_auto: false, running: false });
    sys.mem().active = BALANCED;
    sys.seed_key(Hive::HKLM, r"SYSTEM\CurrentControlSet\Control\ComputerName\ComputerName")
        .set_value("ComputerName", &"kael-pc")
        .unwrap();
    sys.seed_key(Hive::HKLM, r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters").set_value("NV Hostname", &"Kael-PC").unwrap();
    let playbook = load(json!([
        tweak("system.gamemode.enable"),
        registry("HKCU", ADVANCED, "ShowSecondsInSystemClock", json!({ "dword": 0 })),
        { "type": "disable_service", "name": "Fax" },
        { "type": "power_plan", "plan": "balanced" },
        { "type": "remove_app", "package": "Microsoft.Todos" },
        // Sin el valor, Windows ya usa el tema claro.
        { "type": "theme", "apps": "light" },
        { "type": "computer_name", "name": "KAEL-PC" },
    ]))
    .unwrap();
    let result = view(&playbook, &engine(&sys), &ryzen(), false);
    assert_eq!(statuses(&result), vec![ItemStatus::AlreadyOk; 7], "{:#?}", result.items);
    assert!(!result.requires_restore_point);
}

#[test]
fn sin_elevacion_solo_queda_libre_lo_del_usuario() {
    let sys = machine("playbook_sin_admin");
    let playbook = load(Value::Array(one_of_each())).unwrap();
    let result = view(&playbook, &engine(&sys), &ryzen(), false);
    for item in &result.items {
        let expected = if item.requires_admin { ItemStatus::Blocked } else { ItemStatus::WillChange };
        assert_eq!(item.status, expected, "{}", item.kind);
        assert_eq!(item.requires_admin, matches!(item.kind, "disable_service" | "power_plan" | "oem_info" | "computer_name"), "{}", item.kind);
        assert!(!item.changes.is_empty(), "bloqueada, pero se enseña qué cambiaría");
    }
}

#[test]
fn con_otra_cuenta_se_bloquea_lo_de_usuario() {
    let mut sys = machine("playbook_otra_cuenta");
    Arc::get_mut(&mut sys).unwrap().session_user = Some(r"PC\Jugador".into());
    let playbook = load(Value::Array(one_of_each())).unwrap();
    let result = view(&playbook, &engine(&sys), &ryzen(), true);
    for item in &result.items {
        let user = matches!(item.kind, "tweak" | "registry" | "remove_app" | "theme" | "wallpaper");
        assert_eq!(item.status == ItemStatus::Blocked, user, "{}", item.kind);
        assert_eq!(item.reason.as_deref().is_some_and(|r| r.contains("Jugador")), user, "{}", item.kind);
    }
}

#[test]
fn el_hardware_y_la_version_se_revalidan() {
    let sys = machine("playbook_hardware");
    let backup = engine(&sys);
    let playbook = load(json!([
        tweak("gpu.nvidia.max_performance"),
        { "type": "power_plan", "plan": "high_performance" },
        registry("HKCU", ADVANCED, "TaskbarAl", json!({ "dword": 0 })),
        { "type": "disable_service", "name": "WMPNetworkSvc" },
    ]))
    .unwrap();
    let x3d = fake_profile(fake_cpu(CpuVendor::Amd, false, &[(8, 2, 0, 96), (8, 2, 0, 32)]), &[0x1002], 19045);
    let result = view(&playbook, &backup, &x3d, true);
    assert_eq!(statuses(&result), vec![ItemStatus::NotApplicable; 4], "{:#?}", result.items);
    assert!(result.items.iter().all(|i| i.reason.is_some() && i.changes.is_empty()));

    let result = view(&playbook, &backup, &ryzen(), true);
    assert_eq!(
        statuses(&result),
        [ItemStatus::NotApplicable, ItemStatus::WillChange, ItemStatus::WillChange, ItemStatus::NotApplicable]
    );
}

#[test]
fn avanzado_exige_confirmacion() {
    let sys = machine("playbook_avanzado");
    let backup = engine(&sys);
    let playbook = load(json!([tweak("system.cpu.disable_mitigations"), tweak("system.gamemode.enable")])).unwrap();
    let result = view(&playbook, &backup, &ryzen(), true);
    assert_eq!(result.items[0].confirmation, Some(Confirmation::Advanced));
    assert!(!result.items[0].anticheat_safe && !result.items[0].warnings.is_empty());
    assert_eq!(result.items[1].confirmation, None);
}

#[test]
fn choques_dentro_del_playbook_y_con_respaldos_previos() {
    let sys = machine("playbook_choques");
    let backup = engine(&sys);
    // El plan propio y activar Equilibrado se disputan el plan activo.
    let playbook = load(json!([tweak("power.plan.kael_competitive"), { "type": "power_plan", "plan": "balanced" }])).unwrap();
    let result = view(&playbook, &backup, &ryzen(), true);
    assert_eq!(statuses(&result), [ItemStatus::WillChange, ItemStatus::Blocked]);
    assert!(result.items[1].reason.as_deref().unwrap().contains("acción 1"));

    catalog::apply("power.plan.kael_competitive", &backup, &ryzen(), true).unwrap();
    let only_plan = load(json!([{ "type": "power_plan", "plan": "balanced" }])).unwrap();
    let result = view(&only_plan, &backup, &ryzen(), true);
    assert_eq!(result.items[0].status, ItemStatus::Blocked);
    assert!(result.items[0].reason.as_deref().unwrap().contains("respaldado"));

    // Otra opción del mismo grupo no bloquea: se sustituiría.
    catalog::apply("network.dns.cloudflare", &backup, &ryzen(), true).unwrap();
    let dns = load(json!([tweak("network.dns.google")])).unwrap();
    let result = view(&dns, &backup, &ryzen(), true);
    assert_eq!(result.items[0].status, ItemStatus::WillChange);
    assert!(result.items[0].warnings.iter().any(|w| w.starts_with("Sustituye a")));

    // Aplicado y luego cambiado por otro: no se reescribe encima.
    catalog::apply("network.throttling.disable", &backup, &ryzen(), true).unwrap();
    sys.seed_key(Hive::HKLM, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile")
        .set_value("NetworkThrottlingIndex", &10u32)
        .unwrap();
    let modified = load(json!([tweak("network.throttling.disable")])).unwrap();
    let before = (sys.dump_registry(), sys.mem().clone(), backup.history(100).unwrap());
    let result = view(&modified, &backup, &ryzen(), true);
    assert_eq!(result.items[0].status, ItemStatus::Blocked);
    assert_eq!((sys.dump_registry(), sys.mem().clone(), backup.history(100).unwrap()), before);
}

#[test]
fn el_bloqueo_propio_del_tweak_se_respeta() {
    let sys = machine("playbook_parking");
    sys.mem().active = BALANCED;
    let playbook = load(json!([tweak("power.cpu.core_parking")])).unwrap();
    let result = view(&playbook, &engine(&sys), &ryzen(), true);
    assert_eq!(result.items[0].status, ItemStatus::Blocked);
}

#[test]
fn lo_ilegible_nunca_pasa_por_hecho() {
    // Registro vacío: no existe la lista de paquetes.
    let sys = Arc::new(FakeSystem::new("playbook_ilegible"));
    let playbook = load(json!([{ "type": "remove_app", "package": "Microsoft.BingNews" }])).unwrap();
    let result = view(&playbook, &engine(&sys), &ryzen(), true);
    assert_eq!(result.items[0].status, ItemStatus::Unknown);
    assert!(result.items[0].reason.is_some() && result.requires_restore_point);
}

/// Lectura real de este equipo: la guardia de `WindowsSystem` haría fallar el
/// test ante cualquier intento de escritura.
#[test]
fn vista_previa_real_de_los_incluidos_es_de_solo_lectura() {
    let backup = BackupEngine::open_in_memory().unwrap();
    let hw = detect_hardware();
    for playbook in builtins() {
        let ctx = Context { backup: &backup, hw: &hw, elevated: false };
        let result = preview(playbook, &ctx).unwrap();
        for item in &result.items {
            println!("{:?} {} {:?}", item.status, item.title, item.reason);
            for c in &item.changes {
                println!("    {} | {} : {} -> {}", c.location, c.name, c.current, c.desired);
            }
        }
        assert!(result.items.iter().all(|i| i.status != ItemStatus::Unknown), "todo se lee sin elevar");
    }
    assert!(backup.history(10).unwrap().is_empty());
}

// ───────────────────────────── Ejecución (6.2) ─────────────────────────────

use super::run::{self, Options, RunReport, StepOutcome};
use crate::core::backup::SnapshotStatus;
use crate::core::platform::SystemApi;

const WALLPAPER: &str = r"Control Panel\Desktop";

/// Ejecuta y devuelve el informe. Siempre con el sistema falso.
fn go(
    playbook: &Playbook,
    backup: &BackupEngine,
    hw: &HardwareProfile,
    elevated: bool,
    options: &Options,
) -> RunReport {
    let ctx = Context { backup, hw, elevated };
    run::run(playbook, &ctx, options, |_, _, _| {}).unwrap()
}

fn outcomes(report: &RunReport) -> Vec<StepOutcome> {
    report.steps.iter().map(|s| s.outcome).collect()
}

/// Todo lo reversible, una acción de cada tipo (sin quitar apps).
fn reversible_playbook() -> Playbook {
    load(json!([
        tweak("system.gamemode.enable"),
        registry("HKCU", ADVANCED, "ShowSecondsInSystemClock", json!({ "dword": 0 })),
        { "type": "disable_service", "name": "Fax" },
        { "type": "power_plan", "plan": "balanced" },
        { "type": "theme", "apps": "dark", "system": "dark", "transparency": false },
        { "type": "wallpaper", "bundled": "kaelos" },
        { "type": "oem_info", "manufacturer": "Acme", "model": "Equipo de juego" },
        { "type": "computer_name", "name": "Kael-PC" },
    ]))
    .unwrap()
}

fn text_at(sys: &FakeSystem, hive: Hive, path: &str, name: &str) -> Option<String> {
    let (hive, path) = sys.reg_location(hive, path);
    hive.root().open_subkey(path).ok()?.get_value::<String, _>(name).ok()
}

#[test]
fn ejecutar_y_deshacer_deja_el_sistema_identico() {
    let sys = machine("playbook_ida_y_vuelta");
    let backup = engine(&sys);
    let before = (sys.dump_registry(), sys.mem().clone());
    let playbook = reversible_playbook();

    let report = go(&playbook, &backup, &ryzen(), true, &Options::default());
    assert_eq!(outcomes(&report), vec![StepOutcome::Applied; 8], "{:#?}", report.steps);

    // Lo escrito, leído aparte del motor.
    assert!(text_at(&sys, Hive::HKCU, WALLPAPER, "WallPaper").unwrap().ends_with("kaelos_desktop_4k.png"));
    assert_eq!(text_at(&sys, Hive::HKLM, r"SOFTWARE\Microsoft\Windows\CurrentVersion\OEMInformation", "Manufacturer").as_deref(), Some("Acme"));
    assert_eq!(
        text_at(&sys, Hive::HKLM, r"SYSTEM\CurrentControlSet\Control\ComputerName\ComputerName", "ComputerName").as_deref(),
        Some("KAEL-PC"),
        "NetBIOS en mayúsculas"
    );
    assert_eq!(text_at(&sys, Hive::HKLM, r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters", "NV Hostname").as_deref(), Some("Kael-PC"));
    assert_eq!(sys.mem().active, BALANCED);
    assert_eq!(sys.mem().services["fax"].start_type, SERVICE_OFF);
    assert_eq!(*sys.desktop_refreshes.lock().unwrap(), [false, true], "tema y fondo avisan al escritorio");
    // Cada destino tiene su respaldo, con dueño: el tweak y el playbook.
    let history = backup.history(100).unwrap();
    assert!(history.iter().any(|s| s.tweak_id == "system.gamemode.enable"));
    assert!(history.iter().any(|s| s.tweak_id == "playbook:prueba.playbook"));

    let undone = backup.restore_all().unwrap();
    assert!(undone.failed.is_empty(), "{undone:?}");
    assert_eq!((sys.dump_registry(), sys.mem().clone()), before, "el equipo vuelve a como estaba");
    assert!(backup.history(100).unwrap().iter().all(|s| s.status != SnapshotStatus::Applied));
}

#[test]
fn ejecutar_dos_veces_no_duplica_nada() {
    let sys = machine("playbook_dos_veces");
    let backup = engine(&sys);
    let playbook = reversible_playbook();
    go(&playbook, &backup, &ryzen(), true, &Options::default());
    let after_first = (sys.dump_registry(), sys.mem().clone(), backup.history(100).unwrap().len());

    let again = go(&playbook, &backup, &ryzen(), true, &Options::default());
    assert_eq!(outcomes(&again), vec![StepOutcome::Unchanged; 8], "{:#?}", again.steps);
    assert_eq!((sys.dump_registry(), sys.mem().clone(), backup.history(100).unwrap().len()), after_first);
}

#[test]
fn sin_elevacion_se_aplica_lo_del_usuario_y_se_omite_lo_del_sistema() {
    let sys = machine("playbook_run_sin_admin");
    let backup = engine(&sys);
    let report = go(&reversible_playbook(), &backup, &ryzen(), false, &Options::default());
    for step in &report.steps {
        let admin = matches!(step.kind, "disable_service" | "power_plan" | "oem_info" | "computer_name");
        let expected = if admin { StepOutcome::Skipped } else { StepOutcome::Applied };
        assert_eq!(step.outcome, expected, "{} {:?}", step.kind, step.detail);
    }
    assert_eq!(sys.mem().services["fax"].start_type, SERVICE_AUTO, "no se tocó el servicio");
    assert_eq!(sys.mem().active, CUSTOM);
}

#[test]
fn lo_irreversible_exige_confirmacion_aparte_y_punto_de_restauracion() {
    let sys = machine("playbook_apps");
    let backup = engine(&sys);
    let playbook = load(json!([{ "type": "remove_app", "package": "Microsoft.BingNews" }])).unwrap();
    let packages_before = sys.dump_registry();
    let removed = || sys.removed_apps.lock().unwrap().clone();

    // Sin confirmación: nada.
    let report = go(&playbook, &backup, &ryzen(), true, &Options::default());
    assert_eq!(outcomes(&report), [StepOutcome::Skipped]);
    assert!(report.steps[0].detail.as_deref().unwrap().contains("confirmación"));
    // Confirmada, pero sin punto de restauración: tampoco.
    let confirmed = Options { confirm_irreversible: true, ..Options::default() };
    let report = go(&playbook, &backup, &ryzen(), true, &confirmed);
    assert_eq!(outcomes(&report), [StepOutcome::Skipped]);
    assert!(report.steps[0].detail.as_deref().unwrap().contains("punto de restauración"));
    // Un intento fallido de crear el punto no cuenta.
    backup.record_restore_point("api", "failed", None, "sin permisos").unwrap();
    assert_eq!(outcomes(&go(&playbook, &backup, &ryzen(), true, &confirmed)), [StepOutcome::Skipped]);
    assert!(removed().is_empty());
    assert_eq!(sys.dump_registry(), packages_before);

    // Con el punto creado y la confirmación, sí; solo esa app, no la de nombre parecido.
    backup.record_restore_point("api", "created", Some(7), "ok").unwrap();
    let report = go(&playbook, &backup, &ryzen(), true, &confirmed);
    assert_eq!(outcomes(&report), [StepOutcome::Applied], "{:#?}", report.steps);
    assert_eq!(removed(), ["Microsoft.BingNews"]);
    let left = sys.dump_registry().keys().filter(|k| k.contains("BingNews")).cloned().collect::<Vec<_>>();
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].contains("BingNewsExtra"));
    // No hay respaldo posible: no deja ninguna fila.
    assert!(backup.history(10).unwrap().is_empty());
    // Y a la segunda ya no está.
    assert_eq!(outcomes(&go(&playbook, &backup, &ryzen(), true, &confirmed)), [StepOutcome::Unchanged]);
}

#[test]
fn un_punto_omitido_por_ser_reciente_vale_y_un_error_al_quitar_no_se_oculta() {
    let sys = machine("playbook_app_error");
    let backup = engine(&sys);
    backup.record_restore_point("api", "skipped_recent", Some(3), "ya había uno").unwrap();
    *sys.fail_remove_app.lock().unwrap() = true;
    let playbook = load(json!([{ "type": "remove_app", "package": "Microsoft.BingNews" }, tweak("system.gamemode.enable")])).unwrap();
    let confirmed = Options { confirm_irreversible: true, ..Options::default() };
    let report = go(&playbook, &backup, &ryzen(), true, &confirmed);
    assert_eq!(outcomes(&report), [StepOutcome::Failed, StepOutcome::Applied], "un fallo no frena el resto");
    assert!(report.steps[0].detail.as_deref().unwrap().contains("no pudo"));
}

#[test]
fn una_app_ya_quitada_para_todos_no_cuenta_como_fallo() {
    // Caso real: Remove-Bloat la quitó, pero HKCU aún la listaba.
    let sys = machine("playbook_app_stale");
    let backup = engine(&sys);
    *sys.stale_packages.lock().unwrap() = true;
    let playbook = load(json!([{ "type": "remove_app", "package": "Microsoft.BingNews" }])).unwrap();
    let options = Options { confirm_irreversible: true, fresh_install: true, ..Options::default() };
    let report = go(&playbook, &backup, &ryzen(), true, &options);
    assert_eq!(outcomes(&report), [StepOutcome::Unchanged], "{:#?}", report.steps);
}

#[test]
fn lo_avanzado_solo_con_confirmacion_en_dos_pasos() {
    let sys = machine("playbook_run_avanzado");
    let backup = engine(&sys);
    let playbook = load(json!([tweak("system.cpu.disable_mitigations")])).unwrap();
    let before = sys.dump_registry();
    let report = go(&playbook, &backup, &ryzen(), true, &Options::default());
    assert_eq!(outcomes(&report), [StepOutcome::Skipped]);
    assert_eq!(sys.dump_registry(), before);

    let confirmed = Options { confirm_advanced: true, ..Options::default() };
    assert_eq!(outcomes(&go(&playbook, &backup, &ryzen(), true, &confirmed)), [StepOutcome::Applied]);
    assert!(catalog::revert("system.cpu.disable_mitigations", &backup).is_ok());
    assert_eq!(sys.dump_registry(), before);
}

#[test]
fn cada_paso_se_revalida_en_el_momento() {
    let sys = machine("playbook_revalida");
    let backup = engine(&sys);
    // Lo que otro ajuste ya respaldó no se pisa.
    catalog::apply("power.plan.kael_competitive", &backup, &ryzen(), true).unwrap();
    let playbook = load(json!([
        { "type": "power_plan", "plan": "balanced" },
        tweak("gpu.nvidia.max_performance"),
        tweak("system.gamemode.enable"),
    ]))
    .unwrap();
    let report = go(&playbook, &backup, &ryzen(), true, &Options::default());
    assert_eq!(
        outcomes(&report),
        [StepOutcome::Skipped, StepOutcome::Skipped, StepOutcome::Applied],
        "{:#?}",
        report.steps
    );
    assert!(report.steps[0].detail.as_deref().unwrap().contains("respaldado"));
    assert_ne!(sys.mem().active, BALANCED);

    // El hardware se mira en el momento de ejecutar, no solo al enseñar la vista previa.
    let x3d = fake_profile(fake_cpu(CpuVendor::Amd, false, &[(8, 2, 0, 96), (8, 2, 0, 32)]), &[0x1002], 26200);
    let high = load(json!([{ "type": "power_plan", "plan": "high_performance" }])).unwrap();
    let report = go(&high, &engine(&machine("playbook_revalida_x3d")), &x3d, true, &Options::default());
    assert_eq!(outcomes(&report), [StepOutcome::Skipped]);
    assert!(report.steps[0].detail.as_deref().unwrap().contains("X3D"));
}

#[test]
fn el_fondo_de_kaelos_viene_en_la_app_se_instala_y_se_deshace() {
    let sys = machine("playbook_fondo_kaelos");
    let backup = engine(&sys);
    let playbook = load(json!([{ "type": "wallpaper", "bundled": "kaelos" }])).unwrap();
    let before = sys.dump_registry();
    let expected = r"C:\Fake\KaelOS\branding\kaelos_desktop_4k.png";

    // La vista previa enseña la ruta final y no instala nada.
    let preview = view(&playbook, &backup, &ryzen(), true);
    assert_eq!(preview.items[0].status, ItemStatus::WillChange, "{:#?}", preview.items[0]);
    assert_eq!(*sys.bundled_wallpaper_installs.lock().unwrap(), 0);
    assert_eq!(sys.dump_registry(), before);

    let report = go(&playbook, &backup, &ryzen(), true, &Options::default());
    assert_eq!(outcomes(&report), [StepOutcome::Applied], "{:#?}", report.steps);
    assert_eq!(*sys.bundled_wallpaper_installs.lock().unwrap(), 1);
    assert_eq!(text_at(&sys, Hive::HKCU, WALLPAPER, "WallPaper").as_deref(), Some(expected));
    assert_eq!(text_at(&sys, Hive::HKCU, WALLPAPER, "WallpaperStyle").as_deref(), Some("10"));
    assert!(*sys.desktop_refreshes.lock().unwrap().last().unwrap());
    // Con el respaldo de siempre: deshacer deja el Registro como estaba.
    assert!(backup.restore_all().unwrap().failed.is_empty());
    assert_eq!(sys.dump_registry(), before);
}

#[test]
fn solo_existe_el_fondo_incluido_kaelos_y_no_se_mezcla_con_otras_formas() {
    for bad in [
        json!({ "type": "wallpaper", "bundled": "otro" }),
        json!({ "type": "wallpaper", "bundled": r"C:\evil.png" }),
        json!({ "type": "wallpaper", "bundled": "kaelos", "color": "#000000" }),
        json!({ "type": "wallpaper", "bundled": "kaelos", "chooseImage": true }),
        json!({ "type": "wallpaper", "bundled": "KAELOS" }),
    ] {
        assert!(load(json!([bad.clone()])).is_err(), "{bad}");
    }
    assert!(load(json!([{ "type": "wallpaper", "bundled": "kaelos" }])).is_ok());
}

#[test]
fn renombrar_un_equipo_de_dominio_no_aplica() {
    let sys = machine("playbook_dominio");
    sys.seed_key(Hive::HKLM, r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters").set_value("Domain", &"corp.ejemplo.test").unwrap();
    let playbook = load(json!([{ "type": "computer_name", "name": "KAEL-PC" }])).unwrap();
    let before = sys.dump_registry();
    let report = go(&playbook, &engine(&sys), &ryzen(), true, &Options::default());
    assert_eq!(outcomes(&report), [StepOutcome::Skipped]);
    assert!(report.steps[0].detail.as_deref().unwrap().contains("dominio"));
    assert_eq!(sys.dump_registry(), before);
}

#[test]
fn un_valor_de_otro_tipo_se_restaura_igual() {
    let sys = machine("playbook_fallo_parcial");
    let backup = engine(&sys);
    let before = sys.dump_registry();
    let playbook = load(json!([{ "type": "wallpaper", "bundled": "kaelos" }])).unwrap();
    // Un valor del mismo nombre pero de otro tipo se sustituye y se restaura igual.
    sys.seed_key(Hive::HKCU, WALLPAPER).set_value("WallPaper", &7u32).unwrap();
    let with_dword = sys.dump_registry();
    assert_ne!(with_dword, before);
    let report = go(&playbook, &backup, &ryzen(), true, &Options::default());
    assert_eq!(outcomes(&report), [StepOutcome::Applied]);
    assert!(backup.restore_all().unwrap().failed.is_empty());
    assert_eq!(sys.dump_registry(), with_dword, "el tipo original (DWORD) vuelve igual");
}

#[test]
fn la_mega_optimizacion_se_aplica_y_se_deshace_entera() {
    let sys = machine("playbook_mega");
    let backup = engine(&sys);
    let options = Options { confirm_advanced: true, confirm_irreversible: true, fresh_install: true };
    let playbook = &builtins()[0];
    assert_eq!(playbook.info().id, "kael.mega.optimizacion", "es la opción principal");
    // Windows trae siempre esta clave; el sistema falso no.
    let (hive, path) = sys.reg_location(Hive::HKLM, r"SOFTWARE\Policies\Microsoft\Windows");
    hive.root().create_subkey(path).unwrap();
    let mut before = (sys.dump_registry(), sys.mem().clone());
    let news = |keys: &mut dyn Iterator<Item = &String>| keys.filter(|k| k.contains("Microsoft.BingNews_")).count();
    assert_eq!(news(&mut before.0.keys()), 1);

    let report = go(playbook, &backup, &ryzen(), true, &options);
    assert!(report.steps.iter().all(|s| s.outcome != StepOutcome::Failed), "{:#?}", report.steps);
    assert_eq!(text_at(&sys, Hive::HKCU, allowed::CLASSIC_MENU, "").as_deref(), Some(""), "menú clásico");
    assert_eq!(news(&mut sys.dump_registry().keys()), 0, "instalación nueva: se quita sin punto de restauración");
    // El plan propio deja el NVMe despierto hasta 60 s (solo sobremesa) y el MSI se aplica.
    let nvme = |setting: u128| sys.mem().schemes.values().any(|s| s.ac.get(&(0x0012ee47_9041_4b5d_9b77_535fba8b1442, setting)) == Some(&60_000));
    assert!(nvme(0xd639518a_e56d_4345_8af2_b9f32fb26109) && nvme(0xd3d55efd_c1ff_424e_9dc3_441be7833010), "NVMe en el plan propio");
    assert!(report.steps.iter().any(|s| s.title.contains("MSI") && s.outcome == StepOutcome::Applied), "{:#?}", report.steps);
    // Directivas, Game Bar y servicios de diagnóstico entran en el primer inicio.
    for name in ["Game Bar", "apps de la Tienda", "servicios de diagnóstico", "atajos de Teclas de filtro"] {
        assert!(report.steps.iter().any(|s| s.title.contains(name) && s.outcome == StepOutcome::Applied), "{name}: {:#?}", report.steps);
    }
    assert!(!sys.service_config("diagsvc").unwrap().unwrap().running, "diagsvc detenido");
    before.0.retain(|k, _| !k.contains("Microsoft.BingNews_")); // irreversible

    let undone = backup.restore_all().unwrap();
    assert!(undone.failed.is_empty(), "{undone:?}");
    assert_eq!((sys.dump_registry(), sys.mem().clone()), before, "el equipo vuelve a como estaba");
}

/// La Barra de juego se apaga con un ajuste reversible, pero no se desinstala: sin ella algunos juegos
/// piden una app para `ms-gamingoverlay` y los X3D de dos CCD pierden la detección de juegos.
#[test]
fn mega_no_desinstala_la_barra_de_juego() {
    let json = include_str!("../../../../data/playbooks/mega_optimizacion.json");
    assert!(!json.contains("Microsoft.XboxGamingOverlay"));
}
