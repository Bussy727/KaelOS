import { useCallback, useEffect, useState } from "react";
import {
  FlaskConical,
  CircleCheck,
  CircleX,
  Cog,
  LoaderCircle,
  RotateCw,
  ShieldExclamationPoint,
  Timer,
  TriangleExclamationPoint,
  Undo2,
  Zap,
} from "lucide-react";
import Banner from "../components/Banner";
import IconChip from "../components/hud/IconChip";
import Panel from "../components/hud/Panel";
import { Button, RiskDialog } from "../components/Dialog";
import { AntiCheatSignal, Changes, Notices, RiskBadge, StateLabel } from "../components/tweaks/parts";
import { monitor, timerApi, tweaksApi, type AntiCheat, type SystemStatus, type TimerStatus, type TweakView } from "../lib/api";
import PageHeader from "../components/hud/PageHeader";

const TIMER_RISKS = [
  "El procesador se despierta mucho más a menudo: más consumo y temperatura mientras esté activo.",
  "En portátiles reduce la autonomía de forma apreciable.",
  "La petición dura solo mientras KaelOS Manager siga abierto.",
];

export default function Advanced({ status, onBackups }: { status: SystemStatus | null; onBackups: () => void }) {
  const [tweaks, setTweaks] = useState<TweakView[] | null>(null);
  const [asking, setAsking] = useState<TweakView | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [anticheats, setAnticheats] = useState<AntiCheat[] | null>();

  const refresh = useCallback(async () => {
    try {
      setTweaks((await tweaksApi.list()).filter((t) => t.risk === "advanced"));
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    refresh();
    // Se lee al entrar: el del arranque puede ser anterior a instalar un juego.
    monitor.environment().then((e) => setAnticheats(e.anticheats)).catch(() => setAnticheats(null));
  }, [refresh]);

  async function run(tweak: TweakView, action: "apply" | "revert") {
    setAsking(null);
    setBusy(tweak.id);
    setError(null);
    setNotice(null);
    try {
      const suffix = tweak.needsReboot ? " Reinicia Windows para completar." : "";
      if (action === "apply") {
        const outcome = await tweaksApi.apply(tweak.id, true);
        setNotice(outcome === "applied" ? `«${tweak.name}» aplicado.${suffix}` : `«${tweak.name}»: no había nada que cambiar.`);
      } else {
        await tweaksApi.revert(tweak.id);
        setNotice(`«${tweak.name}» restaurado a como estaba.${suffix}`);
      }
    } catch (e) {
      setError(String(e));
    } finally {
      await refresh();
      setBusy(null);
    }
  }

  const elevated = status?.elevated ?? false;

  return (
    <div className="page">
      <PageHeader icon={FlaskConical} kicker="Zona aislada" title="Avanzado" tone="danger"
        description="Ajustes con contrapartidas serias. Ni el Game Booster ni ningún automatismo los aplica, y cada uno exige confirmar dos veces." />

      <Banner tone="danger" icon={<TriangleExclamationPoint className="size-4" />}>
        Antes de tocar nada aquí, crea un punto de restauración de Windows.{" "}
        <button onClick={onBackups} className="underline underline-offset-2 hover:text-ink">
          Ir a Copias de seguridad
        </button>
      </Banner>
      <AntiCheatSignal anticheats={anticheats} />
      {status && !status.elevated && (
        <Banner tone="warn" icon={<ShieldExclamationPoint className="size-4" />}>
          Sin privilegios de administrador no se puede cambiar ningún ajuste avanzado.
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

      {!tweaks && !error && (
        <p className="flex items-center justify-center gap-2 py-12 text-sm text-ink-3">
          <LoaderCircle className="size-4 animate-spin" /> Leyendo el estado del sistema…
        </p>
      )}

      <div className="grid items-start gap-3 lg:grid-cols-2">
        <TimerCard />
        {tweaks?.map((t) => {
          const revert = t.hasBackup;
          const blocked = t.requiresAdmin && !elevated;
          return (
            <Panel as="article" key={t.id} size="sm" tone="danger" bodyClassName="gap-3">
              <div className="flex items-start gap-3.5">
                <IconChip icon={t.category === "services" ? Cog : FlaskConical} tone="danger" />
                <div className="min-w-0 flex-1">
                  <h2 className="text-sm font-medium leading-snug text-ink">{t.name}</h2>
                  <div className="mt-1.5 flex flex-wrap items-center gap-2">
                    <RiskBadge risk={t.risk} />
                    <StateLabel state={t.state} />
                    {t.needsReboot && (
                      <span className="inline-flex items-center gap-1 text-[11px] text-ink-3">
                        <RotateCw className="size-3" /> Requiere reinicio
                      </span>
                    )}
                  </div>
                </div>
                {(revert || t.state === "available") && (
                  <Button
                    variant={revert ? "ghost" : "danger"}
                    disabled={busy !== null || blocked || (!revert && t.blockedReason !== null)}
                    onClick={() => (revert ? run(t, "revert") : setAsking(t))}
                  >
                    {busy === t.id ? (
                      <LoaderCircle className="size-3.5 animate-spin" />
                    ) : revert ? (
                      <Undo2 className="size-3.5" />
                    ) : (
                      <Zap className="size-3.5" />
                    )}
                    {revert ? "Restaurar" : "Aplicar…"}
                  </Button>
                )}
              </div>
              <p className="text-xs text-ink-2">{t.description}</p>
              <p className="text-[11px] text-ink-3">{t.expectedImpact}</p>
              <Notices tweak={t} />
              <Changes changes={t.changes} />
            </Panel>
          );
        })}
      </div>

      {asking && (
        <RiskDialog
          title={asking.name}
          notice={<AntiCheatSignal anticheats={anticheats} />}
          risks={asking.warnings}
          confirmLabel="Aplicar"
          onCancel={() => setAsking(null)}
          onConfirm={() => run(asking, "apply")}
        />
      )}
    </div>
  );
}

function TimerCard() {
  const [timer, setTimer] = useState<TimerStatus | null>(null);
  const [asking, setAsking] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const read = () => timerApi.status().then(setTimer).catch((e) => setError(String(e)));
    read();
    // Oculta o minimizada no hace falta preguntar.
    const id = window.setInterval(() => !document.hidden && read(), 2000);
    return () => window.clearInterval(id);
  }, []);

  async function set(hold: boolean) {
    setAsking(false);
    setError(null);
    try {
      setTimer(await timerApi.set(hold, hold));
    } catch (e) {
      setError(String(e));
    }
  }

  const ms = (v: number | null | undefined) => (v == null ? "—" : `${v.toLocaleString("es-ES", { maximumFractionDigits: 3 })} ms`);

  return (
    <Panel as="article" size="sm" tone="danger" bodyClassName="gap-3">
      <div className="flex items-start gap-3.5">
        <IconChip icon={Timer} tone="danger" />
        <div className="min-w-0 flex-1">
          <h2 className="text-sm font-medium leading-snug text-ink">Temporizador de alta resolución</h2>
          <div className="mt-1.5 flex flex-wrap items-center gap-2">
            <RiskBadge risk="advanced" />
            <span className={`text-[11px] ${timer?.held ? "text-accent-soft" : "text-ink-3"}`}>
              {timer?.held ? "Activo en esta sesión" : "Inactivo"}
            </span>
          </div>
        </div>
        {timer?.held ? (
          <Button onClick={() => set(false)}>
            <Undo2 className="size-3.5" /> Desactivar
          </Button>
        ) : (
          <Button variant="danger" disabled={!timer} onClick={() => setAsking(true)}>
            <Zap className="size-3.5" /> Activar…
          </Button>
        )}
      </div>
      <p className="text-xs text-ink-2">
        Pide a Windows la resolución de temporizador más fina del equipo mientras la app esté abierta (minimizada también vale). No escribe nada en el sistema.
      </p>
      <dl className="grid grid-cols-2 gap-2 text-[11px]">
        <div className="rounded-lg bg-raised px-3 py-2">
          <dt className="text-ink-3">Actual</dt>
          <dd className="text-lg font-semibold tabular-nums text-ink">{ms(timer?.currentMs)}</dd>
        </div>
        <div className="rounded-lg bg-raised px-3 py-2">
          <dt className="text-ink-3">Mínimo del equipo</dt>
          <dd className="text-lg font-semibold tabular-nums text-ink">{ms(timer?.finestMs)}</dd>
        </div>
      </dl>
      <p className="text-[11px] text-ink-3">
        En Windows 11 solo alcanza a otros programas, como tus juegos, si además aplicas «Resolución de temporizador global» y
        reinicias.
      </p>
      {error && <p className="text-[11px] text-danger-soft">{error}</p>}
      {asking && (
        <RiskDialog
          title="Temporizador de alta resolución"
          risks={TIMER_RISKS}
          confirmLabel="Activar"
          onCancel={() => setAsking(false)}
          onConfirm={() => set(true)}
        />
      )}
    </Panel>
  );
}
