import { useCallback, useEffect, useRef, useState } from "react";
import {
  BatteryCharging,
  ChevronDown,
  CircleCheck,
  CircleX,
  Cog,
  Cpu,
  Eraser,
  EyeOff,
  FolderOpen,
  Globe,
  HardDrive,
  LayoutGrid,
  LoaderCircle,
  MemoryStick,
  Monitor,
  MonitorCog,
  Mouse,
  Palette,
  RefreshCw,
  RotateCw,
  Search,
  ShieldExclamationPoint,
  SlidersHorizontal,
  Undo2,
  Wifi,
  Zap,
  type LucideIcon,
} from "lucide-react";
import Banner from "../components/Banner";
import { Button } from "../components/Dialog";
import IconChip from "../components/hud/IconChip";
import Panel, { SectionTitle } from "../components/hud/Panel";
import Switch from "../components/hud/Switch";
import { Changes, Notices, RISK_META, RiskBadge, StateLabel } from "../components/tweaks/parts";
import { tweaksApi, type RiskLevel, type SystemStatus, type TweakView } from "../lib/api";
import PageHeader from "../components/hud/PageHeader";

const CATEGORIES: [id: string, label: string, Icon: LucideIcon][] = [
  ["kernel", "Sistema y Kernel", Cpu],
  ["input", "Latencia e Input", Mouse],
  ["power", "Energía y GPU", BatteryCharging],
  ["privacy", "Privacidad y Servicios", EyeOff],
  ["ui", "Interfaz y Experiencia KaelOS", Palette],
];

/** Categoría del catálogo → grupo de la pantalla. */
const GROUP: Record<string, string> = {
  system: "kernel", storage: "kernel", memory: "kernel", cpu_topology: "kernel",
  input: "input", network: "input",
  power: "power", gpu: "power",
  privacy: "privacy", services: "privacy",
  ui: "ui",
};
/** Categoría del catálogo → icono de la tarjeta. */
const ICON: Record<string, LucideIcon> = {
  system: Monitor, storage: HardDrive, memory: MemoryStick, cpu_topology: Cpu,
  input: Mouse, network: Wifi,
  power: BatteryCharging, gpu: MonitorCog,
  privacy: EyeOff, services: Cog,
  ui: Palette,
};
const group = (t: TweakView) => GROUP[t.category] ?? "kernel";

const RISKS: RiskLevel[] = ["safe", "moderate"];
const CONFIRM_MS = 8000;

/** Sobrevive a cambiar de pantalla: el reinicio sigue pendiente. */
const rebootPending = new Set<string>();

type Run = (tweak: TweakView, action: "apply" | "revert") => void;

