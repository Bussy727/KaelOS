//! Dispositivos PCI presentes (SetupAPI) y capacidad HAGS (D3DKMT). Solo lectura.

use super::{PciClass, PciDevice};
use crate::core::hardware::detect_gpus;
use std::io;
use windows::core::{w, GUID};
use windows::Wdk::Graphics::Direct3D::{
    D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo, D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID,
    D3DKMT_QUERYADAPTERINFO, D3DKMT_WDDM_2_7_CAPS, KMTQAITYPE_WDDM_2_7_CAPS,
};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, SetupDiGetDeviceInstanceIdW,
    SetupDiGetDevicePropertyW, DIGCF_ALLCLASSES, DIGCF_PRESENT, HDEVINFO, SP_DEVINFO_DATA,
};
use windows::Win32::Devices::Properties::{DEVPKEY_Device_DeviceDesc, DEVPKEY_Device_FriendlyName, DEVPROPTYPE};
use windows::Win32::Foundation::{DEVPROPKEY, LUID};

const CLASS_DISPLAY: GUID = GUID::from_u128(0x4d36e968_e325_11ce_bfc1_08002be10318);
const CLASS_USB: GUID = GUID::from_u128(0x36fc9e60_c465_11cf_8056_444553540000);
/// `DEVPKEY_PciDevice_InterruptSupport` (pciprop.h): 1 = línea, 2 = MSI, 4 = MSI-X.
const PCI_INTERRUPT_SUPPORT: DEVPROPKEY =
    DEVPROPKEY { fmtid: GUID::from_u128(0x3ab22e31_8264_4b4e_9af5_a8d2d8e33e62), pid: 14 };
const MSI_OR_MSIX: u32 = 2 | 4;

struct DeviceList(HDEVINFO);

impl Drop for DeviceList {
    fn drop(&mut self) {
        // SAFETY: es nuestra y se suelta solo aquí.
        let _ = unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

fn property(list: &DeviceList, data: &SP_DEVINFO_DATA, key: &DEVPROPKEY) -> Option<Vec<u8>> {
    let mut kind = DEVPROPTYPE::default();
    let mut buf = vec![0u8; 1024];
    let mut needed = 0u32;
    // SAFETY: `list` está abierta y `data` es de esa lista; `buf` va con su tamaño.
    unsafe { SetupDiGetDevicePropertyW(list.0, data, key, &mut kind, Some(&mut buf), Some(&mut needed), 0) }.ok()?;
    buf.truncate(needed as usize);
    Some(buf)
}

fn utf16(bytes: &[u8]) -> String {
    let wide: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
    String::from_utf16_lossy(&wide)
}

/// Solo GPU y controladores USB: nunca almacenamiento (un fallo impediría arrancar).
pub(super) fn pci_devices() -> io::Result<Vec<PciDevice>> {
    let list = DeviceList(
        // SAFETY: el enumerador es una `w!`.
        unsafe { SetupDiGetClassDevsW(None, w!("PCI"), None, DIGCF_PRESENT | DIGCF_ALLCLASSES) }
            .map_err(|e| io::Error::other(e.message()))?,
    );
    let mut out = Vec::new();
    for index in 0.. {
        let mut data = SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
        // Termina con ERROR_NO_MORE_ITEMS.
        // SAFETY: `list` está abierta y `data` lleva su `cbSize`.
        if unsafe { SetupDiEnumDeviceInfo(list.0, index, &mut data) }.is_err() {
            break;
        }
        let class = match data.ClassGuid {
            c if c == CLASS_DISPLAY => PciClass::Display,
            c if c == CLASS_USB => PciClass::Usb,
            _ => continue,
        };
        let mut id = vec![0u16; 512];
        // SAFETY: `list` está abierta y `data` es de esa lista; `id` va con su tamaño.
        if unsafe { SetupDiGetDeviceInstanceIdW(list.0, &data, Some(&mut id), None) }.is_err() {
            continue;
        }
        let end = id.iter().position(|&c| c == 0).unwrap_or(id.len());
        let instance_id = String::from_utf16_lossy(&id[..end]);
        let name = property(&list, &data, &DEVPKEY_Device_FriendlyName)
            .or_else(|| property(&list, &data, &DEVPKEY_Device_DeviceDesc))
            .map(|b| utf16(&b))
            .unwrap_or_else(|| instance_id.clone());
        let support = property(&list, &data, &PCI_INTERRUPT_SUPPORT)
            .and_then(|b| b.get(..4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]])))
            .unwrap_or(0);
        out.push(PciDevice { instance_id, name, class, supports_msi: support & MSI_OR_MSIX != 0 });
    }
    Ok(out)
}

fn adapter_supports_hags(luid: (i32, u32)) -> Option<bool> {
    // SAFETY: `caps` y su tamaño van juntos y viven durante la llamada; el adaptador se cierra una sola vez. La
    // unión es un `u32`: cualquier valor es válido.
    unsafe {
        let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: LUID { LowPart: luid.1, HighPart: luid.0 }, hAdapter: 0 };
        if D3DKMTOpenAdapterFromLuid(&mut open).is_err() {
            return None;
        }
        let mut caps = D3DKMT_WDDM_2_7_CAPS::default();
        let mut query = D3DKMT_QUERYADAPTERINFO {
            hAdapter: open.hAdapter,
            Type: KMTQAITYPE_WDDM_2_7_CAPS,
            pPrivateDriverData: &mut caps as *mut _ as *mut _,
            PrivateDriverDataSize: std::mem::size_of::<D3DKMT_WDDM_2_7_CAPS>() as u32,
        };
        let ok = D3DKMTQueryAdapterInfo(&mut query).is_ok();
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: open.hAdapter });
        // Bit 0: HwSchSupported.
        ok.then_some(caps.Anonymous.Value & 1 != 0)
    }
}

pub(super) fn hags_supported() -> Option<bool> {
    let answers: Vec<bool> = detect_gpus().iter().filter_map(|g| adapter_supports_hags(g.luid)).collect();
    (!answers.is_empty()).then(|| answers.contains(&true))
}
