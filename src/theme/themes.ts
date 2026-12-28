import { settingsApi, type ThemeId } from "../lib/api";

export interface ThemeInfo {
  id: ThemeId;
  label: string;
  hint: string;
  /** Acento y relleno, copiados de tokens.css (--accent y --accent-fill). */
  swatch: [string, string];
}

export const THEMES: ThemeInfo[] = [
  { id: "tactical", label: "Kael Tactical", hint: "Morado, el de serie", swatch: ["#8b5cf6", "#6d28d9"] },
  { id: "violet", label: "Cyber Violet", hint: "Violeta claro", swatch: ["#a78bfa", "#7048c9"] },
  { id: "crimson", label: "Crimson Overdrive", hint: "Coral", swatch: ["#f97066", "#bf3a30"] },
  { id: "arctic", label: "Arctic Telemetry", hint: "Azul", swatch: ["#60a5fa", "#2563c4"] },
];

const isTheme = (v: unknown): v is ThemeId => THEMES.some((t) => t.id === v);

declare global {
  interface Window {
    /** Lo inyecta el backend al crear la ventana (shell::create_main). */
    __KAEL_THEME__?: string;
  }
}

/** Tema con el que se abrió la ventana; sin backend (navegador), el de serie. */
export function initialTheme(): ThemeId {
  return isTheme(window.__KAEL_THEME__) ? window.__KAEL_THEME__ : "tactical";
}

export function applyTheme(theme: ThemeId) {
  document.documentElement.dataset.theme = theme;
}

/** Cambia al instante y lo guarda en settings.json; si no se puede guardar, se avisa. */
export async function chooseTheme(theme: ThemeId) {
  const previous = document.documentElement.dataset.theme;
  applyTheme(theme);
  window.dispatchEvent(new CustomEvent("kael-theme", { detail: theme }));
  try {
    await settingsApi.setTheme(theme);
  } catch (e) {
    if (isTheme(previous)) {
      applyTheme(previous);
      window.dispatchEvent(new CustomEvent("kael-theme", { detail: previous }));
    }
    throw e;
  }
}
