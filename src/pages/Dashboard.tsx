import { useCallback, useEffect, useState } from "react";
import { Activity, TriangleExclamationPoint } from "lucide-react";
import Banner from "../components/Banner";
import Ring from "../components/hud/Ring";
import LiveChart, { formatPercent, type Series } from "../components/charts/LiveChart";
import Card from "../components/dashboard/Card";
import Hero from "../components/dashboard/Hero";
import ScoreCard from "../components/dashboard/ScoreCard";
import { DisksCard, EquipmentCard, SecurityCard, ThreadsCard } from "../components/dashboard/SystemCards";
import { formatBytes, monitor, type EnvironmentReport, type ScoreReport, type SystemStatus, type TelemetrySample } from "../lib/api";
import { HISTORY_LENGTH, INTERVAL_MS, useTelemetry } from "../lib/useTelemetry";

// Ranuras categóricas 1–3 de la paleta, validadas en oscuro; fijas en todos los temas
// (tres series necesitan distinguirse entre sí más que combinar con el acento).
const COLORS = { cpu: "#338ced", ram: "#e76624", gpu: "#00a888" };

/** La GPU con más VRAM dedicada: en un portátil híbrido, la dedicada. */
function mainGpu(sample: TelemetrySample | null) {
  return (
    sample?.gpus.reduce<TelemetrySample["gpus"][number] | null>(
      (best, g) => (!best || g.vramTotalBytes > best.vramTotalBytes ? g : best),
      null,
    ) ?? null
  );
}

const ramPercent = (s: TelemetrySample) => (s.ramTotalBytes ? (s.ramUsedBytes / s.ramTotalBytes) * 100 : null);

export default function Dashboard({
  status,
  env,
  onOptimize,
  onFix,
}: {
  status: SystemStatus | null;
  env: EnvironmentReport | null;
  onOptimize: () => void;
  onFix: (tweakId: string) => void;
}) {
  const { samples, latest, error: telemetryError } = useTelemetry();
  const [report, setReport] = useState<ScoreReport | null>(null);
  const [scoring, setScoring] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const analyze = useCallback(async () => {
    setScoring(true);
    try {
      setReport(await monitor.score());
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setScoring(false);
    }
  }, []);

  // Se reanaliza al volver a la ventana: el usuario puede haber cambiado algo.
  useEffect(() => {
    analyze();
    window.addEventListener("focus", analyze);
    return () => window.removeEventListener("focus", analyze);
  }, [analyze]);

  const gpu = mainGpu(latest);
  const series: Series[] = [
    { id: "cpu", label: "CPU", color: COLORS.cpu, values: samples.map((s) => s.cpuPercent) },
    { id: "ram", label: "RAM", color: COLORS.ram, values: samples.map(ramPercent) },
    { id: "gpu", label: "GPU", color: COLORS.gpu, values: samples.map((s) => mainGpu(s)?.usagePercent ?? null) },
  ];
  const vram = gpu?.vramUsedBytes != null && gpu.vramTotalBytes > 0 ? (gpu.vramUsedBytes / gpu.vramTotalBytes) * 100 : null;

  return (
    <div className="page">
      <Hero report={report} status={status} loading={scoring} onRefresh={analyze} onOptimize={onOptimize} />

      {(error || telemetryError) && (
        <Banner tone="danger" icon={<TriangleExclamationPoint className="size-4" />}>
          {error ?? telemetryError}
        </Banner>
      )}

      <EquipmentCard hw={env?.hardware ?? null} sample={latest} />

      <Card title="Ahora mismo" description="Uso en tiempo real" icon={Activity}>
        <div className="grid grid-cols-2 gap-x-6 gap-y-5 border-b border-line pb-5 lg:grid-cols-4">
          <Gauge label="CPU" percent={latest?.cpuPercent ?? null} detail="Uso total" />
          <Gauge
            label="RAM"
            percent={latest ? ramPercent(latest) : null}
            detail={latest ? `${formatBytes(latest.ramUsedBytes)} de ${formatBytes(latest.ramTotalBytes)}` : undefined}
          />
          <Gauge
            label="GPU"
            percent={gpu?.usagePercent ?? null}
            detail={gpu?.temperatureC != null ? `${Math.round(gpu.temperatureC)} °C` : latest ? "Sin temperatura" : undefined}
          />
          <Gauge
            label="VRAM"
            percent={vram}
            detail={gpu?.vramUsedBytes != null ? `${formatBytes(gpu.vramUsedBytes)} de ${formatBytes(gpu.vramTotalBytes)}` : undefined}
          />
        </div>
        <LiveChart series={series} capacity={HISTORY_LENGTH} intervalSecs={INTERVAL_MS / 1000} />
      </Card>

      <ScoreCard report={report} onFix={onFix} />

      <ThreadsCard sample={latest} hw={env?.hardware ?? null} />

      <div className="grid items-start gap-5 lg:grid-cols-2">
        {env && <SecurityCard env={env} />}
        <DisksCard sample={latest} />
      </div>
    </div>
  );
}

/** Un valor en vivo: anillo, cifra y detalle. */
function Gauge({ label, percent, detail }: { label: string; percent: number | null; detail?: string }) {
  return (
    <div className="flex min-w-0 items-center gap-3.5">
      <Ring size="sm" value={percent == null ? null : percent / 100} />
      <div className="min-w-0">
        <p className="text-xs text-ink-3">{label}</p>
        <p className="text-xl font-semibold leading-tight tabular-nums text-ink">{formatPercent(percent)}</p>
        <p className="truncate text-[11px] text-ink-3" title={detail}>
          {detail ?? " "}
        </p>
      </div>
    </div>
  );
}
