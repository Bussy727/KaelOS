import { useCallback, useEffect, useState } from "react";
import {
  Activity,
  ChevronsUp,
  CirclePause,
  CircleX,
  Download,
  Gamepad2,
  Layers,
  LoaderCircle,
  MemoryStick,
  Play,
  Plus,
  RefreshCw,
  Search,
  ShieldExclamationPoint,
  SlidersHorizontal,
  Trash,
  type LucideIcon,
} from "lucide-react";
import Banner from "../components/Banner";
import { Button } from "../components/Dialog";
import { boosterApi, type BoosterConfig, type BoosterStatus, type GameSource, type SystemStatus } from "../lib/api";
import IconChip from "../components/hud/IconChip";
import Panel, { SectionTitle } from "../components/hud/Panel";
import Switch, { SwitchRow } from "../components/hud/Switch";
import { Tag } from "../components/hud/Tag";
import PageHeader from "../components/hud/PageHeader";

const SOURCE: Record<GameSource, string> = {
  steam: "Steam",
  epic: "Epic",
  riot: "Riot",
  battle_net: "Battle.net",
  custom: "Añadido",
};

/** Icono de cada servicio de booster.rs; uno nuevo usa el genérico. */
const SERVICE_ICON: Record<string, LucideIcon> = { DiagTrack: Activity, WSearch: Search, SysMain: Layers, BITS: Download };

