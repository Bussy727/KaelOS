import { useCallback, useEffect, useState } from "react";
import {
  CircleX,
  FolderLock,
  Gauge,
  LoaderCircle,
  Palette,
  EyeOff,
  Play,
  Power,
  RefreshCw,
  Settings as SettingsIcon,
  Sparkles,
} from "lucide-react";
import Banner from "../components/Banner";
import { Button } from "../components/Dialog";
import { settingsApi, type AppSettings } from "../lib/api";
import Panel from "../components/hud/Panel";
import { SwitchRow } from "../components/hud/Switch";
import { ThemeGrid } from "../components/hud/ThemePicker";
import { chooseReduceMotion } from "../theme/motion";
import PageHeader from "../components/hud/PageHeader";

export default function Settings() {
  const [data, setData] = useState<AppSettings | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      setData(await settingsApi.get());
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    refresh();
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

  return (
    <div className="page">
      <PageHeader icon={SettingsIcon} kicker="Preferencias" title="Ajustes" description="Aspecto, inicio y comportamiento de KaelOS Manager." />

      {error && (
        <Banner tone="danger" icon={<CircleX className="size-4" />} onClose={() => setError(null)}>
          {error}
        </Banner>
      )}
      {!data && !error && (
        <p className="flex items-center justify-center gap-2 py-16 text-sm text-ink-3">
          <LoaderCircle className="size-4 animate-spin" /> Leyendo ajustes…
        </p>
      )}

      {data && (
        <>
          <Panel title="Tema de la interfaz" icon={Palette}>
            <ThemeGrid />
            <p className="text-[11px] text-ink-3">
              También desde la paleta, junto a los botones de la ventana. Los colores de riesgo y de estado son los mismos en todos los temas.
            </p>
          </Panel>

          <div className="grid items-start gap-3 lg:grid-cols-2">
            <Panel title="Animaciones" icon={Sparkles} bodyClassName="gap-5!">
              <SwitchRow icon={Gauge} title="Modo Rendimiento" checked={data.reduceMotion} disabled={busy} onChange={(v) => act(() => chooseReduceMotion(v))}>
                Quita las animaciones de la interfaz: transiciones, ondas al pulsar y estrellas fugaces.
              </SwitchRow>
              <SwitchRow icon={Sparkles} title="Animación «KAELOS» al iniciar sesión" checked={data.logonAnimation} disabled={busy} onChange={(v) => act(() => settingsApi.setLogonAnimation(v))}>
                Un fundido de unos 2 segundos que desaparece solo. Necesita el inicio con Windows y no sale con el Modo
                Rendimiento ni con los efectos de animación de Windows apagados. No toca el arranque de Windows.
                <span className="mt-1.5">
                  <Button disabled={busy} onClick={() => act(() => settingsApi.previewLogonAnimation())}>
                    <Play className="size-3.5" /> Ver ahora
                  </Button>
                </span>
              </SwitchRow>
            </Panel>

            <Panel title="Inicio y bandeja" icon={Power} bodyClassName="gap-5!">
              <SwitchRow icon={Power} title="Iniciar con Windows" checked={data.autostart} disabled={busy} onChange={(v) => act(() => settingsApi.setAutostart(v))}>
                Se registra como tarea programada con privilegios de administrador. «Restaurar todo» y el desinstalador la quitan.
                {data.autostartBlocked && !data.autostart && <span className="text-warn">{data.autostartBlocked}</span>}
              </SwitchRow>
              <SwitchRow icon={EyeOff} title="Empezar en la bandeja" checked={data.startMinimized} disabled={busy} onChange={(v) => act(() => settingsApi.setStartMinimized(v))}>
                Al iniciar con Windows no se abre la ventana.
              </SwitchRow>
              <p className="text-[11px] text-ink-3">
                Al cerrar la ventana, KaelOS Manager se cierra del todo y tus cambios se mantienen. Solo sigue en la bandeja con
                el Game Booster activado.
              </p>
            </Panel>
          </div>

          <Panel
            title="Datos y privacidad"
            icon={FolderLock}
            aside={
              <Button disabled={busy} onClick={refresh}>
                <RefreshCw className="size-3.5" /> Actualizar
              </Button>
            }
          >
            <p className="text-xs text-ink-2">
              Todo se guarda en <span className="break-all font-mono text-accent-soft">{data.dataDir ?? "—"}</span>. La app no
              envía ningún dato fuera del equipo.
            </p>
            <h3 className="text-xs font-medium text-ink-2">Registro de actividad</h3>
            <pre className="max-h-64 overflow-auto rounded-lg bg-base p-3 font-mono text-[11px] whitespace-pre-wrap text-ink-2 ring-1 ring-line">
              {data.log.length > 0 ? data.log.join("\n") : "Sin actividad registrada."}
            </pre>
          </Panel>

          <p className="font-mono text-[11px] text-ink-3">
            KaelOS Manager v{data.appVersion} · Copyright (c) 2026 Bussy · Licencia MIT
          </p>
        </>
      )}
    </div>
  );
}
