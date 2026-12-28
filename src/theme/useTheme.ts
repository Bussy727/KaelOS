import { useEffect, useState } from "react";
import type { ThemeId } from "../lib/api";

/** Tema activo; se actualiza cuando cualquier selector lo cambia. */
export function useTheme(): ThemeId {
  const [theme, setTheme] = useState(() => (document.documentElement.dataset.theme ?? "tactical") as ThemeId);
  useEffect(() => {
    const onChange = (e: Event) => setTheme((e as CustomEvent<ThemeId>).detail);
    window.addEventListener("kael-theme", onChange);
    return () => window.removeEventListener("kael-theme", onChange);
  }, []);
  return theme;
}
