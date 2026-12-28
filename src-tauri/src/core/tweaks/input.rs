//! Latencia e Input: ratón y teclado.
//! Todo en `HKCU`: preferencias del usuario de la sesión, se aplican al volver
//! a iniciar sesión.

use crate::core::backup::{utf16_text, Hive};
use crate::core::platform::SystemApi;
use crate::core::tweaks::change::read_value;
use crate::core::tweaks::registry::{meta_with, write, DesiredValue, RegistryTweak};
use crate::core::tweaks::{Change, Meta, OptimizationTweak, Requirements, RiskLevel, TweakError};
use winreg::enums::REG_SZ;

const MOUSE: &str = r"Control Panel\Mouse";

/// «Mejorar la precisión del puntero» desactivado: de serie "1" / "6" / "10".
pub const MOUSE_ACCELERATION: RegistryTweak = RegistryTweak {
    meta: meta_with("input.mouse.acceleration", RiskLevel::Safe, false, Requirements::NONE),
    writes: &[
        write(Hive::HKCU, MOUSE, "MouseSpeed", DesiredValue::Sz("0")),
        write(Hive::HKCU, MOUSE, "MouseThreshold1", DesiredValue::Sz("0")),
        write(Hive::HKCU, MOUSE, "MouseThreshold2", DesiredValue::Sz("0")),
    ],
};

/// Velocidad del puntero en la marca 6 de 11 (`MouseSensitivity` = "10"): un píxel
/// por cada cuenta del sensor, sin multiplicar ni saltarse cuentas. Es el valor de serie: repara, no optimiza.
pub const MOUSE_SPEED_1TO1: RegistryTweak = RegistryTweak {
    meta: meta_with("input.mouse.speed_1to1", RiskLevel::Safe, false, Requirements::NONE),
    writes: &[write(Hive::HKCU, MOUSE, "MouseSensitivity", DesiredValue::Sz("10"))],
};

const KEYBOARD: &str = r"Control Panel\Keyboard";

/// Repetición de teclas: retardo mínimo ("0"; de serie "1") y velocidad máxima ("31", la de serie).
pub const KEYBOARD_REPEAT: RegistryTweak = RegistryTweak {
    meta: meta_with("input.keyboard.repeat", RiskLevel::Safe, false, Requirements::NONE),
    writes: &[
        write(Hive::HKCU, KEYBOARD, "KeyboardDelay", DesiredValue::Sz("0")),
        write(Hive::HKCU, KEYBOARD, "KeyboardSpeed", DesiredValue::Sz("31")),
    ],
};

/// Colas de entrada de los drivers de clase (de serie 100 paquetes). 50 es el valor
/// que ya usaba KaelOS; no se baja más para no perder paquetes con ratones de 4–8 kHz.
pub const MOUSE_QUEUE: RegistryTweak = RegistryTweak {
    meta: meta_with("input.mouse.queue_size", RiskLevel::Moderate, true, Requirements::NONE),
    writes: &[write(
        Hive::HKLM,
        r"SYSTEM\CurrentControlSet\Services\mouclass\Parameters",
        "MouseDataQueueSize",
        DesiredValue::Dword(50),
    )],
};

pub const KEYBOARD_QUEUE: RegistryTweak = RegistryTweak {
    meta: meta_with("input.keyboard.queue_size", RiskLevel::Moderate, true, Requirements::NONE),
    writes: &[write(
        Hive::HKLM,
        r"SYSTEM\CurrentControlSet\Services\kbdclass\Parameters",
        "KeyboardDataQueueSize",
        DesiredValue::Dword(50),
    )],
};

const STICKY_KEYS: &str = r"Control Panel\Accessibility\StickyKeys";
/// Valor de serie: atajo (`SKF_HOTKEYACTIVE`, bit 0x4) activo.
const STICKY_DEFAULT: &str = "510";
/// El mismo valor sin el bit del atajo.
const STICKY_NO_HOTKEY: &str = "506";

