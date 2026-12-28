import { useCallback, useEffect, useState } from "react";
import {
  AppWindow,
  CircleCheck,
  CircleX,
  Clock,
  FileText,
  Globe,
  LoaderCircle,
  MemoryStick,
  MonitorCog,
  RefreshCw,
  Sparkles,
  Trash2,
  TriangleExclamationPoint,
  type LucideIcon,
} from "lucide-react";
import Banner from "../components/Banner";
import { Button, Check, Dialog } from "../components/Dialog";
import Progress from "../components/Progress";
import {
  cleanerApi,
  formatBytes,
  tweaksApi,
  type CleanCategory,
  type CleanReport,
  type StepEvent,
  type SystemStatus,
} from "../lib/api";
import IconChip from "../components/hud/IconChip";
import Panel, { SectionTitle } from "../components/hud/Panel";
import SegBar from "../components/hud/SegBar";
import PageHeader from "../components/hud/PageHeader";

const RECYCLE_BIN = "system.recycle_bin";

/** Icono de cada grupo de cleaner.rs; uno nuevo usa el de limpieza. */
const GROUP_ICON: Record<string, LucideIcon> = {
  Temporales: Clock,
  "Cachés de shaders": MonitorCog,
  Aplicaciones: AppWindow,
  Navegadores: Globe,
  Registros: FileText,
  Papelera: Trash2,
};

const size = (bytes: number) => (bytes === 0 ? "0 MB" : bytes < 1024 ** 2 ? "< 1 MB" : formatBytes(bytes));

