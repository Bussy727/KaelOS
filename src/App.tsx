import { useEffect, useState } from "react";
import { DatabaseBackup, Info, TriangleExclamationPoint } from "lucide-react";
import Banner from "./components/Banner";
import Content from "./components/layout/Content";
import Sidebar, { pageIndex, pageLabel, type PageId } from "./components/layout/Sidebar";
import WindowControls from "./components/layout/WindowControls";
import { Sky } from "./components/hud/Sky";
import Advanced from "./pages/Advanced";
import Backups from "./pages/Backups";
import Benchmark from "./pages/Benchmark";
import Cleaner from "./pages/Cleaner";
import Dashboard from "./pages/Dashboard";
import GameBooster from "./pages/GameBooster";
import Settings from "./pages/Settings";
import Tweaks from "./pages/Tweaks";
import Wallpapers from "./pages/Wallpapers";
import { api, monitor, settingsApi, wallpapersApi, type EnvironmentReport, type SystemStatus } from "./lib/api";
import { SceneContext, sceneOf } from "./lib/scene";
import "./App.css";

export default function App() {
  const [page, setPage] = useState<PageId>("dashboard");
  /** 1: se baja por el carril; -1: se sube. La pantalla entra desde ese lado. */
  const [dir, setDir] = useState(1);
  const [status, setStatus] = useState<SystemStatus | null>(null);
  const [env, setEnv] = useState<EnvironmentReport | null>(null);
  /** Tweak a resaltar al llegar desde la puntuación del Panel. */
  const [focusTweak, setFocusTweak] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  /** Cambia cuando la bandeja modifica el sistema: la pantalla se vuelve a montar. */
  const [revision, setRevision] = useState(0);
  const [scene, setScene] = useState<string | null>(null);

  useEffect(() => {
    monitor.environment().then(setEnv).catch(console.error);
    // Lo ocurrido mientras no había ventana.
    settingsApi.takeNotice().then(setNotice).catch(console.error);
    const subscriptions = [settingsApi.onNotice(setNotice), settingsApi.onSystemChanged(() => setRevision((r) => r + 1))];
    return () => subscriptions.forEach((s) => s.then((off) => off()));
  }, []);

  useEffect(() => {
    api.systemStatus().then(setStatus).catch(console.error);
    // Solo decora: si no se puede leer, queda el fondo de serie.
    wallpapersApi.view().then((v) => setScene(v.current)).catch(console.error);
  }, [revision, page]);

  // El panel es de KaelOS. En otro Windows solo se ven las copias, para poder restaurar siempre.
  const host = status !== null && !status.kaelos;

  function navigate(next: PageId, tweak: string | null = null) {
    setFocusTweak(tweak);
    setDir(pageIndex(next) < pageIndex(page) ? -1 : 1);
    setPage(next);
  }

  return (
    <SceneContext value={scene}>
      <div className="win">
        <div>
          <div aria-hidden className="win-scene" style={{ "--scene": `url("${sceneOf(scene).backdrop}")` } as React.CSSProperties}>
            <Sky />
          </div>
          <WindowControls />
          <Sidebar page={page} onNavigate={(next) => navigate(next)} kaelos={status?.kaelos ?? false} />
          {/* La clave relanza la entrada (solo transform y opacity) y empieza arriba en cada pantalla. */}
          <Content key={`${revision}-${page}`} title={pageLabel(page)}>
            {(status?.recovery || status?.foreignSession || notice) && (
              <div className="flex flex-col gap-2 pr-52 pt-3.5">
                {status?.recovery && (
                  <Banner tone="danger" icon={<TriangleExclamationPoint className="size-4" />}>
                    El historial de respaldos está dañado o falta y se usa una copia: no se aplicará nada hasta que lo revises.{" "}
                    <button onClick={() => navigate("backups")} className="underline underline-offset-2 hover:text-ink">
                      Revisar
                    </button>
                  </Banner>
                )}
                {status?.foreignSession && (
                  <Banner tone="warn" icon={<TriangleExclamationPoint className="size-4" />}>
                    La app se ejecuta con otra cuenta de administrador, no con la de {status.foreignSession}: los ajustes de
                    usuario y el inicio con Windows están bloqueados, y los datos que ves son de la otra cuenta.
                  </Banner>
                )}
                {notice && (
                  <Banner tone="ok" icon={<Info className="size-4" />} onClose={() => setNotice(null)}>
                    {notice}
                  </Banner>
                )}
              </div>
            )}
            <div className="anim-page" style={{ "--dir": dir } as React.CSSProperties}>
              {page === "backups" ? (
                <Backups />
              ) : host ? (
                <HostOnly onBackups={() => navigate("backups")} />
              ) : page === "tweaks" ? (
                <Tweaks status={status} focus={focusTweak} />
              ) : page === "wallpapers" ? (
                <Wallpapers onCurrent={setScene} />
              ) : page === "benchmark" ? (
                <Benchmark />
              ) : page === "cleaner" ? (
                <Cleaner status={status} />
              ) : page === "advanced" ? (
                <Advanced status={status} onBackups={() => navigate("backups")} />
              ) : page === "booster" ? (
                <GameBooster status={status} />
              ) : page === "settings" ? (
                <Settings />
              ) : (
                <Dashboard status={status} env={env} onOptimize={() => navigate("tweaks")} onFix={(id) => navigate("tweaks", id)} />
              )}
            </div>
          </Content>
        </div>
      </div>
    </SceneContext>
  );
}

/** Fuera de KaelOS: el panel no se usa aquí, pero lo aplicado sigue pudiéndose restaurar. */
function HostOnly({ onBackups }: { onBackups: () => void }) {
  return (
    <div className="mx-auto flex max-w-xl flex-col gap-4 px-8 py-16 text-center">
      <h1 className="text-lg font-semibold text-ink">Este panel es para KaelOS</h1>
      <p className="text-sm text-ink-2">
        KaelOS Manager viene instalado dentro de KaelOS. Para instalar KaelOS en este equipo abre el{" "}
        <strong>Playbook de KaelOS</strong> (<code>.apbx</code>) con AME Wizard.
      </p>
      <p className="text-xs text-ink-3">
        Si aplicaste ajustes con una versión anterior, puedes revisarlos y restaurarlos en las copias de seguridad.
      </p>
      <button onClick={onBackups} className="mx-auto inline-flex items-center gap-2 border border-line-strong px-4 py-2 text-sm text-ink hover:bg-white/4">
        <DatabaseBackup className="size-4" aria-hidden /> Ver copias de seguridad
      </button>
    </div>
  );
}