export default function Tweaks({ status, focus }: { status: SystemStatus | null; focus: string | null }) {
  const [tweaks, setTweaks] = useState<TweakView[] | null>(null);
  const [category, setCategory] = useState("all");
  const [risk, setRisk] = useState<RiskLevel | "all">("all");
  const [query, setQuery] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [reboot, setReboot] = useState<string[]>([...rebootPending]);
  const scrolled = useRef(false);

  const refresh = useCallback(async () => {
    setLoading(true);
    try {
      setTweaks(await tweaksApi.list());
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, []);

  // Se relee al volver a la ventana: otro programa puede haber cambiado algo.
  useEffect(() => {
    refresh();
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  }, [refresh]);

  useEffect(() => {
    if (!focus || !tweaks || scrolled.current) return;
    scrolled.current = true;
    document.getElementById(`tweak-${focus}`)?.scrollIntoView({ block: "center" });
  }, [focus, tweaks]);

  const run: Run = async (tweak, action) => {
    setBusy(tweak.id);
    setError(null);
    setNotice(null);
    try {
      if (action === "apply") {
        const outcome = await tweaksApi.apply(tweak.id);
        setNotice(
          outcome === "applied"
            ? `«${tweak.name}» aplicado. El valor anterior está en Copias de seguridad.`
            : `«${tweak.name}»: no había nada que cambiar.`,
        );
        if (outcome === "applied" && tweak.needsReboot) rebootPending.add(tweak.name);
      } else {
        await tweaksApi.revert(tweak.id);
        setNotice(`«${tweak.name}» restaurado a como estaba.`);
        if (tweak.needsReboot) rebootPending.add(tweak.name);
      }
      setReboot([...rebootPending]);
    } catch (e) {
      setError(String(e));
    } finally {
      await refresh();
      setBusy(null);
    }
  };

  async function flushDns() {
    setError(null);
    try {
      await tweaksApi.flushDns();
      setNotice("Caché DNS vaciada.");
    } catch (e) {
      setError(String(e));
    }
  }

  // Los avanzados viven aislados en su propia pantalla.
  const all = (tweaks ?? []).filter((t) => t.risk !== "advanced");
  const needle = query.trim().toLowerCase();
  const byRisk = all.filter(
    (t) =>
      (risk === "all" || t.risk === risk) &&
      (!needle || `${t.name} ${t.description}`.toLowerCase().includes(needle)),
  );
  const visible = byRisk.filter((t) => category === "all" || group(t) === category);
  const present = CATEGORIES.filter(([id]) => all.some((t) => group(t) === id));
  const elevated = status?.elevated ?? false;
  const shared = { elevated, busy, run, focus };

  return (
    <div className="page">
      <PageHeader icon={SlidersHorizontal} kicker="Catálogo reversible" title="Optimizaciones"
        description="Los encendidos ya están aplicados. Apaga un interruptor para volver al valor original guardado en las copias.">
        <Button onClick={() => tweaksApi.openTools().catch((e) => setError(String(e)))}>
          <FolderOpen className="size-3.5" /> Carpeta de scripts
        </Button>
        <Button onClick={refresh} disabled={loading}>
          <RefreshCw className={`size-3.5 ${loading ? "animate-spin" : ""}`} /> Volver a leer
        </Button>
      </PageHeader>

      {status && !status.elevated && (
        <Banner tone="warn" icon={<ShieldExclamationPoint className="size-4" />}>
          Sin privilegios de administrador: solo se pueden cambiar los ajustes de tu usuario.
        </Banner>
      )}
      {reboot.length > 0 && (
        <Banner tone="warn" icon={<RotateCw className="size-4" />}>
          Reinicia Windows para completar: {reboot.join(", ")}.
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

      {tweaks && (
        <div className="flex flex-wrap gap-2" role="group" aria-label="Categoría">
          <CategoryChip label="Todas" Icon={LayoutGrid} items={byRisk} active={category === "all"} onClick={() => setCategory("all")} />
          {present.map(([id, label, Icon]) => (
            <CategoryChip
              key={id}
              label={label}
              Icon={Icon}
              items={byRisk.filter((t) => group(t) === id)}
              active={category === id}
              onClick={() => setCategory(id)}
            />
          ))}
        </div>
      )}

      <div className="flex flex-wrap items-center gap-3">
        <label className="flex min-w-60 flex-1 items-center gap-2.5 rounded-full bg-panel px-4 py-2.5 ring-1 ring-line-strong focus-within:ring-accent/60">
          <Search className="size-4 text-ink-3" aria-hidden />
          <input
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Buscar optimización…"
            aria-label="Buscar optimización"
            className="min-w-0 flex-1 bg-transparent text-sm text-ink placeholder:text-ink-3 focus:outline-none"
          />
        </label>
        <div className="flex flex-wrap gap-2" role="group" aria-label="Nivel de riesgo">
          <Chip active={risk === "all"} onClick={() => setRisk("all")} label="Cualquier riesgo" />
          {RISKS.filter((r) => all.some((t) => t.risk === r)).map((r) => (
            <Chip
              key={r}
              active={risk === r}
              onClick={() => setRisk(r)}
              label={RISK_META[r].label}
              Icon={RISK_META[r].Icon}
            />
          ))}
        </div>
      </div>

      {!tweaks && !error && (
        <p className="flex items-center justify-center gap-2 py-16 text-sm text-ink-3">
          <LoaderCircle className="size-4 animate-spin" /> Leyendo el estado del sistema…
        </p>
      )}
      {tweaks && visible.length === 0 && (
        <p className="rounded-xl border border-dashed border-line-strong px-6 py-12 text-center text-sm text-ink-3">
          Ninguna optimización coincide con estos filtros.
        </p>
      )}

      {CATEGORIES.map(([id, label, Icon]) => {
        const items = visible.filter((t) => group(t) === id);
        if (items.length === 0) return null;
        const dns = items.filter((t) => t.group === "dns");
        return (
          <section key={id} className="flex flex-col gap-3">
            <SectionTitle title={label} icon={Icon} />
            <div className="grid items-start gap-3 lg:grid-cols-2">
              {items
                .filter((t) => t.group !== "dns")
                .map((t) => (
                  <TweakCard key={t.id} tweak={t} {...shared} />
                ))}
              {dns.length > 0 && <DnsCard options={dns} onFlush={flushDns} {...shared} />}
            </div>
          </section>
        );
      })}
    </div>
  );
}

/** Los que están puestos: aplicados por KaelOS o que ya venían así. */
const isOn = (t: TweakView) => t.state === "applied" || t.state === "native";

/** Filtro por categoría, con cuántos ajustes están puestos. */
function CategoryChip({ label, Icon, items, active, onClick }: { label: string; Icon: LucideIcon; items: TweakView[]; active: boolean; onClick: () => void }) {
  // Los DNS son una sola elección, no varios ajustes.
  const counted = items.filter((t) => t.group !== "dns");
  const on = counted.filter(isOn).length;
  return (
    <Chip active={active} onClick={onClick} label={label} Icon={Icon}>
      <span className={`tabular-nums ${active ? "text-white" : "text-ink-3"}`}>
        {on}/{counted.length}
        <span className="sr-only"> activos</span>
      </span>
    </Chip>
  );
}

function Chip({
  active,
  onClick,
  label,
  Icon,
  children,
}: {
  active: boolean;
  onClick: () => void;
  label: string;
  Icon?: LucideIcon;
  children?: React.ReactNode;
}) {
  return (
    <button
      onClick={onClick}
      aria-pressed={active}
      className={`inline-flex items-center gap-2 px-4 py-2 text-[13px] ring-1 ${
        active ? "bg-accent-strong text-white ring-accent" : "bg-panel text-ink-2 ring-line-strong hover:text-ink"
      }`}
    >
      {Icon && <Icon className="size-3.5" aria-hidden />}
      {label}
      {children}
    </button>
  );
}

interface Shared {
  elevated: boolean;
  busy: string | null;
  run: Run;
  focus: string | null;
}

/** Tarjeta de tweak: teñida si está aplicado y con contorno si se llega desde Inicio. */
function TweakPanel({
  id,
  highlight,
  active,
  children,
}: {
  id: string;
  highlight: boolean;
  active: boolean;
  children: React.ReactNode;
}) {
  // Destello al aplicar o restaurar: solo cuando el estado cambia, no al montar
  // (comparar con el valor anterior también aguanta el doble efecto de StrictMode).
  const [flash, setFlash] = useState(0);
  const previous = useRef(active);
  useEffect(() => {
    if (previous.current === active) return;
    previous.current = active;
    setFlash((n) => n + 1);
  }, [active]);

  return (
    <div id={id} className={highlight ? "rounded-[18px] outline-2 outline-offset-2 outline-accent" : undefined}>
      <Panel
        as="article"
        size="sm"
        className={active ? "hud-on" : "hud-hover"}
        bodyClassName="gap-3"
      >
        {flash > 0 && <span key={flash} aria-hidden className="anim-flash" />}
        {children}
      </Panel>
    </div>
  );
}

/** Tarjeta: icono, título, descripción e interruptor. El resto, en «Detalles». */
function TweakCard({ tweak, elevated, busy, run, focus }: { tweak: TweakView } & Shared) {
  const [open, setOpen] = useState(false);
  const on = isOn(tweak);
  return (
    <TweakPanel id={`tweak-${tweak.id}`} highlight={focus === tweak.id} active={tweak.state === "applied"}>
      <div className="flex flex-wrap items-start gap-x-3.5 gap-y-2">
        <IconChip icon={ICON[tweak.category] ?? Monitor} tone={on ? "accent" : "quiet"} />
        <div className="min-w-0 flex-1">
          <h3 className="text-sm font-medium leading-snug text-ink">{tweak.name}</h3>
          <p className={`mt-1 min-h-8 text-xs leading-4 text-ink-3 ${open ? "" : "line-clamp-2"}`}>{tweak.description}</p>
        </div>
        <Action tweak={tweak} elevated={elevated} busy={busy} run={run} />
      </div>
      {/* Lo que impide aplicarlo se ve siempre; avisos y veredicto anti-cheat, en «Detalles». */}
      {tweak.blockedReason && <p className="text-[11px] text-warn">{tweak.blockedReason}</p>}
      {tweak.error && <p className="break-words text-[11px] text-danger-soft">{tweak.error}</p>}
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
        <RiskBadge risk={tweak.risk} />
        <StateLabel state={tweak.state} />
        {tweak.needsReboot && (
          <span className="inline-flex items-center gap-1 text-[11px] text-ink-3">
            <RotateCw className="size-3" aria-hidden /> Reinicio
          </span>
        )}
        <button
          onClick={() => setOpen(!open)}
          aria-expanded={open}
          aria-label={`Detalles de ${tweak.name}`}
          className="ml-auto inline-flex items-center gap-1 text-[11px] text-ink-2 hover:text-ink"
        >
          Detalles
          <ChevronDown className={`size-3.5 transition-transform duration-200 ${open ? "rotate-180" : ""}`} aria-hidden />
        </button>
      </div>
      {open && (
        <>
          <p className="text-[11px] text-ink-3">{tweak.expectedImpact}</p>
          <Notices tweak={{ ...tweak, blockedReason: null, error: null }} />
          {tweak.changes.length > 0 && <Changes changes={tweak.changes} />}
        </>
      )}
    </TweakPanel>
  );
}

/** Aplicar o restaurar. Los tweaks no seguros piden un segundo clic. */
function Action({ tweak, elevated, busy, run }: { tweak: TweakView } & Omit<Shared, "focus">) {
  const [armed, setArmed] = useState(false);
  useEffect(() => {
    if (!armed) return;
    const timer = window.setTimeout(() => setArmed(false), CONFIRM_MS);
    return () => window.clearTimeout(timer);
  }, [armed]);

  const needsElevation = tweak.requiresAdmin && !elevated;
  const revert = tweak.hasBackup;
  if (!revert && tweak.state !== "available") return null;
  const disabled = busy !== null || needsElevation || (!revert && tweak.blockedReason !== null);

  function click() {
    if (!revert && tweak.risk !== "safe" && !armed) {
      setArmed(true);
      return;
    }
    setArmed(false);
    run(tweak, revert ? "revert" : "apply");
  }

  // Interruptor: encendido = aplicado con respaldo (apagarlo restaura el original).
  const label = revert ? `Restaurar ${tweak.name}` : armed ? `Confirmar ${tweak.name}` : `Aplicar ${tweak.name}`;
  return (
    <div className="contents">
      {armed && <span role="status" className="order-last w-full text-right text-[11px] font-medium text-warn">Pulsa otra vez para confirmar</span>}
      {busy === tweak.id && <LoaderCircle className="size-3.5 animate-spin text-ink-3" aria-hidden />}
      <Switch
        checked={revert}
        armed={armed}
        label={label}
        onClick={click}
        disabled={disabled}
        title={needsElevation ? "Requiere ejecutar la app como administrador" : label}
      />
    </div>
  );
}

/** Los proveedores DNS son excluyentes: se elige uno y se aplica. */
function DnsCard({ options, onFlush, elevated, busy, run, focus }: { options: TweakView[]; onFlush: () => void } & Shared) {
  const [picked, setPicked] = useState<string | null>(null);
  const owner = options.find((t) => t.hasBackup);
  const current = owner ?? options.find((t) => t.state === "native");
  const selected = options.find((t) => t.id === picked) ?? current ?? options[0];
  const needsElevation = selected.requiresAdmin && !elevated;
  const canApply = selected.state === "available" && !selected.blockedReason;

  return (
    <TweakPanel id="tweak-dns" highlight={options.some((t) => t.id === focus)} active={Boolean(owner)}>
      <div className="flex items-start justify-between gap-3">
        <IconChip icon={Globe} tone={owner ? "accent" : "quiet"} />
        <div className="min-w-0 flex-1">
          <h3 className="text-sm font-medium text-ink">Servidores DNS</h3>
          <div className="mt-1.5 flex flex-wrap items-center gap-2">
            <RiskBadge risk={selected.risk} />
            <StateLabel state={selected.state} />
          </div>
        </div>
        <Button onClick={onFlush}>
          <Eraser className="size-3.5" /> Vaciar caché
        </Button>
      </div>

      <div className="grid grid-cols-3 gap-2" role="radiogroup" aria-label="Proveedor DNS">
        {options.map((t) => (
          <button
            key={t.id}
            role="radio"
            aria-checked={t.id === selected.id}
            onClick={() => setPicked(t.id)}
            className={`px-2 py-2 text-xs ring-1 ${
              t.id === selected.id
                ? "bg-accent-strong text-white ring-accent"
                : "text-ink-2 ring-line-strong hover:text-ink"
            }`}
          >
            {t.name.replace(/^DNS (de )?/, "").replace(/^automático$/, "Automático")}
            {t.id === current?.id && (
              <CircleCheck className="ml-1 inline size-3" aria-label="en uso" />
            )}
          </button>
        ))}
      </div>

      <p className="text-xs text-ink-2">{selected.description}</p>
      <p className="text-[11px] text-ink-3">{selected.expectedImpact}</p>
      <Notices tweak={selected} />
      <Changes changes={selected.changes} />

      <div className="flex flex-wrap justify-end gap-2">
        {owner && (
          <Button onClick={() => run(owner, "revert")} disabled={busy !== null || needsElevation}>
            <Undo2 className="size-3.5" /> Restaurar DNS original
          </Button>
        )}
        <Button
          variant="primary"
          onClick={() => run(selected, "apply")}
          disabled={busy !== null || needsElevation || !canApply}
          title={needsElevation ? "Requiere ejecutar la app como administrador" : undefined}
        >
          {busy === selected.id ? <LoaderCircle className="size-3.5 animate-spin" /> : <Zap className="size-3.5" />}
          Aplicar
        </Button>
      </div>
    </TweakPanel>
  );
}
