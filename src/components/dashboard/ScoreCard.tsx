import { CircleCheck, CircleQuestionMark, CircleX, ListChecks, TriangleExclamationPoint } from "lucide-react";
import type { CheckState, ScoreReport } from "../../lib/api";
import Panel from "../hud/Panel";
import SegBar from "../hud/SegBar";

type Check = ScoreReport["checks"][number];

// Veredicto: color de estado + icono + texto.
export function verdict(score: number) {
  if (score >= 80) return { label: "Equipo optimizado", color: "var(--ok)", cls: "text-ok", Icon: CircleCheck };
  if (score >= 50) return { label: "Margen de mejora", color: "var(--warn)", cls: "text-warn", Icon: TriangleExclamationPoint };
  return { label: "Necesita ajustes", color: "var(--danger)", cls: "text-danger", Icon: CircleX };
}

const CHECK_ICON: Record<CheckState, { Icon: typeof CircleCheck; cls: string; label: string }> = {
  pass: { Icon: CircleCheck, cls: "text-ok", label: "Correcto" },
  fail: { Icon: CircleX, cls: "text-danger", label: "Mejorable" },
  unknown: { Icon: CircleQuestionMark, cls: "text-ink-3", label: "Sin datos" },
};

/**
 * Tres grupos resumen las comprobaciones de score.rs. Una comprobación nueva
 * sin grupo cae en Sistema, que nunca se queda corto.
 */
const GROUPS = [
  { name: "Núcleo", area: "CPU y energía", ids: ["power.plan", "system.responsiveness"] },
  { name: "Gráficos", area: "Juego y GPU", ids: ["system.gamemode", "gpu.hags", "gaming.background_recording"] },
  { name: "Sistema", area: "Red, privacidad e interfaz", ids: [] as string[] },
];
function groupOf(c: Check) {
  const i = GROUPS.findIndex((g) => g.ids.includes(c.id));
  return i === -1 ? GROUPS.length - 1 : i;
}

const ORDER: Record<CheckState, number> = { fail: 0, unknown: 1, pass: 2 };

export const formatRatio = (permille: number) =>
  (permille / 10).toLocaleString("es-ES", { minimumFractionDigits: 1, maximumFractionDigits: 1 });

export default function ScoreCard({ report, onFix }: { report: ScoreReport | null; onFix: (tweakId: string) => void }) {
  const checks = report ? [...report.checks].sort((a, b) => ORDER[a.state] - ORDER[b.state] || b.weight - a.weight) : [];
  const groups = GROUPS.map((g, i) => {
    const own = (report?.checks ?? []).filter((c) => groupOf(c) === i);
    const weight = (s: CheckState) => own.filter((c) => c.state === s).reduce((n, c) => n + c.weight, 0);
    const evaluated = weight("pass") + weight("fail");
    return {
      ...g,
      value: evaluated > 0 ? weight("pass") / evaluated : null,
      passed: own.filter((c) => c.state === "pass").length,
      unknown: own.filter((c) => c.state === "unknown").length,
      total: own.length,
    };
  });

  return (
    <Panel title="Qué cuenta en la puntuación" description="Lo mejorable, primero" icon={ListChecks}>
      <div className="flex flex-col gap-4">
          <ul className="grid gap-3 md:grid-cols-3" aria-label="Puntuación por área">
            {groups.map((g) => (
              <li key={g.name} className="flex flex-col gap-2 rounded-xl bg-raised p-3.5">
                <p className="flex items-baseline justify-between gap-2">
                  <span className="text-sm font-medium text-ink">
                    {g.name}
                  </span>
                  <span className="font-mono text-[11px] text-ink-2">
                    {g.value == null ? "sin datos" : `${Math.round(g.value * 100)} %`}
                  </span>
                </p>
                <SegBar value={g.value} label={`${g.name}: ${g.area}`} color="var(--data)" />
                <p className="text-[11px] text-ink-3">
                  {g.area} · {g.passed}/{g.total} correctas{g.unknown > 0 && ` · ${g.unknown} sin datos`}
                </p>
              </li>
            ))}
          </ul>

        <ul className="flex flex-col divide-y divide-line">
          {checks.map((c) => {
            const meta = CHECK_ICON[c.state];
            return (
              <li key={c.id} className="flex items-start gap-3 py-2">
                <meta.Icon className={`mt-0.5 size-4 shrink-0 ${meta.cls}`} aria-label={meta.label} />
                <div className="min-w-0 flex-1">
                  <p className="text-xs text-ink">{c.title}</p>
                  <p className="text-[11px] text-ink-3">
                    {c.current}
                    {c.state !== "pass" && <span> · recomendado: {c.recommended}</span>}
                  </p>
                </div>
                {c.state === "fail" && c.tweakId && (
                  <button
                    onClick={() => onFix(c.tweakId!)}
                    className="px-3 py-1 text-[11px] text-accent-soft ring-1 ring-accent/40 hover:bg-accent/15"
                  >
                    Ajustar
                  </button>
                )}
                <span className="font-mono text-[10px] text-ink-3">{c.weight} pts</span>
              </li>
            );
          })}
          {!report && <li className="py-6 text-center text-xs text-ink-3">Analizando el sistema…</li>}
        </ul>
      </div>
    </Panel>
  );
}
