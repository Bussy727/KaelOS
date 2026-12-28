import { useEffect, useState } from "react";
import { ArrowDown, ArrowUp, CircleX, Cpu, Flag, Gauge, HardDrive, LoaderCircle, MemoryStick, Minus, Timer, type LucideIcon } from "lucide-react";
import Banner from "../components/Banner";
import { Button } from "../components/Dialog";
import Progress from "../components/Progress";
import PageHeader from "../components/hud/PageHeader";
import Panel from "../components/hud/Panel";
import IconChip from "../components/hud/IconChip";
import Ring from "../components/hud/Ring";
import SegBar from "../components/hud/SegBar";
import { benchmarkApi, type BenchHistory, type BenchResult, type BenchScore, type StepEvent } from "../lib/api";

interface Metric {
  group: string;
  label: string;
  unit: string;
  digits: number;
  /** `true` si más es mejor (puntuación, MB/s); `false` si menos es mejor (latencia). */
  higher: boolean;
  get: (r: BenchResult) => number | null;
}

const METRICS: Metric[] = [
  { group: "CPU", label: "Un núcleo", unit: "Mops/s", digits: 0, higher: true, get: (r) => r.cpuSingle },
  { group: "CPU", label: "Todos los hilos", unit: "Mops/s", digits: 0, higher: true, get: (r) => r.cpuMulti },
  { group: "Memoria", label: "Ancho de banda", unit: "GB/s", digits: 1, higher: true, get: (r) => r.memoryBandwidthGbs },
  { group: "Memoria", label: "Latencia", unit: "ns", digits: 1, higher: false, get: (r) => r.memoryLatencyNs },
  { group: "Temporizador", label: "Resolución actual", unit: "ms", digits: 3, higher: false, get: (r) => r.timerResolutionMs },
  { group: "Temporizador", label: "Espera de 1 ms real", unit: "ms", digits: 3, higher: false, get: (r) => r.winSleepAvgMs ?? null },
  { group: "Temporizador", label: "Variación (jitter)", unit: "ms", digits: 3, higher: false, get: (r) => r.winSleepJitterMs ?? null },
  { group: "Disco", label: "Lectura secuencial", unit: "MB/s", digits: 0, higher: true, get: (r) => r.diskSeqReadMbs },
  { group: "Disco", label: "Escritura secuencial", unit: "MB/s", digits: 0, higher: true, get: (r) => r.diskSeqWriteMbs },
  { group: "Disco", label: "Lectura aleatoria 4K", unit: "IOPS", digits: 0, higher: true, get: (r) => r.diskRandReadIops },
  { group: "Disco", label: "Escritura aleatoria 4K", unit: "IOPS", digits: 0, higher: true, get: (r) => r.diskRandWriteIops },
];

/** Orden de las tarjetas de resultados. */
const GROUPS: [string, LucideIcon][] = [
  ["CPU", Cpu],
  ["Memoria", MemoryStick],
  ["Temporizador", Timer],
  ["Disco", HardDrive],
];

const number = (v: number | null, digits: number) =>
  v == null ? "—" : v.toLocaleString("es-ES", { minimumFractionDigits: digits, maximumFractionDigits: digits });

const date = (secs: number) => new Date(secs * 1000).toLocaleString("es-ES", { dateStyle: "short", timeStyle: "short" });

export default function Benchmark() {
  const [history, setHistory] = useState<BenchHistory>({ previous: null, latest: null });
  const [step, setStep] = useState<StepEvent | null>(null);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    benchmarkApi.history().then(setHistory).catch((e) => setError(String(e)));
    const off = benchmarkApi.onProgress(setStep);
    return () => void off.then((f) => f());
  }, []);

  async function setBaseline() {
    try {
      setHistory(await benchmarkApi.setBaseline());
    } catch (e) {
      setError(String(e));
    }
  }

  async function run() {
    setRunning(true);
    setError(null);
    setStep(null);
    try {
      setHistory(await benchmarkApi.run());
    } catch (e) {
      setError(String(e));
    } finally {
      setRunning(false);
    }
  }

  const { latest } = history;
  // Se compara con la línea base; un historial antiguo sin ella usa la medición anterior.
  const previous = history.baseline ?? history.previous;
  const isBaseline = previous != null && latest != null && previous.when === latest.when;
  return (
    <div className="page">
      <PageHeader
        icon={Gauge}
        kicker="Mide tu equipo"
        title="Prueba de rendimiento"
        description="Prueba rápida de CPU, memoria, temporizador y disco (unos 15 s). La primera medición queda como línea base y las siguientes se comparan con ella. No cambia nada del sistema."
      >
        <Button variant="primary" onClick={run} disabled={running}>
          {running ? <LoaderCircle className="size-3.5 animate-spin" /> : <Gauge className="size-3.5" />}
          {running ? "Midiendo…" : "Ejecutar"}
        </Button>
      </PageHeader>

      {running && <Progress step={step} label="Preparando la prueba" />}
      {error && (
        <Banner tone="danger" icon={<CircleX className="size-4" />} onClose={() => setError(null)}>
          {error}
        </Banner>
      )}
      {latest?.diskError && (
        <Banner tone="warn" icon={<CircleX className="size-4" />}>
          {latest.diskError}
        </Banner>
      )}

      {latest?.score && <ScorePanel now={latest.score} base={isBaseline ? null : previous?.score ?? null}
        onBaseline={isBaseline ? null : setBaseline} running={running} />}

      {!latest ? (
        <Panel bodyClassName="items-center py-12! text-center">
          <IconChip icon={Gauge} size="lg" />
          <div>
            <h2 className="text-base font-semibold text-ink">Aún no hay resultados</h2>
            <p className="mt-1 text-sm text-ink-3">
              Cierra juegos y programas pesados y pulsa «Ejecutar»: así la medida es estable.
            </p>
          </div>
        </Panel>
      ) : (
        <section className="flex flex-col gap-3">
          <div className="px-1.5">
            <h2 className="sr-only">Resultados</h2>
            <p className="text-xs text-ink-3">
              {previous && !isBaseline ? `Línea base: ${date(previous.when)} · ` : ""}Ahora: {date(latest.when)} · {latest.threads} hilos
            </p>
          </div>
          <div className="grid items-start gap-3 lg:grid-cols-2">
            {GROUPS.map(([group, Icon]) => (
              <Panel key={group} title={group} icon={Icon}>
                <dl className="flex flex-col divide-y divide-line">
                  {METRICS.filter((m) => m.group === group).map((m) => (
                    <div key={m.label} className="flex items-center justify-between gap-3 py-2.5 first:pt-0 last:pb-0">
                      <dt className="text-sm text-ink-2">{m.label}</dt>
                      <dd className="text-right">
                        <span className="text-lg font-semibold tabular-nums text-ink">{number(m.get(latest), m.digits)}</span>
                        <span className="ml-1 text-xs text-ink-3">{m.unit}</span>
                        {previous && !isBaseline && (
                          <span className="flex items-center justify-end gap-2 text-[11px] text-ink-3">
                            antes {number(m.get(previous), m.digits)}
                            <Delta before={m.get(previous)} after={m.get(latest)} higher={m.higher} />
                          </span>
                        )}
                      </dd>
                    </div>
                  ))}
                </dl>
              </Panel>
            ))}
          </div>
          <p className="text-[11px] text-ink-3">
            Las cifras varían un 3–5 % entre pasadas aunque no cambie nada: solo cuenta una diferencia mayor.
          </p>
        </section>
      )}
    </div>
  );
}

