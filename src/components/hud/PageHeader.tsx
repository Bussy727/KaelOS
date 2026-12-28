import type { LucideIcon } from "lucide-react";
import { useScene } from "../../lib/scene";
import { ShootingStars } from "./Sky";

/** Cabecera de cristal: la imagen del fondo aparece hacia la derecha y deja libre el texto. También mueve la ventana. */
export function Masthead({ className = "", children }: { className?: string; children: React.ReactNode }) {
  const scene = useScene();
  return (
    <header data-tauri-drag-region="deep" className={`hud-glass relative isolate shrink-0 overflow-hidden rounded-[24px]! ${className}`}>
      <div aria-hidden className="hud-fade absolute inset-0 -z-10">
        <img src={scene.thumb} alt="" draggable={false} className="anim-settle size-full object-cover" />
      </div>
      {/* Fuera de la máscara: dentro, cada fotograma repintaría la cabecera entera. */}
      <div aria-hidden className="absolute inset-y-0 left-1/2 right-0 -z-10">
        <ShootingStars />
      </div>
      {children}
    </header>
  );
}

/** Cabecera de pantalla: icono, rótulo, título, descripción y acciones a la derecha. */
export default function PageHeader({
  icon: Icon,
  kicker,
  title,
  description,
  tone = "accent",
  children,
}: {
  icon: LucideIcon;
  kicker: string;
  title: string;
  description?: React.ReactNode;
  tone?: "accent" | "danger";
  children?: React.ReactNode;
}) {
  return (
    <Masthead className="flex min-h-46 flex-wrap items-center gap-x-6 gap-y-4 px-8 py-7">
      <span aria-hidden className="hud-lit grid size-17 shrink-0 place-items-center rounded-[20px] text-white" style={tone === "danger" ? ({ "--accent-fill": "#b3261e" } as React.CSSProperties) : undefined}>
        <Icon className="size-7.5" />
      </span>
      <div className="min-w-0 flex-1 basis-80">
        <p className={`text-xs font-medium ${tone === "danger" ? "text-danger-soft" : "text-accent-soft"}`}>{kicker}</p>
        <h1 className="mt-0.5 text-[30px] font-semibold leading-tight tracking-tight text-ink">{title}</h1>
        {description && <p className="mt-1.5 max-w-lg text-sm leading-relaxed text-ink-2">{description}</p>}
      </div>
      {/* Abajo a la derecha: arriba flotan los botones de la ventana. */}
      {children && <div className="flex flex-wrap items-center gap-2.5 self-end">{children}</div>}
    </Masthead>
  );
}
