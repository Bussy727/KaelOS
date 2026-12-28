import { useLayoutEffect, useRef } from "react";
import {
  DatabaseBackup,
  FlaskConical,
  Gamepad2,
  Gauge,
  Image,
  LayoutDashboard,
  Settings,
  SlidersHorizontal,
  Sparkles,
} from "lucide-react";

export type PageId =
  | "dashboard"
  | "tweaks"
  | "wallpapers"
  | "benchmark"
  | "cleaner"
  | "advanced"
  | "booster"
  | "backups"
  | "settings";

const ITEMS: { id: PageId; label: string; icon: typeof LayoutDashboard }[] = [
  { id: "dashboard", label: "Inicio", icon: LayoutDashboard },
  { id: "tweaks", label: "Optimizaciones", icon: SlidersHorizontal },
  { id: "wallpapers", label: "Fondos", icon: Image },
  { id: "cleaner", label: "Limpieza", icon: Sparkles },
  { id: "booster", label: "Game Booster", icon: Gamepad2 },
  { id: "benchmark", label: "Rendimiento", icon: Gauge },
  { id: "backups", label: "Copias de seguridad", icon: DatabaseBackup },
  // Al pie del carril (ver `mt-auto`): lo que se usa poco.
  { id: "advanced", label: "Avanzado", icon: FlaskConical },
  { id: "settings", label: "Ajustes", icon: Settings },
];

export const pageIndex = (id: PageId) => ITEMS.findIndex((i) => i.id === id);
export const pageLabel = (id: PageId) => ITEMS.find((i) => i.id === id)!.label;

/** Carril de iconos: el nombre sale al pasar el ratón o al llegar con el teclado. */
export default function Sidebar({
  page,
  onNavigate,
  kaelos,
}: {
  page: PageId;
  onNavigate: (p: PageId) => void;
  /** Fuera de KaelOS (y sin `KAELOS_DEV=1`) solo quedan las copias: siempre se puede restaurar. */
  kaelos: boolean;
}) {
  const current = useRef<HTMLButtonElement>(null);
  const last = useRef<number | null>(null);
  // La pastilla se pinta ya en su sitio y la animación la trae desde el icono anterior.
  useLayoutEffect(() => {
    const el = current.current;
    if (!el) return;
    if (last.current !== null) el.style.setProperty("--from", `${last.current - el.offsetTop}px`);
    last.current = el.offsetTop;
  }, [page, kaelos]);

  return (
    <nav aria-label="Secciones" data-tauri-drag-region className="hud-glass z-10 my-3.5 ml-3.5 mr-3 flex w-15 shrink-0 flex-col items-center gap-1 rounded-3xl py-3.5">
      <Mark />
      {ITEMS.filter((item) => kaelos || item.id === "backups").map(({ id, label, icon: Icon }) => {
        const active = page === id;
        return (
          <button
            key={id}
            ref={active ? current : undefined}
            aria-label={label}
            aria-current={active ? "page" : undefined}
            onClick={() => onNavigate(id)}
            className={`group relative grid size-11.5 shrink-0 [@media(max-height:560px)]:size-9.5 place-items-center ${id === "advanced" ? "mt-auto" : ""} ${
              active ? "rounded-2xl! text-white" : "rounded-2xl! text-ink-2 hover:bg-white/10 hover:text-ink"
            }`}
          >
            {active && <span aria-hidden className="hud-lit anim-slide absolute inset-0 -z-10 rounded-2xl" />}
            <Icon className="size-5" aria-hidden />
            <span
              aria-hidden
              className="pointer-events-none absolute left-14 z-10 whitespace-nowrap rounded-full border border-line-strong bg-solid px-3 py-1.5 text-xs text-ink opacity-0 transition-opacity duration-100 group-hover:opacity-100 group-focus-visible:opacity-100"
            >
              {label}
            </span>
          </button>
        );
      })}
    </nav>
  );
}

/** Emblema de KaelOS («Hyper K»): banda diagonal y línea continua (scripts/generate_icon.py). */
function Mark() {
  return (
    <svg
      viewBox="0 0 100 100"
      className="pointer-events-none mb-3 size-8.5 shrink-0"
      aria-hidden
      fill="none"
      stroke="var(--accent)"
      strokeWidth="8"
      strokeLinejoin="round"
      strokeLinecap="round"
    >
      <path d="M10 66.3 L60.8 14.1 L90 14.1 L10 84.6 Z" />
      <path d="M26.3 50.1 L26.3 31 L10 14.1 L10 46.1 L12.3 51.8 L18 54.1 L50.7 54.1 L56.1 56.8 L83.2 85.9 L60.2 85.9 L36 61.1" />
    </svg>
  );
}
