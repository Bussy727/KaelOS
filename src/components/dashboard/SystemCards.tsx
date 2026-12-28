import {
  CircleCheck,
  CircleQuestionMark,
  CircleX,
  Clock,
  Cpu,
  HardDrive,
  Laptop,
  Layers,
  LayoutGrid,
  MemoryStick,
  Monitor,
  MonitorCog,
  ShieldCheck,
  Timer,
  type LucideIcon,
} from "lucide-react";
import { formatBytes, type EnvironmentReport, type HardwareProfile, type TelemetrySample } from "../../lib/api";
import Card from "./Card";
import IconChip from "../hud/IconChip";
import SegBar from "../hud/SegBar";

function cpuSummary(cpu: HardwareProfile["cpu"]): string {
  const parts = [`${cpu.cores.length} núcleos / ${cpu.logical} hilos`];
  if (cpu.hybrid) {
    const top = Math.max(...cpu.cores.map((c) => c.efficiencyClass));
    const performance = cpu.cores.filter((c) => c.efficiencyClass === top).length;
    parts.push(`híbrida: ${performance} P + ${cpu.cores.length - performance} E`);
  }
  if (cpu.x3d.kind !== "none") parts.push(cpu.x3d.kind === "uniform" ? "3D V-Cache" : "3D V-Cache en un CCD");
  else if (cpu.l3Domains.length > 1) parts.push(`${cpu.l3Domains.length} dominios L3`);
  const l3 = cpu.l3Domains.reduce((sum, d) => sum + d.sizeBytes, 0);
  if (l3 > 0) parts.push(`${Math.round(l3 / 1024 ** 2)} MB L3`);
  return parts.join(" · ");
}

/** «25 minutos», «3 h 5 min», «2 d 4 h». */
function duration(secs: number): string {
  const minutes = Math.floor(secs / 60);
  const [days, hours] = [Math.floor(minutes / 1440), Math.floor((minutes % 1440) / 60)];
  if (days) return `${days} d ${hours} h`;
  if (hours) return `${hours} h ${minutes % 60} min`;
  return minutes === 1 ? "1 minuto" : `${minutes} minutos`;
}

/** El equipo: hardware detectado y lo que cambia poco mientras se usa. */
export function EquipmentCard({ hw, sample }: { hw: HardwareProfile | null; sample: TelemetrySample | null }) {
  const timer = sample?.timerResolutionMs;
  const rows: { Icon: LucideIcon; label: string; value: string; detail?: string }[] = [
    ...(hw
      ? [
          { Icon: LayoutGrid, label: "Sistema", value: `${hw.os.name} ${hw.os.displayVersion}`.trim(), detail: `build ${hw.os.build}.${hw.os.ubr}` },
          { Icon: Cpu, label: "Procesador", value: hw.cpu.brand, detail: cpuSummary(hw.cpu) },
          ...hw.gpus.map((g) => ({ Icon: MonitorCog, label: "Gráfica", value: g.name, detail: `${formatBytes(g.dedicatedVramBytes)} de VRAM dedicada` })),
          { Icon: MemoryStick, label: "Memoria", value: formatBytes(hw.ram.totalBytes) },
          { Icon: hw.formFactor === "Desktop" ? Monitor : Laptop, label: "Equipo", value: hw.formFactor === "Desktop" ? "Sobremesa" : "Portátil" },
        ]
      : []),
    { Icon: Clock, label: "Encendido desde hace", value: sample?.uptimeSecs != null ? duration(sample.uptimeSecs) : "—" },
    { Icon: Layers, label: "Procesos en ejecución", value: sample?.processCount != null ? String(sample.processCount) : "—" },
    {
      Icon: Timer,
      label: "Temporizador de Windows",
      value: timer != null ? `${timer.toLocaleString("es-ES", { maximumFractionDigits: 2 })} ms` : "—",
    },
  ];
  return (
    <Card title="Este equipo" description="Lo que KaelOS ha detectado" icon={Monitor}>
      <dl className="-my-3 grid gap-x-9 md:grid-cols-2">
        {rows.map(({ Icon, label, value, detail }, i) => (
          <div key={i} className="flex min-w-0 items-center gap-3.5 border-t border-line py-3 first:border-0 md:nth-2:border-0">
            <IconChip icon={Icon} size="sm" />
            <div className="min-w-0">
              <dt className="text-xs text-ink-3">{label}</dt>
              <dd className="text-sm font-semibold text-ink">
                {value}
                {detail && <span className="block text-xs font-normal text-ink-3">{detail}</span>}
              </dd>
            </div>
          </div>
        ))}
      </dl>
    </Card>
  );
}