export default function GameBooster({ status }: { status: SystemStatus | null }) {
  const [data, setData] = useState<BoosterStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      setData(await boosterApi.status());
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    refresh();
    const unlisten = boosterApi.onChanged(refresh);
    return () => {
      unlisten.then((off) => off());
    };
  }, [refresh]);

  async function act(job: () => Promise<unknown>) {
    setBusy(true);
    setError(null);
    try {
      await job();
    } catch (e) {
      setError(String(e));
    } finally {
      await refresh();
      setBusy(false);
    }
  }

  if (!data) {
    return (
      <p className="flex items-center justify-center gap-2 py-20 text-sm text-ink-3">
        {error ?? (
          <>
            <LoaderCircle className="size-4 animate-spin" /> Buscando juegos instalados…
          </>
        )}
      </p>
    );
  }

  const { settings, session } = data;
  const save = (change: Partial<BoosterConfig>) =>
    act(() =>
      boosterApi.configure({
        enabled: settings.enabled,
        sessionTweaks: settings.sessionTweaks,
        raisePriority: settings.raisePriority,
        purgeStandby: settings.purgeStandby,
        pausedServices: settings.pausedServices,
        ...change,
      }),
    );
  const toggleService = (name: string, on: boolean) =>
    save({ pausedServices: on ? [...settings.pausedServices, name] : settings.pausedServices.filter((s) => s !== name) });

  return (
    <div className="page">
      <PageHeader icon={Gamepad2} kicker="En segundo plano" title="Game Booster"
        description="Al abrir un juego aplica lo que elijas aquí; al cerrarlo, lo deja como estaba. Mientras esté activado, KaelOS Manager sigue en la bandeja al cerrar la ventana." />

      {error && (
        <Banner tone="danger" icon={<CircleX className="size-4" />} onClose={() => setError(null)}>
          {error}
        </Banner>
      )}
      {status && !status.elevated && (
        <Banner tone="warn" icon={<ShieldExclamationPoint className="size-4" />}>
          Sin privilegios de administrador no se pueden pausar servicios ni cambiar ajustes del sistema.
        </Banner>
      )}

      <Panel className={settings.enabled ? "hud-on" : ""} bodyClassName="flex-row! flex-wrap items-center gap-5!">
        <IconChip icon={Gamepad2} size="lg" tone={settings.enabled ? "accent" : "quiet"} />
        <div className="min-w-60 flex-1" aria-live="polite">
          {session ? (
            <>
              <h2 className="flex items-center gap-2.5 text-xl font-semibold text-ink">
                <span aria-hidden className="anim-pulse size-2.5 rounded-full bg-ok" />
                Jugando a {session.games.join(", ")}
              </h2>
              <p className="mt-1 text-sm text-ink-2">
                Ajustes temporales: {session.tweaks.length} · servicios pausados: {session.services.length} · procesos con más
                prioridad: {session.boosted}
              </p>
              {[...session.tweaks, ...session.services].length > 0 && (
                <p className="mt-1 text-[11px] text-ink-3">{[...session.tweaks, ...session.services].join(" · ")}</p>
              )}
              {session.notes.map((n) => (
                <p key={n} className="mt-1 text-[11px] text-warn-soft">
                  {n}
                </p>
              ))}
            </>
          ) : (
            <>
              <h2 className="text-xl font-semibold text-ink">{settings.enabled ? "Vigilando" : "Apagado"}</h2>
              <p className="mt-0.5 text-sm text-ink-3">
                {settings.enabled ? "No hay ningún juego abierto ahora mismo." : "No se vigila ningún proceso."}
              </p>
            </>
          )}
        </div>
        <Switch
          checked={settings.enabled}
          disabled={busy}
          label="Game Booster"
          title={settings.enabled ? "Apagar Game Booster" : "Activar Game Booster"}
          onClick={() => save({ enabled: !settings.enabled })}
        />
      </Panel>

      <div className="grid items-start gap-3 lg:grid-cols-2">
        <Panel title="Mientras juegas" icon={Play} bodyClassName="gap-5!">
          <SwitchRow icon={SlidersHorizontal} title="Aplicar los ajustes seguros" checked={settings.sessionTweaks} disabled={busy} onChange={(sessionTweaks) => save({ sessionTweaks })}>
            Los de Optimizaciones con riesgo bajo y compatibles con anti-cheat. Se quitan al cerrar el juego; los que exigen
            reiniciar se omiten.
          </SwitchRow>
          <SwitchRow icon={ChevronsUp} title="Subir la prioridad del juego" checked={settings.raisePriority} disabled={busy} onChange={(raisePriority) => save({ raisePriority })}>
            A «Por encima de lo normal».
            <span className="text-warn-soft/90">
              Precaución anti-cheat: si el juego lo deniega, no se insiste. Los juegos de Riot nunca se tocan.
            </span>
          </SwitchRow>
          <SwitchRow icon={MemoryStick} title="Vaciar la memoria en espera al empezar" checked={settings.purgeStandby} disabled={busy} onChange={(purgeStandby) => save({ purgeStandby })}>
            Solo ayuda con poca RAM libre.
          </SwitchRow>
          {session && <p className="text-[11px] text-ink-3">Los cambios valen a partir de la próxima partida.</p>}
        </Panel>

        <Panel title="Servicios que se pausan" description="Su configuración no cambia" icon={CirclePause} bodyClassName="gap-5!">
          {data.services.map((s) => (
            <SwitchRow
              key={s.name}
              icon={SERVICE_ICON[s.name] ?? Activity}
              title={s.label}
              checked={settings.pausedServices.includes(s.name)}
              disabled={busy}
              onChange={(on) => toggleService(s.name, on)}
            >
              {s.description}
              {s.warning && <span className="text-warn-soft/90">{s.warning}</span>}
              {!s.anticheatSafe && (
                <span>
                  <Tag tone="warn">Precaución con anti-cheats</Tag>
                </span>
              )}
            </SwitchRow>
          ))}
        </Panel>
      </div>

      <section className="flex flex-col gap-3">
        <SectionTitle
          title="Juegos vigilados"
          description={`${data.games.length} en la lista`}
          icon={Gamepad2}
          aside={
            <div className="flex gap-2">
              <Button disabled={busy} onClick={() => act(boosterApi.rescan)}>
                <RefreshCw className="size-3.5" /> Volver a buscar
              </Button>
              <Button variant="primary" disabled={busy} onClick={() => act(boosterApi.addGame)}>
                <Plus className="size-3.5" /> Añadir .exe
              </Button>
            </div>
          }
        />
        {data.games.length === 0 && (
          <p className="rounded-xl border border-dashed border-line-strong px-6 py-10 text-center text-sm text-ink-3">
            No se han encontrado juegos de Steam, Epic, Riot ni Battle.net. Añade el ejecutable a mano.
          </p>
        )}
        <ul className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
          {data.games.map((g) => (
            <li key={g.id} className={`hud-frame flex-row! items-center gap-3 p-3 ${g.enabled ? "hud-on" : ""}`}>
              <IconChip icon={Gamepad2} tone={g.enabled ? "accent" : "quiet"} />
              <div className="min-w-0 flex-1">
                <p className="truncate text-sm font-medium text-ink" title={g.name}>{g.name}</p>
                <p className="text-[11px] text-ink-3">
                  {SOURCE[g.source]}
                  {g.running && <span className="ml-2 text-ok">▶ abierto</span>}
                </p>
              </div>
              {g.source === "custom" && (
                <Button aria-label={`Quitar ${g.name}`} disabled={busy} onClick={() => act(() => boosterApi.removeGame(g.id))}>
                  <Trash className="size-3.5" />
                </Button>
              )}
              <Switch checked={g.enabled} disabled={busy} label={`Vigilar ${g.name}`} onClick={() => act(() => boosterApi.setGame(g.id, !g.enabled))} />
            </li>
          ))}
        </ul>
      </section>
    </div>
  );
}