export default function Cleaner({ status }: { status: SystemStatus | null }) {
  const [categories, setCategories] = useState<CleanCategory[] | null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [scanning, setScanning] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [recycleOk, setRecycleOk] = useState(false);
  const [running, setRunning] = useState(false);
  const [step, setStep] = useState<StepEvent | null>(null);
  const [report, setReport] = useState<CleanReport | null>(null);
  const [error, setError] = useState<string | null>(null);

  const scan = useCallback(async () => {
    setScanning(true);
    try {
      const found = await cleanerApi.scan();
      setCategories(found);
      setSelected(new Set(found.filter((c) => c.defaultSelected && !c.blockedReason && c.bytes > 0).map((c) => c.id)));
    } catch (e) {
      setError(String(e));
    } finally {
      setScanning(false);
    }
  }, []);

  useEffect(() => {
    scan();
  }, [scan]);

  const all = categories ?? [];
  const chosen = all.filter((c) => selected.has(c.id));
  const total = chosen.reduce((sum, c) => sum + c.bytes, 0);
  const found = all.reduce((sum, c) => sum + c.bytes, 0);
  const withRecycle = selected.has(RECYCLE_BIN);
  const groups = [...new Set(all.map((c) => c.group))];

  function toggle(id: string) {
    const next = new Set(selected);
    if (!next.delete(id)) next.add(id);
    setSelected(next);
  }

  async function clean() {
    setConfirming(false);
    setRunning(true);
    setStep(null);
    setReport(null);
    setError(null);
    let unlisten: (() => void) | undefined;
    try {
      unlisten = await cleanerApi.onProgress(setStep);
      setReport(await cleanerApi.clean(chosen.map((c) => c.id)));
    } catch (e) {
      setError(String(e));
    } finally {
      unlisten?.();
      await scan();
      setRunning(false);
    }
  }

  return (
    <div className="page">
      <PageHeader icon={Sparkles} kicker="Limpieza profunda" title="Limpieza"
        description="Solo carpetas conocidas de temporales y cachés. A diferencia de las optimizaciones, lo borrado no se puede recuperar.">
        <Button onClick={scan} disabled={scanning || running}>
          <RefreshCw className={`size-3.5 ${scanning ? "animate-spin" : ""}`} /> Volver a analizar
        </Button>
      </PageHeader>

      {error && (
        <Banner tone="danger" icon={<CircleX className="size-4" />} onClose={() => setError(null)}>
          {error}
        </Banner>
      )}
      {report && (
        <Banner tone="ok" icon={<CircleCheck className="size-4" />} onClose={() => setReport(null)}>
          <p>Se han liberado {size(report.deletedBytes)}.</p>
          <ul className="mt-1 text-xs">
            {report.items.map((i) => (
              <li key={i.id}>
                {i.name}: {i.deletedFiles.toLocaleString("es-ES")} archivos, {size(i.deletedBytes)}
                {i.skippedFiles > 0 && ` · ${i.skippedFiles.toLocaleString("es-ES")} en uso o protegidos`}
                {i.error && ` · ${i.error}`}
              </li>
            ))}
          </ul>
        </Banner>
      )}
      {running && <Progress step={step} label="Limpiando…" />}

      {!categories && !error && (
        <p className="flex items-center justify-center gap-2 py-16 text-sm text-ink-3">
          <LoaderCircle className="size-4 animate-spin" /> Calculando el espacio recuperable…
        </p>
      )}

      {categories && (
        <Panel bodyClassName="flex-row! flex-wrap items-center gap-6!">
          <div className="min-w-60 flex-1">
            <p className="text-xs text-ink-3">Vas a liberar</p>
            <p className="text-4xl font-semibold tabular-nums text-ink">{size(total)}</p>
            <SegBar value={found > 0 ? total / found : null} label="Parte seleccionada de lo encontrado" className="mt-3 max-w-md" />
            <p className="mt-2 text-xs text-ink-3">
              {chosen.length === 1 ? "1 elemento elegido" : `${chosen.length} elementos elegidos`} de {size(found)} encontrados
            </p>
          </div>
          <Button
            variant="primary"
            className="px-5! py-3! text-sm!"
            disabled={running || scanning || chosen.length === 0}
            onClick={() => {
              setRecycleOk(false);
              setConfirming(true);
            }}
          >
            <Sparkles className="size-4" /> Limpiar
          </Button>
        </Panel>
      )}

      {groups.map((group) => (
        <section key={group} className="flex flex-col gap-3">
          <SectionTitle title={group} icon={GROUP_ICON[group] ?? Sparkles} />
          <div className="grid items-start gap-3 lg:grid-cols-2">
            {all
              .filter((c) => c.group === group)
              .map((c) => {
                const on = selected.has(c.id);
                const locked = c.blockedReason !== null || c.bytes === 0;
                return (
                  <label
                    key={c.id}
                    className={`hud-frame p-4 ${on ? "hud-on" : ""} ${locked ? (c.blockedReason ? "" : "opacity-70") : `cursor-pointer ${on ? "" : "hud-hover"}`}`}
                  >
                    <span className="flex items-start gap-3.5">
                      <IconChip icon={GROUP_ICON[group] ?? Sparkles} tone={on ? "accent" : "quiet"} />
                      <span className="min-w-0 flex-1">
                        <span className="block text-sm font-medium text-ink">{c.name}</span>
                        <span className="mt-0.5 block text-xs text-ink-3">{c.description}</span>
                        {c.warning && (
                          <span className="mt-1.5 flex items-start gap-1.5 text-[11px] text-warn-soft/90">
                            <TriangleExclamationPoint className="mt-0.5 size-3 shrink-0" aria-hidden /> {c.warning}
                          </span>
                        )}
                        {c.blockedReason && <span className="mt-1.5 block text-[11px] text-warn">{c.blockedReason}</span>}
                      </span>
                      <span className="flex shrink-0 flex-col items-end gap-1">
                        <span className="flex items-center gap-2.5">
                          <span className="text-sm font-semibold tabular-nums text-ink">{size(c.bytes)}</span>
                          <input
                            type="checkbox"
                            className="size-4 accent-accent"
                            checked={on}
                            disabled={running || locked}
                            onChange={() => toggle(c.id)}
                          />
                        </span>
                        <span className="text-[11px] text-ink-3">{c.files.toLocaleString("es-ES")} archivos</span>
                      </span>
                    </span>
                  </label>
                );
              })}
          </div>
        </section>
      ))}

      <section className="flex flex-col gap-3">
        <SectionTitle title="Sin ocupar disco" icon={MemoryStick} />
        <div className="grid items-start gap-3 lg:grid-cols-2">
          <MemoryCard elevated={status?.elevated ?? false} />
          <DnsCacheCard />
        </div>
      </section>

      {confirming && (
        <Dialog
          title={`Borrar ${size(total)}`}
          tone={withRecycle ? "danger" : "default"}
          onCancel={() => setConfirming(false)}
          actions={
            <>
              <Button onClick={() => setConfirming(false)}>Cancelar</Button>
              <Button variant="danger" disabled={withRecycle && !recycleOk} onClick={clean}>
                Borrar definitivamente
              </Button>
            </>
          }
        >
          <p className="text-xs">Esta operación no se puede deshacer.</p>
          <ul className="flex flex-col gap-1 text-xs text-ink">
            {chosen.map((c) => (
              <li key={c.id} className="flex justify-between gap-3">
                <span>{c.name}</span>
                <span className="font-mono text-ink-2">{size(c.bytes)}</span>
              </li>
            ))}
          </ul>
          {withRecycle && (
            <Check checked={recycleOk} onChange={setRecycleOk}>
              Entiendo que la Papelera contiene archivos míos y que se eliminarán para siempre.
            </Check>
          )}
        </Dialog>
      )}
    </div>
  );
}