export function SecurityCard({ env }: { env: EnvironmentReport }) {
  const { security: s, anticheats } = env;
  const requirements: { label: string; ok: boolean | null; off?: string }[] = [
    { label: "Secure Boot", ok: s.secureBoot },
    {
      label: "TPM 2.0",
      ok: s.tpm.present === null ? null : s.tpm.present && s.tpm.version === "2.0",
      off: s.tpm.version ? `Versión ${s.tpm.version}` : undefined,
    },
    { label: "Seguridad basada en virtualización (VBS)", ok: s.vbsRunning },
    { label: "Integridad de memoria (HVCI)", ok: s.hvciRunning },
  ];
  const installed = anticheats.filter((a) => a.installed);
  return (
    <Card title="Anti-cheats y requisitos" icon={ShieldCheck}>
      <ul className="flex flex-col gap-2">
        {requirements.map(({ label, ok, off }) => {
          const Icon = ok === null ? CircleQuestionMark : ok ? CircleCheck : CircleX;
          const cls = ok === null ? "text-ink-3" : ok ? "text-ok" : "text-danger";
          return (
            <li key={label} className="flex items-center gap-2 text-xs">
              <Icon className={`size-4 shrink-0 ${cls}`} />
              <span className="flex-1 text-ink-2">{label}</span>
              <span className="text-[11px] text-ink-3">
                {ok === null ? "Sin datos" : ok ? "Activo" : (off ?? "No activo")}
              </span>
            </li>
          );
        })}
      </ul>
      <div className="border-t border-line pt-3">
        {installed.length === 0 ? (
          <p className="text-xs text-ink-3">
            {anticheats.some((a) => a.installed === null)
              ? "No se pudo comprobar qué anti-cheats hay instalados."
              : "No se detectó ningún anti-cheat instalado."}
          </p>
        ) : (
          <ul className="flex flex-wrap gap-2">
            {installed.map((a) => (
              <li key={a.id} className="rounded-full bg-raised px-3 py-1 text-[11px] text-ink ring-1 ring-line-strong">
                {a.name} <span className="text-ink-3">· {a.running ? "activo" : "en espera"}</span>
              </li>
            ))}
          </ul>
        )}
      </div>
      <p className="text-[11px] text-ink-3">
        Solo informativo: KaelOS Manager nunca modifica estos servicios ni la seguridad de arranque.
      </p>
    </Card>
  );
}

export function ThreadsCard({ sample, hw }: { sample: TelemetrySample | null; hw: HardwareProfile | null }) {
  const values = sample?.perLogicalPercent ?? [];
  const top = hw ? Math.max(0, ...hw.cpu.cores.map((c) => c.efficiencyClass)) : 0;
  const kind = (logical: number) => {
    if (!hw?.cpu.hybrid) return "";
    const core = hw.cpu.cores.find((c) => c.logicalIds.includes(logical));
    return core ? (core.efficiencyClass === top ? "P" : "E") : "";
  };
  return (
    <Card title="Carga por hilo (%)" icon={Cpu}>
      {values.length === 0 ? (
        <p className="text-xs text-ink-3">Esperando la primera lectura…</p>
      ) : (
        <ul className="grid grid-cols-[repeat(auto-fill,minmax(150px,1fr))] gap-x-9 gap-y-2">
          {values.map((v, i) => (
            <li key={i} className="flex items-center gap-2 text-[11px]" title={`Hilo ${i}: ${Math.round(v)} %`}>
              <span className="w-6 text-right font-mono text-ink-3">
                {kind(i)}
                {i}
              </span>
              <SegBar value={v / 100} label={`Hilo ${i}`} color="var(--data)" className="hud-live h-2 flex-1" />
              <span className="w-5 font-mono text-ink-2">{Math.round(v)}</span>
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}

export function DisksCard({ sample }: { sample: TelemetrySample | null }) {
  return (
    <Card title="Almacenamiento" icon={HardDrive}>
      <ul className="flex flex-col gap-3">
        {(sample?.disks ?? []).map((d) => {
          const used = 1 - d.availableBytes / d.totalBytes;
          const low = used > 0.9;
          return (
            <li key={d.mount} className="text-xs">
              <div className="mb-1 flex justify-between gap-2">
                <span className="font-mono text-ink">
                  {d.mount} <span className="text-ink-3">{d.isSsd === null ? "" : d.isSsd ? "SSD" : "HDD"}</span>
                </span>
                <span className="text-ink-2">
                  {formatBytes(d.availableBytes)} libres de {formatBytes(d.totalBytes, 0)}
                </span>
              </div>
              <SegBar value={used} label={`Uso de ${d.mount}`} color={low ? "var(--warn)" : "var(--data)"} />
              {low && <p className="mt-1 text-[11px] text-warn">Queda menos del 10 % libre.</p>}
            </li>
          );
        })}
        {!sample && <li className="text-xs text-ink-3">Leyendo discos…</li>}
      </ul>
    </Card>
  );
}
