import { useCallback, useEffect, useState } from "react";
import { Check, CircleCheck, CircleX, FolderOpen, Image, LoaderCircle, TriangleExclamationPoint, Undo2 } from "lucide-react";
import Banner from "../components/Banner";
import { Button } from "../components/Dialog";
import PageHeader from "../components/hud/PageHeader";
import Panel from "../components/hud/Panel";
import { wallpapersApi, type GalleryView } from "../lib/api";
import { WALLPAPERS } from "../lib/wallpapers";

/** Galería: se elige una miniatura, se ve en grande y se pone. */
export default function Wallpapers({ onCurrent }: { onCurrent: (id: string | null) => void }) {
  const [view, setView] = useState<GalleryView | null>(null);
  const [picked, setPicked] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      const next = await wallpapersApi.view();
      setView(next);
      onCurrent(next.current);
    } catch (e) {
      setError(String(e));
    }
  }, [onCurrent]);
  useEffect(() => {
    refresh();
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  }, [refresh]);

  const selected = WALLPAPERS.find((w) => w.id === (picked ?? view?.current)) ?? WALLPAPERS[0];
  const active = view?.current === selected.id;
  const missing = view !== null && !view.installed.includes(selected.id);

  /** `job` puede devolver su propio aviso; con `null` no se enseña ninguno (diálogo cancelado). */
  async function run(job: () => Promise<string | null | void>, done?: string) {
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const own = await job();
      setNotice(own ?? done ?? null);
    } catch (e) {
      setError(String(e));
    } finally {
      await refresh();
      setBusy(false);
    }
  }

  return (
    <div className="page">
      <PageHeader icon={Image} kicker="Personalización" title="Fondos"
        description="Fondos 4K hechos para KaelOS, o una imagen tuya. El que tenías antes queda guardado y puedes volver a él cuando quieras." />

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
      {view && view.installed.length < WALLPAPERS.length && (
        <Banner tone="warn" icon={<TriangleExclamationPoint className="size-4" />}>
          Faltan {WALLPAPERS.length - view.installed.length} archivos en la carpeta «wallpapers» de KaelOS: esos fondos no se pueden poner.
        </Banner>
      )}

      <Panel bodyClassName="gap-5! md:flex-row!">
        <div className="relative aspect-video w-full min-w-0 overflow-hidden rounded-xl ring-1 ring-line-strong md:max-w-xl">
          <img key={selected.id} src={selected.thumb} alt={selected.description} className="anim-page absolute inset-0 size-full object-cover" />
        </div>
        <div className="flex flex-col min-w-56 flex-1 gap-3">
          <div>
            <h2 className="text-xl font-semibold text-ink">{selected.name}</h2>
            <p className="mt-1 text-sm leading-relaxed text-ink-3">{selected.description}</p>
          </div>
          <p className="text-xs text-ink-3">3840 × 2160 · imagen fija, sin consumo en segundo plano</p>
          <div className="mt-auto flex flex-col gap-2">
            <Button
              variant="primary"
              className="justify-center py-2.5!"
              disabled={busy || !view || active || missing}
              onClick={() => run(() => wallpapersApi.apply(selected.id), `«${selected.name}» es ahora tu fondo de escritorio.`)}
            >
              {busy ? <LoaderCircle className="size-3.5 animate-spin" /> : <Check className="size-3.5" />}
              {active ? "Es tu fondo actual" : "Poner de fondo"}
            </Button>
            <Button
              className="justify-center py-2.5!"
              disabled={busy || !view}
              title="Una imagen de tu PC (JPG, PNG o BMP). No la muevas ni la borres mientras la uses."
              onClick={() =>
                run(async () => {
                  const name = await wallpapersApi.pick();
                  if (name) setPicked(null);
                  return name && `«${name}» es ahora tu fondo de escritorio.`;
                })
              }
            >
              <FolderOpen className="size-3.5" /> Elegir mi imagen
            </Button>
            <Button
              className="justify-center py-2.5!"
              disabled={busy || !view?.hasBackup}
              title={view && !view.hasBackup ? "Todavía no hay ningún fondo anterior guardado" : undefined}
              onClick={() => run(wallpapersApi.restore, "Has vuelto al fondo que tenías antes de KaelOS.")}
            >
              <Undo2 className="size-3.5" /> Volver al original
            </Button>
          </div>
        </div>
      </Panel>

      <div className="grid grid-cols-2 gap-4 lg:grid-cols-4" role="group" aria-label="Fondos disponibles">
        {WALLPAPERS.map((w) => {
          const chosen = w.id === selected.id;
          const current = view?.current === w.id;
          return (
            <button
              key={w.id}
              aria-pressed={chosen}
              onClick={() => setPicked(w.id)}
              className={`overflow-hidden rounded-xl! border-2 bg-panel text-left ${chosen ? "border-accent" : "border-line hover:border-line-strong"}`}
            >
              <img src={w.thumb} alt="" className="aspect-video w-full object-cover" />
              <span className="flex h-10 items-center justify-between gap-2 px-3 text-sm text-ink">
                {w.name}
                {current && (
                  <span className="inline-flex items-center gap-1 rounded-full bg-ok/12 px-2 py-0.5 text-[11px] text-ok">
                    <CircleCheck className="size-3" aria-hidden /> Puesto
                  </span>
                )}
              </span>
            </button>
          );
        })}
      </div>
    </div>
  );
}