function MemoryCard({ elevated }: { elevated: boolean }) {
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);

  async function purge() {
    setBusy(true);
    setMessage(null);
    try {
      const r = await cleanerApi.purgeMemory();
      setMessage(`La lista en espera pasó de ${size(r.standbyBefore)} a ${size(r.standbyAfter)}.`);
    } catch (e) {
      setMessage(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Panel size="sm" tone="quiet" bodyClassName="flex-row! items-start gap-3.5!">
      <IconChip icon={MemoryStick} tone="quiet" />
      <div className="min-w-0 flex-1">
        <h2 className="text-sm font-medium text-ink">Lista de memoria en espera</h2>
        <p className="mt-0.5 text-xs leading-relaxed text-ink-3">
          Es caché que Windows ya cede cuando hace falta. Vaciarla solo ayuda en juegos que dan tirones con poca RAM libre; las
          siguientes lecturas de disco serán más lentas.
        </p>
        {message && <p role="status" className="mt-1 text-xs text-accent-soft">{message}</p>}
      </div>
      <Button onClick={purge} disabled={busy || !elevated} title={elevated ? undefined : "Requiere administrador"}>
        {busy && <LoaderCircle className="size-3.5 animate-spin" />} Vaciar
      </Button>
    </Panel>
  );
}

/** Caché DNS: no ocupa disco; vaciarla solo sirve si una web o un servidor cambió de dirección. */
function DnsCacheCard() {
  const [message, setMessage] = useState<string | null>(null);
  async function flush() {
    try {
      await tweaksApi.flushDns();
      setMessage("Caché DNS vaciada.");
    } catch (e) {
      setMessage(String(e));
    }
  }
  return (
    <Panel size="sm" tone="quiet" bodyClassName="flex-row! items-start gap-3.5!">
      <IconChip icon={Globe} tone="quiet" />
      <div className="min-w-0 flex-1">
        <h2 className="text-sm font-medium text-ink">Caché DNS</h2>
        <p className="mt-0.5 text-xs leading-relaxed text-ink-3">Útil si una web o un servidor de juego cambió de dirección. Se rellena sola.</p>
        {message && <p role="status" className="mt-1 text-xs text-accent-soft">{message}</p>}
      </div>
      <Button onClick={flush}>Vaciar</Button>
    </Panel>
  );
}
