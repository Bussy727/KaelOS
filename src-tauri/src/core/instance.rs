//! Una sola instancia: dos demonios competirían por los mismos cambios. La segunda
//! avisa a la primera para que muestre su ventana y se cierra.

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE,
};

const MUTEX: PCWSTR = w!("Local\\KaelOS.instance");
const SHOW: PCWSTR = w!("Local\\KaelOS.show");

/// Los handles duran lo que el proceso: Windows los cierra al salir.
pub struct Instance {
    show: usize,
}

/// `None` = ya hay otra instancia abierta.
pub fn acquire() -> Option<Instance> {
    // SAFETY: los nombres son `w!`. El mutex y el evento se quedan abiertos a propósito mientras viva la app; el
    // mutex que ya existía se cierra una vez.
    unsafe {
        // Acceso denegado significa que existe y es de un proceso más privilegiado.
        let mutex = CreateMutexW(None, false, MUTEX).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(mutex);
            return None;
        }
        let show = CreateEventW(None, false, false, SHOW).map_or(0, |h| h.0 as usize);
        Some(Instance { show })
    }
}

/// Pide a la instancia abierta que muestre su ventana.
pub fn signal_existing() {
    // SAFETY: el nombre es una `w!`, y `event` se cierra una sola vez.
    unsafe {
        if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, SHOW) {
            let _ = SetEvent(event);
            let _ = CloseHandle(event);
        }
    }
}

impl Instance {
    pub fn on_show(self, show: impl Fn() + Send + 'static) {
        if self.show == 0 {
            return;
        }
        std::thread::spawn(move || {
            let event = HANDLE(self.show as *mut _);
            // SAFETY: `event` no se cierra nunca.
            while unsafe { WaitForSingleObject(event, INFINITE) } == WAIT_OBJECT_0 {
                show();
            }
        });
    }
}
