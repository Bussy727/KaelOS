import { CircleCheck, CircleQuestionMark, History, ShieldCheck, ShieldExclamationPoint, TriangleExclamationPoint } from "lucide-react";
import Banner from "../Banner";
import RiskTag from "../hud/RiskTag";
import type { AntiCheat, ChangeView, RiskLevel, TweakState, TweakView } from "../../lib/api";

export { RISK_META } from "../hud/RiskTag";

const STATE_META: Record<TweakState, { label: string; cls: string; Icon: typeof CircleCheck | null }> = {
  applied: { label: "Aplicado", cls: "text-accent-soft", Icon: CircleCheck },
  native: { label: "Ya estaba así", cls: "text-ok", Icon: CircleCheck },
  available: { label: "Sin aplicar", cls: "text-ink-3", Icon: null },
  modified: { label: "Cambiado por otro programa", cls: "text-warn", Icon: History },
  unknown: { label: "No se pudo leer", cls: "text-ink-2", Icon: CircleQuestionMark },
};

export function RiskBadge({ risk }: { risk: RiskLevel }) {
  return <RiskTag risk={risk} />;
}

export function StateLabel({ state }: { state: TweakState }) {
  const { label, cls, Icon } = STATE_META[state];
  return (
    <span className={`inline-flex items-center gap-1 text-[11px] ${cls}`}>
      {Icon && <Icon className="size-3.5" />}
      {label}
    </span>
  );
}

/** Riesgos, compatibilidad anti-cheat y motivos de bloqueo de un tweak. */
export function Notices({ tweak }: { tweak: TweakView }) {
  return (
    <>
      {tweak.warnings.map((w) => (
        <p key={w} className="flex items-start gap-1.5 text-[11px] text-warn-soft/90">
          <TriangleExclamationPoint className="mt-0.5 size-3 shrink-0" />
          {w}
        </p>
      ))}
      <p className="flex items-start gap-1.5 text-[11px] text-ink-3">
        {tweak.anticheatSafe ? (
          <ShieldCheck className="mt-0.5 size-3 shrink-0 text-ok" />
        ) : (
          <ShieldExclamationPoint className="mt-0.5 size-3 shrink-0 text-warn" />
        )}
        <span>
          <span className="text-ink-2">{tweak.anticheatSafe ? "Diseñado para no interferir con anti-cheats (sin validar en juego)." : "Precaución con anti-cheats."}</span>{" "}
          {tweak.anticheatNotes}
        </span>
      </p>
      {tweak.blockedReason && <p className="text-[11px] text-warn">{tweak.blockedReason}</p>}
      {tweak.error && <p className="break-words text-[11px] text-danger-soft">{tweak.error}</p>}
    </>
  );
}

/** Semáforo de lo avanzado: nombra los anti-cheats del equipo. `undefined`: comprobando; `null`: no se pudo. */
export function AntiCheatSignal({ anticheats }: { anticheats: AntiCheat[] | null | undefined }) {
  if (anticheats === undefined) {
    return <Banner tone="info" icon={<CircleQuestionMark className="size-4" />}>Comprobando si hay anti-cheats…</Banner>;
  }
  const names = anticheats?.filter((a) => a.installed).map((a) => a.name) ?? [];
  const unsure = anticheats === null || anticheats.some((a) => a.installed === null);
  if (names.length === 0 && !unsure) {
    return (
      <Banner tone="ok" icon={<ShieldCheck className="size-4" />}>
        No se detectó ninguno de los {anticheats?.length} anti-cheats que KaelOS reconoce.
      </Banner>
    );
  }
  return (
    <Banner tone="warn" icon={<ShieldExclamationPoint className="size-4" />}>
      {names.length > 0 ? (
        <>
          Anti-cheat en tu equipo: <strong className="text-ink">{names.join(", ")}</strong>.
        </>
      ) : (
        "No se pudo comprobar qué anti-cheats tienes: da por hecho que hay alguno."
      )}{" "}
      Los ajustes avanzados no están probados con ellos: si un juego no arranca o te avisa, restáuralos en esta pantalla.
    </Banner>
  );
}

/** Cada destino con su valor actual y el que dejaría el tweak. */
export function Changes({ changes }: { changes: ChangeView[] }) {
  return (
    <ul className="flex flex-col gap-1.5">
      {changes.map((c) => (
        <li key={`${c.location}|${c.name}`} className="rounded-lg bg-black/30 px-3 py-2 ring-1 ring-line">
          <p className="break-all font-mono text-[10px] text-ink-3">{c.location}</p>
          <p className="mt-0.5 flex flex-wrap items-baseline gap-x-2 font-mono text-[11px]">
            <span className="text-ink-2">{c.name}</span>
            {c.satisfied ? (
              <span className="break-all text-ok">{c.current}</span>
            ) : (
              <span className="break-all">
                <span className="text-ink-2">{c.current}</span>
                <span className="text-ink-3"> → </span>
                <span className="text-accent-soft">{c.desired}</span>
              </span>
            )}
          </p>
        </li>
      ))}
    </ul>
  );
}
