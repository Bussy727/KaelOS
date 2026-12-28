//! Consultas WQL de solo lectura por COM nativo (sin PowerShell).
//!
//! Regla de vida de COM: `windows::core::Error` puede retener un `IErrorInfo`,
//! y `VARIANT`/`BSTR` son recursos COM. Todo se convierte a tipos de Rust y se
//! suelta ANTES de `CoUninitialize()`, o su liberación correría con COM cerrado
//! (`STATUS_ACCESS_VIOLATION`).

use windows::core::{BSTR, PCWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Ole::{SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound};
use windows::Win32::System::Variant::{VARIANT, VT_ARRAY, VT_I4};
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, WbemLocator, WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY,
};

const RPC_C_AUTHN_WINNT: u32 = 10;
const RPC_C_AUTHZ_NONE: u32 = 0;
/// Tiempo máximo por fila: un proveedor WMI colgado no puede congelar la app.
const NEXT_TIMEOUT_MS: i32 = 15_000;

/// Ejecuta `wql` en `namespace` y convierte cada fila con `map`.
/// `map` no debe devolver ningún tipo COM.
pub fn query<T>(
    namespace: &str,
    wql: &str,
    map: impl Fn(&IWbemClassObject) -> windows::core::Result<T>,
) -> Result<Vec<T>, String> {
    // SAFETY: COM se inicia y se cierra en este hilo, y lo que se crea en el cierre muere antes de `CoUninitialize`;
    // por eso `map` no puede devolver tipos COM. Los textos viven durante las llamadas.
    unsafe {
        // Si el hilo ya estaba inicializado en otro modo (RPC_E_CHANGED_MODE)
        // seguimos con el modelo existente sin desinicializar.
        let init = CoInitializeEx(None, COINIT_MULTITHREADED);
        let result = (|| -> windows::core::Result<Vec<T>> {
            let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
            let services = locator.ConnectServer(
                &BSTR::from(namespace),
                &BSTR::new(),
                &BSTR::new(),
                &BSTR::new(),
                0,
                &BSTR::new(),
                None,
            )?;
            CoSetProxyBlanket(
                &services,
                RPC_C_AUTHN_WINNT,
                RPC_C_AUTHZ_NONE,
                PCWSTR::null(),
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )?;
            let rows = services.ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from(wql),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )?;
            let mut out = Vec::new();
            loop {
                let mut objs: [Option<IWbemClassObject>; 1] = [None];
                let mut returned = 0u32;
                rows.Next(NEXT_TIMEOUT_MS, &mut objs, &mut returned).ok()?;
                let Some(obj) = objs[0].take().filter(|_| returned > 0) else { break };
                out.push(map(&obj)?);
            }
            Ok(out)
        })()
        .map_err(|e| format!("WMI: {}", e.message()));
        if init.is_ok() {
            CoUninitialize();
        }
        result
    }
}

fn get(obj: &IWbemClassObject, name: PCWSTR) -> windows::core::Result<VARIANT> {
    let mut v = VARIANT::default();
    // SAFETY: `obj` es una interfaz COM viva, `name` es una `w!` y `v` vive durante la llamada.
    unsafe { obj.Get(name, 0, &mut v, None, None)? };
    Ok(v)
}

pub fn get_i64(obj: &IWbemClassObject, name: PCWSTR) -> windows::core::Result<i64> {
    i64::try_from(&get(obj, name)?)
}

pub fn get_string(obj: &IWbemClassObject, name: PCWSTR) -> windows::core::Result<String> {
    let v = get(obj, name)?;
    Ok(BSTR::try_from(&v).map(|b| b.to_string()).unwrap_or_default())
}

/// Propiedad `uint32[]` (WMI la entrega como SAFEARRAY de VT_I4).
/// `NULL` o un tipo distinto → lista vacía.
pub fn get_u32_array(obj: &IWbemClassObject, name: PCWSTR) -> windows::core::Result<Vec<u32>> {
    let v = get(obj, name)?;
    // SAFETY: `vt` dice qué contiene la unión: una matriz de `i32`, viva mientras exista `v`. Los índices están
    // entre los límites que da ella misma.
    unsafe {
        let inner = &v.Anonymous.Anonymous;
        if inner.vt.0 != (VT_ARRAY.0 | VT_I4.0) {
            return Ok(Vec::new());
        }
        let array = inner.Anonymous.parray;
        if array.is_null() {
            return Ok(Vec::new());
        }
        let lower = SafeArrayGetLBound(array, 1)?;
        let upper = SafeArrayGetUBound(array, 1)?;
        let mut out = Vec::new();
        for index in lower..=upper {
            let mut item = 0i32;
            SafeArrayGetElement(array, &index, &mut item as *mut i32 as *mut _)?;
            out.push(item as u32);
        }
        Ok(out)
    }
}
