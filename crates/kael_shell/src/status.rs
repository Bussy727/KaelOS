//! Lecturas de la barra: todas de solo consulta, sin escribir nada en el sistema.

use windows::Win32::Foundation::FILETIME;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::AF_UNSPEC;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId};


#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Net {
    None,
    Ethernet,
    Wifi,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Status {
    /// «20:51».
    pub clock: String,
    /// «dom 21 dic».
    pub date: String,
    pub cpu: u8,
    /// Memoria en uso, 0–100.
    pub ram: u8,
    pub net: Net,
    /// Volumen 0–100 y silencio.
    pub volume: Option<(u8, bool)>,
    /// Batería: porcentaje y si está cargando; `None` en sobremesa.
    pub battery: Option<(u8, bool)>,
}

/// Altavoz predeterminado (se vuelve a buscar en cada uso: puede cambiar).
pub struct Audio(Option<IMMDeviceEnumerator>);

impl Audio {
    pub fn new() -> Self {
        // SAFETY: identificador del SDK; el tipo de la interfaz lo comprueba COM. Sin COM iniciado, devuelve error.
        Self(unsafe { crate::log::check("MMDeviceEnumerator", CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)).ok() })
    }

    fn endpoint(&self) -> Option<IAudioEndpointVolume> {
        // SAFETY: interfaz COM viva mientras exista `self`; los parámetros opcionales van a nulo.
        unsafe {
            let dev = self.0.as_ref()?.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
            dev.Activate(CLSCTX_ALL, None).ok()
        }
    }

    /// Nivel 0–100 y silencio.
    pub fn get(&self) -> Option<(u8, bool)> {
        let vol = self.endpoint()?;
        // SAFETY: `vol` es una interfaz COM viva hasta el final de la función.
        unsafe {
            let level = vol.GetMasterVolumeLevelScalar().ok()?;
            Some(((level * 100.0).round() as u8, vol.GetMute().ok()?.as_bool()))
        }
    }

    pub fn set_level(&self, level: f32) {
        if let Some(vol) = self.endpoint() {
            // SAFETY: `vol` está vivo; el puntero nulo es el contexto del aviso, que es opcional.
            unsafe {
                let _ = vol.SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), std::ptr::null());
                if level > 0.0 {
                    let _ = vol.SetMute(false, std::ptr::null());
                }
            }
        }
    }

    pub fn toggle_mute(&self) {
        if let (Some(vol), Some((_, muted))) = (self.endpoint(), self.get()) {
            // SAFETY: como en `set_level`.
            unsafe { let _ = vol.SetMute(!muted, std::ptr::null()); }
        }
    }
}

pub struct Sampler {
    audio: Audio,
    last_cpu: Option<(u64, u64)>,
}

impl Sampler {
    pub fn new() -> Self {
        Self { audio: Audio::new(), last_cpu: None }
    }

    pub fn read(&mut self) -> Status {
        // SAFETY: sin parámetros.
        let t = unsafe { GetLocalTime() };
        Status {
            clock: format!("{:02}:{:02}", t.wHour, t.wMinute),
            date: date_text(t.wDayOfWeek, t.wDay, t.wMonth),
            cpu: self.cpu(),
            ram: read_ram(),
            net: read_net(),
            volume: self.audio.get(),
            battery: read_battery(),
        }
    }

    fn cpu(&mut self) -> u8 {
        let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        // SAFETY: las tres `FILETIME` viven durante la llamada.
        if unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.is_err() {
            return 0;
        }
        let ft = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
        // `kernel` incluye el tiempo en reposo.
        let now = (ft(idle), ft(kernel) + ft(user));
        let pct = self.last_cpu.map_or(0, |prev| cpu_percent(prev, now));
        self.last_cpu = Some(now);
        pct
    }
}

/// Uso de CPU entre dos lecturas `(reposo, total)`.
pub fn cpu_percent(prev: (u64, u64), now: (u64, u64)) -> u8 {
    let idle = now.0.saturating_sub(prev.0);
    let total = now.1.saturating_sub(prev.1);
    if total == 0 {
        return 0;
    }
    (100 - (idle.min(total) * 100 / total)) as u8
}

/// «dom 21 dic» (`dow` 0 = domingo, como `SYSTEMTIME`).
pub fn date_text(dow: u16, day: u16, month: u16) -> String {
    const D: [&str; 7] = ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"];
    const M: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
    let d = D.get(dow as usize).copied().unwrap_or("");
    let m = M.get((month as usize).wrapping_sub(1)).copied().unwrap_or("");
    format!("{d} {day} {m}")
}

/// Tiempo encendido: «45 min», «3 h 12 min», «2 d 4 h».
pub fn uptime_text(ms: u64) -> String {
    let min = ms / 60_000;
    let (d, h, m) = (min / 1440, min / 60 % 24, min % 60);
    match (d, h) {
        (0, 0) => format!("{m} min"),
        (0, _) => format!("{h} h {m} min"),
        _ => format!("{d} d {h} h"),
    }
}

