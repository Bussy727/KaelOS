import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  DatabaseBackup,
  CircleCheck,
  CircleX,
  Clock,
  List,
  type LucideIcon,
  Database,
  KeyRound,
  LoaderCircle,
  RotateCcw,
  ShieldCheck,
  ShieldExclamationPoint,
  TriangleExclamationPoint,
  Undo2,
} from "lucide-react";
import Banner from "../components/Banner";
import { Button, Check, Dialog } from "../components/Dialog";
import {
  api,
  formatDate,
  settingsApi,
  tweaksApi,
  type RestorePointRecord,
  type RestorePointResult,
  type RestoreStage,
  type SnapshotStatus,
  type SnapshotView,
  type SystemStatus,
} from "../lib/api";
import IconChip from "../components/hud/IconChip";
import Panel from "../components/hud/Panel";
import PageHeader from "../components/hud/PageHeader";

type Filter = "all" | "active" | "reverted" | "failed";

const STATUS_META: Record<SnapshotStatus, { label: string; cls: string }> = {
  applied: { label: "Activo", cls: "text-accent-soft bg-accent/10 ring-accent/30" },
  pending: { label: "Pendiente", cls: "text-warn bg-warn/10 ring-warn/30" },
  reverted: { label: "Restaurado", cls: "text-ink-2 bg-white/5 ring-line-strong" },
  failed: { label: "Fallido", cls: "text-danger-soft bg-danger/10 ring-danger/30" },
};

const OUTCOME_TEXT: Record<RestorePointRecord["outcome"], string> = {
  created: "Creado",
  skipped_recent: "Omitido (< 24 h)",
  unverified: "Sin verificar",
  disabled: "Protección desactivada",
  not_elevated: "Sin privilegios",
  failed: "Error",
};

const STAGES: { id: RestoreStage; label: string }[] = [
  { id: "checking", label: "Privilegios" },
  { id: "creating", label: "API de Windows" },
  { id: "verifying", label: "Comprobación en WMI" },
  { id: "fallback", label: "Respaldo PowerShell" },
];

