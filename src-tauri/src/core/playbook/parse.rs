//! De bytes no confiables a `Playbook`. Todo o nada: una acción o un campo
//! desconocido, un dato fuera de lista o una repetición rechazan el fichero
//! entero. No lee ni escribe nada del sistema.
//!
//! El esquema no tiene ningún campo para comandos, scripts, ejecutables, rutas de
//! archivo, Microsoft Defender ni confirmaciones: lo que no se puede expresar no
//! se puede pedir. Las confirmaciones las da el usuario en la app.

use crate::core::backup::Hive;
use crate::core::playbook::allowed::{self, PlanChoice};
use crate::core::playbook::model::{Info, Mode, OemField, Playbook, Step};
use crate::core::playbook::PlaybookError;
use crate::core::tweaks::catalog;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeSet;

pub const FORMAT_VERSION: u64 = 1;
pub const MAX_BYTES: usize = 64 * 1024;
pub const MAX_ACTIONS: usize = 150;
const MAX_PROBLEMS: usize = 20;

// ───────────────────────────── Forma del JSON ─────────────────────────────

/// Se lee primero para poder decir «versión no admitida» en vez de un error de
/// esquema. Ignora el resto a propósito.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Header {
    format_version: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Document {
    #[allow(dead_code)] // Ya comprobada con `Header`.
    format_version: u64,
    id: String,
    name: String,
    description: String,
    author: String,
    version: String,
    actions: Vec<Action>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase", deny_unknown_fields)]
enum Action {
    Tweak { id: String },
    Registry { hive: Hive, path: String, value: String, data: Data },
    DisableService { name: String },
    PowerPlan { plan: PlanChoice },
    RemoveApp { package: String },
    Theme { apps: Option<Mode>, system: Option<Mode>, transparency: Option<bool> },
    Wallpaper { bundled: String },
    OemInfo {
        manufacturer: Option<String>,
        model: Option<String>,
        support_hours: Option<String>,
        support_phone: Option<String>,
        support_url: Option<String>,
    },
    ComputerName { name: String },
}

/// `{"dword": 1}` o `{"string": "0"}`: exactamente una de las dos.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Data {
    Dword(u32),
    String(String),
}

// ───────────────────────────── Textos ─────────────────────────────

/// Controles y caracteres invisibles o que invierten la dirección del texto:
/// harían que la vista previa no enseñara lo que de verdad hay.
pub(crate) fn is_deceptive(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}' | '\u{E0000}'..='\u{E007F}')
}

/// Texto ajeno citado en un mensaje de error: limpio y corto.
pub(crate) fn quoted(text: &str, limit: usize) -> String {
    let mut out: String = text.chars().filter(|c| !is_deceptive(*c)).take(limit).collect();
    if text.chars().count() > limit {
        out.push('…');
    }
    out
}

#[derive(Default)]
struct Problems(Vec<String>);

impl Problems {
    fn add(&mut self, message: String) {
        if self.0.len() < MAX_PROBLEMS {
            self.0.push(message);
        }
    }

    fn text(&mut self, field: &str, value: &str, max: usize) {
        if value.trim().is_empty() {
            self.add(format!("{field}: no puede estar vacío"));
        } else if value.chars().count() > max {
            self.add(format!("{field}: supera los {max} caracteres"));
        } else if value.chars().any(is_deceptive) {
            self.add(format!("{field}: contiene caracteres de control o invisibles"));
        }
    }
}

pub(super) fn valid_id(id: &str) -> bool {
    (3..=64).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_'))
        && id.starts_with(|c: char| c.is_ascii_alphanumeric())
}

fn valid_version(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
}

/// Reglas de nombre NetBIOS: 1–15, letras, cifras y guiones; no solo cifras.
fn valid_computer_name(name: &str) -> bool {
    (1..=15).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.bytes().all(|b| b.is_ascii_digit())
}

// ───────────────────────────── Acciones ─────────────────────────────

