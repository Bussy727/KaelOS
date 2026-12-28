import type { LucideIcon } from "lucide-react";
import IconChip from "./IconChip";

/** Título de un bloque, fuera de la tarjeta: icono redondo, texto y algo a la derecha. */
export function SectionTitle({ title, description, icon, aside }: { title: string; description?: string; icon?: LucideIcon; aside?: React.ReactNode }) {
  return (
    <div className="flex min-h-10 flex-wrap items-center justify-between gap-3 px-1.5">
      <div className="flex min-w-0 items-center gap-3.5">
        {icon && <IconChip icon={icon} />}
        <div className="min-w-0">
          <h2 className="text-[17px] font-semibold leading-snug text-ink">{title}</h2>
          {description && <p className="text-xs text-ink-3">{description}</p>}
        </div>
      </div>
      {aside}
    </div>
  );
}

/**
 * Tarjeta de cristal. Con `title`, el título va encima, fuera de ella. El cuerpo recorta lo
 * que sobresalga: menús o tooltips flotantes van fuera del panel.
 */
export default function Panel({
  title,
  description,
  icon,
  aside,
  tone = "accent",
  size = "md",
  as: Tag = "section",
  className = "",
  bodyClassName = "",
  children,
}: {
  title?: string;
  /** Línea gris bajo el título. */
  description?: string;
  icon?: LucideIcon;
  aside?: React.ReactNode;
  /** `danger`/`warn`/`ok`: borde teñido; `accent` y `quiet`, neutro. */
  tone?: "accent" | "quiet" | "danger" | "warn" | "ok";
  size?: "md" | "sm";
  as?: "section" | "article" | "div" | "li";
  className?: string;
  bodyClassName?: string;
  children: React.ReactNode;
}) {
  const corner =
    tone === "danger" ? "var(--danger)" : tone === "warn" ? "var(--warn)" : tone === "ok" ? "var(--ok)" : undefined;
  const Outer = title ? "div" : Tag;
  const card = (
    <Outer
      className={`hud-frame ${corner ? "hud-tone" : ""} ${className}`}
      style={corner ? ({ "--corner": corner } as React.CSSProperties) : undefined}
    >
      <div className={`hud-body flex flex-col gap-4 ${size === "sm" ? "p-4" : "p-5"} ${bodyClassName}`}>{children}</div>
    </Outer>
  );
  if (!title) return card;
  return (
    <Tag className="flex min-w-0 flex-col gap-3">
      <SectionTitle title={title} description={description} icon={icon} aside={aside} />
      {card}
    </Tag>
  );
}