export default function Backups() {
  const [status, setStatus] = useState<SystemStatus | null>(null);
  const [rows, setRows] = useState<SnapshotView[]>([]);
  const [points, setPoints] = useState<RestorePointRecord[]>([]);
  const [filter, setFilter] = useState<Filter>("all");
  const [busyId, setBusyId] = useState<number | "all" | null>(null);
  // Nombre legible de cada ajuste; si no se puede leer el catálogo, se ve el id.
  const [names, setNames] = useState<Record<string, string>>({});
  useEffect(() => {
    tweaksApi.list().then((l) => setNames(Object.fromEntries(l.map((t) => [t.id, t.name])))).catch(() => {});
  }, []);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [confirmAll, setConfirmAll] = useState(false);
  const [adopting, setAdopting] = useState(false);
  const [understood, setUnderstood] = useState(false);
  const confirmTimer = useRef<number | undefined>(undefined);

  const [rpRunning, setRpRunning] = useState(false);
  const [rpStage, setRpStage] = useState<{ stage: RestoreStage; message: string } | null>(null);
  const [rpResult, setRpResult] = useState<RestorePointResult | null>(null);

  const refresh = useCallback(async () => {
    try {
      const [s, list, rp] = await Promise.all([api.systemStatus(), api.backupsList(), api.restorePointsList()]);
      setStatus(s);
      setRows(list);
      setPoints(rp);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    refresh();
    const unlisten = api.onRestoreProgress(setRpStage);
    return () => {
      unlisten.then((f) => f());
      window.clearTimeout(confirmTimer.current);
    };
  }, [refresh]);

  const counts = useMemo(() => {
    const c = { active: 0, reverted: 0, failed: 0 };
    for (const r of rows) {
      if (r.status === "applied" || r.status === "pending") c.active++;
      else if (r.status === "reverted") c.reverted++;
      else c.failed++;
    }
    return c;
  }, [rows]);

  const visible = rows.filter((r) =>
    filter === "all"
      ? true
      : filter === "active"
        ? r.status === "applied" || r.status === "pending"
        : r.status === filter,
  );

  async function restoreOne(id: number) {
    setBusyId(id);
    setError(null);
    try {
      await api.backupsRestore(id);
      setNotice(`Cambio #${id} restaurado a su valor original.`);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusyId(null);
      refresh();
    }
  }

  async function restoreAll() {
    // Doble paso: el primer clic arma la confirmación durante 5 s.
    if (!confirmAll) {
      setConfirmAll(true);
      confirmTimer.current = window.setTimeout(() => setConfirmAll(false), 5000);
      return;
    }
    window.clearTimeout(confirmTimer.current);
    setConfirmAll(false);
    setBusyId("all");
    setError(null);
    try {
      const s = await api.backupsRestoreAll();
      setNotice(
        s.failed.length === 0
          ? `${s.restored.length} cambios restaurados.`
          : `${s.restored.length} restaurados, ${s.failed.length} con error: ${s.failed.map(([id, m]) => `#${id} ${m}`).join("; ")}`,
      );
    } catch (e) {
      setError(String(e));
    } finally {
      setBusyId(null);
      refresh();
    }
  }

  async function adopt() {
    setAdopting(false);
    setError(null);
    try {
      const aside = await settingsApi.adoptRecovery();
      setNotice(`La copia es ahora el historial activo.${aside ? ` La base anterior se conserva en ${aside}.` : ""}`);
    } catch (e) {
      setError(String(e));
    } finally {
      refresh();
    }
  }

  async function createRestorePoint() {
    setRpRunning(true);
    setRpResult(null);
    setRpStage(null);
    try {
      setRpResult(await api.createRestorePoint());
    } catch (e) {
      setRpResult({ outcome: "failed", method: "none", sequence: null, message: String(e) });
    } finally {
      setRpRunning(false);
      refresh();
    }
  }

  const stageIndex = rpStage ? STAGES.findIndex((s) => s.id === rpStage.stage) : -1;

  return (
    <div className="page">
      <PageHeader icon={DatabaseBackup} kicker="Todo se puede deshacer" title="Copias de seguridad"
        description="Cada cambio queda guardado antes de escribirse en el sistema. Puedes deshacerlo uno a uno o todos a la vez.">
        <Button
          variant={confirmAll ? "danger" : "ghost"}
          className={`px-4! py-2.5! text-sm! ${confirmAll ? "hud-stripes" : ""}`}
          onClick={restoreAll}
          disabled={counts.active === 0 || busyId !== null}
        >
          {busyId === "all" ? <LoaderCircle className="size-4 animate-spin" /> : <RotateCcw className="size-4" />}
          {confirmAll ? `Confirmar: restaurar ${counts.active} cambios` : "Restaurar todo"}
        </Button>
      </PageHeader>

      {adopting && (
        <Dialog
          title="Usar la copia como historial activo"
          tone="danger"
          onCancel={() => setAdopting(false)}
          actions={
            <>
              <Button onClick={() => setAdopting(false)}>Cancelar</Button>
              <Button variant="danger" disabled={!understood} onClick={adopt}>
                Usar esta copia
              </Button>
            </>
          }
        >
          <p className="text-xs">
            La copia se actualiza tras cada cambio. Si aun así echas en falta alguno en esta lista, para deshacerlo haría
            falta un punto de restauración de Windows. Restaura antes todo lo que quieras. La base anterior no se borra.
          </p>
          <Check checked={understood} onChange={setUnderstood}>
            Lo he revisado y quiero volver a aplicar cambios.
          </Check>
        </Dialog>
      )}

      {/* Avisos */}
      {status?.recovery && (
        <Banner tone="danger" icon={<TriangleExclamationPoint className="size-4" />}>
          <p>
            backups.db no se puede usar ({status.recovery.reason}). Estás viendo la copia{" "}
            <span className="break-all font-mono text-xs">{status.recovery.copy}</span>.
          </p>
          <button
            onClick={() => {
              setUnderstood(false);
              setAdopting(true);
            }}
            className="mt-1 underline underline-offset-2 hover:text-ink"
          >
            Usar esta copia…
          </button>
        </Banner>
      )}
      {status?.dbError && (
        <Banner tone="danger" icon={<TriangleExclamationPoint className="size-4" />}>
          {status.dbError}. No se aplicará ningún cambio hasta resolverlo.
        </Banner>
      )}
      {status && !status.elevated && (
        <Banner tone="warn" icon={<ShieldExclamationPoint className="size-4" />}>
          La app no se está ejecutando como administrador: los cambios en HKLM y los puntos de restauración no están
          disponibles.
        </Banner>
      )}
      {status && status.recovered > 0 && (
        <Banner tone="warn" icon={<TriangleExclamationPoint className="size-4" />}>
          {status.recovered === 1
            ? "Se detectó 1 cambio interrumpido en la última sesión y se dejó en su valor original."
            : `Se detectaron ${status.recovered} cambios interrumpidos en la última sesión y se dejaron en su valor original.`}
        </Banner>
      )}
      {error && (
        <Banner tone="danger" icon={<CircleX className="size-4" />} onClose={() => setError(null)}>
          {error}
        </Banner>
      )}
      {notice && (
        <Banner tone="ok" icon={<CircleCheck className="size-4" />} onClose={() => setNotice(null)}>
          {notice}
        </Banner>
      )}

      <div className="grid grid-cols-2 gap-3 md:grid-cols-4" role="group" aria-label="Filtrar el historial">
        {(
          [
            ["all", "Todos", rows.length, List],
            ["active", "Activos", counts.active, CircleCheck],
            ["reverted", "Restaurados", counts.reverted, Undo2],
            ["failed", "Fallidos", counts.failed, CircleX],
          ] as [Filter, string, number, LucideIcon][]
        ).map(([id, label, n, Icon]) => (
          <button
            key={id}
            aria-pressed={filter === id}
            onClick={() => setFilter(id)}
            className={`flex items-center gap-3 rounded-[18px]! border p-3.5 text-left ${
              filter === id ? "hud-on" : "hud-hover border-line bg-panel"
            }`}
          >
            <IconChip icon={Icon} tone={filter === id ? "accent" : "quiet"} />
            <span>
              <span className="block text-xl font-semibold leading-tight tabular-nums text-ink">{n}</span>
              <span className="block text-xs text-ink-3">{label}</span>
            </span>
          </button>
        ))}
      </div>

      <div className="grid items-start gap-5 lg:grid-cols-[300px_1fr]">
        {/* Punto de restauración */}
        <Panel bodyClassName="gap-5">
          <div className="flex items-start gap-3">
            <IconChip icon={ShieldCheck} />
            <div>
              <h2 className="text-sm font-semibold text-ink">Punto de restauración</h2>
              <p className="mt-0.5 text-xs text-ink-3">Red de seguridad de Windows, además de backups.db.</p>
            </div>
          </div>

          <Button
            variant="primary"
            className="justify-center py-2.5! text-sm!"
            onClick={createRestorePoint}
            disabled={rpRunning || !status?.elevated}
          >
            {rpRunning ? <LoaderCircle className="size-4 animate-spin" /> : <ShieldCheck className="size-4" />}
            {rpRunning ? "Creando…" : "Crear punto ahora"}
          </Button>

          {(rpRunning || rpResult) && (
            <ol className="flex flex-col gap-2">
              {STAGES.map((s, i) => {
                const usedFallback = rpStage?.stage === "fallback";
                const skipped = s.id === "fallback" ? !usedFallback : s.id === "verifying" && usedFallback;
                const done = !rpRunning ? i <= stageIndex : i < stageIndex;
                const current = rpRunning && i === stageIndex;
                if (skipped) return null;
                return (
                  <li key={s.id} className="flex items-center gap-2 text-xs">
                    <span
                      className={`size-2 rounded-full ${
                        current ? "anim-pulse bg-accent" : done ? "bg-accent" : "bg-ink-4"
                      }`}
                    />
                    <span className={current || done ? "text-ink" : "text-ink-3"}>{s.label}</span>
                  </li>
                );
              })}
              {rpRunning && rpStage && <p className="pl-4 text-xs text-ink-2">{rpStage.message}</p>}
            </ol>
          )}

          {rpResult && (
            <p
              className={`rounded-lg px-3 py-2 text-xs ring-1 ${
                rpResult.outcome === "created"
                  ? "bg-accent/10 text-accent-soft ring-accent/25"
                  : rpResult.outcome === "skipped_recent" || rpResult.outcome === "unverified"
                    ? "bg-warn/10 text-warn-soft ring-warn/25"
                    : "bg-danger/10 text-danger-soft ring-danger/25"
              }`}
            >
              {rpResult.message}
            </p>
          )}

          <div className="border-t border-line pt-4">
            <h3 className="mb-2 text-xs font-medium text-ink-2">Intentos recientes</h3>
            {points.length === 0 ? (
              <p className="text-xs text-ink-3">Todavía no se ha creado ninguno desde la app.</p>
            ) : (
              <ul className="flex flex-col gap-1.5">
                {points.slice(0, 5).map((p) => (
                  <li key={p.id} className="flex items-center justify-between gap-2 text-xs">
                    <span className="text-ink-2">{formatDate(p.createdAt)}</span>
                    <span className={p.outcome === "created" ? "text-accent-soft" : "text-warn"}>
                      {OUTCOME_TEXT[p.outcome] ?? p.outcome}
                    </span>
                  </li>
                ))}
              </ul>
            )}
          </div>

          {status?.dbPath && (
            <div className="flex items-start gap-2 border-t border-line pt-4 text-[11px] text-ink-3">
              <Database className="mt-0.5 size-3.5 shrink-0" />
              <span className="break-all font-mono">{status.dbPath}</span>
            </div>
          )}
        </Panel>

        {/* Historial */}
        <section className="flex min-w-0 flex-col gap-4">
          {visible.length === 0 ? (
            <div className="grid place-items-center rounded-xl border border-dashed border-line-strong px-6 py-16 text-center">
              <Clock className="size-8 text-ink-3" />
              <p className="mt-3 text-sm font-medium text-ink-2">
                {rows.length === 0 ? "Aún no hay cambios registrados" : "Ningún cambio con este filtro"}
              </p>
              {rows.length === 0 && (
                <p className="mt-1 max-w-sm text-xs text-ink-3">
                  Cuando apliques un ajuste, aquí verás qué se cambió, el valor que había antes y un botón para dejarlo
                  como estaba.
                </p>
              )}
            </div>
          ) : (
            <ul className="flex flex-col gap-2">
              {visible.map((r) => (
                <SnapshotRow key={r.id} row={r} name={ownerName(r.tweakId, names)} busy={busyId === r.id} disabled={busyId !== null} onRestore={restoreOne} />
              ))}
            </ul>
          )}
        </section>
      </div>
    </div>
  );
}

/** Quién hizo el cambio, en palabras: el perfil Mega del primer inicio o el nombre del ajuste. */
function ownerName(id: string, names: Record<string, string>) {
  if (id.startsWith("playbook:")) return id === "playbook:kael.mega.optimizacion" ? "Perfil Mega (primer inicio de KaelOS)" : "Playbook";
  if (id === "ui.wallpaper.gallery") return "Fondo de escritorio";
  return names[id] ?? id;
}

function SnapshotRow({
  row,
  name,
  busy,
  disabled,
  onRestore,
}: {
  row: SnapshotView;
  name: string;
  busy: boolean;
  disabled: boolean;
  onRestore: (id: number) => void;
}) {
  const meta = STATUS_META[row.status];
  const restorable = row.status === "applied" || row.status === "pending";
  return (
    <li className="hud-frame hud-hover p-4">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <span className="text-sm font-medium text-ink" title={row.tweakId}>{name}</span>
            <span className={`rounded-full px-2 py-0.5 text-[11px] ring-1 ${meta.cls}`}>{meta.label}</span>
          </div>
          <p className="mt-1 flex items-start gap-1.5 font-mono text-[11px] text-ink-3">
            <KeyRound className="mt-0.5 size-3 shrink-0" />
            <span className="min-w-0 break-all">
              {row.location} <span className="text-ink-2">→ {row.valueName}</span>
            </span>
          </p>
        </div>
        <div className="flex items-center gap-3">
          <span className="text-[11px] text-ink-3">{formatDate(row.createdAt)}</span>
          {restorable && (
            <Button onClick={() => onRestore(row.id)} disabled={disabled}>
              {busy ? <LoaderCircle className="size-3.5 animate-spin" /> : <Undo2 className="size-3.5" />}
              Restaurar
            </Button>
          )}
        </div>
      </div>
      <div className="mt-3 grid gap-2 text-xs sm:grid-cols-2">
        <ValueBox label="Valor anterior" value={row.previous} />
        <ValueBox label="Valor aplicado" value={row.applied ?? "—"} accent />
      </div>
      {row.error && (
        <p className="mt-2 text-[11px] text-danger-soft">
          {row.error === "interrupted_before_write"
            ? "Interrumpido antes de escribir: el sistema no llegó a cambiar."
            : row.error === "interrupted_after_write"
              ? "Interrumpido tras escribir: se restauró el valor original al arrancar."
              : row.error}
        </p>
      )}
    </li>
  );
}

function ValueBox({ label, value, accent }: { label: string; value: string; accent?: boolean }) {
  return (
    <div className="rounded-lg bg-raised px-3 py-2">
      <p className="text-[11px] text-ink-3">{label}</p>
      <p className={`mt-0.5 break-all font-mono ${accent ? "text-accent-soft" : "text-ink-2"}`}>{value}</p>
    </div>
  );
}