const BLOCKS: [keyof BenchScore, string, string, LucideIcon][] = [
  ["cpu", "CPU", "60 %", Cpu],
  ["disk", "Disco", "40 %", HardDrive],
];

const score1 = (v: number) => v.toLocaleString("es-ES", { minimumFractionDigits: 1, maximumFractionDigits: 1 });

/** Puntuación 0–100 ponderada, con la ganancia sobre la línea base. */
function ScorePanel({ now, base, onBaseline, running }: {
  now: BenchScore; base: BenchScore | null; onBaseline: (() => void) | null; running: boolean;
}) {
  const gain = base ? now.total - base.total : null;
  return (
    <Panel
      title="Puntuación del equipo"
      icon={Gauge}
      aside={onBaseline && (
        <Button onClick={onBaseline} disabled={running}>
          <Flag className="size-3.5" /> Fijar como línea base
        </Button>
      )}
    >
      <div className="flex flex-wrap items-center gap-6">
        <Ring value={now.total / 100}>
          <span className="block text-3xl font-semibold tabular-nums text-ink">{score1(now.total)}</span>
          <span className="text-xs text-ink-3">de 100</span>
        </Ring>
        <div className="min-w-72 flex-1">
          <p className="flex items-center gap-1.5 text-sm text-ink-2">
            {gain == null ? "Esta medición es la línea base." : (
              <>
                {gain >= 0.05 ? <ArrowUp className="size-4 text-ok" aria-hidden /> : gain <= -0.05 ? <ArrowDown className="size-4 text-danger-soft" aria-hidden /> : <Minus className="size-4" aria-hidden />}
                {gain > 0 ? "+" : ""}{score1(gain)} puntos desde la línea base ({score1(base!.total)})
              </>
            )}
          </p>
          <div className="mt-3 grid gap-3 sm:grid-cols-2">
            {BLOCKS.map(([key, label, weight, Icon]) => {
              const v = now[key];
              return (
                <div key={key} className="flex flex-col gap-2 rounded-xl bg-raised p-3.5">
                  <p className="flex items-center gap-2 text-xs text-ink-2">
                    <Icon className="size-3.5 text-accent-soft" aria-hidden /> {label}
                  </p>
                  <p className="text-xl font-semibold tabular-nums text-ink">{v == null ? "sin datos" : score1(v)}</p>
                  <SegBar value={v == null ? null : v / 100} label={label} />
                  <p className="text-[11px] text-ink-3">Pesa un {weight}</p>
                </div>
              );
            })}
          </div>
        </div>
      </div>
      <p className="text-[11px] text-ink-3">
        100 = un sobremesa de gama alta con SSD NVMe. Solo cuenta lo medido, no los ajustes aplicados; memoria y temporizador se muestran, pero no puntúan. Sirve para comparar este equipo consigo mismo.
      </p>
    </Panel>
  );
}

/** Cambio en %: flecha + signo + color (el color nunca va solo). */
function Delta({ before, after, higher }: { before: number | null; after: number | null; higher: boolean }) {
  if (before == null || after == null || before === 0) return <span className="text-xs text-ink-3">—</span>;
  const pct = ((after - before) / before) * 100;
  if (Math.abs(pct) < 3) {
    return (
      <span className="inline-flex items-center gap-1 text-xs tabular-nums text-ink-3">
        <Minus className="size-3" aria-hidden /> igual
      </span>
    );
  }
  const better = higher ? pct > 0 : pct < 0;
  const Icon = pct > 0 ? ArrowUp : ArrowDown;
  return (
    <span className={`inline-flex items-center gap-1 text-xs tabular-nums ${better ? "text-ok" : "text-danger-soft"}`}>
      <Icon className="size-3" aria-hidden />
      {pct > 0 ? "+" : ""}
      {pct.toFixed(1).replace(".", ",")} %<span className="sr-only">{better ? " (mejor)" : " (peor)"}</span>
    </span>
  );
}
