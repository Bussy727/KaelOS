import { CircleCheck, RefreshCw, SlidersHorizontal, TriangleExclamationPoint } from "lucide-react";
import type { ScoreReport, SystemStatus } from "../../lib/api";
import { Button } from "../Dialog";
import { Masthead } from "../hud/PageHeader";
import Ring from "../hud/Ring";
import { formatRatio, verdict } from "./ScoreCard";

/** Cabecera de Inicio: puntuación, veredicto y estado de la app. */
export default function Hero({
  report,
  status,
  loading,
  onRefresh,
  onOptimize,
}: {
  report: ScoreReport | null;
  status: SystemStatus | null;
  loading: boolean;
  onRefresh: () => void;
  onOptimize: () => void;
}) {
  const v = report?.score != null ? verdict(report.score) : null;
  const ratio = report?.ratioPermille ?? null;
  return (
    <Masthead className="flex flex-wrap items-center gap-x-8 gap-y-5 px-9 py-8">
      <Ring value={ratio == null ? null : ratio / 1000} color={v?.color}>
        <p aria-live="polite">
          <span className="sr-only">Puntuación de optimización: </span>
          <span key={ratio ?? "none"} className="anim-value text-3xl font-semibold tabular-nums text-ink">
            {ratio != null ? formatRatio(ratio) : "—"}
          </span>
          <span className="block text-xs text-ink-2">% optimizado</span>
        </p>
      </Ring>
      <div className="min-w-0 flex-1 basis-96">
        <h1 className={`flex items-center gap-2.5 text-[32px] font-semibold leading-tight tracking-tight ${v?.cls ?? ""}`}>
          {v && <v.Icon className="size-7 shrink-0" aria-hidden />}
          <span className="text-ink">{v?.label ?? "Analizando el equipo…"}</span>
        </h1>
        {status && (
          <ul className="mt-3 flex flex-wrap gap-2" aria-label="Estado de KaelOS Manager">
            <Tag>v{status.appVersion}</Tag>
            <Tag ok={!status.dbError && !status.recovery}>
              {status.dbError ? "Respaldos no disponibles" : status.recovery ? "Respaldos en recuperación" : "Respaldos listos"}
            </Tag>
            <Tag ok={status.elevated}>{status.elevated ? "Administrador" : "Sin privilegios de administrador"}</Tag>
          </ul>
        )}
        <p className="mt-3 max-w-xl text-sm leading-relaxed text-ink-2">
          {report
            ? `${report.passed} ${report.passed === 1 ? "comprobación correcta" : "comprobaciones correctas"} · ${report.failed} ${report.failed === 1 ? "mejorable" : "mejorables"} · ${report.unknown} sin datos${report.unknown > 0 ? " (no puntúan)" : ""}`
            : "Comprobando la configuración de Windows."}
        </p>
        <div className="mt-5 flex flex-wrap gap-2.5">
          <Button variant="primary" onClick={onOptimize}>
            <SlidersHorizontal className="size-3.5" aria-hidden /> Optimizaciones
          </Button>
          <Button onClick={onRefresh} disabled={loading}>
            <RefreshCw className={`size-3.5 ${loading ? "animate-spin" : ""}`} aria-hidden /> Volver a analizar
          </Button>
        </div>
      </div>
    </Masthead>
  );
}

/** Etiqueta de estado: con `ok`, icono y color además del texto. */
function Tag({ ok, children }: { ok?: boolean; children: React.ReactNode }) {
  const Icon = ok ? CircleCheck : TriangleExclamationPoint;
  return (
    <li className={`inline-flex items-center gap-1.5 rounded-full border px-3 py-1 text-xs ${ok === false ? "border-warn/50 bg-base/70 text-warn-soft" : "border-line-strong bg-accent/18 text-ink"}`}>
      {ok !== undefined && <Icon className={`size-3 ${ok ? "text-ok" : "text-warn"}`} aria-hidden />}
      {children}
    </li>
  );
}
