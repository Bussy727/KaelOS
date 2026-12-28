import { useEffect, useRef, useState } from "react";
import { Check, Palette } from "lucide-react";
import { THEMES, chooseTheme } from "../../theme/themes";
import { useTheme } from "../../theme/useTheme";
import type { ThemeId } from "../../lib/api";

/** Selector rápido, junto a los botones de la ventana. */
export function ThemeMenu() {
  const theme = useTheme();
  const [open, setOpen] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const root = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: PointerEvent) => {
      if (!root.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    window.addEventListener("pointerdown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("pointerdown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [open]);

  async function pick(id: ThemeId) {
    setOpen(false);
    try {
      await chooseTheme(id);
      setError(null);
    } catch (e) {
      setError(`No se pudo guardar el tema: ${e}`);
    }
  }

  const current = THEMES.find((t) => t.id === theme) ?? THEMES[0];
  return (
    <div ref={root} className="relative">
      <button
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label={`Tema: ${current.label}`}
        title={error ?? `Tema: ${current.label}`}
        onClick={() => setOpen((o) => !o)}
        className={`grid h-7 w-8 place-items-center hover:bg-white/12 ${error ? "text-danger" : "text-accent-soft hover:text-white"}`}
      >
        <Palette className="size-3.5" aria-hidden />
      </button>
      {open && (
        <div
          role="menu"
          aria-label="Tema de la interfaz"
          className="absolute right-0 top-full z-50 mt-2 w-60 rounded-2xl border border-line-strong bg-solid p-1.5 shadow-2xl shadow-black/60"
        >
          {THEMES.map((t) => (
            <button
              key={t.id}
              role="menuitemradio"
              aria-checked={t.id === theme}
              onClick={() => pick(t.id)}
              className="flex w-full items-center gap-3 rounded-xl! px-2.5 py-2 text-left hover:bg-white/5"
            >
              <Swatch colors={t.swatch} />
              <span className="min-w-0 flex-1">
                <span className="block font-display text-xs tracking-wide text-ink">{t.label}</span>
                <span className="block truncate text-[11px] text-ink-3">{t.hint}</span>
              </span>
              {t.id === theme && <Check className="size-3.5 text-accent-soft" aria-hidden />}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

/** Rejilla de los cuatro temas para Ajustes. */
export function ThemeGrid() {
  const theme = useTheme();
  const [error, setError] = useState<string | null>(null);
  return (
    <div className="flex flex-col gap-2">
      <div role="radiogroup" aria-label="Tema de la interfaz" className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        {THEMES.map((t) => {
          const active = t.id === theme;
          return (
            <button
              key={t.id}
              role="radio"
              aria-checked={active}
              onClick={() =>
                chooseTheme(t.id)
                  .then(() => setError(null))
                  .catch((e) => setError(`No se pudo guardar el tema: ${e}`))
              }
              className={`overflow-hidden rounded-xl! border-2 text-left ${active ? "border-accent" : "border-line hover:border-line-strong"}`}
            >
              <Preview colors={t.swatch} />
              <span className="flex items-center gap-2 px-3 py-2.5">
                <span className="min-w-0 flex-1">
                  <span className="block text-sm text-ink">{t.label}</span>
                  <span className="block text-[11px] text-ink-3">{t.hint}</span>
                </span>
                {active && <Check className="size-4 text-accent-soft" aria-label="Activo" />}
              </span>
            </button>
          );
        })}
      </div>
      {error && <p className="text-xs text-danger-soft">{error}</p>}
    </div>
  );
}

function Swatch({ colors }: { colors: [string, string] }) {
  return (
    <span aria-hidden className="flex shrink-0 overflow-hidden rounded">
      <span className="h-3 w-1.5" style={{ background: colors[0] }} />
      <span className="h-3 w-1.5" style={{ background: colors[1] }} />
    </span>
  );
}

/** La interfaz en miniatura con los colores del tema. */
function Preview({ colors: [accent, fill] }: { colors: [string, string] }) {
  return (
    <svg viewBox="0 0 160 84" className="block w-full bg-base" aria-hidden>
      <rect width="40" height="84" fill="var(--panel)" />
      <rect x="6" y="10" width="28" height="9" rx="3" fill={fill} />
      {[25, 37, 49].map((y) => (
        <rect key={y} x="6" y={y} width="28" height="5" rx="2.5" fill="var(--line-strong)" />
      ))}
      <rect x="50" y="10" width="100" height="26" rx="5" fill="var(--panel)" stroke="var(--line-strong)" />
      <circle cx="137" cy="23" r="7" fill="none" stroke={accent} strokeWidth="3" />
      <rect x="57" y="18" width="42" height="4" rx="2" fill="var(--ink-2)" />
      <rect x="57" y="26" width="28" height="3" rx="1.5" fill="var(--ink-4)" />
      {[50, 103].map((x, i) => (
        <g key={x}>
          <rect x={x} y="44" width="47" height="30" rx="5" fill="var(--panel)" stroke={i ? "var(--line-strong)" : accent} />
          <rect x={x + 26} y="50" width="15" height="8" rx="4" fill={i ? "var(--line-strong)" : fill} />
          <rect x={x + 6} y="65" width="26" height="3" rx="1.5" fill="var(--ink-4)" />
        </g>
      ))}
    </svg>
  );
}
