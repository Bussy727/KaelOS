import type { LucideIcon } from "lucide-react";
import IconChip from "./IconChip";

/** Interruptor. `armed`: espera un segundo clic de confirmación (quien lo usa lo dice con texto). */
export default function Switch({
  checked,
  onClick,
  label,
  disabled,
  title,
  armed = false,
}: {
  checked: boolean;
  onClick: () => void;
  label: string;
  disabled?: boolean;
  title?: string;
  armed?: boolean;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      title={title}
      onClick={onClick}
      disabled={disabled}
      className={`relative h-6 w-11 shrink-0 rounded-full! ring-1 disabled:cursor-not-allowed disabled:opacity-40 ${
        checked ? "bg-accent-strong ring-transparent" : armed ? "bg-warn/25 ring-warn" : "bg-raised ring-line-strong"
      }`}
    >
      <span
        aria-hidden
        className={`absolute left-0.5 top-0.5 size-5 rounded-full bg-white shadow-[0_1px_3px_rgb(0_0_0/0.4)] transition-transform duration-300 ease-[cubic-bezier(0.34,1.45,0.6,1)] ${checked ? "translate-x-5" : ""}`}
      />
    </button>
  );
}

/** Una opción: icono, texto e interruptor. `children` son las notas de debajo del título. */
export function SwitchRow({
  icon,
  title,
  checked,
  onChange,
  disabled,
  children,
}: {
  icon: LucideIcon;
  title: string;
  checked: boolean;
  onChange: (on: boolean) => void;
  disabled?: boolean;
  children?: React.ReactNode;
}) {
  return (
    <div className="flex items-start gap-3.5">
      <IconChip icon={icon} tone={checked ? "accent" : "quiet"} />
      <div className="min-w-0 flex-1">
        <p className="text-sm font-medium leading-snug text-ink">{title}</p>
        <div className="mt-0.5 flex flex-col gap-1 text-xs leading-relaxed text-ink-3">{children}</div>
      </div>
      <Switch checked={checked} onClick={() => onChange(!checked)} label={title} disabled={disabled} />
    </div>
  );
}
