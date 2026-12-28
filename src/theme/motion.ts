import { settingsApi } from "../lib/api";

declare global {
  interface Window {
    /** Lo inyecta el backend al crear la ventana (shell::create_main). */
    __KAEL_REDUCE_MOTION__?: boolean;
  }
}

/** Modo Rendimiento guardado; sin backend (navegador), animaciones activas. */
export function initialReduceMotion(): boolean {
  return window.__KAEL_REDUCE_MOTION__ === true;
}

/** Solo manda el Modo Rendimiento: los «Efectos de animación» de Windows no cuentan, a propósito. */
export const motionReduced = () => document.documentElement.dataset.motion === "reduced";

/** `data-motion="reduced"` anula toda animación y transición (App.css). */
export function applyReduceMotion(reduce: boolean) {
  if (reduce) document.documentElement.dataset.motion = "reduced";
  else delete document.documentElement.dataset.motion;
}

/** Cambia al instante y lo guarda en settings.json; si no se puede guardar, se deshace. */
export async function chooseReduceMotion(reduce: boolean) {
  const previous = motionReduced();
  applyReduceMotion(reduce);
  try {
    await settingsApi.setReduceMotion(reduce);
  } catch (e) {
    applyReduceMotion(previous);
    throw e;
  }
}