/// Traduce una acción a su paso y devuelve las claves que no pueden repetirse.
fn step(action: Action, problems: &mut Problems) -> Option<(Step, Vec<(String, &'static str)>)> {
    Some(match action {
        Action::Tweak { id } => {
            let Ok(tweak) = catalog::handler(&id) else {
                problems.add(format!("no existe el tweak «{}»", quoted(&id, 60)));
                return None;
            };
            let mut keys = vec![(format!("tweak:{}", tweak.id()), "el mismo tweak aparece dos veces")];
            if let Some(group) = tweak.group() {
                keys.push((format!("grupo:{group}"), "hay dos opciones excluyentes del mismo grupo"));
            }
            (Step::Tweak(tweak.id()), keys)
        }
        Action::Registry { hive, path, value, data } => {
            let Some(setting) = allowed::registry(hive, &path, &value) else {
                problems.add(format!(
                    "ubicación del Registro no permitida: {}\\{} | {}",
                    hive.as_str(),
                    quoted(&path, 90),
                    quoted(&value, 40)
                ));
                return None;
            };
            let desired = match data {
                Data::Dword(n) => setting.dword(n),
                Data::String(s) => setting.text(&s),
            };
            let Some(desired) = desired else {
                problems.add(format!("{}: tipo o dato no admitido", setting.value));
                return None;
            };
            let key = format!("reg:{}:{}:{}", setting.hive.as_str(), setting.path, setting.value);
            (Step::Registry { setting, value: desired }, vec![(key, "el mismo valor del Registro aparece dos veces")])
        }
        Action::DisableService { name } => {
            let Some(choice) = allowed::service(&name) else {
                problems.add(format!("servicio no permitido: «{}»", quoted(&name, 60)));
                return None;
            };
            (Step::DisableService(choice), vec![(format!("svc:{}", choice.name), "el mismo servicio aparece dos veces")])
        }
        Action::PowerPlan { plan } => (Step::PowerPlan(plan), vec![("plan".into(), "solo puede haber un plan de energía")]),
        Action::RemoveApp { package } => {
            let Some(choice) = allowed::app_package(&package) else {
                problems.add(format!("aplicación que no se puede quitar: «{}»", quoted(&package, 60)));
                return None;
            };
            (Step::RemoveApp(choice), vec![(format!("app:{}", choice.package), "la misma aplicación aparece dos veces")])
        }
        Action::Theme { apps, system, transparency } => {
            if apps.is_none() && system.is_none() && transparency.is_none() {
                problems.add("theme: no cambia nada".into());
                return None;
            }
            (Step::Theme { apps, system, transparency }, vec![("theme".into(), "solo puede haber un tema")])
        }
        Action::Wallpaper { bundled } => {
            if bundled != crate::core::branding::WALLPAPER_ID {
                problems.add("wallpaper: solo existe `bundled: \"kaelos\"`".into());
                return None;
            }
            (Step::Wallpaper, vec![("wallpaper".into(), "solo puede haber un fondo")])
        }
        Action::OemInfo { manufacturer, model, support_hours, support_phone, support_url } => {
            if let Some(url) = &support_url {
                if !url.strip_prefix("https://").is_some_and(|rest| !rest.is_empty())
                    || !url.bytes().all(|b| b.is_ascii_graphic())
                {
                    problems.add("oem_info.supportUrl: debe ser una dirección https:// sin espacios".into());
                }
            }
            let fields: Vec<(OemField, String)> = [
                (OemField::Manufacturer, manufacturer),
                (OemField::Model, model),
                (OemField::SupportHours, support_hours),
                (OemField::SupportPhone, support_phone),
                (OemField::SupportUrl, support_url),
            ]
            .into_iter()
            .filter_map(|(field, value)| value.map(|v| (field, v)))
            .collect();
            if fields.is_empty() {
                problems.add("oem_info: no cambia nada".into());
                return None;
            }
            for (field, value) in &fields {
                let max = if *field == OemField::SupportUrl { 200 } else { 64 };
                problems.text(&format!("oem_info.{}", field.value_name()), value, max);
            }
            (Step::OemInfo(fields), vec![("oem".into(), "solo puede haber un bloque de datos OEM")])
        }
        Action::ComputerName { name } => {
            if !valid_computer_name(&name) {
                problems.add(format!(
                    "computer_name: «{}» no es válido (1–15 letras, cifras o guiones; no solo cifras)",
                    quoted(&name, 30)
                ));
                return None;
            }
            (Step::ComputerName(name), vec![("equipo".into(), "solo puede haber un nombre de equipo")])
        }
    })
}

// ───────────────────────────── Entrada ─────────────────────────────

fn syntax(error: serde_json::Error) -> PlaybookError {
    PlaybookError::Syntax(quoted(&error.to_string(), 300))
}

pub fn parse(bytes: &[u8]) -> Result<Playbook, PlaybookError> {
    if bytes.len() > MAX_BYTES {
        return Err(PlaybookError::TooLarge);
    }
    // El Bloc de notas de Windows puede anteponer la marca UTF-8.
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    // `serde` también aceptaría listas posicionales en lugar de objetos.
    let shape: Value = serde_json::from_slice(bytes).map_err(syntax)?;
    let actions = shape.get("actions").and_then(Value::as_array);
    if !shape.is_object() || actions.is_some_and(|list| !list.iter().all(Value::is_object)) {
        return Err(PlaybookError::Syntax("el playbook y cada acción deben ser objetos JSON".into()));
    }
    let header: Header = serde_json::from_slice(bytes).map_err(syntax)?;
    if header.format_version != FORMAT_VERSION {
        return Err(PlaybookError::UnsupportedVersion(header.format_version));
    }
    let document: Document = serde_json::from_slice(bytes).map_err(syntax)?;
    if document.actions.len() > MAX_ACTIONS {
        return Err(PlaybookError::Invalid(vec![format!("más de {MAX_ACTIONS} acciones")]));
    }

    let mut problems = Problems::default();
    if !valid_id(&document.id) {
        problems.add("id: usa de 3 a 64 minúsculas, cifras, puntos o guiones".into());
    }
    if !valid_version(&document.version) {
        problems.add("version: usa el formato 1.0.0".into());
    }
    problems.text("name", &document.name, 80);
    problems.text("description", &document.description, 500);
    problems.text("author", &document.author, 60);
    if document.actions.is_empty() {
        problems.add("no tiene ninguna acción".into());
    }

    let mut seen = BTreeSet::new();
    let mut steps = Vec::with_capacity(document.actions.len());
    for (index, action) in document.actions.into_iter().enumerate() {
        let mut local = Problems::default();
        if let Some((step, keys)) = step(action, &mut local) {
            for (key, message) in keys {
                if !seen.insert(key) {
                    local.add(message.into());
                }
            }
            steps.push(step);
        }
        for message in local.0 {
            problems.add(format!("acción {}: {message}", index + 1));
        }
    }
    if !problems.0.is_empty() {
        return Err(PlaybookError::Invalid(problems.0));
    }
    Ok(Playbook {
        info: Info {
            id: document.id,
            name: document.name,
            description: document.description,
            author: document.author,
            version: document.version,
        },
        steps,
    })
}