pub fn uptime() -> String {
    // SAFETY: sin parámetros.
    uptime_text(unsafe { GetTickCount64() })
}

fn read_ram() -> u8 {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: `m` lleva su tamaño en `dwLength` y vive durante la llamada.
    if unsafe { GlobalMemoryStatusEx(&mut m) }.is_err() {
        return 0;
    }
    m.dwMemoryLoad.min(100) as u8
}

/// Título de la ventana activa para la barra: `None` si es del propio shell (se deja el anterior),
/// «Escritorio» para el escritorio. `GetWindowTextW` no envía mensajes a ventanas de otros
/// procesos (lee el título que guarda Windows): una app colgada no puede bloquear la barra.
pub fn active_title() -> Option<String> {
    // SAFETY: `pid`, `class` y `buf` viven durante las llamadas, que reciben el tamaño de cada búfer.
    unsafe {
        let h = GetForegroundWindow();
        if h.is_invalid() {
            return Some(String::new());
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == std::process::id() {
            return None;
        }
        let mut class = [0u16; 32];
        let n = GetClassNameW(h, &mut class) as usize;
        if matches!(String::from_utf16_lossy(&class[..n]).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") {
            return Some("Escritorio".into());
        }
        let mut buf = [0u16; 512];
        let n = GetWindowTextW(h, &mut buf).max(0) as usize;
        Some(clean_title(&String::from_utf16_lossy(&buf[..n])))
    }
}

/// Una línea, sin espacios repetidos ni caracteres de control.
pub fn clean_title(s: &str) -> String {
    s.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Milisegundos hasta el siguiente cambio de minuto (al menos 1).
pub fn ms_to_next_minute(second: u16, ms: u16) -> u32 {
    (60_000u32.saturating_sub(second as u32 * 1000 + ms as u32)).max(1)
}

pub fn ms_to_next_minute_now() -> u32 {
    // SAFETY: sin parámetros.
    let t = unsafe { GetLocalTime() };
    ms_to_next_minute(t.wSecond, t.wMilliseconds)
}

fn read_net() -> Net {
    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 16 * 1024u32;
    let mut buf: Vec<u64> = Vec::new();
    for _ in 0..3 {
        buf.resize((size as usize).div_ceil(8), 0);
        let first = buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: `first` apunta a los `size` bytes de `buf`, alineados a 8 como pide la estructura.
        let r = unsafe { GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(first), &mut size) };
        if r == 111 {
            continue; // ERROR_BUFFER_OVERFLOW: `size` ya trae lo que hace falta.
        }
        if r != 0 {
            return Net::None;
        }
        let mut best = Net::None;
        let mut p = first as *const IP_ADAPTER_ADDRESSES_LH;
        // SAFETY: la lista está dentro de `buf`, que no se toca ni se suelta hasta salir, y acaba en nulo.
        while let Some(a) = unsafe { p.as_ref() } {
            // Solo adaptadores encendidos con puerta de enlace: descarta los virtuales sin salida.
            if a.OperStatus == IfOperStatusUp && !a.FirstGatewayAddress.is_null() {
                match a.IfType {
                    71 => best = if best == Net::Ethernet { best } else { Net::Wifi },
                    24 => {}
                    _ => best = Net::Ethernet,
                }
            }
            p = a.Next;
        }
        return best;
    }
    Net::None
}

fn read_battery() -> Option<(u8, bool)> {
    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: `s` vive durante la llamada.
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
    // 128 = sin batería, 255 = desconocido.
    if s.BatteryFlag & 128 != 0 || s.BatteryFlag == 255 || s.BatteryLifePercent > 100 {
        return None;
    }
    Some((s.BatteryLifePercent, s.ACLineStatus == 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fecha_uptime_y_titulos() {
        assert_eq!(date_text(0, 21, 12), "dom 21 dic");
        assert_eq!(date_text(6, 1, 1), "sáb 1 ene");
        assert_eq!(date_text(9, 1, 13), " 1 ", "valores fuera de rango no rompen");
        assert_eq!(uptime_text(59_999), "0 min");
        assert_eq!(uptime_text(45 * 60_000), "45 min");
        assert_eq!(uptime_text((3 * 60 + 12) * 60_000), "3 h 12 min");
        assert_eq!(uptime_text((2 * 1440 + 4 * 60 + 5) * 60_000), "2 d 4 h");
        assert_eq!(clean_title("  Vivaldi\r\n —   KaelOS\t"), "Vivaldi — KaelOS");
        assert_eq!(clean_title(""), "");
    }

    #[test]
    fn minuto_siguiente() {
        assert_eq!(ms_to_next_minute(0, 0), 60_000);
        assert_eq!(ms_to_next_minute(59, 999), 1);
        assert_eq!(ms_to_next_minute(30, 500), 29_500);
    }

    #[test]
    fn porcentaje_de_cpu() {
        assert_eq!(cpu_percent((0, 0), (75, 100)), 25);
        assert_eq!(cpu_percent((10, 10), (10, 10)), 0);
        assert_eq!(cpu_percent((0, 0), (200, 100)), 0);
    }
}