/// Quita el atajo de pulsar Mayús cinco veces. Solo sobre la configuración de
/// serie: cualquier otro valor es una elección de accesibilidad del usuario.
pub struct StickyKeysTweak {
    meta: Meta,
}

pub const STICKY_KEYS_SHORTCUT: StickyKeysTweak = StickyKeysTweak {
    meta: meta_with("input.sticky_keys.shortcut", RiskLevel::Safe, false, Requirements::NONE),
};

impl OptimizationTweak for StickyKeysTweak {
    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn changes(&self, _sys: &dyn SystemApi) -> Result<Vec<Change>, TweakError> {
        Ok(vec![Change::registry(Hive::HKCU, STICKY_KEYS, "Flags", DesiredValue::Sz(STICKY_NO_HOTKEY), false)])
    }

    fn blocked(&self, sys: &dyn SystemApi) -> Result<Option<String>, TweakError> {
        let current = read_value(sys, Hive::HKCU, STICKY_KEYS, "Flags").map_err(TweakError::io(self.id()))?;
        Ok(match current {
            None => None,
            Some(raw) if raw.vtype == REG_SZ && utf16_text(&raw.bytes).trim() == STICKY_DEFAULT => None,
            Some(_) => Some(
                "Las Teclas especiales tienen una configuración personalizada: cámbiala desde Accesibilidad para no perderla."
                    .into(),
            ),
        })
    }
}

/// Bits comunes a las cuatro estructuras de accesibilidad de Win32: función encendida y atajo activo.
const FEATURE_ON: u32 = 0x1;
const HOTKEY_ACTIVE: u32 = 0x4;
/// (clave, valor sin el atajo si Windows no tiene ninguno guardado).
const OTHER_HOTKEYS: [(&str, &str); 4] = [
    (r"Control Panel\Accessibility\Keyboard Response", "122"),
    (r"Control Panel\Accessibility\ToggleKeys", "58"),
    (r"Control Panel\Accessibility\HighContrast", "122"),
    (r"Control Panel\Accessibility\MouseKeys", "58"),
];

/// Quita los demás atajos de accesibilidad que abren ventanas en pleno juego:
/// mantener Mayús derecha 8 s (Teclas de filtro), Bloq Num 5 s (Teclas de
/// alternancia), Alt+Mayús+Impr Pant (Alto contraste) y Alt+Mayús+Bloq Num
/// (Teclas del mouse). Solo apaga el bit del atajo y conserva los demás (los valores de
/// serie cambian entre compilaciones); si el usuario usa alguna función, no toca nada.
pub struct AccessibilityHotkeysTweak {
    meta: Meta,
}

pub const ACCESSIBILITY_HOTKEYS: AccessibilityHotkeysTweak = AccessibilityHotkeysTweak {
    meta: Meta { id: "input.accessibility.hotkeys", risk: RiskLevel::Safe, anticheat_safe: true, requirements: Requirements::NONE, needs_reboot: false },
};

impl OptimizationTweak for AccessibilityHotkeysTweak {
    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn changes(&self, _sys: &dyn SystemApi) -> Result<Vec<Change>, TweakError> {
        Ok(OTHER_HOTKEYS
            .iter()
            .map(|(path, absent)| {
                Change::registry(Hive::HKCU, path, "Flags", DesiredValue::SzClearBits { bits: HOTKEY_ACTIVE, absent }, false)
            })
            .collect())
    }

    fn blocked(&self, sys: &dyn SystemApi) -> Result<Option<String>, TweakError> {
        for (path, _) in OTHER_HOTKEYS {
            let current = read_value(sys, Hive::HKCU, path, "Flags").map_err(TweakError::io(self.id()))?;
            let ok = current.is_none_or(|raw| {
                raw.vtype == REG_SZ && utf16_text(&raw.bytes).trim().parse::<u32>().is_ok_and(|n| n & FEATURE_ON == 0)
            });
            if !ok {
                return Ok(Some(
                    "Tienes encendida alguna función de accesibilidad: cambia sus atajos desde Configuración › Accesibilidad."
                        .into(),
                ));
            }
        }
        Ok(None)
    }
}
