import { ShieldCheck, ShieldExclamationPoint, Siren } from "lucide-react";
import type { RiskLevel } from "../../lib/api";

/**
 * Etiqueta de riesgo: siempre icono + texto, y franjas en «Avanzado».
 * Verde = Seguro, cian = Moderado, rojo = Avanzado.
 * Los colores son los de estado (fijos), iguales en todos los temas.
 */
export const RISK_META: Record<RiskLevel, { label: string; cls: string; Icon: typeof ShieldCheck }> = {
  safe: { label: "Seguro", cls: "text-ok ring-ok/35 bg-ok/10", Icon: ShieldCheck },
  moderate: { label: "Moderado", cls: "text-data ring-data/35 bg-data/10", Icon: ShieldExclamationPoint },
  advanced: { label: "Avanzado", cls: "text-danger-soft ring-danger/45 bg-danger/10 hud-stripes", Icon: Siren },
};

export default function RiskTag({ risk }: { risk: RiskLevel }) {
  const { label, cls, Icon } = RISK_META[risk];
  return (
    <span
      className={`inline-flex shrink-0 items-center gap-1 rounded-full px-2 py-0.5 text-[11px] font-medium ring-1 ${cls}`}
    >
      <Icon className="size-3" aria-hidden />
      {label}
    </span>
  );
}
