//! Adaptadores de red físicos y DNS por interfaz. Nada de drivers, VPN, firewall
//! ni `hosts`.

use super::{dns_interface_key, parse_guid, NetAdapter, DNS_VALUE};
use std::io;
use windows::core::{s, w, GUID, PWSTR};
use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS, FARPROC};
use windows::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GetIfEntry2, DNS_INTERFACE_SETTINGS, DNS_INTERFACE_SETTINGS_VERSION1, DNS_SETTING_IPV6,
    DNS_SETTING_NAMESERVER, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
    IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::AF_UNSPEC;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY};
use winreg::RegKey;

/// `InterfaceAndOperStatusFlags`, bit 0: `HardwareInterface`.
const HARDWARE_INTERFACE: u8 = 1;

pub(super) fn adapters() -> io::Result<Vec<NetAdapter>> {
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 16 * 1024u32;
    let mut buf: Vec<u64>;
    loop {
        buf = vec![0u64; (size as usize).div_ceil(8)];
        let head = buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
        // SAFETY: `head` apunta a `size` bytes de `buf`, alineados a 8.
        let code = unsafe { GetAdaptersAddresses(u32::from(AF_UNSPEC.0), flags, None, Some(head), &mut size) };
        if code == ERROR_SUCCESS.0 {
            break;
        }
        if code != ERROR_BUFFER_OVERFLOW.0 {
            return Err(io::Error::from_raw_os_error(code as i32));
        }
    }
    let mut out = Vec::new();
    let mut next = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    while !next.is_null() {
        // SAFETY: no es nulo y apunta dentro de `buf`, que Windows ha rellenado y que no cambia hasta salir.
        let a = unsafe { &*next };
        next = a.Next;
        let wired_or_wifi = a.IfType == IF_TYPE_ETHERNET_CSMACD || a.IfType == IF_TYPE_IEEE80211;
        if !wired_or_wifi || a.OperStatus != IfOperStatusUp {
            continue;
        }
        let mut row = MIB_IF_ROW2 { InterfaceLuid: a.Luid, ..Default::default() };
        // SAFETY: `row` lleva el LUID que se busca y vive durante la llamada.
        if unsafe { GetIfEntry2(&mut row) } != ERROR_SUCCESS
            || row.InterfaceAndOperStatusFlags._bitfield & HARDWARE_INTERFACE == 0
        {
            continue; // virtual (Hyper-V, VirtualBox, TAP de VPN…)
        }
        // SAFETY: texto acabado en 0 dentro de `buf`.
        let guid = unsafe { a.AdapterName.to_string() }.unwrap_or_default();
        if parse_guid(&guid).is_none() {
            continue;
        }
        // SAFETY: texto acabado en 0 dentro de `buf`.
        let name = unsafe { a.FriendlyName.to_string() }.unwrap_or_default();
        out.push(NetAdapter { guid, name });
    }
    Ok(out)
}

pub(super) fn dns_servers(guid: &str, ipv6: bool) -> io::Result<String> {
    if parse_guid(guid).is_none() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "GUID de interfaz no válido"));
    }
    let read = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(dns_interface_key(guid, ipv6), KEY_READ | KEY_WOW64_64KEY)
        .and_then(|k| k.get_value::<String, _>(DNS_VALUE));
    match read {
        Ok(v) => Ok(v),
        // Sin clave o sin valor: la interfaz usa DNS automático.
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e),
    }
}

/// Carga en tiempo de ejecución desde System32: una importación estática de
/// `SetInterfaceDnsSettings` impediría arrancar en Windows 10 anterior a 2004.
fn system_proc(library: windows::core::PCWSTR, name: windows::core::PCSTR) -> io::Result<unsafe extern "system" fn() -> isize> {
    // SAFETY: `library` es una `w!` y solo se busca en System32.
    let module = unsafe { LoadLibraryExW(library, None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
        .map_err(|e| io::Error::other(e.message()))?;
    // SAFETY: `name` es una `s!` y `module` no se descarga nunca: la función vale todo el programa.
    let proc: FARPROC = unsafe { GetProcAddress(module, name) };
    proc.ok_or_else(|| io::Error::new(io::ErrorKind::Unsupported, "esta versión de Windows no ofrece la función de red necesaria"))
}

type SetInterfaceDnsSettingsFn = unsafe extern "system" fn(GUID, *const DNS_INTERFACE_SETTINGS) -> u32;

pub(super) fn set_dns_servers(guid: &str, ipv6: bool, servers: &str) -> io::Result<()> {
    let id = parse_guid(guid).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "GUID de interfaz no válido"))?;
    let proc = system_proc(w!("iphlpapi.dll"), s!("SetInterfaceDnsSettings"))?;
    // SAFETY: es la firma documentada en netioapi.h.
    let set: SetInterfaceDnsSettingsFn = unsafe { std::mem::transmute(proc) };
    let mut list: Vec<u16> = servers.encode_utf16().chain(std::iter::once(0)).collect();
    let mut flags = DNS_SETTING_NAMESERVER;
    if ipv6 {
        flags |= DNS_SETTING_IPV6;
    }
    let settings = DNS_INTERFACE_SETTINGS {
        Version: DNS_INTERFACE_SETTINGS_VERSION1,
        Flags: u64::from(flags),
        // Cadena vacía = volver a DNS automático.
        NameServer: PWSTR(list.as_mut_ptr()),
        ..Default::default()
    };
    // SAFETY: `list` acaba en 0, y tanto ella como `settings` viven durante la llamada.
    let code = unsafe { set(GUID::from_u128(id), &settings) };
    if code != ERROR_SUCCESS.0 {
        return Err(io::Error::from_raw_os_error(code as i32));
    }
    // La caché puede conservar respuestas del servidor anterior.
    let _ = flush_dns();
    Ok(())
}

/// Lo mismo que `ipconfig /flushdns`, sin lanzar procesos externos.
pub(super) fn flush_dns() -> io::Result<()> {
    let proc = system_proc(w!("dnsapi.dll"), s!("DnsFlushResolverCache"))?;
    // SAFETY: es la firma de `DnsFlushResolverCache`: sin parámetros, devuelve un `BOOL`.
    let flush: unsafe extern "system" fn() -> i32 = unsafe { std::mem::transmute(proc) };
    // SAFETY: sin parámetros.
    if unsafe { flush() } == 0 {
        return Err(io::Error::other("Windows no pudo vaciar la caché de DNS"));
    }
    Ok(())
}
